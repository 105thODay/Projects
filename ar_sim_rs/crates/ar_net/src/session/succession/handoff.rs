//! Ending a live writer's term (Decided 2 January 2027; Network Layer ICD 16.12).
//!
//! Silence ends a writer that has gone. These three rules end one that is still there:
//!
//!   * on placement, the writer resigns to a member that hears a quarter more members
//!     than it does, once that has held for ten seconds and the writer has served thirty;
//!   * before it leaves, the writer hands the office to the member that hears the most;
//!   * on function, the voters depose a writer whose change has failed twice: they back
//!     an election although its heartbeat still arrives.
//!
//! A handoff needs no message of its own. The writer proposes the decision an election
//! would have produced, a new term owned by its successor, and the voters accept it as
//! they accept any change. A durable successor revalidates before it acts, as after any
//! election it did not run itself.
use super::*;

/// The successor must hear at least five members for every four the writer hears.
const MARGIN: (u32, u32) = (5, 4);
/// That advantage must hold this long, and the writer must have served this long.
const HOLD: u64 = 10_000 * MS;
const TENURE: u64 = 30_000 * MS;
/// A report of a member's hearing counts for this long (they come once a second).
const REPORT_LIFE: u64 = 3_000 * MS;
/// A leaving writer waits this long for its handoff to be decided: two round limits.
pub(in crate::session) const HANDOFF_WAIT: u64 = 2 * SILENCE;
/// Two failed attempts at one change: two round limits and the hold-back between them.
const DEPOSE_AFTER: u64 = 2 * SILENCE + DEFER;

/// A run of attempts by the writer at one revision, as a member watches it. An attempt is
/// a round under one ballot; a retry takes a higher one. A lone round that ends without a
/// commit is no failure: a writer revalidates that way after a restart or a seat change.
#[derive(Clone, Copy)]
pub(super) struct Stall {
    revision: u64,
    /// When the first round of this run was first seen, and when any was last seen.
    since: u64,
    last: u64,
    ballot: u64,
    /// Rounds seen in this run: distinct ballots.
    attempts: u32,
}

/// A writer resends an open round every RANK_DELAY and retries after DEFER, so a run with
/// no message for this long has ended.
const RUN_ENDS: u64 = SILENCE + DEFER;

impl Succession {
    /// How far past the limit the writer's failing is: it has tried a change at this
    /// revision at least twice, over two round limits and the hold-back between them, and
    /// is still trying. None if it is not failing.
    pub(super) fn stalled(&self, revision: u64, now: u64) -> Option<u64> {
        let run = self.stall?;
        let waited = now.saturating_sub(run.since);
        let failing = run.revision == revision
            && run.attempts >= 2
            && waited >= DEPOSE_AFTER
            && now.saturating_sub(run.last) <= RUN_ENDS;
        failing.then_some(waited - DEPOSE_AFTER)
    }
}

impl Session {
    /// A member sees the writer open or press a round for the next revision. The run of
    /// attempts starts at the first such message and ends at any commit. A seat change is
    /// not counted: its failures are the incoming voter's.
    pub(super) fn watch_writer(&mut self, sender: usize, m: &Authority, now: u64) {
        let s = self.succession.as_mut().unwrap();
        if sender != owner(s.committed.term) || m.revision != self.revision + 1 {
            return;
        }
        match m.action {
            Action::Prepare | Action::Accept(_) => {
                let running =
                    |run: &Stall| run.revision == self.revision && now <= run.last + RUN_ENDS;
                match s.stall.as_mut().filter(|run| running(run)) {
                    Some(run) => {
                        run.last = now;
                        if run.ballot != m.ballot {
                            run.ballot = m.ballot;
                            run.attempts += 1;
                        }
                    }
                    None => {
                        s.stall = Some(Stall {
                            revision: self.revision,
                            since: now,
                            last: now,
                            ballot: m.ballot,
                            attempts: 1,
                        });
                    }
                }
            }
            Action::Install(_) => s.stall = None,
            _ => {}
        }
    }

    /// The members present other than this one, each with the count it last reported if
    /// that report is fresh, and its identifier.
    fn placements(&self, me: usize, now: u64) -> Vec<(usize, Option<u32>, u32)> {
        let s = self.succession.as_ref().unwrap();
        (0..s.committed.roster.len())
            .filter(|index| *index != me && s.member(*index))
            .map(|index| {
                let seat = index as i32;
                let fresh = self
                    .hearing_at
                    .get(&seat)
                    .is_some_and(|at| now < at + REPORT_LIFE);
                let count = self.hears.get(&seat).copied().filter(|_| fresh);
                (index, count, s.committed.roster[index])
            })
            .collect()
    }

    /// Who should take the office from this writer, if anyone. A leaving writer names the
    /// member that hears the most, whatever it hears itself. Otherwise the successor must
    /// have held its margin for the hold time, and this writer must have served its tenure.
    fn successor(&mut self, me: usize, now: u64) -> Option<usize> {
        let placements = self.placements(me, now);
        // Most heard first; ties, and members with no report, to the lower identifier.
        let best = |held: &[(usize, Option<u32>, u32)]| {
            held.iter()
                .min_by_key(|(_, count, uid)| (std::cmp::Reverse(count.unwrap_or(0)), *uid))
                .map(|(index, _, _)| *index)
        };
        if self.leaving_at.is_some() {
            return best(&placements);
        }
        let mine = self.transmitting(now);
        let s = self.succession.as_mut().unwrap();
        let ahead = |count: u32| count > mine && count * MARGIN.1 >= mine * MARGIN.0;
        for (index, count, _) in &placements {
            match count {
                Some(count) if ahead(*count) => {
                    s.ahead.entry(*index).or_insert(now);
                }
                // A member that lost its margin starts over; one whose report is merely
                // late keeps its clock until the report's life runs out.
                Some(_) => {
                    s.ahead.remove(index);
                }
                None => {}
            }
        }
        s.ahead
            .retain(|index, _| placements.iter().any(|(held, _, _)| held == index));
        if now < s.office_since + TENURE {
            return None;
        }
        let held: Vec<_> = placements
            .into_iter()
            .filter(|(index, count, _)| {
                count.is_some() && s.ahead.get(index).is_some_and(|since| now >= since + HOLD)
            })
            .collect();
        best(&held)
    }

    /// The writer's turn: resign if it is leaving or a member is better placed. Returns
    /// true if it proposed the handoff.
    pub(super) fn handoff_tick(&mut self, me: usize, now: u64, out: &mut Vec<Outgoing>) -> bool {
        let Some(to) = self.successor(me, now) else {
            return false;
        };
        let s = self.succession.as_ref().unwrap();
        // The term an election by the successor would have taken: its index in the low six
        // bits, above the present term and at or below the ballot this round will use.
        let ballot = ((s.highest + 64) & !63) | me as u64;
        let term = match to <= me {
            true => (ballot & !63) | to as u64,
            false => (s.highest & !63) | to as u64,
        };
        let value = Decision {
            term,
            ..s.committed.clone()
        };
        if self.begin_round(Some(value), now, out).is_err() {
            return false;
        }
        let leaving = i64::from(self.leaving_at.is_some());
        self.note("handoff_proposed", to as i64, term as i64, leaving);
        true
    }
}
