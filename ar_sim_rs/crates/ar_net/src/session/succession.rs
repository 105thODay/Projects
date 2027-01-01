//! Automatic succession: a session record that three of five voters confirm, and a writer
//! they can replace. Opt-in, through `Session::with_succession`.
//!
//! The record advances one revision at a time. Each revision is one slot, decided by a
//! two-phase vote:
//!
//!   1. Prepare. A proposer asks the voters to promise its ballot. A voter that promises
//!      also reports any value it has already accepted for this slot, and the proposer
//!      must carry forward the one accepted under the highest ballot.
//!   2. Accept. The proposer sends the value. Three acceptances choose it, and the
//!      proposer multicasts a commit that every peer applies.
//!
//! The writer is part of the record. Its term is the ballot that elected it, and the low
//! six bits of any ballot or term are the roster index of the peer that owns it. An
//! election is a revision that changes the term and nothing else. Before it starts one, a
//! successor polls the voters (probe and support), so a peer that alone lost touch with
//! the writer cannot unseat it.
//!
//! How to read this file: the types, then `valid` (which changes are legal), then the
//! proposer's side (`propose`, `begin_round`, `send_round`, `reply`), the voter's side
//! (`vote`), `commit` (what every peer applies), `authority_tick` (the timers) and
//! `on_authority` (what was heard).
//!
//! Limits. One outstanding session revision at a time. The first five immutable roster indices
//! are the acceptors. Losing a majority stalls edits. Never form a smaller electorate.
//! All peers in a run must start from the same trusted configuration. A restarted
//! acceptor must not rejoin from empty memory (no persistent storage in this prototype).
use super::*;
use cot_draft::authority::{Action, Authority, Decision};

/// One millisecond, in the nanoseconds every time here is counted in.
const MS: u64 = 1_000_000;
/// The writer sends a heartbeat this often.
const HEARTBEAT: u64 = 200 * MS;
/// With the writer silent this long, the first-ranked successor may poll. A prepare or
/// accept round also gives up after this long without three replies.
const SILENCE: u64 = 650 * MS;
/// Each lower rank waits this much longer before it polls. Also how often a round resends
/// its request, and the least time between two requests for missed revisions.
const RANK_DELAY: u64 = 120 * MS;
/// A poll must gather its three supporters within this.
const POLL_WINDOW: u64 = 240 * MS;
/// How long a peer holds back its own poll after it supports another's, or after its own
/// round times out.
const DEFER: u64 = 320 * MS;
/// The five voting seats, one bit per roster index 0 to 4.
const VOTERS: u8 = 0b11111;
/// Voters that must agree: three of five.
const QUORUM: u32 = 3;

/// Where a proposer's round stands.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Asking the voters whether they too have lost the writer (elections only).
    Poll,
    /// Asking the voters to promise this ballot.
    Prepare,
    /// Asking the voters to accept the value.
    Accept,
}

/// A ballot is unique to one proposer and slot. The proposed value becomes immutable
/// on entry to Accept. A promise may force adoption of an earlier proposal instead.
struct Round {
    stage: Stage,
    ballot: u64,
    /// The record this round will propose.
    value: Decision,
    /// The highest ballot under which any promise reported an accepted value; 0 for none.
    /// `value` is then that reported value, not the proposer's own.
    prior: u64,
    /// One bit per voter that has answered in this stage.
    replies: u8,
    /// When this stage began, for its timeout.
    started: u64,
    /// When the request last went out, for its resend.
    sent: u64,
}

/// One peer's voting state: what is committed, what it has promised and accepted as a
/// voter, its own round as a proposer, and its timers.
pub(super) struct Succession {
    /// The latest committed record.
    committed: Decision,
    /// Every commit since the session began, in order: its ballot, the voters that
    /// accepted it, and the record. The commit that made revision r is at index r - 2.
    /// Replayed to a peer that missed one.
    history: Vec<(u64, u8, Decision)>,
    /// As a voter: the highest ballot promised for the current slot; 0 for none.
    promised: u64,
    /// As a voter: the value accepted for the current slot, and its ballot.
    accepted: Option<(u64, Decision)>,
    /// The highest ballot this peer has seen or used; its next ballot goes above it.
    highest: u64,
    /// As a proposer: the round in progress.
    round: Option<Round>,
    // Retain an unresolved writer request between attempts. A timeout cannot undo
    // acceptances already recorded by other voters.
    retry: Option<Decision>,
    /// When the writer was last heard, or when it was elected.
    last_beat: u64,
    /// The newest heartbeat serial: sent, for the writer; heard, for everyone else.
    serial: u64,
    /// This peer starts no poll before this time.
    defer_until: u64,
    /// The writer's next heartbeat is due at this time.
    next_beat: u64,
    /// The earliest this peer may again ask for revisions it missed.
    next_sync: u64,
    /// The earliest this peer may again replay a commit to a lagging peer.
    next_replay: u64,
    /// One bit per roster index whose explicit departure awaits a revision.
    pending_drops: u64,
}

/// The roster index of the peer that owns a ballot or a writer term: its low six bits.
fn owner(ballot: u64) -> usize {
    (ballot & 63) as usize
}

impl Succession {
    /// Drops this peer's round and any request it meant to retry (it is leaving).
    pub(super) fn cancel_round(&mut self) {
        self.round = None;
        self.retry = None;
    }

    /// Notes an explicit departure for the writer to propose when the slot is free.
    pub(super) fn remember_drop(&mut self, index: usize) {
        self.pending_drops |= 1 << index;
    }

    /// The state every peer starts from: revision 1, with the founder as writer.
    pub(super) fn new(roster: Vec<u32>, now: u64) -> Self {
        Self {
            committed: Decision {
                // The first term: ballot number 1, owned by index 0, the founder.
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

    /// On the committed roster and not departed.
    fn member(&self, index: usize) -> bool {
        index < self.committed.roster.len() && self.committed.departed & (1u64 << index) == 0
    }

    /// Holds one of the five seats and is still a member.
    fn voter(&self, index: usize) -> bool {
        index < 5 && self.member(index)
    }

    /// Check the exact transition relative to the previous committed slot. An election
    /// cannot change membership. An edit by the incumbent cannot also elect a writer.
    fn valid(&self, value: &Decision, capacity: u32, ballot: u64) -> bool {
        let old = &self.committed;
        // Nothing follows a close. A term never goes back, never runs ahead of the ballot
        // that carries it, and always names a present member.
        if old.closed
            || value.term < old.term
            || value.term > ballot
            || !self.member(owner(value.term))
        {
            return false;
        }
        let same = value.roster == old.roster && value.departed == old.departed;
        // An election: a new writer, and the membership untouched.
        if value.term != old.term {
            return same
                && !value.closed
                && value.epoch == old.epoch
                && owner(value.term) != owner(old.term);
        }
        // A close: the membership untouched.
        if value.closed {
            return same && value.epoch == old.epoch;
        }
        // A membership change: the epoch rises by one, the roster only grows at its end,
        // and the writer stays.
        if old.epoch.checked_add(1) != Some(value.epoch)
            || value.roster.len() > 64
            || !value.roster.starts_with(&old.roster)
            || value.departed & (1 << owner(old.term)) != 0
        {
            return false;
        }
        // Exactly one thing changes: one member departs or returns, or one new uid joins.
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
    pub fn with_succession(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
    ) -> Result<Self, Refusal> {
        let me = parse_uid(&config.uid).ok_or(Refusal::Capability)?;
        let roster: Vec<_> = initial.iter().map(|u| u.0).collect();
        // Five seats need five members; the roster fits the capacity, names no uid twice,
        // and only its first member starts as the founder.
        if !(5..=64).contains(&config.capacity)
            || !(5..=config.capacity as usize).contains(&roster.len())
            || roster.iter().collect::<BTreeSet<_>>().len() != roster.len()
            || config.leader != (roster[0] == me)
        {
            return Err(Refusal::Capability);
        }
        let mut s = Self::new(config, utc_base_us);
        s.config.uid = format!("{me:08x}");
        s.roster = roster.iter().map(|u| format!("{u:08x}")).collect();
        s.leader_uid = Some(s.roster[0].clone());
        s.revision = 1;
        s.epoch = 1;
        s.phase = Phase::Match;
        // A peer on the starting roster is admitted and ready at once; the session holds
        // no markers yet, so it has nothing to catch up on.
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
            .is_some_and(|s| s.round.is_some() || s.retry.is_some())
    }

    /// Queues one authority message from this peer: control class, sent once.
    fn emit(&self, revision: u64, ballot: u64, action: Action, now: u64, out: &mut Vec<Outgoing>) {
        let frame = Draft::Authority(Authority {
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

    /// The writer proposes a change to the record. One at a time: a second request while
    /// one is pending is refused.
    fn propose(
        &mut self,
        value: Decision,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<(), Refusal> {
        if !self.is_leader() {
            return Err(Refusal::NotLeader);
        }
        if self.authority_pending() {
            return Err(Refusal::NotReady);
        }
        self.begin_round(Some(value), now, out)
    }

    /// Starts a round for the next revision. With an edit it goes straight to prepare.
    /// With none it is an election: it polls first, and proposes the current record under
    /// a new term that this peer owns.
    fn begin_round(
        &mut self,
        edit: Option<Decision>,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) -> Result<(), Refusal> {
        let me = self.index().ok_or(Refusal::NotMember)? as usize;
        let s = self.succession.as_mut().unwrap();
        // A ballot above every one seen: the next multiple of 64, plus this peer's index.
        let ballot = (s.highest.checked_add(64).ok_or(Refusal::TooLate)? & !63) | me as u64;
        let stage = if edit.is_some() {
            Stage::Prepare
        } else {
            Stage::Poll
        };
        let value = edit.unwrap_or_else(|| Decision {
            term: ballot,
            ..s.committed.clone()
        });
        if !s.valid(&value, self.config.capacity, ballot) {
            return Err(Refusal::Capability);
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
        self.send_round(now, out);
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
            Stage::Accept => Action::Accept(r.value.clone()),
        };
        self.emit(self.revision + 1, ballot, action.clone(), now, out);
        self.vote(owner(ballot), ballot, action, now, out);
    }

    /// A voter's answer to a probe, a prepare or an accept. It answers only if it holds a
    /// seat, the sender owns the ballot, and the ballot is above the committed term and
    /// not below one it has promised.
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
        let reply = match action {
            // Support a poll only if this voter has itself heard nothing from the writer
            // for the silence time, and neither it nor the sender is the writer.
            Action::Probe => {
                if sender == owner(s.committed.term)
                    || me == owner(s.committed.term)
                    || now.saturating_sub(s.last_beat) < SILENCE
                {
                    return;
                }
                // The sender outranks this peer (a lower index; anyone outranks the
                // founder), so hold back this peer's own poll.
                if sender != me && (sender < me || me == 0) {
                    s.defer_until = now.saturating_add(DEFER);
                }
                Action::Support
            }
            // Promise the ballot, and report what this voter has already accepted.
            Action::Prepare => {
                s.promised = ballot;
                s.highest = s.highest.max(ballot);
                Action::Promise(s.accepted.clone())
            }
            // Accept a legal value, unless this voter accepted a different one under the
            // same ballot.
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
        // This peer's answer to its own request is counted directly, not sent.
        if me == sender {
            self.reply(me, ballot, reply, now, out)
        } else {
            self.emit(self.revision + 1, ballot, reply, now, out);
        }
    }

    /// The proposer counts one voter's answer. Three answers advance the stage, and three
    /// acceptances commit the value.
    fn reply(
        &mut self,
        sender: usize,
        ballot: u64,
        action: Action,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) {
        let s = self.succession.as_mut().unwrap();
        if !s.voter(sender) {
            return;
        }
        // A value reported in a promise must come from a lower ballot and be a legal change.
        if let Action::Promise(Some((b, d))) = &action {
            if *b >= ballot || !s.valid(d, self.config.capacity, *b) {
                return;
            }
        }
        let Some(r) = s.round.as_mut() else { return };
        // For this round only, and once per voter.
        if r.ballot != ballot || r.replies & (1 << sender) != 0 {
            return;
        }
        match (r.stage, action) {
            (Stage::Poll, Action::Support) if now.saturating_sub(r.started) <= POLL_WINDOW => {}
            // Carry forward the value accepted under the highest ballot reported.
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
        // Three answers: the next stage, or the commit.
        r.stage = match r.stage {
            Stage::Poll => Stage::Prepare,
            Stage::Prepare => Stage::Accept,
            Stage::Accept => {
                let value = r.value.clone();
                let voters = r.replies;
                self.emit(
                    self.revision + 1,
                    ballot,
                    Action::Commit {
                        voters,
                        value: value.clone(),
                    },
                    now,
                    out,
                );
                self.commit(ballot, voters, value, now);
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
    fn commit(&mut self, ballot: u64, voters: u8, value: Decision, now: u64) {
        let s = self.succession.as_mut().unwrap();
        // The certificate names at least three seats, all held by present members; the
        // ballot is above the committed term and its owner is a member; and the value is
        // a legal next record.
        if voters & !VOTERS != 0
            || voters.count_ones() < QUORUM
            || voters as u64 & s.committed.departed != 0
            || !s.member(owner(ballot))
            || ballot <= s.committed.term
            || !s.valid(&value, self.config.capacity, ballot)
        {
            return;
        }
        let old = std::mem::replace(&mut s.committed, value.clone());
        // `changed`: this revision elected a new writer.
        let changed = value.term != old.term;
        let writer = owner(value.term);
        let leader = Uid(value.roster[writer]);
        let was_leader = self.config.leader;
        let me = parse_uid(&self.config.uid).unwrap();
        s.history.push((ballot, voters, value.clone()));
        s.pending_drops &= !value.departed;
        s.highest = s.highest.max(ballot);
        // The slot is decided: forget this voter's promise and acceptance for it, and
        // this proposer's round.
        s.promised = 0;
        s.accepted = None;
        s.round = None;
        s.retry = None;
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
        // Copy the record into the session's own fields.
        self.revision += 1;
        self.config.leader = leader.0 == me;
        self.leader_uid = Some(format!("{:08x}", leader.0));
        self.roster = value.roster.iter().map(|id| format!("{id:08x}")).collect();
        self.departed = (0..self.roster.len() as u32)
            .filter(|i| value.departed & (1 << i) != 0)
            .collect();
        self.epoch = value.epoch;
        // A new writer starts its leader-side work afresh, and a newcomer still catching
        // up asks the new writer.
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
        if value.closed {
            self.note("closed", self.revision as i64, 0, 0);
            self.phase = Phase::Closed;
            self.state = State::Closed;
            self.lane.clear();
            self.indications
                .push(Indication::SessionDissolved(Dissolved::Closed));
            return;
        }
        // A membership change: the writer that proposed it counts it, a candidate it
        // admits becomes a member, and every member is told the new roster.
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
                if !self.departed.contains(&(index as u32)) && self.state == State::Candidate {
                    self.admit_self(index, now);
                }
                if self.index().is_some() {
                    self.roster_changed();
                }
            }
        }
        // A new writer, or a new member: the writer runs a catch-up.
        if self.is_leader() && (changed || value.epoch != old.epoch) {
            self.start_catchup(now);
        }
    }

    /// The timers, run every tick for a ready member. In order: the writer's heartbeat;
    /// this peer's round, which times out or resends; the writer's retry or a queued
    /// departure; and a successor's poll, once the writer has been silent long enough
    /// for this peer's rank.
    pub(super) fn authority_tick(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        if !self.ready() {
            return;
        }
        let me = self.index().unwrap() as usize;
        let eligible = self.markers_ready();
        let s = self.succession.as_mut().unwrap();
        if !s.member(me) {
            return;
        }
        // The writer's heartbeat.
        if me == owner(s.committed.term) && now >= s.next_beat {
            s.serial += 1;
            s.next_beat = now.saturating_add(HEARTBEAT);
            let (term, serial) = (s.committed.term, s.serial);
            self.emit(self.revision, term, Action::Heartbeat(serial), now, out);
        }
        let s = self.succession.as_mut().unwrap();
        // A round in progress: give up after its timeout, or resend its request.
        if let Some(r) = &s.round {
            let elapsed = now.saturating_sub(r.started);
            let timeout = if r.stage == Stage::Poll {
                POLL_WINDOW
            } else {
                SILENCE
            };
            if elapsed >= timeout {
                if self.config.leader {
                    // Keep the slot occupied until closure, a different commit, or
                    // step-down. A fresh prepare may recover a higher accepted value.
                    s.retry = Some(r.value.clone());
                }
                s.round = None;
                s.defer_until = now.saturating_add(DEFER);
                self.note("authority_timeout", self.revision as i64, 0, 0);
            } else if now.saturating_sub(r.sent) >= RANK_DELAY {
                self.send_round(now, out);
            }
            return;
        }
        // The writer, with no round: retry its unresolved request, or propose a departure.
        if self.config.leader && now >= s.defer_until {
            if let Some(value) = s.retry.take() {
                let _ = self.begin_round(Some(value), now, out);
            } else {
                self.flush_drops(now, out);
            }
            return;
        }
        // A successor: only a peer that holds the whole retained set may seek office.
        if !eligible || self.config.leader || now < s.defer_until {
            return;
        }
        // The founder ranks last. The current writer is excluded. Never reassign indices.
        let rank = (1..s.committed.roster.len())
            .chain([0])
            .filter(|&i| i != owner(s.committed.term) && s.member(i))
            .position(|i| i == me)
            .unwrap_or(64);
        if now.saturating_sub(s.last_beat) >= SILENCE + RANK_DELAY * rank as u64 {
            let _ = self.begin_round(None, now, out);
        }
    }

    /// An authority message heard. In order: replay a commit to a sender that is behind;
    /// ask for what this peer itself has missed; take a heartbeat; apply a commit; and
    /// pass requests to `vote` and answers to `reply`.
    pub(super) fn on_authority(&mut self, m: Authority, now: u64, out: &mut Vec<Outgoing>) {
        let Some(s) = self.succession.as_mut() else {
            return;
        };
        if m.sender == parse_uid(&self.config.uid).unwrap() {
            return;
        }
        let from = s.committed.roster.iter().position(|uid| *uid == m.sender);
        // A lagging peer (including a former writer) may have missed the last Commit.
        // Reply to its older heartbeat or poll even after closure, when no new heartbeat
        // would otherwise advertise the missing revision.
        // The newest revision the sender holds, as far as its message shows.
        let seen = match m.action {
            Action::Sync | Action::Heartbeat(_) => Some(m.revision),
            Action::Probe | Action::Prepare => m.revision.checked_sub(1),
            _ => None,
        };
        if let Some(seen) = seen.filter(|&rev| rev < self.revision && rev >= 1) {
            // Replay exactly the missing revision. Even a closed peer may repair the
            // terminal record. Only voters and the current writer relay history.
            if now >= s.next_replay && (self.config.leader || self.my_index.is_some_and(|i| i < 5))
            {
                let (b, v, d) = s.history[(seen - 1) as usize].clone();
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
        // The sender is ahead of this peer: ask for the missing revisions, at most once
        // per rank delay.
        if m.revision > self.revision + 1
            || (matches!(m.action, Action::Heartbeat(_)) && m.revision > self.revision)
        {
            if now >= s.next_sync {
                s.next_sync = now.saturating_add(RANK_DELAY);
                self.emit(self.revision, 0, Action::Sync, now, out);
            }
            return;
        }
        let Some(sender) = from else { return };
        // A heartbeat counts only from the writer, for the current term and revision, and
        // only if it is newer than the last one heard. It also ends this peer's own poll.
        if let Action::Heartbeat(serial) = m.action {
            if m.revision == self.revision
                && m.ballot == s.committed.term
                && sender == owner(m.ballot)
                && serial > s.serial
            {
                s.serial = serial;
                s.last_beat = now;
                if s.round.as_ref().is_some_and(|r| r.stage == Stage::Poll) {
                    s.round = None;
                }
            }
            return;
        }
        // Everything below concerns the next revision.
        if m.revision != self.revision + 1 {
            return;
        }
        if let Action::Commit { voters, value } = m.action {
            // Only the proposer, a fixed voter or the writer may relay this decision.
            if !s.member(sender)
                || (sender != owner(m.ballot)
                    && !s.voter(sender)
                    && sender != owner(s.committed.term))
            {
                return;
            }
            self.commit(m.ballot, voters, value, now);
            return;
        }
        if !s.member(sender) || !self.ready() {
            return;
        }
        match m.action {
            Action::Probe | Action::Prepare | Action::Accept(_) => {
                self.vote(sender, m.ballot, m.action, now, out);
            }
            Action::Promise(_) | Action::Support | Action::Accepted => {
                self.reply(sender, m.ballot, m.action, now, out);
            }
            _ => {}
        }
    }

    /// The writer proposes admitting `uid` at `index`. A new index appends the uid to the
    /// roster; an old one clears its departed bit. The index is provisional until the
    /// revision commits.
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
                return Err(Refusal::RosterFull);
            }
            d.roster.push(uid);
        } else {
            d.departed &= !(1 << index);
        }
        d.epoch = d.epoch.checked_add(1).ok_or(Refusal::TooLate)?;
        self.propose(d, now, out)?;
        Ok(MemberIndex(index as u32))
    }

    /// The writer proposes the lowest-indexed queued departure, one per revision.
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

    /// The writer proposes closing the session.
    pub(super) fn queue_close(&mut self, now: u64, out: &mut Vec<Outgoing>) -> Result<(), Refusal> {
        let mut d = self.succession.as_ref().unwrap().committed.clone();
        d.closed = true;
        self.propose(d, now, out)
    }

    /// Resends the last commit to a member that is still asking to join, because it
    /// missed the revision that admitted it.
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
