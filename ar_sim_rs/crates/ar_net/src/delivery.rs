//! What a renderer receives (HICD 5.8), and the bounded memory behind it (5.9). The
//! transport files every event and avatar state it hears here; the renderer drains one
//! logical input for each event, however many copies and repairs arrived, and the newest
//! valid pose for each member.
use std::collections::{BTreeSet, VecDeque};

use crate::api::{
    AvatarSample, Delivery, InputDelivery, MemberIndex, Usage, DELIVERIES_HELD, POSE_HISTORY,
    RECEIVE_WINDOW,
};

/// What one owner's event sequence turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Not heard before: deliver it.
    New,
    /// Heard before, or older than the window remembers: drop it.
    Duplicate,
    /// A sequence at or below one already heard, with a later onset: the owner restarted
    /// and is counting again. Its window starts over and the event is delivered.
    Restarted,
}

/// The event sequences heard from one owner. Everything at or below `floor` counts as
/// heard; `seen` holds the sequences above it, at most `RECEIVE_WINDOW`.
#[derive(Default)]
struct Window {
    floor: i64,
    // Durable owners use disjoint blocks. Volatile owners can only infer
    // restarts from a strictly advancing onset clock.
    block: Option<i64>,
    retired_onset: Option<i64>,
    seen: BTreeSet<i64>,
    /// The newest onset heard, and the highest sequence, to tell a restart from a repeat.
    newest_onset_us: i64,
    highest: i64,
    /// Sequences this device asked the owner to resend.
    asked: BTreeSet<i64>,
}

/// One member's avatar track: its newest samples, oldest first.
#[derive(Default)]
struct Track {
    history: VecDeque<AvatarSample>,
    /// Newer than the last drain.
    fresh: bool,
}

pub(crate) struct Inbox {
    windows: Vec<Window>,
    tracks: Vec<Track>,
    /// Inputs and track endings, in arrival order. Avatar states are not queued: a drain
    /// reads each fresh track's newest sample, so they cannot pile up.
    queue: VecDeque<Delivery>,
    pub(crate) usage: Usage,
}

impl Inbox {
    pub(crate) fn new(participants: usize) -> Inbox {
        Inbox {
            windows: (0..participants).map(|_| Window::default()).collect(),
            tracks: (0..participants).map(|_| Track::default()).collect(),
            queue: VecDeque::new(),
            usage: Usage::default(),
        }
    }

    /// A reseating: every index names another device now. What waits for the renderer
    /// stays; it is stamped with the seating it came from.
    pub(crate) fn reseat(&mut self) {
        self.windows.iter_mut().for_each(|w| *w = Window::default());
        self.tracks.iter_mut().for_each(|t| *t = Track::default());
    }

    /// Whether `sequence` of `owner` needs no repair: heard, or too old to ask for.
    pub(crate) fn has(&self, owner: usize, sequence: i64) -> bool {
        let window = &self.windows[owner];
        sequence <= window.floor || window.seen.contains(&sequence)
    }

    /// This device asked `owner` to resend these.
    pub(crate) fn asked(&mut self, owner: usize, sequences: &[i64]) {
        let window = &mut self.windows[owner];
        window
            .asked
            .extend(sequences.iter().copied().filter(|s| *s > window.floor));
        while window.asked.len() > RECEIVE_WINDOW {
            window.asked.pop_first();
        }
    }

    /// Advance once on either an input or a summary. Never roll back an
    /// owner or ask for the unused tail of the previous allocation.
    pub(crate) fn advance_block(&mut self, owner: usize, base: i64) -> bool {
        let w = &mut self.windows[owner];
        if let Some(old) = w.block {
            if old >= base {
                return old == base;
            }
        }
        *w = Window {
            floor: base,
            block: Some(base),
            ..Default::default()
        };
        true
    }

    /// Files an event of `owner`. Returns what it was and whether it answered a repair.
    pub(crate) fn event(&mut self, owner: usize, sequence: i64, onset_us: i64) -> (Heard, bool) {
        let window = &mut self.windows[owner];
        if window.retired_onset.is_some_and(|t| onset_us <= t) {
            return (Heard::Duplicate, false);
        }
        let repaired = window.asked.remove(&sequence);
        if sequence <= window.floor || window.seen.contains(&sequence) {
            // The same sequence with a later onset than anything heard is a new run of
            // the owner, not a repeat: a repeat carries its first onset.
            if window.block.is_some() || onset_us <= window.newest_onset_us {
                return (Heard::Duplicate, repaired);
            }
            *window = Window {
                retired_onset: Some(window.newest_onset_us),
                ..Default::default()
            };
            let window = &mut self.windows[owner];
            window.seen.insert(sequence);
            (window.newest_onset_us, window.highest) = (onset_us, sequence);
            return (Heard::Restarted, false);
        }
        window.seen.insert(sequence);
        window.newest_onset_us = window.newest_onset_us.max(onset_us);
        window.highest = window.highest.max(sequence);
        // Keep the window to its size: the oldest sequence leaves, and every gap below it
        // is an event that can no longer be asked for.
        while window.seen.len() > RECEIVE_WINDOW {
            let oldest = window.seen.pop_first().unwrap();
            self.usage.events_expired += (oldest - window.floor - 1).max(0) as u64;
            window.floor = oldest;
        }
        window.asked.retain(|asked| *asked > window.floor);
        self.usage.receive_window_peak = self.usage.receive_window_peak.max(window.seen.len());
        (Heard::New, repaired)
    }

    /// Queues an input for the renderer. At the limit the oldest waiting input goes.
    pub(crate) fn input(&mut self, input: InputDelivery) {
        self.push(Delivery::Input(input));
    }

    fn push(&mut self, delivery: Delivery) {
        if self.queue.len() >= DELIVERIES_HELD {
            self.queue.pop_front();
            self.usage.deliveries_dropped += 1;
        }
        self.queue.push_back(delivery);
        self.usage.deliveries_peak = self.usage.deliveries_peak.max(self.queue.len());
    }

    /// Files an avatar state. False if it is no newer than the member's last: a reordered
    /// or repeated frame. Only volatile senders can restart with a lower sequence and later time.
    pub(crate) fn state(&mut self, durable: bool, sample: AvatarSample) -> bool {
        let Some(track) = self.tracks.get_mut(sample.member.0 as usize) else {
            return false;
        };
        if let Some(last) = track.history.back() {
            if sample.sequence <= last.sequence && (durable || sample.sample.0 <= last.sample.0) {
                return false;
            }
            if sample.sequence <= last.sequence {
                track.history.clear();
            }
        }
        if track.history.len() >= POSE_HISTORY {
            track.history.pop_front();
        }
        track.history.push_back(sample);
        track.fresh = true;
        true
    }

    /// A member's track ended. Its pose history goes; its event window stays, since its
    /// index is never reused and a late copy must still be recognized.
    pub(crate) fn end(&mut self, member: usize, received_ns: u64) {
        let Some(track) = self.tracks.get_mut(member) else {
            return;
        };
        if track.history.is_empty() {
            return;
        }
        *track = Track::default();
        let member = MemberIndex(member as u32);
        self.push(Delivery::TrackEnded {
            member,
            received_ns,
        });
    }

    /// The member's samples still held, oldest first.
    pub(crate) fn history(&self, member: usize) -> impl Iterator<Item = &AvatarSample> {
        self.tracks
            .get(member)
            .into_iter()
            .flat_map(|t| t.history.iter())
    }

    /// Hands the renderer what arrived since the last drain: inputs and track endings in
    /// order, then the newest sample of each member whose track changed.
    pub(crate) fn drain(&mut self, t_ns: u64, out: &mut Vec<Delivery>) {
        for delivery in self.queue.drain(..) {
            if let Delivery::Input(input) = &delivery {
                let wait = t_ns.saturating_sub(input.received_ns);
                self.usage.dequeue_wait_ns += wait;
                self.usage.dequeue_worst_ns = self.usage.dequeue_worst_ns.max(wait);
                self.usage.inputs_delivered += 1;
            }
            out.push(delivery);
        }
        for track in &mut self.tracks {
            if let (true, Some(newest)) = (std::mem::take(&mut track.fresh), track.history.back()) {
                out.push(Delivery::Avatar(*newest));
            }
        }
    }

    pub(crate) fn waiting(&self) -> usize {
        self.queue.len() + self.tracks.iter().filter(|t| t.fresh).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_edge_never_turns_an_old_copy_into_a_new_action() {
        let mut inbox = Inbox::new(2);
        let size = RECEIVE_WINDOW as i64;
        // Sequence 2 never arrives; everything else up to three past the window does.
        for sequence in (1..=size + 3).filter(|s| *s != 2) {
            assert_eq!(inbox.event(0, sequence, 1_000 + sequence).0, Heard::New);
        }
        // The window holds the newest RECEIVE_WINDOW, from 4 up. Sequences 1 and 3 aged out
        // of it, and the gap at 2 went with them: an input that can no longer be asked for.
        assert_eq!(inbox.usage.events_expired, 1, "sequence 2 left unheard");
        assert_eq!(inbox.usage.receive_window_peak, RECEIVE_WINDOW);
        assert!(inbox.has(0, 2) && inbox.has(0, 3) && inbox.has(0, 4));
        assert!(inbox.has(0, size + 3) && !inbox.has(0, size + 4));
        // A copy from below the edge (evicted, or never heard), at the edge, just above
        // it, and of the newest: none becomes a new action.
        for sequence in [1, 2, 3, 4, size + 3] {
            assert_eq!(
                inbox.event(0, sequence, 1_000 + sequence).0,
                Heard::Duplicate,
                "sequence {sequence}"
            );
        }
        // A restarted owner counts from 1 again, later in time: delivered, window anew.
        assert_eq!(inbox.event(0, 1, 9_000_000).0, Heard::Restarted);
        assert_eq!(inbox.event(0, 1, 9_000_000).0, Heard::Duplicate);
        assert_eq!(inbox.event(0, 2, 9_000_100).0, Heard::New);
        // The other owner's window is its own.
        assert_eq!(inbox.event(1, 1, 5).0, Heard::New);
    }
}

#[test]
fn bounded_repair_history_and_new_boot_floor() {
    let mut inbox = Inbox::new(2);
    assert!(inbox.advance_block(1, 0));
    for n in 1..=4096 {
        inbox.asked(1, &[n]);
    }
    assert_eq!(inbox.windows[1].asked.len(), RECEIVE_WINDOW);
    assert!(inbox.advance_block(1, 1_000_000));
    assert!(!inbox.advance_block(1, 0));
    assert!(inbox.has(1, 999_999));
    assert!(inbox.windows[1].asked.is_empty());
    assert_eq!(inbox.event(1, 1_000_001, 100).0, Heard::New);
    assert_eq!(inbox.event(1, 1_000_001, 200).0, Heard::Duplicate);
}
