//! Crash-consistent authority snapshots for trusted peers. One private directory per
//! (session, UID). The lock inode is stable across replacement of the data inode.
//! A missing or damaged snapshot is never interpreted as an empty voting history.
use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"ARVOTE01";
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
    Vec<(u64, u8, Record)>,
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
        let bytes = serde_json::to_vec(&snapshot)?;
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
        f.write_all(MAGIC)?;
        f.write_all(&crc32fast::hash(&bytes).to_le_bytes())?;
        f.write_all(&bytes)?;
        self.boundary(Boundary::FileSync)?;
        f.sync_all()?;
        drop(f);
        self.boundary(Boundary::Rename)?;
        fs::rename(tmp, self.dir.join("state"))?;
        self.boundary(Boundary::DirectorySync)?;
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
            || !bytes.starts_with(MAGIC)
            || bytes.len() < 12
            || bytes[8..12] != crc32fast::hash(&bytes[12..]).to_le_bytes()
        {
            return Err(invalid());
        }
        let (identity, history, promised, accepted, highest, serial_limit, state_limit, left): Snapshot =
            serde_json::from_slice(&bytes[12..]).map_err(|_| invalid())?;
        if self.identity != identity
            || highest < 64
            || highest < promised
            || !(0..1_000_000_000).contains(&state_limit)
            || !serial_limit.is_multiple_of(BLOCK)
        {
            return Err(invalid());
        }
        let capacity = identity.3;
        for (ballot, voters, value) in history {
            let value = decision(value);
            if ballot > highest || !s.valid_commit(ballot, voters, &value, capacity) {
                return Err(invalid());
            }
            s.committed = value.clone();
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
            let d = decision(d);
            if b <= s.committed.term
                || b > promised
                || !s.member(owner(b))
                || !s.valid(&d, capacity, b)
            {
                return Err(invalid());
            }
            s.accepted = Some((b, d));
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
        let mut session =
            Self::with_succession(config, utc_base_us, initial, now).map_err(|_| invalid())?;
        let me = session.index().ok_or_else(invalid)? as usize;
        let s = session.succession.as_mut().unwrap();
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
