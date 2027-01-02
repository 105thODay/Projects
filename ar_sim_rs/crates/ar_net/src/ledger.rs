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

/// Which of the ledger's three rules refused a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// The rolling second would pass the limit.
    Limit,
    /// Traffic that is not urgent would eat into the urgent reserve.
    UrgentReserve,
    /// State or control would eat into the repair share.
    RepairShare,
}

/// Why the ledger refused a frame: the rule, what the frame asked, and how much of what
/// that rule allows is already spent in this rolling second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortfall {
    pub rule: Rule,
    pub asked: u64,
    pub used: u64,
    pub allowed: u64,
}

impl std::fmt::Display for Shortfall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Shortfall {
            asked,
            used,
            allowed,
            ..
        } = self;
        match self.rule {
            Rule::Limit => write!(
                f,
                "the rolling second already carries {used} of its {allowed} bits (limit_bits) \
                 and the frame needs {asked}"
            ),
            Rule::UrgentReserve => write!(
                f,
                "traffic other than urgent has used {used} of the {allowed} bits open to it \
                 (limit_bits less urgent_reserve_bits) and the frame needs {asked}"
            ),
            Rule::RepairShare => write!(
                f,
                "state and control have used {used} of the {allowed} bits open to them \
                 (limit_bits less urgent_reserve_bits less repair_share_bits) and the frame \
                 needs {asked}"
            ),
        }
    }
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
        self.shortfall(now_ns, bits, class).is_none()
    }

    /// The rule that refuses a frame of `bits` in `class` now, with the bits behind it;
    /// None if the frame may start.
    pub fn shortfall(&mut self, now_ns: u64, bits: u64, class: Class) -> Option<Shortfall> {
        self.expire(now_ns);
        let total: u64 = self.spent.iter().sum();
        let non_urgent = total - self.spent[Class::Urgent as usize];
        let others = non_urgent - self.spent[Class::Repair as usize];
        let below_urgent_reserve = self.limit_bits.saturating_sub(self.urgent_reserve_bits);
        let below_repair_share = below_urgent_reserve.saturating_sub(self.repair_share_bits);
        let short = |rule, used, allowed| {
            Some(Shortfall {
                rule,
                asked: bits,
                used,
                allowed,
            })
        };
        if total + bits > self.limit_bits {
            // Every class: the rolling second stays within the limit.
            short(Rule::Limit, total, self.limit_bits)
        } else if class != Class::Urgent && non_urgent + bits > below_urgent_reserve {
            // All but urgent: the urgent reserve stays free.
            short(Rule::UrgentReserve, non_urgent, below_urgent_reserve)
        } else if !matches!(class, Class::Urgent | Class::Repair)
            && others + bits > below_repair_share
        {
            // State and control: the repair share stays free as well.
            short(Rule::RepairShare, others, below_repair_share)
        } else {
            None
        }
    }

    /// Bits of the rolling second still unspent at `now_ns`.
    pub fn free_bits(&mut self, now_ns: u64) -> u64 {
        self.expire(now_ns);
        self.limit_bits.saturating_sub(self.spent.iter().sum())
    }

    /// How long from `now_ns` until `bits` more fit under the limit, as older frames leave
    /// the rolling second; 0 if they fit now. More than the limit never fits: then the
    /// wait is a full second, and the caller must send less.
    pub fn wait_for(&mut self, now_ns: u64, bits: u64) -> u64 {
        self.expire(now_ns);
        let mut total: u64 = self.spent.iter().sum();
        if total + bits <= self.limit_bits {
            return 0;
        }
        for (start, frame, _) in &self.entries {
            total -= frame;
            if total + bits <= self.limit_bits {
                return (start + WINDOW_NS).saturating_sub(now_ns);
            }
        }
        WINDOW_NS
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
    fn the_wait_for_room_is_the_time_until_enough_frames_leave_the_second() {
        let mut ledger = Ledger::new(200_000, 86_184, 32_000);
        ledger.charge(0, 150_000, Class::Urgent);
        ledger.charge(500_000_000, 40_000, Class::Urgent);
        assert_eq!(ledger.free_bits(600_000_000), 10_000);
        assert_eq!(ledger.wait_for(600_000_000, 10_000), 0);
        // 30,000 more fit once the first frame is a second old.
        assert_eq!(ledger.wait_for(600_000_000, 30_000), 400_000_000);
        // 170,000 more need the second frame gone too.
        assert_eq!(ledger.wait_for(600_000_000, 170_000), 900_000_000);
        // More than the limit never fits.
        assert_eq!(ledger.wait_for(600_000_000, 200_001), WINDOW_NS);
        assert_eq!(ledger.free_bits(1_500_000_000), 200_000);
    }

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
