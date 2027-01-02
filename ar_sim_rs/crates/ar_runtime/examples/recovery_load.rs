//! Real-time single-host workload. Only permanent survivors owe/receive scored inputs.
use ar_runtime::{
    api::{Delivery, Pose, Position, Uid},
    *,
};
use std::{
    collections::{HashMap, HashSet},
    net::UdpSocket,
    thread,
    time::{Duration, Instant},
};
fn sample(i: usize, x: f64) -> Avatar {
    Avatar {
        pose: Pose([x, i as f64, 0., 1., 0., 0., 0.]),
        velocity: [1., 0., 0.],
        fix: Fix {
            position: Position {
                lat: 35.,
                lon: -116.,
                hae: 700.,
            },
            ce: 1.,
            le: 2.,
        },
    }
}
fn rss() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|s| s.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let n: usize = args[1].parse().unwrap();
    let seconds: usize = args[2].parse().unwrap();
    let fault = match args[3].as_str() {
        "loss" => true,
        "intact" => false,
        _ => panic!(),
    };
    assert!([8, 64].contains(&n) && seconds >= 10);
    let port = UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let root = std::env::temp_dir().join(format!("ar-load-{}-{port}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut peers: Vec<_> = (0..n)
        .map(|index| {
            let mut c = Config::loopback(
                42,
                port,
                Membership::Voting {
                    index,
                    roster: (1..=n as u32).map(Uid).collect(),
                    store: Store::Create(root.join(index.to_string())),
                },
            );
            c.batch = 4;
            Some(Runtime::start(c).unwrap())
        })
        .collect();
    let point = MarkerPoint {
        frame: 1,
        xyz_mm: [123, 456, 789],
        style: 1,
    };
    let send = |peer: &Runtime, c| {
        peer.submit(c)
            .unwrap()
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
    };
    let Accepted::Marker(id) = send(
        peers.last().unwrap().as_ref().unwrap(),
        Command::RequestPoint(point),
    ) else {
        panic!()
    };
    let mut f = Frame::default();
    let warm = Instant::now();
    loop {
        let mut ready = true;
        for p in peers.iter().flatten() {
            p.drain(&mut f);
            ready &= f
                .markers
                .as_ref()
                .and_then(|m| m.get(&id))
                .is_some_and(|m| m.point == Some(point));
        }
        if ready {
            break;
        }
        assert!(warm.elapsed() < Duration::from_secs(20), "initial point");
        thread::sleep(Duration::from_millis(5));
    }
    let original = peers[0].as_ref().unwrap().status().authority.unwrap();
    assert_eq!(original.writer, Uid(1));
    let mut metrics = vec![];
    let mut issued = HashMap::new();
    let mut replies = vec![];
    let mut got = HashSet::new();
    let mut lat = Vec::new();
    let mut duplicates = 0;
    let mut loss_at = None;
    let mut election = None;
    let mut request = false;
    let mut deleted = None;
    let mut seen_delete = vec![false; n];
    let mut regressions = 0;
    let mut next = 0;
    let mut memory = vec![];
    let mut next_pose = Duration::ZERO;
    let mut decision = HashMap::new();
    let mut conflicts = 0;
    let start = Instant::now();
    let total = seconds * (n - 1);
    while start.elapsed() < Duration::from_secs(seconds as u64 + 2) {
        let t = start.elapsed();
        if memory.len() <= t.as_secs() as usize {
            memory.push(rss())
        }
        if t.as_secs() >= 4 && loss_at.is_none() {
            loss_at = Some(start.elapsed());
            if fault {
                metrics.push(peers[0].take().unwrap().shutdown().unwrap());
            }
        }
        let update = t >= next_pose && t.as_secs() < seconds as u64;
        if update {
            next_pose = t + Duration::from_millis(15);
        }
        while next < total && Duration::from_secs_f64(next as f64 / (n - 1) as f64) <= t {
            let i = 1 + next % (n - 1);
            let seq = 1 + next / (n - 1);
            let a = sample(i, t.as_secs_f64());
            let at = Instant::now();
            let r = peers[i]
                .as_ref()
                .unwrap()
                .submit(Command::Input {
                    pose: a.pose,
                    fix: a.fix,
                })
                .unwrap();
            issued.insert((i, seq as i64), at);
            replies.push((seq, r));
            next += 1;
        }
        let mut agreed = true;
        let mut confirmed = true;
        let mut w = None;
        for (i, p) in peers.iter().enumerate() {
            let Some(p) = p else { continue };
            if update {
                p.publish(Instant::now(), sample(i, t.as_secs_f64()))
                    .unwrap();
            }
            p.drain(&mut f);
            let received = Instant::now();
            let view = f.status.authority.unwrap();
            assert!(view.storage_ok);
            if let Some(prev) = decision.insert(view.revision, (view.term, view.writer)) {
                if prev != (view.term, view.writer) {
                    conflicts += 1;
                }
            }
            agreed &= !view.syncing
                && (!fault || (view.writer != original.writer && view.term > original.term))
                && *w.get_or_insert((view.writer, view.term)) == (view.writer, view.term);
            let record = f.markers.as_ref().and_then(|m| m.get(&id));
            if seen_delete[i] && record.is_some_and(|m| m.point.is_some()) {
                regressions += 1;
            }
            let tomb = record.is_some_and(|m| m.point.is_none());
            seen_delete[i] |= tomb;
            confirmed &= tomb;
            if i == 0 {
                continue;
            }
            for d in &f.deliveries {
                if let Delivery::Input(x) = d {
                    let k = (x.id.owner.0 as usize, x.id.sequence);
                    assert_ne!(i, k.0);
                    if !got.insert((i, k)) {
                        duplicates += 1;
                    } else {
                        lat.push(received.duration_since(issued[&k]).as_micros() as u64);
                    }
                }
            }
        }
        if let Some(at) = loss_at {
            if agreed
                && !request
                && peers[n - 1]
                    .as_ref()
                    .unwrap()
                    .status()
                    .capabilities
                    .edit_markers
            {
                election = Some((start.elapsed() - at).as_millis());
                send(
                    peers[n - 1].as_ref().unwrap(),
                    Command::RequestTombstone(id),
                );
                request = true;
            }
            if request && confirmed && deleted.is_none() {
                deleted = Some((start.elapsed() - at).as_millis());
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    for (seq, r) in replies {
        assert_eq!(r.try_recv(), Ok(Ok(Accepted::Input(seq as i64))));
    }
    for p in peers.into_iter().flatten() {
        metrics.push(p.shutdown().unwrap())
    }
    let sum = |f: fn(&Metrics) -> u64| metrics.iter().map(f).sum::<u64>();
    let peak = metrics.iter().map(|m| m.peak_ledger_bits).max().unwrap();
    lat.sort_unstable();
    let q = |pct: usize| lat[(lat.len() * pct).div_ceil(100) - 1];
    let owed = total * (n - 2);
    let missing = owed - got.len();
    let misses = missing + lat.iter().filter(|&&x| x > 59000).count();
    let errors = sum(|m| {
        m.ledger_violations
            + m.send_errors
            + m.decode_errors
            + m.output_drops
            + m.protocol.deliveries_dropped
            + m.protocol.trace_dropped
            + m.protocol.diagnostics_dropped
    });
    println!("peers={n} seconds={seconds} loss={fault} owed={owed} missing={missing} duplicates={duplicates} late_or_missing={misses} p50_us={} p99_us={} max_us={} agreement_ms={} tombstone_ms={} rev_conflicts={conflicts} revivals={regressions} errors={errors} skipped={} peak_bits={peak} rss_kib={}",q(50),q(99),q(100),election.map_or(-1,|t|t as i64),deleted.map_or(-1,|t|t as i64),sum(|m|m.skipped_ticks),memory.iter().map(u64::to_string).collect::<Vec<_>>().join(","));
    std::fs::remove_dir_all(root).unwrap();
    assert!(deleted.is_some() && next == total && peak <= 200000);
    assert_eq!(duplicates + regressions + conflicts + errors, 0);
}
