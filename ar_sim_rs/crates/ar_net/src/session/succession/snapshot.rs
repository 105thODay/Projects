//! A device outside the starting roster can never hold a voting seat, so it needs the
//! session's state and not the history behind it. When it finds itself more than a few
//! revisions behind, it asks the writer for a snapshot: the latest commit and the marker
//! map. Its history then starts at that commit. A starting member still replays every
//! revision, because its store must hold an unbroken history to vote from.
use super::*;
use cot_draft::authority::{MarkerEdit, ITEMS_TEXT};

/// Up to this many revisions behind, replaying costs less than a snapshot.
const REPLAY_UP_TO: u64 = 4;
/// A device asks again after this long, and the writer answers at most this often.
const FETCH_EVERY: u64 = 1000 * MS;
const ANSWER_EVERY: u64 = 500 * MS;

/// A snapshot whose marker map is still arriving.
pub(super) struct Snapshot {
    revision: u64,
    ballot: u64,
    voters: u64,
    value: Decision,
    parts: u8,
    got: BTreeMap<u8, Vec<MarkerEdit>>,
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
}

impl Session {
    /// This device is behind by `gap` revisions. One that skips history and is far behind
    /// asks for a snapshot; returns false when it should ask for a replay as before.
    pub(super) fn fetch_snapshot(&mut self, gap: u64, now: u64, out: &mut Vec<Outgoing>) -> bool {
        let me = parse_uid(&self.config.uid).unwrap();
        let s = self.succession.as_mut().unwrap();
        if gap <= REPLAY_UP_TO || !s.skips_history(me) {
            return false;
        }
        if now >= s.next_fetch {
            s.next_fetch = now.saturating_add(FETCH_EVERY);
            self.emit(self.revision, 0, Action::Fetch, now, out);
        }
        true
    }

    /// The writer's answer to a fetch: the latest commit, then the marker map in as many
    /// messages as its text needs. Every device packs the map the same way.
    pub(super) fn send_snapshot(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        let Some((ballot, voters, value)) = s.history.last().cloned() else {
            return;
        };
        if !self.config.leader || now < s.next_state {
            return;
        }
        s.next_state = now.saturating_add(ANSWER_EVERY);
        let mut parts: Vec<Vec<MarkerEdit>> = Vec::new();
        let mut room = 0;
        for edit in self.object_records().into_iter().flatten().map(|(_, e)| *e) {
            let size = edit.to_string().len() + 1;
            if parts.is_empty() || size > room {
                parts.push(Vec::new());
                room = ITEMS_TEXT;
            }
            room -= size;
            parts.last_mut().unwrap().push(edit);
        }
        let items: usize = parts.iter().map(Vec::len).sum();
        self.note(
            "snapshot_sent",
            self.revision as i64,
            items as i64,
            parts.len() as i64,
        );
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
    /// roster this device already holds, and only starting members hold its seats.
    pub(super) fn on_snapshot(&mut self, m: Authority, now: u64) {
        let me = parse_uid(&self.config.uid).unwrap();
        let limit = usize::from(self.object_limit());
        let s = self.succession.as_mut().unwrap();
        if !s.skips_history(me) || m.revision <= self.revision + 1 {
            return;
        }
        match m.action {
            Action::State {
                voters,
                parts,
                value,
            } => {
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
                if !sound || s.snapshot.as_ref().is_some_and(same) {
                    return;
                }
                s.snapshot = Some(Snapshot {
                    revision: m.revision,
                    ballot: m.ballot,
                    voters,
                    value,
                    parts,
                    got: BTreeMap::new(),
                });
            }
            Action::Items(part, edits) => match &mut s.snapshot {
                Some(held)
                    if held.revision == m.revision
                        && held.ballot == m.ballot
                        && part <= held.parts =>
                {
                    held.got.insert(part, edits);
                }
                _ => return,
            },
            _ => return,
        }
        if s.snapshot
            .as_ref()
            .is_some_and(|held| held.got.len() == usize::from(held.parts))
        {
            let held = s.snapshot.take().unwrap();
            self.install_snapshot(held, limit, now);
        }
    }

    /// Adopts a complete snapshot as the session's state. The marker controls stay locked
    /// until the writer's next heartbeat confirms the revision, as after any catch-up.
    fn install_snapshot(&mut self, held: Snapshot, limit: usize, now: u64) {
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
                return;
            }
        }
        if items.len() > limit {
            return;
        }
        let count = items.len();
        let s = self.succession.as_mut().unwrap();
        let leader = Uid(value.roster[owner(value.term)]);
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
        if let Some(objects) = &mut s.objects {
            objects.items = items;
            objects.announced = false;
            s.sync_after_restart = true;
        }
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
        self.note(
            "snapshot_installed",
            revision as i64,
            count as i64,
            members as i64,
        );
        self.indications
            .push(Indication::LeadershipChanged { leader });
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
}
