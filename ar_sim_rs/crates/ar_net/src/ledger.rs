//! The NET-002 rolling ledger with the Network Layer ICD's admission rules (section 7).
//!
//! A device may start at most `limit` bits of frames in any rolling second. Every frame is
//! charged when it starts, at its payload plus 56 B (UDP/IPv4 and authentication). Two parts
//! of the limit are held back:
//!
//!   * the urgent reserve, which only urgent frames may spend, so an input always has room;
//!   * the repair share, which state and control may not spend, so a repair is never starved.
//!
//! Repair may spend whatever the others leave unused. The caller asks `admits` before each
//! frame and calls `charge` when the frame starts.

use std::collections::VecDeque;

/// What a frame is for, which decides how much of the limit it may fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// An input, a record, a barrier or a delete: owed inside the 100 ms bound.
    Urgent,
    /// Avatar state.
    State,
    /// Summaries and requests.
    Control,
    /// A resend of something a member missed, and the catch-up lane's items.
    Repair,
}

impl Class {
    /// The class as the log spells it.
    pub fn name(self) -> &'static str {
        ["urgent", "state", "control", "repair"][self as usize]
    }
}

/// One device's ledger. The design's operating point is a 200,000 bit limit with an 86,184 bit
/// urgent reserve and a 32,000 bit repair share, which leaves 82 kbit for state and control.
pub struct Ledger {
    limit_bits: u64,
    urgent_reserve_bits: u64,
    repair_share_bits: u64,
    /// The frames started in the last second, oldest first: start time, bits, class.
    entries: VecDeque<(u64, u64, Class)>,
    /// The bits those frames cost, by class.
    spent: [u64; 4],
    /// The most ever spent in one rolling second.
    pub max_total: u64,
    /// Charges that took a rolling second past the limit. `admits` prevents them, so any
    /// count here means a caller charged a frame it did not ask about.
    pub violations: u64,
}

/// The rolling second.
const WINDOW_NS: u64 = 1_000_000_000;

impl Ledger {
    pub fn new(limit_bits: u64, urgent_reserve_bits: u64, repair_share_bits: u64) -> Ledger {
        Ledger {
            limit_bits,
            urgent_reserve_bits,
            repair_share_bits,
            entries: VecDeque::new(),
            spent: [0; 4],
            max_total: 0,
            violations: 0,
        }
    }

    /// Forgets the frames that started a second or more before `now_ns`.
    fn expire(&mut self, now_ns: u64) {
        while let Some(&(start, bits, class)) = self.entries.front() {
            if start + WINDOW_NS > now_ns {
                break;
            }
            self.entries.pop_front();
            self.spent[class as usize] -= bits;
        }
    }

    /// Whether a frame of `bits` in `class` may start now.
    pub fn admits(&mut self, now_ns: u64, bits: u64, class: Class) -> bool {
        self.expire(now_ns);
        let total: u64 = self.spent.iter().sum();
        let non_urgent = total - self.spent[Class::Urgent as usize];
        let others = non_urgent - self.spent[Class::Repair as usize];
        let below_urgent_reserve = self.limit_bits.saturating_sub(self.urgent_reserve_bits);
        let below_repair_share = below_urgent_reserve.saturating_sub(self.repair_share_bits);
        // Every class: the rolling second stays within the limit.
        total + bits <= self.limit_bits
            // All but urgent: the urgent reserve stays free.
            && (class == Class::Urgent || non_urgent + bits <= below_urgent_reserve)
            // State and control: the repair share stays free as well.
            && (matches!(class, Class::Urgent | Class::Repair)
                || others + bits <= below_repair_share)
    }

    /// Charges a frame that started now.
    pub fn charge(&mut self, now_ns: u64, bits: u64, class: Class) {
        self.expire(now_ns);
        self.entries.push_back((now_ns, bits, class));
        self.spent[class as usize] += bits;
        let total = self.spent.iter().sum();
        self.max_total = self.max_total.max(total);
        self.violations += u64::from(total > self.limit_bits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_cannot_spend_the_urgent_reserve_or_the_repair_share() {
        let mut ledger = Ledger::new(200_000, 86_184, 32_000);
        let frame = 412 * 8;
        let mut sent = 0;
        while ledger.admits(0, frame, Class::State) {
            ledger.charge(0, frame, Class::State);
            sent += frame;
        }
        assert!(sent <= 200_000 - 86_184 - 32_000);
        assert!(ledger.admits(0, frame, Class::Repair));
        assert!(ledger.admits(0, frame, Class::Urgent));
    }

    #[test]
    fn repair_spends_what_the_others_leave_but_never_the_urgent_reserve() {
        let mut ledger = Ledger::new(200_000, 86_184, 32_000);
        let frame = 412 * 8;
        let mut sent = 0;
        while ledger.admits(0, frame, Class::Repair) {
            ledger.charge(0, frame, Class::Repair);
            sent += frame;
        }
        assert!(sent > 32_000 && sent <= 200_000 - 86_184);
        assert!(!ledger.admits(0, frame, Class::State));
        assert!(ledger.admits(0, frame, Class::Urgent));
        assert_eq!(ledger.violations, 0);
    }

    #[test]
    fn the_window_rolls() {
        let mut ledger = Ledger::new(10_000, 0, 0);
        ledger.charge(0, 10_000, Class::State);
        assert!(!ledger.admits(999_999_999, 1, Class::Urgent));
        assert!(ledger.admits(1_000_000_000, 10_000, Class::State));
    }
}
