//! Two transports with preset indices exchange frames in memory: no socket, no clock.
use ar_net::api::{Pose, Position, Refusal};
use ar_net::ledger::Class;
use ar_net::transport::{Avatar, Fix, Trace, Transport, TransportConfig};

/// One send opportunity at 90 Hz.
const TICK_NS: u64 = 1_000_000_000 / 90;

fn transport(index: i32) -> Transport {
    let config = TransportConfig {
        participants: 2,
        session_seed: 7,
        fixed_index: Some(index),
        uid: String::new(),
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
    Transport::new(config, None)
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

/// What one device sent in one opportunity: class, kind, sequence, copy, bytes.
type Sent = Vec<(Class, i32, i64, u32, Vec<u8>)>;

/// Runs one opportunity on `device` and returns what it sent.
fn opportunity(device: &mut Transport, tick: u64, act: impl FnOnce(&mut Transport, u64)) -> Sent {
    let now = tick * TICK_NS;
    device.begin(now);
    let velocity = [0.0; 3];
    device.set_avatar(Avatar {
        pose: pose(),
        velocity,
        fix: fix(),
    });
    act(device, now);
    device.finish(now);
    let sent = |record| match record {
        Trace::Sent {
            class,
            kind,
            sequence,
            copy,
            wire,
            ..
        } => Some((class, kind, sequence, copy, wire.to_vec())),
        _ => None,
    };
    device.take_trace().into_iter().filter_map(sent).collect()
}

#[test]
fn an_input_goes_out_on_three_consecutive_opportunities_and_a_lost_one_is_repaired() {
    let (mut a, mut b) = (transport(0), transport(1));
    let mut urgent_ticks = Vec::new();
    let mut resent = false;
    for tick in 0..180 {
        let sent_a = opportunity(&mut a, tick, |a, now| {
            if tick == 10 {
                assert_eq!(a.send_input(now, now, pose(), fix()), Ok(1));
            }
        });
        let sent_b = opportunity(&mut b, tick, |_, _| {});
        for (class, _, sequence, copy, wire) in sent_a {
            if class == Class::Urgent {
                assert_eq!((sequence, copy as u64), (1, tick - 10));
                urgent_ticks.push(tick);
                continue; // B hears none of the three copies.
            }
            resent |= class == Class::Repair && copy == 99;
            b.heard(&wire, tick * TICK_NS);
        }
        for (_, _, _, _, wire) in sent_b {
            a.heard(&wire, tick * TICK_NS);
        }
    }
    assert_eq!(urgent_ticks, [10, 11, 12]);
    // B learned of event 1 from A's summary, asked, and A resent it.
    assert!(resent);
    assert_eq!(b.stats.decode_failures + a.stats.decode_failures, 0);
    assert_eq!(a.ledger().violations + b.ledger().violations, 0);
}

#[test]
fn the_urgent_reserve_holds_seven_inputs_a_second() {
    let mut a = transport(0);
    let mut results = Vec::new();
    opportunity(&mut a, 0, |a, now| {
        results = (0..8)
            .map(|_| a.send_input(now, now, pose(), fix()))
            .collect();
    });
    assert_eq!(results[..7], (1..=7).map(Ok).collect::<Vec<_>>());
    assert_eq!(results[7], Err(Refusal::LedgerFull));
    // A second later there is room again.
    opportunity(&mut a, 91, |a, now| {
        assert_eq!(a.send_input(now, now, pose(), fix()), Ok(8));
    });
}
