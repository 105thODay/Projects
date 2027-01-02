use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(std::env::temp_dir().join(format!(
            "ar-voter-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn open(&self, id: u32, start: Startup) -> io::Result<Session> {
        Session::durable_succession(config(id), 0, &roster(), 0, &self.0, start)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn config(id: u32) -> SessionConfig {
    SessionConfig {
        uid: format!("{id:08x}"),
        session: 54321,
        capacity: 64,
        marker_cap: 50,
        leader: id == 0,
        ..Default::default()
    }
}
fn roster() -> Vec<Uid> {
    (0..8).map(Uid).collect()
}
fn closed() -> Decision {
    Decision {
        edit: None,
        seats: 31,
        term: 64,
        epoch: 1,
        roster: (0..8).collect(),
        closed: true,
        departed: 0,
    }
}
fn input(peer: &mut Session, sender: u32, b: u64, action: Action) -> Vec<Action> {
    let mut out = vec![];
    let msg = Draft::Authority(Authority {
        marker_limit: peer.object_limit(),
        cells: peer.rotation_cells(),
        session: 54321,
        sender,
        revision: 2,
        ballot: b,
        action,
        time_us: 0,
    });
    let wire = cot_draft::encode(&msg);
    peer.on_draft(cot_draft::decode(&wire).unwrap(), &wire, 0, &mut out);
    out.into_iter()
        .map(|frame| match cot_draft::decode(&frame.wire).unwrap() {
            Draft::Authority(m) => m.action,
            _ => panic!("unexpected output"),
        })
        .collect()
}

#[test]
fn no_reply_at_any_failed_write_boundary() {
    for point in [
        Boundary::Write,
        Boundary::FileSync,
        Boundary::Rename,
        Boundary::DirectorySync,
        Boundary::Reply,
    ] {
        for action in [Action::Prepare, Action::Accept(closed())] {
            let dir = Temp::new();
            let mut p = dir.open(1, Startup::Create).unwrap();
            p.store.as_mut().unwrap().fail = Some(point);
            assert!(input(&mut p, 0, 128, action.clone()).is_empty());
            assert!(p.storage_error().is_some());
            assert!(input(&mut p, 0, 128, action.clone()).is_empty());
            drop(p);
            let mut p = dir.open(1, Startup::Resume).unwrap();
            let published = matches!(point, Boundary::DirectorySync | Boundary::Reply);
            let prior = if published && matches!(action, Action::Accept(_)) {
                Some((128, closed()))
            } else {
                None
            };
            assert_eq!(
                p.succession.as_ref().unwrap().promised,
                if published { 128 } else { 0 }
            );
            assert_eq!(
                input(&mut p, 0, 192, Action::Prepare),
                [Action::Promise(prior)]
            );
        }
    }
}

#[test]
fn promise_and_acceptance_survive_repeated_restarts_and_duplicate_requests() {
    let dir = Temp::new();
    let mut p = dir.open(1, Startup::Create).unwrap();
    assert_eq!(
        input(&mut p, 0, 128, Action::Prepare),
        [Action::Promise(None)]
    );
    drop(p);
    let mut p = dir.open(1, Startup::Resume).unwrap();
    assert!(input(&mut p, 2, 66, Action::Accept(closed())).is_empty());
    for _ in 0..3 {
        assert_eq!(
            input(&mut p, 0, 128, Action::Accept(closed())),
            [Action::Accepted]
        );
    }
    assert_eq!(p.authority_writes(), 1);
    drop(p);
    let mut p = dir.open(1, Startup::Resume).unwrap();
    let other = Decision {
        closed: false,
        epoch: 2,
        departed: 1 << 7,
        ..closed()
    };
    assert!(input(&mut p, 0, 128, Action::Accept(other)).is_empty());
    assert_eq!(
        input(&mut p, 2, 194, Action::Prepare),
        [Action::Promise(Some((128, closed())))]
    );
    drop(p);
    let mut p = dir.open(1, Startup::Resume).unwrap();
    assert_eq!(
        input(&mut p, 3, 259, Action::Prepare),
        [Action::Promise(Some((128, closed())))]
    );
}

#[test]
fn storage_failure_cannot_announce_commit_or_consume_local_vote() {
    let dir = Temp::new();
    let mut p = dir.open(0, Startup::Create).unwrap();
    p.close_session(0, &mut vec![]).unwrap();
    input(&mut p, 1, 128, Action::Promise(None));
    input(&mut p, 2, 128, Action::Promise(None));
    input(&mut p, 1, 128, Action::Accepted);
    p.store.as_mut().unwrap().fail = Some(Boundary::Rename);
    assert!(input(&mut p, 2, 128, Action::Accepted).is_empty());
    assert!(p.storage_error().is_some());
    assert!(!p.is_leader());
    assert!(p.ready());
    assert_eq!(p.writer_term(), Some(64));
    assert_eq!(p.revision, 1);
    drop(p);
    let mut p = dir.open(0, Startup::Resume).unwrap();
    assert_eq!(
        p.succession.as_ref().unwrap().accepted,
        Some((128, closed()))
    );
    p.store.as_mut().unwrap().fail = Some(Boundary::FileSync);
    let mut out = vec![];
    p.tick(0, &mut out);
    assert!(p.storage_error().is_some());
    assert!(out.iter().all(|f| matches!(
        cot_draft::decode(&f.wire),
        Ok(Draft::Authority(Authority {
            action: Action::Sync,
            ..
        }))
    )));
}

#[test]
fn missing_corrupt_locked_and_wrong_identity_stores_are_refused() {
    let dir = Temp::new();
    assert!(dir.open(1, Startup::Resume).is_err());
    let p = dir.open(1, Startup::Create).unwrap();
    assert!(dir.open(1, Startup::Resume).is_err());
    assert!(dir.open(1, Startup::Create).is_err());
    drop(p);
    assert!(dir.open(2, Startup::Resume).is_err());
    let mut wrong = config(1);
    wrong.session += 1;
    assert!(Session::durable_succession(wrong, 0, &roster(), 0, &dir.0, Startup::Resume).is_err());
    let mut wrong = roster();
    wrong.swap(2, 3);
    assert!(Session::durable_succession(config(1), 0, &wrong, 0, &dir.0, Startup::Resume).is_err());
    let file = dir.0.join("state");
    let mut data = fs::read(&file).unwrap();
    fs::write(dir.0.join("pending"), &data).unwrap();
    fs::write(&file, &data[..data.len() / 2]).unwrap();
    assert!(dir.open(1, Startup::Resume).is_err());
    data[15] ^= 1;
    fs::write(&file, data).unwrap();
    assert!(dir.open(1, Startup::Resume).is_err());
    fs::remove_file(file).unwrap();
    assert!(dir.open(1, Startup::Resume).is_err());
    assert!(dir.open(1, Startup::Create).is_err());
}

#[test]
fn departed_and_closed_peers_never_restart_ready() {
    let dir = Temp::new();
    let mut p = dir.open(1, Startup::Create).unwrap();
    p.leave_session().unwrap();
    drop(p);
    assert_eq!(dir.open(1, Startup::Resume).unwrap().state, State::Left);
    let dir = Temp::new();
    let mut p = dir.open(1, Startup::Create).unwrap();
    input(
        &mut p,
        0,
        128,
        Action::Commit {
            voters: 7,
            value: closed(),
        },
    );
    drop(p);
    let mut p = dir.open(1, Startup::Resume).unwrap();
    assert_eq!(p.state, State::Closed);
    assert!(!p.ready());
    let mut frames = vec![];
    p.tick(2_000_000_000, &mut frames);
    assert!(frames.is_empty());
    // A stale proposer can still learn the terminal revision.
    assert_eq!(
        input(&mut p, 0, 192, Action::Prepare),
        [Action::Commit {
            voters: 7,
            value: closed()
        }]
    );
}

#[test]
fn recovered_writer_needs_three_fresh_promises_and_never_reuses_serials() {
    let dir = Temp::new();
    let mut p = dir.open(0, Startup::Create).unwrap();
    p.tick(0, &mut vec![]);
    let start = p.reserve_state_sequences(500).unwrap();
    p.close_session(1, &mut vec![]).unwrap();
    drop(p);
    let mut p = dir.open(0, Startup::Resume).unwrap();
    assert!(p.reserve_state_sequences(500).unwrap() > start + 1000);
    assert!(!p.is_leader());
    let mut out = vec![];
    p.tick(0, &mut out);
    let b = p.succession.as_ref().unwrap().highest;
    assert!(b > 128);
    assert!(out.iter().all(|f| !matches!(
        cot_draft::decode(&f.wire),
        Ok(Draft::Authority(Authority {
            action: Action::Heartbeat(_),
            ..
        }))
    )));
    for _ in 0..4 {
        input(&mut p, 1, 128, Action::Promise(None));
        input(&mut p, 1, b, Action::Promise(None));
    }
    assert!(!p.is_leader());
    input(&mut p, 2, b, Action::Promise(None));
    assert!(p.is_leader());
    out.clear();
    p.tick(1, &mut out);
    assert!(
        matches!(cot_draft::decode(&out[0].wire),Ok(Draft::Authority(Authority{action:Action::Heartbeat(n),..})) if n>BLOCK)
    );
}

#[test]
fn recovering_writer_finishes_hidden_close_before_serving() {
    let dir = Temp::new();
    let mut p = dir.open(0, Startup::Create).unwrap();
    p.close_session(0, &mut vec![]).unwrap();
    input(&mut p, 1, 128, Action::Promise(None));
    assert_eq!(
        input(&mut p, 2, 128, Action::Promise(None)),
        [Action::Accept(closed())]
    );
    drop(p);
    let mut p = dir.open(0, Startup::Resume).unwrap();
    p.tick(0, &mut vec![]);
    input(&mut p, 1, 192, Action::Promise(None));
    assert_eq!(
        input(&mut p, 2, 192, Action::Promise(None)),
        [Action::Accept(closed())]
    );
    assert!(!p.is_leader());
    input(&mut p, 1, 192, Action::Accepted);
    assert_eq!(
        input(&mut p, 2, 192, Action::Accepted),
        [Action::Commit {
            voters: 7,
            value: closed()
        }]
    );
    assert_eq!(p.state, State::Closed);
    assert!(!p.is_leader());
}

#[test]
fn nonvoter_never_reissues_a_precrash_ballot() {
    let dir = Temp::new();
    let mut prior = 64;
    for mode in [Startup::Create, Startup::Resume, Startup::Resume] {
        let mut p = dir.open(5, mode).unwrap();
        let mut out = vec![];
        p.tick(2_000_000_000, &mut out);
        let b = p
            .succession
            .as_ref()
            .unwrap()
            .round
            .as_ref()
            .unwrap()
            .ballot;
        assert!(b > prior);
        assert_eq!(owner(b), 5);
        prior = b;
    }
}

#[test]
fn reopened_peer_cannot_claim_marker_readiness_or_vote_after_its_removal() {
    let dir = Temp::new();
    drop(dir.open(1, Startup::Create).unwrap());
    let mut p = dir.open(1, Startup::Resume).unwrap();
    assert!(p.ready());
    assert_eq!(p.may_place(), Err(Refusal::NotReady));
    let decision = Decision {
        closed: false,
        epoch: 2,
        departed: 2,
        ..closed()
    };
    input(
        &mut p,
        0,
        128,
        Action::Commit {
            voters: 0b11101,
            value: decision,
        },
    );
    assert!(!p.ready());
    drop(p);
    let mut p = dir.open(1, Startup::Resume).unwrap();
    assert_eq!(p.state, State::Left);
    assert_eq!(p.present_mask(), 0xfd);
    p.request_join(0).unwrap();
    drop(p);
    assert_eq!(dir.open(1, Startup::Resume).unwrap().state, State::Left);
}

#[test]
fn replayed_election_cannot_activate_a_stale_writer() {
    let dir = Temp::new();
    drop(dir.open(1, Startup::Create).unwrap());
    let mut p = dir.open(1, Startup::Resume).unwrap();
    let decision = Decision {
        seats: 31,
        term: 129,
        closed: false,
        ..closed()
    };
    input(
        &mut p,
        2,
        194,
        Action::Commit {
            voters: 0b11100,
            value: decision,
        },
    );
    assert_eq!(p.leader(), Some(Uid(1)));
    assert!(!p.is_leader());
    let mut out = vec![];
    p.tick(10_000_000, &mut out);
    assert!(out.iter().any(|m| matches!(
        cot_draft::decode(&m.wire),
        Ok(Draft::Authority(Authority {
            action: Action::Prepare,
            revision: 3,
            ..
        }))
    )));
    assert!(!p.is_leader());
}

#[test]
fn staged_replacement_syncs_before_reply_but_cannot_vote_until_commit() {
    let d = Decision {
        seats: 47,
        closed: false,
        ..closed()
    };
    for point in [
        Boundary::Write,
        Boundary::FileSync,
        Boundary::Rename,
        Boundary::DirectorySync,
        Boundary::Reply,
    ] {
        let dir = Temp::new();
        let open = |start, cells| {
            Session::rotating_succession(config(5), 0, &roster(), 0, &dir.0, start, cells)
        };
        let mut p = open(Startup::Create, 1).unwrap();
        p.store.as_mut().unwrap().fail = Some(point);
        assert!(input(&mut p, 0, 128, Action::Install(d.clone())).is_empty());
        assert!(p.storage_error().is_some());
        drop(p);
        assert!(open(Startup::Resume, 2).is_err());
        assert!(dir.open(5, Startup::Resume).is_err());
        let mut p = open(Startup::Resume, 1).unwrap();
        assert_eq!(p.voter_mask(), Some(31));
        assert!(input(&mut p, 0, 192, Action::Prepare).is_empty());
        assert_eq!(
            input(&mut p, 0, 128, Action::Install(d.clone())),
            [Action::Installed]
        );
        assert_eq!(
            input(&mut p, 0, 128, Action::Install(d.clone())),
            [Action::Installed]
        );
        assert_eq!(
            p.authority_writes(),
            u64::from(!matches!(point, Boundary::DirectorySync | Boundary::Reply))
        );
        assert!(input(&mut p, 0, 128, Action::Accept(d.clone())).is_empty());
        input(
            &mut p,
            0,
            128,
            Action::Commit {
                voters: 39,
                value: d.clone(),
            },
        );
        drop(p);
        let mut p = open(Startup::Resume, 1).unwrap();
        assert_eq!(p.voter_mask(), Some(47));
        let mut frames = vec![];
        p.on_authority(
            Authority {
                marker_limit: 0,
                session: 54321,
                sender: 0,
                revision: 3,
                ballot: 192,
                cells: 1,
                action: Action::Prepare,
                time_us: 0,
            },
            0,
            &mut frames,
        );
        assert_eq!(frames.len(), 1);
        assert_eq!(p.authority_writes(), 1);
    }
}

#[test]
fn seat_change_requires_three_old_votes_and_the_exact_alternate() {
    let dir = Temp::new();
    let mut p =
        Session::rotating_succession(config(2), 0, &roster(), 0, &dir.0, Startup::Create, 2)
            .unwrap();
    // Replace index 4 with 6. Both are in cell 0.
    let d = Decision {
        seats: 79,
        closed: false,
        ..closed()
    };
    for (voters, value) in [
        (7, d.clone()),   // no alternate
        (67, d.clone()),  // only two current voters
        (103, d.clone()), // extraneous index 5
        (
            39,
            Decision {
                seats: 47,
                ..d.clone()
            },
        ), // cross-cell
        (
            103,
            Decision {
                seats: 103,
                ..d.clone()
            },
        ), // two swaps
        (
            71,
            Decision {
                term: 129,
                ..d.clone()
            },
        ),
        (
            71,
            Decision {
                closed: true,
                ..d.clone()
            },
        ),
        (
            71,
            Decision {
                epoch: 2,
                departed: 8,
                ..d.clone()
            },
        ),
    ] {
        input(&mut p, 0, 192, Action::Commit { voters, value });
        assert_eq!(p.revision, 1);
    }
    input(
        &mut p,
        0,
        192,
        Action::Commit {
            voters: 71,
            value: d,
        },
    );
    assert_eq!(p.voter_mask(), Some(79));
    assert_eq!(p.revision, 2);
}

#[test]
fn incoming_voter_cannot_supply_third_old_vote_or_forge_install_for_another() {
    let dir = Temp::new();
    let mut p =
        Session::rotating_succession(config(0), 0, &roster(), 0, &dir.0, Startup::Create, 1)
            .unwrap();
    let d = Decision {
        seats: 47,
        closed: false,
        ..closed()
    };
    p.propose(d.clone(), 0, &mut vec![]).unwrap();
    input(&mut p, 1, 128, Action::Promise(None));
    assert!(input(&mut p, 5, 128, Action::Promise(None)).is_empty());
    assert_eq!(
        input(&mut p, 2, 128, Action::Promise(None)),
        [Action::Install(d.clone())]
    );
    assert!(input(&mut p, 6, 128, Action::Installed).is_empty());
    assert!(input(&mut p, 5, 64, Action::Installed).is_empty());
    assert_eq!(
        input(&mut p, 5, 128, Action::Installed),
        [Action::Accept(d.clone())]
    );
    input(&mut p, 1, 128, Action::Accepted);
    assert!(input(&mut p, 5, 128, Action::Accepted).is_empty());
    assert_eq!(p.voter_mask(), Some(31));
    assert_eq!(
        input(&mut p, 2, 128, Action::Accepted),
        [Action::Commit {
            voters: 39,
            value: d
        }]
    );
    assert_eq!(p.voter_mask(), Some(47));
    assert!(!p.is_leader());
}

#[test]
fn object_intent_and_learned_record_survive_only_published_writes() {
    use cot_draft::authority::{MarkerEdit, MarkerPoint};
    let point = MarkerPoint {
        frame: 1,
        xyz_mm: [10, 20, -30],
        style: 2,
    };
    let op = MarkerEdit {
        actor: 0,
        item: ItemId {
            owner: 0,
            sequence: 1,
        },
        point: Some(point),
    };
    for boundary in [
        Boundary::Write,
        Boundary::FileSync,
        Boundary::Rename,
        Boundary::DirectorySync,
        Boundary::Reply,
    ] {
        let published = matches!(boundary, Boundary::DirectorySync | Boundary::Reply);
        for local in [false, true] {
            let dir = Temp::new();
            let id = if local { 0 } else { 1 };
            let open = |mode| {
                Session::shared_objects(config(id), 0, &roster(), 0, &dir.0, mode, 1).unwrap()
            };
            let mut p = open(Startup::Create);
            p.store.as_mut().unwrap().fail = Some(boundary);
            if local {
                assert!(p.request_marker(point).is_err());
            } else {
                let value = Decision {
                    closed: false,
                    edit: Some(op),
                    ..closed()
                };
                assert!(input(&mut p, 0, 128, Action::Commit { voters: 7, value }).is_empty());
            }
            assert!(p.storage_error().is_some());
            assert!(p.shared_snapshot().is_none());
            assert_eq!(p.retained_count(), 0);
            let mut out = vec![];
            p.tick(100 * MS, &mut out);
            assert!(out.is_empty());
            drop(p);
            let p = open(Startup::Resume);
            assert_eq!(p.pending_marker(), (published && local).then_some(op));
            assert_eq!(
                p.object_records().unwrap().get(&op.item),
                (published && !local).then_some(&op)
            );
            assert!(p.shared_snapshot().is_none());
            drop(p);
            assert!(Session::rotating_succession(
                config(id),
                0,
                &roster(),
                0,
                &dir.0,
                Startup::Resume,
                1
            )
            .is_err());
        }
    }
}
