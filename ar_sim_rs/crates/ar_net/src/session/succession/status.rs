//! What the application may know about the writer's office and about its own requests.
//! A device's own writer flag is a belief, not proof: for an instant two devices can both
//! hold it, in different terms. So nothing here reports success from that flag. A request
//! succeeds when its decision is committed, and the outcome names the revision.
use super::*;
use crate::api::{AuthorityView, Outcome, RequestId};
use cot_draft::authority::MarkerEdit;

/// The outcomes this device remembers; older ones are answered from the marker map.
const OUTCOMES_KEPT: usize = 64;

fn request(op: &MarkerEdit) -> RequestId {
    RequestId {
        marker: op.item,
        delete: op.point.is_none(),
    }
}

impl Session {
    /// The writer's office as this device last saw it committed, and how fresh its
    /// evidence is (HICD 4.16). None outside a session with a vote.
    pub fn authority(&self, now: u64) -> Option<AuthorityView> {
        let s = self.succession.as_ref()?;
        let term = s.committed.term;
        let writer = Uid(*s.committed.roster.get(owner(term))?);
        // The writer's evidence is a majority that answered one of its rounds or, with
        // rotating voters, was heard present; anyone else's is the writer's last heartbeat.
        let evidence = if self.config.leader {
            let present = s
                .rotation
                .as_ref()
                .and_then(|r| r.quorum_seen(s.committed.seats));
            present.max(s.last_quorum)
        } else {
            Some(s.last_beat)
        };
        Some(AuthorityView {
            writer,
            term,
            epoch: s.committed.epoch,
            revision: self.revision,
            local_writer: self.config.leader,
            evidence_age_ns: evidence.map(|at| now.saturating_sub(at)),
            syncing: s.sync_after_restart || s.recover_writer || s.map_withheld,
            change_pending: s.round.is_some() || s.retry.is_some(),
            storage_ok: self.storage_error.is_none(),
        })
    }

    /// What became of a marker request this device made (HICD 4.16). `Pending` while the
    /// voters have not decided; the library retries it across a writer change, so one
    /// request has one outcome. A request it no longer remembers is answered from the
    /// committed map, which also resolves an `Unknown`. None if it never made the request
    /// and the map does not show its effect.
    pub fn request_outcome(&self, id: RequestId) -> Option<Outcome> {
        let s = self.succession.as_ref()?;
        let objects = s.objects.as_ref()?;
        let stored = s.outcomes.iter().rev().find(|(request, _)| *request == id);
        let stored = stored.map(|(_, outcome)| *outcome);
        if matches!(stored, Some(Outcome::Committed { .. } | Outcome::Refused)) {
            return stored;
        }
        if objects.intent.as_ref().map(request) == Some(id) {
            return Some(Outcome::Pending);
        }
        // The map is the record: a marker that is there was created, and one that is a
        // tombstone was deleted, whoever's message carried the news.
        let done = match (objects.items.get(&id.marker), id.delete) {
            (Some(_), false) => true,
            (Some(held), true) => held.point.is_none(),
            (None, _) => false,
        };
        match (done && self.objects_synced(), stored) {
            (true, _) => Some(Outcome::Committed { revision: None }),
            (false, stored) => stored,
        }
    }

    /// This device has left: a request still pending will be decided unseen.
    pub(in crate::session) fn abandon_requests(&mut self) {
        if self.pending_marker().is_some() {
            self.reconcile_intent();
        }
    }

    /// Records a request's outcome and tells the application once it is final.
    pub(super) fn settle(&mut self, op: &MarkerEdit, outcome: Outcome) {
        let id = request(op);
        let s = self.succession.as_mut().unwrap();
        if s.outcomes
            .iter()
            .rev()
            .find(|(held, _)| *held == id)
            .map(|(_, o)| *o)
            == Some(outcome)
        {
            return;
        }
        s.outcomes.retain(|(held, _)| *held != id);
        s.outcomes.push_back((id, outcome));
        if s.outcomes.len() > OUTCOMES_KEPT {
            s.outcomes.pop_front();
        }
        if outcome != Outcome::Pending {
            let request = id;
            self.indications
                .push(Indication::RequestOutcome { request, outcome });
        }
    }

    /// The write path's cost so far, for a device with a durable store (HICD 4.16).
    pub fn storage_timing(&self) -> Option<crate::api::StorageTiming> {
        self.store.as_ref().map(storage::Store::timing)
    }
}
