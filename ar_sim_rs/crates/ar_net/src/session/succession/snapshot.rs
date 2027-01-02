//! A device outside the starting roster can never hold a voting seat, so it needs the
//! session's state and not the history behind it. When it finds itself more than a few
//! revisions behind, it asks the writer for a snapshot: the latest commit and the marker
//! map. Its history then starts at that commit. A starting member still replays every
//! revision, because its store must hold an unbroken history to vote from.
//!
//! Only an admitted member may receive or keep the marker map (Decided 2 January 2027).
//! A candidate gets the commit alone, which holds the roster it needs to learn its own
//! admission; it follows the vote from there without the map, and fetches the map once it
//! has a seat. The rule binds both ends: the writer sends the map only to a seated member,
//! and a device assembles one only when the snapshot's roster lists it.
use super::*;
use cot_draft::authority::{MarkerEdit, ITEMS_TEXT};

/// Up to this many revisions behind, replaying costs less than a snapshot.
const REPLAY_UP_TO: u64 = 4;
/// A device asks again after this long, and the writer answers at most this often.
const FETCH_EVERY: u64 = 1000 * MS;
const ANSWER_EVERY: u64 = 500 * MS;
/// The map arrives in one burst, so a part still missing this long after it is lost; the
/// device asks for the missing parts alone, and the writer resends at most this often.
const PART_RETRY: u64 = 250 * MS;
/// An assembly older than this belongs to a revision the session has likely left.
const ASSEMBLY_LIFE: u64 = 2000 * MS;

/// A snapshot whose marker map is still arriving.
pub(super) struct Snapshot {
    revision: u64,
    ballot: u64,
    voters: u64,
    value: Decision,
    parts: u8,
    got: BTreeMap<u8, Vec<MarkerEdit>>,
    started: u64,
    ask_at: u64,
}

impl Snapshot {
    /// Bit n - 1 set for each part n not yet held.
    fn missing(&self) -> u64 {
        (1..=self.parts)
            .filter(|part| !self.got.contains_key(part))
            .fold(0, |mask, part| mask | 1 << (part - 1))
    }
}

impl Succession {
    /// This device is outside the starting roster: it never votes and keeps no history
    /// older than its snapshot.
    fn skips_history(&self, me: u32) -> bool {
        !self.committed.roster[..self.founders].contains(&me)
    }

    /// The commit that produced revision `seen + 1`, if this device still holds it.
    pub(super) fn replay(&self, seen: u64) -> Option<(u64, u64, Decision)> {
        let index = (seen - 1).checked_sub(self.base)?;
        self.history.get(index as usize).cloned()
    }

    /// The marker map in `Items` messages, each within the text budget. Every device packs
    /// a given map the same way, so part n means the same edits whoever sends it.
    fn packed(&self) -> Vec<Vec<MarkerEdit>> {
        let mut parts: Vec<Vec<MarkerEdit>> = Vec::new();
        let mut room = 0;
        let items = self
            .objects
            .iter()
            .flat_map(|objects| objects.items.values());
        for edit in items {
            let size = edit.to_string().len() + 1;
            if parts.is_empty() || size > room {
                parts.push(Vec::new());
                room = ITEMS_TEXT;
            }
            room -= size;
            parts.last_mut().unwrap().push(*edit);
        }
        parts
    }
}

impl Session {
    fn fetch(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        s.next_fetch = now.saturating_add(FETCH_EVERY);
        s.first_fetch.get_or_insert(now);
        self.counters.snapshot_fetches += 1;
        self.emit(self.revision, 0, Action::Fetch, now, out);
    }

    /// This device is behind by `gap` revisions. One that skips history and is far behind
    /// asks for a snapshot; returns false when it should ask for a replay as before.
    pub(super) fn fetch_snapshot(&mut self, gap: u64, now: u64, out: &mut Vec<Outgoing>) -> bool {
        let me = parse_uid(&self.config.uid).unwrap();
        let s = self.succession.as_ref().unwrap();
        if gap <= REPLAY_UP_TO || !s.skips_history(me) {
            return false;
        }
        if now >= s.next_fetch {
            self.fetch(now, out);
        }
        true
    }

    /// Each tick: drop an assembly that has gone stale, ask again for the parts of one
    /// that is incomplete, and, once this device has a seat, fetch the map it was denied
    /// as a candidate.
    pub(super) fn snapshot_tick(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let seated = self.index().is_some();
        let s = self.succession.as_mut().unwrap();
        if let Some(held) = &mut s.snapshot {
            if now >= held.started.saturating_add(ASSEMBLY_LIFE) {
                s.snapshot = None;
                self.counters.snapshots_dropped += 1;
            } else if now >= held.ask_at {
                held.ask_at = now.saturating_add(PART_RETRY);
                let (revision, ballot, parts) = (held.revision, held.ballot, held.missing());
                self.counters.snapshot_refetches += 1;
                self.emit(revision, ballot, Action::Refetch(parts), now, out);
            }
            return;
        }
        // The moment it gets a seat, a device asks for the map it was denied as a
        // candidate: the wait it served as a candidate does not count against it.
        if seated && !std::mem::replace(&mut s.seated, seated) {
            s.next_fetch = now;
        }
        if s.map_withheld && seated && now >= s.next_fetch {
            self.fetch(now, out);
        }
    }

    /// The writer's answer to a fetch. A seated member gets the latest commit and the
    /// marker map, or only the parts it says it lacks; anyone else gets the commit alone.
    pub(super) fn send_snapshot(&mut self, m: Authority, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        let Some((ballot, voters, value)) = s.history.last().cloned() else {
            return;
        };
        if !self.config.leader {
            return;
        }
        let from = s.committed.roster.iter().position(|uid| *uid == m.sender);
        let seated = from.is_some_and(|index| s.member(index));
        let parts = if seated { s.packed() } else { Vec::new() };
        if let Action::Refetch(wanted) = m.action {
            // Only for the snapshot the writer would send now; an older one is fetched whole.
            let current = seated && m.revision == self.revision && m.ballot == ballot;
            if !current || now < s.next_parts {
                return;
            }
            s.next_parts = now.saturating_add(PART_RETRY);
            for (index, edits) in parts
                .into_iter()
                .enumerate()
                .filter(|(i, _)| wanted >> i & 1 == 1)
            {
                self.counters.snapshot_parts_sent += 1;
                let items = Action::Items(index as u8 + 1, edits);
                self.emit(self.revision, ballot, items, now, out);
            }
            return;
        }
        let limit = if seated {
            &mut s.next_state
        } else {
            &mut s.next_header
        };
        if now < *limit {
            return;
        }
        *limit = now.saturating_add(ANSWER_EVERY);
        let items: usize = parts.iter().map(Vec::len).sum();
        self.note(
            "snapshot_sent",
            self.revision as i64,
            items as i64,
            parts.len() as i64,
        );
        self.counters.snapshot_headers_sent += 1;
        self.counters.snapshot_parts_sent += parts.len() as u64;
        let state = Action::State {
            voters,
            parts: parts.len() as u8,
            value,
        };
        self.emit(self.revision, ballot, state, now, out);
        for (part, edits) in parts.into_iter().enumerate() {
            let items = Action::Items(part as u8 + 1, edits);
            self.emit(self.revision, ballot, items, now, out);
        }
    }

    /// A snapshot's commit or one part of its marker map. The device trusts it as it trusts
    /// a commit, on a member's word, and checks what it can: the message comes from the
    /// writer it names, a quorum of its voters signed it, its roster extends the starting
    /// roster this device already holds, and only starting members hold its seats. It
    /// assembles a marker map only when that roster lists it as present.
    pub(super) fn on_snapshot(&mut self, m: Authority, now: u64) {
        let me = parse_uid(&self.config.uid).unwrap();
        let limit = usize::from(self.object_limit());
        let s = self.succession.as_mut().unwrap();
        if !s.skips_history(me) {
            return;
        }
        match m.action {
            Action::State {
                voters,
                parts,
                value,
            } => {
                let seat = value.roster.iter().position(|uid| *uid == me);
                let listed = seat.is_some_and(|seat| value.departed & (1 << seat) == 0);
                // Far behind, or seated at last and owed the map withheld from a candidate.
                let wanted = m.revision > self.revision + 1
                    || (s.map_withheld && listed && m.revision >= self.revision);
                let writer = owner(value.term);
                let sound = value.roster.starts_with(&s.committed.roster[..s.founders])
                    && value.roster.len() <= 64
                    && value.roster.get(writer) == Some(&m.sender)
                    && value.departed & (1 << writer) == 0
                    && value.term <= m.ballot
                    && value.seats >> s.founders == 0
                    && value.seats & value.departed == 0
                    && (voters & value.seats).count_ones() >= QUORUM
                    && !value.closed
                    && usize::from(parts) <= limit;
                let same = |held: &Snapshot| held.revision == m.revision && held.ballot == m.ballot;
                if !wanted || !sound || s.snapshot.as_ref().is_some_and(same) {
                    return;
                }
                // A newer commit supersedes an assembly in progress.
                if s.snapshot.take().is_some() {
                    self.counters.snapshots_dropped += 1;
                }
                let s = self.succession.as_mut().unwrap();
                let held = Snapshot {
                    revision: m.revision,
                    ballot: m.ballot,
                    voters,
                    value,
                    parts: if listed { parts } else { 0 },
                    got: BTreeMap::new(),
                    started: now,
                    ask_at: now.saturating_add(PART_RETRY),
                };
                if held.parts > 0 {
                    s.snapshot = Some(held);
                } else {
                    self.install_snapshot(held, listed, limit, now);
                }
            }
            Action::Items(part, edits) => {
                let Some(held) = &mut s.snapshot else { return };
                if held.revision != m.revision || held.ballot != m.ballot || part > held.parts {
                    return;
                }
                held.got.insert(part, edits);
                // More edits than the cap can only be a malformed or hostile map.
                if held.got.values().map(Vec::len).sum::<usize>() > limit {
                    s.snapshot = None;
                    self.counters.snapshots_dropped += 1;
                } else if held.missing() == 0 {
                    let held = s.snapshot.take().unwrap();
                    self.install_snapshot(held, true, limit, now);
                }
            }
            _ => {}
        }
    }

    /// Adopts a complete snapshot as the session's state, with its marker map if this
    /// device has a seat. The marker controls stay locked until the writer's next
    /// heartbeat confirms the revision, as after any catch-up.
    fn install_snapshot(&mut self, held: Snapshot, with_map: bool, limit: usize, now: u64) {
        let me = parse_uid(&self.config.uid).unwrap();
        let Snapshot {
            revision,
            ballot,
            voters,
            value,
            got,
            ..
        } = held;
        let members = value.roster.len();
        let mut items = BTreeMap::new();
        for edit in got.into_values().flatten() {
            // One edit an item, by a seat the roster has issued.
            if usize::from(edit.actor) >= members || items.insert(edit.item, edit).is_some() {
                self.counters.snapshots_dropped += 1;
                return;
            }
        }
        if items.len() > limit {
            self.counters.snapshots_dropped += 1;
            return;
        }
        let count = items.len();
        let s = self.succession.as_mut().unwrap();
        let leader = Uid(value.roster[owner(value.term)]);
        let changed = leader.0 != s.committed.roster[owner(s.committed.term)];
        s.committed = Decision {
            edit: None,
            ..value.clone()
        };
        s.base = revision - 2;
        s.history = vec![(ballot, voters, value.clone())];
        s.highest = s.highest.max(ballot);
        (s.promised, s.accepted, s.round, s.retry) = (0, None, None, None);
        s.recover_writer = false;
        (s.last_beat, s.serial, s.defer_until) = (now, 0, 0);
        (s.office_since, s.stall) = (now, None);
        s.ahead.clear();
        if let Some(objects) = &mut s.objects {
            s.map_withheld = !with_map;
            if with_map {
                objects.items = items;
                objects.announced = false;
                s.sync_after_restart = true;
            }
        }
        let first = self.revision != revision;
        self.revision = revision;
        self.config.leader = false;
        self.leader_uid = Some(format!("{:08x}", leader.0));
        self.roster = value.roster.iter().map(|id| format!("{id:08x}")).collect();
        self.departed = (0..members as u32)
            .filter(|i| value.departed & (1 << i) != 0)
            .collect();
        self.epoch = value.epoch;
        // A store that cannot take the snapshot fences this instance, as at any commit.
        if !self.checkpoint() {
            return;
        }
        self.counters.snapshots_installed += 1;
        self.note(
            "snapshot_installed",
            revision as i64,
            count as i64,
            i64::from(with_map),
        );
        if changed || first {
            self.indications
                .push(Indication::LeadershipChanged { leader });
        }
        if let Some(index) = value.roster.iter().position(|id| *id == me) {
            let present = !self.departed.contains(&(index as u32));
            if present && self.state == State::Candidate && self.mark_left(false) {
                self.admit_self(index, now);
            }
            if self.index().is_some() {
                self.roster_changed();
            }
        }
    }

    /// The marker map is confirmed: record how long this device waited for it.
    pub(in crate::session) fn map_confirmed(&mut self) {
        let first = self.succession.as_mut().and_then(|s| s.first_fetch.take());
        if let (Some(first), 0) = (first, self.counters.map_wait_ns) {
            self.counters.map_wait_ns = self.clock_ns.saturating_sub(first).max(1);
        }
    }
}
