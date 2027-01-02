//! Experimental session authority extension. Identities are roster UIDs, except
//! for the roster-index voter mask and the low six bits of a ballot (stable roster index).
use super::{element, number, tak, DecodeError, Envelope, ItemId};

/// A compact point in an application-defined spatial frame, in millimeters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkerPoint {
    pub frame: u32,
    pub xyz_mm: [i32; 3],
    pub style: u16,
}

/// Some(point) creates an immutable marker. None permanently tombstones it.
/// The owner/sequence pair is never recycled within the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkerEdit {
    pub actor: u8,
    pub item: ItemId,
    pub point: Option<MarkerPoint>,
}

impl std::fmt::Display for MarkerEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}.{}.{}",
            self.actor, self.item.owner, self.item.sequence
        )?;
        if let Some(MarkerPoint {
            frame,
            xyz_mm: [x, y, z],
            style,
        }) = self.point
        {
            write!(f, ".{frame}.{x}.{y}.{z}.{style}")?;
        }
        Ok(())
    }
}
impl std::str::FromStr for MarkerEdit {
    type Err = DecodeError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut parts = text.split('.');
        let mut next = || parts.next().ok_or_else(invalid);
        let actor = number(next()?, "actor")?;
        let owner = number(next()?, "owner")?;
        let sequence = number(next()?, "sequence")?;
        if actor >= 64 || !(0..64).contains(&owner) || sequence <= 0 {
            return Err(invalid());
        }
        let point = if let Some(first) = parts.next() {
            let mut coord = || number(parts.next().ok_or_else(invalid)?, "coordinate");
            let xyz_mm = [coord()?, coord()?, coord()?];
            let style = number(parts.next().ok_or_else(invalid)?, "style")?;
            if parts.next().is_some() || owner != i32::from(actor) {
                return Err(invalid());
            }
            Some(MarkerPoint {
                frame: number(first, "frame")?,
                xyz_mm,
                style,
            })
        } else {
            None
        };
        Ok(Self {
            actor,
            item: ItemId { owner, sequence },
            point,
        })
    }
}

/// One complete session record, independent of the ballot that carries it forward.
/// The low six bits of the writer term identify the writer. Membership has its own epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    /// Delta for this revision only.
    pub edit: Option<MarkerEdit>,
    /// Exactly five stable roster indices. The fixed protocol always uses 0..5.
    pub seats: u64,
    pub term: u64,
    pub epoch: u32,
    pub closed: bool,
    pub departed: u64,
    pub roster: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Request(MarkerEdit),
    Check(u64),
    Current(u64, Vec<u64>),
    Heartbeat(u64),
    Probe,
    Support,
    Prepare,
    Promise(Option<(u64, Decision)>),
    Accept(Decision),
    Accepted,
    Commit {
        voters: u64,
        value: Decision,
    },
    Sync,
    Present,
    Install(Decision),
    Installed,
    /// A device that can never vote asks for the session's state in place of its history.
    Fetch,
    /// The same device lacks some `Items` messages of the snapshot at this message's
    /// revision and ballot: bit n - 1 set asks for part n again.
    Refetch(u64),
    /// The writer's answer: the latest commit, as `Commit` carries it, and how many
    /// `Items` messages hold the marker map at that revision.
    State {
        voters: u64,
        parts: u8,
        value: Decision,
    },
    /// Part `.0` (from 1) of the marker map at this message's revision and ballot: the
    /// latest edit of each item, a create or a tombstone.
    Items(u8, Vec<MarkerEdit>),
}

/// The edits of one `Items` message, as text, stay within this many bytes, so the frame
/// fits the 1,200-byte payload with a full-size envelope.
pub const ITEMS_TEXT: usize = 800;

/// Revision is the slot being voted on, or the committed revision for heartbeats and sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
    /// Nonzero only for the durable shared-object protocol.
    pub marker_limit: u8,
    /// Zero selects the original fixed protocol. Otherwise index modulo cells
    /// identifies a member's cell in the guarded replacement experiment.
    pub cells: u8,
    pub session: u32,
    pub sender: u32,
    pub revision: u64,
    pub ballot: u64,
    pub action: Action,
    pub time_us: i64,
}

impl Decision {
    fn detail(&self) -> String {
        let roster = self
            .roster
            .iter()
            .map(|id| format!("{id:08x}"))
            .collect::<String>();
        let suffix = if self.seats == 31 {
            String::new()
        } else {
            format!(",{}", self.seats)
        };
        let change = self.edit.map_or_else(String::new, |op| format!("/{op}"));
        format!(
            "{},{},{},{},{}{suffix}{change}",
            self.term,
            self.epoch,
            u8::from(self.closed),
            self.departed,
            roster
        )
    }

    fn parse(text: &str) -> Result<Self, DecodeError> {
        let (text, edit) = match text.split_once('/') {
            Some((header, delta)) => (header, Some(delta.parse()?)),
            None => (text, None),
        };
        let mut parts = text.splitn(5, ',');
        let mut next = || parts.next().ok_or_else(invalid);
        let term = number(next()?, "writer term")?;
        let epoch = number(next()?, "membership epoch")?;
        let closed = match next()? {
            "1" => true,
            "0" => false,
            _ => return Err(invalid()),
        };
        let departed = number(next()?, "departure mask")?;
        let tail = next()?;
        let (ids, seats) = match tail.split_once(',') {
            Some((ids, mask)) => (ids, number::<u64>(mask, "seat mask")?),
            None => (tail, 31),
        };
        if seats.count_ones() != 5 {
            return Err(invalid());
        }
        if !(40..=512).contains(&ids.len())
            || ids.len() % 8 != 0
            || !ids.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        let roster = (0..ids.len())
            .step_by(8)
            .map(|i| super::hex8(&ids[i..i + 8], "roster UID"))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            edit,
            seats,
            term,
            epoch,
            closed,
            departed,
            roster,
        })
    }
}

fn invalid() -> DecodeError {
    DecodeError::Malformed("invalid authority message".into())
}

impl Action {
    fn detail(&self) -> String {
        match self {
            Self::Check(n) => format!("q:{n}"),
            Self::Current(serial, tokens) => format!(
                "r:{serial}:{}",
                tokens
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Self::Request(op) => format!("o:{op}"),
            Self::Heartbeat(n) => format!("h:{n}"),
            Self::Probe => "p".into(),
            Self::Support => "s".into(),
            Self::Prepare => "r".into(),
            Self::Promise(None) => "v".into(),
            Self::Promise(Some((b, d))) => format!("v:{b}:{}", d.detail()),
            Self::Accept(d) => format!("a:{}", d.detail()),
            Self::Accepted => "k".into(),
            Self::Commit { voters, value } => format!("c:{voters}:{}", value.detail()),
            Self::Sync => "q".into(),
            Self::Installed => "j".into(),
            Self::Install(d) => format!("n:{}", d.detail()),
            Self::Present => "i".into(),
            Self::Fetch => "f".into(),
            Self::Refetch(parts) => format!("g:{parts}"),
            Self::State {
                voters,
                parts,
                value,
            } => format!("t:{voters}:{parts}:{}", value.detail()),
            Self::Items(part, edits) => format!(
                "m:{part}:{}",
                edits
                    .iter()
                    .map(MarkerEdit::to_string)
                    .collect::<Vec<_>>()
                    .join(";")
            ),
        }
    }

    pub(super) fn parse(text: &str) -> Result<Self, DecodeError> {
        match text {
            "p" => Ok(Self::Probe),
            "s" => Ok(Self::Support),
            "r" => Ok(Self::Prepare),
            "v" => Ok(Self::Promise(None)),
            "k" => Ok(Self::Accepted),
            "q" => Ok(Self::Sync),
            "j" => Ok(Self::Installed),
            "i" => Ok(Self::Present),
            "f" => Ok(Self::Fetch),
            _ => {
                let (kind, tail) = text.split_once(':').ok_or_else(invalid)?;
                match kind {
                    "q" => Ok(Self::Check(number(tail, "boot token")?)),
                    "r" => {
                        let (serial, list) = tail.split_once(':').ok_or_else(invalid)?;
                        if list.split(',').count() > 32 {
                            return Err(invalid());
                        }
                        let tokens = list
                            .split(',')
                            .map(|token| number(token, "boot token"))
                            .collect::<Result<_, _>>()?;
                        Ok(Self::Current(number(serial, "heartbeat serial")?, tokens))
                    }
                    "o" => Ok(Self::Request(tail.parse()?)),
                    "g" => Ok(Self::Refetch(number(tail, "parts")?)),
                    "t" => {
                        let mut fields = tail.splitn(3, ':');
                        let mut next = || fields.next().ok_or_else(invalid);
                        let voters = number(next()?, "voters")?;
                        let parts = number(next()?, "parts")?;
                        let value = Decision::parse(next()?)?;
                        if parts > 50 {
                            return Err(invalid());
                        }
                        Ok(Self::State {
                            voters,
                            parts,
                            value,
                        })
                    }
                    "m" => {
                        let (part, list) = tail.split_once(':').ok_or_else(invalid)?;
                        let part = number(part, "part")?;
                        if !(1..=50).contains(&part) || list.split(';').count() > 50 {
                            return Err(invalid());
                        }
                        let edits = list.split(';').map(str::parse).collect::<Result<_, _>>()?;
                        Ok(Self::Items(part, edits))
                    }
                    "h" => Ok(Self::Heartbeat(number(tail, "heartbeat serial")?)),
                    "n" => Ok(Self::Install(Decision::parse(tail)?)),
                    "a" => Ok(Self::Accept(Decision::parse(tail)?)),
                    "v" | "c" => {
                        let (n, d) = tail.split_once(':').ok_or_else(invalid)?;
                        let value = Decision::parse(d)?;
                        if kind == "v" {
                            Ok(Self::Promise(Some((number(n, "prior ballot")?, value))))
                        } else {
                            Ok(Self::Commit {
                                voters: number(n, "voters")?,
                                value,
                            })
                        }
                    }
                    _ => Err(invalid()),
                }
            }
        }
    }
}

pub(super) fn encode(m: &Authority) -> Vec<u8> {
    let mut fields = vec![
        ("s", format!("{:08x}", m.session)),
        ("sd", format!("{:08x}", m.sender)),
        ("r", m.revision.to_string()),
        ("b", m.ballot.to_string()),
        ("a", m.action.detail()),
    ];
    if m.cells != 0 {
        fields.push(("cells", m.cells.to_string()));
    }
    if m.marker_limit > 0 {
        fields.push(("limit", m.marker_limit.to_string()));
    }
    tak(Envelope {
        kind: if m.marker_limit > 0 {
            "t-x-ar-v3"
        } else if m.cells == 0 {
            "t-x-ar-v"
        } else {
            "t-x-ar-v2"
        },
        uid: format!("{:08x}.v.{:08x}", m.session, m.sender),
        time_us: m.time_us,
        stale_us: m.time_us.saturating_add(1_000_000),
        how: "m-g",
        xml: element("arv", &fields),
        callsign: None,
        platform: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode, Draft};
    #[test]
    fn authority_roundtrips_with_full_roster() {
        let d = Decision {
            edit: None,
            seats: (1 << 63) | 15,
            term: 129,
            epoch: 2,
            closed: false,
            departed: 1,
            roster: (0..64).collect(),
        };
        for a in [
            Action::Heartbeat(12),
            Action::Probe,
            Action::Support,
            Action::Prepare,
            Action::Promise(None),
            Action::Promise(Some((129, d.clone()))),
            Action::Accept(d.clone()),
            Action::Accepted,
            Action::Commit {
                voters: (1 << 63) | 6,
                value: d.clone(),
            },
            Action::Sync,
            Action::Present,
            Action::Install(d.clone()),
            Action::Installed,
            Action::Fetch,
            Action::Refetch((1 << 49) | 5),
            Action::State {
                voters: (1 << 63) | 6,
                parts: 50,
                value: d.clone(),
            },
        ] {
            let m = Draft::Authority(Authority {
                marker_limit: 0,
                cells: 8,
                session: 42,
                sender: 2,
                revision: 3,
                ballot: 194,
                action: a,
                time_us: 1_794_577_632_000_000,
            });
            let wire = encode(&m);
            assert!(wire.len() <= 1200);
            assert_eq!(decode(&wire), Ok(m));
        }
        for malformed in [
            "",
            "p:x",
            "h:",
            "a:1,0,0,1,xyz",
            "v:1:2,3,4,5,6",
            "c:256:1,2,0,0,abc",
            "f:1",
            "t:7:51:1,2,0,0,0000000100000002000000030000000400000005",
            "m:0:1.1.1",
            "m:1:",
        ] {
            assert!(Action::parse(malformed).is_err());
        }
    }

    #[test]
    fn full_size_object_frames_fit_the_payload_budget() {
        let op = MarkerEdit {
            actor: 63,
            item: ItemId {
                owner: 63,
                sequence: i64::MAX,
            },
            point: Some(MarkerPoint {
                frame: u32::MAX,
                xyz_mm: [i32::MIN; 3],
                style: u16::MAX,
            }),
        };
        let d = Decision {
            edit: Some(op),
            seats: (1 << 63) | 15,
            term: u64::MAX - 64,
            epoch: u32::MAX,
            closed: false,
            departed: (1 << 62),
            roster: (0..64).collect(),
        };
        for action in [
            Action::Request(op),
            Action::Request(MarkerEdit {
                actor: 0,
                point: None,
                ..op
            }),
            Action::Check(u64::MAX),
            Action::Current(u64::MAX, vec![u64::MAX; 32]),
            Action::Promise(Some((u64::MAX - 1, d.clone()))),
            Action::Accept(d.clone()),
            Action::Commit {
                voters: (1 << 63) | 6,
                value: d.clone(),
            },
            Action::State {
                voters: (1 << 63) | 6,
                parts: 50,
                value: d,
            },
            // As many full-size edits as the text budget holds.
            Action::Items(50, vec![op; ITEMS_TEXT / (op.to_string().len() + 1)]),
        ] {
            let m = Draft::Authority(Authority {
                marker_limit: 50,
                cells: 8,
                session: 42,
                sender: 63,
                revision: u64::MAX,
                ballot: u64::MAX,
                action,
                time_us: 1_794_577_632_000_000,
            });
            let wire = encode(&m);
            assert!(wire.len() <= 1200, "{} bytes", wire.len());
            assert_eq!(decode(&wire), Ok(m));
        }
        for invalid in [
            "64.1.1",
            "2.1.1.2.3.4.5.6",
            "1.1.0",
            "1.1.2.3",
            "1.1.2.3.4.5.6.7.8",
        ] {
            assert!(invalid.parse::<MarkerEdit>().is_err());
        }
    }
}
