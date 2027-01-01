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
            term: 130,
            epoch: 1,
            closed: false,
            departed: 0,
            roster: (0..6).collect(),
        };
        let m = Authority {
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
