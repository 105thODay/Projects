//! A continuously running ar_net peer. See the crate README and the loopback example.
mod net;
mod worker;
pub use cot_draft::authority::{MarkerEdit, MarkerPoint};
pub type LobbyMap = std::collections::BTreeMap<MarkerId, ([f64; 4], Fix)>;
pub type Snapshot = std::collections::BTreeMap<MarkerId, MarkerEdit>;

/// A new private directory, or an existing store belonging to this session and UID.
#[derive(Clone, Debug)]
pub enum Store {
    Create(std::path::PathBuf),
    Resume(std::path::PathBuf),
}
use api::{
    Capabilities, Delivery, Diagnostic, Indication, LobbyStatus, MarkerId, MemberIndex, Refusal,
    Uid,
};
pub use ar_net::{
    api,
    transport::{Avatar, Fix},
};
use std::{
    collections::VecDeque,
    io,
    net::{Ipv4Addr, SocketAddrV4},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Fixed mode is for assigned roster indices. Lobby is the 2–8 person single-group profile.
#[derive(Clone, Debug)]
pub enum Membership {
    Fixed {
        index: u32,
        players: u32,
    },
    Lobby {
        uid: Uid,
        leader: bool,
    },
    /// Prearranged durable roster. Map seat i to cell i modulo ceil(n / 8).
    Voting {
        index: usize,
        roster: Vec<Uid>,
        store: Store,
    },
}
#[derive(Clone, Debug)]
pub struct Config {
    pub session: u32,
    pub membership: Membership,
    pub interface: Ipv4Addr,
    pub group: SocketAddrV4,
    /// Optional fast multicast group for a fixed roster. The session group stays subscribed.
    pub cell: Option<Ipv4Addr>,
    pub multicast_loop: bool,
    /// Maximum datagrams processed before rechecking the next send deadline.
    pub batch: usize,
    pub pose_lifetime: Duration,
}
impl Config {
    /// Safe local default. Select an interface explicitly for a physical LAN.
    pub fn loopback(session: u32, port: u16, membership: Membership) -> Self {
        Self {
            session,
            membership,
            interface: Ipv4Addr::LOCALHOST,
            group: SocketAddrV4::new(Ipv4Addr::new(239, 251, 51, 1), port),
            cell: None,
            multicast_loop: true,
            batch: 1,
            pose_lifetime: Duration::from_millis(250),
        }
    }
    /// Assign a separate fast group for each cell of the voting roster.
    fn route_voters(&mut self) -> io::Result<()> {
        if let Membership::Voting {
            index, ref roster, ..
        } = self.membership
        {
            if !(5..=64).contains(&roster.len())
                || index >= roster.len()
                || roster
                    .iter()
                    .map(|u| u.0)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != roster.len()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "voting roster must contain 5..=64 distinct UIDs and the local seat",
                ));
            }
            let cells = roster.len().div_ceil(8);
            let mut ip = self.group.ip().octets();
            if ip[3] as usize + cells > 255 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "reserve enough multicast groups after the session address",
                ));
            }
            ip[3] += 1 + (index % cells) as u8;
            self.cell = Some(ip.into());
        }
        Ok(())
    }
    fn validate(&self) -> io::Result<()> {
        let fail = |msg| io::Error::new(io::ErrorKind::InvalidInput, msg);
        if !(1..=net::MAX_BATCH).contains(&self.batch) {
            return Err(fail("batch must be 1..=16"));
        }
        if self.pose_lifetime.is_zero() || self.pose_lifetime > Duration::from_secs(2) {
            return Err(fail("pose lifetime must be positive and at most 2 s"));
        }
        if !self.group.ip().is_multicast()
            || self.group.port() == 0
            || self.interface.is_multicast()
            || self
                .cell
                .is_some_and(|ip| !ip.is_multicast() || ip == *self.group.ip())
        {
            return Err(fail("invalid IPv4 multicast endpoint or interface"));
        }
        match self.membership {
            Membership::Fixed { index, players }
                if !(2..=64).contains(&players) || index >= players =>
            {
                Err(fail("invalid roster or index"))
            }
            Membership::Lobby { .. } if self.cell.is_some() => {
                Err(fail("single-group lobby cannot specify a cell"))
            }
            _ => Ok(()),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Command {
    Input { pose: api::Pose, fix: Fix },
    Admit(Uid),
    Start,
    Leave,
    Rejoin,
    Close,
    Place { pose: api::Pose, fix: Fix },
    Delete(MarkerId),
    RequestPoint(MarkerPoint),
    RequestTombstone(MarkerId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepted {
    Input(i64),
    Seat(MemberIndex),
    Marker(MarkerId),
    Control,
}
/// Admission by the local protocol. A successful call is not proof of remote receipt.
pub type Receipt = Receiver<Result<Accepted, Refusal>>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitError {
    Full,
    Stopped,
    Invalid,
    OutOfOrder,
}
struct Request {
    at: Instant,
    command: Command,
    reply: SyncSender<Result<Accepted, Refusal>>,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Metrics {
    pub ticks: u64,
    pub skipped_ticks: u64,
    pub worst_tick_late_ns: u64,
    pub received: u64,
    pub receive_batches: u64,
    pub largest_batch: usize,
    pub sent: u64,
    pub payload_bytes: u64,
    pub send_errors: u64,
    pub decode_errors: u64,
    pub peak_ledger_bits: u64,
    pub ledger_violations: u64,
    pub deferred: [u64; 4],
    pub pose_expirations: u64,
    pub output_drops: u64,
    pub protocol: api::Usage,
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Status {
    pub index: Option<MemberIndex>,
    pub present: u64,
    pub capabilities: Capabilities,
    pub lobby: Option<LobbyStatus>,
    pub authority: Option<api::AuthorityView>,
    pub pacing: Option<api::Pacing>,
    pub metrics: Metrics,
}
#[derive(Default, Debug)]
pub struct Frame {
    pub deliveries: Vec<Delivery>,
    pub indications: Vec<Indication>,
    pub diagnostics: Vec<Diagnostic>,
    pub status: Status,
    /// Live WXYZ orientations and geographic fixes in the single-group match. None while hidden or in another mode.
    pub lobby_map: Option<Arc<LobbyMap>>,
    /// Confirmed records including tombstones in voting mode only.
    pub markers: Option<Arc<Snapshot>>,
}
#[derive(Default)]
struct Mailbox {
    lobby_map: Option<Arc<LobbyMap>>,
    markers: Option<Arc<Snapshot>>,
    events: VecDeque<Delivery>,
    poses: std::collections::BTreeMap<MemberIndex, api::AvatarSample>,
    indications: VecDeque<Indication>,
    diagnostics: VecDeque<Diagnostic>,
    status: Status,
}
fn enqueue<T>(q: &mut VecDeque<T>, v: T, limit: usize) -> u64 {
    let full = q.len() >= limit;
    if full {
        q.pop_front();
    }
    q.push_back(v);
    u64::from(full)
}
impl Mailbox {
    fn deliver(&mut self, d: Delivery) -> u64 {
        match d {
            Delivery::Avatar(a) => {
                self.poses.insert(a.member, a);
                return 0;
            }
            Delivery::TrackEnded { member, .. } => {
                self.poses.remove(&member);
            }
            Delivery::Input(_) => {}
        }
        enqueue(&mut self.events, d, api::DELIVERIES_HELD)
    }
}
#[derive(Default)]
struct PoseSlot {
    sample: Option<(Instant, Avatar)>,
    lost_at: Option<Instant>,
}
#[derive(Default)]
struct Shared {
    mailbox: Mutex<Mailbox>,
    pose: Mutex<PoseSlot>,
    stop: AtomicBool,
}
pub struct Runtime {
    epoch: Instant,
    shared: Arc<Shared>,
    tx: SyncSender<Request>,
    worker: Option<JoinHandle<io::Result<Metrics>>>,
}
fn valid(p: api::Pose, f: Fix) -> bool {
    let norm = p.0[3..].iter().map(|v| v * v).sum::<f64>();
    p.0.iter().all(|n| n.is_finite())
        && (0.98..=1.02).contains(&norm)
        && (-90.0..=90.0).contains(&f.position.lat)
        && (-180.0..=180.0).contains(&f.position.lon)
        && f.position.hae.is_finite()
        && [f.ce, f.le].iter().all(|v| v.is_finite() && *v >= 0.0)
}
impl Runtime {
    pub fn start(mut config: Config) -> io::Result<Self> {
        config.route_voters()?;
        config.validate()?;

        let shared = Arc::new(Shared::default());
        let owner = shared.clone();
        let (tx, rx) = mpsc::sync_channel(64);
        let epoch = Instant::now();
        let utc = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_micros() as i64;
        let peer = worker::build(&config, utc)?;
        // The old process may have spent its whole allowance before it stopped.
        // Hold the store lock and do not even join the groups during this interval.
        if matches!(
            config.membership,
            Membership::Voting {
                store: Store::Resume(_),
                ..
            }
        ) {
            thread::sleep(Duration::from_secs(1));
        }
        let endpoint = net::Endpoint::open(&config)?;
        let worker = thread::Builder::new()
            .name("ar-runtime".into())
            .spawn(move || worker::run(config, endpoint, epoch, peer, owner, rx))?;
        Ok(Self {
            epoch,
            shared,
            tx,
            worker: Some(worker),
        })
    }
    pub fn elapsed(&self) -> Duration {
        self.epoch.elapsed()
    }
    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|h| !h.is_finished())
    }
    /// One local sample slot. Capture time must be on this host's Instant clock.
    pub fn publish(&self, captured: Instant, avatar: Avatar) -> Result<(), SubmitError> {
        if !self.running() {
            return Err(SubmitError::Stopped);
        }
        if captured < self.epoch
            || captured > Instant::now()
            || !valid(avatar.pose, avatar.fix)
            || !avatar.velocity.iter().all(|v| v.is_finite())
        {
            return Err(SubmitError::Invalid);
        }
        let mut slot = self.shared.pose.lock().unwrap();
        if slot.lost_at.is_some_and(|t| captured <= t)
            || slot.sample.is_some_and(|(at, _)| at >= captured)
        {
            return Err(SubmitError::OutOfOrder);
        }
        slot.sample = Some((captured, avatar));
        Ok(())
    }
    pub fn tracking_lost(&self) {
        let mut slot = self.shared.pose.lock().unwrap();
        slot.sample = None;
        slot.lost_at = Some(Instant::now());
    }
    /// Submits without waiting for a send opportunity. Check the receipt with try_recv().
    pub fn submit(&self, command: Command) -> Result<Receipt, SubmitError> {
        if let Command::Input { pose, fix } | Command::Place { pose, fix } = command {
            if !valid(pose, fix) {
                return Err(SubmitError::Invalid);
            }
        }
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx
            .try_send(Request {
                command,
                at: Instant::now(),
                reply,
            })
            .map_err(|e| match e {
                TrySendError::Full(_) => SubmitError::Full,
                TrySendError::Disconnected(_) => SubmitError::Stopped,
            })?;
        Ok(rx)
    }
    pub fn status(&self) -> Status {
        self.shared.mailbox.lock().unwrap().status
    }
    /// Reuse the renderer's buffers. Each drain replaces the previous frame.
    pub fn drain(&self, frame: &mut Frame) {
        frame.deliveries.clear();
        frame.indications.clear();
        frame.diagnostics.clear();
        let mut m = self.shared.mailbox.lock().unwrap();
        frame.status = m.status;
        frame.lobby_map = m.lobby_map.clone();
        frame.markers = m.markers.clone();
        frame.deliveries.extend(m.events.drain(..));
        frame.deliveries.extend(
            std::mem::take(&mut m.poses)
                .into_values()
                .map(Delivery::Avatar),
        );
        frame.indications.extend(m.indications.drain(..));
        frame.diagnostics.extend(m.diagnostics.drain(..));
    }
    fn stop(&mut self) -> io::Result<Metrics> {
        self.shared.stop.store(true, Ordering::Release);
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("ar_runtime worker panicked"))?
    }
    /// Stops local I/O. Issue Leave or Close separately when departing the session.
    pub fn shutdown(mut self) -> io::Result<Metrics> {
        self.stop()
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.stop();
        }
    }
}

#[test]
fn bounded_output_counts_evictions() {
    let mut q = VecDeque::new();
    assert_eq!(
        enqueue(&mut q, 1, 2) + enqueue(&mut q, 2, 2) + enqueue(&mut q, 3, 2),
        1
    );
    assert_eq!(q, [2, 3]);
}

#[cfg(test)]
mod resilience;
