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
/// The record that started a lobby's session, kept beside the state for `resume_cell`.
const START: &str = "start";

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
    // Time spent in the two syncs, and the longest write: they run in the send path.
    timing: crate::api::StorageTiming,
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

/// The store cannot be used, and why: every message names the check that failed, so a
/// developer can tell a wrong argument from a damaged or foreign file.
fn invalid(why: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("authority store unusable: {why}"),
    )
}

const DAMAGED: &str = "The file is damaged or was written by another build; this device must \
                       stay out of the session, since it can no longer prove what it promised";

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
        // Keep the operating system's error kind, and say what was being done and what to try.
        let context =
            |what: String| move |e: io::Error| io::Error::new(e.kind(), format!("{what}: {e}"));
        let shown = dir.display();
        if create {
            // create_dir fails if an old session's directory exists, even if empty.
            fs::create_dir(dir).map_err(context(format!(
                "cannot create the authority store at {shown}. Startup::Create needs a \
                 directory that does not exist yet, inside one that does; to reopen an \
                 existing store pass Startup::Resume, and give a new session a new directory"
            )))?;
            sync_dir(
                dir.canonicalize()?.parent().ok_or_else(|| {
                    invalid("the store directory has no parent directory to sync")
                })?,
            )?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(create)
            .open(dir.join("lock"))
            .map_err(context(format!(
                "cannot open the authority store at {shown}. Startup::Resume needs the \
                 directory an earlier Startup::Create made for this same device; a device \
                 whose store is lost must stay out of the session"
            )))?;
        lock.try_lock()
            .map_err(io::Error::from)
            .map_err(context(format!(
                "the authority store at {shown} is locked: another process of this device is \
             running the session. Two instances under one identity can break a promise, \
             so stop the other one first"
            )))?;
        Ok(Self {
            dir: dir.canonicalize()?,
            _lock: lock,
            identity,
            writes: 0,
            timing: Default::default(),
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

    pub(super) fn timing(&self) -> crate::api::StorageTiming {
        crate::api::StorageTiming {
            writes: self.writes,
            ..self.timing
        }
    }

    fn save(&mut self, s: &Succession) -> io::Result<()> {
        let started = std::time::Instant::now();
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
            let rot = s.rotation.as_ref().ok_or_else(|| {
                invalid("a shared-objects session has no rotating electorate to save")
            })?;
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
            return Err(io::Error::other(format!(
                "the authority history needs {} bytes and the store stops at {LIMIT}. The \
                 history is never trimmed, so this session can record no further change; \
                 start a new session",
                bytes.len() + 12
            )));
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
        let timer = std::time::Instant::now();
        f.sync_all()?;
        let file_ns = timer.elapsed().as_nanos() as u64;
        drop(f);
        self.boundary(Boundary::Rename)?;
        fs::rename(tmp, self.dir.join("state"))?;
        self.boundary(Boundary::DirectorySync)?;
        let timer = std::time::Instant::now();
        sync_dir(&self.dir)?;
        let dir_ns = timer.elapsed().as_nanos() as u64;
        self.timing.file_sync_ns += file_ns;
        self.timing.dir_sync_ns += dir_ns;
        self.timing.worst_write_ns = self
            .timing
            .worst_write_ns
            .max(started.elapsed().as_nanos() as u64);
        self.writes += 1;
        self.boundary(Boundary::Reply)
    }

    fn load(&mut self, s: &mut Succession) -> io::Result<()> {
        let mut bytes = Vec::new();
        File::open(self.dir.join("state"))?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        let magic = if s.objects.is_some() {
            OBJECTS
        } else if s.rotation.is_some() {
            ROTATING
        } else {
            MAGIC
        };
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if bytes.len() as u64 > LIMIT {
            return Err(invalid(format!(
                "the state file exceeds the {LIMIT}-byte limit. The history is never \
                 trimmed; start a new session"
            )));
        }
        if bytes.len() < 12 {
            return Err(invalid(format!(
                "the state file is {} bytes, shorter than its 12-byte header. {DAMAGED}",
                bytes.len()
            )));
        }
        if !bytes.starts_with(magic) {
            return Err(invalid(format!(
                "the state file begins {:?}, and this mode writes {:?}. Each mode has its \
                 own store (ARVOTE01 durable, ARVOTE02 rotating, ARVOTE03 shared objects) \
                 and none upgrades to another: resume with the constructor that created it",
                text(&bytes[..8]),
                text(magic)
            )));
        }
        if bytes[8..12] != crc32fast::hash(&bytes[12..]).to_le_bytes() {
            return Err(invalid(format!(
                "the state file fails its checksum over {} bytes. {DAMAGED}",
                bytes.len() - 12
            )));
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
                serde_json::from_slice(&bytes[12..]).map_err(|_| invalid(format!("the state file passed its checksum but does not parse as this mode's snapshot. {DAMAGED}")))?;
            let expected = s.rotation.as_ref().map(|r| r.cells);
            if Some(cells) != expected {
                return Err(invalid(format!(
                    "the store was created with {cells} cells and this call passes \
                     {expected:?}; the cell count is fixed for the session's life"
                )));
            }
            if revisions.len() != snap.1.len()
                || accepted.is_some() != snap.3.is_some()
                || sequence < 0
            {
                return Err(invalid(format!(
                    "the marker records do not line up with the history ({} against {} \
                     revisions, marker sequence {sequence}). {DAMAGED}",
                    revisions.len(),
                    snap.1.len()
                )));
            }
            objects.sequence = sequence;
            objects.boot = boot;
            objects.intent = intent.map(|v| v.parse()).transpose().map_err(|_| {
                invalid(format!(
                    "the saved marker request does not parse. {DAMAGED}"
                ))
            })?;
            (snap, revisions, accepted)
        } else if let Some(rot) = &s.rotation {
            let (snap, cells, masks, pending): (Snapshot, u8, Vec<u64>, Option<u64>) =
                serde_json::from_slice(&bytes[12..]).map_err(|_| invalid(format!("the state file passed its checksum but does not parse as this mode's snapshot. {DAMAGED}")))?;
            if cells != rot.cells {
                return Err(invalid(format!(
                    "the store was created with {cells} cells and this call passes {}; the \
                     cell count is fixed for the session's life",
                    rot.cells
                )));
            }
            if masks.len() != snap.1.len() || pending.is_some() != snap.3.is_some() {
                return Err(invalid(format!(
                    "the seat masks do not line up with the history ({} against {} \
                     revisions). {DAMAGED}",
                    masks.len(),
                    snap.1.len()
                )));
            }
            (
                snap,
                masks.into_iter().map(|x| (x, None)).collect(),
                pending.map(|x| (x, None)),
            )
        } else {
            let snap: Snapshot = serde_json::from_slice(&bytes[12..]).map_err(|_| invalid(format!("the state file passed its checksum but does not parse as this mode's snapshot. {DAMAGED}")))?;
            let masks = vec![(VOTERS, None); snap.1.len()];
            (snap, masks, None)
        };
        let (identity, history, promised, accepted, highest, serial_limit, state_limit, left) =
            snapshot;
        if self.identity != identity {
            let (mine, theirs) = (&self.identity, &identity);
            let differs = [
                (mine.0 != theirs.0, "session id"),
                (mine.1 != theirs.1, "device identifier"),
                (mine.2 != theirs.2, "starting roster or its order"),
                (mine.3 != theirs.3, "capacity"),
                (mine.4 != theirs.4, "marker cap"),
            ];
            let names: Vec<_> = differs.iter().filter(|d| d.0).map(|d| d.1).collect();
            return Err(invalid(format!(
                "the store belongs to another configuration: the {} differ{} from what \
                 this call passes. The store holds session {:#x}, device {:08x}, {} \
                 members, capacity {}, marker cap {}. Resume with exactly the arguments \
                 that created it, or give this session its own directory",
                names.join(", "),
                if names.len() == 1 { "s" } else { "" },
                theirs.0,
                theirs.1,
                theirs.2.len(),
                theirs.3,
                theirs.4
            )));
        }
        if highest < 64
            || highest < promised
            || !(0..1_000_000_000).contains(&state_limit)
            || !serial_limit.is_multiple_of(BLOCK)
        {
            return Err(invalid(format!(
                "the saved counters are impossible (highest ballot {highest}, promised \
                 {promised}, state sequence limit {state_limit}, heartbeat limit \
                 {serial_limit}). {DAMAGED}"
            )));
        }
        let capacity = identity.3;
        for ((ballot, voters, value), (seats, op)) in history.into_iter().zip(masks) {
            let value = Decision {
                edit: op.map(|v| v.parse()).transpose().map_err(|_| {
                    invalid(format!("a saved marker edit does not parse. {DAMAGED}"))
                })?,
                seats,
                ..decision(value)
            };
            if ballot > highest || !s.valid_commit(ballot, voters, &value, capacity) {
                return Err(invalid(format!(
                    "saved revision {} (ballot {ballot}) is not one the voters could have \
                     committed after the revision before it. {DAMAGED}",
                    s.history.len() + 2
                )));
            }
            s.committed = value.clone();
            if let Some(edit) = s.committed.edit.take() {
                let objects = s.objects.as_mut().ok_or_else(|| {
                    invalid(
                        "the history holds a marker edit, but this is not a shared-objects session",
                    )
                })?;
                objects.apply(edit);
            }
            s.history.push((ballot, voters, value));
        }
        let me = s
            .committed
            .roster
            .iter()
            .position(|&id| id == identity.1)
            .ok_or_else(|| {
                invalid(format!(
                    "device {:08x} is not in the roster the saved history ends with. {DAMAGED}",
                    identity.1
                ))
            })?;
        if promised != 0
            && (s.committed.closed
                || !s.voter(me)
                || !s.member(owner(promised))
                || promised <= s.committed.term)
        {
            return Err(invalid(format!(
                "the saved promise (ballot {promised}) cannot stand after the saved history \
                 (term {}, closed {}). {DAMAGED}",
                s.committed.term, s.committed.closed
            )));
        }
        if let Some((b, d)) = accepted {
            let (seats, op) = pending.unwrap_or((VOTERS, None));
            let d = Decision {
                seats,
                edit: op.map(|v| v.parse()).transpose().map_err(|_| {
                    invalid(format!("the saved accepted edit does not parse. {DAMAGED}"))
                })?,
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
                return Err(invalid(format!(
                    "the saved acceptance (ballot {b}) cannot follow the saved history \
                     (term {}, promised {promised}, highest {highest}). {DAMAGED}",
                    s.committed.term
                )));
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
                return Err(invalid(format!(
                    "a saved marker of this device is numbered past its own saved marker \
                     sequence ({}). {DAMAGED}",
                    o.sequence
                )));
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
            return Err(invalid(format!(
                "cells is {cells}; a session has 1 to 8 cells and no more cells than its {} \
                 starting members",
                initial.len()
            )));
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
        if !(1..=8).contains(&cells) || cells as usize > initial.len() {
            return Err(invalid(format!(
                "cells is {cells}; a session has 1 to 8 cells and no more cells than its {} \
                 starting members",
                initial.len()
            )));
        }
        if !(1..=50).contains(&config.marker_cap) {
            return Err(invalid(format!(
                "SessionConfig::marker_cap is {}; a shared-objects session takes 1 to 50",
                config.marker_cap
            )));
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
        if let Some(fault) = Self::succession_fault(&config, initial) {
            return Err(invalid(fault));
        }
        let mut session = Self::with_succession(config, utc_base_us, initial, now)
            .map_err(|refusal| invalid(format!("the session could not start ({refusal})")))?;
        let me = session
            .index()
            .ok_or_else(|| invalid("this device is not in the starting roster it was given"))?
            as usize;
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

    /// The vote a lobby's start record begins, made before the session changes so that a
    /// failure leaves the lobby standing. `cells` 0 is the volatile vote, with no store.
    /// Otherwise this is `shared_objects` with `Startup::Create`, for a device already in
    /// a session, and a device outside the starting roster may make one too: it joins as
    /// a newcomer and learns the history from the writer. The start record is kept beside
    /// the store, so `resume_cell` needs no roster from the application.
    pub(in crate::session) fn open_cell(
        &self,
        roster: &[u32],
        capacity: u32,
        marker_cap: usize,
        cells: u8,
        start: &[u8],
        now: u64,
    ) -> io::Result<(Succession, Option<Store>)> {
        let mut s = Succession::new(roster.to_vec(), now);
        if cells == 0 {
            return Ok((s, None));
        }
        let dir = self.cell_dir.as_ref().ok_or_else(|| {
            invalid(
                "this device has no place for its durable store. Call \
                 Session::cell_storage(dir) before start_match or request_join, with a \
                 directory that does not exist yet",
            )
        })?;
        if !(1..=8).contains(&cells) || cells as usize > roster.len() {
            return Err(invalid(format!(
                "the start record names {cells} cells; a session has 1 to 8 cells and no \
                 more cells than its {} starting members",
                roster.len()
            )));
        }
        if !(1..=50).contains(&marker_cap) {
            return Err(invalid(format!(
                "the marker cap is {marker_cap}; a shared-objects session takes 1 to 50. \
                 Set SessionConfig::marker_cap on the party leader's device"
            )));
        }
        let me = parse_uid(&self.config.uid)
            .ok_or_else(|| invalid("SessionConfig::uid is not eight hex digits"))?;
        s.rotation = Some(replacement::Rotation::new(cells, roster.len(), now));
        s.objects = Some(objects::Objects::new(marker_cap));
        s.map_withheld = !roster.contains(&me);
        let identity = (
            self.config.session,
            me,
            roster.to_vec(),
            capacity,
            marker_cap,
        );
        let mut store = Store::open(dir, Startup::Create, identity)?;
        store.save(&s)?;
        let mut file = File::create_new(store.dir.join(START))?;
        file.write_all(start)?;
        file.sync_all()?;
        sync_dir(&store.dir)?;
        Ok((s, Some(store)))
    }

    /// Reopens, after a restart, the store a lobby's `start_match` made on this device
    /// (`cell_storage` named `dir`). The roster, capacity, marker cap, cells and admission
    /// policy come from the start record kept there; `config` supplies the identifier and
    /// the rates. Only a starting member resumes (Decided 2 January 2027): a newcomer never
    /// votes, so after a restart it rejoins under a new identifier with a new store.
    pub fn resume_cell(
        mut config: SessionConfig,
        utc_base_us: i64,
        now: u64,
        dir: impl AsRef<Path>,
    ) -> io::Result<Self> {
        let dir = dir.as_ref();
        let shown = dir.display();
        let wire = fs::read(dir.join(START)).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!(
                    "cannot read the start record at {shown}: {e}. resume_cell reopens a \
                     store that start_match made through Session::cell_storage; a session \
                     built by Session::shared_objects resumes through that constructor"
                ),
            )
        })?;
        let Ok(Draft::Record(record)) = cot_draft::decode(&wire) else {
            return Err(invalid(format!(
                "the start record at {shown} does not decode. {DAMAGED}"
            )));
        };
        if record.session != config.session {
            return Err(invalid(format!(
                "the store at {shown} belongs to session {:#x} and SessionConfig::session \
                 is {:#x}",
                record.session, config.session
            )));
        }
        let initial: Vec<Uid> = record
            .roster
            .iter()
            .filter_map(|u| parse_uid(u))
            .map(Uid)
            .collect();
        let me = parse_uid(&config.uid);
        if me.is_none_or(|me| !initial.contains(&Uid(me))) {
            return Err(invalid(format!(
                "this device ({}) joined after the session started, and only a starting \
                 member resumes, because only a starting member can hold a voting seat. \
                 Rejoin as a newcomer: a new SessionConfig::uid, Session::new, a new \
                 cell_storage directory, then request_join. It takes a new seat under the \
                 admission policy, so a sponsored session needs a sponsor again and a \
                 closed one will not admit it. Never reuse this identifier with an empty \
                 store: it could issue a marker identifier twice",
                config.uid
            )));
        }
        config.capacity = record.capacity;
        config.marker_cap = record.marker_cap as usize;
        config.leader = me == initial.first().map(|u| u.0);
        let startup = Startup::Resume;
        let mut session = Self::shared_objects(
            config,
            utc_base_us,
            &initial,
            now,
            dir,
            startup,
            record.cells,
        )?;
        session.policy = record.start.and_then(AdmissionPolicy::from_code);
        session.seat_base = record.epoch;
        session.start_wire = Some(Arc::new(wire));
        session.cell_dir = Some(dir.to_path_buf());
        Ok(session)
    }

    /// Reserve two state emissions per opportunity plus a withdrawal and rounding margin.
    /// The harness increments the returned counter before use. No event IDs are allocated.
    pub fn reserve_state_sequences(&mut self, opportunities: i64) -> io::Result<i64> {
        let store = self.store.as_mut().ok_or_else(|| {
            invalid("this session has no durable store; only a durable session reserves state sequences")
        })?;
        let start = store.state_limit;
        let end = start
            .saturating_add(opportunities.saturating_mul(2))
            .saturating_add(4);
        if opportunities < 0 || end >= 1_000_000_000 {
            return Err(invalid(format!(
                "reserving {opportunities} opportunities from {start} would pass the \
                 avatar-state sequence limit of 1,000,000,000. This device has used its \
                 range over many restarts or long runs; start a new session"
            )));
        }
        store.state_limit = end;
        if !self.checkpoint() {
            return Err(io::Error::other(format!(
                "could not save the reserved avatar-state sequence range to the authority \
                 store: {}",
                self.storage_error
                    .as_ref()
                    .map_or("no cause recorded".to_string(), |e| e.to_string())
            )));
        }
        Ok(start)
    }

    /// An I/O failure permanently fences this instance. Drop it and resume from disk.
    pub fn storage_error(&self) -> Option<&io::Error> {
        self.storage_error.as_ref()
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
