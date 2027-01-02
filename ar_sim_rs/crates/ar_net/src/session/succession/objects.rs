//! Only confirmed revisions change what the application sees. A pending
//! request is a durable retry record, not a grant or a vote.
use super::*;
use cot_draft::authority::{MarkerEdit, MarkerPoint};

pub(super) struct Objects {
    limit: usize,
    pub(super) items: BTreeMap<ItemId, MarkerEdit>,
    pub(super) sequence: i64,
    pub(super) intent: Option<MarkerEdit>,
    next: u64,
    queue: VecDeque<MarkerEdit>,
    pub(super) announced: bool,
    pub(super) boot: u64,
    pub(super) challenge: Option<u64>,
    pub(super) replies: BTreeMap<usize, u64>,
}
impl Objects {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            items: BTreeMap::new(),
            sequence: 0,
            intent: None,
            next: 0,
            queue: VecDeque::new(),
            announced: false,
            boot: 0,
            challenge: None,
            replies: BTreeMap::new(),
        }
    }
    pub(super) fn apply(&mut self, op: MarkerEdit) {
        self.items.insert(op.item, op);
    }
    pub(super) fn queue(&mut self, op: MarkerEdit) {
        // At most one outstanding request per participant. A lost request
        // is retried by its owner after the writer or the ballot changes.
        if !self.queue.iter().any(|e| e.actor == op.actor) {
            self.queue.push_back(op);
        }
    }
}
impl Succession {
    pub(super) fn valid_edit(&self, op: MarkerEdit) -> bool {
        let Some(o) = &self.objects else { return false };
        if !self.member(op.actor as usize) || op.item.sequence <= 0 {
            return false;
        }
        // Without the map a device cannot check an edit against it: it takes the voters'
        // word, as it does for the commit that carries the edit.
        if self.map_withheld {
            return true;
        }
        match op.point {
            Some(_) => {
                op.item.owner == i32::from(op.actor)
                    && !o.items.contains_key(&op.item)
                    && o.items.len() < o.limit
            }
            None => o.items.get(&op.item).is_some_and(|m| m.point.is_some()),
        }
    }
}

impl Session {
    /// Persisted before a resumed shared-object session can publish.
    pub(crate) fn input_boot(&self) -> Option<u64> {
        self.succession.as_ref()?.objects.as_ref().map(|o| o.boot)
    }

    pub(in crate::session) fn object_limit(&self) -> u8 {
        self.succession
            .as_ref()
            .and_then(|s| s.objects.as_ref())
            .map_or(0, |o| o.limit as u8)
    }

    pub(in crate::session) fn object_records(&self) -> Option<&BTreeMap<ItemId, MarkerEdit>> {
        self.succession.as_ref()?.objects.as_ref().map(|o| &o.items)
    }

    /// Last locally confirmed points and tombstones, after restart synchronization.
    /// A missing snapshot means the application should withhold the marker layer.
    pub fn shared_snapshot(&self) -> Option<&BTreeMap<ItemId, MarkerEdit>> {
        if !self.markers_ready() {
            return None;
        }
        self.object_records()
    }

    pub(in crate::session) fn objects_synced(&self) -> bool {
        self.storage_error.is_none()
            && self.succession.as_ref().is_some_and(|s| {
                s.objects.as_ref().is_some_and(|o| o.challenge.is_none())
                    && !s.sync_after_restart
                    && !s.recover_writer
                    && !s.map_withheld
            })
    }

    pub(in crate::session) fn objects_ready(&mut self) {
        if self.succession.as_ref().is_some_and(|s| s.map_withheld) {
            return;
        }
        self.map_confirmed();
        if let Some(o) = self.succession.as_mut().and_then(|s| s.objects.as_mut()) {
            o.challenge = None;
            if !o.announced {
                o.announced = true;
                self.indications.push(Indication::MarkersReady);
            }
        }
    }

    /// Queue an immutable point. The returned ID is provisional until the
    /// committed snapshot contains it. A different winner can fill the cap.
    pub fn request_marker(&mut self, point: MarkerPoint) -> Result<ItemId, Refusal> {
        self.may_hold("request_marker")?;
        let actor = self.index().ok_or(Refusal::NotMember)?;
        let intent = self
            .succession
            .as_ref()
            .and_then(|s| s.objects.as_ref())
            .map(|o| o.intent);
        let why = match intent {
            None => Some((
                Refusal::Capability,
                "this is not a shared-objects session; create it with \
                 Session::shared_objects, or call place_marker"
                    .to_string(),
            )),
            Some(Some(op)) => Some((
                Refusal::NotReady,
                format!(
                    "this device already has a marker request outstanding ({}:{}), and one \
                     goes at a time. It is retried every 300 ms until the voters decide; \
                     watch pending_marker() and on_marker_changed",
                    op.item.owner, op.item.sequence
                ),
            )),
            Some(None) => None,
        };
        if let Some((refusal, why)) = why {
            return Err(self.refuse("request_marker", refusal, why));
        }
        let o = self
            .succession
            .as_mut()
            .and_then(|s| s.objects.as_mut())
            .ok_or(Refusal::Capability)?;
        let Some(sequence) = o.sequence.checked_add(1) else {
            let why = "this device has used every marker sequence number; start a new session";
            return Err(self.refuse("request_marker", Refusal::TooLate, why.to_string()));
        };
        let o = self.succession.as_mut().unwrap().objects.as_mut().unwrap();
        o.sequence = sequence;
        let item = ItemId {
            owner: actor,
            sequence: o.sequence,
        };
        self.start_edit(MarkerEdit {
            actor: actor as u8,
            item,
            point: Some(point),
        })?;
        Ok(item)
    }

    /// Any admitted peer can request deletion of an existing live point.
    pub fn request_tombstone(&mut self, item: ItemId) -> Result<(), Refusal> {
        let Some(actor) = self.index().map(|index| index as u8) else {
            let why = format!("this device is {:?}, not a member", self.state);
            return Err(self.refuse("request_tombstone", Refusal::NotMember, why));
        };
        if !self.markers_ready() {
            let why = "the writer has not yet confirmed this device's marker map; wait for \
                       on_markers_ready"
                .to_string();
            return Err(self.refuse("request_tombstone", Refusal::NotReady, why));
        }
        let op = MarkerEdit {
            actor,
            item,
            point: None,
        };
        let Some(s) = self.succession.as_ref().filter(|s| s.objects.is_some()) else {
            let why = "this is not a shared-objects session; create it with \
                       Session::shared_objects, or call delete_marker"
                .to_string();
            return Err(self.refuse("request_tombstone", Refusal::Capability, why));
        };
        if !s.valid_edit(op) {
            let why = format!(
                "marker {}:{} is not live in the committed map: it was never granted, or \
                 it is already a tombstone",
                item.owner, item.sequence
            );
            return Err(self.refuse("request_tombstone", Refusal::UnknownMarker, why));
        }
        self.start_edit(op)
    }

    fn start_edit(&mut self, op: MarkerEdit) -> Result<(), Refusal> {
        let o = self.succession.as_mut().unwrap().objects.as_mut().unwrap();
        if let Some(op) = o.intent {
            let why = format!(
                "this device already has a marker request outstanding ({}:{}), and one goes \
                 at a time; watch pending_marker() and on_marker_changed",
                op.item.owner, op.item.sequence
            );
            return Err(self.refuse("marker_request", Refusal::NotReady, why));
        }
        o.intent = Some(op);
        o.next = 0;
        self.settle(&op, crate::api::Outcome::Pending);
        if !self.checkpoint() {
            let why = "the request could not be written to the durable store, so it was \
                       not sent; read Session::storage_error() and stop this instance"
                .to_string();
            return Err(self.refuse("marker_request", Refusal::NotReady, why));
        }
        Ok(())
    }

    /// Outstanding local operation, including one restored from disk.
    pub fn pending_marker(&self) -> Option<MarkerEdit> {
        self.succession.as_ref()?.objects.as_ref()?.intent
    }

    // Bind the response to this boot and roster index. A heartbeat or
    // a response delayed from the last process cannot unlock the snapshot.
    pub(super) fn check_snapshot(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        let Some(o) = s.objects.as_mut() else { return };
        if let Some(token) = o.challenge {
            if !s.recover_writer && now >= o.next {
                o.next = now.saturating_add(900 * MS);
                let term = s.committed.term;
                self.emit(self.revision, term, Action::Check(token), now, out);
            }
        }
    }

    pub(super) fn resumed(&mut self, me: usize, now: u64) -> std::io::Result<()> {
        let Some(o) = self.succession.as_mut().unwrap().objects.as_mut() else {
            return Ok(());
        };
        o.boot = o
            .boot
            .checked_add(1)
            .filter(|b| *b < crate::transport::INPUT_BOOTS)
            .ok_or_else(|| std::io::Error::other("boot counter exhausted"))?;
        o.challenge = Some(o.boot * 64 + me as u64);
        o.next = now.saturating_add(me as u64 * 25 * MS);
        if !self.checkpoint() {
            return Err(self.storage_error.take().unwrap());
        }
        Ok(())
    }

    pub(super) fn retry_edit(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        if !self.objects_synced() {
            return;
        }
        let s = self.succession.as_mut().unwrap();
        let o = s.objects.as_mut().unwrap();
        let Some(op) = o.intent else { return };
        if now < o.next {
            return;
        }
        o.next = now.saturating_add(300 * MS);
        if self.config.leader {
            o.queue(op);
        } else {
            let term = s.committed.term;
            self.emit(self.revision, term, Action::Request(op), now, out);
        }
    }

    pub(super) fn propose_queued_edit(&mut self, now: u64, out: &mut Vec<Outgoing>) {
        let s = self.succession.as_mut().unwrap();
        while let Some(edit) = s.objects.as_mut().and_then(|o| o.queue.pop_front()) {
            if s.valid_edit(edit) {
                let value = Decision {
                    edit: Some(edit),
                    ..s.committed.clone()
                };
                let _ = self.propose(value, now, out);
                break;
            }
        }
    }

    // The same checkpoint includes the learned revision and outstanding
    // intent. Reconcile on replay as well, so a crash needs no second write.
    pub(super) fn reconcile_intent(&mut self) {
        let Some(op) = self.pending_marker() else {
            return;
        };
        let s = self.succession.as_mut().unwrap();
        if s.valid_edit(op) && !s.committed.closed && self.state != State::Left {
            return;
        }
        let o = s.objects.as_mut().unwrap();
        o.intent = None;
        let id = op.item;
        // One outcome a request. The map settles it unless this device left or the
        // session closed first: then the decision may have been made unseen.
        let applied = match (o.items.get(&id), op.point) {
            (Some(_), Some(_)) => true,
            (Some(held), None) => held.point.is_none(),
            (None, _) => false,
        };
        let unseen = s.committed.closed || self.state == State::Left;
        let revision = Some(self.revision);
        self.settle(
            &op,
            match (applied, unseen) {
                (true, _) => crate::api::Outcome::Committed { revision },
                (false, true) => crate::api::Outcome::Unknown,
                (false, false) => crate::api::Outcome::Refused,
            },
        );
        let o = self.succession.as_mut().unwrap().objects.as_mut().unwrap();
        if op.point.is_some() && !o.items.contains_key(&id) {
            self.counters.markers_refused += 1;
            self.note(
                "marker_refused",
                id.owner as i64,
                id.sequence,
                self.revision as i64,
            );
        }
    }

    pub(super) fn learn_edit(&mut self, op: MarkerEdit) {
        let id = op.item;
        self.succession
            .as_mut()
            .unwrap()
            .objects
            .as_mut()
            .unwrap()
            .apply(op);
        self.reconcile_intent();
        let local = self.my_index == Some(i32::from(op.actor));
        let (change, what) = if op.point.is_some() {
            self.counters.markers_placed += u64::from(local);
            (MarkerChange::Created, "marker_committed")
        } else {
            self.counters.deletes_sent += u64::from(local);
            (MarkerChange::Deleted, "tombstone_committed")
        };
        self.note(what, i64::from(id.owner), id.sequence, self.revision as i64);
        // Replay can include creates that are already deleted. Wait for the
        // synchronized snapshot before exposing historical changes to the UI.
        if self.objects_synced() {
            self.indications
                .push(Indication::MarkerChanged { marker: id, change });
        }
    }
}
