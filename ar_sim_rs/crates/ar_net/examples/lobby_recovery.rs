//! Virtual multicast through the public lobby, session, transport and storage APIs.
//! See experiments/lobby_recovery for the fault model and scoring rules.
use ar_net::api::{AdmissionPolicy, Indication, Pose, Position, Profile, Uid};
use ar_net::session::{Session, SessionConfig};
use ar_net::transport::{Avatar, Fix, Trace, Transport, TransportConfig};
use cot_draft::{
    authority::{Action, MarkerPoint},
    Draft,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

const UTC: i64 = 1_800_000_000_000_000;
const SECOND: u64 = 1_000_000_000;
const HZ: u64 = 90;
fn ns(tick: u64) -> u64 {
    tick * SECOND / HZ
}
fn ms(ticks: u64) -> f64 {
    (ns(ticks) / 1000) as f64 / 1000.0
}
fn uid(id: usize) -> u32 {
    0xa0 + id as u32
}
fn avatar() -> Avatar {
    Avatar {
        pose: Pose([0., 0., 0., 1., 0., 0., 0.]),
        velocity: [0.; 3],
        fix: Fix {
            position: Position {
                lat: 35.,
                lon: -116.,
                hae: 700.,
            },
            ce: 1.5,
            le: 2.,
        },
    }
}

fn transport_config(cap: usize, id: usize, reserve: bool) -> TransportConfig {
    TransportConfig {
        participants: cap,
        session_seed: 7,
        fixed_index: None,
        uid: format!("{:08x}", uid(id)),
        utc_base_us: UTC,
        state_hz: 15.,
        summary_hz: 3.,
        session_hz: 3.,
        cells: true,
        copies: 3,
        calibration_period_ns: 10 * SECOND,
        limit_bits: 200_000,
        urgent_reserve_bits: 86_184,
        repair_share_bits: 32_000,
        overhead_bytes: 56,
        max_events_per_s: 7,
        first_state_sequence: 0,
        authority_headroom: Some((if reserve { 36_000 } else { 12_000 }, 2_500)),
    }
}

struct Node {
    tr: Transport,
    active: bool,
    heard: BTreeSet<i32>,
}
impl Node {
    fn s(&self) -> &Session {
        self.tr.session().unwrap()
    }
    fn connected(&self) -> bool {
        self.active && self.s().ready() && !self.s().in_lobby() && self.s().markers_ready()
    }
}
struct Packet {
    from: usize,
    cell: Option<i32>,
    wire: Arc<Vec<u8>>,
    start: bool,
    part: bool,
    summary: bool,
    erase: bool,
    audience: usize,
}
// Optional trace for distinguishing concurrent local role flags from incompatible
// decisions at the same revision. Only frames admitted for transmission are observed.
#[derive(Default)]
struct Audit {
    roles: Vec<(usize, u64)>,
    decisions: BTreeMap<u64, cot_draft::authority::Decision>,
    conflicts: BTreeSet<u64>,
    transitions: Vec<Value>,
    overlap_ticks: usize,
}
impl Audit {
    fn record(&mut self, tick: u64, nodes: &[Node]) {
        let current: Vec<_> = nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.active && !n.s().in_lobby() && n.s().is_leader())
            .map(|(id, n)| (id, n.s().writer_term().unwrap()))
            .collect();
        self.overlap_ticks += usize::from(current.len() > 1);
        if self.roles != current {
            self.transitions
                .push(json!({"tick":tick,"writers":current}));
            self.roles = current;
        }
    }
    fn decision(&mut self, revision: u64, value: cot_draft::authority::Decision) {
        if self.decisions.get(&revision).is_some_and(|v| v != &value) {
            self.conflicts.insert(revision);
        }
        self.decisions.insert(revision, value);
    }
}

type Receipt = (usize, i32, i64);
struct Trial {
    root: PathBuf,
    cap: usize,
    case: String,
    tick: u64,
    nodes: Vec<Node>,
    queue: Vec<Packet>,
    start: Option<u64>,
    first_start_wire: Option<u64>,
    start_record_sends: usize,
    pose_sends: usize,
    cells_heard: usize,
    full_heard: usize,
    late: Option<usize>,
    drop_start: usize,
    drop_part: usize,
    approvals: VecDeque<Uid>,
    denied_summary: usize,
    premature_map: bool,
    premature_items: usize,
    lost_copies: usize,
    states_deferred: usize,
    input_wires: usize,
    lobby_receivers: BTreeSet<usize>,
    max_payload: usize,
    max_writers: usize,
    audit: Option<Audit>,

    diagnostics: BTreeMap<&'static str, usize>,
    sent_bits: u64,
    snapshot_bits: u64,
    parts: usize,
    headers: usize,
    fetches: usize,
    authority_deferred: usize,
    records_deferred: usize,
    snapshot_installs: Vec<(usize, u64, i64, i64)>,
    probes: BTreeMap<Receipt, u64>,
    arrivals: BTreeMap<Receipt, u64>,
    refused: usize,
}
impl Drop for Trial {
    fn drop(&mut self) {
        self.nodes.clear();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
impl Trial {
    fn new(cap: usize, case: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("ar_lobby_{}_{}_{}", std::process::id(), cap, case));
        std::fs::create_dir(&root).unwrap();
        Self {
            root,
            cap,
            case: case.into(),
            tick: 0,
            nodes: vec![],
            queue: vec![],
            start: None,
            first_start_wire: None,
            start_record_sends: 0,
            pose_sends: 0,
            cells_heard: 0,
            full_heard: 0,
            late: None,
            drop_start: 0,
            drop_part: 0,
            approvals: VecDeque::new(),
            denied_summary: 0,
            premature_map: false,
            premature_items: 0,
            lost_copies: 0,
            states_deferred: 0,
            input_wires: 0,
            lobby_receivers: BTreeSet::new(),
            max_payload: 0,
            max_writers: 0,
            audit: std::env::var_os("AR_LOBBY_AUDIT").map(|_| Audit::default()),
            diagnostics: BTreeMap::new(),
            sent_bits: 0,
            snapshot_bits: 0,
            parts: 0,
            headers: 0,
            fetches: 0,
            authority_deferred: 0,
            records_deferred: 0,
            snapshot_installs: vec![],
            probes: BTreeMap::new(),
            arrivals: BTreeMap::new(),
            refused: 0,
        }
    }
    fn config(&self, id: usize) -> SessionConfig {
        SessionConfig {
            session: 0x2468,
            uid: format!("{:08x}", uid(id)),
            leader: id == 0,
            capacity: self.cap as u32,
            marker_cap: 50,
            catchup_bps: 24000.,
            catchup_window_ns: 200_000_000,
            end_us: UTC + 600_000_000,
        }
    }
    fn add(&mut self) -> usize {
        let id = self.nodes.len();
        let cfg = self.config(id);
        let mut s = if id == 0 {
            Session::lobby(cfg, UTC)
        } else {
            Session::new(cfg, UTC)
        };
        s.cell_storage(self.root.join(id.to_string()));
        if id != 0 {
            s.request_join(ns(self.tick)).unwrap();
        }
        let config = transport_config(self.cap, id, self.case == "reserve");
        self.nodes.push(Node {
            tr: Transport::new(config, Some(s)),
            active: true,
            heard: BTreeSet::new(),
        });
        id
    }
    fn deliver(&mut self, now: u64) {
        let cells = (self.cap / 8) as i32;
        for p in std::mem::take(&mut self.queue) {
            for (id, n) in self.nodes.iter_mut().take(p.audience).enumerate() {
                if !n.active || id == p.from {
                    continue;
                }
                if self.case == "hearing"
                    && self.start.is_none()
                    && p.summary
                    && id != 5
                    && matches!(p.from, 1 | 2)
                {
                    self.denied_summary += 1;
                    continue;
                }
                if let Some(cell) = p.cell {
                    if n.tr.index().map(|k| k % cells) != Some(cell) {
                        continue;
                    }
                }
                if self.case == "miss_start" && id == self.cap - 1 && p.start && self.drop_start < 3
                {
                    self.drop_start += 1;
                    continue;
                }
                if self.case == "miss_part"
                    && Some(id) == self.late
                    && p.part
                    && self.drop_part == 0
                {
                    self.drop_part += 1;
                    continue;
                }
                if p.erase {
                    self.lost_copies += 1;
                    continue;
                }
                n.tr.heard(&p.wire, now);
                if Some(id) == self.late && n.s().index().is_none() && p.part {
                    self.premature_map |=
                        n.s().shared_snapshot().is_some() || !n.s().live_markers().is_empty();
                    self.premature_items = self.premature_items.max(n.s().retained_count());
                }
            }
        }
    }
    // Frames sent in tick t reach all eligible receivers before tick t+1 sends.
    // A lobby probe comes only from the host. Match probes come from all active peers.
    fn step(&mut self, probe: bool) {
        let now = ns(self.tick);
        self.deliver(now);
        let cells = (self.cap / 8) as i32;
        let active: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.active)
            .map(|(i, _)| i)
            .collect();
        let audience = self.nodes.len();
        for &id in &active {
            let n = &mut self.nodes[id];
            for indication in n.tr.take_indications() {
                if let Indication::JoinRequest { candidate } = indication {
                    if id == 0 && self.start.is_none() {
                        self.approvals.push_back(candidate);
                    }
                }
            }
            if id == 0 && self.start.is_none() {
                let stride = match self.case.as_str() {
                    "batch4" => 4,
                    "batch6" | "batch6_now" => 6,
                    "batch8" | "batch8_now" => 8,
                    "batch9_now" => 9,
                    _ => 0,
                };
                if stride == 0 || self.tick.saturating_sub(1).is_multiple_of(stride) {
                    while let Some(candidate) = self.approvals.pop_front() {
                        n.tr.session_call(|s, out| s.admit_join(candidate, None, now, out))
                            .unwrap()
                            .unwrap();
                        if stride != 0 {
                            break;
                        }
                    }
                }
            }
            n.tr.begin(now);
            if Some(id) == self.late && n.s().index().is_none() {
                self.premature_map |=
                    n.s().shared_snapshot().is_some() || !n.s().live_markers().is_empty();
                self.premature_items = self.premature_items.max(n.s().retained_count());
            }
            n.tr.set_avatar(avatar());
            if probe && (self.start.is_some() || id == 0) {
                let a = avatar();
                match n.tr.send_input(now, now, a.pose, a.fix) {
                    Ok(seq) => {
                        for &to in &active {
                            if to != id {
                                assert!(self
                                    .probes
                                    .insert((to, n.tr.index().unwrap(), seq), now)
                                    .is_none());
                            }
                        }
                    }
                    Err(_) => self.refused += 1,
                }
            }
            n.tr.finish(now);
            for r in n.tr.take_trace() {
                match r {
                    Trace::Sent {
                        kind,
                        copy,
                        to_cell,
                        wire,
                        ..
                    } => {
                        let bits = (wire.len() as u64 + 56) * 8;
                        self.sent_bits += bits;
                        self.max_payload = self.max_payload.max(wire.len());
                        if kind == 0 {
                            self.input_wires += 1;
                        }
                        let mut start = false;
                        let mut part = false;
                        if kind == 10 || kind == 15 {
                            match cot_draft::decode(&wire).unwrap() {
                                Draft::Record(m) => start = m.start.is_some(),
                                Draft::Authority(m) => match m.action {
                                    Action::State { value, .. } => {
                                        if let Some(a) = &mut self.audit {
                                            a.decision(m.revision, value);
                                        }
                                        self.headers += 1;
                                        self.snapshot_bits += bits
                                    }
                                    Action::Items(..) => {
                                        self.parts += 1;
                                        part = true;
                                        self.snapshot_bits += bits
                                    }
                                    Action::Fetch => self.fetches += 1,
                                    Action::Commit { value, .. } => {
                                        if let Some(a) = &mut self.audit {
                                            a.decision(m.revision, value);
                                        }
                                    }
                                    _ => {}
                                },
                                _ => unreachable!(),
                            }
                        }
                        if start {
                            self.first_start_wire.get_or_insert(self.tick);
                            self.start_record_sends += 1;
                        }
                        if kind == 1 {
                            self.pose_sends += 1;
                        }
                        let cell = to_cell.then(|| n.tr.index().unwrap() % cells);
                        self.queue.push(Packet {
                            from: id,
                            wire,
                            cell,
                            start,
                            part,
                            summary: kind == 2,
                            erase: self.case == "loss_erase2" && kind == 0 && copy < 2,
                            audience,
                        });
                    }
                    Trace::Received {
                        kind: 1,
                        disposition: 1,
                        sender,
                        ..
                    } if self.start.is_some() => {
                        if n.tr.index().is_some_and(|i| i % cells == sender % cells) {
                            self.cells_heard += 1;
                        } else {
                            self.full_heard += 1;
                        }
                    }
                    Trace::Received {
                        kind: 2,
                        disposition: 1,
                        sender,
                        ..
                    } if self.start.is_none() => {
                        n.heard.insert(sender);
                    }
                    Trace::Received {
                        kind: 0,
                        disposition: 1,
                        owner,
                        sequence,
                        t_ns,
                        ..
                    } => {
                        if self.start.is_none() {
                            self.lobby_receivers.insert(id);
                        }
                        let key = (id, owner, sequence);
                        if self.probes.contains_key(&key) {
                            self.arrivals.entry(key).or_insert(t_ns);
                        }
                    }
                    Trace::Note { what, a, b, .. } => {
                        if what == "snapshot_installed" {
                            self.snapshot_installs.push((id, self.tick, a, b));
                        }
                    }
                    Trace::Deferred { kind: 1, .. } => self.states_deferred += 1,
                    Trace::Deferred { kind: 15, .. } => self.authority_deferred += 1,
                    Trace::Deferred { kind: 10, .. } => self.records_deferred += 1,
                    _ => {}
                }
            }
            for d in n.tr.take_diagnostics() {
                *self.diagnostics.entry(d.what).or_default() += 1;
            }
        }
        if self.start.is_some() {
            if let Some(a) = &mut self.audit {
                a.record(self.tick, &self.nodes);
            }
            self.max_writers = self.max_writers.max(
                self.nodes
                    .iter()
                    .filter(|n| n.active && !n.s().in_lobby() && n.s().is_leader())
                    .count(),
            );
        }
        self.tick += 1;
    }
    fn advance(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step(false)
        }
    }
    fn until(&mut self, seconds: u64, done: impl Fn(&Self) -> bool) -> Option<f64> {
        let t = self.tick;
        for _ in 0..seconds * HZ {
            self.step(false);
            if done(self) {
                return Some(ms(self.tick - 1 - t));
            }
        }
        None
    }
    fn lobby(&mut self, count: usize, report: &mut Value) -> bool {
        for i in 0..count {
            self.add();
            if self.case == "paced" && i > 0 && i % 8 == 0 {
                self.advance(HZ);
            }
        }
        let ready = self.until(60, |net| {
            net.nodes.iter().all(|n| {
                n.s().in_lobby()
                    && n.s().ready()
                    && n.s().present_mask().count_ones() as usize == count
            })
        });
        report["lobby_ms"] = json!(ready.map(|_| ms(self.tick - 1)));
        report["lobby_ready"] = json!(self.nodes.iter().filter(|n| n.s().ready()).count());
        if ready.is_none() {
            return false;
        }
        self.advance(
            if matches!(
                self.case.as_str(),
                "immediate" | "batch6_now" | "batch8_now" | "batch9_now"
            ) {
                0
            } else {
                HZ
            },
        );
        if self.case == "lobby_input" {
            report["lobby_marker_accepted"] = json!(self.nodes[0].s().may_place().is_ok());
            self.step(true);
            report["lobby_input_accepted"] = json!(!self.probes.is_empty());
            self.advance(3 * HZ);
            return false;
        }
        // Simulated host conveys each member's distinct admitted summaries to the party leader.
        for i in 1..count {
            let seat = self.nodes[i].tr.index().unwrap();
            let heard = self.nodes[i].heard.len() as u32;
            self.nodes[0]
                .tr
                .session_mut()
                .unwrap()
                .on_hearing(seat, heard);
        }
        report["hearing_range"] = json!([
            self.nodes.iter().map(|n| n.heard.len()).min(),
            self.nodes.iter().map(|n| n.heard.len()).max()
        ]);
        let policy = match self.case.as_str() {
            "sponsored" => AdmissionPolicy::Sponsored,
            "closed" => AdmissionPolicy::Closed,
            _ => AdmissionPolicy::Open,
        };
        let t = self.tick;
        self.nodes[0]
            .tr
            .session_call(|s, out| s.start_match(Profile::Cell, policy, ns(t), out))
            .unwrap()
            .unwrap();
        self.start = Some(t);
        let started = self.until(15, |net| net.nodes.iter().all(Node::connected));
        report["start_ms"] = json!(started);
        report["total_start_ms"] = json!(started.map(|_| ms(self.tick - 1)));
        report["first_start_wire_ms"] = json!(self.first_start_wire.map(|at| ms(at - t)));
        report["roster_agreement"] = json!(self
            .nodes
            .iter()
            .all(|n| n.s().summary()["roster"] == self.nodes[0].s().summary()["roster"]));
        report["start_record_sends"] = json!(self.start_record_sends);
        report["initial_writer"] = json!(self.nodes.iter().position(|n| n.s().is_leader()));
        report["started"] = json!(self.nodes.iter().filter(|n| n.connected()).count());
        started.is_some()
    }
    fn finish(&self, mut report: Value) -> Value {
        let live: Vec<_> = self.nodes.iter().filter(|n| n.active).collect();
        let mut views = BTreeMap::new();
        for n in &live {
            let s = n.s().summary();
            let key = (
                s["leader_uid"].as_str().unwrap_or("-").to_owned(),
                s["writer_term"].as_u64(),
                s["voter_mask"].as_u64(),
                s["revision"].as_u64(),
                s["retained_digest"].as_str().unwrap().to_owned(),
            );
            *views.entry(key).or_insert(0) += 1;
        }
        let views: Vec<_> = views
            .into_iter()
            .map(|((writer, term, mask, revision, digest), count)| {
                json!({
                    "writer":writer,"term":term,"mask":mask,"revision":revision,
                    "digest":digest,"count":count
                })
            })
            .collect();
        let peak = self
            .nodes
            .iter()
            .map(|n| n.tr.ledger().max_total)
            .max()
            .unwrap();
        let errors = self
            .nodes
            .iter()
            .map(|n| {
                n.tr.stats.decode_failures
                    + n.tr.ledger().violations
                    + u64::from(n.tr.session().is_some_and(|s| s.storage_error().is_some()))
            })
            .sum::<u64>();
        let late = self
            .arrivals
            .iter()
            .filter(|(k, arrival)| **arrival - self.probes[k] > 59_000_000)
            .count();
        let max = self
            .arrivals
            .iter()
            .map(|(k, arrival)| (*arrival - self.probes[k]) / 1000)
            .max();
        let markers = live.iter().filter(|n| n.connected()).count();
        let peak = peak.max(
            report
                .get("retired_peak_bits")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        );
        let errors = errors
            + report
                .get("retired_errors")
                .and_then(Value::as_u64)
                .unwrap_or(0);
        if let Some(a) = &self.audit {
            eprintln!(
                "{}",
                json!({
                    "case":self.case,"capacity":self.cap,"roles":a.transitions,
                    "overlap_ticks":a.overlap_ticks,"conflicting_revisions":a.conflicts,
                    "observed_revisions":a.decisions.keys().collect::<Vec<_>>()
                })
            );
        }
        let stats = json!({
            "peak_bits": peak,
            "errors": errors,
            "sent_bits": self.sent_bits,
            "diagnostics": self.diagnostics,
            "views": views,
            "markers_ready": markers,
            "active": live.len(),
            "authority_deferred": self.authority_deferred,
            "records_deferred": self.records_deferred,
            "pose_sends": self.pose_sends,
            "within_cell_rx": self.cells_heard,
            "cross_cell_rx": self.full_heard,
            "preseat_map_visible": self.premature_map,
            "preseat_items_max": self.premature_items,
            "summary_drops": self.denied_summary,
            "event_drops": self.lost_copies,
            "states_deferred": self.states_deferred,
            "lobby_input_receivers": self.lobby_receivers.len(),
            "input_wires": self.input_wires,
            "max_payload_bytes": self.max_payload,
            "max_match_writers": self.max_writers,
            "headers": self.headers,
            "parts": self.parts,
            "fetches": self.fetches,
            "snapshot_bits": self.snapshot_bits,
            "installs": self.snapshot_installs,
            "drop_start": self.drop_start,
            "drop_part": self.drop_part,
            "owed": self.probes.len(),
            "missing": self.probes.len()-self.arrivals.len(),
            "late": late,
            "max_us": max,
            "refused": self.refused,
            "ticks": self.tick,
            "writers": live.iter().filter(|n|n.s().is_leader()).count()
        });
        report
            .as_object_mut()
            .unwrap()
            .extend(stats.as_object().unwrap().clone());
        report
    }
}

fn point(i: i32) -> MarkerPoint {
    MarkerPoint {
        frame: 1,
        xyz_mm: [120_000 + i, 340_000 - i, 567_890],
        style: 17,
    }
}

impl Trial {
    fn same_map(&self) -> bool {
        self.nodes.iter().filter(|n| n.active).all(|n| {
            n.connected() && n.s().shared_snapshot() == self.nodes[1].s().shared_snapshot()
        })
    }
    // Wait for exact, confirmed marker contents on every active device after each edit.
    fn history(&mut self, r: &mut Value, creates: usize, deletes: usize) -> bool {
        let mut keys = vec![];
        let origin = self.tick;
        for i in 0..creates + deletes {
            let writer = (i % 4) + 1;
            let s = self.nodes[writer].tr.session_mut().unwrap();
            let (key, expected) = if i < creates {
                let pos = point(i as i32);
                let k = s.request_marker(pos).unwrap();
                keys.push(k);
                (k, Some(pos))
            } else {
                let k = keys[i - creates];
                s.request_tombstone(k).unwrap();
                (k, None)
            };
            if self
                .until(12, |net| {
                    net.nodes.iter().filter(|n| n.active).all(|n| {
                        n.s()
                            .shared_snapshot()
                            .and_then(|m| m.get(&key))
                            .is_some_and(|e| e.point == expected)
                    })
                })
                .is_none()
            {
                r["history_timeout_at"] = json!(i + 1);
                return false;
            }
        }
        r["history_ms"] = json!(ms(self.tick - origin));
        let m = self.nodes[1].s().shared_snapshot().unwrap();
        assert_eq!(m.len(), creates);
        assert_eq!(m.values().filter(|e| e.point.is_none()).count(), deletes);
        assert!(self.same_map());
        r["created"] = json!(creates);
        r["deleted"] = json!(deletes);
        true
    }
    fn late_join(&mut self, r: &mut Value) {
        let (creates, deletes) = match self.case.as_str() {
            "replay" => (2, 1),
            "boundary" => (3, 1),
            "miss_part" | "large" | "reserve" => (32, 6),
            _ => (6, 2),
        };
        if !self.history(r, creates, deletes) {
            return;
        }
        self.advance(HZ);
        let before = self.nodes[1].s().shared_snapshot().unwrap().clone();
        let id = self.add();
        self.late = Some(id);
        let t = self.tick;
        r["join_tick"] = json!(t);
        if self.case == "sponsored" {
            self.advance(2 * HZ);
            r["before_sponsor"] = json!(self.nodes[id].tr.index());
            let result = self.nodes[2]
                .tr
                .session_call(|s, out| s.sponsor_join(Uid(uid(id)), ns(self.tick), out))
                .unwrap();
            r["sponsor_ok"] = json!(result.is_ok());
        }
        let mut unlock = None;
        let mut mismatch = false;
        let mut admitted = None;
        let mut ready = None;
        for _ in self.tick..t + 15 * HZ {
            self.step(false);
            let n = &self.nodes[id];
            let elapsed = ms(self.tick - 1 - t);
            if n.s().index().is_some() {
                admitted.get_or_insert(elapsed);
            }
            if n.s().ready() {
                ready.get_or_insert(elapsed);
            }
            if let Some(held) = n.s().shared_snapshot() {
                mismatch |= held != &before;
                unlock.get_or_insert(elapsed);
                if self.same_map() {
                    break;
                }
            }
        }
        r["join_ms"] = json!(unlock);
        r["play_ms"] = json!(ready);
        r["seat_ms"] = json!(admitted);
        r["first_map_wrong"] = json!(mismatch);
        r["join_index"] = json!(self.nodes[id].tr.index());
        r["joined_correctly"] = json!(unlock.is_some() && !mismatch && self.same_map());
        if unlock.is_none() {
            return;
        }
        let pos = point(-1);
        let key = self.nodes[id]
            .tr
            .session_mut()
            .unwrap()
            .request_marker(pos)
            .unwrap();
        r["newcomer_write_ms"] = json!(self.until(10, |net| net.nodes.iter().all(|n| n
            .s()
            .shared_snapshot()
            .and_then(|m| m.get(&key))
            .is_some_and(|e| e.point == Some(pos)))));
    }
    // A late joiner cannot resume the store. Try the documented fresh-UID path.
    fn restart(&mut self, r: &mut Value) {
        if r["joined_correctly"] != true {
            return;
        }
        let id = self.late.take().unwrap();
        let prior = self.nodes[1].s().shared_snapshot().unwrap().clone();
        let config = self.config(id);
        // Keep device indices stable. The inactive placeholder never takes a step.
        let old = std::mem::replace(
            &mut self.nodes[id].tr,
            Transport::new(transport_config(self.cap, id, false), None),
        );
        r["retired_peak_bits"] = json!(old.ledger().max_total);
        r["retired_errors"] = json!(
            old.ledger().violations
                + old.stats.decode_failures
                + u64::from(old.session().unwrap().storage_error().is_some())
        );
        drop(old);
        self.nodes[id].active = false;
        let path = self.root.join(id.to_string());
        let refused = Session::resume_cell(config, UTC, ns(self.tick), path)
            .err()
            .is_some_and(|e| e.to_string().contains("a new SessionConfig::uid"));
        r["resume_refused"] = json!(refused);
        self.advance(HZ);
        let new_id = self.add();
        self.late = Some(new_id);
        let waited = self.until(15, |net| net.nodes[new_id].connected());
        r["rejoin_ms"] = json!(waited);
        r["old_index"] = json!(self.nodes[1].s().roster_index(uid(id)));
        r["new_index"] = json!(self.nodes[new_id].tr.index());
        r["rejoin_correct"] = json!(self.nodes[new_id].s().shared_snapshot() == Some(&prior));
    }
    fn failover(&mut self, r: &mut Value) {
        if !self.history(r, 2, 1) {
            return;
        }
        let writer = self.nodes.iter().position(|n| n.s().is_leader()).unwrap();
        let old = self.nodes[writer].s().shared_snapshot().unwrap().clone();
        self.nodes[writer].active = false;
        let cut = self.tick;
        // Previously emitted frames remain in flight. Stop after collective recovery
        // or ten seconds. Probes repeat every half second for up to three seconds.
        let mut elected = None;
        for tick in 0..10 * HZ {
            self.step(tick % 45 == 0 && tick < 270);
            if elected.is_none() {
                if let Some((id, n)) = self
                    .nodes
                    .iter()
                    .enumerate()
                    .find(|(_, n)| n.active && n.s().is_leader())
                {
                    r["successor"] = json!(id);
                    r["election_ms"] = json!(ms(self.tick - 1 - cut));
                    elected = Some(n.s().leader().unwrap());
                }
            }
            if let Some(next) = elected {
                if self.nodes.iter().filter(|n| n.active).all(|n| {
                    n.connected()
                        && n.s().leader() == Some(next)
                        && n.s().shared_snapshot() == Some(&old)
                }) {
                    r["recovered_ms"] = json!(ms(self.tick - 1 - cut));
                    break;
                }
            }
        }
        let pos = point(-2);
        if let Ok(key) = self.nodes[3].tr.session_mut().unwrap().request_marker(pos) {
            r["post_loss_write_ms"] =
                json!(
                    self.until(10, |net| net.nodes.iter().filter(|n| n.active).all(|n| n
                        .s()
                        .shared_snapshot()
                        .and_then(|m| m.get(&key))
                        .is_some_and(|e| e.point == Some(pos))))
                );
        }
        self.advance(3 * HZ);
    }
}
const CASES: &[&str] = &[
    "clean",
    "miss_start",
    "immediate",
    "paced",
    "batch4",
    "batch6",
    "batch6_now",
    "batch8",
    "batch8_now",
    "batch9_now",
    "hearing",
    "lobby_input",
    "loss_erase2",
    "restart_room",
    "restart_full",
    "writer_loss",
    "replay",
    "boundary",
    "open",
    "sponsored",
    "closed",
    "large",
    "miss_part",
    "reserve",
];
fn run(cap: usize, case: &str) -> Value {
    assert!(matches!(cap, 8 | 64) && CASES.contains(&case));
    let mut net = Trial::new(cap, case);
    let mut r = json!({"capacity":cap,"case":case});
    let full = matches!(
        case,
        "clean"
            | "miss_start"
            | "immediate"
            | "paced"
            | "writer_loss"
            | "loss_erase2"
            | "batch4"
            | "batch6"
            | "batch6_now"
            | "batch8"
            | "batch8_now"
            | "batch9_now"
            | "hearing"
            | "lobby_input"
    );
    let count = if full {
        cap
    } else if case == "restart_room" {
        cap - 2
    } else {
        cap - 1
    };
    r["starters"] = json!(count);
    if net.lobby(count, &mut r) {
        net.advance(120);
        if !full {
            net.late_join(&mut r);
            if case.starts_with("restart_") {
                net.restart(&mut r);
            }
        } else if matches!(case, "writer_loss" | "loss_erase2") {
            net.failover(&mut r);
        } else {
            net.step(true);
            net.advance(90);
        }
    }
    net.finish(r)
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    for arg in &args {
        assert!(
            arg.split_once(':')
                .is_some_and(|(n, name)| matches!(n, "8" | "64") && CASES.contains(&name)),
            "unknown selection {arg}"
        );
    }
    for cap in [8, 64] {
        for &case in CASES {
            if args.is_empty() || args.contains(&format!("{cap}:{case}")) {
                println!("{}", run(cap, case));
            }
        }
    }
}
