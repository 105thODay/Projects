//! The lobby, the start of a cell session, admission by policy, and the self-close
//! (HICD 4.11 to 4.13). Real sessions exchange encoded frames; each step is 10 ms.
use ar_net::api::{AdmissionPolicy, Dissolved, Indication, Profile, Refusal, Uid};
use ar_net::session::{Outgoing, Session, SessionConfig, State};
use cot_draft::Draft;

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
}

impl Net {
    /// A lobby of `members` devices, all admitted by the party leader and play-ready.
    fn lobby(members: usize) -> Self {
        let mut net = Net {
            peers: vec![Session::lobby(config(0), 0)],
            queue: Vec::new(),
            seen: vec![Vec::new()],
            now: 0,
        };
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
                if let (true, Some(index)) = (i != j, self.peers[i].index()) {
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
