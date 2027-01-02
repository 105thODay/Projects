//! Two transports with preset indices exchange frames in memory: no socket, no clock.
use ar_net::api::{
    Delivery, MemberIndex, Pose, Position, Refusal, DELIVERIES_HELD, DIAGNOSTICS_HELD, EVENTS_KEPT,
    POSE_HISTORY, RECEIVE_WINDOW, TRACE_HELD, URGENT_HELD,
};
use ar_net::ledger::Class;
use ar_net::transport::{Avatar, Fix, Trace, Transport, TransportConfig};
use cot_codec::MessageKind;

/// One send opportunity at 90 Hz.
const TICK_NS: u64 = 1_000_000_000 / 90;

fn transport(index: i32) -> Transport {
    Transport::new(config(index), None)
}

fn config(index: i32) -> TransportConfig {
    TransportConfig {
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

/// The frames of `kind` among what was sent.
fn of(sent: &Sent, kind: MessageKind) -> Vec<Vec<u8>> {
    let kind = kind as i32;
    sent.iter()
        .filter(|frame| frame.1 == kind)
        .map(|frame| frame.4.clone())
        .collect()
}

fn drain(device: &mut Transport, now: u64) -> Vec<Delivery> {
    let mut out = Vec::new();
    device.take_deliveries(now, &mut out);
    out
}

#[test]
fn a_renderer_gets_the_newest_pose_and_each_input_once() {
    // A minimal consumer: public calls only, a caller-owned buffer.
    let (mut a, mut b) = (transport(0), transport(1));
    // Two avatar states from A, delivered newest first: the older one is rejected.
    let mut states = Vec::new();
    for tick in 0..12 {
        states.extend(of(
            &opportunity(&mut a, tick, |_, _| {}),
            MessageKind::State,
        ));
    }
    assert!(states.len() >= 2);
    b.heard(&states[1], 100);
    b.heard(&states[0], 200);
    b.heard(&states[1], 300);
    let got = drain(&mut b, 400);
    let [Delivery::Avatar(sample)] = got[..] else {
        panic!("one avatar delivery, got {got:?}");
    };
    assert_eq!(
        (sample.member, sample.sequence, sample.received_ns),
        (MemberIndex(0), 2, 100)
    );
    assert_eq!(
        (sample.position.lat, sample.ce, sample.le),
        (35.0, 1.5, 2.0)
    );
    assert_eq!(sample.uid, None, "no session names the seat");
    assert!(
        drain(&mut b, 500).is_empty(),
        "nothing new, nothing delivered"
    );
    assert_eq!(b.pose_history(MemberIndex(0)).count(), 1);

    // One input: B hears all three copies, then a fourth copy late. One delivery.
    let mut copies = Vec::new();
    for tick in 12..20 {
        let sent = opportunity(&mut a, tick, |a, now| {
            if tick == 12 {
                assert_eq!(a.send_input(now, now, pose(), fix()), Ok(1));
            }
        });
        copies.extend(of(&sent, MessageKind::Event));
    }
    assert_eq!(copies.len(), 3);
    for (n, copy) in copies.iter().enumerate() {
        b.heard(copy, 1_000 + n as u64);
    }
    b.heard(&copies[0], 2_000);
    let got = drain(&mut b, 5_000);
    let inputs: Vec<_> = got
        .iter()
        .filter_map(|d| match d {
            Delivery::Input(input) => Some(*input),
            _ => None,
        })
        .collect();
    assert_eq!(inputs.len(), 1, "{got:?}");
    let input = inputs[0];
    assert_eq!((input.id.owner, input.id.sequence), (MemberIndex(0), 1));
    assert_eq!((input.received_ns, input.repaired), (1_000, false));
    assert_eq!(
        input.onset.0,
        1_800_000_000_000_000 + (12 * TICK_NS / 1000) as i64
    );
    // The wait from heard to drained is on record.
    let usage = b.usage(5_000);
    assert_eq!((usage.inputs_delivered, usage.dequeue_worst_ns), (1, 4_000));

    // A lost input arrives by repair: delivered once, flagged late.
    let (mut a, mut b) = (transport(0), transport(1));
    let mut late = Vec::new();
    for tick in 0..180 {
        let sent_a = opportunity(&mut a, tick, |a, now| {
            if tick == 10 {
                a.send_input(now, now, pose(), fix()).unwrap();
            }
        });
        let sent_b = opportunity(&mut b, tick, |_, _| {});
        for (class, _, _, _, wire) in sent_a {
            if class != Class::Urgent {
                b.heard(&wire, tick * TICK_NS);
            }
        }
        for (_, _, _, _, wire) in sent_b {
            a.heard(&wire, tick * TICK_NS);
        }
        late.extend(
            drain(&mut b, tick * TICK_NS)
                .into_iter()
                .filter_map(|d| match d {
                    Delivery::Input(input) => Some(input),
                    _ => None,
                }),
        );
    }
    assert_eq!(late.len(), 1);
    assert!(late[0].repaired);

    // A restarts and counts from 1 again, later in time: its first input is not mistaken
    // for a copy of the old one.
    let mut again = transport(0);
    let mut heard = 0;
    for tick in 200..210 {
        let sent = opportunity(&mut again, tick, |a, now| {
            if tick == 200 {
                assert_eq!(a.send_input(now, now, pose(), fix()), Ok(1));
            }
        });
        for wire in of(&sent, MessageKind::Event) {
            b.heard(&wire, tick * TICK_NS);
        }
        heard += drain(&mut b, tick * TICK_NS)
            .iter()
            .filter(|d| matches!(d, Delivery::Input(_)))
            .count();
    }
    assert_eq!(heard, 1);
}

#[test]
fn every_queue_stops_at_its_limit_and_says_what_it_discarded() {
    // A sends 1,100 inputs over three minutes; B hears every copy and never drains.
    let (mut a, mut b) = (transport(0), transport(1));
    let (mut tick, mut created) = (0, 0);
    let mut pose_frames = 0;
    while created < EVENTS_KEPT + 76 {
        let sent = opportunity(&mut a, tick, |a, now| {
            if tick % 13 == 0 && a.send_input(now, now, pose(), fix()).is_ok() {
                created += 1;
            }
        });
        pose_frames += of(&sent, MessageKind::State).len();
        for (_, _, _, _, wire) in sent {
            b.heard(&wire, tick * TICK_NS);
        }
        tick += 1;
    }
    let now = tick * TICK_NS;
    // A keeps only its newest events for resending.
    let usage = a.usage(now);
    assert_eq!((usage.events_kept, usage.events_evicted), (EVENTS_KEPT, 76));
    assert!(usage.urgent_peak <= 6 && usage.trace_dropped == 0);
    // B: inputs past the limit pushed the oldest out, and are counted.
    let usage = b.usage(now);
    assert_eq!(usage.deliveries_dropped as usize, created - DELIVERIES_HELD);
    assert_eq!(
        usage.deliveries,
        DELIVERIES_HELD + 1,
        "the inputs held and one fresh pose"
    );
    assert_eq!(usage.receive_window_peak, RECEIVE_WINDOW);
    assert_eq!(
        usage.events_expired, 0,
        "every sequence arrived before it aged out"
    );
    // Its undrained trace stopped at the limit; its pose history at its own.
    assert!(pose_frames > POSE_HISTORY);
    assert_eq!(b.pose_history(MemberIndex(0)).count(), POSE_HISTORY);
    assert_eq!(usage.trace, TRACE_HELD);
    assert!(usage.trace_dropped > 0 && usage.trace_peak > TRACE_HELD);
    // Draining hands over the newest inputs in order, then the newest pose, and empties it.
    let got = drain(&mut b, now);
    assert_eq!(got.len(), DELIVERIES_HELD + 1);
    let first = created - DELIVERIES_HELD + 1;
    for (n, delivery) in got[..DELIVERIES_HELD].iter().enumerate() {
        let Delivery::Input(input) = delivery else {
            panic!("inputs first");
        };
        assert_eq!(input.id.sequence as usize, first + n);
    }
    assert!(matches!(got[DELIVERIES_HELD], Delivery::Avatar(_)));
    assert_eq!(b.usage(now).deliveries, 0);
    // Memory is level: another minute of the same traffic raises no count of things held.
    let before = (a.usage(now).events_kept, b.usage(now).receive_window_peak);
    for _ in 0..90 * 60 {
        let sent = opportunity(&mut a, tick, |a, now| {
            if tick % 13 == 0 {
                let _ = a.send_input(now, now, pose(), fix());
            }
        });
        for (_, _, _, _, wire) in sent {
            b.heard(&wire, tick * TICK_NS);
        }
        b.take_trace();
        drain(&mut b, tick * TICK_NS);
        tick += 1;
    }
    let now = tick * TICK_NS;
    assert_eq!(
        (a.usage(now).events_kept, b.usage(now).receive_window_peak),
        before
    );
    assert_eq!(b.usage(now).trace, 0);

    // Diagnostics nobody reads stop at their limit too: ten minutes of refused inputs.
    let mut quiet = Transport::new(
        TransportConfig {
            max_events_per_s: 0,
            ..config(0)
        },
        None,
    );
    for second in 0..300 {
        let tick = second * 182;
        opportunity(&mut quiet, tick, |q, now| {
            assert_eq!(
                q.send_input(now, now, pose(), fix()),
                Err(Refusal::LedgerFull)
            );
        });
    }
    let usage = quiet.usage(300 * 182 * TICK_NS);
    assert_eq!(usage.diagnostics, DIAGNOSTICS_HELD);
    assert!(usage.diagnostics_dropped > 0);

    // Backpressure: a ledger that admits no urgent frame lets copies wait only so far.
    let mut starved = Transport::new(
        TransportConfig {
            limit_bits: 4_000,
            urgent_reserve_bits: 0,
            repair_share_bits: 0,
            ..config(0)
        },
        None,
    );
    let mut refused = None;
    for tick in 0..90 * 6 {
        opportunity(&mut starved, tick, |s, now| {
            if tick % 13 == 0 && refused.is_none() {
                refused = s.send_input(now, now, pose(), fix()).err();
            }
        });
    }
    assert_eq!(refused, Some(Refusal::LedgerFull));
    let usage = starved.usage(90 * 6 * TICK_NS);
    assert!(usage.urgent_queued <= URGENT_HELD && usage.urgent_peak <= URGENT_HELD);
    assert!(
        usage.oldest_urgent_ns > 1_000_000_000,
        "copies wait, and their age is known"
    );
    let said = starved.take_diagnostics();
    assert!(
        said.iter()
            .any(|d| d.message.contains("urgent copies already wait")),
        "{said:?}"
    );
}

#[test]
fn capture_time_survives_publication_and_stale_samples_stop() {
    let (mut a, mut b) = (transport(0), transport(1));
    let sample = Avatar {
        pose: pose(),
        velocity: [0.; 3],
        fix: fix(),
    };
    for (_, _, _, _, wire) in opportunity(&mut a, 5, |a, _| a.set_avatar_sample(sample, 10_000_000))
    {
        b.heard(&wire, 6 * TICK_NS);
    }
    assert!(drain(&mut b, 6 * TICK_NS)
        .iter()
        .any(|d| matches!(d, Delivery::Avatar(x) if x.sample.0 == 1_800_000_000_010_000)));
    for tick in [20, 190] {
        let sent = opportunity(&mut a, tick, |a, _| {
            if tick == 20 {
                a.clear_avatar()
            } else {
                a.set_avatar_sample(sample, 10_000_000)
            }
        });
        assert!(!sent.iter().any(|x| x.1 == MessageKind::State as i32));
    }
}

#[test]
fn a_delayed_copy_cannot_reopen_a_retired_volatile_window() {
    fn input(peer: &mut Transport, tick: u64) -> Vec<u8> {
        let sent = opportunity(peer, tick, |a, t| {
            a.send_input(t, t, pose(), fix()).unwrap();
        });
        sent.into_iter()
            .find(|(_, kind, _, copy, _)| *kind == MessageKind::Event as i32 && *copy == 0)
            .unwrap()
            .4
    }
    let (mut a, mut b, mut c) = (transport(0), transport(1), transport(0));
    let (old1, old2, new1, new2) = (
        input(&mut a, 1),
        input(&mut a, 10),
        input(&mut c, 120),
        input(&mut c, 130),
    );
    for (wire, tick, count) in [
        (&old1, 2, 1),
        (&old2, 11, 1),
        (&new1, 121, 1),
        (&old2, 122, 0),
        (&new2, 131, 1),
        (&new1, 132, 0),
    ] {
        b.heard(wire, tick * TICK_NS);
        assert_eq!(drain(&mut b, tick * TICK_NS).len(), count, "tick {tick}");
    }
}
