//! One outstanding session revision at a time. The first five immutable roster indices
//! are the initial acceptors. Losing a majority stalls edits. Never form a smaller electorate.
//! All peers in a run must start from the same trusted configuration. A restarted
//! acceptor must resume its own durable snapshot, never rejoin from empty memory.
mod handoff;
mod objects;
mod replacement;
mod snapshot;
mod status;
pub(super) mod storage;
use super::*;
use cot_draft::authority::{Action, Authority, Decision};
pub(super) use handoff::HANDOFF_WAIT;

const MS: u64 = 1_000_000;
const HEARTBEAT: u64 = 200 * MS;
const SILENCE: u64 = 650 * MS;
const RANK_DELAY: u64 = 120 * MS;
const POLL_WINDOW: u64 = 240 * MS;
const DEFER: u64 = 320 * MS;
const VOTERS: u64 = 0b11111;
const QUORUM: u32 = 3;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Poll,
    Prepare,
    Install,
    Accept,
}

/// A ballot is unique to one proposer and slot. The proposed value becomes immutable
/// on entry to Accept. A promise may force adoption of an earlier proposal instead.
struct Round {
    stage: Stage,
    ballot: u64,
    value: Decision,
    prior: u64,
    replies: u64,
    started: u64,
    sent: u64,
}

pub(super) struct Succession {
    objects: Option<objects::Objects>,
    rotation: Option<replacement::Rotation>,
    committed: Decision,
    history: Vec<(u64, u64, Decision)>,
    promised: u64,
    accepted: Option<(u64, Decision)>,
    highest: u64,
    // A restarted writer runs a prepare on the next slot before acting as writer.
    recover_writer: bool,
    sync_after_restart: bool,
    round: Option<Round>,
    // Retain an unresolved writer request between attempts. A timeout cannot undo
    // acceptances already recorded by other voters.
    retry: Option<Decision>,
    last_beat: u64,
    serial: u64,
    defer_until: u64,
    next_beat: u64,
    next_sync: u64,
    next_replay: u64,
    pending_drops: u64,
    // The starting roster's size: only its members ever hold a voting seat.
    founders: usize,
    // Revisions below `base + 2` are not held: a snapshot stood in for them.
    base: u64,
    snapshot: Option<snapshot::Snapshot>,
    next_fetch: u64,
    next_state: u64,
    next_header: u64,
    next_parts: u64,
    // This device has no seat yet, so it holds no marker map: only an admitted member may
    // receive or keep one (Decided 2 January 2027). It follows the vote without the map.
    map_withheld: bool,
    // This device held a seat at the last tick.
    seated: bool,
    first_fetch: Option<u64>,
    // When the present term began, as this device saw it.
    office_since: u64,
    // Writer: since when each member has heard enough more than it does.
    ahead: BTreeMap<usize, u64>,
    // Member: the revision at which the writer was first seen pressing a change that
    // is still undecided, and when.
    stall: Option<handoff::Stall>,
    // When a majority of voters last answered one of this device's rounds.
    last_quorum: Option<u64>,
    // The outcomes of this device's recent marker requests.
    outcomes: VecDeque<(crate::api::RequestId, crate::api::Outcome)>,
}

fn owner(ballot: u64) -> usize {
    (ballot & 63) as usize
}

impl Succession {
    pub(super) fn cancel_round(&mut self) {
        self.recover_writer = false;
        self.round = None;
        self.retry = None;
    }

    pub(super) fn remember_drop(&mut self, index: usize) {
        self.pending_drops |= 1 << index;
    }

    /// Volatile state at revision 1 with the founder as writer. The lobby starts a cell
    /// session from it (`Session::begin_cell`).
    pub(super) fn new(roster: Vec<u32>, now: u64) -> Self {
        Self {
            objects: None,
            rotation: None,
            founders: roster.len(),
            base: 0,
            snapshot: None,
            next_fetch: 0,
            next_state: 0,
            next_header: 0,
            next_parts: 0,
            map_withheld: false,
            seated: false,
            first_fetch: None,
            office_since: now,
            ahead: BTreeMap::new(),
            stall: None,
            last_quorum: None,
            outcomes: VecDeque::new(),
            committed: Decision {
                edit: None,
                seats: VOTERS,
                term: 64,
                epoch: 1,
                closed: false,
                departed: 0,
                roster,
            },
            history: Vec::new(),
            promised: 0,
            accepted: None,
            highest: 64,
            recover_writer: false,
            sync_after_restart: false,
            round: None,
            retry: None,
            last_beat: now,
            serial: 0,
            defer_until: 0,
            next_beat: now,
            next_sync: 0,
            next_replay: 0,
            pending_drops: 0,
        }
    }

    fn valid_commit(&self, ballot: u64, voters: u64, value: &Decision, capacity: u32) -> bool {
        let old = self.committed.seats;
        let new = value.seats;
        voters & !(old | new) == 0
            && (voters & old).count_ones() >= QUORUM
            && (voters & new).count_ones() >= QUORUM
            && new & !old & !voters == 0
            && voters & self.committed.departed == 0
            && self.member(owner(ballot))
            && ballot > self.committed.term
            && self.valid(value, capacity, ballot)
    }

    fn member(&self, index: usize) -> bool {
        index < self.committed.roster.len() && self.committed.departed & (1u64 << index) == 0
    }

    fn voter(&self, index: usize) -> bool {
        self.member(index) && self.committed.seats & (1 << index) != 0
    }

    /// Check the exact transition relative to the previous committed slot. An election
    /// cannot change membership. An edit by the incumbent cannot also elect a writer.
    fn valid(&self, value: &Decision, capacity: u32, ballot: u64) -> bool {
        let old = &self.committed;
        if old.closed
            || value.term < old.term
            || value.term > ballot
            || !self.member(owner(value.term))
        {
            return false;
        }
        let same = value.roster == old.roster && value.departed == old.departed;
        if let Some(edit) = value.edit {
            return same
                && !value.closed
                && value.seats == old.seats
                && value.epoch == old.epoch
                && value.term == old.term
                && self.valid_edit(edit);
        }
        if value.seats != old.seats {
            return same
                && !value.closed
                && value.term == old.term
                && value.epoch == old.epoch
                && self.valid_swap(value.seats);
        }
        if value.term != old.term {
            return same
                && !value.closed
                && value.epoch == old.epoch
                && owner(value.term) != owner(old.term);
        }
        if value.closed {
            return same && value.epoch == old.epoch;
        }
        if old.epoch.checked_add(1) != Some(value.epoch)
            || value.roster.len() > 64
            || !value.roster.starts_with(&old.roster)
            || value.departed & (1 << owner(old.term)) != 0
        {
            return false;
        }
        let changed = value.departed ^ old.departed;
        let valid_change = match value.roster.len() - old.roster.len() {
            0 => {
                changed.count_ones() == 1 && (changed.trailing_zeros() as usize) < old.roster.len()
            }
            1 => changed == 0 && !old.roster.contains(value.roster.last().unwrap()),
            _ => false,
        };
        valid_change && value.roster.len() as u32 - value.departed.count_ones() <= capacity
    }
}

impl Session {
    /// Start from a trusted, ordered roster in an empty session. The founder is first.
    /// A later joiner uses the same genesis list and calls request_join normally.
    /// Why `with_succession` (and the durable constructors) would refuse this configuration
    /// as CAPABILITY, in words a developer can act on; None if it is sound. A constructor
    /// has no session to hold a diagnostic, so ask here when one fails.
    pub fn succession_fault(config: &SessionConfig, initial: &[Uid]) -> Option<String> {
        let Some(me) = parse_uid(&config.uid) else {
            return Some(format!(
                "SessionConfig::uid is {:?}; a voting session needs eight hex digits, because \
                 a ballot names its owner by that number",
                config.uid
            ));
        };
        let roster: Vec<_> = initial.iter().map(|u| u.0).collect();
        if !(5..=64).contains(&config.capacity) {
            return Some(format!(
                "SessionConfig::capacity is {}; a voting session takes 5 to 64, since five \
                 seats vote and a roster index fits in six bits of a ballot",
                config.capacity
            ));
        }
        if !(5..=config.capacity as usize).contains(&roster.len()) {
            return Some(format!(
                "the starting roster has {} members; it needs at least 5 to fill the voting \
                 seats and at most the capacity of {}",
                roster.len(),
                config.capacity
            ));
        }
        if roster.iter().collect::<BTreeSet<_>>().len() != roster.len() {
            return Some(format!(
                "the starting roster names an identifier twice: {roster:08x?}. Every device \
                 must hold the same roster of distinct identifiers in the same order"
            ));
        }
        if config.leader != (roster[0] == me) {
            return Some(format!(
                "SessionConfig::leader is {} but this device ({me:08x}) {} the roster's first \
                 member ({:08x}); only the first member starts as writer, and it must say so",
                config.leader,
                if roster[0] == me { "is" } else { "is not" },
                roster[0]
            ));
        }
        None
    }

    pub fn with_succession(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
    ) -> Result<Self, Refusal> {
        // `Session::succession_fault` says which of these failed, in words.
        if Self::succession_fault(&config, initial).is_some() {
            return Err(Refusal::Capability);
        }
        let me = parse_uid(&config.uid).ok_or(Refusal::Capability)?;
        let roster: Vec<_> = initial.iter().map(|u| u.0).collect();
        let mut s = Self::new(config, utc_base_us);
        s.config.uid = format!("{me:08x}");
        s.roster = roster.iter().map(|u| format!("{u:08x}")).collect();
        s.leader_uid = Some(s.roster[0].clone());
        s.revision = 1;
        s.epoch = 1;
        s.phase = Phase::Match;
        if let Some(i) = roster.iter().position(|&id| id == me) {
            s.my_index = Some(i as i32);
            s.state = State::Ready;
            s.markers_ready = true;
            s.note("admitted", i as i64, 1, 0);
            s.roster_changed();
        }
        s.succession = Some(Succession::new(roster, now));
        Ok(s)
    }

    /// The last confirmed writer. Its authority to commit a new record still needs votes.
    pub fn leader(&self) -> Option<Uid> {
        self.leader_uid.as_deref().and_then(parse_uid).map(Uid)
    }

    /// None in the original founder-only protocol.
    pub fn writer_term(&self) -> Option<u64> {
        self.succession.as_ref().map(|s| s.committed.term)
    }

    /// Local view of the writer role. This alone never authorizes a new revision.
    pub fn is_leader(&self) -> bool {
        self.config.leader && self.ready()
    }

    /// A queued request is not a committed revision. Wait for the corresponding indication.
    pub fn authority_pending(&self) -> bool {
        self.succession
            .as_ref()
            .is_some_and(|s| s.recover_writer || s.round.is_some() || s.retry.is_some())
    }

    fn emit(&self, revision: u64, ballot: u64, action: Action, now: u64, out: &mut Vec<Outgoing>) {
        let frame = Draft::Authority(Authority {
            marker_limit: self.object_limit(),
            cells: self.rotation_cells(),
            session: self.config.session,
            sender: parse_uid(&self.config.uid).unwrap(),
            revision,
            ballot,
            action,
            time_us: self.utc(now),
        });
        out.push(Outgoing::new(
            &frame,
            Class::Control,
            kind::AUTHORITY,
            revision as i64,
        ));
    }

    fn propose(
        &mut self,
        value: Decision,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<(), Refusal> {
        if !self.is_leader() {
            let why = format!(
                "a change to the session record needs the writer, and this device ({}) is \
                 not it; the writer changes by election, so act on on_leadership_changed",
                self.config.uid
            );
            return Err(self.refuse("record_change", Refusal::NotLeader, why));
        }
        if self.authority_pending() {
            let why = format!(
                "a change already awaits its votes at revision {}, and one goes at a time. \
                 It resolves inside the round limit (SILENCE, 650 ms); retry when \
                 authority_pending() is false",
                self.revision + 1
            );
            return Err(self.refuse("record_change", Refusal::NotReady, why));
        }
        self.begin_round(Some(value), now, out)
    }

    fn begin_round(
        &mut self,
        edit: Option<Decision>,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<(), Refusal> {
        let Some(me) = self.index().map(|index| index as usize) else {
            let why = format!(
                "a vote needs a roster index to own its ballot, and this device is {:?}",
                self.state
            );
            return Err(self.refuse("record_change", Refusal::NotMember, why));
        };
        let spent = "the 64-bit ballot space is exhausted; start a new session";
        let highest = self.succession.as_ref().unwrap().highest;
        if highest.checked_add(64).is_none() {
            return Err(self.refuse("record_change", Refusal::TooLate, spent.to_string()));
        }
        let s = self.succession.as_mut().unwrap();
        let ballot = ((highest + 64) & !63) | me as u64;
        let stage = if edit.is_some() || s.recover_writer {
            Stage::Prepare
        } else {
            Stage::Poll
        };
        // During recovery the placeholder cannot enter Accept. A prior acceptance
        // replaces it, or an empty majority finishes the recovery without a write.
        let value = edit.unwrap_or_else(|| {
            if s.recover_writer {
                s.committed.clone()
            } else {
                Decision {
                    term: ballot,
                    ..s.committed.clone()
                }
            }
        });
        if !s.recover_writer && !s.valid(&value, self.config.capacity, ballot) {
            let why = format!(
                "no voter would accept this change. A revision makes exactly one change: \
                 one admission, one departure or readmission, one seat or marker edit, a \
                 close, or an election; none may pass the capacity of {} or follow a close",
                self.config.capacity
            );
            return Err(self.refuse("record_change", Refusal::Capability, why));
        }
        s.highest = ballot;
        s.round = Some(Round {
            stage,
            ballot,
            value,
            prior: 0,
            replies: 0,
            started: now,
            sent: now,
        });
        // Even a non-voting proposer must never reuse this ballot after a crash.
        let unsaved = "the ballot could not be written to the durable store, so the round \
                       was not started; read Session::storage_error() and stop this instance";
        if !self.checkpoint() {
            return Err(self.refuse("record_change", Refusal::NotReady, unsaved.to_string()));
        }
        self.send_round(now, out);
        if self.storage_error.is_some() {
            return Err(self.refuse("record_change", Refusal::NotReady, unsaved.to_string()));
        }
        Ok(())
    }

    /// Multicast sockets can suppress loopback. Apply our own request through the
    /// same voter logic and count our own reply at most once.
    fn send_round(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let Some(r) = self.succession.as_mut().unwrap().round.as_mut() else {
            return;
        };
        r.sent = now;
        let ballot = r.ballot;
        let action = match r.stage {
            Stage::Poll => Action::Probe,
            Stage::Prepare => Action::Prepare,
            Stage::Install => Action::Install(r.value.clone()),
            Stage::Accept => Action::Accept(r.value.clone()),
        };
        // The writer may itself be the incoming voter. Its local install
        // can synchronously advance the round without network loopback.
        if let Action::Install(d) = action {
            self.install(owner(ballot), ballot, d, now, out);
        } else {
            self.vote(owner(ballot), ballot, action.clone(), now, out);
            if self.storage_error.is_none() {
                self.emit(self.revision + 1, ballot, action, now, out);
            }
        }
    }

    fn vote(
        &mut self,
        sender: usize,
        ballot: u64,
        action: Action,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) {
        let Some(me) = self.index().map(|i| i as usize) else {
            return;
        };
        let s = self.succession.as_mut().unwrap();
        if !s.voter(me)
            || !s.member(sender)
            || sender != owner(ballot)
            || ballot <= s.committed.term
            || ballot < s.promised
        {
            return;
        }
        let dirty = match &action {
            Action::Prepare => s.promised != ballot,
            Action::Accept(_) => s.accepted.as_ref().is_none_or(|(b, _)| *b != ballot),
            _ => false,
        };
        let reply = match action {
            Action::Probe => {
                // Two grounds for backing an election: the writer is silent, or its
                // change has failed twice though its heartbeat still arrives.
                let silent = now.saturating_sub(s.last_beat) >= SILENCE;
                if sender == owner(s.committed.term)
                    || me == owner(s.committed.term)
                    || !(silent || s.stalled(self.revision, now).is_some())
                {
                    return;
                }
                if sender != me && (sender < me || me == 0) {
                    s.defer_until = now.saturating_add(DEFER);
                }
                Action::Support
            }
            Action::Prepare => {
                s.promised = ballot;
                s.highest = s.highest.max(ballot);
                Action::Promise(s.accepted.clone())
            }
            Action::Accept(d) => {
                if !s.valid(&d, self.config.capacity, ballot)
                    || s.accepted
                        .as_ref()
                        .is_some_and(|(b, v)| *b == ballot && v != &d)
                {
                    return;
                }
                s.promised = ballot;
                s.highest = s.highest.max(ballot);
                s.accepted = Some((ballot, d));
                Action::Accepted
            }
            _ => return,
        };
        // This also fences a local vote before feeding it back to the proposer.
        if dirty && !self.checkpoint() {
            return;
        }
        if me == sender {
            self.reply(me, ballot, reply, now, out)
        } else {
            self.emit(self.revision + 1, ballot, reply, now, out);
        }
    }

    fn reply(
        &mut self,
        sender: usize,
        ballot: u64,
        action: Action,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) {
        let s = self.succession.as_mut().unwrap();
        if action == Action::Installed {
            let old = s.committed.seats;
            if let Some(r) = s.round.as_mut() {
                if r.ballot == ballot
                    && r.stage == Stage::Install
                    && r.value.seats & !old == 1 << sender
                {
                    r.stage = Stage::Accept;
                    r.started = now;
                    r.replies = 0;
                    self.send_round(now, out);
                }
            }
            return;
        }
        if !s.voter(sender) {
            return;
        }
        if let Action::Promise(Some((b, d))) = &action {
            if *b >= ballot || !s.valid(d, self.config.capacity, *b) {
                return;
            }
        }
        let Some(r) = s.round.as_mut() else { return };
        if r.ballot != ballot || r.replies & (1 << sender) != 0 {
            return;
        }
        match (r.stage, action) {
            (Stage::Poll, Action::Support) if now.saturating_sub(r.started) <= POLL_WINDOW => {}
            (Stage::Prepare, Action::Promise(previous)) => {
                if let Some((b, d)) = previous {
                    if b > r.prior {
                        r.prior = b;
                        r.value = d;
                    }
                }
            }
            (Stage::Accept, Action::Accepted) => {}
            _ => return,
        }
        r.replies |= 1 << sender;
        if r.replies.count_ones() < QUORUM {
            return;
        }
        s.last_quorum = Some(now);
        r.stage = match r.stage {
            Stage::Poll => Stage::Prepare,
            Stage::Prepare if s.recover_writer && r.prior == 0 => {
                s.recover_writer = false;
                s.sync_after_restart = false;
                s.round = None;
                self.config.leader = true;
                self.objects_ready();
                self.note("writer_revalidated", self.revision as i64, 0, 0);
                return;
            }
            // A prior old-seat acceptance already attests to installation.
            // Carry it even if the alternate subsequently became unreachable.
            Stage::Prepare if r.value.seats != s.committed.seats && r.prior == 0 => Stage::Install,
            Stage::Prepare => Stage::Accept,
            Stage::Install => unreachable!(),
            Stage::Accept => {
                let value = r.value.clone();
                // The new bit records installation before the first Accept,
                // including when this ballot inherits a prior acceptance.
                // It never counts as an old vote.
                let voters = r.replies | (value.seats & !s.committed.seats);
                if self.commit(ballot, voters, value.clone(), now) {
                    self.emit(
                        self.revision,
                        ballot,
                        Action::Commit { voters, value },
                        now,
                        out,
                    );
                }
                return;
            }
        };
        r.replies = 0;
        r.started = now;
        self.send_round(now, out);
    }

    /// A certificate is a trusted report of distinct acknowledgments, not a signature.
    /// An older accepted value can be chosen in a new ballot. In that case apply the
    /// recovered revision first and run the election in the *next* slot.
    fn commit(&mut self, ballot: u64, voters: u64, value: Decision, now: u64) -> bool {
        let s = self.succession.as_mut().unwrap();
        if !s.valid_commit(ballot, voters, &value, self.config.capacity) {
            return false;
        }
        // A marker edit belongs only to this slot. Future changes clone the
        // session header without copying the previous operation.
        let mut header = value.clone();
        header.edit = None;
        let old = std::mem::replace(&mut s.committed, header);
        let changed = value.term != old.term;
        let writer = owner(value.term);
        let leader = Uid(value.roster[writer]);
        let was_leader = self.config.leader;
        let me = parse_uid(&self.config.uid).unwrap();
        s.history.push((ballot, voters, value.clone()));
        // Learning our own election from a replay is not proof that we are
        // still current. Only our own active quorum round supplies that proof.
        let learned = self.store.is_some()
            && leader.0 == me
            && !s.round.as_ref().is_some_and(|r| {
                r.ballot == ballot && r.stage == Stage::Accept && r.replies.count_ones() >= QUORUM
            });
        s.pending_drops &= !value.departed;
        s.stall = None;
        if changed {
            s.office_since = now;
            s.ahead.clear();
        }
        s.highest = s.highest.max(ballot);
        s.promised = 0;
        s.accepted = None;
        s.round = None;
        s.retry = None;
        let swapped = value.seats != old.seats;
        if swapped {
            // Before issuing any more edits, revalidate against the new voters.
            s.recover_writer = leader.0 == me;
            s.sync_after_restart = true;
            if let Some(o) = &mut s.objects {
                o.announced = false;
            }
        }
        if changed || value.closed {
            s.recover_writer = changed && learned && !value.closed;
            s.sync_after_restart = s.recover_writer;
        }
        if !self.checkpoint() {
            // The failed instance is fenced. Its public view must still refer
            // to the last locally acknowledged revision until reopened.
            let s = self.succession.as_mut().unwrap();
            s.history.pop();
            s.committed = old;
            return false;
        }
        let s = self.succession.as_mut().unwrap();
        // Never send the next poll in the same tick as a recovered Commit.
        // Preserve the earlier rank's priority while that record propagates.
        s.defer_until = s.defer_until.max(now.saturating_add(20 * MS));
        if changed {
            s.defer_until = 0;
            s.last_beat = now;
            s.serial = 0;
            // Avoid a heartbeat overtaking the commit and provoking a sync from every peer.
            s.next_beat = now.saturating_add(20 * MS);
        }
        self.revision += 1;
        self.config.leader = leader.0 == me && !s.recover_writer && !value.closed;
        self.leader_uid = Some(format!("{:08x}", leader.0));
        self.roster = value.roster.iter().map(|id| format!("{id:08x}")).collect();
        self.departed = (0..self.roster.len() as u32)
            .filter(|i| value.departed & (1 << i) != 0)
            .collect();
        self.epoch = value.epoch;
        // A device with no seat follows the vote but keeps no marker map.
        let withheld = self.succession.as_ref().unwrap().map_withheld;
        if let (Some(op), false) = (value.edit, withheld) {
            self.learn_edit(op);
        }
        if value.closed || value.epoch != old.epoch {
            self.reconcile_intent();
        }
        if swapped {
            let incoming = (value.seats & !old.seats).trailing_zeros() as usize;
            if let Some(rot) = &mut self.succession.as_mut().unwrap().rotation {
                rot.activated(incoming, self.my_index == Some(incoming as i32), now);
            }
            self.note(
                "voter_replaced",
                (old.seats & !value.seats).trailing_zeros() as i64,
                incoming as i64,
                self.revision as i64,
            );
        }
        if changed {
            self.pending_joins.clear();
            self.record_resent.clear();
            self.item_resent.clear();
            self.lane.clear();
            if !self.markers_ready {
                self.barrier = None;
                self.next_catchup_request_ns = now;
            }
            self.note(
                "leadership_changed",
                writer as i64,
                value.term as i64,
                self.revision as i64,
            );
            self.indications
                .push(Indication::LeadershipChanged { leader });
        }
        if changed && self.is_leader() {
            self.objects_ready();
        }
        if value.closed {
            self.note("closed", self.revision as i64, 0, 0);
            self.phase = Phase::Closed;
            self.state = State::Closed;
            self.lane.clear();
            self.indications
                .push(Indication::SessionDissolved(Dissolved::Closed));
            return true;
        }
        if old.epoch != value.epoch {
            if was_leader {
                if value.roster.len() > old.roster.len() {
                    self.counters.admissions += 1;
                } else if value.departed.count_ones() > old.departed.count_ones() {
                    self.counters.departures_marked += 1;
                } else {
                    self.counters.readmissions += 1;
                }
            }
            if let Some(index) = value.roster.iter().position(|id| *id == me) {
                if self.departed.contains(&(index as u32)) {
                    if self.state == State::Ready {
                        self.state = State::Left;
                    }
                } else if self.state == State::Candidate && self.mark_left(false) {
                    self.admit_self(index, now);
                }
                if self.index().is_some() {
                    self.roster_changed();
                }
            }
        }
        if self.is_leader() && (changed || value.epoch != old.epoch) {
            self.start_catchup(now);
        }
        true
    }

    pub(super) fn authority_tick(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        self.snapshot_tick(now, out);
        if !self.ready() || self.storage_error.is_some() {
            return;
        }
        let me = self.index().unwrap() as usize;
        // Durable participants can vote while the marker layer is catching up.
        let eligible = self.store.is_some() || self.markers_ready();
        let s = self.succession.as_mut().unwrap();
        if !s.member(me) {
            return;
        }
        self.presence_tick(me, now, out);
        self.check_snapshot(now, out);
        self.retry_edit(now, out);
        let s = self.succession.as_mut().unwrap();
        if s.sync_after_restart && now >= s.next_sync {
            s.next_sync = now.saturating_add(HEARTBEAT);
            self.emit(self.revision, 0, Action::Sync, now, out);
        }
        let s = self.succession.as_mut().unwrap();
        if self.config.leader && now >= s.next_beat {
            if !self.reserve_heartbeats() {
                return;
            }
            let s = self.succession.as_mut().unwrap();
            s.serial += 1;
            s.next_beat = now.saturating_add(HEARTBEAT);
            let (term, serial) = (s.committed.term, s.serial);
            // Piggyback up to 32 boot confirmations on the scheduled
            // heartbeat. Never spend a full control frame per responder.
            let beat = if let Some(o) = s.objects.as_mut().filter(|o| !o.replies.is_empty()) {
                let tokens = (0..32)
                    .map_while(|_| o.replies.pop_first().map(|(_, token)| token))
                    .collect();
                Action::Current(serial, tokens)
            } else {
                Action::Heartbeat(serial)
            };
            self.emit(self.revision, term, beat, now, out);
        }
        let s = self.succession.as_mut().unwrap();
        if let Some(r) = &s.round {
            let elapsed = now.saturating_sub(r.started);
            let timeout = if r.stage == Stage::Poll {
                POLL_WINDOW
            } else {
                SILENCE
            };
            if elapsed >= timeout {
                // An unacknowledged first install never reached Accept. Allow
                // another alternate. Otherwise preserve the unresolved request.
                if self.config.leader && r.stage != Stage::Install {
                    s.retry = Some(r.value.clone());
                } else if r.stage == Stage::Install {
                    let incoming = (r.value.seats & !s.committed.seats).trailing_zeros();
                    if let Some(rot) = s.rotation.as_mut() {
                        rot.back_off(incoming as usize, now);
                    }
                }
                s.round = None;
                s.defer_until = now.saturating_add(DEFER);
                self.note("authority_timeout", self.revision as i64, 0, 0);
            } else if now.saturating_sub(r.sent) >= RANK_DELAY {
                self.send_round(now, out);
            }
            return;
        }
        if s.recover_writer {
            if now >= s.defer_until {
                let _ = self.begin_round(None, now, out);
            }
            return;
        }
        if self.config.leader && now >= s.defer_until {
            if let Some(value) = s.retry.take() {
                let _ = self.begin_round(Some(value), now, out);
            } else if self.handoff_tick(me, now, out) {
                // The writer resigns: nothing else is proposed this term.
            } else {
                self.flush_drops(now, out);
                if !self.authority_pending() && self.is_leader() {
                    self.replace_missing(me, now, out);
                    if !self.authority_pending() && self.is_leader() {
                        self.propose_queued_edit(now, out);
                    }
                }
            }
            return;
        }
        if !eligible || self.config.leader || now < s.defer_until || !s.reachable_majority(now) {
            return;
        }
        // The founder ranks last. The current writer is excluded. Never reassign indices.
        let rank = (1..s.committed.roster.len())
            .chain([0])
            .filter(|&i| i != owner(s.committed.term) && s.member(i))
            .position(|i| i == me)
            .unwrap_or(64);
        let silent = now.saturating_sub(s.last_beat) >= SILENCE + RANK_DELAY * rank as u64;
        // Only a voter deposes, and only on what it saw itself.
        let deposing = s.voter(me)
            && s.stalled(self.revision, now)
                .is_some_and(|past| past >= RANK_DELAY * rank as u64);
        let writer = owner(s.committed.term) as i64;
        if silent || deposing {
            if deposing && !silent {
                self.note("deposing_writer", writer, rank as i64, 0);
            }
            let _ = self.begin_round(None, now, out);
        }
    }

    pub(super) fn on_authority(&mut self, m: Authority, now: u64, out: &mut Vec<Outgoing>) {
        if m.cells != self.rotation_cells() || m.marker_limit != self.object_limit() {
            return;
        }
        let Some(s) = self.succession.as_mut() else {
            return;
        };
        if self.storage_error.is_some() || m.sender == parse_uid(&self.config.uid).unwrap() {
            return;
        }
        let from = s.committed.roster.iter().position(|uid| *uid == m.sender);
        // A lagging peer (including a former writer) may have missed the last Commit.
        // Reply to its older heartbeat or poll even after closure, when no new heartbeat
        // would otherwise advertise the missing revision.
        let seen = match m.action {
            Action::Check(_)
            | Action::Sync
            | Action::Present
            | Action::Heartbeat(_)
            | Action::Current(..)
            | Action::Request(_) => Some(m.revision),
            Action::Probe | Action::Prepare => m.revision.checked_sub(1),
            _ => None,
        };
        if let Some(seen) = seen.filter(|&rev| rev < self.revision && rev >= 1) {
            // Replay exactly the missing revision. Even a closed peer may repair the
            // terminal record. Only voters and the current writer relay history.
            // A writer that joined by snapshot holds no revision older than it.
            let relays = self.config.leader || self.my_index.is_some_and(|i| s.voter(i as usize));
            if let (true, true, Some((b, v, d))) = (now >= s.next_replay, relays, s.replay(seen)) {
                self.counters.revisions_replayed += 1;
                let s = self.succession.as_mut().unwrap();
                s.next_replay = now.saturating_add(50 * MS);
                self.emit(
                    seen + 1,
                    b,
                    Action::Commit {
                        voters: v,
                        value: d,
                    },
                    now,
                    out,
                );
            }
            return;
        }
        if self.state == State::Closed {
            return;
        }
        if m.action == Action::Sync {
            return;
        }
        if matches!(m.action, Action::Fetch | Action::Refetch(_)) {
            return self.send_snapshot(m, now, out);
        }
        if matches!(m.action, Action::State { .. } | Action::Items(..)) {
            return self.on_snapshot(m, now);
        }
        if s.objects.is_some()
            && m.revision > self.revision
            && matches!(
                m.action,
                Action::Heartbeat(_) | Action::Current(..) | Action::Present
            )
            && from.is_some()
        {
            s.sync_after_restart = true;
            if let Some(o) = &mut s.objects {
                o.announced = false;
            }
        }
        if m.revision > self.revision + 1
            || (matches!(m.action, Action::Heartbeat(_) | Action::Current(..))
                && m.revision > self.revision)
        {
            // A device that never votes skips the history when it is far behind.
            if self.fetch_snapshot(m.revision - self.revision, now, out) {
                return;
            }
            let s = self.succession.as_mut().unwrap();
            if now >= s.next_sync {
                s.next_sync = now.saturating_add(RANK_DELAY);
                self.emit(self.revision, 0, Action::Sync, now, out);
            }
            return;
        }
        let Some(sender) = from else { return };
        if let Action::Check(token) = m.action {
            if self.config.leader
                && s.member(sender)
                && owner(token) == sender
                && m.revision == self.revision
                && m.ballot == s.committed.term
            {
                if let Some(o) = &mut s.objects {
                    o.replies.insert(sender, token);
                }
            }
            return;
        }
        if let Action::Request(edit) = m.action {
            if self.config.leader
                && m.revision == self.revision
                && m.ballot == s.committed.term
                && sender == usize::from(edit.actor)
                && s.valid_edit(edit)
            {
                s.objects.as_mut().unwrap().queue(edit);
            }
            return;
        }
        if m.action == Action::Present {
            if m.revision == self.revision && m.ballot == s.committed.term && s.member(sender) {
                if let Some(rot) = s.rotation.as_mut() {
                    rot.heard(sender, now);
                }
            }
            return;
        }
        if let Action::Heartbeat(serial) | Action::Current(serial, _) = m.action {
            if m.revision == self.revision
                && m.ballot == s.committed.term
                && sender == owner(m.ballot)
                && serial > s.serial
            {
                if let (Some(o), Action::Current(_, tokens)) = (&mut s.objects, &m.action) {
                    if o.challenge.is_some_and(|token| tokens.contains(&token)) {
                        o.challenge = None;
                    }
                }
                s.serial = serial;
                s.last_beat = now;
                s.sync_after_restart = false;
                // A heartbeat ends a poll, unless the poll is against a writer that beats
                // but cannot decide anything.
                let polling = s.round.as_ref().is_some_and(|r| r.stage == Stage::Poll);
                if polling && s.stalled(self.revision, now).is_none() {
                    s.round = None;
                }
                if s.objects.as_ref().is_none_or(|o| o.challenge.is_none()) {
                    self.objects_ready();
                }
            }
            return;
        }
        if m.revision != self.revision + 1 {
            return;
        }
        if let Action::Commit { voters, value } = m.action {
            // After multiple changes a current voter may have been a nonvoter
            // at this historical slot. Validate its certificate against that slot.
            if !s.member(sender)
                || (s.rotation.is_none()
                    && sender != owner(m.ballot)
                    && !s.voter(sender)
                    && sender != owner(s.committed.term))
            {
                return;
            }
            self.commit(m.ballot, voters, value, now);
            return;
        }
        self.watch_writer(sender, &m, now);
        let s = self.succession.as_mut().unwrap();
        if !s.member(sender) || !self.ready() {
            return;
        }
        match m.action {
            Action::Install(d) => self.install(sender, m.ballot, d, now, out),
            Action::Probe | Action::Prepare | Action::Accept(_) => {
                self.vote(sender, m.ballot, m.action, now, out);
            }
            Action::Promise(_) | Action::Support | Action::Accepted | Action::Installed => {
                self.reply(sender, m.ballot, m.action, now, out);
            }
            _ => {}
        }
    }

    pub(super) fn queue_admission(
        &mut self,
        uid: u32,
        index: usize,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<MemberIndex, Refusal> {
        let mut d = self.succession.as_ref().unwrap().committed.clone();
        if index == d.roster.len() {
            if index >= 64 {
                let why = "the roster has issued all 64 indices. An index is never reused, \
                           so a session admits at most 64 distinct devices over its life, \
                           and a newcomer that restarts spends one more; start a new session"
                    .to_string();
                return Err(self.refuse("admit_join", Refusal::RosterFull, why));
            }
            d.roster.push(uid);
            // A newcomer that restarts comes back under a new identifier, so the 64
            // indices go faster than the members do: say so while some remain.
            let left = 64 - d.roster.len();
            if left <= 8 {
                self.advise(
                    "roster_indices_low",
                    format!(
                        "{left} of the session's 64 roster indices remain. An index is \
                         never reused: every new device takes one, and so does a newcomer \
                         that restarts. When none remain the session admits only returning \
                         members; plan a new session"
                    ),
                );
            }
        } else {
            d.departed &= !(1 << index);
        }
        let Some(epoch) = d.epoch.checked_add(1) else {
            let why = "the membership epoch has reached its 32-bit limit; start a new session";
            return Err(self.refuse("admit_join", Refusal::TooLate, why.to_string()));
        };
        d.epoch = epoch;
        self.propose(d, now, out)?;
        Ok(MemberIndex(index as u32))
    }

    pub(super) fn flush_drops(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let pending = self.succession.as_ref().unwrap().pending_drops;
        if pending == 0 || self.authority_pending() {
            return;
        }
        let index = pending.trailing_zeros() as usize;
        let mut d = self.succession.as_ref().unwrap().committed.clone();
        d.departed |= 1 << index;
        if let Some(epoch) = d.epoch.checked_add(1) {
            d.epoch = epoch;
            let _ = self.propose(d, now, out);
        }
    }

    pub(super) fn queue_close(&mut self, now: u64, out: &mut Vec<Outgoing>) -> Result<(), Refusal> {
        let mut d = self.succession.as_ref().unwrap().committed.clone();
        d.closed = true;
        self.propose(d, now, out)
    }

    pub(super) fn repair_join(&self, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_ref().unwrap();
        if let Some((b, v, d)) = s.history.last() {
            self.emit(
                self.revision,
                *b,
                Action::Commit {
                    voters: *v,
                    value: d.clone(),
                },
                now,
                out,
            );
        }
    }
}
