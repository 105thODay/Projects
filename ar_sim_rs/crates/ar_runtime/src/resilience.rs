//! Deterministic schedules against the runtime's actual transport configuration.
use super::*;
use api::{Delivery, Pose, Position, Uid};
use ar_net::{
    ledger::Class,
    transport::{Trace, Transport},
};
use std::collections::{BTreeMap, HashSet};
const MS: u64 = 1_000_000;
const UTC: i64 = 1_800_000_000_000_000;
fn tick(k: u64) -> u64 {
    k * 1_000_000_000 / 90
}
fn pose() -> Avatar {
    Avatar {
        pose: Pose([1., 2., 3., 1., 0., 0., 0.]),
        velocity: [0.; 3],
        fix: Fix {
            position: Position {
                lat: 0.,
                lon: 0.,
                hae: 0.,
            },
            ce: 1.,
            le: 2.,
        },
    }
}
struct Stores(std::path::PathBuf);
impl Stores {
    fn new(label: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ar-{label}-{}", std::process::id()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn peer(&self, i: usize, n: usize, resume: bool, utc: i64) -> Transport {
        let path = self.0.join(i.to_string());
        let mut c = Config::loopback(
            42,
            34567,
            Membership::Voting {
                index: i,
                roster: (1..=n as u32).map(Uid).collect(),
                store: if resume {
                    Store::Resume(path)
                } else {
                    Store::Create(path)
                },
            },
        );
        c.route_voters().unwrap();
        worker::build(&c, utc).unwrap()
    }
}
impl Drop for Stores {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
type Wire = Arc<Vec<u8>>;
fn frames(p: &mut Transport, t: u64, issue: bool) -> Vec<(Class, Wire)> {
    p.begin(t);
    let a = pose();
    if issue {
        p.send_input(t, t, a.pose, a.fix).unwrap();
    }
    p.finish(t);
    p.take_trace()
        .into_iter()
        .filter_map(|r| match r {
            Trace::Sent { class, wire, .. } => Some((class, wire)),
            _ => None,
        })
        .collect()
}
fn inputs(p: &mut Transport, t: u64) -> Vec<api::InputDelivery> {
    let mut v = Vec::new();
    p.take_deliveries(t, &mut v);
    v.into_iter()
        .filter_map(|d| {
            if let Delivery::Input(x) = d {
                Some(x)
            } else {
                None
            }
        })
        .collect()
}
#[test]
fn restart_reordering_and_clock_steps() {
    for shift in [-60_000_000, 0, 60_000_000] {
        let stores = Stores::new("clock");
        let mut a = stores.peer(1, 8, false, UTC);
        let mut b = stores.peer(0, 8, false, UTC);
        let event = |p: &mut Transport, k| {
            frames(p, tick(k), true)
                .into_iter()
                .find(|(c, _)| *c == Class::Urgent)
                .unwrap()
                .1
        };
        let old1 = event(&mut a, 1);
        for k in 2..10 {
            frames(&mut a, tick(k), false);
        }
        let old2 = event(&mut a, 10);
        for wire in [&old1, &old2] {
            b.heard(wire, tick(11));
        }
        assert_eq!(inputs(&mut b, tick(11)).len(), 2);
        drop(a);
        let mut c = stores.peer(1, 8, true, UTC + shift);
        let new1 = event(&mut c, 100);
        for k in 101..110 {
            frames(&mut c, tick(k), false);
        }
        let new2 = event(&mut c, 110);
        // Deliver the second event before the first. Interleave both prior copies.
        for wire in [&new2, &old2, &new1, &old1, &new2, &new1] {
            b.heard(wire, tick(112));
        }
        let got = inputs(&mut b, tick(112));
        assert_eq!(
            got.iter().map(|x| x.id.sequence).collect::<Vec<_>>(),
            [1_000_002, 1_000_001]
        );
        println!(
            "restart shift_us={shift} new={} old_replays=0 duplicates=0",
            got.len()
        );
    }
}
#[test]
fn restart_summary_repairs_only_the_current_range() {
    let stores = Stores::new("summary");
    drop(stores.peer(1, 8, false, UTC));
    let mut a = stores.peer(1, 8, true, UTC);
    let mut b = stores.peer(0, 8, false, UTC);
    let mut recovered = vec![];
    let mut repairs = 0;
    for k in 90..260 {
        let t = tick(k);
        for (class, wire) in frames(&mut a, t, k == 102) {
            if class != Class::Urgent {
                b.heard(&wire, t);
            }
            if class == Class::Repair {
                repairs += 1;
            }
        }
        for (_, wire) in frames(&mut b, t, false) {
            a.heard(&wire, t);
        }
        recovered.extend(inputs(&mut b, t));
    }
    assert_eq!(recovered.len(), 1);
    assert!(recovered[0].repaired);
    assert_eq!((recovered[0].id.sequence, repairs), (1_000_001, 1));
    assert_eq!(b.usage(tick(260)).repairs_owed, 0);
}
#[test]
fn jitter_loss_repair_and_drift() {
    for seed in [101u64, 202, 303] {
        for ppm in [-100i64, 100] {
            let fixed = |index| {
                worker::build(
                    &Config::loopback(19, 32123, Membership::Fixed { index, players: 2 }),
                    UTC,
                )
                .unwrap()
            };
            let (mut a, mut b) = (fixed(0), fixed(1));
            let mut pending: BTreeMap<u64, Vec<(bool, Wire)>> = BTreeMap::new();
            let mut rng = seed;
            let mut got = HashSet::new();
            let (mut missed, mut repaired, mut drops, mut injected, mut inversions) =
                (0, 0, 0, 0, 0);
            let mut newest = 0;
            let mut sent = 0;
            for k in 0..2250 {
                let t = tick(k);
                let local = (t as i64 + (t / 1_000_000) as i64 * ppm) as u64;
                for (to_b, wire) in pending.remove(&k).unwrap_or_default() {
                    if to_b {
                        b.heard(&wire, t)
                    } else {
                        a.heard(&wire, local)
                    }
                }
                let issue = k < 1800 && k % 18 == 0;
                if issue {
                    sent += 1;
                }
                for (to_b, list) in [
                    (true, frames(&mut a, local, issue)),
                    (false, frames(&mut b, t, false)),
                ] {
                    for (class, wire) in list {
                        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                        let r = rng >> 32;
                        // Erase the three original copies of every tenth event in addition to random loss.
                        if (to_b && class == Class::Urgent && sent % 10 == 0) || r % 100 < 10 {
                            drops += 1;
                            continue;
                        }
                        let at = k + 1 + (r / 100) % 4;
                        pending.entry(at).or_default().push((to_b, wire.clone()));
                        if (r / 400) % 4 == 0 {
                            pending.entry(at + 8).or_default().push((to_b, wire));
                            injected += 1;
                        }
                    }
                }
                for x in inputs(&mut b, t) {
                    let s = x.id.sequence;
                    assert!((1..=100).contains(&s) && got.insert(s));
                    inversions += usize::from(s < newest);
                    newest = newest.max(s);
                    repaired += usize::from(x.repaired);
                    missed += usize::from(t - tick((s as u64 - 1) * 18) > 59 * MS);
                }
            }
            let peak = a.ledger().max_total.max(b.ledger().max_total);
            println!("channel seed={seed} ppm={ppm} events={} late={missed} repaired={repaired} dropped_frames={drops} extra_copies={injected} out_of_order={inversions} peak_bits={peak}",got.len());
            assert_eq!((got.len(), sent), (100, 100));
            assert!(repaired >= 10 && inversions > 0 && peak <= 200000);
            assert_eq!(a.ledger().violations + b.ledger().violations, 0);
        }
    }
}
#[test]
fn minority_partition_and_heal() {
    for n in [8, 64] {
        let stores = Stores::new("split");
        let mut peers: Vec<_> = (0..n).map(|i| stores.peer(i, n, false, UTC)).collect();
        let request = |p: &mut Transport| {
            p.session_mut()
                .unwrap()
                .request_marker(MarkerPoint {
                    frame: 1,
                    xyz_mm: [2, 3, 4],
                    style: 1,
                })
                .unwrap()
        };
        let id = request(&mut peers[n - 1]);
        let mut queue: Vec<(usize, Wire)> = Vec::new();
        let mut deleted = vec![false; n];
        let mut convergence = None;
        let mut revisions = BTreeMap::new();
        let mut edit = false;
        let mut majority = false;
        for k in 0..1080 {
            let t = tick(k);
            let split = (180..720).contains(&k);
            let group = |i: usize| i == 0;
            for (src, wire) in std::mem::take(&mut queue) {
                for (j, peer) in peers.iter_mut().enumerate() {
                    if j != src && (!split || group(j) == group(src)) {
                        peer.heard(&wire, t);
                    }
                }
            }
            let mut all = true;
            for (j, peer) in peers.iter_mut().enumerate() {
                for (_, wire) in frames(peer, t, false) {
                    queue.push((j, wire))
                }
                let s = peer.session_mut().unwrap();
                let view = s.authority(t).unwrap();
                let record = s.shared_snapshot().and_then(|m| m.get(&id));
                if let Some(m) = record {
                    if m.point.is_none() {
                        deleted[j] = true;
                    } else {
                        assert!(!deleted[j]);
                    }
                }
                if k == 179 {
                    assert!(record.is_some_and(|m| m.point.is_some()));
                }
                if split && j == 0 {
                    assert!(!deleted[j]);
                }
                if let Some(prev) = revisions.insert(
                    view.revision,
                    (view.term, view.writer, record.map(|m| m.point)),
                ) {
                    assert_eq!((prev.0, prev.1), (view.term, view.writer));
                    if let (Some(a), Some(b)) = (prev.2, record) {
                        assert_eq!(a, b.point);
                    }
                }
                all &= record.is_some_and(|m| m.point.is_none())
                    && view.writer != Uid(1)
                    && !view.syncing;
                if split
                    && j == n - 1
                    && view.writer != Uid(1)
                    && !edit
                    && s.capabilities().edit_markers
                {
                    s.request_tombstone(id).unwrap();
                    edit = true;
                }
            }
            if k == 719 {
                majority = deleted[1..].iter().all(|d| *d);
                assert!(majority);
            }
            if k >= 720 && all {
                convergence.get_or_insert((t - tick(720)) / MS);
            }
        }
        let peak = peers.iter().map(|p| p.ledger().max_total).max().unwrap();
        assert!(peak <= 200000 && majority && deleted.iter().all(|d| *d));
        assert!(peers.iter().all(|p| p.ledger().violations == 0));
        let w = peers[0].session().unwrap().authority(tick(1080)).unwrap();
        assert!(peers
            .iter()
            .all(|p| p.session().unwrap().authority(tick(1080)).unwrap() == w
                || p.session()
                    .unwrap()
                    .authority(tick(1080))
                    .is_some_and(|a| a.writer == w.writer
                        && a.term == w.term
                        && a.revision == w.revision)));
        println!(
            "partition peers={n} split_ms=6000 heal_ms={} peak_bits={peak}",
            convergence.unwrap()
        );
    }
}

#[test]
fn stalled_renderer_and_long_running_queues() {
    // Two protocol instances with the actual frame mailbox. No renderer drain
    // for the first minute, then run another 29 virtual minutes.
    let fixed = |index| {
        worker::build(
            &Config::loopback(9, 32543, Membership::Fixed { index, players: 2 }),
            UTC,
        )
        .unwrap()
    };
    let (mut a, mut b) = (fixed(0), fixed(1));
    let mut m = Mailbox::default();
    let (mut drops, mut total, mut drained) = (0, 0, 0);
    let mut out = Vec::new();
    let mut peak = 0;
    for k in 0..(1801 * 90) {
        let t = tick(k);
        a.set_avatar_sample(pose(), t);
        for (_, wire) in frames(&mut a, t, k < 1800 * 90 && k % 18 == 0) {
            b.heard(&wire, t);
        }
        for (_, wire) in frames(&mut b, t, false) {
            a.heard(&wire, t);
        }
        b.take_deliveries(t, &mut out);
        for d in out.drain(..) {
            if matches!(d, Delivery::Input(_)) {
                total += 1;
            }
            drops += m.deliver(d);
        }
        assert!(m.poses.len() <= 1);
        peak = peak.max(m.events.len());
        if k >= 60 * 90 {
            drained += m.events.len();
            m.events.clear();
            m.poses.clear();
        }
    }
    assert_eq!((peak, total, drained, drops), (256, 9000, 8955, 45));
    let tx = a.usage(tick(1801 * 90));
    let rx = b.usage(tick(1801 * 90));
    assert_eq!(tx.events_kept, api::EVENTS_KEPT);
    assert_eq!(rx.receive_window_peak, api::RECEIVE_WINDOW);
    assert_eq!(
        b.pose_history(api::MemberIndex(0)).count(),
        api::POSE_HISTORY
    );
    assert_eq!(a.ledger().violations + b.ledger().violations, 0);
    println!("stall seconds=60 virtual_s=1801 total={total} drained={drained} drops={drops} peak={peak} tx_history={} rx_window={}",tx.events_kept,rx.receive_window_peak);
}
