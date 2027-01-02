//! The application interface: the HICD's calls, indications and refusal codes as Rust types.
//!
//! This module is an interface for review. Nothing implements `Calls` yet. `session` answers
//! six of the calls directly (join, admit, leave, close, place, delete) and raises eight of
//! the indications; `ar_device` issues the calls and drains the indications.
//!
//! The rules it follows (HICD section 2):
//!
//!   * A call returns at once, `Ok` or a `Refusal`. It never blocks and never waits on the
//!     network. The network effect follows and reports back through an `Indication`.
//!   * A refusal is not an indication: the caller learns it from the return value.
//!   * The core owns time. The 90 Hz send opportunities and the ledger do not depend on the
//!     caller's frame rate, so a game and an event-driven plugin use the same calls.
//!   * The core carries no game words. An urgent input is a payload the core does not read.
//!
//! Each item below names its HICD section and its status there. "Built" means `session` holds
//! the logic today; "not built" means no code exists.

use std::fmt;

pub use cot_draft::ItemId;

/// A session's identifier: eight hex digits on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub u32);

/// A device's identifier: eight hex digits on the wire. It names a candidate before it holds
/// a roster index, and the leader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Uid(pub u32);

/// A roster index. The founder holds 0; indices are never reused (R16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MemberIndex(pub u32);

/// A cell, numbered from 0 in order of creation. A session holds at most `MAX_CELLS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub u8);

/// A marker: its creator's roster index and the event sequence that created it.
pub type MarkerId = ItemId;

/// UTC microseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcMicros(pub i64);

/// A WGS-84 position: degrees, degrees, meters above the ellipsoid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
}

/// Players in a session of the cell profile (Decided 30 December 2026).
pub const MAX_PLAYERS: u32 = 64;
/// The two profiles (Decided 1 January 2027; HICD 4.11). A single group keeps one leader
/// for the session's life and holds this many players:
pub const GROUP_PLAYERS: std::ops::RangeInclusive<u32> = 2..=8;
/// The cell profile replaces its leader by vote (`Session::with_succession`) and needs its
/// five voting seats filled, so it holds this many:
pub const CELL_PLAYERS: std::ops::RangeInclusive<u32> = 5..=MAX_PLAYERS;
/// Cells in a session (Decided 30 December 2026).
pub const MAX_CELLS: u8 = 8;
/// Members in a cell (configuration Decided; the limit itself Proposed, HICD D-21).
pub const MAX_CELL_MEMBERS: u32 = 8;
/// Retained items, live markers and tombstones together (Decided; kept at 64 players).
pub const MARKER_CAP: usize = 50;

/// Declares `Refusal` from one table, so each code is written once: its Rust name, the name
/// the HICD gives it, and what it means.
macro_rules! refusals {
    ($($(#[$meaning:meta])* $variant:ident = $code:literal,)*) => {
        /// Why a call was refused. One shared set (HICD section 2), so an application handles
        /// each the same way whichever call returned it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Refusal {
            $($(#[$meaning])* $variant,)*
        }

        impl Refusal {
            /// Every code, in the HICD's order.
            pub const ALL: &'static [Refusal] = &[$(Refusal::$variant,)*];

            /// The code as the HICD writes it.
            pub fn code(self) -> &'static str {
                match self {
                    $(Refusal::$variant => $code,)*
                }
            }
        }
    };
}

refusals! {
    /// Only the leader may make this call.
    NotLeader = "NOT_LEADER",
    /// The caller is not a member of the session.
    NotMember = "NOT_MEMBER",
    /// The session has closed.
    SessionClosed = "SESSION_CLOSED",
    /// The session already holds its capacity of players.
    RosterFull = "ROSTER_FULL",
    /// The device does not speak TAK version 1 with extension 8206.
    Capability = "CAPABILITY",
    /// The leader has not been heard, so no one can answer.
    LeaderAbsent = "LEADER_ABSENT",
    /// The caller's controls are still locked after its join.
    NotReady = "NOT_READY",
    /// The session already holds its 50 retained items.
    MarkerCap = "MARKER_CAP",
    /// No live marker has that identifier.
    UnknownMarker = "UNKNOWN_MARKER",
    /// The bandwidth ledger has no room for the frame now.
    LedgerFull = "LEDGER_FULL",
    /// The call came too late to take effect, as an extension after the end time.
    TooLate = "TOO_LATE",
    /// The session already holds its eight cells.
    CellLimit = "CELL_LIMIT",
    /// The cell already holds its eight members.
    CellFull = "CELL_FULL",
    /// No cell has that number.
    UnknownCell = "UNKNOWN_CELL",
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl Refusal {
    /// What the code means and where to look, in a sentence. The code tells an interface
    /// what to show; a `Diagnostic` with this refusal tells a developer what happened.
    pub fn meaning(self) -> &'static str {
        match self {
            Refusal::NotLeader => {
                "only the leader (in a cell session, the current writer) may make this call"
            }
            Refusal::NotMember => "this device holds no roster index in the session",
            Refusal::SessionClosed => "the session has closed and accepts nothing more",
            Refusal::RosterFull => "the session already holds its capacity of present members",
            Refusal::Capability => {
                "a device, a size or an argument does not fit what the session can take"
            }
            Refusal::LeaderAbsent => "the leader has not been heard, so nobody can answer",
            Refusal::NotReady => "the control is locked for now and unlocks without a new call",
            Refusal::MarkerCap => "markers and tombstones together have reached the marker cap",
            Refusal::UnknownMarker => "the session holds no live marker with that identifier",
            Refusal::LedgerFull => "the rolling second has no room for this traffic",
            Refusal::TooLate => "the moment for this call has passed",
            Refusal::CellLimit => "the session already has its eight cells",
            Refusal::CellFull => "the cell already holds eight members",
            Refusal::UnknownCell => "the session has no cell with that number",
        }
    }
}

/// Something a developer should know: a call the library refused, a frame it could not
/// send, a wait that ran out, or a setting that cannot work. `message` says what happened
/// with the numbers behind it and names the setting to change, so nobody has to guess.
/// Drain them with `Transport::take_diagnostics` (or `Session::take_diagnostics`) and log
/// them; they are for the developer, never for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// When, on the caller's clock; 0 before the first opportunity.
    pub t_ns: u64,
    /// The code the call returned, when a call was refused.
    pub refusal: Option<Refusal>,
    /// A short fixed name for the occurrence, to count or filter by: the call's name for a
    /// refusal (`admit_join`), else what happened (`frames_deferred`, `round_timeout`).
    pub what: &'static str,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.t_ns as f64 * 1e-9;
        match self.refusal {
            Some(refusal) => write!(
                f,
                "[{seconds:.3} s] {} -> {refusal}: {}",
                self.what, self.message
            ),
            None => write!(f, "[{seconds:.3} s] {}: {}", self.what, self.message),
        }
    }
}

/// A reason the application supplies and the core carries without reading it (`refuse_join`,
/// `close_session`, `remove_member`, `refuse_cell_change`). Its values are not yet ruled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reason(pub u16);

/// Why a session ended (`on_session_dissolved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dissolved {
    /// The leader closed it.
    Closed,
    /// Its end time passed without an extension (HICD D-03, Proposed).
    Expired,
    /// This device lost the session.
    Lost,
}

/// How a marker changed (`on_marker_changed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerChange {
    Created,
    Edited,
    Deleted,
}

/// Who may join a cell-profile session after its start (HICD 4.13, Decided 1 January 2027).
/// A returning member is admitted under every policy. None of them authenticates anyone:
/// a device declares its own identifier, and access control belongs to the radio and TAK.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdmissionPolicy {
    /// Returning members only.
    Closed,
    /// Also any device a present member sponsors.
    #[default]
    Sponsored,
    /// Any device that asks, up to capacity.
    Open,
}

impl AdmissionPolicy {
    /// The policy's letter in the record that starts a cell session.
    pub fn code(self) -> char {
        match self {
            AdmissionPolicy::Closed => 'c',
            AdmissionPolicy::Sponsored => 's',
            AdmissionPolicy::Open => 'o',
        }
    }

    /// The policy a letter names.
    pub fn from_code(code: char) -> Option<Self> {
        [Self::Closed, Self::Sponsored, Self::Open]
            .into_iter()
            .find(|policy| policy.code() == code)
    }
}

/// What this device may do now (HICD 4.15). There is one set, and `Session::capabilities`
/// derives it on each call from membership, the phase, catch-up and storage health, so it
/// cannot drift from the session. Every public call checks the same facts and refuses,
/// with a diagnostic, before it numbers, queues or charges anything. A change in either
/// direction raises `on_capabilities_changed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Send this device's avatar state and presence: a play-ready member, lobby included.
    pub publish_pose: bool,
    /// `send_input`: a play-ready member once the match has started. A lobby locks it.
    pub send_input: bool,
    /// Show the shared markers: the match has started and this device's marker set or
    /// map is confirmed complete.
    pub show_markers: bool,
    /// Place or delete a marker, or request one in a shared-objects session.
    pub edit_markers: bool,
    /// `admit_join`: the party leader in a lobby, the leader or writer after it.
    pub admit: bool,
    /// `sponsor_join`: a play-ready member of a started session with the sponsored policy.
    pub sponsor: bool,
    /// `start_match`: the party leader, while the session is a lobby.
    pub start_match: bool,
}

impl Capabilities {
    /// The names of the capabilities held, for a log line.
    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.publish_pose, "publish_pose"),
            (self.send_input, "send_input"),
            (self.show_markers, "show_markers"),
            (self.edit_markers, "edit_markers"),
            (self.admit, "admit"),
            (self.sponsor, "sponsor"),
            (self.start_match, "start_match"),
        ]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect()
    }
}

/// The three counts behind an admission (HICD 4.17). A session issues at most 64 roster
/// indices in its life and never reuses one, so a session can be far from full and still
/// closed to every new device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seats {
    /// Members present now, and the most that may be.
    pub present: u32,
    pub capacity: u32,
    /// Roster indices issued so far, to members present and departed, and those left.
    pub issued: u32,
    pub indices_left: u32,
    /// Departed members that could return now, and devices never seen that could join.
    pub open_to_returning: u32,
    pub open_to_new: u32,
}

/// Why a candidate is not admitted yet, as the leader or writer told it (HICD 4.17). The
/// candidate keeps asking once a second; whether to go on waiting is the application's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinWait {
    /// Every seat the capacity allows is taken. A departure frees one.
    RosterFull { capacity: u32 },
    /// The session has issued all 64 indices. Only a returning member can enter it now:
    /// start or find another session.
    IndicesSpent,
    /// The admission policy is closed: returning members only.
    Closed,
    /// The policy is sponsored and no present member has vouched yet: ask one to.
    NeedsSponsor,
    /// This device does not advertise TAK version 1 with the extension.
    Incapable,
    /// Nobody has answered for this long: out of range, another session, or no writer.
    NoAnswer { waited_ms: u32 },
}

/// How a party leader's device judges a lobby ready to start (HICD 4.12). Proposed values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartRule {
    /// The share of the other members each member must report hearing, 0 to 1.
    pub coverage: f32,
    /// How long after the roster last changed the reports are watched before they count.
    pub observe_ns: u64,
    /// After this long the lobby is called ready whatever was reported: the fallback.
    pub timeout_ns: u64,
}

impl Default for StartRule {
    fn default() -> Self {
        StartRule {
            coverage: 1.0,
            observe_ns: 1_000_000_000,
            timeout_ns: 5_000_000_000,
        }
    }
}

/// A lobby's hearing coverage at the current roster epoch (HICD 4.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LobbyStatus {
    pub members: u32,
    /// Members with a current report, the party leader's own count included.
    pub reported: u32,
    /// Members that report hearing at least `needed` others.
    pub heard_enough: u32,
    pub needed: u32,
    /// The lowest count any member reported.
    pub least_heard: Option<u32>,
    /// The age of the oldest report held.
    pub oldest_report_ns: Option<u64>,
    /// Since the roster last changed.
    pub waited_ns: u64,
    /// The start rule is met, by the reports or, if `fallback`, by its timeout alone.
    pub ready: bool,
    pub fallback: bool,
}

/// What stands between now and sending a roster or start record (HICD 4.12): a host paces
/// its admissions by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pacing {
    /// Bits of the rolling second still unspent.
    pub free_bits: u64,
    /// One roster record with all its copies, charged as sent, in bits; 0 before the first.
    pub record_bits: u64,
    /// Urgent copies waiting, in bits.
    pub queued_bits: u64,
    /// How long until one more record's copies fit beside what is queued; 0 means now.
    pub admit_wait_ns: u64,
    /// Frames the ledger made wait at least once, and the times it refused one.
    pub frames_delayed: u64,
    pub deferrals: u64,
}

/// The writer's office as one device sees it (HICD 4.16). `local_writer` is that device's
/// own belief and proves nothing: during a handover two devices can hold it at once, in
/// different terms, until the old writer learns of the election. Judge a change by its
/// committed revision (`Outcome`, `on_roster_changed`), never by this flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthorityView {
    /// The writer of the last decision this device holds, and its term.
    pub writer: Uid,
    pub term: u64,
    /// The roster epoch and the revision of that decision.
    pub epoch: u32,
    pub revision: u64,
    /// This device believes it is the writer.
    pub local_writer: bool,
    /// How old this device's evidence of a working majority is, in nanoseconds. For the
    /// writer: since a majority of voters last answered one of its rounds or, with
    /// rotating voters, was last heard present. For anyone else: since the writer's last
    /// heartbeat. None if it has none yet. Evidence ages: a peer can be lost the moment
    /// after it was heard.
    pub evidence_age_ns: Option<u64>,
    /// This device is catching up: after a restart, after a seat change, or while it
    /// lacks the marker map.
    pub syncing: bool,
    /// A change this device proposed awaits its votes.
    pub change_pending: bool,
    /// False once the durable store has failed; the device is then fenced.
    pub storage_ok: bool,
}

/// A marker request a device made: to create `marker`, or to delete it. The identifier is
/// stable across retries, a writer change and a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestId {
    pub marker: MarkerId,
    pub delete: bool,
}

/// What became of a request (HICD 4.16). Only `Committed` is success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The voters have not decided. The library keeps retrying; do not ask again.
    Pending,
    /// Decided and applied, at `revision` when this device saw the commit itself.
    Committed { revision: Option<u64> },
    /// The voters will not apply it: the cap was filled first, or the marker to delete
    /// was never live.
    Refused,
    /// This device left, or the session closed, before it learned the decision. The
    /// request may have been committed: ask `request_outcome` again once the device is
    /// back and its map is confirmed, and never repeat a create blindly.
    Unknown,
}

/// The durable store's write cost (HICD 4.16): every write runs inside the send path and
/// a vote waits for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageTiming {
    pub writes: u64,
    /// Total time in the data file's sync and in the directory's sync, nanoseconds.
    pub file_sync_ns: u64,
    pub dir_sync_ns: u64,
    /// The longest single write, start to finish.
    pub worst_write_ns: u64,
}

/// How a cell session keeps its shared state (HICD 4.14, Decided 2 January 2027).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellMode {
    /// Every device keeps a durable store, the voters rotate as members come and go, and
    /// a marker is a request the voters order (`request_marker`, `request_tombstone`).
    #[default]
    SharedObjects,
    /// The vote alone, with nothing kept: a device that restarts rejoins as a newcomer, and
    /// markers go out unvoted (`place_marker`), so two devices can both fill the last slot.
    Volatile,
}

/// Which session a lobby becomes at `start_match` (HICD 4.11, Decided 1 January 2027).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// `GROUP_PLAYERS` in one group; the party leader stays leader for the session's life.
    SingleGroup,
    /// `CELL_PLAYERS` in cells; no person leads, and the voters replace the writer.
    Cell,
}

/// What the display does with a member's avatar (`on_member_freshness`; display only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Fresh,
    /// Silent for 1 s: gray the avatar.
    Stale,
    /// Silent for 10 s: hide it.
    Hidden,
}

/// The leader's answer to a join request (`on_admission`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Admitted { index: MemberIndex, cell: CellId },
    Refused(Reason),
}

/// The leader's answer on a change of cell (`on_cell_assignment`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellAssignment {
    Assigned,
    Refused(Reason),
}

/// One cell and its members, as the session record lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub id: CellId,
    pub members: Vec<MemberIndex>,
}

/// One roster entry. A departed member stays listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    pub index: MemberIndex,
    pub uid: Uid,
    pub departed: bool,
}

/// What the networking model tells the application (HICD section 6). Each is raised on the
/// device that must act or know.
#[derive(Clone, Debug, PartialEq)]
pub enum Indication {
    /// Leader: a candidate asks to join. Proposed. Built.
    JoinRequest { candidate: Uid },
    /// Candidate: the leader's answer. Decided (R14). Built, admission only: a refusal has
    /// no wire form yet.
    Admission(Admission),
    /// New member: play-ready. Its avatar state goes out, and in a started session its
    /// inputs and every control but the marker controls unlock; in a lobby the inputs wait
    /// for the start (`CapabilitiesChanged`). Decided (D-05). Built.
    JoinReady,
    /// New member: the marker controls unlock. Decided (D-05). Built.
    MarkersReady,
    /// All members: a record revision changed the roster. Decided (R14). Built.
    RosterChanged {
        epoch: u32,
        roster: Vec<RosterEntry>,
    },
    /// All members: a member fell silent or returned. Proposed (D-04). Not built.
    MemberFreshness {
        index: MemberIndex,
        state: Freshness,
    },
    /// All members: a marker was created, edited or deleted. Decided (R18). Built, less edit.
    /// Raised on the device that placed or deleted it too.
    MarkerChanged {
        marker: MarkerId,
        change: MarkerChange,
    },
    /// Leader: five minutes before expiry, then each minute. Decided (R15). Not built.
    ExpiryWarning { minutes_left: u32 },
    /// All members: the end time nears. Proposed (D-01). Not built.
    SessionCountdown { seconds_left: u32 },
    /// All members: a new writer was confirmed in automatic mode. Manual D-06 stays open.
    LeadershipChanged { leader: Uid },
    /// Candidate: why it is not admitted yet, told when the reason changes. Proposed
    /// (HICD 4.17). Built.
    JoinWaiting(JoinWait),
    /// All members: few roster indices remain; raised at eight and at each one after.
    /// Proposed (HICD 4.17). Built.
    RosterIndicesLow { left: u32 },
    /// The requester: its marker request was decided, or its outcome became unknown.
    /// Proposed (HICD 4.16). Built.
    RequestOutcome {
        request: RequestId,
        outcome: Outcome,
    },
    /// This device: what it may do changed, by a gain or a loss. The match start shows
    /// here as `send_input` gained. Proposed (HICD 4.15). Built.
    CapabilitiesChanged {
        before: Capabilities,
        now: Capabilities,
    },
    /// All members: close, expiry, or a lost session. Decided (R14, R15). Built, close only.
    SessionDissolved(Dissolved),
    /// All members: a cell was added or a cell's members changed. Proposed (D-19). Not built.
    CellsChanged { cells: Vec<Cell> },
    /// Leader: a member asks to change cell. Proposed (D-20). Not built.
    CellChangeRequest { member: MemberIndex, cell: CellId },
    /// The member concerned: the leader assigned it or refused its request. Proposed (D-20).
    CellAssignment {
        cell: CellId,
        result: CellAssignment,
    },
    /// The mover: its inputs have switched to the new cell. Proposed (D-22). Not built.
    CellChanged { cell: CellId },
}

impl Indication {
    /// The HICD's name for this indication.
    pub fn name(&self) -> &'static str {
        match self {
            Indication::JoinRequest { .. } => "on_join_request",
            Indication::Admission(_) => "on_admission",
            Indication::JoinReady => "on_join_ready",
            Indication::CapabilitiesChanged { .. } => "on_capabilities_changed",
            Indication::RequestOutcome { .. } => "on_request_outcome",
            Indication::JoinWaiting(_) => "on_join_waiting",
            Indication::RosterIndicesLow { .. } => "on_roster_indices_low",
            Indication::MarkersReady => "on_markers_ready",
            Indication::RosterChanged { .. } => "on_roster_changed",
            Indication::MemberFreshness { .. } => "on_member_freshness",
            Indication::MarkerChanged { .. } => "on_marker_changed",
            Indication::ExpiryWarning { .. } => "on_expiry_warning",
            Indication::SessionCountdown { .. } => "on_session_countdown",
            Indication::LeadershipChanged { .. } => "on_leadership_changed",
            Indication::SessionDissolved(_) => "on_session_dissolved",
            Indication::CellsChanged { .. } => "on_cells_changed",
            Indication::CellChangeRequest { .. } => "on_cell_change_request",
            Indication::CellAssignment { .. } => "on_cell_assignment",
            Indication::CellChanged { .. } => "on_cell_changed",
        }
    }
}

/// Where the core delivers indications. One method, so a binding for another language wraps
/// it in a callback or drains it into a queue the application polls.
pub trait Indications {
    /// Called once for each indication, in the order they were raised.
    fn indication(&mut self, indication: Indication);
}

/// The HICD's eighteen controls (sections 4 and 5). Every call returns at once.
pub trait Calls {
    // Leader controls (HICD section 4).

    /// 4.1. Any device not in a session; it becomes leader at index 0 and the first member of
    /// cell 0. `capacity` lies in `GROUP_PLAYERS` or `CELL_PLAYERS`, by profile. Built for one
    /// group; cell 0 not built. Not yet enforced: the session takes its capacity from its config.
    fn create_session(&mut self, end_time: UtcMicros, capacity: u32) -> Result<SessionId, Refusal>;

    /// 4.2, 4.12. The party leader ends the lobby, choosing the profile and, for a cell
    /// session, the policy for later joins. Built as `Session::start_match`.
    fn start_match(&mut self, profile: Profile, policy: AdmissionPolicy) -> Result<(), Refusal>;

    /// 4.3. With no cell named, the lowest-numbered cell with room. Built as
    /// `Session::admit_join`, without cells: the only cell is 0.
    fn admit_join(&mut self, candidate: Uid, cell: Option<CellId>) -> Result<MemberIndex, Refusal>;

    /// 4.3. Not built.
    fn refuse_join(&mut self, candidate: Uid, reason: Reason) -> Result<(), Refusal>;

    /// 4.4. Not built.
    fn extend_session(&mut self, new_end_time: UtcMicros) -> Result<(), Refusal>;

    /// 4.5. Built as `Session::close_session`; the reason is not carried.
    fn close_session(&mut self, reason: Reason) -> Result<(), Refusal>;

    /// 4.6. Open (D-06). Not built.
    fn transfer_leadership(&mut self, member: MemberIndex) -> Result<(), Refusal>;

    /// 4.7. Open (D-07). Not built.
    fn remove_member(&mut self, member: MemberIndex, reason: Reason) -> Result<(), Refusal>;

    /// 4.8. Proposed (D-19). Not built.
    fn create_cell(&mut self) -> Result<CellId, Refusal>;

    /// 4.9. The member then changes cell on hearing. Proposed (D-20). Not built.
    fn assign_cell(&mut self, member: MemberIndex, cell: CellId) -> Result<(), Refusal>;

    /// 4.10. Proposed (D-20). Not built.
    fn refuse_cell_change(&mut self, member: MemberIndex, reason: Reason) -> Result<(), Refusal>;

    // Member controls (HICD section 5).

    /// 5.1. Built as `Session::request_join`.
    fn request_join(&mut self, session: SessionId) -> Result<(), Refusal>;

    /// 5.2. Needs `MarkersReady`. Built as `Session::may_place`; the label is not carried yet.
    fn place_marker(&mut self, position: Position, label: &str) -> Result<MarkerId, Refusal>;

    /// 5.3. Needs `MarkersReady`. Built as `Session::delete_marker`.
    fn delete_marker(&mut self, marker: MarkerId) -> Result<(), Refusal>;

    /// 5.4. Open (D-08). Not built.
    fn edit_marker(
        &mut self,
        marker: MarkerId,
        position: Option<Position>,
        label: Option<&str>,
    ) -> Result<(), Refusal>;

    /// 5.5. Built as `Session::leave_session`.
    fn leave_session(&mut self) -> Result<(), Refusal>;

    /// 5.7. Proposed (D-20). Not built.
    fn request_cell_change(&mut self, cell: CellId) -> Result<(), Refusal>;

    /// 4.13. Any present member vouches for a candidate that has asked to join; the
    /// writer's device then admits it. Cell profile, sponsored policy. Built as
    /// `Session::sponsor_join`.
    fn sponsor_join(&mut self, candidate: Uid) -> Result<(), Refusal>;
}

/// A pose in the mission frame: position in meters, then the quaternion in w x y z order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose(pub [f64; 7]);

/// An urgent input the caller sent: its owner and the owner's event sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputId {
    pub owner: MemberIndex,
    pub sequence: i64,
}

/// What a renderer exchanges every frame. The HICD does not cover this surface (its section
/// 5.6 only lists the trigger pull), so everything here is a proposal with no document behind
/// it yet. `Transport::set_avatar` and `Transport::send_input` build it, with one difference:
/// an input carries the codec's present event fields (a pose and a position), since the ICD
/// defines no opaque payload field yet.
pub trait RealTime {
    /// The caller's newest pose and velocity. The core samples it at the state rate (15 Hz in
    /// the cell, 3 Hz to the session); calling faster costs nothing on the air.
    fn set_avatar(&mut self, pose: Pose, velocity: [f64; 3]);

    /// One urgent input: three copies on consecutive send opportunities, owed to every
    /// member inside 100 ms. The core does not read `payload`. `onset` is when the person
    /// acted. Refused with `LedgerFull` when the urgent reserve has no room, and `NotReady`
    /// before `JoinReady`.
    fn send_input(&mut self, onset: UtcMicros, payload: &[u8]) -> Result<InputId, Refusal>;
}

/// What the transport hands a renderer besides indications (HICD 5.8): drain it with
/// `Transport::take_deliveries`. Proposed, as `RealTime` is; built 2 January 2027.
///
/// Two clocks appear and must not be mixed. `sample` and `onset` are the sender's UTC, in
/// microseconds, as good as that device's clock. `received_ns` is this device's own clock,
/// the one its caller passes to `Transport::heard`. Nothing here is a display time: the
/// renderer stamps that itself. Positions are WGS-84 degrees and meters above the
/// ellipsoid; `ce` and `le` are the circular and linear error in meters as the sender
/// reported them, and 0 means the sender claimed no error, not that none was given.
#[derive(Clone, Debug, PartialEq)]
pub enum Delivery {
    /// A member's newest avatar state: at most one for each member in a drain, however
    /// many arrived, and never one older than the last delivered.
    Avatar(AvatarSample),
    /// A member's urgent input, delivered once however many copies and repairs arrived.
    Input(InputDelivery),
    /// A member's track ended: it left, or the roster dropped it. Forget its pose.
    TrackEnded {
        member: MemberIndex,
        received_ns: u64,
    },
}

/// One avatar state as heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvatarSample {
    pub member: MemberIndex,
    /// The member's identifier, when the session knows the seat.
    pub uid: Option<Uid>,
    /// Which seating `member` belongs to: 0 before a cell start reseats the members, the
    /// start record's epoch after it. Never join samples across two seatings.
    pub seating: u32,
    /// The sender's state sequence: higher is newer within one run of the sender.
    pub sequence: i64,
    /// When the sender measured the pose, its UTC.
    pub sample: UtcMicros,
    /// When this device heard it, its own clock.
    pub received_ns: u64,
    pub pose: Pose,
    /// Meters a second in the mission frame. The wire carries no angular velocity.
    pub velocity: [f64; 3],
    pub position: Position,
    pub ce: f64,
    pub le: f64,
}

/// One urgent input as heard. The wire carries a pose and a position with it and no
/// application payload (Decided 2 January 2027); `RealTime::send_input`'s opaque payload
/// stays a proposal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputDelivery {
    pub id: InputId,
    pub uid: Option<Uid>,
    pub seating: u32,
    /// When the person acted, the sender's UTC.
    pub onset: UtcMicros,
    pub received_ns: u64,
    /// The copy delivered answered a repair request of this device: it is late.
    pub repaired: bool,
    pub pose: Pose,
    pub position: Position,
    pub ce: f64,
    pub le: f64,
}

/// How much the transport holds and what it has had to discard (HICD 5.9). Every growing
/// collection has a limit; this reports where each stands. A count of discards that rises
/// means the host is not draining, or the limit is too small for the workload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Deliveries waiting for `take_deliveries`, the most that ever waited, and inputs
    /// discarded because `DELIVERIES_HELD` were already waiting.
    pub deliveries: usize,
    pub deliveries_peak: usize,
    pub deliveries_dropped: u64,
    /// Trace records waiting for `take_trace`, the peak, and records discarded at
    /// `TRACE_HELD`. A discarded `Sent` record is a frame that never reached the air.
    pub trace: usize,
    pub trace_peak: usize,
    pub trace_dropped: u64,
    /// Diagnostics waiting, and those discarded at `DIAGNOSTICS_HELD`.
    pub diagnostics: usize,
    pub diagnostics_dropped: u64,
    /// This device's own events kept for resending, and those aged out of `EVENTS_KEPT`.
    pub events_kept: usize,
    pub events_evicted: u64,
    /// The widest receive window any owner needed, and the sequences that left a window
    /// without ever arriving: inputs lost for good.
    pub receive_window_peak: usize,
    pub events_expired: u64,
    /// Urgent copies waiting for their opportunity, the peak, and the oldest's age.
    pub urgent_queued: usize,
    pub urgent_peak: usize,
    pub oldest_urgent_ns: u64,
    /// Repair requests and resends this device still owes.
    pub repairs_owed: usize,
    /// How long inputs waited between `heard` and `take_deliveries`: total, worst, count.
    pub dequeue_wait_ns: u64,
    pub dequeue_worst_ns: u64,
    pub inputs_delivered: u64,
}

/// The limits behind `Usage` (HICD 5.9). Starting points, not measurements.
pub const DELIVERIES_HELD: usize = 256;
pub const TRACE_HELD: usize = 4096;
pub const DIAGNOSTICS_HELD: usize = 256;
pub const EVENTS_KEPT: usize = 1024;
/// Sequences remembered for each owner: anything older counts as already heard, so a
/// copy that old can never become a new action.
pub const RECEIVE_WINDOW: usize = 1024;
/// Avatar samples kept for each member, for interpolation.
pub const POSE_HISTORY: usize = 32;
/// Urgent copies that may wait: past it `send_input` refuses until the queue drains.
pub const URGENT_HELD: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_codes_are_the_hicds_fourteen() {
        assert_eq!(Refusal::ALL.len(), 14);
        // Each code is its Rust name in the HICD's spelling: NotLeader is NOT_LEADER.
        for refusal in Refusal::ALL {
            let mut spelled = String::new();
            for letter in format!("{refusal:?}").chars() {
                if letter.is_uppercase() && !spelled.is_empty() {
                    spelled.push('_');
                }
                spelled.extend(letter.to_uppercase());
            }
            assert_eq!(refusal.code(), spelled);
        }
    }

    #[test]
    fn the_indications_are_the_hicds_fifteen() {
        let cell = CellId(0);
        let member = MemberIndex(1);
        let all = [
            Indication::JoinRequest { candidate: Uid(1) },
            Indication::Admission(Admission::Admitted {
                index: member,
                cell,
            }),
            Indication::JoinReady,
            Indication::MarkersReady,
            Indication::RosterChanged {
                epoch: 1,
                roster: Vec::new(),
            },
            Indication::MemberFreshness {
                index: member,
                state: Freshness::Stale,
            },
            Indication::MarkerChanged {
                marker: ItemId {
                    owner: 1,
                    sequence: 1,
                },
                change: MarkerChange::Created,
            },
            Indication::ExpiryWarning { minutes_left: 5 },
            Indication::SessionCountdown { seconds_left: 60 },
            Indication::LeadershipChanged { leader: Uid(1) },
            Indication::SessionDissolved(Dissolved::Closed),
            Indication::CellsChanged { cells: Vec::new() },
            Indication::CellChangeRequest { member, cell },
            Indication::CellAssignment {
                cell,
                result: CellAssignment::Assigned,
            },
            Indication::CellChanged { cell },
        ];
        let mut names: Vec<&str> = all.iter().map(|i| i.name()).collect();
        assert_eq!(names.len(), 15);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 15, "each indication has its own HICD name");
        assert!(names.iter().all(|name| name.starts_with("on_")));
    }
}
