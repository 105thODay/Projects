//! Experimental session authority extension. Identities are roster UIDs, except
//! for the five-bit voter mask and the low six bits of a ballot (stable roster index).
use super::{element, number, tak, DecodeError, Envelope};

/// One complete session record, independent of the ballot that carries it forward.
/// The low six bits of the writer term identify the writer. Membership has its own epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub term: u64,
    pub epoch: u32,
    pub closed: bool,
    pub departed: u64,
    pub roster: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Heartbeat(u64),
    Probe,
    Support,
    Prepare,
    Promise(Option<(u64, Decision)>),
    Accept(Decision),
    Accepted,
    Commit { voters: u8, value: Decision },
    Sync,
}

/// Revision is the slot being voted on, or the committed revision for heartbeats and sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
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
        format!(
            "{},{},{},{},{}",
            self.term,
            self.epoch,
            u8::from(self.closed),
            self.departed,
            roster
        )
    }

    fn parse(text: &str) -> Result<Self, DecodeError> {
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
        let ids = next()?;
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
            _ => {
                let (kind, tail) = text.split_once(':').ok_or_else(invalid)?;
                match kind {
                    "h" => Ok(Self::Heartbeat(number(tail, "heartbeat serial")?)),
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
    tak(Envelope {
        kind: "t-x-ar-v",
        uid: format!("{:08x}.v.{:08x}", m.session, m.sender),
        time_us: m.time_us,
        stale_us: m.time_us.saturating_add(1_000_000),
        how: "m-g",
        xml: element(
            "arv",
            &[
                ("s", format!("{:08x}", m.session)),
                ("sd", format!("{:08x}", m.sender)),
                ("r", m.revision.to_string()),
                ("b", m.ballot.to_string()),
                ("a", m.action.detail()),
            ],
        ),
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
                voters: 14,
                value: d.clone(),
            },
            Action::Sync,
        ] {
            let m = Draft::Authority(Authority {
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
        ] {
            assert!(Action::parse(malformed).is_err());
        }
    }
}
