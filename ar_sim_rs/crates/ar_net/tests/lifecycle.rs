//! What a device may do, and when (HICD 4.15): the lobby's input lock, the match start,
//! a missed start record, a newcomer before it is play-ready, a departure and a close.
//! Transports with sessions exchange frames in memory through public calls only.
use ar_net::api::{
    AdmissionPolicy, CellMode, Delivery, Indication, Pose, Position, Profile, Refusal,
};
use ar_net::session::{Session, SessionConfig};
use ar_net::transport::{Avatar, Fix, Trace, Transport, TransportConfig};
use cot_codec::MessageKind;

const TICK_NS: u64 = 1_000_000_000 / 90;
const SESSION: u32 = 0x5150;

fn uid(id: usize) -> String {
    format!("{:08x}", 0xb0 + id)
}

fn device(id: usize, lobby: bool) -> Transport {
    let session = SessionConfig {
        session: SESSION,
        uid: uid(id),
        leader: id == 0,
        capacity: 64,
        marker_cap: 50,
        catchup_bps: 24000.0,
        catchup_window_ns: 200_000_000,
        end_us: i64::MAX,
    };
    let mut session = match lobby {
        true => Session::lobby(session, 1_800_000_000_000_000),
        false => Session::new(session, 1_800_000_000_000_000),
    };
    session.set_cell_mode(CellMode::Volatile);
    if id != 0 {
        session.request_join(0).unwrap();
    }
    let config = TransportConfig {
        participants: 64,
        session_seed: 7,
        fixed_index: None,
        uid: uid(id),
        utc_base_us: 1_800_000_000_000_000,
        state_hz: 15.0,
        summary_hz: 3.0,
        session_hz: 3.0,
        cells: false,
        copies: 3,
        calibration_period_ns: 10_000_000_000,
        limit_bits: 200_000,
        urgent_reserve_bits: 86_184,
        repair_share_bits: 32_000,
        overhead_bytes: 56,
        max_events_per_s: 7,
        first_state_sequence: 0,
        authority_headroom: None,
    };
    Transport::new(config, Some(session))
}

fn fix() -> Fix {
    let position = Position {
        lat: 35.0,
        lon: -116.0,
        hae: 700.0,
    };
    Fix {
        position,
        ce: 1.5,
        le: 2.0,
    }
}

fn pose() -> Pose {
    Pose([0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0])
}

struct Net {
    devices: Vec<Transport>,
    /// Frames sent last opportunity, with their sender.
    air: Vec<(usize, Vec<u8>)>,
    tick: u64,
    /// Every indication each device raised.
    seen: Vec<Vec<Indication>>,
    /// The inputs each device heard, as (owner seat, sequence), first copies and repeats.
    inputs: Vec<Vec<(i32, i64)>>,
    /// The input frames each device sent.
    input_frames: Vec<u32>,
}

impl Net {
    fn new(count: usize) -> Self {
        Net {
            devices: (0..count).map(|id| device(id, true)).collect(),
            air: Vec::new(),
            tick: 0,
            seen: vec![Vec::new(); count],
            inputs: vec![Vec::new(); count],
            input_frames: vec![0; count],
        }
    }

    fn now(&self) -> u64 {
        self.tick * TICK_NS
    }

    fn add(&mut self) -> usize {
        self.devices.push(device(self.devices.len(), false));
        self.seen.push(Vec::new());
        self.inputs.push(Vec::new());
        self.input_frames.push(0);
        self.devices.len() - 1
    }

    /// One opportunity: every device hears what `hears(from, to)` lets through of the last
    /// one's frames, then sends. The party leader admits whoever asks.
    fn step(&mut self, hears: &impl Fn(usize, usize) -> bool) {
        let now = self.now();
        let air = std::mem::take(&mut self.air);
        for (id, device) in self.devices.iter_mut().enumerate() {
            for (from, wire) in &air {
                if *from != id && hears(*from, id) {
                    device.heard(wire, now);
                }
            }
            device.begin(now);
            device.set_avatar(Avatar {
                pose: pose(),
                velocity: [0.0; 3],
                fix: fix(),
            });
            device.finish(now);
            for record in device.take_trace() {
                match record {
                    Trace::Sent { kind, wire, .. } => {
                        let event = kind == MessageKind::Event as i32;
                        self.input_frames[id] += u32::from(event);
                        self.air.push((id, wire.to_vec()));
                    }
                    Trace::Received {
                        kind,
                        owner,
                        sequence,
                        disposition: 1,
                        ..
                    } if kind == MessageKind::Event as i32 => {
                        self.inputs[id].push((owner, sequence));
                    }
                    _ => {}
                }
            }
            for indication in device.take_indications() {
                if let (0, Indication::JoinRequest { candidate }) = (id, &indication) {
                    let candidate = *candidate;
                    device.session_call(|s, out| s.admit_join(candidate, None, now, out).ok());
                }
                self.seen[id].push(indication);
            }
        }
        self.tick += 1;
    }

    fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step(&|_, _| true);
        }
    }

    fn input(&mut self, id: usize) -> Result<i64, Refusal> {
        let now = self.now();
        self.devices[id].send_input(now, now, pose(), fix())
    }

    fn can(&self, id: usize) -> ar_net::api::Capabilities {
        self.devices[id].session().unwrap().capabilities()
    }

    /// The device was told of a change that gained (or lost) `send_input`.
    fn told_input(&self, id: usize, gained: bool) -> bool {
        self.seen[id].iter().any(|indication| {
            matches!(indication, Indication::CapabilitiesChanged { before, now }
                if before.send_input != gained && now.send_input == gained)
        })
    }

    fn said(&mut self, id: usize, text: &str) -> bool {
        let said = self.devices[id].take_diagnostics();
        said.iter()
            .any(|d| d.what == "send_input" && d.message.contains(text))
    }
}

#[test]
fn a_lobby_carries_avatars_and_refuses_inputs_until_the_match_starts() {
    let mut net = Net::new(6);
    net.run(270);
    // Six play-ready members exchange avatar states; only the party leader may start.
    for id in 0..6 {
        let can = net.can(id);
        assert!(net.devices[id].ready() && can.publish_pose, "device {id}");
        assert!(!can.send_input && !can.show_markers && !can.edit_markers && !can.sponsor);
        assert_eq!(
            (can.start_match, can.admit),
            (id == 0, id == 0),
            "device {id}"
        );
        // The party leader began ready; every other member was told.
        assert!(
            id == 0 || net.seen[id].contains(&Indication::JoinReady),
            "device {id}"
        );
    }
    // An input in the lobby is refused before it is numbered, queued or charged.
    for id in 0..6 {
        assert_eq!(net.input(id), Err(Refusal::NotReady), "device {id}");
        assert!(net.said(id, "still a lobby"), "device {id}");
        assert_eq!(net.devices[id].stats.events_created, 0);
        let now = net.now();
        let marker = net.devices[id].place_marker(now, now, pose(), fix());
        assert_eq!(marker, Err(Refusal::NotReady));
    }
    net.run(45);
    assert!(net.input_frames.iter().all(|sent| *sent == 0));
    assert!(net.inputs.iter().all(Vec::is_empty));

    // The start. Device 4 hears nothing from the party leader for the three copies.
    let now = net.now();
    let started = net.devices[0]
        .session_call(|s, out| s.start_match(Profile::Cell, AdmissionPolicy::Open, now, out));
    assert_eq!(started, Some(Ok(())));
    for _ in 0..9 {
        net.step(&|from, to| !(from == 0 && to == 4));
    }
    for id in [0, 1, 2, 3, 5] {
        assert!(
            net.can(id).send_input && net.told_input(id, true),
            "device {id}"
        );
        // A frame device 4 still sends under the lobby's seats is dropped, not misread.
        assert!(net.devices[id].stats.stale_seating > 0, "device {id}");
    }
    // Device 4 is still in the lobby: its input stays locked, and it drops the frames the
    // others now send under seats it does not know.
    assert!(!net.can(4).send_input && !net.told_input(4, true));
    assert_eq!(net.input(4), Err(Refusal::NotReady));
    assert!(net.devices[4].stats.stale_seating > 0);
    // One valid action reaches every started device once for each copy, from one seat.
    assert_eq!(net.input(2), Ok(1));
    net.run(9);
    let seat = net.devices[2].index().unwrap();
    assert_eq!(net.input_frames, [0, 0, 3, 0, 0, 0]);
    for id in [0, 1, 3, 5] {
        assert_eq!(net.inputs[id], [(seat, 1); 3], "device {id}");
    }
    assert!(net.inputs[4].is_empty() && net.inputs[2].is_empty());
    // Device 4 hears the vote, asks for the start record, and its inputs unlock.
    net.run(270);
    assert!(net.can(4).send_input && net.told_input(4, true));
    assert_eq!(net.input(4), Ok(1));
    net.run(9);
    let seat = net.devices[4].index().unwrap();
    assert!(net.inputs[0].contains(&(seat, 1)));
    // The two seatings were told apart, never mistaken for a foreign or damaged frame.
    assert!(net.devices.iter().all(|d| d.stats.decode_failures == 0));
}

#[test]
fn inputs_lock_again_for_a_newcomer_a_leaver_and_a_closed_session() {
    let mut net = Net::new(6);
    net.run(270);
    let now = net.now();
    net.devices[0]
        .session_call(|s, out| s.start_match(Profile::Cell, AdmissionPolicy::Open, now, out))
        .unwrap()
        .unwrap();
    net.run(45);
    // A newcomer is refused as an outsider, then as admitted but not yet play-ready, and
    // is told when its inputs unlock.
    let late = net.add();
    assert_eq!(net.input(late), Err(Refusal::NotMember));
    let mut waited_admitted = false;
    for _ in 0..900 {
        net.step(&|_, _| true);
        let session = net.devices[late].session().unwrap();
        if session.index().is_some() && !session.ready() {
            waited_admitted = true;
            assert_eq!(net.input(late), Err(Refusal::NotReady));
        }
        if net.can(late).send_input {
            break;
        }
    }
    assert!(waited_admitted && net.told_input(late, true));
    assert_eq!(net.input(late), Ok(1));
    net.run(9);
    // A member that leaves loses every capability and is told so.
    let seat = net.devices[3].index().unwrap();
    let mine = |(from, wire): &(usize, Vec<u8>)| (*from == 3).then(|| wire.clone());
    let mut old_frames: Vec<Vec<u8>> = Vec::new();
    for _ in 0..12 {
        net.step(&|_, _| true);
        old_frames.extend(net.air.iter().filter_map(mine));
    }
    assert!(!old_frames.is_empty());
    let mut before = Vec::new();
    let now = net.now();
    net.devices[0].take_deliveries(now, &mut before);
    net.devices[3]
        .session_call(|s, _| s.leave_session())
        .unwrap()
        .unwrap();
    net.run(2);
    assert_eq!(net.can(3), Default::default());
    assert!(net.told_input(3, false));
    assert_eq!(net.input(3), Err(Refusal::NotMember));
    // The renderer on another device had its pose, named by seat, identifier and
    // seating, and is told the track ended.
    let its_pose = before.iter().find_map(|d| match d {
        Delivery::Avatar(sample) if sample.member.0 as i32 == seat => Some(sample),
        _ => None,
    });
    let its_pose = its_pose.expect("device 3's pose was delivered");
    assert_eq!(
        its_pose.uid.map(|uid| format!("{:08x}", uid.0)),
        Some(uid(3))
    );
    assert_ne!(its_pose.seating, 0, "a cell start reseated the members");
    net.run(9);
    // A frame the old identity sent before it left, heard late, is from no member now.
    let (before_count, now) = (net.devices[0].stats.not_member, net.now());
    for wire in &old_frames {
        net.devices[0].heard(wire, now);
    }
    assert!(net.devices[0].stats.not_member > before_count);
    let mut after = Vec::new();
    let now = net.now();
    net.devices[0].take_deliveries(now, &mut after);
    let ended =
        |d: &Delivery| matches!(d, Delivery::TrackEnded { member, .. } if member.0 as i32 == seat);
    assert_eq!(after.iter().filter(|d| ended(d)).count(), 1);
    assert!(net.devices[0]
        .pose_history(its_pose.member)
        .next()
        .is_none());
    // The writer closes the session: every device loses its inputs and is told.
    net.run(180);
    let writer = (0..net.devices.len())
        .find(|id| net.devices[*id].session().unwrap().is_leader())
        .unwrap();
    let now = net.now();
    net.devices[writer]
        .session_call(|s, out| s.close_session(now, out))
        .unwrap()
        .unwrap();
    net.run(180);
    for id in [0, 1, 2, 4, 5, late] {
        assert_eq!(net.can(id), Default::default(), "device {id}");
        assert!(net.told_input(id, false), "device {id}");
        assert_eq!(net.input(id), Err(Refusal::SessionClosed), "device {id}");
        assert!(net.said(id, "closed at revision"), "device {id}");
    }
    let events: u64 = net.devices.iter().map(|d| d.stats.events_created).sum();
    assert_eq!(events, 1, "only the newcomer's one input was ever created");
}

#[test]
fn the_party_leader_sees_who_hears_whom_and_what_an_admission_costs() {
    let mut net = Net::new(6);
    net.run(450);
    // Every member reports, once a second, how many members it hears; the reports reach
    // the party leader over the air and are charged like any frame.
    let status = |net: &Net| {
        let session = net.devices[0].session().unwrap();
        session.lobby_status(net.now()).unwrap()
    };
    let all = status(&net);
    assert_eq!((all.members, all.reported, all.heard_enough), (6, 6, 6));
    assert_eq!((all.needed, all.least_heard), (5, Some(5)));
    assert!(all.ready && !all.fallback);
    assert!(all.oldest_report_ns.is_some_and(|age| age < 1_200_000_000));
    // Nobody else sees a lobby status: the start is the party leader's.
    assert!(net.devices[3]
        .session()
        .unwrap()
        .lobby_status(net.now())
        .is_none());

    // Device 5 goes deaf to everyone but the party leader.
    for _ in 0..450 {
        net.step(&|from, to| !(to == 5 && from != 0));
    }
    let deaf = status(&net);
    assert_eq!(
        (deaf.reported, deaf.heard_enough, deaf.least_heard),
        (6, 5, Some(1))
    );
    // The rule is not met, so the lobby is ready only by its timeout, and says so.
    assert!(deaf.ready && deaf.fallback);

    // What one more admission costs, and that the counts of delay are told apart.
    let now = net.now();
    let pacing = net.devices[0].pacing(now);
    assert!(
        pacing.record_bits > 3 * 8 * 200,
        "three copies of a roster record"
    );
    assert!(pacing.free_bits <= 200_000 && pacing.admit_wait_ns == 0);
    assert!(pacing.frames_delayed <= pacing.deferrals);

    // The start goes ahead, as the party leader may, and the library says what it lacked.
    let started = net.devices[0]
        .session_call(|s, out| s.start_match(Profile::Cell, AdmissionPolicy::Open, now, out));
    assert_eq!(started, Some(Ok(())));
    let said = net.devices[0].take_diagnostics();
    let coverage: Vec<_> = said.iter().filter(|d| d.what == "start_coverage").collect();
    assert_eq!(coverage.len(), 1, "{said:?}");
    assert!(
        coverage[0].message.contains("started by the fallback"),
        "{coverage:?}"
    );
    // The member that hears least takes the last seat.
    net.run(18);
    assert_eq!(net.devices[5].index(), Some(5));
    assert_eq!(
        net.devices[0].session().unwrap().roster_index(0xb5),
        Some(5)
    );
}
