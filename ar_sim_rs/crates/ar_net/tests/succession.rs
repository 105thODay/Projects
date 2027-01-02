//! Drive real session instances through encoded TAK envelopes. Each wave costs a
//! simulated 10 ms. Deliberately duplicate replies, reverse delivery and omit loopback.
use ar_net::api::{Indication, MemberIndex, Refusal, Uid};
use ar_net::session::{Outgoing, Session, SessionConfig, State};
use cot_draft::{
    authority::{Action, Authority, Decision},
    Draft, ItemId, Phase, SessionRecord,
};

const MS: u64 = 1_000_000;
const SESSION: u32 = 0x1357;

fn config(id: usize) -> SessionConfig {
    SessionConfig {
        session: SESSION,
        uid: format!("{id:08x}"),
        leader: id == 0,
        capacity: 64,
        marker_cap: 50,
        catchup_bps: 24000.0,
        catchup_window_ns: 200 * MS,
        end_us: 1_000_000_000,
    }
}

fn node(id: usize, n: u32) -> Session {
    Session::with_succession(config(id), 0, &(0..n).map(Uid).collect::<Vec<_>>(), 0).unwrap()
}

struct Net {
    peers: Vec<Session>,
    queue: Vec<(usize, Outgoing)>,
    now: u64,
}
impl Net {
    fn new(n: usize) -> Self {
        Self {
            peers: (0..n).map(|i| node(i, n as u32)).collect(),
            queue: Vec::new(),
            now: 0,
        }
    }

    fn enqueue(&mut self, i: usize, out: Vec<Outgoing>) {
        self.queue.extend(out.into_iter().map(|m| (i, m)));
    }

    fn step(&mut self, active: &[usize], allow: &impl Fn(usize, usize, &Draft) -> bool) {
        let now = self.now;
        let mut pending = std::mem::take(&mut self.queue);
        pending.reverse();
        for (i, frame) in pending {
            let draft = cot_draft::decode(&frame.wire).unwrap();
            for &j in active {
                if i == j || !allow(i, j, &draft) {
                    continue;
                }
                let mut out = Vec::new();
                let copies = if matches!(
                    &draft,
                    Draft::Authority(Authority {
                        action: Action::Support
                            | Action::Promise(_)
                            | Action::Accepted
                            | Action::Commit { .. },
                        ..
                    })
                ) {
                    3
                } else {
                    1
                };
                for _ in 0..copies {
                    self.peers[j].on_draft(draft.clone(), &frame.wire, now, &mut out);
                }
                self.enqueue(j, out);
            }
        }
        for &i in active {
            let mut out = Vec::new();
            self.peers[i].tick(now, &mut out);
            self.enqueue(i, out);
        }
        self.now += 10 * MS;
    }

    fn run(&mut self, peers: &[usize], ms: u64) {
        for _ in 0..ms / 10 {
            self.step(peers, &|_, _, _| true);
        }
    }
    fn drop_track(&mut self, leader: usize, id: i32) {
        let mut out = Vec::new();
        self.peers[leader].on_drop_track(id, self.now, &mut out);
        self.enqueue(leader, out);
    }
    fn close(&mut self, leader: usize) {
        let mut out = Vec::new();
        self.peers[leader]
            .close_session(self.now, &mut out)
            .unwrap();
        self.enqueue(leader, out);
    }
}

#[test]
fn sixty_four_peers_keep_indices_epoch_and_retained_set_through_two_elections() {
    let mut net = Net::new(64);
    let ids = (0..64).collect::<Vec<_>>();
    for p in &mut net.peers {
        p.on_marker(
            ItemId {
                owner: 63,
                sequence: 8,
            },
            b"payload",
        );
    }
    let digest = net.peers[0].digest();
    net.run(&ids, 500);
    net.run(&ids[1..], 900);
    for &i in &ids[1..] {
        let p = &mut net.peers[i];
        assert_eq!(p.leader(), Some(Uid(1)));
        assert_eq!(p.index(), Some(i as i32));
        assert_eq!(p.epoch(), 1);
        assert_eq!(p.present_mask(), u64::MAX);
        assert_eq!(p.digest(), digest);
        assert!(p.markers_ready());
        assert_eq!(
            p.take_indications()
                .iter()
                .filter(|ind| matches!(ind, Indication::LeadershipChanged { .. }))
                .count(),
            1
        );
    }
    net.run(&ids[2..], 1100);
    net.run(&ids, 1000);
    for p in &net.peers {
        assert_eq!(p.leader(), Some(Uid(2)));
        assert_eq!(p.epoch(), 1);
        assert_eq!(p.summary()["revision"], 3);
    }
    assert_eq!(
        net.peers[0].close_session(net.now, &mut vec![]),
        Err(Refusal::NotLeader)
    );
    assert_eq!(
        net.peers[1].close_session(net.now, &mut vec![]),
        Err(Refusal::NotLeader)
    );
    assert!(net.peers[1].lane_next(net.now).is_none());
}

#[test]
fn losing_two_services_uses_rank_two_and_losing_three_stalls() {
    let mut net = Net::new(8);
    net.run(&[2, 3, 4, 5, 6, 7], 750);
    assert!(!net.peers[2].authority_pending());
    net.run(&[2, 3, 4, 5, 6, 7], 250);
    assert!(net.peers[2].is_leader());
    let mut net = Net::new(8);
    net.run(&[3, 4, 5, 6, 7], 2500);
    for p in &net.peers[3..] {
        assert!(!p.is_leader());
        assert_eq!(p.writer_term(), Some(64));
        assert!(p.ready());
    }
}

#[test]
fn isolated_founder_cannot_commit_even_with_duplicate_replies() {
    let mut net = Net::new(8);
    let ids = [0, 1, 2, 3, 4, 5, 6, 7];
    net.close(0);
    assert!(net.peers[0].ready());
    for _ in 0..160 {
        net.step(&ids, &|i, j, _| (i < 2) == (j < 2));
    }
    assert!(net.peers[0].ready());
    assert!(net.peers[2].is_leader());
    net.run(&ids, 800);
    for p in &net.peers {
        assert!(p.ready());
        assert_eq!(p.leader(), Some(Uid(2)));
    }
}

#[test]
fn hidden_accepted_edit_is_recovered_before_the_writer_changes() {
    let mut net = Net::new(8);
    net.drop_track(0, 7);
    assert_eq!(net.peers[0].epoch(), 1);
    let live = [0, 1, 2, 3, 4, 5, 6];
    // Drop all acknowledgments. The old writer never sends a commit.
    for _ in 0..9 {
        net.step(&live, &|_, _, d| {
            !matches!(
                d,
                Draft::Authority(Authority {
                    action: Action::Accepted,
                    ..
                })
            )
        });
    }
    assert!(net.peers.iter().all(|p| p.epoch() == 1));
    net.run(&live[1..], 1500);
    for p in &net.peers[1..7] {
        assert_eq!(p.epoch(), 2);
        assert_eq!(p.present_mask(), 0x7f);
        assert_eq!(p.leader(), Some(Uid(1)));
        assert_eq!(p.summary()["revision"], 3);
    }
}

#[test]
fn closing_requires_three_acceptances_and_missed_terminal_record_is_repaired() {
    let mut net = Net::new(6);
    net.close(0);
    for _ in 0..10 {
        net.step(&[0, 1, 2, 3, 4, 5], &|_, j, d| {
            j != 5
                || !matches!(
                    d,
                    Draft::Authority(Authority {
                        action: Action::Commit { .. },
                        ..
                    })
                )
        });
    }
    assert_eq!(net.peers[0].state, State::Closed);
    assert!(net.peers[5].ready());
    net.run(&[0, 1, 2, 3, 4, 5], 1500);
    for p in &net.peers {
        assert_eq!(p.state, State::Closed);
    }
}

#[test]
fn brief_cut_does_not_start_an_election_and_stale_heartbeat_does_not_defer_one() {
    let mut net = Net::new(5);
    let ids = [0, 1, 2, 3, 4];
    net.run(&ids, 100);
    net.run(&ids[1..], 390);
    net.run(&ids, 400);
    assert!(net.peers.iter().all(|p| p.writer_term() == Some(64)));
    let old = Draft::Authority(Authority {
        marker_limit: 0,
        cells: 0,
        session: SESSION,
        sender: 0,
        revision: 1,
        ballot: 64,
        action: Action::Heartbeat(1),
        time_us: 0,
    });
    for _ in 0..100 {
        net.peers[1].on_draft(old.clone(), &[], net.now, &mut vec![]);
        net.step(&ids[1..], &|_, _, _| true);
    }
    assert!(net.peers[1].is_leader());
}

#[test]
fn explicit_leave_preserves_the_founders_index_and_successor_can_admit() {
    let mut net = Net::new(6);
    net.peers[0].leave_session().unwrap();
    // A leaving writer resigns first: it hands the office over, then goes.
    assert!(!net.peers[0].leaving_now());
    net.run(&[0, 1, 2, 3, 4, 5], 200);
    assert!(net.peers[0].leaving_now() && net.peers[1].is_leader());
    for i in 1..6 {
        net.drop_track(i, 0);
    }
    net.run(&[1, 2, 3, 4, 5], 1200);
    assert_eq!(net.peers[1].present_mask(), 0b111110);
    assert_eq!(net.peers[1].roster_mask(), 0b111111);
    net.peers.push(node(6, 6));
    net.peers[6].request_join(net.now).unwrap();
    let ids = [1, 2, 3, 4, 5, 6];
    net.run(&ids, 700);
    let mut out = vec![];
    assert_eq!(
        net.peers[1].admit_join(Uid(6), None, net.now, &mut out),
        Ok(MemberIndex(6))
    );
    assert_eq!(net.peers[1].roster_mask(), 0b111111);
    net.enqueue(1, out);
    net.run(&ids, 700);
    assert_eq!(net.peers[6].index(), Some(6));
    assert_eq!(net.peers[6].leader(), Some(Uid(1)));
    assert_eq!(net.peers[6].epoch(), 3);
    assert!(net.peers[6].ready());
    let mut barrier = None;
    while let Some(msg) = net.peers[1].lane_next(net.now) {
        net.peers[1].lane_sent(net.now, 1000);
        barrier = Some(msg);
    }
    net.enqueue(1, vec![barrier.unwrap()]);
    net.run(&ids, 100);
    assert!(net.peers[6].markers_ready());
    net.peers[0].request_join(net.now).unwrap();
    net.run(&[0, 1, 2, 3, 4, 5, 6], 800);
    let mut out = vec![];
    assert_eq!(
        net.peers[1].admit_join(Uid(0), None, net.now, &mut out),
        Ok(MemberIndex(0))
    );
    net.enqueue(1, out);
    net.run(&[0, 1, 2, 3, 4, 5, 6], 400);
    assert_eq!(net.peers[0].index(), Some(0));
    assert!(!net.peers[0].is_leader());
}

#[test]
fn invalid_rosters_replayed_legacy_records_and_bad_vote_masks_are_ignored() {
    for ids in [vec![0, 1, 2, 3], vec![0, 1, 2, 3, 3], vec![1, 2, 3, 4, 5]] {
        assert!(Session::with_succession(
            config(0),
            0,
            &ids.into_iter().map(Uid).collect::<Vec<_>>(),
            0
        )
        .is_err());
    }
    let mut p = node(1, 6);
    let record = SessionRecord {
        session: SESSION,
        leader: "00000000".into(),
        roster: vec![],
        departed: vec![],
        start: None,
        cells: 0,
        revision: 200,
        epoch: 5,
        phase: Phase::Closed,
        time_us: 0,
        capacity: 64,
        marker_cap: 50,
        end_us: 5,
    };
    p.on_draft(Draft::Record(record), &[], 100, &mut vec![]);
    for (session, sender, voters) in [
        (SESSION, 2, 0b11),
        (SESSION, 2, 0b110001),
        (SESSION + 1, 2, 7),
        (SESSION, 999, 7),
    ] {
        let value = Decision {
            edit: None,
            seats: 31,
            term: 130,
            epoch: 1,
            closed: false,
            departed: 0,
            roster: (0..6).collect(),
        };
        let m = Authority {
            marker_limit: 0,
            cells: 0,
            session,
            sender,
            revision: 2,
            ballot: 130,
            action: Action::Commit { voters, value },
            time_us: 0,
        };
        p.on_draft(Draft::Authority(m), &[], 200, &mut vec![]);
    }
    assert!(p.ready());
    assert_eq!(p.leader(), Some(Uid(0)));
    assert_eq!(p.summary()["revision"], 1);
}

#[test]
fn live_writer_retries_an_accepted_close_after_a_long_reply_outage() {
    let mut net = Net::new(6);
    net.close(0);
    let all = [0, 1, 2, 3, 4, 5];
    for _ in 0..120 {
        net.step(&all, &|_, _, d| {
            !matches!(
                d,
                Draft::Authority(Authority {
                    action: Action::Accepted,
                    ..
                })
            )
        });
    }
    assert!(net.peers.iter().all(Session::ready));
    net.run(&all, 1500);
    for p in &net.peers {
        assert_eq!(p.state, State::Closed);
        assert_eq!(p.summary()["revision"], 2);
    }
}

#[test]
fn nonvoter_can_take_over_but_cannot_supply_a_vote() {
    let mut net = Net::new(8);
    // Only peer 5 can reach all the voters. Voters are isolated from each other.
    for _ in 0..270 {
        net.step(&[1, 2, 3, 4, 5, 6, 7], &|i, j, _| i == 5 || j == 5);
    }
    assert!(net.peers[5].is_leader());
    net.close(5);
    net.run(&[1, 2, 5, 6, 7], 500);
    assert!(net.peers[5].ready());
    net.run(&[1, 2, 3, 5, 6, 7], 1400);
    assert_eq!(net.peers[5].state, State::Closed);
}

#[cfg(unix)]
#[test]
fn sole_intersecting_voter_recovers_chosen_edit_then_elects_writer() {
    use ar_net::session::Startup;
    let dir = std::env::temp_dir().join(format!("ar-intersection-{}", std::process::id()));
    let roster = (0..8).map(Uid).collect::<Vec<_>>();
    let open =
        |mode, now| Session::durable_succession(config(1), 0, &roster, now, &dir, mode).unwrap();
    let mut net = Net::new(8);
    net.peers[1] = open(Startup::Create, 0);
    net.drop_track(0, 7);
    for _ in 0..8 {
        net.step(&[0, 1, 2], &|_, _, msg| {
            !matches!(
                msg,
                Draft::Authority(Authority {
                    action: Action::Accepted,
                    ..
                })
            )
        });
    }
    // Voters 0,1,2 accepted the edit. Nobody received a certificate.
    assert_eq!(net.peers[0].epoch(), 1);
    net.queue.clear();
    drop(std::mem::take(&mut net.peers[1]));
    net.peers[1] = open(Startup::Resume, net.now);
    assert_eq!(net.peers[1].epoch(), 1);
    let live = [1, 3, 4, 5, 6];
    net.run(&live, 2500);
    for i in live {
        let p = &net.peers[i];
        assert_eq!(p.present_mask(), 0x7f);
        assert_eq!(p.epoch(), 2);
        assert_eq!(p.leader(), Some(Uid(1)));
        assert_eq!(p.summary()["revision"], 3);
    }
    drop(std::mem::take(&mut net.peers[1]));
    net.peers[1] = open(Startup::Resume, net.now);
    assert!(!net.peers[1].is_leader());
    assert_eq!(net.peers[1].present_mask(), 0x7f);
    net.run(&live, 500);
    assert!(net.peers[1].is_leader());
    assert_eq!(net.peers[1].summary()["revision"], 3);
    drop(net);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
mod replacement {
    use super::*;
    use ar_net::session::Startup;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use cot_draft::authority::MarkerPoint;
    fn point(x: i32) -> MarkerPoint {
        MarkerPoint {
            frame: 42,
            xyz_mm: [x, -300, 1000],
            style: 16,
        }
    }
    struct Fleet {
        cap: Option<usize>,
        net: Net,
        root: PathBuf,
        initial: Vec<Uid>,
        cells: u8,
    }
    impl Drop for Fleet {
        fn drop(&mut self) {
            self.net.peers.clear();
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }
    impl Fleet {
        fn open(&self, i: usize, mode: Startup) -> Session {
            if let Some(marker_cap) = self.cap {
                return Session::shared_objects(
                    SessionConfig {
                        marker_cap,
                        ..config(i)
                    },
                    0,
                    &self.initial,
                    self.net.now,
                    self.root.join(i.to_string()),
                    mode,
                    self.cells,
                )
                .unwrap();
            }
            Session::rotating_succession(
                config(i),
                0,
                &self.initial,
                self.net.now,
                self.root.join(i.to_string()),
                mode,
                self.cells,
            )
            .unwrap()
        }
        fn new(n: usize) -> Self {
            Self::with_cap(n, None)
        }
        fn with_cap(n: usize, cap: Option<usize>) -> Self {
            static ID: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "ar-change-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&root).unwrap();
            let mut f = Self {
                cap,
                net: Net::new(n),
                root,
                initial: (0..n as u32).map(Uid).collect(),
                cells: (n / 8) as u8,
            };
            for i in 0..n {
                f.net.peers[i] = f.open(i, Startup::Create);
            }
            f
        }
        fn reboot(&mut self, i: usize) {
            drop(std::mem::take(&mut self.net.peers[i]));
            self.net.peers[i] = self.open(i, Startup::Resume);
        }
        fn check(&self, ids: &[usize], mask: u64, rev: u64) {
            for &i in ids {
                let p = &self.net.peers[i];
                assert_eq!(
                    p.voter_mask(),
                    Some(mask),
                    "peer {i} at {} ms",
                    self.net.now / MS
                );
                assert_eq!(p.summary()["revision"], rev, "peer {i}");
                assert_eq!(p.index(), Some(i as i32));
                assert_eq!(p.epoch(), 1);
                assert!(p.storage_error().is_none());
            }
        }
    }

    #[test]
    fn old_minority_of_two_cannot_promote_the_other_fifty_nine() {
        let mut f = Fleet::new(64);
        let ids: Vec<_> = (0..64).collect();
        f.net.run(&ids, 1100);
        f.net.close(0);
        // Put the incumbent on the 61-peer side with just voter 1.
        let minority = |i| !(2..=4).contains(&i);
        for _ in 0..300 {
            f.net.step(&ids, &|i, j, _| minority(i) == minority(j));
        }
        let large: Vec<_> = ids.iter().copied().filter(|i| minority(*i)).collect();
        f.check(&large, 31, 1);
        let small = &[2, 3, 4];
        f.check(small, 31, 2);
        assert!(f.net.peers[2].is_leader());
        f.net.run(&ids, 1500);
        f.check(&ids, 31, 2);
        assert!(f.net.peers.iter().all(|p| p.leader() == Some(Uid(2))));
    }

    #[test]
    fn three_lost_at_once_stall_even_when_all_alternates_are_present() {
        let mut f = Fleet::new(8);
        let ids = [0, 1, 5, 6, 7];
        f.net.run(&ids, 2500);
        f.net.close(0);
        f.net.run(&ids, 1500);
        f.check(&ids, 31, 1);
        f.net.run(&[0, 1, 2, 5, 6, 7], 1200);
        assert_eq!(f.net.peers[0].state, State::Closed);
    }

    #[test]
    fn two_replacements_survive_stale_packets_cold_boot_and_third_loss() {
        let mut f = Fleet::new(8);
        let all = [0, 1, 2, 3, 4, 5, 6, 7];
        let first = [0, 1, 2, 3, 5, 6, 7];
        let second = [0, 1, 2, 5, 6, 7];
        f.net.run(&all, 1200);
        f.net.run(&first, 350);
        let mut stale = Vec::new();
        for _ in 0..50 {
            f.net.step(&first, &|_, _, _| true);
            stale.extend(f.net.queue.iter().map(|(_, m)| m.wire.clone()));
        }
        assert!(stale.iter().any(|w| matches!(
            cot_draft::decode(w),
            Ok(Draft::Authority(Authority {
                action: Action::Commit { .. },
                ..
            }))
        )));
        f.check(&first, 47, 2);
        f.net.run(&second, 1400);
        f.check(&second, 103, 3);
        f.net.queue.clear();
        for i in all {
            f.reboot(i);
        }
        f.net.run(&all, 600);
        f.check(&all, 103, 3);
        for w in stale {
            for p in &mut f.net.peers {
                p.on_draft(cot_draft::decode(&w).unwrap(), &w, f.net.now, &mut vec![]);
            }
        }
        // Retired 3 and 4 must not rescue an incumbent with only two current votes.
        let retired = [0, 1, 3, 4, 7];
        f.net.close(0);
        f.net.run(&retired, 900);
        f.check(&retired, 103, 3);
        // Voters 0,5,6 are sufficient even with original seats 2,3,4 offline.
        let live = [0, 1, 5, 6, 7];
        f.net.run(&live, 1400);
        assert!(live.iter().all(|&i| f.net.peers[i].state == State::Closed));
    }

    #[test]
    fn whole_cell_outage_and_brief_silence_do_not_move_seats() {
        let mut f = Fleet::new(64);
        let all: Vec<_> = (0..64).collect();
        let cut: Vec<_> = (0..64).filter(|i| i % 8 != 4).collect();
        f.net.run(&all, 1200);
        f.net.run(&cut, 2000);
        f.check(&cut, 31, 1);
        f.net.run(&all, 500);
        let mut ids = all.clone();
        ids.remove(4);
        f.net.run(&ids, 390);
        f.net.run(&all, 900);
        f.check(&all, 31, 1);
        ids.retain(|i| *i != 12);
        f.net.run(&ids, 1300);
        f.check(&ids, 15 | (1 << 20), 2);
    }

    #[test]
    fn writer_crash_during_staging_or_after_acceptance_recovers_one_history() {
        for hidden in [false, true] {
            let mut f = Fleet::new(8);
            let first = [0, 1, 2, 3, 5, 6, 7];
            for _ in 0..130 {
                f.net.step(&first, &|_, _, m| {
                    !matches!(
                        m,
                        Draft::Authority(Authority {
                            action: Action::Accepted,
                            ..
                        })
                    ) && (hidden
                        || !matches!(
                            m,
                            Draft::Authority(Authority {
                                action: Action::Installed,
                                ..
                            })
                        ))
                });
            }
            f.check(&first, 31, 1);
            f.net.queue.clear();
            // Remove the coordinator and reboot the remaining voters and alternate.
            let remaining = [1, 2, 3, 5, 6, 7];
            for i in remaining {
                f.reboot(i);
            }
            f.net.run(&remaining, 3000);
            for i in remaining {
                let p = &f.net.peers[i];
                assert_eq!(p.leader(), Some(Uid(1)));
                assert_eq!(p.summary()["revision"], 4);
                assert_eq!(p.voter_mask(), Some(110));
            }
            f.reboot(0);
            f.net.run(&first, 900);
            f.check(&first, 110, 4);
            assert!(!f.net.peers[0].is_leader());
        }
    }

    #[test]
    fn unreachable_first_alternate_does_not_starve_the_next_one() {
        let mut f = Fleet::new(8);
        let ids = [0, 1, 2, 3, 5, 6, 7];
        // Peer 5's presence arrives, but all its installation replies are lost.
        for _ in 0..360 {
            f.net.step(&ids, &|sender, _, m| {
                !(sender == 5
                    && matches!(
                        m,
                        Draft::Authority(Authority {
                            action: Action::Installed,
                            ..
                        })
                    ))
            });
        }
        f.check(&ids, 79, 2);
        f.reboot(5);
        assert_eq!(f.net.peers[5].voter_mask(), Some(79));
    }

    #[test]
    fn delayed_presence_cannot_displace_a_voter_sending_current_summaries() {
        let mut f = Fleet::new(8);
        let ids = [0, 1, 2, 3, 4, 5, 6, 7];
        for _ in 0..300 {
            f.net.peers[0].on_summary_at(4, 1, f.net.now);
            f.net.step(&ids, &|i, _, m| {
                !(i == 4
                    && matches!(
                        m,
                        Draft::Authority(Authority {
                            action: Action::Present,
                            ..
                        })
                    ))
            });
        }
        f.check(&ids, 31, 1);
    }

    fn packet(net: &Net, filter: impl Fn(&Action) -> bool) -> Option<Vec<u8>> {
        net.queue
            .iter()
            .find_map(|(_, msg)| match cot_draft::decode(&msg.wire).unwrap() {
                Draft::Authority(m) if filter(&m.action) => Some(msg.wire.to_vec()),
                _ => None,
            })
    }

    #[test]
    fn final_slot_during_install_and_offline_delete() {
        let mut f = Fleet::with_cap(64, Some(50));
        let all = (0..64).collect::<Vec<_>>();
        let active = all.iter().copied().filter(|i| *i != 4).collect::<Vec<_>>();
        f.net.run(&all, 1100);
        for k in 1..50 {
            let id = f.net.peers[0].request_marker(point(k)).unwrap();
            f.net.run(&all, 100);
            assert_eq!(
                f.net.peers[63].shared_snapshot().unwrap()[&id].point,
                Some(point(k))
            );
        }
        for _ in 0..120 {
            if packet(&f.net, |a| matches!(a, Action::Install(_))).is_some() {
                break;
            }
            f.net.run(&active, 10);
        }
        assert!(packet(&f.net, |a| matches!(a, Action::Install(_))).is_some());
        let a = f.net.peers[61].request_marker(point(61)).unwrap();
        let b = f.net.peers[62].request_marker(point(62)).unwrap();
        let mut stale = None;
        for _ in 0..150 {
            if let Some(frame) = packet(
                &f.net,
                |a| matches!(a,Action::Commit{value,..} if value.edit.is_some()),
            ) {
                stale = Some(frame);
            }
            f.net.run(&active, 10);
            assert!(f.net.peers.iter().all(|p| p.retained_count() <= 50));
        }
        f.check(&active, 4111, 52);
        let map = f.net.peers[0].shared_snapshot().unwrap();
        assert_eq!(map.len(), 50);
        assert_ne!(map.contains_key(&a), map.contains_key(&b));
        let (id, loser) = if map.contains_key(&a) {
            (a, 62)
        } else {
            (b, 61)
        };
        assert_eq!(map[&id].point, Some(point(id.owner)));
        assert_eq!(f.net.peers[loser].summary()["markers_refused"], 1);
        assert!(f.net.peers.iter().all(|p| p.pending_marker().is_none()));
        let online = active
            .iter()
            .copied()
            .filter(|i| *i != 63)
            .collect::<Vec<_>>();
        for i in [6, 7] {
            f.net.peers[i].request_tombstone(id).unwrap();
        }
        f.net.run(&online, 500);
        f.check(&online, 4111, 53);
        assert_eq!(f.net.peers[63].live_markers().len(), 50);
        for &i in &all {
            f.reboot(i);
            assert!(f.net.peers[i].shared_snapshot().is_none());
        }
        f.net.run(&all, 3500);
        f.check(&all, 4111, 53);
        let wire = stale.unwrap();
        let expected = f.net.peers[0].shared_snapshot().unwrap().clone();
        assert_eq!(expected[&id].point, None);
        for p in &mut f.net.peers {
            p.on_draft(
                cot_draft::decode(&wire).unwrap(),
                &wire,
                f.net.now,
                &mut vec![],
            );
            assert_eq!(p.shared_snapshot(), Some(&expected));
            assert_eq!(p.live_markers().len(), 49);
            assert_eq!(p.request_marker(point(70)), Err(Refusal::MarkerCap));
            assert!(p.pending_marker().is_none());
        }
    }

    #[test]
    fn restart_hides_live_record_until_fresh_response() {
        let mut f = Fleet::with_cap(8, Some(2));
        let all = [0, 1, 2, 3, 4, 5, 6, 7];
        let id = f.net.peers[7].request_marker(point(7)).unwrap();
        f.reboot(7);
        assert_eq!(f.net.peers[7].pending_marker().unwrap().item, id);
        f.net.run(&all, 1500);
        f.reboot(7);
        let mut delayed = vec![];
        for _ in 0..60 {
            if let Some(w) = packet(&f.net, |a| {
                matches!(a, Action::Current(..) | Action::Heartbeat(_))
            }) {
                delayed.push(w)
            }
            f.net.run(&all, 10);
        }
        assert!(delayed.iter().any(|w| matches!(
            cot_draft::decode(w),
            Ok(Draft::Authority(Authority {
                action: Action::Current(..),
                ..
            }))
        )));
        assert!(delayed.len() >= 2);
        assert_eq!(f.net.peers[7].live_markers(), vec![id]);
        f.net.peers[1].request_tombstone(id).unwrap();
        f.net.run(&all[..7], 400);
        f.reboot(7);
        let p = &mut f.net.peers[7];
        for w in delayed {
            p.on_draft(cot_draft::decode(&w).unwrap(), &w, f.net.now, &mut vec![]);
        }
        assert!(p.shared_snapshot().is_none() && p.live_markers().is_empty());
        f.net.run(&all, 1500);
        assert_eq!(f.net.peers[7].shared_snapshot().unwrap()[&id].point, None);
        let next = f.net.peers[7].request_marker(point(9)).unwrap();
        assert_eq!(next.sequence, id.sequence + 1);
        f.net.run(&all, 500);
        f.check(&all, 31, 4);
        for p in f.net.peers.iter() {
            assert_eq!(p.live_markers(), vec![next]);
        }
    }

    #[test]
    fn accepted_point_survives_writer_loss_before_commit() {
        recover_accepted_edit(false);
    }

    #[test]
    fn accepted_tombstone_survives_writer_loss_before_commit() {
        recover_accepted_edit(true);
    }

    fn recover_accepted_edit(deleting: bool) {
        let mut f = Fleet::with_cap(8, Some(1));
        let all = [0, 1, 2, 3, 4, 5, 6, 7];
        f.net.run(&all, 1000);
        let id = f.net.peers[0].request_marker(point(99)).unwrap();
        if deleting {
            f.net.run(&all, 500);
            f.net.peers[0].request_tombstone(id).unwrap();
        }
        let mut accepts = std::collections::BTreeSet::new();
        for _ in 0..12 {
            for (i, m) in &f.net.queue {
                if matches!(
                    cot_draft::decode(&m.wire),
                    Ok(Draft::Authority(Authority {
                        action: Action::Accepted,
                        ..
                    }))
                ) {
                    accepts.insert(*i);
                }
            }
            f.net.step(&all, &|_, _, d| {
                !matches!(
                    d,
                    Draft::Authority(Authority {
                        action: Action::Accepted,
                        ..
                    })
                )
            });
        }
        assert!(accepts.len() >= 3);
        assert!(f
            .net
            .peers
            .iter()
            .all(|p| p.live_markers().len() == usize::from(deleting)));
        f.net.queue.clear();
        for i in 1..8 {
            f.reboot(i);
        }
        f.net.run(&all[1..], 4500);
        assert!(f.net.peers[1..].iter().any(Session::is_leader));
        for p in &f.net.peers[1..] {
            assert_eq!(
                p.shared_snapshot().unwrap()[&id].point,
                (!deleting).then_some(point(99))
            );
        }
        f.reboot(0);
        f.net.run(&all, 2000);
        for p in &f.net.peers {
            assert_eq!(
                p.shared_snapshot().unwrap()[&id].point,
                (!deleting).then_some(point(99))
            );
            assert!(p.pending_marker().is_none());
        }
    }

    #[test]
    fn two_voters_cannot_grant_even_after_requester_restart() {
        let mut f = Fleet::with_cap(8, Some(1));
        let ids = [0, 1, 5, 6, 7];
        let id = f.net.peers[7].request_marker(point(100)).unwrap();
        f.net.run(&ids, 1500);
        f.reboot(7);
        f.net.run(&ids, 1500);
        assert!(f.net.peers.iter().all(|p| p.retained_count() == 0));
        assert_eq!(f.net.peers[7].pending_marker().unwrap().item, id);
        f.net.run(&[0, 1, 2, 3, 4, 5, 6, 7], 3000);
        for p in &f.net.peers {
            assert_eq!(p.live_markers(), vec![id]);
        }
    }
}
