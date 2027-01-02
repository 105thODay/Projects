//! 64-bit Linux loopback experiment. One independent ar_net transport per member.
mod io;
use ar_net::{
    api::{Delivery, Pose, Position},
    transport::{Avatar, Fix, Trace, Transport, TransportConfig},
};
use serde_json::json;
use std::{
    net::UdpSocket,
    sync::{mpsc, Arc, Barrier},
    thread,
    time::{Duration, Instant},
};
const SEC: u64 = 1_000_000_000;
const HZ: u64 = 90;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Arm {
    R0,
    Immediate,
    R1,
}
#[derive(Clone, Copy)]
struct Run {
    n: usize,
    arm: Arm,
    seed: u64,
    seconds: u64,
    sync: bool,
    focus: bool,
    port: u16,
}
fn tick(k: u64) -> u64 {
    k * SEC / HZ
}
fn protocol(id: usize, r: Run) -> Transport {
    let config = TransportConfig {
        participants: r.n,
        session_seed: r.seed,
        fixed_index: Some(id as i32),
        uid: String::new(),
        utc_base_us: 1_800_000_000_000_000,
        state_hz: 15.0,
        summary_hz: 3.0,
        session_hz: 3.0,
        cells: true,
        copies: 3,
        calibration_period_ns: 10 * SEC,
        limit_bits: 200_000,
        urgent_reserve_bits: 86_184,
        repair_share_bits: 32_000,
        overhead_bytes: 56,
        max_events_per_s: 7,
        first_state_sequence: 0,
        authority_headroom: None,
    };
    let mut t = Transport::new(config, None);
    t.set_trace_detail(false);
    t
}
fn avatar(t_ns: u64, index: i32) -> Avatar {
    let phase = t_ns as f64 * 1e-9;
    Avatar {
        pose: Pose([
            10.0 + 2.0 * phase.sin() + f64::from(index),
            -7.6543 + phase.cos(),
            1.6123,
            0.965_925_8,
            0.012_345_7,
            -0.003_456_7,
            0.258_819_0,
        ]),
        velocity: [2.0 * phase.cos(), -phase.sin(), 0.012],
        fix: Fix {
            position: Position {
                lat: 35.012_276_6,
                lon: -116.456_653_5,
                hae: 713.9,
            },
            ce: 1.5,
            le: 2.0,
        },
    }
}
#[derive(Default)]
struct Stats {
    kernel: Vec<u64>,
    protocol: Vec<u64>,
    queue: Vec<u64>,
    ready: Vec<u64>,
    urgent: Vec<u64>,
    jitter: Vec<u64>,
    submit: Vec<u64>,
    sent: usize,
    cell: usize,
    calls: usize,
    rx: usize,
    rx_calls: usize,
    max_bits: u64,
    submitted_peak: u64,
    bad: u64,
    repairs: u64,
    duplicate: usize,
    missing: usize,
    deferrals: u64,
    late_ticks: usize,
}
impl Stats {
    fn add(&mut self, mut other: Self) {
        macro_rules! append{($($f:ident),*)=>{$(self.$f.append(&mut other.$f);)*}}
        macro_rules! sum{($($f:ident),*)=>{$(self.$f+=other.$f;)*}}
        append!(kernel, protocol, queue, ready, urgent, jitter, submit);
        sum!(
            sent, cell, calls, rx, rx_calls, bad, repairs, duplicate, missing, deferrals,
            late_ticks
        );
        self.max_bits = self.max_bits.max(other.max_bits);
        self.submitted_peak = self.submitted_peak.max(other.submitted_peak);
    }
}
struct Peer {
    tr: Transport,
    stats: Stats,
    clock: Instant,
    first: u64,
    end: u64,
    deliveries: Vec<Delivery>,
    arrivals: Vec<(u64, u64)>,
    seen: Vec<bool>,
    id: usize,
    n: usize,
}
impl Peer {
    fn now(&self) -> u64 {
        self.clock.elapsed().as_nanos() as u64
    }
    fn hear(&mut self, data: &[u8], at: u64, age: u64) {
        let before = self.now();
        // The timestamp passed to ar_net is monotonic. Associate it with the packet's
        // kernel age so even coalesced poses can be matched to the correct arrival.
        let tag = before
            .saturating_sub(self.first - SEC)
            .max(self.arrivals.last().map_or(0, |x| x.0 + 1));
        let kernel = at.checked_sub(age).expect("timestamp before experiment");
        self.arrivals.push((tag, kernel));
        self.tr.heard(data, tag);
        let after = self.now();
        self.stats.rx += 1;
        if kernel >= self.first && kernel < self.end {
            self.stats.kernel.push(age);
            self.stats.queue.push(before - at);
            self.stats.protocol.push(after - before);
        }
    }
    fn publish(&mut self) {
        self.deliveries.clear();
        self.tr.take_deliveries(
            self.now().saturating_sub(self.first - SEC),
            &mut self.deliveries,
        );
        let now = self.now();
        for d in &self.deliveries {
            let (tag, event) = match d {
                Delivery::Input(x) => (x.received_ns, Some(x)),
                Delivery::Avatar(x) => (x.received_ns, None),
                _ => panic!("unexpected roster change"),
            };
            let index = self.arrivals.binary_search_by_key(&tag, |a| a.0).unwrap();
            let kernel = self.arrivals[index].1;
            if kernel >= self.first && kernel < self.end {
                self.stats.ready.push(now - kernel)
            }
            if let Some(x) = event {
                let owner = x.id.owner.0 as usize;
                assert!(owner < self.n && owner != self.id && x.id.sequence > 0);
                let pos = (x.id.sequence as usize - 1) * self.n + owner;
                if std::mem::replace(&mut self.seen[pos], true) {
                    self.stats.duplicate += 1
                }
                self.stats.urgent.push(now - kernel);
            }
        }
        self.arrivals.clear();
    }
}
fn offset(r: Run, id: usize) -> u64 {
    if r.sync {
        0
    } else {
        tick(1) * ((id * 17 + r.seed as usize) % r.n) as u64 / r.n as u64
    }
}
fn generate(tr: &mut Transport, r: Run, id: usize, k: u64) {
    let logical = tick(k);
    tr.begin(logical);
    let a = avatar(logical, id as i32);
    tr.set_avatar(a);
    if k >= HZ && k % HZ == 5 + (id as u64 * 29 + r.seed) % 74 {
        assert_eq!(
            tr.send_input(logical, logical, a.pose, a.fix).unwrap(),
            (k / HZ) as i64
        );
    }
    tr.finish(logical);
}
// A single producer replays the exact remote traffic destined for member 0.
// Prepare all payloads before opening the measurement window.
fn replay(r: Run) -> Vec<(u64, io::Packet)> {
    let mut out = Vec::new();
    for id in 1..r.n {
        let mut tr = protocol(id, r);
        for k in 0..(1 + r.seconds) * HZ {
            generate(&mut tr, r, id, k);
            for t in tr.take_trace() {
                if let Trace::Sent { wire, to_cell, .. } = t {
                    if !to_cell || id < 8 {
                        out.push((tick(k) + offset(r, id), (wire, to_cell)))
                    }
                }
            }
        }
        assert_eq!(tr.ledger().violations, 0);
    }
    out.sort_by_key(|x| x.0);
    out
}
fn member(r: Run, id: usize, s: UdpSocket, clock: Instant, base: u64, bar: Arc<Barrier>) -> Stats {
    let one = r.arm != Arm::R1;
    let threaded = r.arm == Arm::R0;
    let phase = offset(r, id);
    let end = base + (1 + r.seconds) * SEC;
    let stop = clock + Duration::from_nanos(end + 400_000_000);
    let mut p = Peer {
        tr: protocol(id, r),
        stats: Stats::default(),
        clock,
        first: base + SEC,
        end,
        deliveries: Vec::with_capacity(256),
        arrivals: Vec::with_capacity(512),
        seen: vec![false; r.seconds as usize * r.n],
        id,
        n: r.n,
    };
    let targets = [io::group(r.port, 0), io::group(r.port, 1 + id / 8)];
    let mut frames = Vec::with_capacity(8);
    let mut batch = io::Batch::new();
    let (tx, rx) = mpsc::channel();
    let receiver = threaded.then(|| {
        let sock = s.try_clone().unwrap();
        thread::spawn(move || {
            let mut b = io::Batch::new();
            let mut calls = 0;
            while io::readable(&sock, stop) {
                b.read(&sock, true, clock, |data, at, age| {
                    tx.send((data.to_vec(), at, age)).unwrap()
                });
                calls += 1;
            }
            calls
        })
    });
    bar.wait();
    assert!(p.now() < base, "increase preparation interval");
    let mut rolling = std::collections::VecDeque::<(u64, u64)>::new();
    let mut bits = 0;
    let mut k = 0;
    loop {
        let due = base + phase + tick(k);
        let done = k >= (r.seconds + 1) * HZ + 35;
        let until = if done {
            stop
        } else {
            clock + Duration::from_nanos(due)
        };
        if threaded {
            io::pause(until);
            while let Ok((data, at, age)) = rx.try_recv() {
                p.hear(&data, at, age)
            }
            p.publish();
        } else {
            while io::readable(&s, until) {
                batch.read(&s, one, clock, |data, at, age| p.hear(data, at, age));
                p.stats.rx_calls += 1;
                p.publish();
            }
        }
        if done {
            break;
        }
        if k >= (r.seconds + 1) * HZ {
            k += 1;
            continue;
        }
        let now = p.now();
        if k >= HZ {
            p.stats.jitter.push(now - due);
            if now - due >= tick(1) {
                p.stats.late_ticks += 1
            }
        }
        // Identical logical clock and workload at all ticks across arms.
        generate(&mut p.tr, r, id, k);
        frames.clear();
        for record in p.tr.take_trace() {
            if let Trace::Sent {
                wire,
                to_cell,
                class,
                ..
            } = record
            {
                if class == ar_net::ledger::Class::Repair {
                    p.stats.repairs += 1
                }
                p.stats.cell += usize::from(to_cell);
                frames.push((wire, to_cell));
            }
        }
        p.stats.sent += frames.len();
        p.stats.calls += io::send(&s, &targets, &frames, one);
        if !frames.is_empty() {
            let submitted = p.now();
            if k >= HZ {
                p.stats.submit.push(submitted - due);
            }
            while rolling.front().is_some_and(|(t, _)| t + SEC <= submitted) {
                bits -= rolling.pop_front().unwrap().1;
            }
            let charge = frames
                .iter()
                .map(|(w, _)| (w.len() as u64 + 56) * 8)
                .sum::<u64>();
            bits += charge;
            rolling.push_back((submitted, charge));
            p.stats.submitted_peak = p.stats.submitted_peak.max(bits);
        }
        k += 1;
    }
    if let Some(h) = receiver {
        p.stats.rx_calls = h.join().unwrap();
        while let Ok((data, at, age)) = rx.try_recv() {
            p.hear(&data, at, age)
        }
        p.publish();
    }
    p.stats.missing = p
        .seen
        .iter()
        .enumerate()
        .filter(|(i, ok)| i % r.n != id && !**ok)
        .count();
    p.stats.max_bits = p.tr.ledger().max_total;
    let u = p.tr.usage(tick(k));
    p.stats.bad = p.tr.ledger().violations
        + p.tr.stats.decode_failures
        + u.deliveries_dropped
        + u.trace_dropped
        + u.diagnostics_dropped;
    p.stats.deferrals = p.tr.stats.deferred.iter().sum();
    p.stats
}
fn pct(v: &mut [u64]) -> [u64; 4] {
    v.sort_unstable();
    [500, 950, 990, 1000].map(|q| v[(v.len() * q).div_ceil(1000) - 1])
}
fn main() {
    let a: Vec<_> = std::env::args().collect();
    assert_eq!(
        a.len(),
        7,
        "host_runtime R0|Immediate|R1 8|32|64 seed seconds sync|spread full|focus"
    );
    let n = a[2].parse().unwrap();
    let arm = match a[1].as_str() {
        "R0" => Arm::R0,
        "Immediate" => Arm::Immediate,
        "R1" => Arm::R1,
        _ => panic!("arm"),
    };
    let seconds = a[4].parse().unwrap();
    assert!(matches!(n, 8 | 32 | 64) && (1..=120).contains(&seconds));
    let sync = match a[5].as_str() {
        "sync" => true,
        "spread" => false,
        _ => panic!("phase"),
    };
    let r = Run {
        n,
        seed: a[3].parse().unwrap(),
        arm,
        seconds,
        sync,
        focus: match a[6].as_str() {
            "full" => false,
            "focus" => true,
            _ => panic!("scope"),
        },
        port: 30000 + (std::process::id() % 20000) as u16,
    };
    let count = if r.focus { 1 } else { n };
    let replay_data = if r.focus { replay(r) } else { vec![] };
    let replay_count = replay_data.len();
    let sockets: Vec<_> = (0..count).map(|id| io::open(r.port, 1 + id / 8)).collect();
    let bar = Arc::new(Barrier::new(count + 1));
    let clock = Instant::now();
    let base = 350_000_000;
    let workers: Vec<_> = sockets
        .into_iter()
        .enumerate()
        .map(|(id, s)| {
            let b = bar.clone();
            thread::spawn(move || member(r, id, s, clock, base, b))
        })
        .collect();
    bar.wait();
    io::pause(clock + Duration::from_nanos(base - 5_000_000));
    let before = io::usage();
    let start = Instant::now();
    let mut st = Stats::default();
    let mut replay_lag = Vec::new();
    if r.focus {
        let sock = socket2::Socket::new(
            socket2::Domain::IPV4,
            socket2::Type::DGRAM,
            Some(socket2::Protocol::UDP),
        )
        .unwrap();
        sock.set_multicast_if_v4(&std::net::Ipv4Addr::LOCALHOST)
            .unwrap();
        sock.set_multicast_ttl_v4(0).unwrap();
        sock.set_multicast_loop_v4(true).unwrap();
        let sock: UdpSocket = sock.into();
        let groups = [io::group(r.port, 0), io::group(r.port, 1)];
        for (ns, packet) in &replay_data {
            let deadline = clock + Duration::from_nanos(base + ns);
            io::pause(deadline);
            io::send(&sock, &groups, std::slice::from_ref(packet), true);
            replay_lag.push(deadline.elapsed().as_nanos() as u64);
        }
    }
    let results: Vec<_> = workers.into_iter().map(|h| h.join().unwrap()).collect();
    let wall = start.elapsed().as_micros();
    let after = io::usage();
    for part in results {
        st.add(part)
    }
    let expected = if r.focus {
        replay_count + st.sent
    } else {
        st.cell * 8 + (st.sent - st.cell) * n
    };
    let row = json!({
        "scope": a[6],
        "arm": a[1],
        "n": n,
        "seed": r.seed,
        "seconds": seconds,
        "phase": a[5],
        "cpu_us": after[0]-before[0],
        "wall_us": wall,
        "nvcsw": after[1]-before[1],
        "nivcsw": after[2]-before[2],
        "replay_tx": replay_count,
        "replay_lag_ns": if r.focus { Some(pct(&mut replay_lag)) } else { None },
        "tx": st.sent,
        "cell": st.cell,
        "expected_rx": expected,
        "events": st.urgent.len(),
        "peak_bits": st.max_bits,
        "deferred": st.deferrals,
        "repair_tx": st.repairs,
        "datagrams": st.kernel.len(),
        "updates": st.ready.len(),
        "ticks": st.jitter.len(),
        "errors": st.bad,
        "over_1ms": st.urgent.iter().filter(|&&x| x > 1_000_000).count(),
        "rx": st.rx,
        "tx_calls": st.calls,
        "rx_calls": st.rx_calls,
        "duplicate": st.duplicate,
        "missing": st.missing,
        "submitted_peak": st.submitted_peak,
        "late_ticks": st.late_ticks,
        "kernel_ns": pct(&mut st.kernel),
        "queue_ns": pct(&mut st.queue),
        "protocol_ns": pct(&mut st.protocol),
        "ready_ns": pct(&mut st.ready),
        "urgent_ns": pct(&mut st.urgent),
        "tick_ns": pct(&mut st.jitter),
        "submit_ns": pct(&mut st.submit),
    });
    println!("{row}");
    assert_eq!(
        (st.bad, st.missing, st.duplicate, st.rx),
        (0, 0, 0, expected)
    );
    assert_eq!(st.urgent.len(), count * (n - 1) * seconds as usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn study(n: usize) -> Run {
        Run {
            n,
            arm: Arm::R1,
            seed: 101,
            seconds: 4,
            sync: false,
            focus: true,
            port: 0,
        }
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let mut sample: Vec<_> = (1..=101).rev().collect();
        assert_eq!(pct(&mut sample), [51, 96, 100, 101]);
    }

    #[test]
    fn phases_are_distinct_within_one_period_or_all_aligned() {
        for n in [8, 32, 64] {
            let mut r = study(n);
            let slots: std::collections::BTreeSet<_> = (0..n).map(|i| offset(r, i)).collect();
            assert_eq!(slots.len(), n);
            assert!(slots.last().unwrap() < &tick(1));
            r.sync = true;
            assert!((0..n).all(|i| offset(r, i) == 0));
        }
    }

    #[test]
    fn replay_only_includes_the_seven_local_neighbors_and_session_sources() {
        let r = study(64);
        let packets = replay(r);
        assert!(packets.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(
            packets.iter().filter(|(_, (_, cell))| *cell).count(),
            7 * 15 * 5
        );
        assert_eq!(packets.len(), 7 * 15 * 5 + 63 * (6 * 5 + 3 * 4));
        let mut target = protocol(0, r);
        let mut deliveries = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (ns, (data, _)) in packets {
            target.heard(&data, ns);
            target.take_deliveries(ns, &mut deliveries);
            for item in deliveries.drain(..) {
                if let Delivery::Input(x) = item {
                    assert!(seen.insert((x.id.owner.0, x.id.sequence)));
                }
            }
        }
        for index in 1..64 {
            for seq in 1..=4 {
                assert!(seen.contains(&(index, seq)));
            }
        }
        assert_eq!(seen.len(), 63 * 4);
        assert_eq!(target.stats.decode_failures, 0);
    }
}
