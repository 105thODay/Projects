//! L5, the session layer, per the Network Layer ICD (sections 8.6, 8.7, 9) and the HICD.
//!
//! The default session has a fixed writer. Session::with_succession starts from an
//! agreed roster and confirms each session revision with three of five voters.
//! Durable voting disables the original marker path. With Session::shared_objects,
//! edits occupy authority revisions and a restarted peer waits for the writer
//! before exposing shared_snapshot. The barrier below applies to volatile mode.
//!
//! In volatile sessions one leader creates the session, admits candidates, readmits a returning member at its old
//! index, marks a member departed when it drops its own track, relays the retained set to every
//! newcomer (tombstones first, then markers, then a snapshot barrier) on the catch-up lane, and
//! closes the session. Every member keeps the retained set: live markers and tombstones, at most
//! `marker_cap` items together; a tombstone outranks any create for its marker.
//!
//! A newcomer unlocks in two steps (split readiness, Decided 31 December 2026). It is silent
//! until it has heard a summary at its admission epoch from every present member with a lower
//! roster index; then it is play-ready and sends. Its marker controls stay locked until it holds
//! every item the barrier lists, because each device enforces the cap from its own copy of the
//! retained set.
//!
//! The wait by index refines the R17 proposal ("a summary from every member"), which deadlocks
//! when two newcomers are admitted together: each would wait for the other's first summary.
//! Ordering the wait by roster index cannot form a cycle, since the lowest present index waits for
//! nobody. The founder keeps index 0 even after automatic succession.
//! A newcomer still waiting on summaries a full catch-up window after its admission
//! becomes play-ready anyway and says so (Proposed), so one silent member cannot hold it
//! forever. The marker lock has no time limit.
//!
//! How to read this file. The session holds no socket and reads no clock. Its caller:
//!
//!   * issues the HICD's calls (`request_join`, `admit_join`, `leave_session`, `close_session`,
//!     `may_place`, `delete_marker`), each answered at once with `Ok` or a `Refusal`;
//!   * feeds it what was heard (`on_draft`, `on_marker`, `on_summary`, `on_drop_track`);
//!   * calls `tick` every send opportunity and sends the frames it pushes to `out`;
//!   * as leader, sends the catch-up lane (`lane_next`, then `lane_sent`);
//!   * drains `take_indications` (for the application) and `take_notes` (for the log).
//!
//! Every time is nanoseconds on the caller's monotonic clock, named `t_ns`.

mod succession;
pub use succession::storage::Startup;

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use cot_draft::{
    Barrier, CatchupRequest, Draft, ItemId, JoinRequest, MarkerDelete, Phase, SessionRecord,
    AR_EXTENSION_ID,
};

use crate::api::{
    Admission, CellId, Dissolved, Indication, MarkerChange, MemberIndex, Refusal, RosterEntry, Uid,
};
use crate::ledger::Class;

/// Marker entities use local numbers from here up, inside the codec's entity stride.
pub const MARKER_LOCAL_BASE: i64 = 500_000_000;

/// What a frame carries, by the number the device's log gives it.
pub mod kind {
    /// An L7 event. A marker create is one, which is how the lane resends it.
    pub const EVENT: i32 = 0;
    /// The leader's session record.
    pub const RECORD: i32 = 10;
    /// A candidate's join request.
    pub const JOIN: i32 = 11;
    /// The snapshot barrier that ends a catch-up run.
    pub const BARRIER: i32 = 12;
    /// A newcomer's request for items it lacks.
    pub const CATCHUP_REQUEST: i32 = 13;
    /// A marker delete; kept as the marker's tombstone.
    pub const DELETE: i32 = 14;
    /// Automatic succession and quorum-confirmed session revisions.
    pub const AUTHORITY: i32 = 15;
}

const SECOND_NS: u64 = 1_000_000_000;
/// A candidate repeats its join request this often until a record admits it.
const JOIN_RETRY_NS: u64 = SECOND_NS;
/// The leader resends the record to one asker at most this often.
const RECORD_RESEND_HOLDOFF_NS: u64 = SECOND_NS / 2;
/// A newcomer repeats its catch-up request this often while it lacks items.
const CATCHUP_REQUEST_RETRY_NS: u64 = SECOND_NS;
/// The leader resends one retained item at most this often, however many ask.
const ITEM_RESEND_HOLDOFF_NS: u64 = SECOND_NS;
/// Items one catch-up request may name, so the request fits a datagram.
const MAX_REQUEST_ITEMS: usize = 40;
/// A candidate unanswered this long notes that the leader is absent, and again each such span.
const LEADER_ABSENT_NS: u64 = 10 * SECOND_NS;
/// A newcomer that hears no barrier asks for the whole set this long after one catch-up window.
const NO_BARRIER_GRACE_NS: u64 = 2 * SECOND_NS;

/// Where this device stands in the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Has not asked to join.
    #[default]
    Waiting,
    /// Asking to join; holds no index.
    Candidate,
    /// Holds an index; waiting on earlier members' summaries; sends nothing of its own.
    Admitted,
    /// Play-ready: sends its own traffic. Its marker controls unlock with `markers_ready`.
    Ready,
    /// Left the session on purpose (it may rejoin).
    Left,
    /// The leader closed the session.
    Closed,
}

impl State {
    /// The state as the run's summary spells it.
    pub fn name(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Candidate => "candidate",
            State::Admitted => "admitted",
            State::Ready => "ready",
            State::Left => "left",
            State::Closed => "closed",
        }
    }
}

/// What a device is told before it starts.
#[derive(Default)]
pub struct SessionConfig {
    /// The session's identifier; frames of any other session are ignored.
    pub session: u32,
    /// This device's identifier, eight hex digits.
    pub uid: String,
    /// This device created the session and holds index 0.
    pub leader: bool,
    /// Members present at once; the leader refuses a join beyond it.
    pub capacity: u32,
    /// Retained items, live markers and tombstones together.
    pub marker_cap: usize,
    /// The catch-up lane's rate on the leader's ledger, bits per second.
    pub catchup_bps: f64,
    /// How long a catch-up of a full retained set takes at that rate.
    pub catchup_window_ns: u64,
    /// When the session ends, UTC microseconds; carried in the record.
    pub end_us: i64,
}

/// A frame the session wants sent. An urgent frame goes out on three consecutive send
/// opportunities; any other goes out once.
pub struct Outgoing {
    /// The encoded datagram payload, shared so a relayed item is not copied.
    pub wire: Arc<Vec<u8>>,
    /// What the ledger charges it as.
    pub class: Class,
    /// One of `kind`, for the log.
    pub kind: i32,
    /// A number that tells frames of one kind apart in the log.
    pub sequence: i64,
}

impl Outgoing {
    /// Encodes a session draft into a frame.
    fn new(draft: &Draft, class: Class, kind: i32, sequence: i64) -> Outgoing {
        let wire = Arc::new(cot_draft::encode(draft));
        Outgoing {
            wire,
            class,
            kind,
            sequence,
        }
    }
}

/// One L5 occurrence, for the device's log: what happened and up to three numbers.
pub struct Note {
    pub what: &'static str,
    pub a: i64,
    pub b: i64,
    pub c: i64,
}

/// One step of a catch-up run on the leader's lane.
enum LaneItem {
    Retained(ItemId),
    Tombstone(ItemId),
    Barrier,
}

/// Tallies for the run's summary. The first five count what a leader did; the rest count what
/// this device did or heard.
#[derive(Default)]
pub struct Counters {
    pub admissions: u64,
    pub readmissions: u64,
    pub refused_joins: u64,
    pub departures_marked: u64,
    pub catchup_items_sent: u64,
    pub catchup_requests: u64,
    pub markers_placed: u64,
    pub markers_refused: u64,
    pub deletes_sent: u64,
    /// Records from a device that is not this session's leader.
    pub records_rejected: u64,
    /// Creates heard for a marker already deleted, and so ignored.
    pub creates_after_tombstone: u64,
}

/// One device's view of one session. The fields fall in five groups: what the caller reads,
/// the record, the retained set, the leader's side, and the newcomer's side.
#[derive(Default)]
pub struct Session {
    config: SessionConfig,
    pub state: State,
    pub counters: Counters,
    /// Raised since the caller last drained them.
    notes: Vec<Note>,
    indications: Vec<Indication>,
    /// `t_ns` plus this is UTC microseconds, for the time fields on the wire.
    utc_base_us: i64,

    // The latest session record: written by the leader, applied by everyone else.
    /// Present only for the opt-in fixed-voter session.
    succession: Option<succession::Succession>,
    store: Option<succession::storage::Store>,
    storage_error: Option<std::io::Error>,
    /// Founder in ordinary mode, last confirmed writer in automatic mode.
    leader_uid: Option<String>,
    /// Counts every change to the record; a member applies only a higher one.
    revision: u64,
    /// Counts every change to who is present.
    epoch: u32,
    phase: Phase,
    /// Every uid ever admitted, by roster index. Indices are never reused.
    roster: Vec<String>,
    /// Roster indices that left and have not returned.
    departed: BTreeSet<u32>,
    /// This device's roster index; `index()` hides it while the device is not a member.
    my_index: Option<i32>,

    // The retained set, each item with the bytes that created it, to relay as heard.
    markers: BTreeMap<ItemId, Arc<Vec<u8>>>,
    tombstones: BTreeMap<ItemId, Arc<Vec<u8>>>,
    /// Numbers this device's own deletes.
    delete_sequence: i64,

    // The leader's side.
    /// The catch-up run in progress, front first.
    lane: VecDeque<LaneItem>,
    /// When the lane's rate allows its next frame.
    lane_next_ns: u64,
    /// When the record was last resent to each asker; the empty key times the announcement.
    record_resent: HashMap<String, u64>,
    /// When each item was last resent on request.
    item_resent: HashMap<ItemId, u64>,
    /// Candidates whose join request awaits the leader's `admit_join`.
    pending_joins: BTreeSet<String>,

    // The newcomer's side.
    /// When the next join request is due, and when the first one went out.
    next_join_ns: u64,
    first_join_ns: Option<u64>,
    admitted_at_ns: u64,
    /// The epoch of the record that admitted this device; older summaries do not count.
    admitted_epoch: u32,
    /// Members heard at that epoch or later.
    heard_at_epoch: BTreeSet<i32>,
    /// The leader's snapshot of the retained set; the catch-up is complete against it.
    barrier: Option<Barrier>,
    next_catchup_request_ns: u64,
    /// Holds every item the barrier listed: the marker controls are unlocked.
    markers_ready: bool,
}

/// A uid's eight hex digits as a number.
fn parse_uid(text: &str) -> Option<u32> {
    (text.len() == 8)
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

impl Session {
    /// A leader starts as the session's only member, ready; anyone else starts outside it.
    pub fn new(config: SessionConfig, utc_base_us: i64) -> Session {
        let mut session = Session {
            utc_base_us,
            phase: Phase::Match,
            ..Session::default()
        };
        if config.leader {
            session.state = State::Ready;
            session.markers_ready = true;
            session.leader_uid = Some(config.uid.clone());
            session.roster.push(config.uid.clone());
            session.my_index = Some(0);
            session.revision = 1;
            session.epoch = 1;
        }
        session.config = config;
        session
    }

    // ------------------------------------------------------------------------- what the caller reads

    /// The log notes made since the last call, oldest first.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// The indications raised since the last call, oldest first (HICD section 6).
    pub fn take_indications(&mut self) -> Vec<Indication> {
        std::mem::take(&mut self.indications)
    }

    /// This device's roster index while it is a member.
    pub fn index(&self) -> Option<i32> {
        matches!(self.state, State::Admitted | State::Ready)
            .then_some(self.my_index)
            .flatten()
    }

    /// Play-ready: this device may send its own traffic (HICD `on_join_ready`).
    pub fn ready(&self) -> bool {
        self.state == State::Ready && self.phase != Phase::Closed
    }

    /// The marker controls are unlocked (HICD `on_markers_ready`).
    pub fn markers_ready(&self) -> bool {
        self.ready() && (self.objects_synced() || (self.markers_ready && self.store.is_none()))
    }

    /// Left on purpose: the caller sends this device's own track with stale before start.
    pub fn leaving_now(&self) -> bool {
        self.state == State::Left
    }

    /// The roster epoch this device holds; it sends it in every summary.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// One bit per member present now (admitted and not departed), by roster index.
    pub fn present_mask(&self) -> u64 {
        (0..self.roster.len().min(64) as u32)
            .filter(|index| !self.departed.contains(index))
            .fold(0, |mask, index| mask | (1 << index))
    }

    /// One bit per index ever admitted; retained items from any of them are accepted (R18).
    pub fn roster_mask(&self) -> u64 {
        match self.roster.len().min(64) {
            0 => 0,
            members => u64::MAX >> (64 - members),
        }
    }

    /// Live markers and tombstones together: what the cap limits.
    pub fn retained_count(&self) -> usize {
        self.object_records()
            .map_or(self.markers.len() + self.tombstones.len(), BTreeMap::len)
    }

    /// The markers a member may still delete.
    pub fn live_markers(&self) -> Vec<ItemId> {
        if let Some(items) = self.object_records() {
            if !self.markers_ready() {
                return Vec::new();
            }
            return items
                .values()
                .filter(|m| m.point.is_some())
                .map(|m| m.item)
                .collect();
        }
        self.markers.keys().copied().collect()
    }

    /// Diagnostic digest of retained state. V3 includes the complete current records
    /// in key order. Legacy sessions use FNV-1a over item names.
    pub fn digest(&self) -> String {
        if let Some(records) = self.object_records() {
            let mut crc = crc32fast::Hasher::new();
            for op in records.values() {
                crc.update(format!("{op};").as_bytes());
            }
            return format!("objects-{:08x}", crc.finalize());
        }
        let live = self.markers.keys().map(|item| format!("m{item};"));
        let dead = self.tombstones.keys().map(|item| format!("t{item};"));
        let hash = live
            .chain(dead)
            .flat_map(String::into_bytes)
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            });
        format!("{hash:016x}")
    }

    /// The run's outcome on this device, for the harness's report.
    pub fn summary(&self) -> serde_json::Value {
        let c = &self.counters;
        let live = self.object_records().map_or(self.markers.len(), |items| {
            items.values().filter(|m| m.point.is_some()).count()
        });
        serde_json::json!({
            "role": if self.config.leader { "leader" } else { "member" },
            "uid": self.config.uid,
            "leader_uid": self.leader_uid,
            "writer_term": self.writer_term(),
            "voter_mask":self.voter_mask(),
            "authority_pending": self.authority_pending(),
            "durable": self.store.is_some(),
            "authority_writes": self.authority_writes(),
            "storage_failed": self.storage_error.is_some(),
            "state": self.state.name(),
            "index": self.my_index,
            "epoch": self.epoch,
            "revision": self.revision,
            "roster": self.roster,
            "departed": self.departed,
            "live_markers":live,
            "marker_pending":self.pending_marker().is_some(),
            "markers_ready":self.markers_ready(),
            "tombstones":self.retained_count()-live,
            "retained_digest": self.digest(),
            "admissions": c.admissions,
            "readmissions": c.readmissions,
            "refused_joins": c.refused_joins,
            "departures_marked": c.departures_marked,
            "catchup_items_sent": c.catchup_items_sent,
            "catchup_requests": c.catchup_requests,
            "markers_placed": c.markers_placed,
            "markers_refused": c.markers_refused,
            "deletes_sent": c.deletes_sent,
            "records_rejected": c.records_rejected,
            "creates_after_tombstone": c.creates_after_tombstone,
        })
    }

    // ------------------------------------------------------------------------- helpers

    fn note(&mut self, what: &'static str, a: i64, b: i64, c: i64) {
        self.notes.push(Note { what, a, b, c });
    }

    /// `t_ns` as UTC microseconds, for a time field on the wire.
    fn utc(&self, t_ns: u64) -> i64 {
        self.utc_base_us + (t_ns / 1000) as i64
    }

    /// Tells the application the roster as it now stands (HICD `on_roster_changed`).
    fn roster_changed(&mut self) {
        let entry = |(index, uid): (usize, &String)| RosterEntry {
            index: MemberIndex(index as u32),
            uid: Uid(parse_uid(uid).unwrap_or(0)),
            departed: self.departed.contains(&(index as u32)),
        };
        let roster = self.roster.iter().enumerate().map(entry).collect();
        let epoch = self.epoch;
        self.indications
            .push(Indication::RosterChanged { epoch, roster });
    }

    // ------------------------------------------------------------------------- the leader

    /// The record as it now stands, to send urgently.
    fn record_out(&mut self, t_ns: u64) -> Outgoing {
        let present = self.present_mask().count_ones();
        let (revision, epoch) = (self.revision as i64, i64::from(self.epoch));
        self.note("record_sent", revision, epoch, i64::from(present));
        let record = Draft::Record(SessionRecord {
            session: self.config.session,
            leader: self.config.uid.clone(),
            revision: self.revision,
            epoch: self.epoch,
            phase: self.phase,
            end_us: self.config.end_us,
            capacity: self.config.capacity,
            marker_cap: self.config.marker_cap as u32,
            roster: self.roster.clone(),
            departed: self.departed.iter().copied().collect(),
            time_us: self.utc(t_ns),
        });
        Outgoing::new(&record, Class::Urgent, kind::RECORD, revision)
    }

    /// The leader changed who is present: a new revision and epoch, sent urgently and told to
    /// the application.
    fn roster_revision(
        &mut self,
        what: &'static str,
        index: usize,
        t_ns: u64,
        out: &mut Vec<Outgoing>,
    ) {
        self.revision += 1;
        self.epoch += 1;
        self.note(what, index as i64, i64::from(self.epoch), 0);
        out.push(self.record_out(t_ns));
        self.roster_changed();
    }

    /// Queues a catch-up run: tombstones, then markers, then the barrier. Tombstones go first
    /// so a newcomer never draws a marker that is already deleted. One run serves every
    /// newcomer; one that joins partway asks for what the barrier shows it missed.
    fn start_catchup(&mut self, t_ns: u64) {
        if self.store.is_some() || !self.lane.is_empty() {
            return;
        }
        let dead = self.tombstones.keys().copied().map(LaneItem::Tombstone);
        let live = self.markers.keys().copied().map(LaneItem::Retained);
        self.lane = dead.chain(live).chain([LaneItem::Barrier]).collect();
        self.lane_next_ns = self.lane_next_ns.max(t_ns);
        let (dead, live) = (self.tombstones.len() as i64, self.markers.len() as i64);
        self.note("catchup_started", dead, live, 0);
    }

    /// A join request heard by the leader. A present member that asks again missed the record
    /// and gets it resent; anyone else waits for the leader's `admit_join`.
    fn on_join(&mut self, request: JoinRequest, t_ns: u64, out: &mut Vec<Outgoing>) {
        if self.phase == Phase::Closed {
            return;
        }
        // Reason 1: it does not speak TAK version 1 with our extension. Reason 4: its uid is
        // not eight hex digits.
        let capable = request.tak_version >= 1 && request.extensions.contains(&AR_EXTENSION_ID);
        let (true, Some(candidate)) = (capable, parse_uid(&request.candidate)) else {
            self.counters.refused_joins += 1;
            self.note("refused_join", if capable { 4 } else { 1 }, 0, 0);
            return;
        };
        let candidate_uid = if self.succession.is_some() {
            format!("{candidate:08x}")
        } else {
            request.candidate
        };
        let known = self.roster.iter().position(|uid| *uid == candidate_uid);
        if known.is_some_and(|index| !self.departed.contains(&(index as u32))) {
            // A device still asking was not admitted when its catch-up ran, so it set those
            // frames aside: resend the record, at most twice a second, and run the catch-up
            // again.
            let last = self.record_resent.get(&candidate_uid).copied();
            if last.is_none_or(|last| t_ns >= last + RECORD_RESEND_HOLDOFF_NS) {
                self.record_resent.insert(candidate_uid, t_ns);
                if self.succession.is_some() {
                    self.repair_join(t_ns, out);
                } else {
                    out.push(self.record_out(t_ns));
                }
                self.start_catchup(t_ns);
            }
        } else if self.pending_joins.insert(candidate_uid) {
            let candidate = Uid(candidate);
            self.indications.push(Indication::JoinRequest { candidate });
        }
    }

    /// HICD 4.3 `admit_join`. Admits a candidate whose request was heard, or readmits a
    /// returning member at its old index, then starts its catch-up. Cells are not built, so
    /// the only cell is 0. A candidate with no request on hand is refused as `Capability`:
    /// its capability is unknown. A refusal clears the request; the candidate's next one,
    /// a second later, raises `JoinRequest` again.
    /// With automatic succession, Ok reserves a proposed index only. Wait for
    /// RosterChanged before treating the candidate as admitted.
    pub fn admit_join(
        &mut self,
        candidate: Uid,
        cell: Option<CellId>,
        t_ns: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<MemberIndex, Refusal> {
        if !self.config.leader {
            return Err(Refusal::NotLeader);
        }
        if self.phase == Phase::Closed {
            return Err(Refusal::SessionClosed);
        }
        if cell.is_some_and(|cell| cell != CellId(0)) {
            return Err(Refusal::UnknownCell);
        }
        let asked = |uid: &&String| parse_uid(uid) == Some(candidate.0);
        let Some(uid) = self.pending_joins.iter().find(asked).cloned() else {
            return Err(Refusal::Capability);
        };
        self.pending_joins.remove(&uid);
        let known = self.roster.iter().position(|member| *member == uid);
        if self.present_mask().count_ones() >= self.config.capacity {
            // Reason 2: a returning member found the roster full. Reason 3: a new one did.
            self.counters.refused_joins += 1;
            match known {
                Some(index) => self.note("refused_join", 2, index as i64, 0),
                None => self.note("refused_join", 3, 0, 0),
            }
            return Err(Refusal::RosterFull);
        }
        if self.succession.is_some() {
            return self.queue_admission(
                candidate.0,
                known.unwrap_or(self.roster.len()),
                t_ns,
                out,
            );
        }
        let index = match known {
            Some(index) => {
                self.departed.remove(&(index as u32));
                self.counters.readmissions += 1;
                self.roster_revision("readmitted", index, t_ns, out);
                index
            }
            None => {
                self.roster.push(uid);
                self.counters.admissions += 1;
                let index = self.roster.len() - 1;
                self.roster_revision("admitted_member", index, t_ns, out);
                index
            }
        };
        self.start_catchup(t_ns);
        Ok(MemberIndex(index as u32))
    }

    /// A member dropped its own track (HICD `leave_session`): the leader marks it departed.
    pub fn on_drop_track(&mut self, index: i32, t_ns: u64, out: &mut Vec<Outgoing>) {
        let member = self.is_leader()
            && index >= 0
            && Some(index) != self.my_index
            && (index as usize) < self.roster.len();
        if let Some(s) = self.succession.as_mut() {
            // A departing writer cannot confirm its own removal. Remember the explicit
            // drop, so the winner can propose it after takeover. Silence alone never
            // changes membership.
            if self.state == State::Ready
                && index >= 0
                && (index as usize) < self.roster.len()
                && Some(index) != self.my_index
                && !self.departed.contains(&(index as u32))
                && (member || self.leader_uid.as_ref() == self.roster.get(index as usize))
            {
                s.remember_drop(index as usize);
                if member {
                    self.flush_drops(t_ns, out);
                }
            }
            return;
        }
        if member && self.departed.insert(index as u32) {
            self.counters.departures_marked += 1;
            self.roster_revision("departure_marked", index as usize, t_ns, out);
        }
    }

    /// A newcomer asks the leader for items. Naming none asks for a whole run. Named items go
    /// to the front of the lane, each at most once a second however many ask.
    fn on_catchup_request(&mut self, request: CatchupRequest, t_ns: u64) {
        if self.store.is_some() || !self.config.leader {
            return;
        }
        if request.missing.is_empty() {
            return self.start_catchup(t_ns);
        }
        for item in request.missing {
            let last = self.item_resent.get(&item);
            if last.is_some_and(|&last| t_ns < last + ITEM_RESEND_HOLDOFF_NS) {
                continue;
            }
            if self.tombstones.contains_key(&item) {
                self.lane.push_front(LaneItem::Tombstone(item));
            } else if self.markers.contains_key(&item) {
                self.lane.push_front(LaneItem::Retained(item));
            } else {
                continue;
            }
            self.item_resent.insert(item, t_ns);
        }
        self.lane_next_ns = self.lane_next_ns.max(t_ns.saturating_sub(1));
    }

    /// The next catch-up frame due on the lane, if any; call `lane_sent` once it goes out.
    /// Items go at the lane's rate as repair; the barrier that ends a run goes urgently.
    pub fn lane_next(&mut self, t_ns: u64) -> Option<Outgoing> {
        if !self.is_leader() || t_ns < self.lane_next_ns {
            return None;
        }
        loop {
            let (item, held, kind) = match *self.lane.front()? {
                LaneItem::Tombstone(item) => (item, &self.tombstones, kind::DELETE),
                LaneItem::Retained(item) => (item, &self.markers, kind::EVENT),
                LaneItem::Barrier => {
                    let barrier = Draft::Barrier(Barrier {
                        session: self.config.session,
                        sender: self.config.uid.clone(),
                        revision: self.revision,
                        markers: self.live_markers(),
                        tombstones: self.tombstones.keys().copied().collect(),
                        time_us: self.utc(t_ns),
                    });
                    let items = self.retained_count() as i64;
                    return Some(Outgoing::new(&barrier, Class::Urgent, kind::BARRIER, items));
                }
            };
            match held.get(&item) {
                Some(wire) => {
                    return Some(Outgoing {
                        wire: wire.clone(),
                        class: Class::Repair,
                        kind,
                        sequence: item.sequence,
                    })
                }
                // Gone since it was queued: a marker deleted meanwhile, which its tombstone covers.
                None => self.lane.pop_front(),
            };
        }
    }

    /// The frame `lane_next` returned went out, costing `bits` on the ledger.
    pub fn lane_sent(&mut self, t_ns: u64, bits: u64) {
        match self.lane.pop_front() {
            Some(LaneItem::Barrier) => {
                let (live, dead) = (self.markers.len() as i64, self.tombstones.len() as i64);
                self.note("barrier_sent", live, dead, self.revision as i64);
            }
            Some(_) => {
                self.counters.catchup_items_sent += 1;
                self.lane_next_ns = t_ns + (bits as f64 / self.config.catchup_bps * 1e9) as u64;
            }
            None => {}
        }
    }

    // ------------------------------------------------------------------------- what was heard

    /// A session draft heard on the air: a record, a join or catch-up request, a barrier, or
    /// a delete. A device outside the session ignores them all.
    pub fn on_draft(&mut self, draft: Draft, wire: &[u8], t_ns: u64, out: &mut Vec<Outgoing>) {
        let outside = matches!(self.state, State::Waiting | State::Left);
        if outside || draft.session() != self.config.session {
            return;
        }
        match draft {
            Draft::Authority(m) => self.on_authority(m, t_ns, out),
            Draft::Record(_) if self.succession.is_some() => self.counters.records_rejected += 1,
            Draft::Record(record) => self.apply_record(record, t_ns),
            Draft::Join(request) if self.config.leader && request.candidate != self.config.uid => {
                self.on_join(request, t_ns, out)
            }
            Draft::Join(_) => {}
            Draft::Barrier(ref b)
                if self.succession.is_some()
                    && (Some(&b.sender) != self.leader_uid.as_ref()
                        || b.revision != self.revision) => {}
            Draft::Barrier(barrier) => self.on_barrier(barrier, t_ns),
            Draft::CatchupRequest(request) => self.on_catchup_request(request, t_ns),
            Draft::Delete(delete) => self.apply_delete(&delete, wire),
        }
    }

    /// A record from the leader. A member applies it if it is newer than the one it holds;
    /// a candidate the record lists as present becomes admitted.
    fn apply_record(&mut self, record: SessionRecord, t_ns: u64) {
        let leader = self.leader_uid.get_or_insert_with(|| record.leader.clone());
        if *leader != record.leader {
            self.counters.records_rejected += 1;
            return;
        }
        if self.config.leader || record.revision <= self.revision {
            return;
        }
        let epoch_before = self.epoch;
        self.revision = record.revision;
        self.epoch = record.epoch;
        self.phase = record.phase;
        self.roster = record.roster;
        self.departed = record.departed.into_iter().collect();
        let (revision, epoch) = (self.revision as i64, i64::from(self.epoch));
        let present = self.present_mask().count_ones();
        self.note("record_applied", revision, epoch, i64::from(present));
        if self.phase == Phase::Closed {
            if self.state != State::Closed {
                self.state = State::Closed;
                self.note("closed", revision, 0, 0);
                self.indications
                    .push(Indication::SessionDissolved(Dissolved::Closed));
            }
            return;
        }
        let mine = self.roster.iter().position(|uid| *uid == self.config.uid);
        let mine = mine.filter(|index| !self.departed.contains(&(*index as u32)));
        if let (State::Candidate, Some(index)) = (self.state, mine) {
            self.admit_self(index, t_ns);
        }
        if self.epoch != epoch_before && self.index().is_some() {
            self.roster_changed();
        }
    }

    fn admit_self(&mut self, index: usize, t_ns: u64) {
        // Admitted: forget any earlier stay's catch-up and start this one's clocks.
        self.my_index = Some(index as i32);
        self.state = State::Admitted;
        self.admitted_at_ns = t_ns;
        self.admitted_epoch = self.epoch;
        self.barrier = None;
        self.markers_ready = false;
        self.heard_at_epoch.clear();
        self.next_catchup_request_ns = t_ns + self.config.catchup_window_ns + NO_BARRIER_GRACE_NS;
        let waited = self
            .first_join_ns
            .map_or(-1, |first| t_ns.saturating_sub(first) as i64);
        self.note("admitted", index as i64, i64::from(self.epoch), waited);
        let (index, cell) = (MemberIndex(index as u32), CellId(0));
        self.indications
            .push(Indication::Admission(Admission::Admitted { index, cell }));
    }

    /// The leader's snapshot of the retained set. A newcomer keeps the first one it hears
    /// while catching up and asks at once for anything it lists and the newcomer lacks.
    fn on_barrier(&mut self, barrier: Barrier, t_ns: u64) {
        let catching_up =
            matches!(self.state, State::Admitted | State::Ready) && !self.markers_ready;
        if catching_up && self.barrier.is_none() {
            let (live, dead) = (barrier.markers.len(), barrier.tombstones.len());
            let after = (t_ns - self.admitted_at_ns) as i64;
            self.note("barrier_heard", live as i64, dead as i64, after);
            self.barrier = Some(barrier);
            self.next_catchup_request_ns = t_ns;
        }
    }

    /// A marker create heard on the air (first copy, repair or catch-up). A tombstone
    /// outranks it, so a late create never brings a deleted marker back.
    pub fn on_marker(&mut self, marker: ItemId, wire: &[u8]) {
        if self.store.is_some() {
            return;
        }
        if self.tombstones.contains_key(&marker) {
            self.counters.creates_after_tombstone += 1;
        } else if let Entry::Vacant(slot) = self.markers.entry(marker) {
            slot.insert(Arc::new(wire.to_vec()));
            let change = MarkerChange::Created;
            self.indications
                .push(Indication::MarkerChanged { marker, change });
        }
    }

    /// A delete, heard or this device's own: the marker goes and its tombstone stays.
    fn apply_delete(&mut self, delete: &MarkerDelete, wire: &[u8]) {
        if self.store.is_some() {
            return;
        }
        let marker = delete.target;
        self.markers.remove(&marker);
        if let Entry::Vacant(slot) = self.tombstones.entry(marker) {
            slot.insert(Arc::new(wire.to_vec()));
            let change = MarkerChange::Deleted;
            self.indications
                .push(Indication::MarkerChanged { marker, change });
        }
    }

    /// A network summary from a member, with the roster epoch it holds. A newcomer counts
    /// the members it has heard since its admission.
    pub fn on_summary(&mut self, sender: i32, epoch: u32) {
        if self.state == State::Admitted && epoch >= self.admitted_epoch {
            self.heard_at_epoch.insert(sender);
        }
    }

    // ------------------------------------------------------------------------- calls (HICD)

    /// HICD 5.1 `request_join`. Starts asking the leader for admission, once a second until
    /// answered. A device that left asks again and is readmitted at its old index. A device
    /// already asking, or already a member, is left as it is.
    pub fn request_join(&mut self, t_ns: u64) -> Result<(), Refusal> {
        match self.state {
            State::Closed => return Err(Refusal::SessionClosed),
            State::Left => self.note("rejoining", 0, 0, 0),
            State::Waiting => {}
            State::Candidate | State::Admitted | State::Ready => return Ok(()),
        }
        self.state = State::Candidate;
        self.next_join_ns = t_ns;
        self.first_join_ns = None;
        Ok(())
    }

    /// HICD 5.5 `leave_session`. The caller then sends its own track with stale before start;
    /// the leader marks it departed when that arrives. Fixed writers must close first.
    /// An automatic writer stops heartbeats and voting. Its peers still run the full
    /// election before the successor can confirm the explicit departure.
    pub fn leave_session(&mut self) -> Result<(), Refusal> {
        let Some(index) = self
            .index()
            .filter(|_| !self.config.leader || self.succession.is_some())
        else {
            return Err(Refusal::NotMember);
        };
        if !self.mark_left(true) {
            return Err(Refusal::NotReady);
        }
        if let Some(s) = self.succession.as_mut() {
            s.cancel_round();
            self.config.leader = false;
            self.lane.clear();
            self.pending_joins.clear();
        }
        self.state = State::Left;
        self.note("left", i64::from(index), i64::from(self.epoch), 0);
        Ok(())
    }

    /// HICD 4.5 close_session. In automatic mode Ok queues a proposal. Only
    /// SessionDissolved confirms closure, including on the proposing writer.
    pub fn close_session(&mut self, t_ns: u64, out: &mut Vec<Outgoing>) -> Result<(), Refusal> {
        if !self.config.leader {
            return Err(Refusal::NotLeader);
        }
        if self.phase == Phase::Closed {
            return Err(Refusal::SessionClosed);
        }
        if self.succession.is_some() {
            return self.queue_close(t_ns, out);
        }
        self.phase = Phase::Closed;
        self.revision += 1;
        out.push(self.record_out(t_ns));
        self.note("close_sent", self.revision as i64, 0, 0);
        self.state = State::Closed;
        self.indications
            .push(Indication::SessionDissolved(Dissolved::Closed));
        Ok(())
    }

    /// HICD 5.2 `place_marker`, the check before the caller builds the marker: a member, with
    /// its marker controls unlocked, and room under the cap.
    pub fn may_place(&self) -> Result<(), Refusal> {
        if self.index().is_none() {
            Err(Refusal::NotMember)
        } else if !self.markers_ready() {
            Err(Refusal::NotReady)
        } else if self.retained_count() >= self.config.marker_cap {
            Err(Refusal::MarkerCap)
        } else {
            Ok(())
        }
    }

    /// The caller built and sent the marker `may_place` allowed.
    pub fn placed(&mut self, item: ItemId, wire: &[u8]) {
        if self.store.is_some() {
            return;
        }
        self.counters.markers_placed += 1;
        self.on_marker(item, wire);
    }

    /// The caller showed a person the cap's refusal.
    pub fn refused_marker(&mut self) {
        self.counters.markers_refused += 1;
    }

    /// HICD 5.3 `delete_marker`. Builds this member's delete of `target`, applies it locally,
    /// and returns it to send.
    pub fn delete_marker(&mut self, target: ItemId, t_ns: u64) -> Result<Outgoing, Refusal> {
        if self.object_limit() != 0 {
            return Err(Refusal::Capability);
        }
        let Some(deleter) = self.index() else {
            return Err(Refusal::NotMember);
        };
        if !self.markers_ready() {
            return Err(Refusal::NotReady);
        }
        if !self.markers.contains_key(&target) {
            return Err(Refusal::UnknownMarker);
        }
        self.delete_sequence += 1;
        let delete = MarkerDelete {
            session: self.config.session,
            deleter,
            sequence: self.delete_sequence,
            target,
            time_us: self.utc(t_ns),
        };
        let draft = Draft::Delete(delete.clone());
        let frame = Outgoing::new(&draft, Class::Urgent, kind::DELETE, target.sequence);
        self.apply_delete(&delete, &frame.wire);
        self.counters.deletes_sent += 1;
        Ok(frame)
    }

    // ------------------------------------------------------------------------- the clock

    /// Advances the session to `t_ns` and pushes the frames it wants sent now to `out`.
    pub fn tick(&mut self, t_ns: u64, out: &mut Vec<Outgoing>) {
        if self.succession.is_some() {
            self.authority_tick(t_ns, out);
        }
        match self.state {
            // A leader with no one admitted yet announces the session once a second.
            State::Ready if self.config.leader => {
                let last = self.record_resent.get("").copied();
                let alone = self.succession.is_none()
                    && self.revision == 1
                    && self.counters.admissions == 0;
                if alone && last.is_none_or(|last| t_ns >= last + JOIN_RETRY_NS) {
                    self.record_resent.insert(String::new(), t_ns);
                    out.push(self.record_out(t_ns));
                }
            }
            State::Candidate if t_ns >= self.next_join_ns => self.join_tick(t_ns, out),
            State::Admitted => {
                if !self.markers_ready {
                    self.catchup_tick(t_ns, out);
                }
                self.play_ready_tick(t_ns);
            }
            State::Ready if !self.markers_ready => self.catchup_tick(t_ns, out),
            _ => {}
        }
    }

    /// The candidate asks to join, and notes it when the leader has not answered for long.
    fn join_tick(&mut self, t_ns: u64, out: &mut Vec<Outgoing>) {
        let request = Draft::Join(JoinRequest {
            session: self.config.session,
            candidate: self.config.uid.clone(),
            tak_version: 1,
            extensions: vec![AR_EXTENSION_ID],
            time_us: self.utc(t_ns),
        });
        out.push(Outgoing::new(&request, Class::Control, kind::JOIN, 0));
        let waited = t_ns - *self.first_join_ns.get_or_insert(t_ns);
        if waited > LEADER_ABSENT_NS && waited % LEADER_ABSENT_NS < JOIN_RETRY_NS {
            self.note("leader_absent", (waited / 1_000_000) as i64, 0, 0);
        }
        self.note("join_sent", 0, 0, 0);
        self.next_join_ns = t_ns + JOIN_RETRY_NS;
    }

    /// Items the barrier lists that this member does not hold yet: a listed tombstone it
    /// lacks, or a listed marker it holds neither live nor deleted.
    fn missing(&self) -> Vec<ItemId> {
        let Some(barrier) = &self.barrier else {
            return Vec::new();
        };
        let dead = |item: &&ItemId| !self.tombstones.contains_key(item);
        let live = |item: &&ItemId| dead(item) && !self.markers.contains_key(item);
        let dead = barrier.tombstones.iter().filter(dead);
        dead.chain(barrier.markers.iter().filter(live))
            .copied()
            .collect()
    }

    /// The newcomer's catch-up: ask for what the barrier lists and it lacks, and unlock the
    /// marker controls once it holds it all. With no barrier in time, ask for everything.
    fn catchup_tick(&mut self, t_ns: u64, out: &mut Vec<Outgoing>) {
        if self.store.is_some() {
            return;
        }
        let mut missing = self.missing();
        let heard_barrier = self.barrier.is_some();
        if heard_barrier && missing.is_empty() {
            self.markers_ready = true;
            let (live, dead) = (self.markers.len() as i64, self.tombstones.len() as i64);
            let took = (t_ns - self.admitted_at_ns) as i64;
            self.note("catchup_complete", took, live, dead);
            if self.state == State::Ready {
                self.indications.push(Indication::MarkersReady);
            }
        } else if t_ns >= self.next_catchup_request_ns {
            missing.truncate(MAX_REQUEST_ITEMS);
            let asked = missing.len() as i64;
            let request = Draft::CatchupRequest(CatchupRequest {
                session: self.config.session,
                requester: self.config.uid.clone(),
                missing,
                time_us: self.utc(t_ns),
            });
            let class = Class::Control;
            out.push(Outgoing::new(&request, class, kind::CATCHUP_REQUEST, asked));
            self.counters.catchup_requests += 1;
            self.note("catchup_request_sent", asked, i64::from(heard_barrier), 0);
            self.next_catchup_request_ns = t_ns + CATCHUP_REQUEST_RETRY_NS;
        }
    }

    /// The newcomer becomes play-ready once every present member with a lower index has been
    /// heard at its admission epoch, or a catch-up window after its admission.
    fn play_ready_tick(&mut self, t_ns: u64) {
        let earlier =
            (0..self.my_index.unwrap_or(0)).filter(|i| !self.departed.contains(&(*i as u32)));
        let (waiting_on, heard) = earlier.fold((0, 0), |(all, heard), index| {
            (
                all + 1,
                heard + i64::from(self.heard_at_epoch.contains(&index)),
            )
        });
        let timed_out = t_ns >= self.admitted_at_ns + self.config.catchup_window_ns;
        if heard == waiting_on || timed_out {
            let how = if heard == waiting_on {
                "ready"
            } else {
                "ready_by_timeout"
            };
            let took = (t_ns - self.admitted_at_ns) as i64;
            self.note(how, took, waiting_on, self.heard_at_epoch.len() as i64);
            self.state = State::Ready;
            self.indications.push(Indication::JoinReady);
            if self.markers_ready() {
                self.indications.push(Indication::MarkersReady);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(uid: &str, leader: bool) -> SessionConfig {
        SessionConfig {
            session: 0x1234_5678,
            uid: uid.into(),
            leader,
            capacity: 8,
            marker_cap: 50,
            catchup_bps: 24_000.0,
            catchup_window_ns: 10_000_000_000,
            end_us: 0,
        }
    }

    /// The leader admits every candidate whose request it has heard, as the harness does.
    fn admit_all(leader: &mut Session, t: u64, out: &mut Vec<Outgoing>) {
        for indication in leader.take_indications() {
            if let Indication::JoinRequest { candidate } = indication {
                leader.admit_join(candidate, None, t, out).unwrap();
            }
        }
    }

    /// One newcomer joins a leader that holds `markers` markers. Returns both, the newcomer
    /// admitted and still silent, and the indications it has raised so far.
    fn leader_and_admitted_newcomer(markers: i64) -> (Session, Session, Vec<Indication>) {
        let mut leader = Session::new(config("00000001", true), 0);
        for sequence in 1..=markers {
            leader.placed(ItemId { owner: 0, sequence }, b"create");
        }
        let mut member = Session::new(config("00000002", false), 0);
        member.request_join(0).unwrap();
        let mut request = Vec::new();
        member.tick(0, &mut request);
        let mut record = Vec::new();
        for frame in &request {
            let draft = cot_draft::decode(&frame.wire).unwrap();
            leader.on_draft(draft, &frame.wire, 0, &mut record);
        }
        admit_all(&mut leader, 0, &mut record);
        for frame in &record {
            let draft = cot_draft::decode(&frame.wire).unwrap();
            member.on_draft(draft, &frame.wire, 0, &mut Vec::new());
        }
        assert_eq!(member.state, State::Admitted);
        let raised = member.take_indications();
        (leader, member, raised)
    }

    /// Delivers every frame to every other session, as a lossless multicast group would.
    fn deliver(
        sessions: &mut [Session],
        from: usize,
        frames: Vec<Outgoing>,
        t: u64,
    ) -> Vec<(usize, Outgoing)> {
        let mut replies = Vec::new();
        for frame in frames {
            for (index, session) in sessions.iter_mut().enumerate() {
                if index == from {
                    continue;
                }
                if let Ok(draft) = cot_draft::decode(&frame.wire) {
                    let mut out = Vec::new();
                    session.on_draft(draft, &frame.wire, t, &mut out);
                    replies.extend(out.into_iter().map(|o| (index, o)));
                }
            }
        }
        replies
    }

    #[test]
    fn two_newcomers_admitted_together_both_become_ready() {
        let mut sessions = vec![
            Session::new(config("00000001", true), 0),
            Session::new(config("00000002", false), 0),
            Session::new(config("00000003", false), 0),
        ];
        for session in sessions.iter_mut() {
            session.request_join(0).unwrap();
        }
        let ms = 1_000_000;
        for step in 0..3000u64 {
            let t = step * ms;
            for index in 0..sessions.len() {
                let mut out = Vec::new();
                sessions[index].tick(t, &mut out);
                if index == 0 {
                    admit_all(&mut sessions[0], t, &mut out);
                    while let Some(frame) = sessions[0].lane_next(t) {
                        sessions[0].lane_sent(t, (frame.wire.len() as u64 + 56) * 8);
                        out.push(frame);
                    }
                }
                let mut pending = vec![(index, out)];
                while let Some((from, frames)) = pending.pop() {
                    for (by, reply) in deliver(&mut sessions, from, frames, t) {
                        pending.push((by, vec![reply]));
                    }
                }
            }
            // Ready members send summaries every 300 ms at their epoch.
            if step % 300 == 0 {
                let senders: Vec<(i32, u32)> = sessions
                    .iter()
                    .filter(|s| s.ready())
                    .filter_map(|s| s.index().map(|i| (i, s.epoch())))
                    .collect();
                for session in sessions.iter_mut() {
                    for (index, epoch) in &senders {
                        if session.index() != Some(*index) {
                            session.on_summary(*index, *epoch);
                        }
                    }
                }
            }
        }
        for session in &sessions {
            assert_eq!(session.state, State::Ready, "{}", session.config.uid);
        }
        assert_eq!(sessions[1].index(), Some(1));
        assert_eq!(sessions[2].index(), Some(2));
    }

    #[test]
    fn calls_are_refused_with_the_hicds_codes() {
        let item = ItemId {
            owner: 0,
            sequence: 1,
        };
        let mut out = Vec::new();

        // A device that has not joined is no member, and only the leader closes.
        let mut outsider = Session::new(config("00000002", false), 0);
        assert_eq!(outsider.leave_session(), Err(Refusal::NotMember));
        assert_eq!(outsider.may_place(), Err(Refusal::NotMember));
        assert_eq!(
            outsider.delete_marker(item, 0).err(),
            Some(Refusal::NotMember)
        );
        assert_eq!(outsider.close_session(0, &mut out), Err(Refusal::NotLeader));
        assert!(out.is_empty());
        assert_eq!(outsider.state, State::Waiting);
        assert_eq!(outsider.request_join(0), Ok(()));
        assert_eq!(outsider.state, State::Candidate);

        // The leader is ready at once, may not leave, and closes once.
        let mut leader = Session::new(config("00000001", true), 0);
        assert_eq!(leader.may_place(), Ok(()));
        assert_eq!(
            leader.delete_marker(item, 0).err(),
            Some(Refusal::UnknownMarker)
        );
        leader.on_marker(item, b"create");
        assert!(leader.delete_marker(item, 0).is_ok());
        assert_eq!(leader.leave_session(), Err(Refusal::NotMember));
        assert_eq!(leader.close_session(0, &mut out), Ok(()));
        assert_eq!(out.len(), 1);
        assert_eq!(
            leader.close_session(0, &mut out),
            Err(Refusal::SessionClosed)
        );
        assert_eq!(leader.request_join(0), Err(Refusal::SessionClosed));
        assert_eq!(leader.may_place().err(), Some(Refusal::NotMember));
    }

    #[test]
    fn a_newcomer_plays_before_its_catchup_ends_and_marks_after() {
        let (mut leader, mut member, raised) = leader_and_admitted_newcomer(3);
        assert_eq!(
            raised.iter().map(Indication::name).collect::<Vec<_>>(),
            ["on_admission", "on_roster_changed"]
        );
        let mut out = Vec::new();

        // Silent until the one member with a lower index, the leader, is heard at this epoch.
        member.tick(1, &mut out);
        assert!(!member.ready());
        member.on_summary(0, member.epoch());
        member.tick(2, &mut out);

        // Play-ready, with the marker controls still locked: the catch-up has not arrived.
        assert!(member.ready());
        assert!(!member.markers_ready());
        assert_eq!(member.may_place(), Err(Refusal::NotReady));
        assert_eq!(
            member
                .take_indications()
                .iter()
                .map(Indication::name)
                .collect::<Vec<_>>(),
            ["on_join_ready"]
        );

        // The catch-up: the three markers, then the barrier. The lane paces itself, so run it
        // out over a few seconds.
        for item in leader.live_markers() {
            member.on_marker(item, b"create");
        }
        for t in (0..5_000_000_000u64).step_by(10_000_000) {
            while let Some(frame) = leader.lane_next(t) {
                leader.lane_sent(t, (frame.wire.len() as u64 + 56) * 8);
                if let Ok(draft) = cot_draft::decode(&frame.wire) {
                    member.on_draft(draft, &frame.wire, t, &mut Vec::new());
                }
            }
        }
        member.tick(5_000_000_000, &mut out);
        assert!(member.markers_ready());
        assert_eq!(member.may_place(), Ok(()));
        let names: Vec<_> = member
            .take_indications()
            .iter()
            .map(Indication::name)
            .collect();
        assert_eq!(
            names.iter().filter(|n| **n == "on_marker_changed").count(),
            3
        );
        assert_eq!(names.last(), Some(&"on_markers_ready"));
    }

    #[test]
    fn a_newcomer_that_missed_its_admission_gets_the_catchup_again() {
        let mut leader = Session::new(config("00000001", true), 0);
        leader.placed(
            ItemId {
                owner: 0,
                sequence: 1,
            },
            b"create",
        );
        let mut member = Session::new(config("00000002", false), 0);
        member.request_join(0).unwrap();
        let second = 1_000_000_000u64;

        // The leader hears the request, admits, and runs the whole catch-up; the newcomer hears
        // none of it (a blackout), so it is still a candidate.
        let mut request = Vec::new();
        member.tick(0, &mut request);
        let mut lost = Vec::new();
        let draft = cot_draft::decode(&request[0].wire).unwrap();
        leader.on_draft(draft, &request[0].wire, 0, &mut lost);
        admit_all(&mut leader, 0, &mut lost);
        while let Some(frame) = leader.lane_next(second) {
            leader.lane_sent(second, 0);
            drop(frame);
        }
        assert_eq!(member.state, State::Candidate);

        // It asks again a second later. The leader resends the record and the catch-up.
        let mut request = Vec::new();
        member.tick(second, &mut request);
        let mut record = Vec::new();
        let draft = cot_draft::decode(&request[0].wire).unwrap();
        leader.on_draft(draft, &request[0].wire, second, &mut record);
        assert_eq!(record.len(), 1);
        for frame in &record {
            let draft = cot_draft::decode(&frame.wire).unwrap();
            member.on_draft(draft, &frame.wire, second, &mut Vec::new());
        }
        assert_eq!(member.state, State::Admitted);
        member.on_marker(leader.live_markers()[0], b"create");
        let mut barriers = 0;
        for t in (second..6 * second).step_by(10_000_000) {
            while let Some(frame) = leader.lane_next(t) {
                leader.lane_sent(t, (frame.wire.len() as u64 + 56) * 8);
                if let Ok(draft) = cot_draft::decode(&frame.wire) {
                    barriers += 1;
                    member.on_draft(draft, &frame.wire, t, &mut Vec::new());
                }
            }
        }
        assert_eq!(barriers, 1);
        member.on_summary(0, member.epoch());
        member.tick(6 * second, &mut Vec::new());
        assert!(member.markers_ready());
    }

    #[test]
    fn a_newcomer_that_hears_no_one_plays_after_one_window_with_markers_locked() {
        let (_leader, mut member, _) = leader_and_admitted_newcomer(1);
        let mut out = Vec::new();
        member.tick(9_999_999_999, &mut out);
        assert!(!member.ready());
        member.tick(10_000_000_000, &mut out);
        assert!(member.ready());
        // No barrier arrived, so the marker lock holds: it has no time limit.
        member.tick(60_000_000_000, &mut out);
        assert!(!member.markers_ready());
        assert_eq!(member.may_place(), Err(Refusal::NotReady));
    }

    #[test]
    fn admit_join_is_refused_with_the_hicds_codes() {
        let (mut leader, mut member, _) = leader_and_admitted_newcomer(0);
        let mut out = Vec::new();
        let stranger = Uid(0x0000_0009);
        assert_eq!(
            member.admit_join(stranger, None, 0, &mut out),
            Err(Refusal::NotLeader)
        );
        // No request was heard from the stranger, so its capability is unknown.
        assert_eq!(
            leader.admit_join(stranger, None, 0, &mut out),
            Err(Refusal::Capability)
        );
        assert!(out.is_empty());

        // Fill the roster to its capacity of 8, then one more asks.
        let ask = |leader: &mut Session, uid: u32| {
            let request = Draft::Join(JoinRequest {
                session: 0x1234_5678,
                candidate: format!("{uid:08x}"),
                tak_version: 1,
                extensions: vec![AR_EXTENSION_ID],
                time_us: 0,
            });
            leader.on_draft(request, b"", 0, &mut Vec::new());
        };
        for uid in 3..=8 {
            ask(&mut leader, uid);
            assert_eq!(
                leader.admit_join(Uid(uid), Some(CellId(0)), 0, &mut out),
                Ok(MemberIndex(uid - 1))
            );
        }
        ask(&mut leader, 9);
        assert_eq!(
            leader.admit_join(Uid(9), Some(CellId(1)), 0, &mut out),
            Err(Refusal::UnknownCell)
        );
        assert_eq!(
            leader.admit_join(Uid(9), None, 0, &mut out),
            Err(Refusal::RosterFull)
        );
        assert_eq!(leader.counters.refused_joins, 1);

        leader.close_session(0, &mut out).unwrap();
        assert_eq!(
            leader.admit_join(Uid(9), None, 0, &mut out),
            Err(Refusal::SessionClosed)
        );
    }

    #[test]
    fn the_cap_refuses_a_marker_and_never_evicts() {
        let mut leader = Session::new(config("00000001", true), 0);
        for sequence in 1..=50 {
            assert_eq!(leader.may_place(), Ok(()));
            leader.placed(ItemId { owner: 0, sequence }, b"create");
        }
        assert_eq!(leader.may_place(), Err(Refusal::MarkerCap));
        // A delete leaves a tombstone in the slot, so it frees no room.
        let first = ItemId {
            owner: 0,
            sequence: 1,
        };
        assert!(leader.delete_marker(first, 0).is_ok());
        assert_eq!(leader.retained_count(), 50);
        assert_eq!(leader.may_place(), Err(Refusal::MarkerCap));
    }

    #[test]
    fn a_tombstone_outranks_a_late_create() {
        let mut session = Session::new(config("00000001", true), 0);
        let item = ItemId {
            owner: 1,
            sequence: 5,
        };
        let delete = MarkerDelete {
            session: 0x1234_5678,
            deleter: 2,
            sequence: 1,
            target: item,
            time_us: 0,
        };
        session.apply_delete(&delete, b"delete");
        session.on_marker(item, b"create");
        assert_eq!(session.live_markers(), Vec::<ItemId>::new());
        assert_eq!(session.retained_count(), 1);
        assert_eq!(session.counters.creates_after_tombstone, 1);
    }
}
