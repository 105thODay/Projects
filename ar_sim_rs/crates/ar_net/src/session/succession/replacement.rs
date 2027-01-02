//! A seat change occupies a normal consensus slot. No one prepares slot k+1
//! until they have durably learned slot k, including the seat mask for k+1.
use super::*;

const SUSPECT: u64 = 500 * MS;
const GRACE: u64 = 200 * MS;

pub(super) struct Rotation {
    pub cells: u8,
    pub initial: usize,
    start: u64,
    next: u64,
    seen: [Option<u64>; 64],
    retry_after: [u64; 64],
}

impl Rotation {
    pub(super) fn new(cells: u8, initial: usize, now: u64) -> Self {
        Self {
            cells,
            initial,
            start: now,
            next: now,
            seen: [None; 64],
            retry_after: [0; 64],
        }
    }
    pub(super) fn heard(&mut self, i: usize, now: u64) {
        self.seen[i] = Some(self.seen[i].unwrap_or(0).max(now));
    }
    // Start the new voter's faster cadence immediately. Otherwise its old
    // one-second standby schedule can outlast the suspicion interval.
    pub(super) fn activated(&mut self, i: usize, local: bool, now: u64) {
        if local {
            self.next = now;
        }
        self.heard(i, now);
    }
    pub(super) fn back_off(&mut self, i: usize, now: u64) {
        self.retry_after[i] = now.saturating_add(2_000 * MS);
    }
    fn available(&self, i: usize, now: u64) -> bool {
        now >= self.retry_after[i]
            && self.seen[i].is_some_and(|t| now.saturating_sub(t) < 1200 * MS)
    }
    /// When the third most recently heard of `seats` was heard: the last moment a
    /// majority of the voters was known present. None until three have been heard.
    pub(super) fn quorum_seen(&self, seats: u64) -> Option<u64> {
        let mut seen: Vec<u64> = (0..64)
            .filter(|i| seats & (1 << i) != 0)
            .filter_map(|i| self.seen[i])
            .collect();
        seen.sort_unstable_by(|a, b| b.cmp(a));
        seen.get(QUORUM as usize - 1).copied()
    }
    fn recent(&self, i: usize, now: u64) -> bool {
        self.seen[i].is_some_and(|t| now.saturating_sub(t) < SUSPECT)
    }
}

impl Succession {
    // Suppress futile poll storms. In a partition every eligible candidate
    // could otherwise solicit replies from the same two remaining voters.
    // This check can only postpone a round, never supply a missing vote.
    pub(super) fn reachable_majority(&self, now: u64) -> bool {
        self.rotation.as_ref().is_none_or(|rot| {
            (0..rot.initial)
                .filter(|&i| self.voter(i) && rot.recent(i, now))
                .count()
                >= QUORUM as usize
        })
    }

    pub(super) fn valid_swap(&self, new: u64) -> bool {
        let Some(rot) = &self.rotation else {
            return false;
        };
        let old = self.committed.seats;
        let add = new & !old;
        let remove = old & !new;
        let to = add.trailing_zeros() as usize;
        let from = remove.trailing_zeros() as usize;
        add.count_ones() == 1
            && remove.count_ones() == 1
            && to < rot.initial
            && self.member(to)
            && from % rot.cells as usize == to % rot.cells as usize
    }
}

impl Session {
    /// Bit i refers to permanent roster index i, even after a departure.
    pub fn voter_mask(&self) -> Option<u64> {
        self.succession.as_ref().map(|s| s.committed.seats)
    }

    pub(super) fn rotation_cells(&self) -> u8 {
        self.succession
            .as_ref()
            .and_then(|s| s.rotation.as_ref())
            .map_or(0, |r| r.cells)
    }

    /// Summaries help discover alternates. Only the exact next revision
    /// can be staged and only a successful durable install unlocks Accept.
    pub fn on_summary_at(&mut self, sender: i32, epoch: u32, now: u64) {
        self.on_summary(sender, epoch);
        let Some(s) = self.succession.as_mut() else {
            return;
        };
        if epoch == self.epoch && s.member(sender as usize) {
            if let Some(rot) = &mut s.rotation {
                rot.heard(sender as usize, now);
            }
        }
    }

    pub(super) fn presence_tick(&mut self, me: usize, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        let voter = s.voter(me);
        let Some(rot) = &mut s.rotation else { return };
        rot.heard(me, now);
        if now >= rot.next {
            rot.next = now.saturating_add(if voter { HEARTBEAT } else { 1000 * MS });
            let term = s.committed.term;
            self.emit(self.revision, term, Action::Present, now, out);
        }
    }

    pub(super) fn replace_missing(&mut self, me: usize, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_ref().unwrap();
        let Some(rot) = &s.rotation else { return };
        if now.saturating_sub(rot.start) < 1000 * MS {
            return;
        }
        // Suspicion only schedules work. A recent presence never counts as a vote.
        if !s.reachable_majority(now) {
            return;
        }
        for from in 0..rot.initial {
            if from == me || s.committed.seats & (1 << from) == 0 {
                continue;
            }
            let last = rot.seen[from].unwrap_or(rot.start);
            if s.member(from) && now.saturating_sub(last) < SUSPECT + GRACE {
                continue;
            }
            for to in 0..rot.initial {
                if !rot.available(to, now) || s.voter(to) {
                    continue;
                }
                let seats = (s.committed.seats & !(1 << from)) | (1 << to);
                if !s.valid_swap(seats) {
                    continue;
                }
                let value = Decision {
                    seats,
                    ..s.committed.clone()
                };
                let _ = self.propose(value, now, out);
                return;
            }
        }
    }

    // The incoming peer stages the full decision against the same history. It
    // is not an old acceptor. Its staging record never answers a Prepare.
    pub(super) fn install(
        &mut self,
        sender: usize,
        b: u64,
        d: Decision,
        now: u64,
        out: &mut Vec<Outgoing>,
    ) {
        let Some(me) = self.index().map(|i| i as usize) else {
            return;
        };
        let s = self.succession.as_mut().unwrap();
        if s.rotation.is_none()
            || !s.member(sender)
            || owner(b) != sender
            || b <= s.committed.term
            || !s.valid(&d, self.config.capacity, b)
        {
            return;
        }
        if d.seats & !s.committed.seats != 1 << me {
            if sender == me {
                self.emit(self.revision + 1, b, Action::Install(d), now, out);
            }
            return;
        }
        if let Some((prior, value)) = &s.accepted {
            if b < *prior || b == *prior && value != &d {
                return;
            }
        }
        if s.accepted.as_ref().is_none_or(|(prior, _)| *prior != b) {
            s.highest = s.highest.max(b);
            s.accepted = Some((b, d));
            if !self.checkpoint() {
                return;
            }
        }
        if me == sender {
            self.reply(me, b, Action::Installed, now, out);
        } else {
            self.emit(self.revision + 1, b, Action::Installed, now, out);
        }
    }
}
