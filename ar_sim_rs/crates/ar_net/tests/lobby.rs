//! The lobby, the start of a cell session, admission by policy, and the self-close
//! (HICD 4.11 to 4.13). Real sessions exchange encoded frames; each step is 10 ms.
use ar_net::api::{
    AdmissionPolicy, CellMode, Dissolved, Indication, MarkerChange, Profile, Refusal, Uid,
};
use ar_net::api::{ItemId, JoinWait, Outcome, RequestId};
use ar_net::session::{Outgoing, Session, SessionConfig, State};
use cot_draft::authority::Action;
use cot_draft::authority::MarkerPoint;
use cot_draft::Draft;
use std::path::PathBuf;

const MS: u64 = 1_000_000;
const SESSION: u32 = 0x2468;

/// Peer `id` has this identifier. Peer 0 is the party leader.
fn uid(id: usize) -> u32 {
    0xa0 + id as u32
}

fn config(id: usize) -> SessionConfig {
    SessionConfig {
        session: SESSION,
        uid: format!("{:08x}", uid(id)),
        leader: id == 0,
        capacity: 64,
        marker_cap: 50,
        catchup_bps: 24000.0,
        catchup_window_ns: 200 * MS,
        end_us: 1_000_000_000,
    }
}

struct Net {
    peers: Vec<Session>,
    queue: Vec<(usize, Outgoing)>,
    seen: Vec<Vec<Indication>>,
    now: u64,
    /// Where each device keeps its store, when the lobby starts a shared-objects session.
    root: Option<PathBuf>,
    /// (listener, speaker) pairs whose avatar states do not arrive: who hears whom.
    unheard: std::collections::BTreeSet<(usize, usize)>,
}

impl Drop for Net {
    fn drop(&mut self) {
        self.peers.clear();
        if let Some(root) = &self.root {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

impl Net {
    /// A lobby of `members` devices that starts the volatile vote.
    fn lobby(members: usize) -> Self {
        let mut net = Net::gather(members, None);
        net.peers[0].set_cell_mode(CellMode::Volatile);
        net
    }

    /// The same with the default mode, shared objects: every device names its store.
    fn shared(name: &str, members: usize) -> Self {
        let root = std::env::temp_dir().join(format!("ar_net_cell_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        Net::gather(members, Some(root))
    }

    fn store(&self, id: usize) -> Option<PathBuf> {
        self.root
            .as_ref()
            .map(|root| root.join(format!("peer-{id}")))
    }

    /// A lobby of `members` devices, all admitted by the party leader and play-ready.
    fn gather(members: usize, root: Option<PathBuf>) -> Self {
        Net::seating(members, root, 64)
    }

    /// The same, with room for `capacity` members present at once.
    fn seating(members: usize, root: Option<PathBuf>, capacity: u32) -> Self {
        let leader = SessionConfig {
            capacity,
            ..config(0)
        };
        let mut net = Net {
            peers: vec![Session::lobby(leader, 0)],
            queue: Vec::new(),
            seen: vec![Vec::new()],
            now: 0,
            root,
            unheard: Default::default(),
        };
        if let Some(dir) = net.store(0) {
            net.peers[0].cell_storage(dir);
        }
        for _ in 1..members {
            net.add();
        }
        let all: Vec<usize> = (0..members).collect();
        for _ in 0..200 {
            net.step(&all, &|_, _, _| true);
            // The party leader admits whoever asks, as a person would.
            for indication in net.seen[0].clone() {
                if let Indication::JoinRequest { candidate } = indication {
                    let mut out = Vec::new();
                    let _ = net.peers[0].admit_join(candidate, None, net.now, &mut out);
                    net.queue.extend(out.into_iter().map(|frame| (0, frame)));
                }
            }
            net.seen[0].clear();
        }
        assert!(net.peers.iter().all(|p| p.ready() && p.in_lobby()));
        net
    }

    /// A new device that asks to join; returns its number.
    fn add(&mut self) -> usize {
        let id = self.peers.len();
        let mut peer = Session::new(config(id), 0);
        if let Some(dir) = self.store(id) {
            peer.cell_storage(dir);
        }
        peer.request_join(self.now).unwrap();
        self.peers.push(peer);
        self.seen.push(Vec::new());
        id
    }

    /// One 10 ms step among `active`: deliver what is queued where `allow` lets it through,
    /// let every active member hear every other's avatar, and tick.
    fn step(&mut self, active: &[usize], allow: &impl Fn(usize, usize, &Draft) -> bool) {
        let now = self.now;
        for (from, frame) in std::mem::take(&mut self.queue) {
            let draft = cot_draft::decode(&frame.wire).unwrap();
            for &to in active {
                if to != from && active.contains(&from) && allow(from, to, &draft) {
                    let mut out = Vec::new();
                    self.peers[to].on_draft(draft.clone(), &frame.wire, now, &mut out);
                    self.queue.extend(out.into_iter().map(|frame| (to, frame)));
                }
            }
        }
        for &i in active {
            for &j in active {
                let heard = i != j && !self.unheard.contains(&(j, i));
                if let (true, Some(index)) = (heard, self.peers[i].index()) {
                    self.peers[j].heard_member(index, now);
                }
            }
        }
        for &i in active {
            let mut out = Vec::new();
            self.peers[i].tick(now, &mut out);
            // The leader's catch-up lane, sent as fast as it asks.
            while let Some(frame) = self.peers[i].lane_next(now) {
                self.peers[i].lane_sent(now, 8 * frame.wire.len() as u64);
                out.push(frame);
            }
            self.queue.extend(out.into_iter().map(|frame| (i, frame)));
            self.seen[i].extend(self.peers[i].take_indications());
        }
        self.now += 10 * MS;
    }

    fn run(&mut self, active: &[usize], ms: u64) {
        for _ in 0..ms / 10 {
            self.step(active, &|_, _, _| true);
        }
    }

    fn start(&mut self, profile: Profile, policy: AdmissionPolicy) -> Result<(), Refusal> {
        let mut out = Vec::new();
        let result = self.peers[0].start_match(profile, policy, self.now, &mut out);
        self.queue.extend(out.into_iter().map(|frame| (0, frame)));
        result
    }

    /// A seven-member lobby started as a cell session under `policy`, settled for 300 ms.
    fn cell(policy: AdmissionPolicy) -> Self {
        let mut net = Net::lobby(7);
        net.start(Profile::Cell, policy).unwrap();
        net.run(&[0, 1, 2, 3, 4, 5, 6], 300);
        net
    }

    fn all(&self) -> Vec<usize> {
        (0..self.peers.len()).collect()
    }

    fn member(&self, id: usize) -> bool {
        self.peers[id].index().is_some()
    }
}

#[test]
fn a_lobby_locks_markers_and_the_library_seats_the_members_by_hearing() {
    let mut net = Net::lobby(7);
    assert_eq!(net.peers[0].may_place(), Err(Refusal::NotReady));
    assert_eq!(net.peers[3].may_place(), Err(Refusal::NotReady));
    // Only the party leader starts the match.
    let mut out = Vec::new();
    let started = net.peers[2].start_match(Profile::Cell, AdmissionPolicy::Open, 0, &mut out);
    assert_eq!(started, Err(Refusal::NotLeader));
    // Peer 5 hears the most members, then peer 2; the rest report nothing.
    let (five, two) = (net.peers[5].index().unwrap(), net.peers[2].index().unwrap());
    net.peers[0].on_hearing(five, 6);
    net.peers[0].on_hearing(two, 4);
    net.start(Profile::Cell, AdmissionPolicy::Sponsored)
        .unwrap();
    let everyone = net.all();
    net.run(&everyone, 2000);
    // Seats: 5 first, then 2, then the party leader (it heard two reports), then by identifier.
    let seats: Vec<u32> = [5, 2, 0, 1, 3, 4, 6].map(uid).to_vec();
    for (id, peer) in net.peers.iter().enumerate() {
        let seat = seats.iter().position(|seat| *seat == uid(id)).unwrap();
        assert_eq!(peer.index(), Some(seat as i32), "peer {id}");
        assert_eq!(peer.leader(), Some(Uid(uid(5))), "peer {id}");
        assert_eq!(peer.writer_term(), Some(64), "peer {id}: no election");
        assert_eq!(peer.is_leader(), id == 5, "peer {id}");
        assert_eq!(peer.admission_policy(), Some(AdmissionPolicy::Sponsored));
        assert!(!peer.in_lobby() && peer.may_place().is_ok(), "peer {id}");
        let told = |i: &Indication| matches!(i, Indication::LeadershipChanged { leader } if leader.0 == uid(5));
        assert!(net.seen[id].iter().any(told), "peer {id}");
    }
    assert_eq!(
        net.start(Profile::Cell, AdmissionPolicy::Open),
        Err(Refusal::NotLeader)
    );
}

#[test]
fn start_match_refuses_a_wrong_size_and_a_single_group_keeps_its_leader() {
    let mut net = Net::lobby(4);
    // Four cannot fill five voting seats.
    assert_eq!(
        net.start(Profile::Cell, AdmissionPolicy::Sponsored),
        Err(Refusal::Capability)
    );
    net.start(Profile::SingleGroup, AdmissionPolicy::Sponsored)
        .unwrap();
    net.run(&[0, 1, 2, 3], 300);
    for (id, peer) in net.peers.iter().enumerate() {
        assert_eq!(
            peer.writer_term(),
            None,
            "peer {id}: no vote in a single group"
        );
        assert_eq!(peer.leader(), Some(Uid(uid(0))), "peer {id}");
        assert!(!peer.in_lobby() && peer.may_place().is_ok(), "peer {id}");
    }
    assert_eq!(
        net.start(Profile::SingleGroup, AdmissionPolicy::Open),
        Err(Refusal::TooLate)
    );
    // Nine are too many for one group.
    let mut big = Net::lobby(9);
    assert_eq!(
        big.start(Profile::SingleGroup, AdmissionPolicy::Open),
        Err(Refusal::RosterFull)
    );
}

#[test]
fn a_member_that_misses_the_start_record_asks_and_takes_its_seat() {
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Sponsored)
        .unwrap();
    let everyone = net.all();
    // Peer 3 hears no record for the first 100 ms: all three copies would be gone.
    for _ in 0..10 {
        net.step(&everyone, &|_, to, draft| {
            to != 3 || !matches!(draft, Draft::Record(_))
        });
    }
    assert!(net.peers[3].in_lobby() && net.peers[3].writer_term().is_none());
    net.run(&everyone, 3000);
    assert!(!net.peers[3].in_lobby());
    assert_eq!(net.peers[3].writer_term(), Some(64));
    assert_eq!(net.peers[3].index(), net.peers[0].roster_index(uid(3)));
    assert!(net.peers[3].may_place().is_ok());
}

#[test]
fn sponsored_admits_on_a_members_word_and_not_before() {
    let mut net = Net::cell(AdmissionPolicy::Sponsored);
    let newcomer = net.add();
    let everyone = net.all();
    net.run(&everyone, 2500);
    assert!(!net.member(newcomer), "nobody has sponsored it");
    // Every member heard the request, the writer among them.
    let asked = |i: &Indication| matches!(i, Indication::JoinRequest { candidate } if candidate.0 == uid(newcomer));
    assert!((0..7).all(|id| net.seen[id].iter().any(asked)));
    // A member that is not the writer sponsors it.
    let sponsor = (0..7).find(|id| !net.peers[*id].is_leader()).unwrap();
    let mut out = Vec::new();
    let unknown = net.peers[sponsor].sponsor_join(Uid(0xdead), net.now, &mut out);
    assert_eq!(unknown, Err(Refusal::Capability), "that device never asked");
    net.peers[sponsor]
        .sponsor_join(Uid(uid(newcomer)), net.now, &mut out)
        .unwrap();
    net.run(&everyone, 3000);
    assert!(
        net.peers[newcomer].ready(),
        "{:?}",
        net.peers[newcomer].state
    );
    assert_eq!(net.peers[newcomer].index(), Some(7));
    assert_eq!(net.peers[newcomer].writer_term(), Some(64));
    for id in 0..7 {
        assert_eq!(
            net.peers[id].roster_index(uid(newcomer)),
            Some(7),
            "peer {id}"
        );
    }
}

#[test]
fn open_admits_anyone_and_closed_admits_only_a_returning_member() {
    let mut open = Net::cell(AdmissionPolicy::Open);
    let newcomer = open.add();
    let everyone = open.all();
    open.run(&everyone, 3000);
    assert!(open.peers[newcomer].ready());

    let mut closed = Net::cell(AdmissionPolicy::Closed);
    let stranger = closed.add();
    let everyone = closed.all();
    closed.run(&everyone, 3000);
    assert!(!closed.member(stranger));
    let mut out = Vec::new();
    let sponsored = closed.peers[1].sponsor_join(Uid(uid(stranger)), closed.now, &mut out);
    assert_eq!(sponsored, Err(Refusal::Capability), "the policy forbids it");

    // A member that is not the writer leaves; every device hears its track dropped.
    let leaver = (0..7).find(|id| !closed.peers[*id].is_leader()).unwrap();
    let seat = closed.peers[leaver].index().unwrap();
    closed.peers[leaver].leave_session().unwrap();
    for id in (0..7).filter(|id| *id != leaver) {
        let mut out = Vec::new();
        closed.peers[id].on_drop_track(seat, closed.now, &mut out);
        closed
            .queue
            .extend(out.into_iter().map(|frame| (id, frame)));
    }
    closed.run(&everyone, 2000);
    assert_eq!(closed.peers[leaver].state, State::Left);
    let writer = (0..7).find(|id| closed.peers[*id].is_leader()).unwrap();
    assert_eq!(closed.peers[writer].present_mask() & (1 << seat), 0);
    // It asks again and is readmitted at its old seat with nobody's help.
    closed.peers[leaver].request_join(closed.now).unwrap();
    closed.run(&everyone, 3000);
    assert_eq!(closed.peers[leaver].index(), Some(seat));
    assert!(!closed.member(stranger));
}

#[test]
fn a_cell_session_closes_itself_after_sixty_seconds_with_two_transmitting() {
    let mut net = Net::cell(AdmissionPolicy::Sponsored);
    let dissolved = |i: &Indication| matches!(i, Indication::SessionDissolved(_));
    // Three transmitting: it stays open however long.
    net.run(&[0, 1, 2], 70_000);
    assert!((0..3).all(|id| net.peers[id].ready()));
    // Two transmitting for 30 s, then a third returns: the wait starts over.
    net.run(&[0, 1], 30_000);
    let counting = |i: &Indication| matches!(i, Indication::SessionCountdown { .. });
    assert!(net.seen[0].iter().any(counting));
    net.run(&[0, 1, 2], 1_000);
    net.seen[0].clear();
    net.run(&[0, 1], 59_000);
    assert!(net.peers[0].ready() && !net.seen[0].iter().any(dissolved));
    // A member counts as transmitting for a second after it was last heard, so the wait
    // began a second after the third fell silent. Its sixtieth second closes the session
    // on both devices, each by its own count.
    net.run(&[0, 1], 2_500);
    for id in [0, 1] {
        assert_eq!(net.peers[id].state, State::Closed, "peer {id}");
        let lost = Indication::SessionDissolved(Dissolved::Lost);
        assert!(net.seen[id].contains(&lost), "peer {id}");
        let last = Indication::SessionCountdown { seconds_left: 1 };
        assert!(net.seen[id].contains(&last), "peer {id}");
    }
    assert_eq!(net.peers[0].may_place(), Err(Refusal::NotMember));
}

/// A point marker at `x` millimeters.
fn point(x: i32) -> MarkerPoint {
    MarkerPoint {
        frame: 1,
        xyz_mm: [x, 0, 0],
        style: 0,
    }
}

#[test]
fn a_cell_session_starts_with_shared_objects_and_every_marker_is_voted() {
    let mut net = Net::shared("default", 7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    let everyone = net.all();
    net.run(&everyone, 300);
    for (id, peer) in net.peers.iter().enumerate() {
        assert!(peer.ready() && peer.markers_ready(), "peer {id}");
        assert!(
            peer.shared_snapshot().is_some_and(|m| m.is_empty()),
            "peer {id}"
        );
        assert_eq!(peer.summary()["durable"], true, "peer {id}");
        assert!(
            net.seen[id].contains(&Indication::MarkersReady),
            "peer {id}"
        );
        assert!(net.store(id).unwrap().join("start").exists(), "peer {id}");
    }
    // Seven members under a capacity of 64: seven cells, and the first five seats vote.
    assert_eq!(net.peers[0].voter_mask(), Some(0b11111));
    // The unvoted path is closed, and says where to go.
    assert_eq!(net.peers[3].may_place(), Err(Refusal::Capability));
    let said = net.peers[3].take_diagnostics();
    assert!(
        said.iter().any(|d| d.message.contains("request_marker")),
        "{said:?}"
    );
    let marker = net.peers[3].request_marker(point(1500)).unwrap();
    net.run(&everyone, 1000);
    for (id, peer) in net.peers.iter().enumerate() {
        let held = peer.shared_snapshot().unwrap();
        assert_eq!(
            held.get(&marker).and_then(|m| m.point),
            Some(point(1500)),
            "peer {id}"
        );
        let change = MarkerChange::Created;
        assert!(
            net.seen[id].contains(&Indication::MarkerChanged { marker, change }),
            "peer {id}"
        );
    }
    // A newcomer under the open policy makes its own store, joins, and learns the marker.
    let late = net.add();
    let everyone = net.all();
    net.run(&everyone, 3000);
    let peer = &net.peers[late];
    assert_eq!(peer.index(), Some(7));
    assert!(peer.ready() && peer.markers_ready());
    assert_eq!(
        peer.shared_snapshot()
            .unwrap()
            .get(&marker)
            .and_then(|m| m.point),
        Some(point(1500))
    );
    // And it can ask for one of its own.
    let second = net.peers[late].request_marker(point(-200)).unwrap();
    net.run(&everyone, 1000);
    for (id, peer) in net.peers.iter().enumerate() {
        assert!(
            peer.shared_snapshot().unwrap().contains_key(&second),
            "peer {id}"
        );
    }
    // The newcomer restarts. Its store is not resumed; the refusal says what to do, and a
    // new identifier with a new store takes the next seat and learns both markers.
    net.peers[late] = Session::new(config(late), 0);
    let dir = net.store(late).unwrap();
    let error = Session::resume_cell(config(late), 0, net.now, &dir)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("a new SessionConfig::uid") && error.contains("request_join"),
        "{error}"
    );
    let again = net.add();
    let everyone: Vec<usize> = net.all().into_iter().filter(|id| *id != late).collect();
    net.run(&everyone, 3000);
    let peer = &net.peers[again];
    assert_eq!(peer.index(), Some(8));
    assert!(peer.ready() && peer.markers_ready());
    let held = peer.shared_snapshot().unwrap();
    assert!(held.contains_key(&marker) && held.contains_key(&second));
    // The old seat stays on the roster: the index is spent.
    assert_eq!(net.peers[0].roster_index(uid(late)), Some(7));
}

#[test]
fn the_writer_warns_as_the_roster_indices_run_low() {
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    net.run(&[0, 1, 2, 3, 4, 5, 6], 300);
    // Devices come and go until 56 indices are issued: eight remain.
    for _ in 7..56 {
        let id = net.add();
        let active = [0, 1, 2, 3, 4, 5, 6, id];
        // The writer relays the start record to outsiders at most once in five seconds, and
        // a newcomer then replays the history a revision at a time: the wait grows with it.
        let mut waited = 0;
        while !net.member(id) && waited < 30_000 {
            net.run(&active, 100);
            waited += 100;
        }
        assert!(net.member(id), "peer {id}");
        let index = net.peers[id].index().unwrap();
        net.peers[id].leave_session().unwrap();
        for peer in 0..7 {
            let mut out = Vec::new();
            net.peers[peer].on_drop_track(index, net.now, &mut out);
            net.queue.extend(out.into_iter().map(|frame| (peer, frame)));
        }
        net.run(&[0, 1, 2, 3, 4, 5, 6], 1500);
    }
    let said: Vec<_> = (0..7)
        .flat_map(|id| net.peers[id].take_diagnostics())
        .collect();
    let low: Vec<_> = said
        .iter()
        .filter(|d| d.what == "roster_indices_low")
        .collect();
    assert_eq!(low.len(), 1, "{low:?}");
    assert!(
        low[0].message.starts_with("8 of the session's 64"),
        "{low:?}"
    );
    // Every member's application was told at eight left.
    let told = |net: &Net, id: usize, left: u32| {
        net.seen[id].contains(&Indication::RosterIndicesLow { left })
    };
    assert!((0..7).all(|id| told(&net, id, 8)) && !told(&net, 3, 9));
    let seats = net.peers[2].seats();
    assert_eq!(
        (seats.present, seats.issued, seats.indices_left),
        (7, 56, 8)
    );
    assert_eq!((seats.open_to_new, seats.open_to_returning), (8, 49));

    // Eight more devices come and go: the indices are spent with seven members present.
    let mut last = 0;
    for _ in 56..64 {
        last = net.add();
        join_time(&mut net, last);
        assert!(net.member(last));
        let index = net.peers[last].index().unwrap();
        net.peers[last].leave_session().unwrap();
        for peer in 0..7 {
            let mut out = Vec::new();
            net.peers[peer].on_drop_track(index, net.now, &mut out);
            net.queue.extend(out.into_iter().map(|frame| (peer, frame)));
        }
        net.run(&[0, 1, 2, 3, 4, 5, 6], 1500);
    }
    let seats = net.peers[0].seats();
    assert_eq!(
        (seats.present, seats.issued, seats.indices_left),
        (7, 64, 0)
    );
    assert_eq!((seats.open_to_new, seats.open_to_returning), (0, 57));
    assert!((0..7).all(|id| told(&net, id, 0)));
    // No device that arrived after the start ever took a voting seat.
    assert_eq!(net.peers[0].voter_mask().unwrap() >> 7, 0);
    // A device the session has never seen is told why it cannot enter: not that the
    // session is full, which it is not, but that its indices are spent.
    let fresh = net.add();
    let active = [0, 1, 2, 3, 4, 5, 6, fresh];
    net.run(&active, 3000);
    assert!(!net.member(fresh));
    let waits = net.seen[fresh]
        .iter()
        .filter(|i| matches!(i, Indication::JoinWaiting(_)));
    assert_eq!(waits.count(), 1);
    assert_eq!(net.peers[fresh].join_wait(), Some(JoinWait::IndicesSpent));
    // A member that left can still come back to its own index.
    net.peers[last].request_join(net.now).unwrap();
    let back = [0, 1, 2, 3, 4, 5, 6, last];
    net.run(&back, 3000);
    assert!(net.member(last));
    assert_eq!(net.peers[0].seats().present, 8);
}

#[test]
fn a_candidate_that_waits_is_told_why() {
    // A full session: capacity eight, eight present.
    let mut net = Net::seating(7, None, 8);
    net.peers[0].set_cell_mode(CellMode::Volatile);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    net.run(&[0, 1, 2, 3, 4, 5, 6], 300);
    let eighth = net.add();
    join_time(&mut net, eighth);
    assert!(net.member(eighth));
    let ninth = net.add();
    let everyone = net.all();
    net.run(&everyone, 2500);
    assert!(!net.member(ninth));
    assert_eq!(
        net.peers[ninth].join_wait(),
        Some(JoinWait::RosterFull { capacity: 8 })
    );
    let seats = net.peers[0].seats();
    assert_eq!(
        (seats.present, seats.capacity, seats.open_to_new),
        (8, 8, 0)
    );
    assert!(seats.indices_left > 0, "full by capacity, not by indices");
    // A seat frees, and the candidate that kept asking takes it.
    let index = net.peers[eighth].index().unwrap();
    net.peers[eighth].leave_session().unwrap();
    for peer in 0..7 {
        let mut out = Vec::new();
        net.peers[peer].on_drop_track(index, net.now, &mut out);
        net.queue.extend(out.into_iter().map(|frame| (peer, frame)));
    }
    net.run(&everyone, 4000);
    assert!(net.member(ninth));
    assert_eq!(net.peers[ninth].join_wait(), None);

    // The policy's own reasons.
    for (policy, why) in [
        (AdmissionPolicy::Closed, JoinWait::Closed),
        (AdmissionPolicy::Sponsored, JoinWait::NeedsSponsor),
    ] {
        let mut net = Net::lobby(7);
        net.start(Profile::Cell, policy).unwrap();
        net.run(&[0, 1, 2, 3, 4, 5, 6], 300);
        let late = net.add();
        let everyone = net.all();
        net.run(&everyone, 2500);
        assert_eq!(net.peers[late].join_wait(), Some(why), "{policy:?}");
        let told = net.seen[late]
            .iter()
            .filter(|i| matches!(i, Indication::JoinWaiting(_)));
        assert_eq!(told.count(), 1, "told once, not every second");
    }

    // Nobody answers at all: after ten seconds the candidate says so.
    let mut net = Net::lobby(1);
    let alone = net.add();
    net.run(&[alone], 12_000);
    let waited = net.seen[alone].iter().find_map(|i| match i {
        Indication::JoinWaiting(JoinWait::NoAnswer { waited_ms }) => Some(*waited_ms),
        _ => None,
    });
    assert!(
        waited.is_some_and(|ms| (10_000..12_000).contains(&ms)),
        "{waited:?}"
    );
}

#[test]
fn a_device_without_a_store_cannot_start_or_follow_and_says_why() {
    // The party leader named no store: nothing is sent and the lobby stands.
    let mut net = Net::gather(6, None);
    assert_eq!(
        net.start(Profile::Cell, AdmissionPolicy::Sponsored),
        Err(Refusal::Capability)
    );
    let said = net.peers[0].take_diagnostics();
    assert!(
        said.iter().any(|d| d.message.contains("cell_storage")),
        "{said:?}"
    );
    assert!(net.queue.is_empty());
    assert!(net.peers.iter().all(|p| p.ready() && p.in_lobby()));
    assert_eq!(net.peers[0].epoch(), net.peers[1].epoch());
    // A member whose store already exists cannot follow the start; it says so once, stays
    // in the lobby, and takes its seat after the store is corrected.
    let mut net = Net::shared("follow", 6);
    std::fs::create_dir(net.store(4).unwrap()).unwrap();
    net.start(Profile::Cell, AdmissionPolicy::Sponsored)
        .unwrap();
    let everyone = net.all();
    net.run(&everyone, 600);
    assert!(net.peers[4].in_lobby());
    let said = net.peers[4].take_diagnostics();
    let refused: Vec<_> = said.iter().filter(|d| d.what == "start_refused").collect();
    assert_eq!(refused.len(), 1, "{said:?}");
    assert!(
        refused[0]
            .message
            .contains("Startup::Create needs a directory"),
        "{said:?}"
    );
    std::fs::remove_dir(net.store(4).unwrap()).unwrap();
    net.run(&everyone, 3000);
    assert!(!net.peers[4].in_lobby() && net.peers[4].markers_ready());
    assert_eq!(net.peers[4].index(), net.peers[0].roster_index(uid(4)));
}

#[test]
fn a_member_resumes_a_lobby_started_session_from_its_store() {
    let mut net = Net::shared("resume", 7);
    net.start(Profile::Cell, AdmissionPolicy::Sponsored)
        .unwrap();
    let everyone = net.all();
    net.run(&everyone, 300);
    let marker = net.peers[1].request_marker(point(40)).unwrap();
    net.run(&everyone, 1000);
    // Peer 6 holds no voting seat. It stops, and comes back from its store alone.
    let seat = net.peers[6].index();
    let others = [0, 1, 2, 3, 4, 5];
    net.peers[6] = Session::new(config(6), 0);
    net.run(&others, 500);
    let dir = net.store(6).unwrap();
    net.peers[6] = Session::resume_cell(config(6), 0, net.now, &dir).unwrap();
    net.run(&everyone, 3000);
    let peer = &net.peers[6];
    assert_eq!(peer.index(), seat);
    assert_eq!(peer.admission_policy(), Some(AdmissionPolicy::Sponsored));
    assert!(peer.ready() && peer.markers_ready());
    assert!(peer.shared_snapshot().unwrap().contains_key(&marker));
    // A store from another session is refused in words.
    let mut other = config(6);
    other.session += 1;
    drop(std::mem::replace(
        &mut net.peers[6],
        Session::new(config(6), 0),
    ));
    let error = Session::resume_cell(other, 0, net.now, &dir)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("belongs to session"), "{error}");
}

/// Runs until `id` is a member with its markers unlocked; returns the milliseconds taken.
fn join_time(net: &mut Net, id: usize) -> u64 {
    let everyone = net.all();
    let mut waited = 0;
    while !(net.member(id) && net.peers[id].markers_ready()) && waited < 60_000 {
        net.run(&everyone, 10);
        waited += 10;
    }
    waited
}

#[test]
fn a_newcomer_takes_a_snapshot_and_skips_the_history() {
    let mut net = Net::shared("snapshot", 7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    let everyone = net.all();
    net.run(&everyone, 300);
    // Forty markers and eight deletes: forty-eight revisions of history.
    let mut placed = Vec::new();
    for n in 0..40 {
        placed.push(net.peers[n % 7].request_marker(point(n as i32)).unwrap());
        net.run(&everyone, 500);
    }
    for (n, marker) in placed.iter().take(8).enumerate() {
        net.peers[(n + 3) % 7].request_tombstone(*marker).unwrap();
        net.run(&everyone, 500);
    }
    let held = net.peers[0].shared_snapshot().unwrap().clone();
    assert_eq!(held.len(), 40);
    assert_eq!(held.values().filter(|m| m.point.is_none()).count(), 8);
    assert_eq!(net.peers[0].summary()["revision"], 49);
    // The newcomer waits for the start record (relayed at most once in five seconds), then
    // takes the state in one exchange however long the history is.
    let late = net.add();
    let waited = join_time(&mut net, late);
    assert!(waited <= 6_500, "joined after {waited} ms");
    let notes = net.peers[late].take_notes();
    let installed: Vec<_> = notes
        .iter()
        .filter(|n| n.what == "snapshot_installed")
        .collect();
    // Two installs: the commit alone while a candidate, then the map once it has a seat.
    assert_eq!(installed.len(), 2);
    assert_eq!(
        (installed[0].b, installed[0].c),
        (0, 0),
        "no map for a candidate"
    );
    assert_eq!(
        (installed[1].b, installed[1].c),
        (40, 1),
        "the map for a member"
    );
    assert!(
        !notes.iter().any(|n| n.what == "marker_committed"),
        "no edit was replayed"
    );
    assert_eq!(net.peers[late].shared_snapshot(), Some(&held));
    assert_eq!(net.peers[late].index(), Some(7));
    assert!(net.seen[late].contains(&Indication::MarkersReady));
    // It then follows the session a revision at a time, and its own request is voted.
    let mine = net.peers[late].request_marker(point(-7)).unwrap();
    let other = net.peers[2].request_marker(point(-8)).unwrap();
    let everyone = net.all();
    net.run(&everyone, 1500);
    for (id, peer) in net.peers.iter().enumerate() {
        let held = peer.shared_snapshot().unwrap();
        assert!(
            held.contains_key(&mine) && held.contains_key(&other),
            "peer {id}"
        );
        assert_eq!(peer.summary()["revision"], 52, "peer {id}");
    }
    // A starting member that was away still replays: its store needs the whole history.
    let away = [0, 1, 2, 3, 4, 6, late];
    for n in 0..6 {
        net.peers[n % 5]
            .request_marker(point(100 + n as i32))
            .unwrap();
        net.run(&away, 500);
    }
    let everyone = net.all();
    let mut waited = 0;
    while net.peers[5].summary()["revision"] != net.peers[0].summary()["revision"] {
        net.run(&everyone, 10);
        waited += 10;
        assert!(waited < 10_000);
    }
    net.run(&everyone, 500);
    assert!(net.peers[5]
        .take_notes()
        .iter()
        .all(|n| n.what != "snapshot_installed"));
    assert_eq!(
        net.peers[5].shared_snapshot(),
        net.peers[0].shared_snapshot()
    );
    assert!(waited < 3_000, "caught up after {waited} ms");
}

#[test]
fn a_volatile_newcomer_skips_the_history_too() {
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    net.run(&[0, 1, 2, 3, 4, 5, 6], 300);
    // Twenty devices come and go: forty revisions.
    for _ in 0..20 {
        let id = net.add();
        let waited = join_time(&mut net, id);
        assert!(waited <= 6_500, "peer {id} joined after {waited} ms");
        let index = net.peers[id].index().unwrap();
        net.peers[id].leave_session().unwrap();
        for peer in 0..7 {
            let mut out = Vec::new();
            net.peers[peer].on_drop_track(index, net.now, &mut out);
            net.queue.extend(out.into_iter().map(|frame| (peer, frame)));
        }
        net.run(&[0, 1, 2, 3, 4, 5, 6], 1500);
    }
    assert_eq!(net.peers[0].summary()["revision"], 41);
}

/// A shared-objects session of seven under `policy` with `markers` points placed, far
/// enough apart that the map needs two `Items` messages at 48.
fn mapped(name: &str, policy: AdmissionPolicy, markers: usize) -> Net {
    let mut net = Net::shared(name, 7);
    net.start(Profile::Cell, policy).unwrap();
    let everyone = net.all();
    net.run(&everyone, 300);
    for n in 0..markers {
        let at = point(1_000_000 * n as i32);
        net.peers[n % 7].request_marker(at).unwrap();
        net.run(&everyone, 500);
    }
    assert_eq!(net.peers[0].shared_snapshot().unwrap().len(), markers);
    net
}

/// The digest of a device that holds no marker at all.
fn empty_digest() -> String {
    let net = mapped("empty", AdmissionPolicy::Closed, 0);
    net.peers[0].summary()["retained_digest"].to_string()
}

fn is_items(draft: &Draft) -> Option<u8> {
    match draft {
        Draft::Authority(m) => match &m.action {
            cot_draft::authority::Action::Items(part, _) => Some(*part),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn a_candidate_without_a_seat_receives_and_keeps_no_marker_map() {
    // Closed policy: the newcomer is never admitted.
    let mut net = mapped("closed", AdmissionPolicy::Closed, 8);
    let late = net.add();
    let everyone = net.all();
    net.run(&everyone, 4000);
    assert!(!net.member(late));
    // It follows the vote: it holds the roster and the writer, at the session's revision.
    let (peer, writer) = (&net.peers[late], &net.peers[0]);
    assert_eq!(peer.summary()["revision"], writer.summary()["revision"]);
    assert_eq!(peer.leader(), writer.leader());
    assert!(peer.counters.snapshots_installed >= 1);
    // It was sent no part of the map, assembled none, keeps none and shows none.
    let parts: u64 = net
        .peers
        .iter()
        .map(|p| p.counters.snapshot_parts_sent)
        .sum();
    assert_eq!(parts, 0);
    assert_eq!(
        peer.summary()["retained_digest"].to_string(),
        empty_digest()
    );
    assert_eq!(peer.shared_snapshot(), None);
    // A marker placed while it waits reaches the members and not the candidate's store.
    net.peers[2].request_marker(point(-5)).unwrap();
    net.run(&everyone, 1500);
    assert_eq!(net.peers[0].shared_snapshot().unwrap().len(), 9);
    let peer = &net.peers[late];
    assert_eq!(
        peer.summary()["revision"],
        net.peers[0].summary()["revision"]
    );
    assert_eq!(
        peer.summary()["retained_digest"].to_string(),
        empty_digest()
    );
}

#[test]
fn a_sponsored_candidate_gets_the_map_only_after_its_admission() {
    let mut net = mapped("sponsored", AdmissionPolicy::Sponsored, 8);
    let late = net.add();
    let everyone = net.all();
    net.run(&everyone, 3000);
    assert!(!net.member(late));
    assert_eq!(
        net.peers[late].summary()["retained_digest"].to_string(),
        empty_digest()
    );
    // A member sponsors it, late.
    let mut out = Vec::new();
    net.peers[3]
        .sponsor_join(Uid(uid(late)), net.now, &mut out)
        .unwrap();
    net.queue.extend(out.into_iter().map(|frame| (3, frame)));
    let waited = join_time(&mut net, late);
    assert!(waited < 3000, "ready {waited} ms after the sponsorship");
    assert_eq!(
        net.peers[late].shared_snapshot(),
        net.peers[0].shared_snapshot()
    );
    assert!(net.peers[late].counters.map_wait_ns > 0);
}

#[test]
fn a_lost_duplicated_or_reordered_part_still_yields_the_whole_map() {
    use std::cell::Cell;
    let mut net = mapped("parts", AdmissionPolicy::Open, 48);
    let late = net.add();
    let everyone = net.all();
    // The newcomer hears every part twice, the second copy a step late: duplicated and out
    // of order.
    let (dropped, bits, lost) = (Cell::new(false), Cell::new(0u64), Cell::new(true));
    let mut replay: Vec<(usize, Outgoing)> = Vec::new();
    let mut waited = 0;
    while !(net.member(late) && net.peers[late].markers_ready()) && waited < 10_000 {
        let again: Vec<(usize, Outgoing)> = net
            .queue
            .iter()
            .filter(|(_, frame)| is_items(&cot_draft::decode(&frame.wire).unwrap()).is_some())
            .map(|(from, frame)| (*from, frame.clone()))
            .collect();
        // Part 2 is lost, first copy and duplicate, until the newcomer asks for it.
        lost.set(net.peers[late].counters.snapshot_refetches == 0);
        net.step(&everyone, &|_, to, draft| {
            let part = is_items(draft);
            if to == late && part.is_some() {
                bits.set(bits.get() + 1);
            }
            if to == late && part == Some(2) && lost.get() {
                dropped.set(true);
                return false;
            }
            true
        });
        net.queue.append(&mut replay);
        replay = again;
        waited += 10;
    }
    assert!(dropped.get());
    assert!(waited < 2000, "ready after {waited} ms");
    assert_eq!(
        net.peers[late].shared_snapshot(),
        net.peers[0].shared_snapshot()
    );
    // It asked for the one missing part, and the writer sent that part alone: two parts in
    // the burst and one more.
    assert_eq!(net.peers[late].counters.snapshot_refetches, 1);
    let sent: u64 = net
        .peers
        .iter()
        .map(|p| p.counters.snapshot_parts_sent)
        .sum();
    assert_eq!(sent, 3);
    assert_eq!(net.peers[late].counters.snapshots_dropped, 0);
}

#[test]
fn an_assembly_is_dropped_when_the_session_moves_on_or_the_writer_changes() {
    use std::cell::Cell;
    // Superseded: part 2 never arrives while the session commits another marker.
    let mut net = mapped("superseded", AdmissionPolicy::Open, 48);
    let late = net.add();
    let everyone = net.all();
    let blocked = Cell::new(true);
    let mut placed = false;
    for _ in 0..600 {
        net.step(&everyone, &|_, to, draft| {
            !(blocked.get() && to == late && is_items(draft) == Some(2))
        });
        if net.member(late) && !placed {
            placed = true;
            net.peers[1]
                .request_tombstone(ItemId {
                    owner: 1,
                    sequence: 1,
                })
                .unwrap();
        }
        // Once the stale assembly is gone, let the parts through.
        if net.peers[late].counters.snapshots_dropped > 0 {
            blocked.set(false);
        }
    }
    assert!(placed && net.peers[late].counters.snapshots_dropped >= 1);
    assert!(net.peers[late].markers_ready());
    assert_eq!(
        net.peers[late].shared_snapshot(),
        net.peers[0].shared_snapshot()
    );
    assert_eq!(
        net.peers[0]
            .shared_snapshot()
            .unwrap()
            .values()
            .filter(|m| m.point.is_none())
            .count(),
        1
    );

    // Writer turnover: the writer falls silent with the newcomer's map half delivered.
    let mut net = mapped("turnover", AdmissionPolicy::Open, 48);
    let writer = (0..7).find(|id| net.peers[*id].is_leader()).unwrap();
    let late = net.add();
    let everyone = net.all();
    let mut waited = 0;
    while net.peers[late].counters.snapshot_refetches == 0 && waited < 5000 {
        net.step(&everyone, &|_, to, draft| {
            !(to == late && is_items(draft) == Some(2))
        });
        waited += 10;
    }
    assert!(net.member(late) && !net.peers[late].markers_ready());
    let survivors: Vec<usize> = everyone
        .iter()
        .copied()
        .filter(|id| *id != writer)
        .collect();
    net.run(&survivors, 6000);
    let successor = survivors
        .iter()
        .copied()
        .find(|id| net.peers[*id].is_leader())
        .unwrap();
    assert_ne!(successor, writer);
    assert!(net.peers[late].markers_ready());
    assert_eq!(
        net.peers[late].shared_snapshot(),
        net.peers[successor].shared_snapshot()
    );
    assert_eq!(net.peers[late].leader(), net.peers[successor].leader());
}

fn action(draft: &Draft) -> Option<&Action> {
    match draft {
        Draft::Authority(m) => Some(&m.action),
        _ => None,
    }
}

/// Runs `ms` among `active`, counting the steps with no writer flag, one, and several.
fn flags(
    net: &mut Net,
    active: &[usize],
    ms: u64,
    allow: &impl Fn(usize, usize, &Draft) -> bool,
) -> [u32; 3] {
    let mut counts = [0; 3];
    for _ in 0..ms / 10 {
        net.step(active, allow);
        let writers = active
            .iter()
            .filter(|id| net.peers[**id].is_leader())
            .count();
        counts[writers.min(2)] += 1;
    }
    counts
}

/// The final outcomes `id` was told of, for `request`.
fn told(net: &Net, id: usize, request: RequestId) -> Vec<Outcome> {
    let mine = |i: &Indication| match i {
        Indication::RequestOutcome {
            request: r,
            outcome,
        } if *r == request => Some(*outcome),
        _ => None,
    };
    net.seen[id].iter().filter_map(mine).collect()
}

#[test]
fn a_request_has_one_outcome_whenever_the_writer_is_lost() {
    // The writer is lost at three moments of a request from device 5: before it hears the
    // request, after it has proposed but before any voter hears, and after the voters
    // accepted but before anyone hears the commit.
    type Lost = fn(usize, &Draft) -> bool;
    let unheard: Lost = |_, _| true;
    let proposed: Lost = |_, d| {
        matches!(
            action(d),
            Some(Action::Prepare | Action::Accept(_) | Action::Commit { .. })
        )
    };
    let accepted: Lost = |_, d| matches!(action(d), Some(Action::Commit { .. }));
    for (name, lost) in [
        ("unheard", unheard),
        ("proposed", proposed),
        ("accepted", accepted),
    ] {
        let mut net = mapped(name, AdmissionPolicy::Closed, 2);
        let writer = (0..7).find(|id| net.peers[*id].is_leader()).unwrap();
        assert_eq!(writer, 0);
        let everyone = net.all();
        let marker = net.peers[5].request_marker(point(77)).unwrap();
        let request = RequestId {
            marker,
            delete: false,
        };
        assert_eq!(
            net.peers[5].request_outcome(request),
            Some(Outcome::Pending)
        );
        // While the writer still runs, the frames `lost` names never leave it.
        let during = flags(&mut net, &everyone, 400, &|from, to, draft| {
            !(from == writer && (name == "unheard" || lost(to, draft)))
                && !(to == writer && name == "unheard")
        });
        assert_eq!(
            net.peers[5].request_outcome(request),
            Some(Outcome::Pending),
            "{name}"
        );
        assert!(
            told(&net, 5, request).is_empty(),
            "{name}: no success before a commit"
        );
        // The old writer still believes it holds the office; that flag proved nothing.
        assert!(net.peers[writer].is_leader(), "{name}");
        // It stops. The survivors elect a successor, which finishes the one request.
        let survivors = [1, 2, 3, 4, 5, 6];
        let after = flags(&mut net, &survivors, 3000, &|_, _, _| true);
        let successor = survivors
            .iter()
            .copied()
            .find(|id| net.peers[*id].is_leader())
            .unwrap();
        let view = net.peers[successor].authority(net.now).unwrap();
        assert!(
            view.local_writer && view.storage_ok && view.term > 64,
            "{name}"
        );
        assert!(
            view.evidence_age_ns.is_some_and(|age| age < 700 * MS),
            "{name}"
        );
        let revision = net.peers[successor].summary()["revision"].as_u64();
        // Two revisions follow: the election and the marker. An accepted value the
        // successor recovers is committed first, and the election takes the next slot.
        assert_eq!(revision, Some(5), "{name}");
        let at = if name == "accepted" { Some(4) } else { Some(5) };
        assert_eq!(
            told(&net, 5, request),
            [Outcome::Committed { revision: at }],
            "{name}"
        );
        for id in survivors {
            let held = net.peers[id].shared_snapshot().unwrap();
            assert_eq!(
                held.len(),
                3,
                "{name}: device {id} holds one new marker, not two"
            );
            assert_eq!(
                held.get(&marker).and_then(|m| m.point),
                Some(point(77)),
                "{name}"
            );
            assert_eq!(
                net.peers[id].summary()["revision"].as_u64(),
                revision,
                "{name}"
            );
        }
        // No device was ever writer beside another among the survivors; the gap with no
        // writer is the election.
        assert_eq!(after[2], 0, "{name}: {after:?}");
        assert!(
            after[0] > 0 && during[2] == 0,
            "{name}: {during:?} {after:?}"
        );
        // The old writer comes back still flagged, in the old term. Its flag drops when it
        // hears the successor; nothing it proposed was reported as done.
        let back = flags(&mut net, &everyone, 2000, &|_, _, _| true);
        assert!(!net.peers[writer].is_leader(), "{name}");
        assert!(
            back[2] > 0 && back[2] < 100,
            "{name}: two flags only until it hears: {back:?}"
        );
        assert_eq!(
            net.peers[writer].shared_snapshot(),
            net.peers[successor].shared_snapshot()
        );
        assert_eq!(told(&net, 5, request).len(), 1, "{name}");
    }
}

#[test]
fn a_refused_or_unseen_request_says_so_and_the_store_reports_its_cost() {
    // The cap is 50. Two devices ask for the last slot; one is refused.
    let mut net = mapped("cap", AdmissionPolicy::Closed, 49);
    let everyone = net.all();
    let a = net.peers[1].request_marker(point(1)).unwrap();
    let b = net.peers[2].request_marker(point(2)).unwrap();
    net.run(&everyone, 1500);
    let (a, b) = (
        RequestId {
            marker: a,
            delete: false,
        },
        RequestId {
            marker: b,
            delete: false,
        },
    );
    let outcomes = [told(&net, 1, a), told(&net, 2, b)];
    let won = outcomes
        .iter()
        .filter(|o| matches!(o[..], [Outcome::Committed { .. }]))
        .count();
    let lost = outcomes
        .iter()
        .filter(|o| o[..] == [Outcome::Refused])
        .count();
    assert_eq!((won, lost), (1, 1), "{outcomes:?}");
    assert_eq!(net.peers[0].shared_snapshot().unwrap().len(), 50);
    // A delete by two devices at once: the marker goes once and both are told it is gone.
    let target = net.peers[0]
        .shared_snapshot()
        .unwrap()
        .keys()
        .next()
        .copied()
        .unwrap();
    net.peers[3].request_tombstone(target).unwrap();
    net.peers[4].request_tombstone(target).unwrap();
    net.run(&everyone, 1500);
    let request = RequestId {
        marker: target,
        delete: true,
    };
    for id in [3, 4] {
        assert!(
            matches!(told(&net, id, request)[..], [Outcome::Committed { .. }]),
            "device {id}"
        );
    }
    // A device that leaves with a request pending learns nothing of it: unknown, not refused.
    let free = net.peers[0]
        .shared_snapshot()
        .unwrap()
        .values()
        .find(|m| m.point.is_some())
        .unwrap()
        .item;
    net.peers[5].request_tombstone(free).unwrap();
    net.peers[5].leave_session().unwrap();
    net.run(&everyone, 200);
    let request = RequestId {
        marker: free,
        delete: true,
    };
    assert_eq!(told(&net, 5, request), [Outcome::Unknown]);
    assert_eq!(
        net.peers[5].request_outcome(request),
        Some(Outcome::Unknown)
    );
    // Every durable device counted its writes and the time its syncs took.
    let timing = net.peers[0].storage_timing().unwrap();
    assert!(timing.writes > 50 && timing.worst_write_ns > 0);
    assert!(timing.file_sync_ns + timing.dir_sync_ns <= timing.writes * timing.worst_write_ns);
    // With three of the five voters gone, no change can be decided: a request stays
    // pending, nobody takes the office, and the evidence of a majority grows old.
    let minority = [3, 4, 6];
    let live = net.peers[0]
        .shared_snapshot()
        .unwrap()
        .values()
        .find(|m| m.point.is_some());
    let target = live.unwrap().item;
    net.peers[6].request_tombstone(target).unwrap();
    let counts = flags(&mut net, &minority, 4000, &|_, _, _| true);
    let request = RequestId {
        marker: target,
        delete: true,
    };
    assert_eq!(
        net.peers[6].request_outcome(request),
        Some(Outcome::Pending)
    );
    assert!(told(&net, 6, request).is_empty());
    assert_eq!(
        (counts[1], counts[2]),
        (0, 0),
        "no writer in a minority: {counts:?}"
    );
    let view = net.peers[6].authority(net.now).unwrap();
    assert!(!view.local_writer && view.evidence_age_ns.unwrap() > 3000 * MS);
    assert_eq!(
        view.writer,
        Uid(uid(0)),
        "the last committed writer is still remembered"
    );
}

#[test]
fn join_requests_on_hand_stop_at_the_seats_a_session_can_issue() {
    // Seventy devices ask a party leader that answers nobody.
    let mut net = Net::lobby(1);
    for _ in 0..70 {
        net.add();
    }
    let everyone = net.all();
    net.run(&everyone, 2500);
    let asked = net.seen[0]
        .iter()
        .filter(|i| matches!(i, Indication::JoinRequest { .. }))
        .count();
    assert!(asked >= 70);
    assert!(net.peers[0].counters.joins_dropped >= 6);
    // The leader can still admit one of those it kept.
    let kept = net.seen[0].iter().find_map(|i| match i {
        Indication::JoinRequest { candidate } => Some(*candidate),
        _ => None,
    });
    let mut out = Vec::new();
    let admitted = (0..70).any(|id| {
        net.peers[0]
            .admit_join(Uid(uid(id + 1)), None, net.now, &mut out)
            .is_ok()
    });
    assert!(admitted && kept.is_some());
}

/// The device that believes it is the writer, if exactly one does.
fn writer(net: &Net, among: &[usize]) -> Option<usize> {
    let mut flagged = among
        .iter()
        .copied()
        .filter(|id| net.peers[*id].is_leader());
    match (flagged.next(), flagged.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

#[test]
fn a_leaving_writer_hands_the_office_over_before_it_goes() {
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    let everyone = net.all();
    // Device 4 hears everyone; every other member misses device 6, and 6 misses device 1.
    for listener in [0, 1, 2, 3, 5] {
        net.unheard.insert((listener, 6));
    }
    net.unheard.insert((6, 1));
    net.run(&everyone, 3000);
    assert_eq!(writer(&net, &everyone), Some(0));
    let term = net.peers[0].writer_term().unwrap();
    // The writer leaves. It is still a member until the voters have decided.
    net.peers[0].leave_session().unwrap();
    assert!(!net.peers[0].leaving_now() && net.peers[0].ready());
    let mut waited = 0;
    while !net.peers[0].leaving_now() {
        net.run(&everyone, 10);
        waited += 10;
        assert!(waited < 1500);
    }
    // It named the member that hears the most, with no election and no silence to wait
    // out: well inside one round limit.
    assert!(waited <= 200, "handed off after {waited} ms");
    let others = [1, 2, 3, 4, 5, 6];
    // Its commit is already on the air as it goes.
    net.run(&everyone, 50);
    assert_eq!(writer(&net, &others), Some(4));
    for id in others {
        assert_eq!(net.peers[id].leader(), Some(Uid(uid(4))), "device {id}");
        assert!(net.peers[id].writer_term().unwrap() > term);
    }
    let polled = net
        .peers
        .iter_mut()
        .flat_map(|p| p.take_notes())
        .any(|n| n.what == "authority_timeout");
    assert!(!polled, "no round timed out");
    // The successor then confirms the departure, and the session goes on.
    let index = net.peers[0].index();
    assert_eq!(index, None);
    for peer in others {
        let mut out = Vec::new();
        net.peers[peer].on_drop_track(0, net.now, &mut out);
        net.queue.extend(out.into_iter().map(|frame| (peer, frame)));
    }
    net.run(&others, 1000);
    assert_eq!(net.peers[4].seats().present, 6);
    // A writer with nobody to hand to simply leaves.
    let mut alone = Net::lobby(1);
    assert_eq!(alone.peers[0].leave_session(), Err(Refusal::NotMember));
    alone.peers.clear();
}

#[test]
fn a_writer_resigns_to_a_better_placed_member_after_its_tenure_and_the_hold() {
    // The writer hears two members; device 5 hears all six, the others five.
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    let everyone = net.all();
    for speaker in [3, 4, 5, 6] {
        net.unheard.insert((0, speaker));
    }
    for listener in [1, 2, 3, 4] {
        net.unheard.insert((listener, 6));
    }
    net.unheard.insert((6, 1));
    // Nothing happens before the writer has served thirty seconds.
    net.run(&everyone, 29_500);
    assert_eq!(writer(&net, &everyone), Some(0));
    net.run(&everyone, 1_500);
    assert_eq!(
        writer(&net, &everyone),
        Some(5),
        "resigned to the member that hears most"
    );
    let notes: Vec<_> = net.peers[0].take_notes();
    let proposed: Vec<_> = notes
        .iter()
        .filter(|n| n.what == "handoff_proposed")
        .collect();
    assert_eq!(proposed.len(), 1);
    assert_eq!(
        (proposed[0].a, proposed[0].c),
        (net.peers[5].index().unwrap() as i64, 0)
    );
    // The new writer is the best placed, so it keeps the office.
    net.run(&everyone, 45_000);
    assert_eq!(writer(&net, &everyone), Some(5));

    // A margin under a quarter moves nothing: the writer hears five, the best hears six.
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    net.unheard.insert((0, 6));
    net.run(&everyone, 45_000);
    assert_eq!(writer(&net, &everyone), Some(0));

    // The advantage must hold ten seconds: a writer that goes deaf at 40 s resigns at 50.
    let mut net = Net::lobby(7);
    net.start(Profile::Cell, AdmissionPolicy::Open).unwrap();
    net.run(&everyone, 40_000);
    for speaker in [2, 3, 4, 5, 6] {
        net.unheard.insert((0, speaker));
    }
    net.run(&everyone, 9_000);
    assert_eq!(
        writer(&net, &everyone),
        Some(0),
        "nine seconds is not enough"
    );
    net.run(&everyone, 2_500);
    assert_eq!(
        writer(&net, &everyone),
        Some(1),
        "equal counts go to the lower identifier"
    );
}

#[test]
fn the_voters_depose_a_writer_whose_change_fails_twice() {
    // The writer hears nothing the voters answer; everyone hears its heartbeat.
    let deaf = |_: usize, to: usize, draft: &Draft| {
        let reply = matches!(
            action(draft),
            Some(Action::Promise(_) | Action::Accepted | Action::Support | Action::Installed)
        );
        !(to == 0 && reply)
    };
    let mut net = mapped("depose", AdmissionPolicy::Closed, 2);
    let everyone = net.all();
    // With nothing to decide, a writer that only beats is left alone.
    for _ in 0..1000 {
        net.step(&everyone, &deaf);
    }
    assert_eq!(writer(&net, &everyone), Some(0));
    assert_eq!(net.peers[3].summary()["revision"], 3);
    // A member asks for a marker. The writer proposes it, and again, and cannot finish.
    let marker = net.peers[5].request_marker(point(9)).unwrap();
    let request = RequestId {
        marker,
        delete: false,
    };
    let mut waited = 0;
    while writer(&net, &everyone) != Some(1) {
        net.step(&everyone, &deaf);
        waited += 10;
        assert!(waited < 5000, "no successor after {waited} ms");
    }
    // Two round limits and the hold-back between them, then the election itself.
    assert!((1620..2400).contains(&waited), "deposed after {waited} ms");
    assert!(told(&net, 5, request).is_empty() || waited > 1620);
    let deposing: usize = net
        .peers
        .iter_mut()
        .map(|p| {
            p.take_notes()
                .iter()
                .filter(|n| n.what == "deposing_writer")
                .count()
        })
        .sum();
    assert!(deposing >= 1);
    // The successor finishes the one request, and the deposed writer follows it.
    for _ in 0..200 {
        net.step(&everyone, &deaf);
    }
    assert!(matches!(
        told(&net, 5, request)[..],
        [Outcome::Committed { .. }]
    ));
    for (id, peer) in net.peers.iter().enumerate() {
        assert_eq!(peer.leader(), Some(Uid(uid(1))), "device {id}");
        assert_eq!(peer.shared_snapshot().unwrap().len(), 3, "device {id}");
    }
    assert!(!net.peers[0].is_leader());
}

#[test]
fn a_durable_writer_hands_over_and_its_successor_revalidates() {
    let mut net = mapped("leave", AdmissionPolicy::Closed, 2);
    let everyone = net.all();
    net.run(&everyone, 1500);
    net.peers[0].leave_session().unwrap();
    let mut waited = 0;
    while writer(&net, &[1, 2, 3, 4, 5, 6]) != Some(1) {
        net.run(&everyone, 10);
        waited += 10;
        assert!(waited < 3000);
    }
    // One exchange to decide the handoff, and one for the successor to prove itself
    // current: still inside one round limit.
    assert!(waited <= 650, "successor in office after {waited} ms");
    assert!(net.peers[0].leaving_now());
    let notes: Vec<_> = net.peers[1].take_notes();
    assert!(notes.iter().any(|n| n.what == "writer_revalidated"));
    // The session decides things under the new writer.
    let others = [1, 2, 3, 4, 5, 6];
    let marker = net.peers[6].request_marker(point(3)).unwrap();
    net.run(&others, 1000);
    for id in others {
        assert!(
            net.peers[id]
                .shared_snapshot()
                .unwrap()
                .contains_key(&marker),
            "device {id}"
        );
    }
}
