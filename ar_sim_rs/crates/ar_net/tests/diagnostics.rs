//! A refusal or a stall must tell a developer what happened, with the numbers, and which
//! setting to change. These tests pin the substance of those messages, not their wording.
use ar_net::api::{AdmissionPolicy, Pose, Position, Profile, Refusal, Uid};
use ar_net::ledger::{Class, Ledger, Rule};
use ar_net::session::{Session, SessionConfig, Startup};
use ar_net::transport::{Avatar, Fix, Transport, TransportConfig};

fn session_config(uid: u32, leader: bool) -> SessionConfig {
    SessionConfig {
        session: 0x77,
        uid: format!("{uid:08x}"),
        leader,
        capacity: 8,
        marker_cap: 50,
        catchup_bps: 24000.0,
        catchup_window_ns: 200_000_000,
        end_us: 0,
    }
}

fn transport_config() -> TransportConfig {
    TransportConfig {
        participants: 8,
        session_seed: 7,
        fixed_index: Some(0),
        uid: String::new(),
        utc_base_us: 0,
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
    }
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

/// The one diagnostic a refused call left, checked against the code the call returned.
fn reason(session: &mut Session, call: &str, refusal: Refusal) -> String {
    let mut all = session.take_diagnostics();
    let last = all.pop().expect("a refusal leaves a diagnostic");
    assert_eq!((last.what, last.refusal), (call, Some(refusal)));
    last.message
}

#[test]
fn the_ledger_names_the_rule_that_refused_and_the_bits_behind_it() {
    let mut ledger = Ledger::new(200_000, 86_184, 32_000);
    let frame = 412 * 8;
    while ledger.admits(0, frame, Class::State) {
        ledger.charge(0, frame, Class::State);
    }
    let short = ledger.shortfall(0, frame, Class::State).unwrap();
    assert_eq!(short.rule, Rule::RepairShare);
    assert_eq!(
        (short.asked, short.allowed),
        (frame, 200_000 - 86_184 - 32_000)
    );
    assert!(short.used + frame > short.allowed);
    let text = short.to_string();
    assert!(text.contains("repair_share_bits") && text.contains(&short.used.to_string()));
    // Repair may still spend its own share; only the urgent reserve stops it.
    assert_eq!(ledger.shortfall(0, frame, Class::Repair), None);
}

#[test]
fn a_configuration_that_cannot_work_is_named_before_anything_is_sent() {
    assert_eq!(transport_config().review(), Vec::<String>::new());
    let crowded = TransportConfig {
        state_hz: 30.0,
        ..transport_config()
    };
    let faults = crowded.review();
    assert_eq!(faults.len(), 1);
    assert!(
        faults[0].contains("state_hz") && faults[0].contains("81816"),
        "{faults:?}"
    );
    let greedy = TransportConfig {
        max_events_per_s: 20,
        ..transport_config()
    };
    assert!(greedy.review()[0].contains("urgent_reserve_bits"));
    // The transport raises the same finding as its first diagnostic.
    let mut transport = Transport::new(crowded, None);
    let first = &transport.take_diagnostics()[0];
    assert_eq!((first.what, first.t_ns), ("config_review", 0));
}

#[test]
fn a_refused_call_says_who_what_and_how_many() {
    let mut member = Session::new(session_config(0xb1, false), 0);
    let mut out = Vec::new();
    assert_eq!(member.close_session(5, &mut out), Err(Refusal::NotLeader));
    assert!(reason(&mut member, "close_session", Refusal::NotLeader).contains("000000b1"));
    assert_eq!(member.may_place(), Err(Refusal::NotMember));
    assert!(reason(&mut member, "place_marker", Refusal::NotMember).contains("Waiting"));

    let mut leader = Session::lobby(session_config(0xa0, true), 0);
    assert_eq!(leader.may_place(), Err(Refusal::NotReady));
    assert!(reason(&mut leader, "place_marker", Refusal::NotReady).contains("lobby"));
    let started = leader.start_match(Profile::Cell, AdmissionPolicy::Sponsored, 9, &mut out);
    assert_eq!(started, Err(Refusal::Capability));
    let why = reason(&mut leader, "start_match", Refusal::Capability);
    assert!(
        why.contains("1 members are present") && why.contains("5 to 64"),
        "{why}"
    );
    let admitted = leader.admit_join(Uid(0xdead), None, 9, &mut out);
    assert_eq!(admitted, Err(Refusal::Capability));
    assert!(reason(&mut leader, "admit_join", Refusal::Capability).contains("0000dead"));
}

#[test]
fn the_transport_reports_refused_inputs_and_deferred_frames_with_the_setting_to_change() {
    let mut transport = Transport::new(transport_config(), None);
    transport.begin(0);
    for _ in 0..7 {
        transport.send_input(0, 0, pose(), fix()).unwrap();
    }
    assert_eq!(
        transport.send_input(0, 0, pose(), fix()),
        Err(Refusal::LedgerFull)
    );
    assert_eq!(
        transport.send_input(0, 0, pose(), fix()),
        Err(Refusal::LedgerFull)
    );
    let said = transport.take_diagnostics();
    // Once a second, not once a call.
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].refusal, Some(Refusal::LedgerFull));
    assert!(
        said[0].message.contains("max_events_per_s is 7"),
        "{}",
        said[0].message
    );

    // A limit too small for the state rate: the states are deferred, and a second later
    // one report says how many and names the rates.
    let starved = TransportConfig {
        limit_bits: 130_000,
        ..transport_config()
    };
    let mut transport = Transport::new(starved, None);
    assert_eq!(transport.take_diagnostics()[0].what, "config_review");
    let velocity = [0.0; 3];
    for tick in 0..270u64 {
        let now = tick * 1_000_000_000 / 90;
        transport.begin(now);
        transport.set_avatar(Avatar {
            pose: pose(),
            velocity,
            fix: fix(),
        });
        transport.finish(now);
    }
    let said = transport.take_diagnostics();
    // One report a second for each class: here state and control, since they share an
    // allowance, over three seconds.
    assert!(
        said.iter().all(|d| d.what == "frames_deferred") && said.len() <= 6,
        "{said:?}"
    );
    let state = said.iter().find(|d| d.message.contains("state frame"));
    let text = &state.expect("a report on state frames").message;
    assert!(
        text.contains("state_hz (15)") && text.contains("repair_share_bits"),
        "{text}"
    );
    assert!(text.contains("of the 11816 bits open to them"), "{text}");
}

#[test]
fn a_voting_session_that_cannot_start_says_which_setting_is_wrong() {
    let roster: Vec<Uid> = (1..=6).map(Uid).collect();
    let fault = |config: &SessionConfig, roster: &[Uid]| Session::succession_fault(config, roster);
    assert_eq!(fault(&session_config(1, true), &roster), None);
    assert!(fault(&session_config(2, true), &roster)
        .unwrap()
        .contains("first"));
    assert!(fault(&session_config(1, true), &roster[..4])
        .unwrap()
        .contains("at least 5"));
    let small = SessionConfig {
        capacity: 4,
        ..session_config(1, true)
    };
    assert!(fault(&small, &roster).unwrap().contains("capacity is 4"));
    let named = SessionConfig {
        uid: "phone-1".to_string(),
        ..session_config(1, true)
    };
    assert!(fault(&named, &roster).unwrap().contains("eight hex digits"));
}

#[test]
fn a_store_that_cannot_open_says_what_to_pass_instead() {
    let root = std::env::temp_dir().join(format!("ar_net_diag_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let roster: Vec<Uid> = (1..=6).map(Uid).collect();
    let dir = root.join("peer-1");
    let open = |config: SessionConfig, startup| {
        Session::durable_succession(config, 0, &roster, 0, &dir, startup)
            .err()
            .map(|error| error.to_string())
    };
    // Resume before any create.
    let missing = open(session_config(1, true), Startup::Resume).unwrap();
    assert!(
        missing.contains("Startup::Resume") && missing.contains("peer-1"),
        "{missing}"
    );
    assert_eq!(open(session_config(1, true), Startup::Create), None);
    // Create over an existing store.
    let exists = open(session_config(1, true), Startup::Create).unwrap();
    assert!(
        exists.contains("Startup::Create needs a directory that does not exist"),
        "{exists}"
    );
    // Resume with another capacity.
    let other = SessionConfig {
        capacity: 16,
        ..session_config(1, true)
    };
    let mismatch = open(other, Startup::Resume).unwrap();
    assert!(
        mismatch.contains("capacity differs") && mismatch.contains("capacity 8"),
        "{mismatch}"
    );
    // A setting wrong before the store is touched.
    let wrong = open(session_config(2, true), Startup::Resume).unwrap();
    assert!(wrong.contains("first member"), "{wrong}");
    std::fs::remove_dir_all(&root).unwrap();
}
