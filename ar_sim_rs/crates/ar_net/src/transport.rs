//! L4, the transport, per the Network Layer ICD (sections 3, 7 and 8.1 to 8.5), with the
//! session layer on top when the caller gives one.
//!
//! One device's whole protocol, with no socket and no clock. The caller owns both and runs
//! one loop, once per send opportunity (90 Hz in the design):
//!
//!   1. `heard` for every datagram received since the last opportunity;
//!   2. the session calls a person made (join, admit, leave, close), on `session_mut`;
//!   3. `begin`: advances the session and sends what it wants sent;
//!   4. the application's own acts: `set_avatar`, `send_input`, `place_marker`,
//!      `delete_marker`;
//!   5. `finish`: sends the urgent copies due, then the schedules (summary, calibration,
//!      avatar state) and the repair traffic;
//!   6. `take_trace`: every frame to put on the air, in order, and a record of everything
//!      else that happened, for the caller's log.
//!   7. `take_deliveries`: what arrived for the renderer, into the caller's buffer; and
//!      `take_indications` and `take_diagnostics`. A host that stops draining loses the
//!      oldest entries at each queue's limit, counted in `usage`.
//!
//! What the transport does on its own: it sends each urgent frame on three consecutive
//! opportunities; it keeps every event it created and resends one on request; it finds the
//! events it missed from each member's summary and asks for them; it files each frame heard
//! as applied, heard before admission, or from a non-member; and it passes every frame
//! through the rolling ledger first.
//!
//! The transport reads no clock for protocol time. It does time its own encoding and
//! decoding with a stopwatch, for the trace.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use cot_codec::{CotCodec, CotMessage, MessageKind, Operation, WireForm, ENTITY_STRIDE};
use cot_draft::{Draft, ItemId};

use crate::api::{
    AvatarSample, Delivery, Diagnostic, Indication, InputDelivery, InputId, MemberIndex, Pacing,
    Pose, Position, Refusal, Usage, UtcMicros, DIAGNOSTICS_HELD, EVENTS_KEPT, TRACE_HELD,
    URGENT_HELD,
};
use crate::delivery::{Heard, Inbox};
use crate::ledger::{Class, Ledger};
use crate::session::{kind, Outgoing, Session, MARKER_LOCAL_BASE};

/// Sequences one repair request may name.
const MAX_REPAIR_LIST: usize = 32;
/// A cell session started from a lobby reseats its members. From then on every device
/// derives its codec from the session seed combined with this, so the two seatings cannot
/// read each other's frames.
const RESEATED_SEED: u64 = 0x5EA7_ED00_C311_0001;
/// How far below an owner's newest complete event the search for gaps reaches.
const GAP_SEARCH: i64 = 512;
// Each shared-object boot owns base+1 .. base+999999. The base
// itself is the summary before the first completed event.
const INPUT_BLOCK: i64 = 1_000_000;
pub(crate) const INPUT_BOOTS: u64 = (MARKER_LOCAL_BASE / INPUT_BLOCK) as u64;
/// An event is resent at most this often, however many ask.
const RESEND_HOLDOFF_NS: u64 = 100_000_000;
const SECOND_NS: u64 = 1_000_000_000;

/// What a transport is told before it starts.
pub struct TransportConfig {
    /// Roster indices the codec is built for.
    pub participants: usize,
    /// The codec's session seed; every device of a session uses the same one.
    pub session_seed: u64,
    /// With no session: this device's preset roster index. Every index is then present
    /// from the start, and no session message is sent. With a session, the session gives
    /// the index.
    pub fixed_index: Option<i32>,
    /// This device's identifier, eight hex digits; empty with no session.
    pub uid: String,
    /// `t_ns` plus this is UTC microseconds, for the time fields on the wire.
    pub utc_base_us: i64,
    /// Avatar state: to the cell's group with cells, to the one group without.
    pub state_hz: f64,
    /// Network summaries.
    pub summary_hz: f64,
    /// With cells: avatar state to the session group, at this slower rate.
    pub session_hz: f64,
    pub cells: bool,
    /// Copies of each urgent frame, one per consecutive opportunity.
    pub copies: u32,
    pub calibration_period_ns: u64,
    /// The ledger (ICD 7): the limit per rolling second and the two parts held back.
    pub limit_bits: u64,
    pub urgent_reserve_bits: u64,
    pub repair_share_bits: u64,
    /// Charged with every frame on top of its payload: UDP, IPv4 and authentication.
    pub overhead_bytes: u64,
    /// Inputs the urgent reserve holds in one rolling second.
    pub max_events_per_s: usize,
    /// The avatar states are numbered from the one after this. A device that restarts
    /// from durable state reserves a fresh range and passes its start (see
    /// `Session::reserve_state_sequences`); otherwise 0.
    pub first_state_sequence: i64,
    /// Bits of the state-and-control share kept free for authority messages, so avatar
    /// state cannot crowd out a vote: the first while this device holds a voting seat, is
    /// the writer, or has a round pending; the second otherwise. None keeps nothing back.
    pub authority_headroom: Option<(u64, u64)>,
}

/// Payload bytes of an avatar state, a summary and an event in `tak_lean` form (Network
/// Layer ICD section 5), for `TransportConfig::review`.
const STATE_BYTES: u64 = 356;
const SUMMARY_BYTES: u64 = 246;
const EVENT_BYTES: u64 = 450;

impl TransportConfig {
    /// Settings that cannot work together, each with the arithmetic and what to change.
    /// `Transport::new` raises them as diagnostics; call this to check a configuration
    /// before starting. An empty list means the steady traffic fits the ledger.
    pub fn review(&self) -> Vec<String> {
        let mut faults = Vec::new();
        let frame = |bytes: u64| (bytes + self.overhead_bytes) * 8;
        let held = self.urgent_reserve_bits + self.repair_share_bits;
        let share = self.limit_bits.saturating_sub(held);
        if share == 0 {
            faults.push(format!(
                "urgent_reserve_bits ({}) plus repair_share_bits ({}) take all of limit_bits \
                 ({}): no avatar state, summary or vote can ever be sent. Raise limit_bits \
                 or lower a reserve.",
                self.urgent_reserve_bits, self.repair_share_bits, self.limit_bits
            ));
        }
        let headroom = self.authority_headroom.map_or(0, |(active, _)| active);
        let state_hz = self.state_hz + if self.cells { self.session_hz } else { 0.0 };
        let steady =
            state_hz * frame(STATE_BYTES) as f64 + self.summary_hz * frame(SUMMARY_BYTES) as f64;
        let open = share.saturating_sub(headroom);
        if share > 0 && steady > open as f64 {
            faults.push(format!(
                "steady traffic needs about {:.0} bit/s and only {open} are open to it: {:.1} \
                 avatar states a second at {} bits and {} summaries at {} bits, against \
                 limit_bits {} less urgent_reserve_bits {}, repair_share_bits {} and {headroom} \
                 of authority headroom. Avatar states will be deferred and dropped. Lower \
                 state_hz, session_hz or summary_hz, or raise limit_bits.",
                steady,
                state_hz,
                frame(STATE_BYTES),
                self.summary_hz,
                frame(SUMMARY_BYTES),
                self.limit_bits,
                self.urgent_reserve_bits,
                self.repair_share_bits
            ));
        }
        let inputs = self.max_events_per_s as u64 * u64::from(self.copies) * frame(EVENT_BYTES);
        if inputs > self.urgent_reserve_bits {
            faults.push(format!(
                "max_events_per_s ({}) inputs of {} copies at {} bits need {inputs} bit/s, and \
                 urgent_reserve_bits is {}. Copies will wait for room and miss the 100 ms \
                 bound. Lower max_events_per_s or copies, or raise urgent_reserve_bits.",
                self.max_events_per_s,
                self.copies,
                frame(EVENT_BYTES),
                self.urgent_reserve_bits
            ));
        }
        if self.copies == 0 {
            faults.push(
                "copies is 0: no urgent frame would ever be sent. The design sends 3.".to_string(),
            );
        }
        if !(2..=64).contains(&self.participants) {
            faults.push(format!(
                "participants is {}: the codec is built for 2 to 64 roster indices.",
                self.participants
            ));
        }
        let rates = [("state_hz", self.state_hz), ("summary_hz", self.summary_hz)];
        for (name, hz) in rates {
            if !(hz.is_finite() && hz > 0.0) {
                faults.push(format!(
                    "{name} is {hz}: a schedule needs a rate above zero."
                ));
            }
        }
        faults
    }
}

/// Where and how sure: the fields an event or an avatar state carries besides its pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    pub position: Position,
    /// Circular and linear error, meters.
    pub ce: f64,
    pub le: f64,
}

/// The caller's newest avatar, sampled at the state rates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Avatar {
    pub pose: Pose,
    pub velocity: [f64; 3],
    pub fix: Fix,
}

/// One thing the transport did, in order. `Sent` is also an instruction: the caller puts
/// that datagram on the air.
pub enum Trace {
    /// A frame the ledger admitted. `to_cell`: send it to the cell's group, not the
    /// session's. `copy` numbers an urgent frame's copies; 99 marks a resend.
    Sent {
        t_ns: u64,
        class: Class,
        kind: i32,
        sequence: i64,
        copy: u32,
        wire: Arc<Vec<u8>>,
        encode_ns: u128,
        to_cell: bool,
    },
    /// A frame the ledger refused now. An urgent copy waits an opportunity; a schedule
    /// tries again; an avatar state is dropped, since the next one replaces it.
    Deferred {
        t_ns: u64,
        class: Class,
        kind: i32,
        sequence: i64,
    },
    /// An event of this device's own was created for an input at `onset_ns`.
    Input {
        onset_ns: u64,
        sequence: i64,
        encode_ns: u128,
    },
    /// A session-layer occurrence (`session::Note`).
    Note {
        t_ns: u64,
        what: &'static str,
        a: i64,
        b: i64,
        c: i64,
    },
    /// A datagram heard. `disposition`: 0 not decoded, 1 applied, 2 heard before
    /// admission, 3 from a sender that is not a member, 4 sent under the other seating (a
    /// lobby frame heard after the cell start, or a started member's frame heard in the
    /// lobby) and dropped.
    Received {
        t_ns: u64,
        sender: i32,
        owner: i32,
        kind: i32,
        sequence: i64,
        bytes: usize,
        decode_ns: u128,
        hash: u64,
        disposition: u8,
    },
}

/// Tallies for the caller's report.
#[derive(Default)]
pub struct Stats {
    /// Frames sent and frames deferred, by ledger class (`Class as usize`).
    pub sent: [u64; 4],
    pub deferred: [u64; 4],
    pub frames_received: u64,
    pub decode_failures: u64,
    /// This device's own frames, heard only with multicast loopback on.
    pub own_dropped: u64,
    pub before_admission: u64,
    pub not_member: u64,
    /// Frames the ledger made wait at least once; `deferred` counts every refusal.
    pub frames_delayed: u64,
    /// Frames dropped because they were sent under the other seating (disposition 4).
    pub stale_seating: u64,
    pub events_created: u64,
}

/// One copy of an urgent frame waiting for its send opportunity.
struct Copy {
    /// When it was queued, on the caller's clock.
    queued_ns: u64,
    /// The ledger has refused it at least once.
    delayed: bool,
    due_tick: u64,
    wire: Arc<Vec<u8>>,
    kind: i32,
    sequence: i64,
    copy: u32,
    /// The last copy of one of this device's events: its sequence then counts as fully sent.
    completes_event: bool,
}

/// FNV-1a, the hash the logs identify a datagram by.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Whether an event creates a marker (a retained item) rather than an input's effect.
fn is_marker(message: &CotMessage) -> bool {
    message.kind == MessageKind::Event
        && message.entity.rem_euclid(ENTITY_STRIDE) >= MARKER_LOCAL_BASE
}

/// The number the log tells one frame of a kind from another by.
fn sequence_of(message: &CotMessage) -> i64 {
    match message.kind {
        MessageKind::Event | MessageKind::State => message.sequence,
        MessageKind::Control | MessageKind::RepairStatus => message.highest_sequence,
        MessageKind::RepairRequest => i64::from(message.request_owner),
        MessageKind::Calibration => message.sample_us,
    }
}

/// The same for a session draft, with the sender the log shows for it.
fn draft_sequence(draft: &Draft) -> (i32, i64) {
    match draft {
        Draft::Authority(m) => (-2, m.revision as i64),
        Draft::Record(m) => (-2, m.revision as i64),
        Draft::Join(_) => (-2, 0),
        Draft::Barrier(m) => (-2, (m.markers.len() + m.tombstones.len()) as i64),
        Draft::CatchupRequest(m) => (-2, m.missing.len() as i64),
        Draft::Delete(m) => (m.deleter, m.target.sequence),
        Draft::Answer(m) => (-2, i64::from(m.reason)),
        Draft::Hearing(m) => (-2, i64::from(m.hears)),
    }
}

/// One device's transport. The fields fall in five groups: what it was given, who it is
/// now, its own events, what it owes others, and its schedules.
pub struct Transport {
    config: TransportConfig,
    codec: CotCodec,
    /// The codec of the seating this device is not in: the cell session's while it is in
    /// the lobby (or was never in one), the lobby's after the cell start.
    other_seating: CotCodec,
    ledger: Ledger,
    session: Option<Session>,
    pub stats: Stats,
    trace: Vec<Trace>,
    /// Send opportunities so far; an urgent frame's copies are due on consecutive ones.
    tick: u64,

    // Who this device is now.
    /// Its roster index, as its own messages carry it.
    id: i32,
    /// The roster epoch its summaries carry.
    epoch: i32,
    /// Play-ready: it may send its own traffic.
    ready: bool,
    /// Bits of the state-and-control share kept free for authority messages right now.
    headroom: u64,
    /// Its index while it was last a member, for the track it withdraws on leaving.
    last_index: Option<i32>,
    was_leaving: bool,
    avatar: Option<Avatar>,
    avatar_sample_ns: Option<u64>,

    // Its own events.
    event_sequence: i64,
    input_base: Option<i64>,
    state_sequence: i64,
    /// Every event it created, as sent, to resend on request.
    events: HashMap<i64, Arc<Vec<u8>>>,
    /// Its newest event whose copies have all gone out; its summaries name it.
    highest_complete: i64,
    /// When its inputs of the last second were sent, to hold them to the urgent reserve.
    recent_inputs: VecDeque<u64>,
    copies: VecDeque<Copy>,

    // What it owes others, and asks of them.
    /// What was heard: event sequences by owner (a summary shows which are missing),
    /// avatar tracks, and what waits for the renderer.
    inbox: Inbox,
    /// The members present at the last `begin`, to end the track of one the roster drops.
    present: u64,
    /// Keep every trace record (the default), or only the `Sent` instructions.
    trace_detail: bool,
    usage: Usage,
    /// The session's `seat_base` at the last `begin`.
    seat_base: u32,
    repair_requests: VecDeque<CotMessage>,
    resends: VecDeque<i64>,
    last_resend: HashMap<i64, u64>,
    /// Frames the session wants sent, until `begin` sends them.
    session_out: Vec<Outgoing>,

    // What a developer should know (`api::Diagnostic`).
    diagnostics: Vec<Diagnostic>,
    /// Frames the ledger refused since the last report, by class: since when, how many,
    /// and the latest in words. One report a second for each class, not one a frame.
    refused: [(u64, u32, String); 4],
    /// When each other repeating diagnostic was last raised, to hold it to one a second.
    last_said: HashMap<&'static str, u64>,
    /// The newest time the caller gave.
    clock_ns: u64,

    // Its schedules: when each is next due.
    next_state_ns: f64,
    next_session_ns: f64,
    next_summary_ns: f64,
    next_calibration_ns: u64,
}

impl Transport {
    /// With a session, the session decides membership. With none, `fixed_index` does.
    pub fn new(config: TransportConfig, session: Option<Session>) -> Transport {
        let codec = CotCodec::new(WireForm::TakLean, config.participants, config.session_seed);
        let reseated = config.session_seed ^ RESEATED_SEED;
        let other_seating = CotCodec::new(WireForm::TakLean, config.participants, reseated);
        let ledger = Ledger::new(
            config.limit_bits,
            config.urgent_reserve_bits,
            config.repair_share_bits,
        );
        let review = config.review().into_iter().map(|message| Diagnostic {
            t_ns: 0,
            refusal: None,
            what: "config_review",
            message,
        });
        let input_base = session
            .as_ref()
            .and_then(Session::input_boot)
            .map(|boot| boot as i64 * INPUT_BLOCK);
        Transport {
            other_seating,
            codec,
            ledger,
            stats: Stats::default(),
            trace: Vec::new(),
            tick: 0,
            id: config.fixed_index.unwrap_or(0).max(0),
            epoch: 1,
            ready: session.is_none(),
            headroom: 0,
            last_index: None,
            was_leaving: false,
            avatar: None,
            avatar_sample_ns: None,
            input_base,
            event_sequence: input_base.unwrap_or(0),
            state_sequence: config.first_state_sequence,
            events: HashMap::new(),
            highest_complete: input_base.unwrap_or(0),
            recent_inputs: VecDeque::new(),
            copies: VecDeque::new(),
            inbox: Inbox::new(config.participants),
            present: 0,
            trace_detail: true,
            usage: Usage::default(),
            seat_base: 0,
            repair_requests: VecDeque::new(),
            resends: VecDeque::new(),
            last_resend: HashMap::new(),
            session_out: Vec::new(),
            diagnostics: review.collect(),
            refused: Default::default(),
            last_said: HashMap::new(),
            clock_ns: 0,
            next_state_ns: 0.0,
            next_session_ns: 0.0,
            next_summary_ns: 0.0,
            next_calibration_ns: config.calibration_period_ns / 2,
            session,
            config,
        }
    }

    // ------------------------------------------------------------------------- what the caller reads

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// A confirmed live marker in a single-group session, as a quaternion and geographic fix.
    pub fn marker_location(&self, id: ItemId) -> Option<([f64; 4], Fix)> {
        let s = self.session()?;
        if !s.capabilities().show_markers {
            return None;
        }
        let m = self.codec.decode(s.retained_wire(id)?).ok()?;
        Some((
            [m.pose[3], m.pose[4], m.pose[5], m.pose[6]],
            Fix {
                position: Position {
                    lat: m.lat,
                    lon: m.lon,
                    hae: m.hae,
                },
                ce: m.ce,
                le: m.le,
            },
        ))
    }

    /// The session, for the calls a person makes (HICD sections 4 and 5).
    pub fn session_mut(&mut self) -> Option<&mut Session> {
        self.session.as_mut()
    }

    /// The frames the session wants sent after such a call: `begin` sends them.
    pub fn session_call<T>(
        &mut self,
        call: impl FnOnce(&mut Session, &mut Vec<Outgoing>) -> T,
    ) -> Option<T> {
        let session = self.session.as_mut()?;
        Some(call(session, &mut self.session_out))
    }

    /// The indications raised since the last call (HICD section 6).
    pub fn take_indications(&mut self) -> Vec<Indication> {
        self.session
            .as_mut()
            .map_or_else(Vec::new, Session::take_indications)
    }

    /// What a developer should know since the last call, the session's included, oldest
    /// first: every refusal with its reason, deferred frames by class once a second, waits
    /// that ran out, and settings that cannot work. Log them; see `api::Diagnostic`.
    pub fn take_diagnostics(&mut self) -> Vec<Diagnostic> {
        let mut all = std::mem::take(&mut self.diagnostics);
        if let Some(session) = self.session.as_mut() {
            all.extend(session.take_diagnostics());
        }
        all.sort_by_key(|diagnostic| diagnostic.t_ns);
        all
    }

    /// Raises a diagnostic, at most once a second for each `what`.
    fn advise(
        &mut self,
        what: &'static str,
        refusal: Option<Refusal>,
        message: impl FnOnce() -> String,
    ) {
        let t_ns = self.clock_ns;
        let recent = |last: &u64| t_ns < last + SECOND_NS;
        if !self.last_said.get(what).is_some_and(recent) {
            self.last_said.insert(what, t_ns);
            let message = message();
            self.diagnostics.push(Diagnostic {
                t_ns,
                refusal,
                what,
                message,
            });
        }
    }

    /// Reports the frames the ledger refused, class by class, once a second has passed
    /// since that class's first unreported refusal.
    fn report_refused(&mut self, t_ns: u64) {
        let config = &self.config;
        let advice = [
            format!(
                "Each waits an opportunity, which eats into the 100 ms bound. The urgent \
                 reserve (urgent_reserve_bits {}) is sized for max_events_per_s ({}) inputs \
                 of {} copies plus session records: lower max_events_per_s, or raise \
                 urgent_reserve_bits or limit_bits.",
                config.urgent_reserve_bits, config.max_events_per_s, config.copies
            ),
            format!(
                "Each was dropped; the next state replaces it, so peers see this avatar \
                 update less often. Lower state_hz ({}), session_hz ({}) or summary_hz ({}), \
                 or raise limit_bits ({}).",
                config.state_hz, config.session_hz, config.summary_hz, config.limit_bits
            ),
            format!(
                "A summary or calibration retries at the next opportunity; a vote message \
                 (kind 15) is lost, and its round may then time out. State and control \
                 share one allowance: lower state_hz ({}) or summary_hz ({}), or raise \
                 authority_headroom ({:?}) so state leaves room for votes.",
                config.state_hz, config.summary_hz, config.authority_headroom
            ),
            format!(
                "Each resend waits, so a member that missed an event gets it later. Raise \
                 repair_share_bits ({}) or limit_bits.",
                config.repair_share_bits
            ),
        ];
        for class in [Class::Urgent, Class::State, Class::Control, Class::Repair] {
            let (since, count, latest) = &mut self.refused[class as usize];
            if *count == 0 || t_ns < *since + SECOND_NS {
                continue;
            }
            let message = format!(
                "the ledger refused {count} {} frame{} in {:.1} s; the latest: {latest}. {}",
                class.name(),
                if *count == 1 { "" } else { "s" },
                (t_ns - *since) as f64 * 1e-9,
                advice[class as usize]
            );
            *count = 0;
            self.diagnostics.push(Diagnostic {
                t_ns,
                refusal: None,
                what: "frames_deferred",
                message,
            });
        }
    }

    /// Everything done since the last call, in order; the caller sends each `Sent`.
    pub fn take_trace(&mut self) -> Vec<Trace> {
        std::mem::take(&mut self.trace)
    }

    /// Keep every trace record (the default, for a test device's logs), or only the `Sent`
    /// records a production host needs to put frames on the air.
    pub fn set_trace_detail(&mut self, detail: bool) {
        self.trace_detail = detail;
    }

    /// What arrived for the renderer since the last call (HICD 5.8), appended to `out`:
    /// each input once, each ended track, then the newest pose of every member whose
    /// track changed. `t_ns` is the caller's clock now; the wait of each input since it
    /// was heard is added to `usage`.
    pub fn take_deliveries(&mut self, t_ns: u64, out: &mut Vec<Delivery>) {
        self.inbox.drain(t_ns, out);
    }

    /// The avatar samples still held for `member`, oldest first, at most `POSE_HISTORY`:
    /// enough to interpolate between the last few.
    pub fn pose_history(&self, member: MemberIndex) -> impl Iterator<Item = &AvatarSample> {
        self.inbox.history(member.0 as usize)
    }

    /// What stands between now and one more roster record (HICD 4.12). Each admission in
    /// a lobby sends the whole roster three times, so approvals that come faster than the
    /// ledger allows queue behind one another and delay the start. A host admits the next
    /// candidate when `admit_wait_ns` is 0.
    pub fn pacing(&mut self, t_ns: u64) -> Pacing {
        let overhead = self.config.overhead_bytes;
        let charged = |bytes: usize| (bytes as u64 + overhead) * 8;
        let copies = u64::from(self.config.copies);
        let record = self.session.as_ref().map_or(0, Session::record_bytes);
        let record_bits = if record == 0 {
            0
        } else {
            charged(record) * copies
        };
        let queued_bits: u64 = self
            .copies
            .iter()
            .map(|copy| charged(copy.wire.len()))
            .sum();
        Pacing {
            free_bits: self.ledger.free_bits(t_ns),
            record_bits,
            queued_bits,
            admit_wait_ns: self.ledger.wait_for(t_ns, queued_bits + record_bits),
            frames_delayed: self.stats.frames_delayed,
            deferrals: self.stats.deferred.iter().sum(),
        }
    }

    /// What this transport holds now and what it has discarded (HICD 5.9).
    pub fn usage(&self, t_ns: u64) -> Usage {
        let oldest = self.copies.iter().map(|copy| copy.queued_ns).min();
        Usage {
            deliveries: self.inbox.waiting(),
            trace: self.trace.len(),
            diagnostics: self.diagnostics.len(),
            events_kept: self.events.len(),
            urgent_queued: self.copies.len(),
            oldest_urgent_ns: oldest.map_or(0, |at| t_ns.saturating_sub(at)),
            repairs_owed: self.repair_requests.len() + self.resends.len(),
            trace_peak: self.usage.trace_peak,
            trace_dropped: self.usage.trace_dropped,
            diagnostics_dropped: self.usage.diagnostics_dropped,
            events_evicted: self.usage.events_evicted,
            urgent_peak: self.usage.urgent_peak,
            ..self.inbox.usage
        }
    }

    /// Holds the queues the caller drains to their limits. A host that stops draining
    /// loses the oldest records, counted in `usage`, and not the transport's memory.
    fn bound(&mut self) {
        if !self.trace_detail {
            self.trace
                .retain(|record| matches!(record, Trace::Sent { .. }));
        }
        self.usage.trace_peak = self.usage.trace_peak.max(self.trace.len());
        if self.trace.len() > TRACE_HELD {
            let excess = self.trace.len() - TRACE_HELD;
            self.trace.drain(..excess);
            self.usage.trace_dropped += excess as u64;
        }
        if self.diagnostics.len() > DIAGNOSTICS_HELD {
            let excess = self.diagnostics.len() - DIAGNOSTICS_HELD;
            self.diagnostics.drain(..excess);
            self.usage.diagnostics_dropped += excess as u64;
        }
        self.usage.urgent_peak = self.usage.urgent_peak.max(self.copies.len());
    }

    /// This device's roster index now, if it has one.
    pub fn index(&self) -> Option<i32> {
        match &self.session {
            Some(session) => session.index(),
            None => self.config.fixed_index,
        }
    }

    /// Play-ready, as of the last `begin`.
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// Send opportunities so far.
    pub fn ticks(&self) -> u64 {
        self.tick
    }

    // ------------------------------------------------------------------------- sending

    fn utc(&self, t_ns: u64) -> i64 {
        self.config.utc_base_us + (t_ns / 1000) as i64
    }

    fn bits(&self, wire: &[u8]) -> u64 {
        (wire.len() as u64 + self.config.overhead_bytes) * 8
    }

    fn encode(&self, message: &CotMessage) -> (Arc<Vec<u8>>, u128) {
        let start = Instant::now();
        let wire = self.codec.encode(message);
        (Arc::new(wire), start.elapsed().as_nanos())
    }

    /// Asks the ledger, charges it and records the frame as sent; false if it refused.
    #[allow(clippy::too_many_arguments)]
    fn send(
        &mut self,
        t_ns: u64,
        class: Class,
        kind: i32,
        sequence: i64,
        copy: u32,
        wire: Arc<Vec<u8>>,
        encode_ns: u128,
        to_cell: bool,
    ) -> bool {
        let bits = self.bits(&wire);
        // State and control leave the headroom free; an authority message may use it.
        // Only the bits actually sent are charged.
        let yields = matches!(class, Class::State | Class::Control) && kind != kind::AUTHORITY;
        let margin = if yields { self.headroom } else { 0 };
        if let Some(shortfall) = self.ledger.shortfall(t_ns, bits + margin, class) {
            let (since, count, latest) = &mut self.refused[class as usize];
            if *count == 0 {
                *since = t_ns;
            }
            *count += 1;
            *latest = format!(
                "kind {kind}, {bits} bits{}: {shortfall}",
                match margin {
                    0 => String::new(),
                    _ => format!(" plus {margin} of authority headroom"),
                }
            );
            self.stats.deferred[class as usize] += 1;
            self.trace.push(Trace::Deferred {
                t_ns,
                class,
                kind,
                sequence,
            });
            return false;
        }
        self.ledger.charge(t_ns, bits, class);
        self.stats.sent[class as usize] += 1;
        self.trace.push(Trace::Sent {
            t_ns,
            class,
            kind,
            sequence,
            copy,
            wire,
            encode_ns,
            to_cell,
        });
        true
    }

    /// Queues an urgent frame: one copy on this opportunity and each of the next ones.
    fn queue_urgent(&mut self, wire: Arc<Vec<u8>>, kind: i32, sequence: i64, event: bool) {
        let copies = self.config.copies;
        for copy in 0..copies {
            self.copies.push_back(Copy {
                queued_ns: self.clock_ns,
                delayed: false,
                due_tick: self.tick + u64::from(copy),
                wire: wire.clone(),
                kind,
                sequence,
                copy,
                completes_event: event && copy + 1 == copies,
            });
        }
    }

    // ------------------------------------------------------------------------- messages

    /// The fields every message of this device carries. The clock, frame and calibration
    /// epochs are stand-ins until those estimators exist.
    fn base(&self, kind: MessageKind, t_ns: u64) -> CotMessage {
        let utc = self.utc(t_ns);
        CotMessage {
            kind,
            time_us: utc,
            stale_us: utc + 10_000_000,
            owner: self.id,
            sender: self.id,
            clock_epoch: 1,
            clock_uncertainty_us: 1000,
            frame_epoch: 1,
            calibration_epoch: 4,
            ce: 9_999_999.0,
            le: 9_999_999.0,
            ..CotMessage::default()
        }
    }

    /// An event: an input's effect, or a marker when `local` is in the marker range. It is
    /// owed inside 100 ms of its onset and lives 30 s unless it is a marker.
    fn event(&self, onset_ns: u64, t_ns: u64, local: i64, pose: Pose, fix: Fix) -> CotMessage {
        let mut m = self.base(MessageKind::Event, t_ns);
        let onset = self.utc(onset_ns);
        m.entity = i64::from(self.id) * ENTITY_STRIDE + local;
        m.sequence = self.event_sequence;
        m.authority_epoch = 1;
        m.revision = 1;
        m.sample_us = onset - 1200;
        m.onset_us = onset;
        m.deadline_us = onset + 100_000;
        m.pose = pose.0;
        m.operation = Operation::Create;
        m.expiry_us = onset + 30_000_000;
        m.value = self.event_sequence as u64;
        m.stale_us = m.expiry_us;
        (m.lat, m.lon, m.hae) = (fix.position.lat, fix.position.lon, fix.position.hae);
        (m.ce, m.le) = (fix.ce, fix.le);
        m
    }

    /// This device's avatar state, good for 2 s.
    fn state(&self, avatar: &Avatar, t_ns: u64) -> CotMessage {
        let mut m = self.base(MessageKind::State, t_ns);
        m.entity = i64::from(self.id) * ENTITY_STRIDE;
        m.sequence = self.state_sequence;
        m.authority_epoch = 1;
        m.revision = (self.state_sequence % 1_000_000_000) as i32;
        m.sample_us = self.utc(self.avatar_sample_ns.unwrap_or(t_ns).min(t_ns));
        m.pose = avatar.pose.0;
        m.velocity = avatar.velocity;
        m.stale_us = m.sample_us + 2_000_000;
        let fix = avatar.fix;
        (m.lat, m.lon, m.hae) = (fix.position.lat, fix.position.lon, fix.position.hae);
        (m.ce, m.le) = (fix.ce, fix.le);
        m
    }

    /// A network summary: this device's newest complete event and its roster epoch. The
    /// receipt and the calibration delta are stand-ins (ICD 8.4 is not built).
    fn summary(&self, t_ns: u64) -> CotMessage {
        let mut m = self.base(MessageKind::Control, t_ns);
        m.highest_sequence = self.highest_complete;
        m.clock_offset_us = 0;
        m.membership_epoch = self.epoch;
        m.ack_owner = (self.id + 1) % self.config.participants as i32;
        m.ack_sequence = self.highest_complete;
        m.calibration_delta = [0.0712, -0.0333, 0.0041, 0.001_234];
        m
    }

    /// A calibration message. Its values are stand-ins until the estimator exists.
    fn calibration(&self, t_ns: u64) -> CotMessage {
        let mut m = self.base(MessageKind::Calibration, t_ns);
        m.sample_us = m.time_us;
        m.calibration_epoch = 5;
        m.calibration_source = 1;
        m.calibration_reference = (self.id + 1) % self.config.participants as i32;
        m.calibration_delta = [0.0812, -0.0333, 0.0041, 0.001_834];
        m
    }

    // ------------------------------------------------------------------------- what was heard

    /// One datagram heard at `t_ns`: decode it, file it, and act on it.
    pub fn heard(&mut self, wire: &[u8], t_ns: u64) {
        self.hear(wire, t_ns);
        self.bound();
    }

    fn hear(&mut self, wire: &[u8], t_ns: u64) {
        self.clock_ns = self.clock_ns.max(t_ns);
        let (bytes, hash) = (wire.len(), fnv1a(wire));
        let my_index = self.index().unwrap_or(-1);
        let stopwatch = Instant::now();
        let undecoded = |decode_ns| Trace::Received {
            t_ns,
            sender: -1,
            owner: -1,
            kind: -1,
            sequence: 0,
            bytes,
            decode_ns,
            hash,
            disposition: 0,
        };
        // Session drafts first; anything else goes to the codec.
        match cot_draft::decode(wire) {
            Ok(draft) => {
                let decode_ns = stopwatch.elapsed().as_nanos();
                let uid = &self.config.uid;
                let own = match &draft {
                    Draft::Authority(m) => Some(m.sender) == u32::from_str_radix(uid, 16).ok(),
                    Draft::Join(m) => m.candidate == *uid,
                    Draft::CatchupRequest(m) => m.requester == *uid,
                    Draft::Record(m) => m.leader == *uid,
                    Draft::Barrier(m) => m.sender == *uid,
                    Draft::Delete(m) => m.deleter == my_index && my_index >= 0,
                    Draft::Answer(m) => m.sender == *uid,
                    Draft::Hearing(m) => m.sender == *uid,
                };
                if own {
                    self.stats.own_dropped += 1;
                    return;
                }
                self.stats.frames_received += 1;
                let (sender, sequence) = draft_sequence(&draft);
                self.trace.push(Trace::Received {
                    t_ns,
                    sender,
                    owner: sender,
                    kind: draft.kind_code(),
                    sequence,
                    bytes,
                    decode_ns,
                    hash,
                    disposition: 1,
                });
                if let Some(session) = self.session.as_mut() {
                    session.on_draft(draft, wire, t_ns, &mut self.session_out);
                }
                return;
            }
            Err(cot_draft::DecodeError::Malformed(reason)) => {
                self.stats.decode_failures += 1;
                self.trace.push(undecoded(stopwatch.elapsed().as_nanos()));
                self.advise("decode_failure", None, || {
                    format!(
                        "a session message of {bytes} bytes was recognized but is malformed: \
                         {reason}. The sender runs a different build of the draft schema \
                         (the t-x-ar- types are drafts and change between commits); run \
                         every device from one commit."
                    )
                });
                return;
            }
            Err(cot_draft::DecodeError::NotDraft) => {}
        }
        let decoded = self.codec.decode(wire);
        let decode_ns = stopwatch.elapsed().as_nanos();
        let message = match decoded {
            Ok(message) => message,
            // A frame of the other seating: recognized, counted and dropped.
            Err(_) if self.other_seating.decode(wire).is_ok() => {
                self.stats.stale_seating += 1;
                let mut record = undecoded(stopwatch.elapsed().as_nanos());
                if let Trace::Received { disposition, .. } = &mut record {
                    *disposition = 4;
                }
                self.trace.push(record);
                return;
            }
            Err(error) => {
                self.stats.decode_failures += 1;
                self.trace.push(undecoded(decode_ns));
                let (participants, seed) = (self.config.participants, self.config.session_seed);
                self.advise("decode_failure", None, || {
                    format!(
                        "a datagram of {bytes} bytes did not decode ({error:?}). Either \
                         another program shares this group and port, or the sender's codec \
                         differs: every device needs the same TransportConfig::participants \
                         ({participants}) and session_seed ({seed})."
                    )
                });
                return;
            }
        };
        if message.sender == my_index && my_index >= 0 {
            self.stats.own_dropped += 1;
            return;
        }
        self.stats.frames_received += 1;
        let (present, roster) = match &self.session {
            Some(session) => (session.present_mask(), session.roster_mask()),
            None => {
                let everyone = u64::MAX >> (64 - self.config.participants.clamp(1, 64));
                (everyone, everyone)
            }
        };
        let bit = |mask: u64, index: i32| (0..64).contains(&index) && mask & (1u64 << index) != 0;
        let marker = is_marker(&message);
        // A relayed marker keeps its creator as sender, who may have left (R18).
        let disposition = if my_index < 0 {
            2
        } else if bit(present, message.sender) || (marker && bit(roster, message.sender)) {
            1
        } else {
            3
        };
        self.trace.push(Trace::Received {
            t_ns,
            sender: message.sender,
            owner: message.owner,
            kind: message.kind as i32,
            sequence: sequence_of(&message),
            bytes,
            decode_ns,
            hash,
            disposition,
        });
        match disposition {
            2 => return self.stats.before_admission += 1,
            3 => return self.stats.not_member += 1,
            _ => {}
        }
        let owner = message.owner;
        if owner < 0 || owner as usize >= self.config.participants {
            return;
        }
        match message.kind {
            MessageKind::Event => {
                if self.input_base.is_some() {
                    let seq = message.sequence;
                    if marker
                        || !(1..MARKER_LOCAL_BASE).contains(&seq)
                        || seq % INPUT_BLOCK == 0
                        || !self
                            .inbox
                            .advance_block(owner as usize, seq / INPUT_BLOCK * INPUT_BLOCK)
                    {
                        return;
                    }
                }
                let (sequence, onset) = (message.sequence, message.onset_us);
                let (heard, repaired) = self.inbox.event(owner as usize, sequence, onset);
                if let (true, Some(session)) = (marker, self.session.as_mut()) {
                    let item = ItemId { owner, sequence };
                    session.on_marker(item, wire);
                } else if !marker && heard != Heard::Duplicate {
                    // One logical input, however many copies and repairs arrive.
                    let id = InputId {
                        owner: MemberIndex(owner as u32),
                        sequence,
                    };
                    self.inbox.input(InputDelivery {
                        id,
                        uid: self.session.as_ref().and_then(|s| s.member_uid(owner)),
                        seating: self.seat_base,
                        onset: UtcMicros(onset),
                        received_ns: t_ns,
                        repaired,
                        pose: Pose(message.pose),
                        position: Position {
                            lat: message.lat,
                            lon: message.lon,
                            hae: message.hae,
                        },
                        ce: message.ce,
                        le: message.le,
                    });
                }
            }
            // A state with stale before start withdraws its sender's track: it is leaving.
            MessageKind::State if message.stale_us < message.time_us => {
                self.inbox.end(message.sender as usize, t_ns);
                if let Some(session) = self.session.as_mut() {
                    session.on_drop_track(message.sender, t_ns, &mut self.session_out);
                }
            }
            // Any other state shows its sender transmitting, and is its newest pose
            // unless a newer one was already heard.
            MessageKind::State => {
                if let Some(session) = self.session.as_mut() {
                    session.heard_member(message.sender, t_ns);
                }
                self.inbox.state(
                    self.input_base.is_some(),
                    AvatarSample {
                        member: MemberIndex(message.sender as u32),
                        uid: self
                            .session
                            .as_ref()
                            .and_then(|s| s.member_uid(message.sender)),
                        seating: self.seat_base,
                        sequence: message.sequence,
                        sample: UtcMicros(message.sample_us),
                        received_ns: t_ns,
                        pose: Pose(message.pose),
                        velocity: message.velocity,
                        position: Position {
                            lat: message.lat,
                            lon: message.lon,
                            hae: message.hae,
                        },
                        ce: message.ce,
                        le: message.le,
                    },
                );
            }
            MessageKind::Control => {
                if let Some(session) = self.session.as_mut() {
                    let epoch = message.membership_epoch.max(0) as u32;
                    session.on_summary_at(message.sender, epoch, t_ns);
                }
                // The summary names the owner's newest event whose copies have all gone out;
                // anything at or below it that has not arrived is lost, so ask for it, unless
                // a request to that owner already waits.
                let highest = message.highest_sequence;
                if highest < 0 {
                    return;
                }
                if self.input_base.is_some()
                    && (highest >= MARKER_LOCAL_BASE
                        || !self
                            .inbox
                            .advance_block(owner as usize, highest / INPUT_BLOCK * INPUT_BLOCK))
                {
                    return;
                }
                // From GAP_SEARCH below the newest to the newest, both included, and never
                // below the window's floor: what is older than that is not asked for.
                let missing: Vec<i64> = ((highest - GAP_SEARCH).max(1)..=highest)
                    .filter(|sequence| !self.inbox.has(owner as usize, *sequence))
                    .take(MAX_REPAIR_LIST)
                    .collect();
                let asked = |queued: &CotMessage| queued.request_owner == owner;
                if !missing.is_empty() && !self.repair_requests.iter().any(asked) {
                    let mut request = self.base(MessageKind::RepairRequest, t_ns);
                    request.request_owner = owner;
                    self.inbox.asked(owner as usize, &missing);
                    request.missing = missing;
                    self.repair_requests.push_back(request);
                }
            }
            // A member asks for events of ours: resend each, but not twice inside 100 ms.
            MessageKind::RepairRequest if message.request_owner == my_index => {
                for sequence in message.missing {
                    let last = self.last_resend.get(&sequence);
                    let recent = last.is_some_and(|&t| t_ns < t + RESEND_HOLDOFF_NS);
                    let held = self.events.contains_key(&sequence);
                    if held && !recent && !self.resends.contains(&sequence) {
                        self.resends.push_back(sequence);
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------------- the opportunity

    /// Opens a send opportunity at `t_ns`: advances the session, withdraws this device's
    /// track if it just left, and sends what the session wants sent. Returns `ready`.
    pub fn begin(&mut self, t_ns: u64) -> bool {
        self.clock_ns = self.clock_ns.max(t_ns);
        let Some(session) = self.session.as_mut() else {
            return true;
        };
        session.tick(t_ns, &mut self.session_out);
        let leaving = session.leaving_now();
        let index = session.index();
        self.epoch = session.epoch() as i32;
        self.ready = session.ready();
        // A cell start reseats the members, and a roster index means another device from
        // then on. Frames carry no roster epoch of their own, so the seating is told by
        // the codec's seed: this device now encodes and decodes under the second seed,
        // and keeps the lobby's codec only to recognize a frame it must drop. What it
        // heard under the lobby's seats says nothing about the new ones.
        if self.seat_base != session.seat_base() {
            self.seat_base = session.seat_base();
            std::mem::swap(&mut self.codec, &mut self.other_seating);
            if let Some(boot) = session.input_boot() {
                let base = boot as i64 * INPUT_BLOCK;
                self.input_base = Some(base);
                self.event_sequence = base;
                self.highest_complete = base;
            }
            self.inbox.reseat();
            self.repair_requests.clear();
        }
        if let Some((active, standby)) = self.config.authority_headroom {
            let seats = session.voter_mask().unwrap_or(0);
            let seated = index.is_some_and(|i| (0..64).contains(&i) && seats & (1 << i) != 0);
            let active_now = seated || session.is_leader() || session.authority_pending();
            self.headroom = if active_now { active } else { standby };
        }
        for note in session.take_notes() {
            let (what, a, b, c) = (note.what, note.a, note.b, note.c);
            self.trace.push(Trace::Note {
                t_ns,
                what,
                a,
                b,
                c,
            });
        }
        if let (true, false, Some(index)) = (leaving, self.was_leaving, self.last_index) {
            // HICD leave_session: this member's own track goes out with stale before start.
            self.id = index;
            self.state_sequence += 1;
            let mut track = match self.avatar {
                Some(avatar) => self.state(&avatar, t_ns),
                None => self.base(MessageKind::State, t_ns),
            };
            track.sequence = self.state_sequence;
            track.stale_us = track.time_us - 1000;
            let (wire, _) = self.encode(&track);
            self.queue_urgent(wire, MessageKind::State as i32, self.state_sequence, false);
        }
        self.was_leaving = leaving;
        // A member the roster no longer lists as present has no track to show.
        let present = self.session.as_ref().map_or(0, Session::present_mask);
        for gone in (0..64).filter(|i| self.present & !present & (1 << i) != 0) {
            self.inbox.end(gone, t_ns);
        }
        self.present = present;
        self.last_index = index.or(if leaving { self.last_index } else { None });
        if let Some(index) = index {
            self.id = index;
        }
        // The session's frames: urgent ones on three opportunities, the rest once (they
        // retry on their own).
        for frame in std::mem::take(&mut self.session_out) {
            if frame.class == Class::Urgent {
                self.queue_urgent(frame.wire, frame.kind, frame.sequence, false);
            } else {
                self.send(
                    t_ns,
                    frame.class,
                    frame.kind,
                    frame.sequence,
                    0,
                    frame.wire,
                    0,
                    false,
                );
            }
        }
        // The leader's catch-up lane, until it is empty, not yet due, or the ledger refuses.
        while let Some(frame) = self.session.as_mut().and_then(|s| s.lane_next(t_ns)) {
            let bits = self.bits(&frame.wire);
            if frame.class == Class::Urgent {
                self.queue_urgent(frame.wire, frame.kind, frame.sequence, false);
            } else if !self.send(
                t_ns,
                frame.class,
                frame.kind,
                frame.sequence,
                0,
                frame.wire,
                0,
                false,
            ) {
                break;
            }
            if let Some(session) = self.session.as_mut() {
                session.lane_sent(t_ns, bits);
            }
        }
        self.ready
    }

    /// The caller's newest avatar; the transport samples it at the state rates.
    pub fn set_avatar(&mut self, avatar: Avatar) {
        self.avatar = Some(avatar);
        self.avatar_sample_ns = None;
    }

    /// Explicit capture time in the same local monotonic domain as begin/finish.
    /// Hosts should clear the sample when tracking stops or freshness expires.
    pub fn set_avatar_sample(&mut self, avatar: Avatar, captured_ns: u64) {
        self.avatar = Some(avatar);
        self.avatar_sample_ns = Some(captured_ns);
    }

    /// Suspend pose publication without leaving or interrupting control traffic.
    pub fn clear_avatar(&mut self) {
        self.avatar = None;
        self.avatar_sample_ns = None;
    }

    /// Creates, keeps and queues one event of this device's own.
    fn create_event(
        &mut self,
        onset_ns: u64,
        t_ns: u64,
        marker: bool,
        pose: Pose,
        fix: Fix,
    ) -> Arc<Vec<u8>> {
        self.event_sequence += 1;
        let sequence = self.event_sequence;
        let local = if marker { MARKER_LOCAL_BASE } else { 0 } + sequence;
        let (wire, encode_ns) = self.encode(&self.event(onset_ns, t_ns, local, pose, fix));
        self.trace.push(Trace::Input {
            onset_ns,
            sequence,
            encode_ns,
        });
        self.events.insert(sequence, wire.clone());
        // Only the newest EVENTS_KEPT can be resent; an older one has left every
        // receiver's repair search long since.
        let aged = sequence - EVENTS_KEPT as i64;
        if self.events.remove(&aged).is_some() {
            self.last_resend.remove(&aged);
            self.usage.events_evicted += 1;
        }
        self.queue_urgent(wire.clone(), MessageKind::Event as i32, sequence, true);
        wire
    }

    /// One urgent input a person made at `onset_ns`: three copies from this opportunity,
    /// owed to every member inside 100 ms of the onset. Returns its sequence. Refused as
    /// `Session::why_no_input` says (`NOT_READY` in a lobby or before play-readiness,
    /// `NOT_MEMBER`, `SESSION_CLOSED`), and with `LEDGER_FULL` when the urgent reserve's
    /// inputs for this rolling second are spent: the caller tries again.
    pub fn send_input(
        &mut self,
        onset_ns: u64,
        t_ns: u64,
        pose: Pose,
        fix: Fix,
    ) -> Result<i64, Refusal> {
        self.clock_ns = self.clock_ns.max(t_ns);
        if self.input_base.is_some_and(|base| {
            base >= MARKER_LOCAL_BASE || self.event_sequence >= base + INPUT_BLOCK - 1
        }) {
            self.advise("input_range", Some(Refusal::NotReady), || {
                "durable input sequence range exhausted".into()
            });
            return Err(Refusal::NotReady);
        }
        // The session decides, before anything is numbered, queued or charged.
        let refused = self.session.as_ref().and_then(Session::why_no_input);
        if let Some((refusal, why)) = refused {
            self.advise("send_input", Some(refusal), || {
                format!(
                    "send_input refused ({}): {why}. An input made now is not queued.",
                    refusal.meaning()
                )
            });
            return Err(refusal);
        }
        while self
            .recent_inputs
            .front()
            .is_some_and(|&t| t + SECOND_NS <= t_ns)
        {
            self.recent_inputs.pop_front();
        }
        if self.recent_inputs.len() >= self.config.max_events_per_s {
            let (sent, max) = (self.recent_inputs.len(), self.config.max_events_per_s);
            let waited = (t_ns.saturating_sub(onset_ns)) as f64 * 1e-6;
            self.advise("send_input", Some(Refusal::LedgerFull), || {
                format!(
                    "send_input refused ({}): {sent} inputs went out in the last second and \
                     max_events_per_s is {max}. Call again at the next opportunity; this \
                     input has already waited {waited:.1} ms of its 100 ms bound. If inputs \
                     arrive this fast in normal play, raise max_events_per_s together with \
                     urgent_reserve_bits (see TransportConfig::review).",
                    Refusal::LedgerFull.meaning()
                )
            });
            return Err(Refusal::LedgerFull);
        }
        if self.copies.len() + self.config.copies as usize > URGENT_HELD {
            let (queued, max) = (self.copies.len(), URGENT_HELD);
            self.advise("send_input", Some(Refusal::LedgerFull), || {
                format!(
                    "send_input refused ({}): {queued} urgent copies already wait for an \
                     opportunity and {max} may. The ledger is refusing urgent frames (see \
                     frames_deferred); call again once the queue drains.",
                    Refusal::LedgerFull.meaning()
                )
            });
            return Err(Refusal::LedgerFull);
        }
        self.recent_inputs.push_back(t_ns);
        self.stats.events_created += 1;
        self.create_event(onset_ns, t_ns, false, pose, fix);
        Ok(self.event_sequence)
    }

    /// HICD 5.2 `place_marker`: a retained item, sent as an urgent event and kept by every
    /// member. Refused as `Session::may_place` refuses.
    pub fn place_marker(
        &mut self,
        onset_ns: u64,
        t_ns: u64,
        pose: Pose,
        fix: Fix,
    ) -> Result<ItemId, Refusal> {
        self.clock_ns = self.clock_ns.max(t_ns);
        if self.session.is_none() {
            self.advise("place_marker", Some(Refusal::NotMember), || {
                "place_marker refused: this transport was built with a preset index and no \
                 session, and markers belong to a session. Give Transport::new a Session."
                    .to_string()
            });
        }
        let session = self.session.as_ref().ok_or(Refusal::NotMember)?;
        session.may_place()?;
        let wire = self.create_event(onset_ns, t_ns, true, pose, fix);
        let item = ItemId {
            owner: self.id,
            sequence: self.event_sequence,
        };
        if let Some(session) = self.session.as_mut() {
            session.placed(item, &wire);
        }
        Ok(item)
    }

    /// HICD 5.3 `delete_marker`: sent urgently and kept as the marker's tombstone.
    pub fn delete_marker(&mut self, target: ItemId, t_ns: u64) -> Result<(), Refusal> {
        self.clock_ns = self.clock_ns.max(t_ns);
        if self.session.is_none() {
            self.advise("delete_marker", Some(Refusal::NotMember), || {
                "delete_marker refused: this transport was built with a preset index and no \
                 session, and markers belong to a session. Give Transport::new a Session."
                    .to_string()
            });
        }
        let session = self.session.as_mut().ok_or(Refusal::NotMember)?;
        let frame = session.delete_marker(target, t_ns)?;
        self.queue_urgent(frame.wire, frame.kind, frame.sequence, false);
        Ok(())
    }

    /// Sends a schedule's message once it is due, and moves the schedule on. A schedule
    /// never bursts to catch up: one that fell a period behind restarts from now.
    #[allow(clippy::too_many_arguments)]
    fn scheduled(
        &mut self,
        t_ns: u64,
        next_ns: f64,
        hz: f64,
        message: CotMessage,
        class: Class,
        copy: u32,
        to_cell: bool,
    ) -> (bool, f64) {
        let (wire, encode_ns) = self.encode(&message);
        let sequence = sequence_of(&message);
        let sent = self.send(
            t_ns,
            class,
            message.kind as i32,
            sequence,
            copy,
            wire,
            encode_ns,
            to_cell,
        );
        let period = 1e9 / hz;
        let mut next = next_ns + period;
        if (t_ns as f64) > next + period {
            next = t_ns as f64 + period;
        }
        (sent, next)
    }

    /// Closes the send opportunity: the urgent copies due, oldest first, then, for a
    /// play-ready device, its summary, calibration, avatar state and repair traffic.
    pub fn finish(&mut self, t_ns: u64) {
        self.send_due(t_ns);
        self.bound();
    }

    fn send_due(&mut self, t_ns: u64) {
        // An urgent copy the ledger refuses waits an opportunity.
        let mut waiting = VecDeque::new();
        while let Some(mut copy) = self.copies.pop_front() {
            let due = copy.due_tick <= self.tick;
            let wire = copy.wire.clone();
            if due
                && self.send(
                    t_ns,
                    Class::Urgent,
                    copy.kind,
                    copy.sequence,
                    copy.copy,
                    wire,
                    0,
                    false,
                )
            {
                if copy.completes_event {
                    self.highest_complete = self.highest_complete.max(copy.sequence);
                }
            } else {
                // Counted once however many opportunities it waits.
                if due && !std::mem::replace(&mut copy.delayed, true) {
                    self.stats.frames_delayed += 1;
                }
                waiting.push_back(copy);
            }
        }
        self.copies = waiting;
        self.tick += 1;
        self.clock_ns = self.clock_ns.max(t_ns);
        self.report_refused(t_ns);
        if !self.ready {
            self.repair_requests.clear();
            self.resends.clear();
            return;
        }
        let now = t_ns as f64;
        // The summary waits for the ledger; a refused one is tried at the next opportunity.
        if now >= self.next_summary_ns {
            let (summary, hz) = (self.summary(t_ns), self.config.summary_hz);
            let (sent, next) = self.scheduled(
                t_ns,
                self.next_summary_ns,
                hz,
                summary,
                Class::Control,
                0,
                false,
            );
            if sent {
                self.next_summary_ns = next;
            }
        }
        if t_ns >= self.next_calibration_ns {
            let (wire, encode_ns) = self.encode(&self.calibration(t_ns));
            let sample = self.utc(t_ns);
            let kind = MessageKind::Calibration as i32;
            if self.send(
                t_ns,
                Class::Control,
                kind,
                sample,
                0,
                wire,
                encode_ns,
                false,
            ) {
                self.next_calibration_ns += self.config.calibration_period_ns;
            }
        }
        // Avatar state; a refused state is dropped, since the next one replaces it. With
        // cells the fast stream stays inside the cell, and a slower one reaches everyone.
        if let Some(avatar) = self.avatar.filter(|_| {
            self.avatar_sample_ns
                .is_none_or(|t| t <= t_ns && t_ns - t < 2_000_000_000)
        }) {
            if now >= self.next_state_ns {
                self.state_sequence += 1;
                let (state, hz) = (self.state(&avatar, t_ns), self.config.state_hz);
                self.next_state_ns = self
                    .scheduled(t_ns, self.next_state_ns, hz, state, Class::State, 0, true)
                    .1;
            }
            if self.config.cells && now >= self.next_session_ns {
                self.state_sequence += 1;
                let (state, hz) = (self.state(&avatar, t_ns), self.config.session_hz);
                self.next_session_ns = self
                    .scheduled(
                        t_ns,
                        self.next_session_ns,
                        hz,
                        state,
                        Class::State,
                        1,
                        false,
                    )
                    .1;
            }
        }
        // Repair: requests for what this device missed, then resends of what it owns.
        while let Some(request) = self.repair_requests.front() {
            let (wire, encode_ns) = self.encode(request);
            let owner = i64::from(request.request_owner);
            let kind = MessageKind::RepairRequest as i32;
            if !self.send(t_ns, Class::Control, kind, owner, 0, wire, encode_ns, false) {
                break;
            }
            self.repair_requests.pop_front();
        }
        while let Some(&sequence) = self.resends.front() {
            let wire = self.events[&sequence].clone();
            if !self.send(
                t_ns,
                Class::Repair,
                MessageKind::Event as i32,
                sequence,
                99,
                wire,
                0,
                false,
            ) {
                break;
            }
            self.last_resend.insert(sequence, t_ns);
            self.resends.pop_front();
        }
    }
}
