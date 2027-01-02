use ar_runtime::{
    api::{Delivery, Pose, Position, Uid},
    *,
};
use std::{
    net::UdpSocket,
    thread,
    time::{Duration, Instant},
};
fn port() -> u16 {
    UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
#[track_caller]
fn until(mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(12), "timeout");
        thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn durable_writer_loss_and_resume() {
    let port = port();
    let root = std::env::temp_dir().join(format!("ar-vote-{}-{port}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let config = |index, resume| {
        let path = root.join(format!("node{index}"));
        let store = if resume {
            Store::Resume(path)
        } else {
            Store::Create(path)
        };
        let mut c = Config::loopback(
            42,
            port,
            Membership::Voting {
                index,
                roster: (1..=8).map(Uid).collect(),
                store,
            },
        );
        c.batch = 4;
        c
    };
    assert!(Runtime::start(config(0, true)).is_err());
    let mut peers: Vec<_> = (0..8)
        .map(|i| Runtime::start(config(i, false)).unwrap())
        .collect();
    assert!(Runtime::start(config(0, true)).is_err());
    until(|| peers.iter().all(|p| p.status().capabilities.edit_markers));
    let old = peers[0].status().authority.unwrap();
    assert_eq!(old.writer, Uid(1));
    let point = MarkerPoint {
        frame: 1,
        xyz_mm: [1, 2, 3],
        style: 1,
    };
    let send = |peer: &Runtime, c| {
        peer.submit(c)
            .unwrap()
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap()
    };
    let live_input = |sender: &Runtime, others: &[Runtime], seq| {
        let c = Command::Input {
            pose: Pose([1., 2., 3., 1., 0., 0., 0.]),
            fix: Fix {
                position: Position {
                    lat: 0.,
                    lon: 0.,
                    hae: 0.,
                },
                ce: 1.,
                le: 1.,
            },
        };
        assert_eq!(send(sender, c), Accepted::Input(seq));
        let mut seen = vec![0; others.len()];
        let start = Instant::now();
        until(|| {
            for (i, p) in others.iter().enumerate() {
                let mut f = Frame::default();
                p.drain(&mut f);
                for d in f.deliveries {
                    if let Delivery::Input(x) = d {
                        assert_eq!((x.id.owner.0, x.id.sequence), (0, seq));
                        seen[i] += 1;
                        assert_eq!(seen[i], 1);
                    }
                }
            }
            seen.iter().all(|&v| v == 1) && start.elapsed() > Duration::from_millis(150)
        });
    };
    live_input(&peers[0], &peers[1..], 1);
    let Accepted::Marker(id) = send(&peers[7], Command::RequestPoint(point)) else {
        panic!()
    };
    let check = |p: &Runtime, value| {
        let mut f = Frame::default();
        p.drain(&mut f);
        f.markers
            .as_ref()
            .and_then(|m| m.get(&id))
            .is_some_and(|m| m.point == value)
    };
    until(|| peers.iter().all(|p| check(p, Some(point))));
    peers.remove(0).shutdown().unwrap();
    until(|| {
        let w = peers[0].status().authority.unwrap();
        w.writer != old.writer
            && w.term > old.term
            && peers.iter().all(|p| {
                p.status().capabilities.edit_markers
                    && p.status()
                        .authority
                        .is_some_and(|a| a.writer == w.writer && a.term == w.term)
            })
    });
    send(&peers[6], Command::RequestTombstone(id));
    until(|| peers.iter().all(|p| check(p, None)));
    let new = peers[0].status().authority.unwrap();
    let recovered = Runtime::start(config(0, true)).unwrap();
    until(|| {
        check(&recovered, None)
            && recovered
                .status()
                .authority
                .is_some_and(|a| a.term == new.term && a.writer == new.writer && !a.local_writer)
    });
    live_input(&recovered, &peers, 1_000_001);
    for p in peers.into_iter().chain([recovered]) {
        let m = p.shutdown().unwrap();
        assert_eq!(
            (m.ledger_violations, m.send_errors, m.output_drops),
            (0, 0, 0)
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn pose_expiry_and_restart() {
    let port = port();
    let cfg = |index| Config::loopback(7, port, Membership::Fixed { players: 2, index });
    assert!(Runtime::start(cfg(2)).is_err());
    let mut c = cfg(0);
    c.batch = 17;
    assert!(Runtime::start(c).is_err());
    let rx = Runtime::start(cfg(1)).unwrap();
    let tx = Runtime::start(cfg(0)).unwrap();
    let avatar = Avatar {
        pose: Pose([0., 0., 0., 1., 0., 0., 0.]),
        velocity: [0.; 3],
        fix: Fix {
            position: Position {
                lat: 0.,
                lon: 0.,
                hae: 0.,
            },
            ce: 1.,
            le: 1.,
        },
    };
    let at = Instant::now();
    assert_eq!(
        tx.publish(
            at,
            Avatar {
                velocity: [f64::NAN; 3],
                ..avatar
            }
        ),
        Err(SubmitError::Invalid)
    );
    tx.publish(at, avatar).unwrap();
    assert_eq!(tx.publish(at, avatar), Err(SubmitError::OutOfOrder));
    let has_pose = || {
        let mut f = Frame::default();
        rx.drain(&mut f);
        f.deliveries
            .iter()
            .any(|d| matches!(d, Delivery::Avatar(_)))
    };
    until(has_pose);
    until(|| tx.status().metrics.pose_expirations == 1);
    has_pose();
    thread::sleep(Duration::from_millis(150));
    assert!(!has_pose());
    tx.publish(Instant::now(), avatar).unwrap();
    until(has_pose);
    tx.tracking_lost();
    assert_eq!(tx.publish(at, avatar), Err(SubmitError::OutOfOrder));
    tx.publish(Instant::now(), avatar).unwrap();
    until(has_pose);
    tx.shutdown().unwrap();
    rx.shutdown().unwrap();
}

#[test]
fn lobby_locks_inputs_and_exposes_marker_locations() {
    let port = port();
    let peer = |i| {
        Runtime::start(Config::loopback(
            12,
            port,
            Membership::Lobby {
                uid: Uid(i),
                leader: i == 1,
            },
        ))
        .unwrap()
    };
    let a = peer(1);
    let b = peer(2);
    let send = |p: &Runtime, c| {
        p.submit(c)
            .unwrap()
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
    };
    let pose = Pose([2., 3., 4., 0., 1., 0., 0.]);
    let fix = Fix {
        position: Position {
            lat: 0.,
            lon: 0.,
            hae: 0.,
        },
        ce: 1.,
        le: 1.,
    };
    assert!(send(&a, Command::Input { pose, fix }).is_err());
    let mut f = Frame::default();
    until(|| {
        a.drain(&mut f);
        f.indications
            .iter()
            .any(|i| matches!(i, api::Indication::JoinRequest { candidate: Uid(2) }))
    });
    send(&a, Command::Admit(Uid(2))).unwrap();
    until(|| {
        a.status()
            .lobby
            .is_some_and(|s| s.ready && s.members == 2 && !s.fallback)
    });
    send(&a, Command::Start).unwrap();
    until(|| b.status().capabilities.edit_markers);
    let Accepted::Marker(id) = send(&b, Command::Place { pose, fix }).unwrap() else {
        panic!()
    };
    until(|| {
        a.drain(&mut f);
        f.lobby_map
            .as_ref()
            .is_some_and(|m| m.get(&id) == Some(&([0., 1., 0., 0.], fix)))
    });
    send(&b, Command::Delete(id)).unwrap();
    until(|| {
        a.drain(&mut f);
        f.lobby_map.as_ref().is_some_and(|m| m.is_empty())
    });
}
