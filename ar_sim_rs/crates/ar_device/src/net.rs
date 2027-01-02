//! L4 live traffic per the Network Layer ICD, over UDP multicast between phones, with L5
//! sessions on top when asked.
//!
//! Each device runs one process around one `ar_net::transport::Transport`, which holds the
//! whole protocol: avatar state, summaries, calibration, urgent events in three copies,
//! repair, the ledger and the session. This program owns what the library does not: the
//! socket, the 90 Hz send clock, the receive thread, and the logs. It also plays the
//! person: it moves the avatar, makes inputs, places and deletes markers, and issues the
//! session calls on a schedule.
//!
//! Two modes:
//!
//!   fixed     `id=<i> n=<n>`: every device holds its index from the start; no L5 messages.
//!             The preflight and the qualification multicast check use it.
//!   session   `role=leader|member uid=<8 hex> session=<8 hex>`: L5 per `ar_net::session`. Members
//!             join (at `join_at_s`), are admitted, catch up and then send.
//!             Persistent runs use voter_dir=, voter_start=create|resume and input_hz=0.
//!             shared_objects=1 adds durable marker_at_s / delete_at_s one-shot requests.
//!             replace_voters=1 enables guarded seat changes in new persistent sessions.
//!             Optional succession= lists at least five comma-separated UIDs in roster order.
//!             Members can rejoin (`leave_at_s`, `rejoin_at_s`); the leader closes at `close_at_s`.
//!
//! Two CSV logs per device, for offline analysis on the host (clock offsets between phones
//! are estimated there from matched send and receive times, so no clock sync is needed):
//!
//!   tx_<id>.csv   S,t_ns,class,kind,seq,copy,bytes,encode_ns,hash   a frame sent
//!                 E,t_ns,seq,encode_ns                               an event's input onset
//!                 D,t_ns,class,kind,seq                              a frame the ledger deferred or dropped
//!                 F,t_ns,error                                       a send that failed
//!                 L,t_ns,what,a,b,c                                  an L5 occurrence (ar_net::session)
//!   rx_<id>.csv   R,t_ns,sender,owner,kind,seq,bytes,decode_ns,ok,hash,disposition
//!                 B,t_ns,bytes                                       dropped by an emulated blackout
//!
//! t_ns counts from the process start on the monotonic clock. `kind` is the codec's integer
//! code (0 to 5) or a draft kind (10 record, 11 join request, 12 barrier, 13 catch-up request,
//! 14 marker delete, 15 authority). Disposition: 1 applied, 2 heard before admission, 3 sender not a member.
//! In session mode the log files are named by the session's `log_id`, not the roster index.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use socket2::{Domain, Protocol, Socket, Type};

use crate::Args;
use ar_net::api::{Indication, Pose, Position, Refusal, Uid};
use ar_net::ledger::Class;
use ar_net::session::{Session, SessionConfig, Startup};
use ar_net::transport::{fnv1a, Avatar, Fix, Trace, Transport, TransportConfig};

/// Roster indices a session can issue; indices are never reused (R16).
const SESSION_INDEX_SPACE: usize = 64;

struct SessionArgs {
    replace: bool,
    marker_at: Option<u64>,
    delete_at: Option<u64>,
    objects: bool,
    succession: Option<Vec<Uid>>,
    storage: Option<(std::path::PathBuf, Startup)>,
    leader: bool,
    uid: String,
    session: u32,
    log_id: i32,
    capacity: u32,
    marker_cap: usize,
    join_at_ns: u64,
    leave_at_ns: Option<u64>,
    rejoin_at_ns: Option<u64>,
    close_at_ns: Option<u64>,
    catchup_window_ns: u64,
}

enum Mode {
    Fixed { id: i32, n: usize },
    Session(SessionArgs),
}

struct Config {
    mode: Mode,
    group: SocketAddrV4,
    iface: Ipv4Addr,
    multicast_loop: bool,
    duration_ns: u64,
    warmup_ns: u64,
    state_hz: f64,
    summary_hz: f64,
    /// Cells (ICD section 14): 0 = one group. With cells, avatar state goes to the cell's own
    /// group at `state_hz` and to the session group at `session_hz`; all else goes to the session group.
    cells: u32,
    cell: u32,
    session_hz: f64,
    opportunity_hz: f64,
    input_hz: f64,
    marker_hz: f64,
    delete_hz: f64,
    copies: u32,
    calibration_period_ns: u64,
    catchup_bps: f64,
    blackout_ns: u64,
    blackout_every_ns: u64,
    limit_bits: u64,
    urgent_reserve_bits: u64,
    repair_share_bits: u64,
    overhead_bytes: u64,
    max_events_per_s: usize,
    seed: u64,
    session_seed: u64,
    out: std::path::PathBuf,
}

fn seconds_ns(seconds: f64) -> u64 {
    (seconds * 1e9).round().max(0.0) as u64
}

fn optional_ns(seconds: f64) -> Option<u64> {
    (seconds >= 0.0).then(|| seconds_ns(seconds))
}

fn hex8(text: &str, what: &str) -> Result<u32, String> {
    if text.len() != 8 {
        return Err(format!("{what} must be 8 hex digits"));
    }
    u32::from_str_radix(text, 16).map_err(|_| format!("{what} must be 8 hex digits"))
}

impl Config {
    fn from_args(args: &Args) -> Result<Config, String> {
        let group: SocketAddrV4 = args
            .text("group", "239.255.82.6:18206")
            .parse()
            .map_err(|_| "group must be a.b.c.d:port")?;
        if !group.ip().is_multicast() {
            return Err(format!("{} is not a multicast address", group.ip()));
        }
        let iface: Ipv4Addr = args
            .text("iface", "0.0.0.0")
            .parse()
            .map_err(|_| "iface must be an IPv4 address")?;
        let role = args.text("role", "");
        let duration_ns = seconds_ns(args.number("duration_s", 60.0)?);
        let mode = if role.is_empty() {
            let id: i32 = args.number("id", -1)?;
            let n: usize = args.number("n", 0)?;
            if n < 2 || id < 0 || id as usize >= n {
                return Err(
                    "fixed mode needs n >= 2 and 0 <= id < n (or give role= for a session)".into(),
                );
            }
            Mode::Fixed { id, n }
        } else {
            if role != "leader" && role != "member" {
                return Err("role must be leader or member".into());
            }
            let uid = args.text("uid", "");
            hex8(&uid, "uid")?;
            let session = hex8(&args.text("session", ""), "session")?;
            let close_at = args.number("close_at_s", -1.0)?;
            let initial = args.text("succession", "");
            let succession = if initial.is_empty() {
                None
            } else {
                Some(
                    initial
                        .split(',')
                        .map(|uid| hex8(uid, "succession UID").map(Uid))
                        .collect::<Result<Vec<_>, _>>()?,
                )
            };
            let dir = args.text("voter_dir", "");
            let startup = args.text("voter_start", "");
            let storage = match (dir.is_empty(), startup.as_str(), succession.is_some()) {
                (true, "", _) => None,
                (false, "create", true) => Some((dir.into(), Startup::Create)),
                (false, "resume", true) => Some((dir.into(), Startup::Resume)),
                _ => {
                    return Err(
                        "supply succession=, voter_dir= and voter_start=create|resume together"
                            .into(),
                    )
                }
            };
            let replace = match args.number::<u8>("replace_voters", 0)? {
                0 => false,
                1 if storage.is_some() => true,
                _ => return Err("replace_voters=1 needs durable voting".into()),
            };
            let objects = match args.number::<u8>("shared_objects", 0)? {
                0 => false,
                1 if replace => true,
                _ => return Err("shared_objects=1 needs replace_voters=1".into()),
            };
            let marker_at = optional_ns(args.number("marker_at_s", -1.0)?);
            let delete_at = optional_ns(args.number("delete_at_s", -1.0)?);
            if !objects && (marker_at.is_some() || delete_at.is_some()) {
                return Err("one-shot markers need shared_objects=1".into());
            }
            Mode::Session(SessionArgs {
                objects,
                marker_at,
                delete_at,
                replace,
                storage,
                succession,
                leader: role == "leader",
                uid,
                session,
                log_id: args.number("log_id", 0)?,
                capacity: args.number("capacity", 8)?,
                marker_cap: args.number("marker_cap", 50)?,
                join_at_ns: seconds_ns(args.number("join_at_s", 0.0)?),
                leave_at_ns: optional_ns(args.number("leave_at_s", -1.0)?),
                rejoin_at_ns: optional_ns(args.number("rejoin_at_s", -1.0)?),
                close_at_ns: optional_ns(close_at),
                catchup_window_ns: seconds_ns(args.number("catchup_window_s", 10.0)?),
            })
        };
        let cells: u32 = args.number("cells", 0)?;
        if let Mode::Session(s) = &mode {
            if s.replace && !(1..=8).contains(&cells) {
                return Err("replacement needs cells=1..8".into());
            }
        }
        let default_cell = match &mode {
            Mode::Fixed { id, n } if cells > 0 => (*id as u32) / ((*n as u32 / cells).max(1)),
            _ => 0,
        };
        let cell: u32 = args.number("cell", default_cell)?;
        if let Mode::Session(s) = &mode {
            if s.replace
                && s.succession
                    .as_ref()
                    .unwrap()
                    .iter()
                    .position(|u| u.0 == u32::from_str_radix(&s.uid, 16).unwrap())
                    .is_none_or(|i| i % cells as usize != cell as usize)
            {
                return Err("replacement requires cell = roster index modulo cells".into());
            }
        }
        if cells > 0 && (cell >= cells || u32::from(group.ip().octets()[3]) + cells > 255) {
            return Err("cell must be below cells, and the cell groups must fit above the session group's last octet".into());
        }
        let config = Config {
            mode,
            group,
            iface,
            multicast_loop: args.number::<u8>("loop", 0)? != 0,
            duration_ns,
            warmup_ns: seconds_ns(args.number("warmup_s", 5.0)?),
            state_hz: args.number("state_hz", 15.0)?,
            summary_hz: args.number("summary_hz", 3.0)?,
            cells,
            cell,
            session_hz: args.number("session_hz", 3.0)?,
            opportunity_hz: args.number("opportunity_hz", 90.0)?,
            input_hz: args.number("input_hz", 1.0)?,
            marker_hz: args.number("marker_hz", 0.0)?,
            delete_hz: args.number("delete_hz", 0.0)?,
            copies: args.number("copies", 3)?,
            calibration_period_ns: seconds_ns(args.number("calibration_period_s", 10.0)?),
            catchup_bps: args.number::<f64>("catchup_kbps", 24.0)? * 1000.0,
            blackout_ns: seconds_ns(args.number::<f64>("blackout_ms", 0.0)? / 1000.0),
            blackout_every_ns: seconds_ns(args.number("blackout_every_s", 10.0)?),
            limit_bits: args.number("limit_bits", 200_000)?,
            urgent_reserve_bits: args.number("urgent_reserve_bits", 86_184)?,
            repair_share_bits: args.number("repair_share_bits", 32_000)?,
            overhead_bytes: args.number("overhead_bytes", 56)?,
            max_events_per_s: args.number("max_events_per_s", 7)?,
            seed: args.number("seed", 1)?,
            session_seed: args.number("session_seed", 20_261_117)?,
            out: args.text("out", ".").into(),
        };
        args.finish()?;
        for (name, value) in [
            ("state_hz", config.state_hz),
            ("summary_hz", config.summary_hz),
            ("opportunity_hz", config.opportunity_hz),
            ("session_hz", config.session_hz),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("{name} must be positive"));
            }
        }
        if config.copies == 0 || config.catchup_bps <= 0.0 {
            return Err("copies and catchup_kbps must be positive".into());
        }
        if config.input_hz < 0.0 || config.marker_hz < 0.0 || config.delete_hz < 0.0 {
            return Err("input_hz, marker_hz and delete_hz must not be negative".into());
        }
        if matches!(&config.mode, Mode::Session(s) if s.storage.is_some())
            && (config.input_hz != 0.0 || config.marker_hz != 0.0 || config.delete_hz != 0.0)
        {
            return Err("durable voter runs require input_hz=0 marker_hz=0 delete_hz=0 (event and marker recovery are separate)".into());
        }
        Ok(config)
    }

    /// The number the log files carry: the fixed id, or the session's log id.
    fn log_id(&self) -> i32 {
        match &self.mode {
            Mode::Fixed { id, .. } => *id,
            Mode::Session(s) => s.log_id,
        }
    }

    /// Roster size the codec is built for.
    fn participants(&self) -> usize {
        match &self.mode {
            Mode::Fixed { n, .. } => *n,
            Mode::Session(_) => SESSION_INDEX_SPACE,
        }
    }
}

/// splitmix64: a small, seedable generator for arrival times and choices.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Exponential gap in nanoseconds for a Poisson rate in events per second.
    fn exponential_ns(&mut self, rate_hz: f64) -> u64 {
        if rate_hz <= 0.0 {
            return u64::MAX / 4;
        }
        let unit = ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        seconds_ns(-unit.ln() / rate_hz)
    }
}

/// The cell's own multicast group: the session group's address with the last octet raised by
/// one plus the cell index, on the same port.
fn cell_group(config: &Config) -> Option<SocketAddrV4> {
    (config.cells > 0).then(|| {
        let [a, b, c, d] = config.group.ip().octets();
        SocketAddrV4::new(
            Ipv4Addr::new(a, b, c, d + 1 + config.cell as u8),
            config.group.port(),
        )
    })
}

fn open_socket(config: &Config) -> Result<UdpSocket, String> {
    let fail = |what: &str, error: std::io::Error| format!("{what}: {error}");
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .map_err(|e| fail("socket", e))?;
    socket
        .set_reuse_address(true)
        .map_err(|e| fail("SO_REUSEADDR", e))?;
    #[cfg(unix)]
    socket
        .set_reuse_port(true)
        .map_err(|e| fail("SO_REUSEPORT", e))?;
    socket
        .set_recv_buffer_size(1 << 20)
        .map_err(|e| fail("SO_RCVBUF", e))?;
    // Deliver only the groups this socket joined. Linux otherwise hands a socket bound to the
    // port every group any socket on the host has joined, which would defeat the cells when
    // several devices share one host. socket2 does not offer the option on Android; a phone
    // runs one device, so no other socket there joins another cell's group.
    #[cfg(target_os = "linux")]
    socket
        .set_multicast_all_v4(false)
        .map_err(|e| fail("IP_MULTICAST_ALL", e))?;
    let bind = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, config.group.port());
    socket.bind(&bind.into()).map_err(|e| fail("bind", e))?;
    socket
        .join_multicast_v4(config.group.ip(), &config.iface)
        .map_err(|e| fail("join group", e))?;
    if let Some(cell) = cell_group(config) {
        socket
            .join_multicast_v4(cell.ip(), &config.iface)
            .map_err(|e| fail("join cell group", e))?;
    }
    if !config.iface.is_unspecified() {
        socket
            .set_multicast_if_v4(&config.iface)
            .map_err(|e| fail("IP_MULTICAST_IF", e))?;
    }
    socket
        .set_multicast_loop_v4(config.multicast_loop)
        .map_err(|e| fail("IP_MULTICAST_LOOP", e))?;
    socket.set_multicast_ttl_v4(1).map_err(|e| fail("TTL", e))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| fail("SO_RCVTIMEO", e))?;
    Ok(socket.into())
}

/// CPU time this process has used, all threads, from the kernel's scheduler statistics.
fn cpu_ns() -> Option<u64> {
    let mut total = 0u64;
    for entry in std::fs::read_dir("/proc/self/task").ok()? {
        let stat = std::fs::read_to_string(entry.ok()?.path().join("schedstat")).ok()?;
        total += stat.split_whitespace().next()?.parse::<u64>().ok()?;
    }
    Some(total)
}

/// What the receive thread hands the send loop.
enum Heard {
    Frame {
        wire: Vec<u8>,
        t_ns: u64,
    },
    /// A datagram dropped by the emulated blackout.
    Blackout {
        bytes: usize,
        t_ns: u64,
    },
}

/// The receive thread: stamps each datagram with its arrival time and passes it on, less
/// those an emulated blackout drops (`blackout`: its length, its period, the warm-up).
fn receive(
    socket: UdpSocket,
    start: Instant,
    blackout: (u64, u64, u64),
    stop: Arc<AtomicBool>,
    heard: mpsc::Sender<Heard>,
) -> std::io::Result<()> {
    let (blackout_ns, every_ns, warmup_ns) = blackout;
    let mut buffer = vec![0u8; 2048];
    while !stop.load(Ordering::Relaxed) {
        let bytes = match socket.recv_from(&mut buffer) {
            Ok((bytes, _)) => bytes,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(error) => return Err(error),
        };
        let t_ns = start.elapsed().as_nanos() as u64;
        let dark =
            blackout_ns > 0 && t_ns >= warmup_ns && (t_ns - warmup_ns) % every_ns < blackout_ns;
        let _ = heard.send(match dark {
            true => Heard::Blackout { bytes, t_ns },
            false => Heard::Frame {
                wire: buffer[..bytes].to_vec(),
                t_ns,
            },
        });
    }
    Ok(())
}

/// The socket and the two logs: everything the transport's trace turns into.
struct Wire {
    socket: UdpSocket,
    group: SocketAddr,
    cell_group: Option<SocketAddr>,
    tx: BufWriter<File>,
    rx: BufWriter<File>,
    send_failures: u64,
}

impl Wire {
    /// Sends what the transport sent and logs everything it did, in order.
    fn put(&mut self, transport: &mut Transport) -> std::io::Result<()> {
        for record in transport.take_trace() {
            match record {
                Trace::Sent {
                    t_ns,
                    class,
                    kind,
                    sequence,
                    copy,
                    wire,
                    encode_ns,
                    to_cell,
                } => {
                    let to = match self.cell_group {
                        Some(cell) if to_cell => cell,
                        _ => self.group,
                    };
                    if let Err(error) = self.socket.send_to(&wire, to) {
                        self.send_failures += 1;
                        writeln!(self.tx, "F,{t_ns},{error}")?;
                    }
                    writeln!(
                        self.tx,
                        "S,{t_ns},{},{kind},{sequence},{copy},{},{encode_ns},{:016x}",
                        class.name(),
                        wire.len(),
                        fnv1a(&wire)
                    )?;
                }
                Trace::Deferred {
                    t_ns,
                    class,
                    kind,
                    sequence,
                } => writeln!(self.tx, "D,{t_ns},{},{kind},{sequence}", class.name())?,
                Trace::Input {
                    onset_ns,
                    sequence,
                    encode_ns,
                } => writeln!(self.tx, "E,{onset_ns},{sequence},{encode_ns}")?,
                Trace::Note {
                    t_ns,
                    what,
                    a,
                    b,
                    c,
                } => writeln!(self.tx, "L,{t_ns},{what},{a},{b},{c}")?,
                Trace::Received {
                    t_ns,
                    sender,
                    owner,
                    kind,
                    sequence,
                    bytes,
                    decode_ns,
                    hash,
                    disposition,
                } => writeln!(
                    self.rx,
                    "R,{t_ns},{sender},{owner},{kind},{sequence},{bytes},{decode_ns},{},{hash:016x},{disposition}",
                    u8::from(disposition != 0)
                )?,
            }
        }
        Ok(())
    }
}

/// Why the session refused the call just made: the library's own words for the developer.
fn why(session: &mut Session) -> String {
    match session.take_diagnostics().pop() {
        Some(diagnostic) => diagnostic.to_string(),
        None => "the session refused a call and gave no reason".to_string(),
    }
}

/// The avatar the harness moves: a slow circle, offset by the roster index.
fn avatar(t_ns: u64, index: i32) -> Avatar {
    let phase = t_ns as f64 * 1e-9;
    Avatar {
        pose: Pose([
            10.0 + 2.0 * phase.sin() + f64::from(index),
            -7.6543 + phase.cos(),
            1.6123,
            0.965_925_8,
            0.012_345_7,
            -0.003_456_7,
            0.258_819_0,
        ]),
        velocity: [2.0 * phase.cos(), -phase.sin(), 0.012],
        fix: Fix {
            position: Position {
                lat: 35.012_276_6,
                lon: -116.456_653_5,
                hae: 713.9,
            },
            ce: 1.5,
            le: 2.0,
        },
    }
}

/// Where the harness's inputs and markers land.
fn placement(index: i32) -> (Pose, Fix) {
    let pose = Pose([0.0, 0.0, 0.0, 0.923_879_5, 0.0, 0.0, 0.382_683_4]);
    let fix = Fix {
        position: Position {
            lat: 35.012_481_1 + 1e-6 * f64::from(index),
            lon: -116.456_610_2,
            hae: 713.3,
        },
        ce: 1.5,
        le: 2.0,
    };
    (pose, fix)
}

pub fn run(args: &Args) -> Result<(), String> {
    let config = Config::from_args(args)?;
    std::fs::create_dir_all(&config.out).map_err(|e| format!("{}: {e}", config.out.display()))?;
    let log_id = config.log_id();
    let open_log = |name: String| -> Result<BufWriter<File>, String> {
        let path = config.out.join(name);
        File::create(&path)
            .map(|file| BufWriter::with_capacity(1 << 20, file))
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    let resuming =
        matches!(&config.mode, Mode::Session(s) if matches!(s.storage, Some((_,Startup::Resume))));
    let start = Instant::now();
    let utc_base_us = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0);

    // The schedule of HICD calls this device issues: the harness plays the person.
    let (mut join_at, mut leave_at, mut rejoin_at, mut close_at) = match &config.mode {
        Mode::Session(s) if s.succession.is_some() => (
            // A resume must not automatically undo a persisted leave or closed session.
            if s.storage.is_some() {
                None
            } else {
                Some(s.join_at_ns)
            },
            s.leave_at_ns,
            s.rejoin_at_ns,
            s.close_at_ns,
        ),
        Mode::Session(s) if s.leader => (None, None, None, s.close_at_ns),
        Mode::Session(s) => (Some(s.join_at_ns), s.leave_at_ns, s.rejoin_at_ns, None),
        Mode::Fixed { .. } => (None, None, None, None),
    };
    let mut indications: BTreeMap<&'static str, u64> = Default::default();
    let mut session = match &config.mode {
        Mode::Fixed { .. } => None,
        Mode::Session(s) => {
            let cfg = SessionConfig {
                session: s.session,
                uid: s.uid.clone(),
                leader: s.leader,
                capacity: s.capacity,
                marker_cap: s.marker_cap,
                catchup_bps: config.catchup_bps,
                catchup_window_ns: s.catchup_window_ns,
                end_us: utc_base_us + (config.duration_ns / 1000) as i64,
            };
            Some(if let Some((dir, startup)) = &s.storage {
                let now = if resuming { 1_000_000_000 } else { 0 };
                let initial = s.succession.as_deref().unwrap();
                let cells = config.cells as u8;
                if s.objects {
                    Session::shared_objects(cfg, utc_base_us, initial, now, dir, *startup, cells)
                } else if s.replace {
                    Session::rotating_succession(
                        cfg,
                        utc_base_us,
                        initial,
                        now,
                        dir,
                        *startup,
                        cells,
                    )
                } else {
                    Session::durable_succession(cfg, utc_base_us, initial, now, dir, *startup)
                }
                .map_err(|e| format!("authority storage {}: {e}", dir.display()))?
            } else if let Some(initial) = &s.succession {
                let fault = Session::succession_fault(&cfg, initial);
                Session::with_succession(cfg, utc_base_us, initial, 0).map_err(|r| {
                    format!(
                        "succession= cannot start ({r}): {}",
                        fault.unwrap_or_default()
                    )
                })?
            } else {
                Session::new(cfg, utc_base_us)
            })
        }
    };
    let first_state_sequence = match (&config.mode, session.as_mut()) {
        // Allocate a fresh, nonoverlapping range for the process before any state.
        (Mode::Session(s), Some(session)) if s.storage.is_some() => session
            .reserve_state_sequences(
                ((config.duration_ns as f64 / 1e9) * config.opportunity_hz).ceil() as i64,
            )
            .map_err(|e| format!("state sequence reservation: {e}"))?,
        _ => 0,
    };
    // A restarted sender cannot reconstruct rolling charges. Hold the exclusive
    // lock through one full ledger window before receiving or sending traffic.
    if resuming {
        std::thread::sleep(Duration::from_secs(1));
    }
    // A refused second opener must not truncate the running instance's logs.
    let socket = open_socket(&config)?;
    let receive_socket = socket
        .try_clone()
        .map_err(|e| format!("socket clone: {e}"))?;
    let mut wire = Wire {
        socket,
        group: SocketAddr::V4(config.group),
        cell_group: cell_group(&config).map(SocketAddr::V4),
        tx: open_log(format!("tx_{log_id}.csv"))?,
        rx: open_log(format!("rx_{log_id}.csv"))?,
        send_failures: 0,
    };
    // Prioritize active voters and the writer. Standbys need only enough
    // headroom for a presence report or an install acknowledgment.
    let authority_headroom =
        matches!(&config.mode, Mode::Session(s) if s.replace).then_some((12_000, 2_500));
    let (mut marker_at, mut delete_at) = match &config.mode {
        Mode::Session(s) => (s.marker_at, s.delete_at),
        _ => (None, None),
    };
    let (fixed_index, uid) = match &config.mode {
        Mode::Fixed { id, .. } => (Some(*id), String::new()),
        Mode::Session(s) => (None, s.uid.clone()),
    };
    println!(
        "{}",
        serde_json::json!({
            "what": "net_start",
            "mode": if session.is_some() { "session" } else { "fixed" },
            "log_id": log_id,
            "uid": uid,
            "group": config.group.to_string(),
            "iface": config.iface.to_string(),
            "utc_start_us": utc_base_us,
            "state_hz": config.state_hz,
            "summary_hz": config.summary_hz,
            "cells": config.cells,
            "cell": config.cell,
            "session_hz": config.session_hz,
            "input_hz": config.input_hz,
            "marker_hz": config.marker_hz,
            "delete_hz": config.delete_hz,
            "duration_s": config.duration_ns as f64 * 1e-9,
        })
    );

    let stop = Arc::new(AtomicBool::new(false));
    let (heard_tx, heard_rx) = mpsc::channel();
    let blackout = (
        config.blackout_ns,
        config.blackout_every_ns.max(1),
        config.warmup_ns,
    );
    let receiver = {
        let stop = stop.clone();
        std::thread::spawn(move || receive(receive_socket, start, blackout, stop, heard_tx))
    };
    let mut transport = Transport::new(
        TransportConfig {
            participants: config.participants(),
            session_seed: config.session_seed,
            fixed_index,
            uid: uid.clone(),
            utc_base_us,
            state_hz: config.state_hz,
            summary_hz: config.summary_hz,
            session_hz: config.session_hz,
            cells: config.cells > 0,
            copies: config.copies,
            calibration_period_ns: config.calibration_period_ns,
            limit_bits: config.limit_bits,
            urgent_reserve_bits: config.urgent_reserve_bits,
            repair_share_bits: config.repair_share_bits,
            overhead_bytes: config.overhead_bytes,
            max_events_per_s: config.max_events_per_s,
            first_state_sequence,
            authority_headroom,
        },
        session,
    );
    let io = |error: std::io::Error| format!("log: {error}");
    // What the library wants a developer to know goes to its own file, one line each, so
    // the two CSV logs keep their formats.
    let mut advice = open_log(format!("diag_{log_id}.log"))?;
    let mut advised: BTreeMap<&'static str, u64> = Default::default();

    let seed =
        config.seed ^ (u64::from(fnv1a(uid.as_bytes()) as u32) << 32) ^ (log_id as u64) ^ 0x5EED;
    let mut rng = Rng(seed);
    let mut choice_rng = Rng(seed ^ 0xC401CE);
    let mut next_event_ns = config.warmup_ns + rng.exponential_ns(config.input_hz);
    let mut next_marker_ns = config.warmup_ns + rng.exponential_ns(config.marker_hz);
    let mut delivered = Vec::new();
    let mut next_delete_ns = config.warmup_ns + rng.exponential_ns(config.delete_hz);
    let mut inputs_delayed = 0u64;
    let mut input_waiting = false;
    let mut inputs_skipped = 0u64;
    let mut blackout_drops = 0u64;
    // The roster index the avatar and the placements carry: the newest one held.
    let mut index = fixed_index.unwrap_or(0);

    let first_tick = if resuming {
        start.elapsed().as_nanos() as u64
    } else {
        0
    };
    loop {
        let tick_ns = first_tick + seconds_ns(transport.ticks() as f64 / config.opportunity_hz);
        let elapsed = start.elapsed().as_nanos() as u64;
        if tick_ns > elapsed {
            std::thread::sleep(Duration::from_nanos(tick_ns - elapsed));
        }
        let now = start.elapsed().as_nanos() as u64;
        if now >= config.duration_ns {
            break;
        }

        // What was heard since the last opportunity.
        while let Ok(heard) = heard_rx.try_recv() {
            match heard {
                Heard::Frame { wire, t_ns } => transport.heard(&wire, t_ns),
                Heard::Blackout { bytes, t_ns } => {
                    blackout_drops += 1;
                    writeln!(wire.rx, "B,{t_ns},{bytes}").map_err(io)?;
                }
            }
        }
        wire.put(&mut transport).map_err(io)?;

        // The calls a person would make, on schedule; the harness plays the leader too and
        // admits every candidate that asks.
        let calls = transport.session_call(|s, out| -> Result<Vec<String>, String> {
            if close_at.is_some_and(|at| now >= at) && s.is_leader() && !s.authority_pending() {
                close_at = None;
                s.close_session(now, out).map_err(|_| why(s))?;
            }
            if join_at.is_some_and(|at| now >= at) {
                join_at = None;
                s.request_join(now).map_err(|_| why(s))?;
            }
            // A leave waits until this device is a member, as a person would.
            if leave_at.is_some_and(|at| now >= at) && s.leave_session().is_ok() {
                leave_at = None;
            }
            if rejoin_at.is_some_and(|at| now >= at) && s.leaving_now() {
                rejoin_at = None;
                s.request_join(now).map_err(|_| why(s))?;
            }
            let mut rows = Vec::new();
            for indication in s.take_indications() {
                *indications.entry(indication.name()).or_default() += 1;
                if let Indication::JoinRequest { candidate } = indication {
                    if let Err(refusal) = s.admit_join(candidate, None, now, out) {
                        rows.push(format!("L,{now},admit_refused,{},0,0", refusal as i32));
                    }
                }
            }
            // The one-shot durable marker requests (shared_objects=1).
            if s.markers_ready() && s.pending_marker().is_none() {
                if marker_at.is_some_and(|at| now >= at) {
                    marker_at = None;
                    let actor = s.index().unwrap();
                    let point = cot_draft::authority::MarkerPoint {
                        frame: 1,
                        xyz_mm: [actor * 1000, (now / 1_000_000) as i32, 1600],
                        style: 1,
                    };
                    match s.request_marker(point) {
                        Ok(id) => rows.push(format!(
                            "L,{now},marker_requested,{},{},0",
                            id.owner, id.sequence
                        )),
                        Err(_) => s.refused_marker(),
                    }
                } else if delete_at.is_some_and(|at| now >= at) {
                    if let Some(item) = s.live_markers().first() {
                        s.request_tombstone(*item)
                            .map_err(|e| format!("tombstone refused: {e}"))?;
                        delete_at = None;
                    }
                }
            }
            Ok(rows)
        });
        for row in calls.transpose()?.unwrap_or_default() {
            writeln!(wire.tx, "{row}").map_err(io)?;
        }

        // A test device shows nothing; it drains what a renderer would, so the wait is timed.
        delivered.clear();
        transport.take_deliveries(now, &mut delivered);
        let ready = transport.begin(now);
        if let Some(error) = transport.session().and_then(|s| s.storage_error()) {
            stop.store(true, Ordering::Relaxed);
            return Err(format!("authority storage failure: {error}"));
        }
        wire.put(&mut transport).map_err(io)?;
        index = transport.index().unwrap_or(index);
        transport.set_avatar(avatar(now, index));
        let (pose, fix) = placement(index);

        if ready {
            // Inputs: a Poisson stream. Each happened at its arrival time, between
            // opportunities, and waits for this one; that wait counts against its deadline.
            // One the urgent reserve has no room for waits its turn.
            while next_event_ns <= now {
                if transport.send_input(next_event_ns, now, pose, fix).is_err() {
                    inputs_delayed += u64::from(!input_waiting);
                    input_waiting = true;
                    break;
                }
                input_waiting = false;
                next_event_ns += rng.exponential_ns(config.input_hz);
            }
            // Markers and deletes, when a session holds them.
            while transport.session().is_some() && next_marker_ns <= now {
                let onset = next_marker_ns;
                next_marker_ns += rng.exponential_ns(config.marker_hz);
                let placed = transport.place_marker(onset, now, pose, fix);
                wire.put(&mut transport).map_err(io)?;
                let Some(s) = transport.session_mut() else {
                    break;
                };
                let held = s.retained_count();
                match placed {
                    // A locked control cannot be pressed; only the cap is a refusal a
                    // person sees.
                    Err(Refusal::NotReady) => {}
                    Err(_) => {
                        s.refused_marker();
                        writeln!(wire.tx, "L,{now},marker_refused,{held},0,0").map_err(io)?;
                    }
                    Ok(item) => writeln!(
                        wire.tx,
                        "L,{now},marker_placed,{},{},{held}",
                        item.owner, item.sequence
                    )
                    .map_err(io)?,
                }
            }
            while transport.session().is_some() && next_delete_ns <= now {
                next_delete_ns += rng.exponential_ns(config.delete_hz);
                let live = transport
                    .session()
                    .map_or_else(Vec::new, |s| s.live_markers());
                if live.is_empty() {
                    continue;
                }
                let target = live[(choice_rng.next() % live.len() as u64) as usize];
                if transport.delete_marker(target, now).is_ok() {
                    let held = transport.session().map_or(0, |s| s.retained_count());
                    writeln!(
                        wire.tx,
                        "L,{now},delete_sent,{},{},{held}",
                        target.owner, target.sequence
                    )
                    .map_err(io)?;
                }
            }
        } else {
            // Not sending yet: inputs that would have happened are skipped, not saved up.
            for (next, rate) in [
                (&mut next_event_ns, config.input_hz),
                (&mut next_marker_ns, config.marker_hz),
                (&mut next_delete_ns, config.delete_hz),
            ] {
                while *next <= now {
                    *next += rng.exponential_ns(rate);
                    inputs_skipped += 1;
                }
            }
        }

        transport.finish(now);
        wire.put(&mut transport).map_err(io)?;
        for diagnostic in transport.take_diagnostics() {
            *advised.entry(diagnostic.what).or_default() += 1;
            writeln!(advice, "{diagnostic}").map_err(io)?;
        }
    }
    advice.flush().map_err(io)?;

    stop.store(true, Ordering::Relaxed);
    if let Some(s) = transport.session_mut() {
        for note in s.take_notes() {
            writeln!(
                wire.tx,
                "L,{},{},{},{},{}",
                config.duration_ns, note.what, note.a, note.b, note.c
            )
            .map_err(io)?;
        }
    }
    wire.tx.flush().map_err(io)?;
    wire.rx.flush().map_err(io)?;
    receiver
        .join()
        .map_err(|_| "receiver thread panicked".to_string())?
        .map_err(|e| format!("receiver: {e}"))?;
    let usage = transport.usage(start.elapsed().as_nanos() as u64);
    let stats = &transport.stats;
    let by_class = |counts: &[u64; 4]| -> BTreeMap<&'static str, u64> {
        [Class::Urgent, Class::State, Class::Control, Class::Repair]
            .into_iter()
            .filter(|class| counts[*class as usize] > 0)
            .map(|class| (class.name(), counts[class as usize]))
            .collect()
    };
    println!(
        "{}",
        serde_json::json!({
            "what": "net_done",
            "log_id": log_id,
            "index": transport.index(),
            "ticks": transport.ticks(),
            "events_created": stats.events_created,
            "inputs_delayed": inputs_delayed,
            "inputs_skipped": inputs_skipped,
            "sent": by_class(&stats.sent),
            "deferred": by_class(&stats.deferred),
            "send_failures": wire.send_failures,
            "ledger_max_rolling_bits": transport.ledger().max_total,
            "ledger_violations": transport.ledger().violations,
            "frames_received": stats.frames_received,
            "decode_failures": stats.decode_failures,
            "blackout_drops": blackout_drops,
            "own_frames_dropped": stats.own_dropped,
            "heard_before_admission": stats.before_admission,
            "from_non_members": stats.not_member,
            "from_other_seating": stats.stale_seating,
            "inputs_delivered": usage.inputs_delivered,
            "dequeue_worst_ns": usage.dequeue_worst_ns,
            "events_expired": usage.events_expired,
            "trace_dropped": usage.trace_dropped,
            "session": transport.session().map(|s| s.summary()),
            "indications": indications,
            "diagnostics": advised,
            "cpu_pct_of_one_core": cpu_ns().map(|ns| ns as f64 / config.duration_ns as f64 * 100.0),
        })
    );
    Ok(())
}
