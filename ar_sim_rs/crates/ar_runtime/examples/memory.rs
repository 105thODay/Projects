//! Linux RSS control. Fixed-size counters only. Long enough to turn over
//! both 1024-entry event windows without retaining the history in the driver.
use ar_runtime::{
    api::{Delivery, Pose, Position},
    *,
};
use std::{
    net::{Ipv4Addr, UdpSocket},
    thread,
    time::{Duration, Instant},
};
fn main() {
    let port = UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let peers: Vec<_> = (0..64)
        .map(|i| {
            let mut c = Config::loopback(
                678,
                port,
                Membership::Fixed {
                    index: i,
                    players: 64,
                },
            );
            c.cell = Some(Ipv4Addr::new(239, 251, 51, 2 + (i / 8) as u8));
            c.batch = 4;
            Runtime::start(c).unwrap()
        })
        .collect();
    let mut f = Frame::default();
    let mut pending = Vec::with_capacity(64);
    let mut received = 0u64;
    let mut issued = 0u64;
    let mut accepted = 0u64;
    let mut refused = 0u64;
    let mut last = Duration::ZERO;
    let mut log = 0;
    let start = Instant::now();
    let mut a = Avatar {
        pose: Pose([0., 0., 0., 1., 0., 0., 0.]),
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
    };
    println!("elapsed_s,rss_kib,issued,accepted,refused,received,max_tx_history,max_rx_window,errors,peak_bits");
    while start.elapsed().as_secs() < 213 {
        let t = start.elapsed();
        let update = t - last >= Duration::from_millis(16);
        if update {
            last = t;
        }
        while issued < 64 * 6 * 210 && t.as_secs_f64() >= issued as f64 / 384. {
            let i = (issued % 64) as usize;
            assert!(pending.len() < 256);
            pending.push(
                peers[i]
                    .submit(Command::Input {
                        pose: a.pose,
                        fix: a.fix,
                    })
                    .unwrap(),
            );
            issued += 1;
        }
        pending.retain(|r| match r.try_recv() {
            Ok(Ok(Accepted::Input(_))) => {
                accepted += 1;
                false
            }
            Ok(Err(api::Refusal::LedgerFull)) => {
                refused += 1;
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            x => panic!("{x:?}"),
        });
        for p in &peers {
            if update {
                a.pose.0[0] = t.as_secs_f64();
                p.publish(Instant::now(), a).unwrap();
            }
            p.drain(&mut f);
            received += f
                .deliveries
                .iter()
                .filter(|d| matches!(d, Delivery::Input(_)))
                .count() as u64;
        }
        if t.as_secs() >= log {
            let mut tx = 0;
            let mut rx = 0;
            let mut errors = 0;
            let mut peak = 0;
            for p in &peers {
                let m = p.status().metrics;
                tx = tx.max(m.protocol.events_kept);
                rx = rx.max(m.protocol.receive_window_peak);
                errors += m.send_errors
                    + m.decode_errors
                    + m.output_drops
                    + m.protocol.deliveries_dropped
                    + m.ledger_violations;
                peak = peak.max(m.peak_ledger_bits);
            }
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let rss = status
                .lines()
                .find(|s| s.starts_with("VmRSS:"))
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap();
            println!(
                "{},{rss},{issued},{accepted},{refused},{received},{tx},{rx},{errors},{peak}",
                t.as_secs()
            );
            assert!(tx <= api::EVENTS_KEPT && rx <= api::RECEIVE_WINDOW && peak <= 200000);
            log += 1;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(accepted + refused, issued);
    for p in peers {
        p.shutdown().unwrap();
    }
}
