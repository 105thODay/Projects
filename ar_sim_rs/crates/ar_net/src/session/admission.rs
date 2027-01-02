//! Who may still join, why a candidate waits, and how well a lobby's members hear one
//! another (HICD 4.12 and 4.17).
//!
//! A session issues at most 64 roster indices in its life, and an index is never reused.
//! So three different numbers matter, and this module reports each: the members present,
//! the indices issued, and the seats still open to a device the session has never seen.
//! A candidate that is not admitted is told why, by a message from the leader or writer.
use super::*;
use crate::api::{JoinWait, LobbyStatus, Seats, StartRule};
use cot_draft::{answer, HearingReport, JoinAnswer};

/// The indices a session can ever issue: a roster index fits in six bits of a ballot.
pub(super) const INDICES: usize = 64;
/// The application is told once the indices left fall to this, and at each one after.
const INDICES_LOW: usize = 8;
/// A lobby member reports its hearing this often, and a report older than three periods
/// no longer counts.
const HEARING_EVERY_NS: u64 = SECOND_NS;
/// A summary heard this recently counts its sender as heard: five summary periods at 3 Hz.
const HEARD_WITHIN_NS: u64 = 1_700_000_000;
/// A candidate gets the same answer at most this often.
const ANSWER_EVERY_NS: u64 = SECOND_NS;

impl Session {
    /// The three counts behind every admission (HICD 4.17).
    pub fn seats(&self) -> Seats {
        let present = self.present_mask().count_ones();
        let issued = self.roster.len() as u32;
        let free = self.config.capacity.saturating_sub(present);
        let indices_left = (INDICES as u32).saturating_sub(issued);
        Seats {
            present,
            capacity: self.config.capacity,
            issued,
            indices_left,
            open_to_returning: free.min(issued - present),
            open_to_new: free.min(indices_left),
        }
    }

    /// After a roster change: tell the application when few indices remain.
    pub(super) fn tell_indices(&mut self) {
        let left = INDICES.saturating_sub(self.roster.len());
        if left <= INDICES_LOW && left != self.told_indices {
            self.told_indices = left;
            let left = left as u32;
            self.indications.push(Indication::RosterIndicesLow { left });
        }
    }

    /// The leader or writer tells a candidate why it is not admitted now.
    pub(super) fn answer_join(
        &mut self,
        candidate: &str,
        reason: u8,
        number: u32,
        t_ns: u64,
        out: &mut Vec<Outgoing>,
    ) {
        let last = self.answered.get(candidate).copied();
        if last.is_some_and(|last| t_ns < last + ANSWER_EVERY_NS) {
            return;
        }
        // One entry a candidate on hand, and no more than the session can ever seat.
        self.answered
            .retain(|_, at| t_ns < *at + 10 * ANSWER_EVERY_NS);
        if self.answered.len() >= JOINS_HELD {
            return;
        }
        self.answered.insert(candidate.to_string(), t_ns);
        let answer = Draft::Answer(JoinAnswer {
            session: self.config.session,
            candidate: candidate.to_string(),
            sender: self.config.uid.clone(),
            reason,
            number,
            time_us: self.utc(t_ns),
        });
        out.push(Outgoing::new(&answer, Class::Control, kind::ANSWER, 0));
    }

    /// A candidate hears why it waits, and tells the application when the reason changes.
    pub(super) fn on_answer(&mut self, heard: JoinAnswer) {
        if heard.candidate != self.config.uid || self.state != State::Candidate {
            return;
        }
        let wait = match heard.reason {
            answer::ROSTER_FULL => JoinWait::RosterFull {
                capacity: heard.number,
            },
            answer::INDICES_SPENT => JoinWait::IndicesSpent,
            answer::CLOSED => JoinWait::Closed,
            answer::NEEDS_SPONSOR => JoinWait::NeedsSponsor,
            answer::INCAPABLE => JoinWait::Incapable,
            _ => return,
        };
        self.join_waits(wait);
    }

    pub(super) fn join_waits(&mut self, wait: JoinWait) {
        if self.join_wait != Some(wait) {
            self.join_wait = Some(wait);
            self.indications.push(Indication::JoinWaiting(wait));
        }
    }

    /// Why this candidate still waits, as last heard; None once it is admitted or if no
    /// answer has come.
    pub fn join_wait(&self) -> Option<JoinWait> {
        self.join_wait.filter(|_| self.state == State::Candidate)
    }

    // ------------------------------------------------------------------------- hearing

    /// The members whose summaries this device heard lately: its hearing count.
    pub(super) fn hearing(&self, t_ns: u64) -> u32 {
        let lately = |at: &&u64| t_ns < **at + HEARD_WITHIN_NS;
        self.lobby_heard.values().filter(lately).count() as u32
    }

    /// The members this device hears transmitting now: those whose avatar state arrived
    /// within the last second. A started session's hearing count.
    pub(super) fn transmitting(&self, t_ns: u64) -> u32 {
        let lately = |at: &&u64| t_ns < **at + TRANSMITTING_NS;
        self.last_heard.values().filter(lately).count() as u32
    }

    /// Each member but the party leader or writer reports its count once a second: in a
    /// lobby, for the seat order; in a cell session started from one, so that the writer
    /// can tell when another member is better placed and hand the office over.
    pub(super) fn hearing_tick(&mut self, t_ns: u64, out: &mut Vec<Outgoing>) {
        let lobby = self.phase == Phase::Lobby;
        let cell = self.phase == Phase::Match && self.policy.is_some() && self.succession.is_some();
        let member = (lobby || cell) && self.ready() && !self.config.leader;
        if !member || t_ns < self.next_hearing_ns {
            return;
        }
        self.next_hearing_ns = t_ns + HEARING_EVERY_NS;
        let hears = if lobby {
            self.hearing(t_ns)
        } else {
            self.transmitting(t_ns)
        };
        let report = Draft::Hearing(HearingReport {
            session: self.config.session,
            sender: self.config.uid.clone(),
            epoch: self.epoch,
            hears,
            time_us: self.utc(t_ns),
        });
        out.push(Outgoing::new(&report, Class::Control, kind::HEARING, 0));
    }

    /// The party leader files a report taken at the roster epoch it holds. An older one
    /// counted fewer members and says nothing about the present roster.
    pub(super) fn on_hearing_report(&mut self, report: HearingReport, t_ns: u64) {
        let index = self.roster.iter().position(|uid| *uid == report.sender);
        if let (true, true, Some(index)) = (self.config.leader, report.epoch == self.epoch, index) {
            self.hears.insert(index as i32, report.hears);
            self.hearing_at.insert(index as i32, t_ns);
        }
    }

    /// The party leader's rule for calling a lobby ready to start (HICD 4.12).
    pub fn set_start_rule(&mut self, rule: StartRule) {
        self.start_rule = rule;
    }

    /// The members present, with the count each is known to hear at this epoch, or None.
    fn coverage(&self, t_ns: u64) -> Vec<(u32, Option<u32>)> {
        let fresh = |at: &u64| t_ns < *at + 3 * HEARING_EVERY_NS;
        (0..self.roster.len() as u32)
            .filter(|index| !self.departed.contains(index))
            .map(|index| {
                let seat = index as i32;
                let count = match Some(seat) == self.my_index {
                    true => Some(self.hearing(t_ns)),
                    false => self
                        .hearing_at
                        .get(&seat)
                        .filter(|at| fresh(at))
                        .and_then(|_| self.hears.get(&seat).copied()),
                };
                (index, count)
            })
            .collect()
    }

    /// How well the lobby's members hear one another, and whether the start rule is met
    /// (HICD 4.12). None outside a lobby, or on a device that is not the party leader.
    pub fn lobby_status(&self, t_ns: u64) -> Option<LobbyStatus> {
        if self.phase != Phase::Lobby || !self.config.leader {
            return None;
        }
        let coverage = self.coverage(t_ns);
        let members = coverage.len() as u32;
        let others = members.saturating_sub(1);
        let needed = (self.start_rule.coverage * others as f32).ceil() as u32;
        let reported = coverage.iter().filter(|(_, count)| count.is_some()).count() as u32;
        let heard_enough = coverage
            .iter()
            .filter(|(_, count)| count.is_some_and(|count| count >= needed))
            .count() as u32;
        let least_heard = coverage.iter().filter_map(|(_, count)| *count).min();
        let oldest = self.hearing_at.values().min().copied();
        let waited_ns = t_ns.saturating_sub(self.lobby_changed_ns);
        let by_reports = heard_enough == members && waited_ns >= self.start_rule.observe_ns;
        let fallback = !by_reports && waited_ns >= self.start_rule.timeout_ns;
        Some(LobbyStatus {
            members,
            reported,
            heard_enough,
            needed,
            least_heard,
            oldest_report_ns: oldest.map(|at| t_ns.saturating_sub(at)),
            waited_ns,
            ready: by_reports || fallback,
            fallback,
        })
    }

    /// At `start_match`: say which members were seated without a report, and why the
    /// start may be early. The start itself is the party leader's to make.
    pub(super) fn explain_start(&mut self, t_ns: u64) {
        let Some(status) = self.lobby_status(t_ns) else {
            return;
        };
        let silent: Vec<u32> = self
            .coverage(t_ns)
            .into_iter()
            .filter_map(|(index, count)| count.is_none().then_some(index))
            .collect();
        self.note(
            "start_coverage",
            i64::from(status.reported),
            i64::from(status.members),
            i64::from(status.fallback),
        );
        if status.ready && !status.fallback {
            return;
        }
        let (rule, waited) = (self.start_rule, status.waited_ns / 1_000_000);
        let why = if status.fallback {
            format!(
                "the match started by the fallback: {waited} ms passed without every member \
                 reporting that it hears {} of the {} others (StartRule::timeout_ns is {} ms)",
                status.needed,
                status.members.saturating_sub(1),
                rule.timeout_ns / 1_000_000
            )
        } else {
            format!(
                "the match started before the start rule was met: {} of {} members had \
                 reported hearing {} others, {waited} ms after the roster last changed \
                 (StartRule::observe_ns is {} ms)",
                status.heard_enough,
                status.members,
                status.needed,
                rule.observe_ns / 1_000_000
            )
        };
        self.advise(
            "start_coverage",
            format!(
                "{why}. Members with no current report, seated by identifier: {silent:?}. A \
                 member nobody hears may be out of range; lobby_status() shows the coverage \
                 before the start."
            ),
        );
    }
}
