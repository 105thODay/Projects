use super::*;
use api::{AdmissionPolicy, Profile};
use ar_net::{
    session::{Session, SessionConfig},
    transport::{Trace, Transport, TransportConfig},
};

const SECOND: u64 = 1_000_000_000;
const HZ: u64 = 90;
fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}
fn tick(k: u64) -> u64 {
    k / HZ * SECOND + (k % HZ) * SECOND / HZ
}
fn next_tick(t: u64) -> u64 {
    t / SECOND * HZ + ((t % SECOND + 1) * HZ).div_ceil(SECOND)
}

// A durable peer can run for 24 hours between clean restarts. Stop before reusing an ID.
const RESERVED_TICKS: u64 = 24 * 3600 * HZ;
pub(super) fn build(c: &Config, utc: i64) -> io::Result<Transport> {
    let mut first_state_sequence = 0;
    let (participants, index, uid, session) = match c.membership {
        Membership::Fixed { players, index } => {
            (players as usize, Some(index as i32), String::new(), None)
        }
        Membership::Voting {
            index,
            ref roster,
            ref store,
        } => {
            use ar_net::session::Startup;
            let uid = format!("{:08x}", roster[index].0);
            let cfg = SessionConfig {
                session: c.session,
                uid: uid.clone(),
                leader: index == 0,
                capacity: roster.len() as u32,
                marker_cap: api::MARKER_CAP,
                catchup_bps: 24000.,
                catchup_window_ns: 200_000_000,
                end_us: i64::MAX,
            };
            let (dir, mode, now) = match store {
                Store::Create(d) => (d, Startup::Create, 0),
                Store::Resume(d) => (d, Startup::Resume, SECOND),
            };
            let mut s = Session::shared_objects(
                cfg,
                utc,
                roster,
                now,
                dir,
                mode,
                roster.len().div_ceil(8) as u8,
            )?;
            first_state_sequence = s.reserve_state_sequences(RESERVED_TICKS as i64)?;
            (64, None, uid, Some(s))
        }
        Membership::Lobby { uid, leader } => {
            let name = format!("{:08x}", uid.0);
            let cfg = SessionConfig {
                session: c.session,
                uid: name.clone(),
                leader,
                capacity: 8,
                marker_cap: api::MARKER_CAP,
                catchup_bps: 24000.0,
                catchup_window_ns: 200_000_000,
                end_us: i64::MAX,
            };
            let mut s = Session::lobby(cfg, utc);
            if !leader {
                s.request_join(0).expect("fresh session");
            }
            (64, None, name, Some(s))
        }
    };
    let cfg = TransportConfig {
        participants,
        session_seed: c.session as u64,
        fixed_index: index,
        uid,
        utc_base_us: utc,
        state_hz: 15.,
        summary_hz: 3.,
        session_hz: 3.,
        cells: c.cell.is_some(),
        copies: 3,
        calibration_period_ns: 10 * SECOND,
        limit_bits: 200_000,
        urgent_reserve_bits: 86_184,
        repair_share_bits: 32_000,
        overhead_bytes: 56,
        max_events_per_s: 7,
        first_state_sequence,
        authority_headroom: matches!(c.membership, Membership::Voting { .. })
            .then_some((12000, 2500)),
    };
    let mut tr = Transport::new(cfg, session);
    tr.set_trace_detail(false);
    Ok(tr)
}
fn control(t: &mut Transport, c: Command, at: u64, now: u64) -> Result<Accepted, Refusal> {
    match c {
        Command::Input { pose, fix } => t.send_input(at, now, pose, fix).map(Accepted::Input),
        Command::Place { pose, fix } => t.place_marker(at, now, pose, fix).map(Accepted::Marker),
        Command::Delete(m) => t.delete_marker(m, now).map(|_| Accepted::Control),
        _ => t
            .session_call(|s, out| {
                match c {
                    Command::RequestPoint(p) => return s.request_marker(p).map(Accepted::Marker),
                    Command::RequestTombstone(id) => s.request_tombstone(id)?,
                    Command::Admit(uid) => {
                        return s.admit_join(uid, None, now, out).map(Accepted::Seat)
                    }
                    Command::Start => {
                        s.start_match(Profile::SingleGroup, AdmissionPolicy::Closed, now, out)?
                    }
                    Command::Rejoin => s.request_join(now)?,
                    Command::Close => s.close_session(now, out)?,
                    Command::Leave => s.leave_session()?,
                    _ => unreachable!(),
                }
                Ok(Accepted::Control)
            })
            .unwrap_or(Err(Refusal::NotMember)),
    }
}

struct Owner {
    epoch: Instant,
    peer: Transport,
    shared: Arc<Shared>,
    metrics: Metrics,
    scratch: Vec<Delivery>,
    tracked: bool,
    all: u64,
}
impl Owner {
    fn publish(&mut self, refresh: bool) {
        let now = ns(self.epoch.elapsed());
        let t = &mut self.peer;
        t.take_deliveries(now, &mut self.scratch);
        let indications = t.take_indications();
        let diagnostics = t.take_diagnostics();
        let pacing = refresh.then(|| t.pacing(now));
        let mut out = self.shared.mailbox.lock().unwrap();
        let mut dropped = 0;
        for d in self.scratch.drain(..) {
            dropped += out.deliver(d)
        }
        for i in indications {
            dropped += enqueue(&mut out.indications, i, 256)
        }
        for d in diagnostics {
            dropped += enqueue(&mut out.diagnostics, d, api::DIAGNOSTICS_HELD)
        }
        let m = &mut self.metrics;
        m.output_drops += dropped;
        m.decode_errors = t.stats.decode_failures;
        if refresh {
            m.peak_ledger_bits = t.ledger().max_total;
            m.ledger_violations = t.ledger().violations;
            m.deferred = t.stats.deferred;
            m.protocol = t.usage(now);
            out.status.pacing = pacing;
        }
        out.status.metrics = *m;
        out.status.index = t.index().map(|x| MemberIndex(x as u32));
        if let Some(s) = t.session() {
            out.status.authority = s.authority(now);
            if !s.capabilities().show_markers {
                out.lobby_map = None;
                out.markers = None;
            } else if refresh || !out.status.capabilities.show_markers {
                // Single-group marker IDs are immutable. Only decode when the set changes.
                if out.status.authority.is_none() {
                    let ids = s.live_markers();
                    if !out
                        .lobby_map
                        .as_ref()
                        .is_some_and(|m| m.keys().eq(ids.iter()))
                    {
                        let map: Option<LobbyMap> = ids
                            .into_iter()
                            .map(|id| t.marker_location(id).map(|pose| (id, pose)))
                            .collect();
                        out.lobby_map = map.map(Arc::new);
                    }
                }
                let confirmed = s.shared_snapshot();
                if confirmed != out.markers.as_deref() {
                    out.markers = confirmed.cloned().map(Arc::new);
                }
            }
            out.status.present = s.present_mask();
            out.status.capabilities = s.capabilities();
            out.status.lobby = s.lobby_status(now);
        } else {
            out.status.present = self.all;
            out.status.capabilities = Capabilities {
                publish_pose: true,
                send_input: true,
                ..Default::default()
            };
        }
    }
    fn opportunity(
        &mut self,
        c: &Config,
        s: &net::Endpoint,
        commands: &Receiver<Request>,
    ) -> io::Result<()> {
        let latest = self.shared.pose.lock().unwrap().sample;
        let now = Instant::now();
        let t = ns(now.duration_since(self.epoch));
        let tr = &mut self.peer;
        if self.metrics.ticks >= RESERVED_TICKS && matches!(c.membership, Membership::Voting { .. })
        {
            return Err(io::Error::other(
                "end of durable sequence reservation, resume the store",
            ));
        }
        let mut fresh = false;
        if let Some((captured, avatar)) = latest {
            if now.duration_since(captured) <= c.pose_lifetime {
                tr.set_avatar_sample(avatar, ns(captured.duration_since(self.epoch)));
                fresh = true;
            } else if self.tracked {
                self.metrics.pose_expirations += 1
            }
        }
        if !fresh {
            tr.clear_avatar()
        }
        self.tracked = fresh;
        tr.begin(t);
        // Bound application work even if another thread continuously enqueues requests.
        for request in commands.try_iter().take(16) {
            let now = ns(self.epoch.elapsed());
            let at = ns(request.at.duration_since(self.epoch));
            let reply = control(tr, request.command, at, now);
            let _ = request.reply.try_send(reply);
        }
        if let Some(err) = tr.session().and_then(Session::storage_error) {
            return Err(io::Error::other(err.to_string()));
        }
        tr.finish(ns(self.epoch.elapsed()));
        self.metrics.ticks += 1;
        for record in tr.take_trace() {
            if let Trace::Sent { wire, to_cell, .. } = record {
                match s.send(&wire, to_cell, &mut self.metrics) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        self.metrics.send_errors += 1
                    }
                    Err(err) => return Err(err),
                }
            }
        }
        self.publish(true);
        Ok(())
    }
}
pub(super) fn run(
    c: Config,
    mut socket: net::Endpoint,
    epoch: Instant,
    peer: Transport,
    shared: Arc<Shared>,
    commands: Receiver<Request>,
) -> io::Result<Metrics> {
    let all = match c.membership {
        Membership::Fixed { players, .. } => u64::MAX >> (64 - players),
        _ => 0,
    };
    let mut owner = Owner {
        epoch,
        peer,
        shared,
        metrics: Metrics::default(),
        scratch: Vec::with_capacity(320),
        tracked: false,
        all,
    };
    let mut k = ns(epoch.elapsed()) / SECOND * HZ;
    while !owner.shared.stop.load(Ordering::Acquire) {
        let due = tick(k);
        let now = ns(epoch.elapsed());
        if now >= due {
            owner.metrics.worst_tick_late_ns = owner.metrics.worst_tick_late_ns.max(now - due);
            owner.opportunity(&c, &socket, &commands)?;
            // Skip expired deadlines. Never run a catch-up loop after a scheduler stall.
            let next = next_tick(ns(epoch.elapsed()));
            owner.metrics.skipped_ticks += next.saturating_sub(k + 1);
            k = next;
        } else {
            let count = socket.receive(epoch + Duration::from_nanos(due))?;
            if count == 0 {
                continue;
            }
            let at = ns(epoch.elapsed());
            owner.metrics.receive_batches += 1;
            owner.metrics.largest_batch = owner.metrics.largest_batch.max(count);
            owner.metrics.received += count as u64;
            for i in 0..count {
                owner.peer.heard(socket.packet(i), at)
            }
            owner.publish(false);
        }
    }
    Ok(owner.metrics)
}

#[test]
fn clock_does_not_drift_or_replay_missed_ticks() {
    assert_eq!(tick(90), SECOND);
    for k in 0..10000 {
        assert_eq!(next_tick(tick(k)), k + 1);
        assert_eq!(next_tick(tick(k + 1) - 1), k + 1);
    }
}
