//! Crash-consistent authority snapshots for trusted peers. One private directory per
//! (session, UID). The lock inode is stable across replacement of the data inode.
//! A missing or damaged snapshot is never interpreted as an empty voting history.
use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"ARVOTE01";
const OBJECTS: &[u8] = b"ARVOTE03";
const ROTATING: &[u8] = b"ARVOTE02";
const LIMIT: u64 = 16 * 1024 * 1024;
const BLOCK: u64 = 1024;

/// Creation is for a new identity in a new session. Never recreate lost voting state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    Create,
    Resume,
}

pub(in crate::session) struct Store {
    dir: PathBuf,
    _lock: File,
    identity: Identity,
    writes: u64,
    #[cfg(feature = "recovery-load")]
    sync_delay_ms: [u64; 2],
    // Reserve heartbeat serials in blocks rather than syncing on every heartbeat.
    serial_limit: u64,
    state_limit: i64,
    left: bool,
    #[cfg(test)]
    fail: Option<Boundary>,
}

type Identity = (u32, u32, Vec<u32>, u32, usize);
type Record = (u64, u32, bool, u64, Vec<u32>);
type Snapshot = (
    Identity,
    Vec<(u64, u64, Record)>,
    u64,
    Option<(u64, Record)>,
    u64,
    u64,
    i64,
    bool,
);

fn record(d: &Decision) -> Record {
    (d.term, d.epoch, d.closed, d.departed, d.roster.clone())
}

fn decision((term, epoch, closed, departed, roster): Record) -> Decision {
    Decision {
        edit: None,
        seats: VOTERS,
        term,
        epoch,
        closed,
        departed,
        roster,
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid or mismatched authority snapshot",
    )
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Boundary {
    Write,
    FileSync,
    Rename,
    DirectorySync,
    Reply,
}

impl Store {
    fn open(dir: &Path, startup: Startup, identity: Identity) -> io::Result<Self> {
        if !cfg!(unix) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "durable authority requires Unix directory sync",
            ));
        }
        let create = startup == Startup::Create;
        if create {
            // create_dir fails if an old session's directory exists, even if empty.
            fs::create_dir(dir)?;
            sync_dir(dir.canonicalize()?.parent().ok_or_else(invalid)?)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(create)
            .open(dir.join("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            dir: dir.canonicalize()?,
            _lock: lock,
            identity,
            writes: 0,
            #[cfg(feature = "recovery-load")]
            sync_delay_ms: [0; 2],
            serial_limit: 0,
            state_limit: 0,
            left: false,
            #[cfg(test)]
            fail: None,
        })
    }

    fn boundary(&self, _point: Boundary) -> io::Result<()> {
        #[cfg(test)]
        if self.fail == Some(_point) {
            return Err(io::Error::other("injected storage failure"));
        }
        Ok(())
    }

    fn save(&mut self, s: &Succession) -> io::Result<()> {
        let history = s
            .history
            .iter()
            .map(|(b, v, d)| (*b, *v, record(d)))
            .collect();
        let accepted = s.accepted.as_ref().map(|(b, d)| (*b, record(d)));
        let snapshot: Snapshot = (
            self.identity.clone(),
            history,
            s.promised,
            accepted,
            s.highest,
            self.serial_limit,
            self.state_limit,
            self.left,
        );
        // Keep fixed-seat ARVOTE01 byte compatible. V2 binds the cell map
        // and a parallel seat mask for every revision and staged value.
        let (magic, bytes) = if let Some(objects) = &s.objects {
            let rot = s.rotation.as_ref().ok_or_else(invalid)?;
            let meta = |d: &Decision| (d.seats, d.edit.map(|op| op.to_string()));
            let revisions: Vec<_> = s.history.iter().map(|(_, _, d)| meta(d)).collect();
            let accepted = s.accepted.as_ref().map(|(_, d)| meta(d));
            let intent = objects.intent.map(|op| op.to_string());
            (
                OBJECTS,
                serde_json::to_vec(&(
                    snapshot,
                    rot.cells,
                    revisions,
                    accepted,
                    objects.sequence,
                    objects.boot,
                    intent,
                ))?,
            )
        } else if let Some(rot) = &s.rotation {
            let masks: Vec<_> = s.history.iter().map(|(_, _, d)| d.seats).collect();
            let pending = s.accepted.as_ref().map(|(_, d)| d.seats);
            (
                ROTATING,
                serde_json::to_vec(&(snapshot, rot.cells, masks, pending))?,
            )
        } else {
            (MAGIC, serde_json::to_vec(&snapshot)?)
        };
        if bytes.len() as u64 + 12 > LIMIT {
            return Err(io::Error::other("authority snapshot size limit"));
        }
        self.boundary(Boundary::Write)?;
        let tmp = self.dir.join("pending");
        // Remove only an unpublished staging file left behind by a crash.
        match fs::remove_file(&tmp) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut f = File::create_new(&tmp)?;
        f.write_all(magic)?;
        f.write_all(&crc32fast::hash(&bytes).to_le_bytes())?;
        f.write_all(&bytes)?;
        self.boundary(Boundary::FileSync)?;
        #[cfg(feature = "recovery-load")]
        if self.sync_delay_ms[0] != 0 {
            std::thread::sleep(std::time::Duration::from_millis(self.sync_delay_ms[0]));
        }
        f.sync_all()?;
        drop(f);
        self.boundary(Boundary::Rename)?;
        fs::rename(tmp, self.dir.join("state"))?;
        self.boundary(Boundary::DirectorySync)?;
        #[cfg(feature = "recovery-load")]
        if self.sync_delay_ms[1] != 0 {
            std::thread::sleep(std::time::Duration::from_millis(self.sync_delay_ms[1]));
        }
        sync_dir(&self.dir)?;
        self.writes += 1;
        self.boundary(Boundary::Reply)
    }

    fn load(&mut self, s: &mut Succession) -> io::Result<()> {
        let mut bytes = Vec::new();
        File::open(self.dir.join("state"))?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT
            || !bytes.starts_with(if s.objects.is_some() {
                OBJECTS
            } else if s.rotation.is_some() {
                ROTATING
            } else {
                MAGIC
            })
            || bytes.len() < 12
            || bytes[8..12] != crc32fast::hash(&bytes[12..]).to_le_bytes()
        {
            return Err(invalid());
        }
        type Meta = (u64, Option<String>);
        type ObjectSnapshot = (
            Snapshot,
            u8,
            Vec<Meta>,
            Option<Meta>,
            i64,
            u64,
            Option<String>,
        );
        let (snapshot, masks, pending) = if let Some(objects) = &mut s.objects {
            let (snap, cells, revisions, accepted, sequence, boot, intent): ObjectSnapshot =
                serde_json::from_slice(&bytes[12..]).map_err(|_| invalid())?;
            if Some(cells) != s.rotation.as_ref().map(|r| r.cells)
                || revisions.len() != snap.1.len()
                || accepted.is_some() != snap.3.is_some()
                || sequence < 0
            {
                return Err(invalid());
            }
            objects.sequence = sequence;
            objects.boot = boot;
            objects.intent = intent
                .map(|v| v.parse())
                .transpose()
                .map_err(|_| invalid())?;
            (snap, revisions, accepted)
        } else if let Some(rot) = &s.rotation {
            let (snap, cells, masks, pending): (Snapshot, u8, Vec<u64>, Option<u64>) =
                serde_json::from_slice(&bytes[12..]).map_err(|_| invalid())?;
            if cells != rot.cells
                || masks.len() != snap.1.len()
                || pending.is_some() != snap.3.is_some()
            {
                return Err(invalid());
            }
            (
                snap,
                masks.into_iter().map(|x| (x, None)).collect(),
                pending.map(|x| (x, None)),
            )
        } else {
            let snap: Snapshot = serde_json::from_slice(&bytes[12..]).map_err(|_| invalid())?;
            let masks = vec![(VOTERS, None); snap.1.len()];
            (snap, masks, None)
        };
        let (identity, history, promised, accepted, highest, serial_limit, state_limit, left) =
            snapshot;
        if self.identity != identity
            || highest < 64
            || highest < promised
            || !(0..1_000_000_000).contains(&state_limit)
            || !serial_limit.is_multiple_of(BLOCK)
        {
            return Err(invalid());
        }
        let capacity = identity.3;
        for ((ballot, voters, value), (seats, op)) in history.into_iter().zip(masks) {
            let value = Decision {
                edit: op.map(|v| v.parse()).transpose().map_err(|_| invalid())?,
                seats,
                ..decision(value)
            };
            if ballot > highest || !s.valid_commit(ballot, voters, &value, capacity) {
                return Err(invalid());
            }
            s.committed = value.clone();
            if let Some(edit) = s.committed.edit.take() {
                s.objects.as_mut().ok_or_else(invalid)?.apply(edit);
            }
            s.history.push((ballot, voters, value));
        }
        let me = s
            .committed
            .roster
            .iter()
            .position(|&id| id == identity.1)
            .ok_or_else(invalid)?;
        if promised != 0
            && (s.committed.closed
                || !s.voter(me)
                || !s.member(owner(promised))
                || promised <= s.committed.term)
        {
            return Err(invalid());
        }
        if let Some((b, d)) = accepted {
            let (seats, op) = pending.unwrap_or((VOTERS, None));
            let d = Decision {
                seats,
                edit: op.map(|v| v.parse()).transpose().map_err(|_| invalid())?,
                ..decision(d)
            };
            // A prospective voter can hold an install without having voted.
            let staging = !s.voter(me) && d.seats & !s.committed.seats == 1 << me;
            if b <= s.committed.term
                || b > highest
                || (!staging && b > promised)
                || !s.member(owner(b))
                || !s.valid(&d, capacity, b)
            {
                return Err(invalid());
            }
            s.accepted = Some((b, d));
        }
        if let Some(o) = &s.objects {
            if o.intent.is_some_and(|op| {
                usize::from(op.actor) != me || (op.point.is_some() && op.item.sequence > o.sequence)
            }) || o
                .items
                .keys()
                .any(|id| id.owner == me as i32 && id.sequence > o.sequence)
            {
                return Err(invalid());
            }
        }
        s.promised = promised;
        s.highest = highest;
        self.serial_limit = serial_limit;
        self.state_limit = state_limit;
        self.left = left;
        if me == owner(s.committed.term) {
            s.serial = serial_limit;
        }
        // A previous process may have stopped after rename but before directory sync.
        sync_dir(&self.dir)
    }
}

impl Session {
    /// Enable synchronous durable voting. Supply the original founder flag and the
    /// same genesis list on every boot. This mode supports authority and live pose data.
    /// Marker controls remain disabled. Use a private local directory per participant,
    /// including nonvoters. Check storage_error after calls and stop on failure.
    pub fn durable_succession(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
        dir: impl AsRef<Path>,
        startup: Startup,
    ) -> io::Result<Self> {
        Self::open_store(config, utc_base_us, initial, now, dir, startup, None)
    }

    /// As durable_succession, with automatic same-cell replacements.
    /// Cell assignment is permanent roster index modulo cells (1 through 8).
    pub fn rotating_succession(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
        dir: impl AsRef<Path>,
        startup: Startup,
        cells: u8,
    ) -> io::Result<Self> {
        if !(1..=8).contains(&cells) || cells as usize > initial.len() {
            return Err(invalid());
        }
        Self::open_store(
            config,
            utc_base_us,
            initial,
            now,
            dir,
            startup,
            Some((cells, false)),
        )
    }

    /// A new rotating session with quorum-ordered point markers and tombstones.
    /// All peers must agree on the original cell map and retained-item budget.
    pub fn shared_objects(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
        dir: impl AsRef<Path>,
        startup: Startup,
        cells: u8,
    ) -> io::Result<Self> {
        if !(1..=8).contains(&cells)
            || cells as usize > initial.len()
            || !(1..=50).contains(&config.marker_cap)
        {
            return Err(invalid());
        }
        Self::open_store(
            config,
            utc_base_us,
            initial,
            now,
            dir,
            startup,
            Some((cells, true)),
        )
    }

    fn open_store(
        config: SessionConfig,
        utc_base_us: i64,
        initial: &[Uid],
        now: u64,
        dir: impl AsRef<Path>,
        startup: Startup,
        cells: Option<(u8, bool)>,
    ) -> io::Result<Self> {
        let mut session =
            Self::with_succession(config, utc_base_us, initial, now).map_err(|_| invalid())?;
        let me = session.index().ok_or_else(invalid)? as usize;
        let s = session.succession.as_mut().unwrap();
        s.rotation = cells.map(|(n, _)| replacement::Rotation::new(n, initial.len(), now));
        if matches!(cells, Some((_, true))) {
            s.objects = Some(objects::Objects::new(session.config.marker_cap));
        }
        let identity = (
            session.config.session,
            initial[me].0,
            s.committed.roster.clone(),
            session.config.capacity,
            session.config.marker_cap,
        );
        let mut store = Store::open(dir.as_ref(), startup, identity)?;
        match startup {
            Startup::Create => store.save(s)?,
            Startup::Resume => {
                store.load(s)?;
                let d = &s.committed;
                session.revision = 1 + s.history.len() as u64;
                session.roster = d.roster.iter().map(|id| format!("{id:08x}")).collect();
                session.departed = (0..d.roster.len() as u32)
                    .filter(|i| d.departed & (1 << i) != 0)
                    .collect();
                session.epoch = d.epoch;
                session.leader_uid = Some(session.roster[owner(d.term)].clone());
                session.config.leader = false;
                session.indications.clear();
                session.notes.clear();
                if d.closed {
                    session.phase = Phase::Closed;
                    session.state = State::Closed;
                    session
                        .indications
                        .push(Indication::SessionDissolved(Dissolved::Closed));
                } else if store.left || !s.member(me) {
                    session.state = State::Left;
                } else {
                    s.recover_writer = me == owner(d.term);
                    s.sync_after_restart = true;
                }
                session.roster_changed();
                session.note("authority_restored", session.revision as i64, me as i64, 0);
            }
        }
        session.store = Some(store);
        if startup == Startup::Resume {
            session.reconcile_intent();
            session.resumed(me, now)?;
        } else if session.ready() {
            session.objects_ready();
        }
        Ok(session)
    }

    /// Reserve two state emissions per opportunity plus a withdrawal and rounding margin.
    /// The harness increments the returned counter before use. No event IDs are allocated.
    pub fn reserve_state_sequences(&mut self, opportunities: i64) -> io::Result<i64> {
        let store = self.store.as_mut().ok_or_else(invalid)?;
        let start = store.state_limit;
        let end = start
            .saturating_add(opportunities.saturating_mul(2))
            .saturating_add(4);
        if opportunities < 0 || end >= 1_000_000_000 {
            return Err(invalid());
        }
        store.state_limit = end;
        if !self.checkpoint() {
            return Err(io::Error::other(
                "could not persist state sequence reservation",
            ));
        }
        Ok(start)
    }

    /// An I/O failure permanently fences this instance. Drop it and resume from disk.
    pub fn storage_error(&self) -> Option<&io::Error> {
        self.storage_error.as_ref()
    }

    /// Experiment only. All participants use the same settings. Suppress new
    /// swap proposals in the control arm without changing voting or validation.
    #[cfg(feature = "recovery-load")]
    pub fn configure_load_trial(
        &mut self,
        freeze_seats: bool,
        delays_ms: [u64; 2],
    ) -> io::Result<()> {
        let r = self
            .succession
            .as_mut()
            .and_then(|s| s.rotation.as_mut())
            .ok_or_else(invalid)?;
        let store = self.store.as_mut().ok_or_else(invalid)?;
        r.freeze_seats = freeze_seats;
        store.sync_delay_ms = delays_ms;
        Ok(())
    }

    /// Count successful durable snapshot replacements since this process started.
    pub fn authority_writes(&self) -> u64 {
        self.store.as_ref().map_or(0, |s| s.writes)
    }

    pub(in crate::session) fn checkpoint(&mut self) -> bool {
        if self.storage_error.is_some() {
            return false;
        }
        let Some(store) = &mut self.store else {
            return true;
        };
        match store.save(self.succession.as_ref().unwrap()) {
            Ok(()) => true,
            Err(err) => {
                self.storage_error = Some(err);
                self.config.leader = false;
                self.succession.as_mut().unwrap().cancel_round();
                self.lane.clear();
                self.note("authority_storage_error", self.revision as i64, 0, 0);
                false
            }
        }
    }

    pub(in crate::session) fn mark_left(&mut self, left: bool) -> bool {
        if let Some(store) = self.store.as_mut() {
            store.left = left;
            return self.checkpoint();
        }
        true
    }

    pub(super) fn reserve_heartbeats(&mut self) -> bool {
        let Some(store) = self.store.as_mut() else {
            return true;
        };
        let serial = self.succession.as_ref().unwrap().serial;
        if serial < store.serial_limit {
            return true;
        }
        let Some(end) = serial.checked_add(BLOCK) else {
            return false;
        };
        store.serial_limit = end;
        self.checkpoint()
    }
}

#[cfg(all(test, unix))]
mod tests;
