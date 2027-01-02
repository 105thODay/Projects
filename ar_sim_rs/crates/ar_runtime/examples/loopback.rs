//! Exercise a complete local roster. Run with "8 lobby", "8 fixed" or "64 fixed".
use ar_runtime::{
    api::{Delivery, Indication, Pose, Position, Uid},
    *,
};
use std::{
    collections::HashSet,
    net::Ipv4Addr,
    thread,
    time::{Duration, Instant},
};

fn sample(id: usize) -> Avatar {
    Avatar {
        pose: Pose([id as f64, 0., 0., 1., 0., 0., 0.]),
        velocity: [0.; 3],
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
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let n = args.get(1).map_or(8, |x| x.parse::<usize>().unwrap());
    let lobby = match args.get(2).map(String::as_str).unwrap_or("lobby") {
        "lobby" => true,
        "fixed" => false,
        _ => panic!("choose lobby or fixed"),
    };
    assert!((2..=64).contains(&n) && (!lobby || n <= 8));
    let port = 30000 + (std::process::id() % 20000) as u16;
    let batch = args.get(3).map_or(1, |x| x.parse::<usize>().unwrap());
    let nodes: Vec<_> = (0..n)
        .map(|id| {
            let membership = if lobby {
                Membership::Lobby {
                    uid: Uid(0xb0 + id as u32),
                    leader: id == 0,
                }
            } else {
                Membership::Fixed {
                    index: id as u32,
                    players: n as u32,
                }
            };
            let mut c = Config::loopback(0x3011, port, membership);
            if n > 8 {
                c.cell = Some(Ipv4Addr::new(239, 251, 51, 2 + (id / 8) as u8));
            }
            c.batch = batch;
            Runtime::start(c).unwrap()
        })
        .collect();
    let mut frame = Frame::default();
    let mut asks = std::collections::BTreeSet::new();
    let mut started = false;
    let mut sent = false;
    let mut complete = None;
    let mut events = HashSet::new();
    let mut poses = HashSet::new();
    let mut duplicates = 0;
    let start = Instant::now();
    let target = n * (n - 1);
    let mut replies = Vec::new();
    while start.elapsed() < Duration::from_secs(20) {
        for (id, peer) in nodes.iter().enumerate() {
            peer.publish(Instant::now(), sample(id)).unwrap();
            peer.drain(&mut frame);
            for it in &frame.indications {
                if let Indication::JoinRequest { candidate } = it {
                    assert_eq!(id, 0);
                    asks.insert(candidate.0);
                }
            }
            let Some(me) = frame.status.index else {
                continue;
            };
            for d in &frame.deliveries {
                match d {
                    Delivery::Avatar(a) => {
                        assert_ne!(a.member, me);
                        poses.insert((me, a.member));
                    }
                    Delivery::Input(x) => {
                        assert_ne!(x.id.owner, me);
                        assert_eq!(x.id.sequence, 1);
                        if !events.insert((me, x.id.owner)) {
                            duplicates += 1
                        }
                    }
                    _ => {}
                }
            }
        }
        if lobby && !started {
            let host = &nodes[0];
            if host
                .status()
                .pacing
                .is_some_and(|p| p.admit_wait_ns == 0 && p.queued_bits == 0)
            {
                if let Some(uid) = asks.pop_first() {
                    let reply = host.submit(Command::Admit(Uid(uid))).unwrap();
                    assert!(matches!(
                        reply.recv_timeout(Duration::from_secs(2)),
                        Ok(Ok(Accepted::Seat(_)))
                    ));
                }
            }
            if host
                .status()
                .lobby
                .is_some_and(|s| s.members == n as u32 && s.ready && !s.fallback)
                && nodes.iter().all(|p| p.status().capabilities.publish_pose)
            {
                host.submit(Command::Start)
                    .unwrap()
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap();
                started = true;
            }
        }
        if !sent
            && poses.len() == target
            && nodes.iter().all(|p| p.status().capabilities.send_input)
        {
            for (id, p) in nodes.iter().enumerate() {
                let a = sample(id);
                replies.push(
                    p.submit(Command::Input {
                        pose: a.pose,
                        fix: a.fix,
                    })
                    .unwrap(),
                );
            }
            sent = true;
        }
        if events.len() == target
            && complete.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(350)
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let mut errors = 0;
    let mut peak = 0;
    let mut skipped = 0;
    for node in nodes {
        let m = node.shutdown().unwrap();
        errors += m.ledger_violations
            + m.send_errors
            + m.decode_errors
            + m.output_drops
            + m.protocol.deliveries_dropped
            + m.protocol.trace_dropped
            + m.protocol.diagnostics_dropped;
        peak = peak.max(m.peak_ledger_bits);
        skipped += m.skipped_ticks;
    }
    println!("players={n} lobby={lobby} batch={batch} pose_pairs={} urgent_pairs={} expected={target} duplicates={duplicates} errors={errors} peak_bits={peak} skipped_ticks={skipped}",poses.len(),events.len());
    assert_eq!(replies.len(), n);
    for r in replies {
        assert_eq!(r.try_recv(), Ok(Ok(Accepted::Input(1))))
    }
    assert_eq!(
        (events.len(), poses.len(), duplicates, errors),
        (target, target, 0, 0)
    );
    assert!(peak <= 200_000);
}
