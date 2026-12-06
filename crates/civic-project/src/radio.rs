//! The curated stream (source autopsy row 38, "Radio") in
//! its honest form.
//!
//! Phase 7 rejected Radio as a core primitive: nothing in
//! a feed mutates, and Now / Up-next in the source was
//! already derived at read (`lib/radio.ts`). What was
//! missing was the substrate — published documents and
//! scheduled events under one kernel — and a named place
//! for the curation to live. This is that place: a stream
//! is a projection over published documents and events,
//! computed read-side, and the curation itself (which
//! document kinds feed the stream) is tenant data, named
//! by the World Pack, not compiled in here.
//!
//! The ordering is evidence, not vibes: a document's
//! position in the stream is the chain position of its
//! latest `DocumentPublished` receipt, and an event's
//! position is its earliest schedule start. Both are facts
//! of the committed record, so the stream is deterministic
//! and digest-stable like every other projection here.

use crate::view::{store_err, ProjectionError, ReadView};
use civic_core::{AuthenticatedPrincipal, PublicationState, ReceiptEvent, Repository, TenantId};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum StreamEntry {
    /// A published document in one of the stream's kinds.
    Document {
        id: String,
        kind: String,
        title: String,
        published_revision: u64,
    },
    /// An event, at its next scheduled start.
    Event {
        id: String,
        title: String,
        place: Option<String>,
        next_start: i64,
    },
}

/// A curated stream over one tenant, computed read-side.
///
/// `now` is the most recently published stream document —
/// the latest editorial act is what is "on". `recent` is
/// the rest of the published stream documents, newest
/// first. `up_next` is the tenant's scheduled events,
/// earliest start first. A stream with nothing published
/// has `now: None`: the projection reports silence as
/// silence, it does not fill it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RadioStream {
    pub tenant: String,
    /// The document kinds this stream curates — echoed so
    /// a rendered stream names its own curation rule.
    pub kinds: Vec<String>,
    pub now: Option<StreamEntry>,
    pub recent: Vec<StreamEntry>,
    pub up_next: Vec<StreamEntry>,
    /// sha256 over the canonical serialisation of this
    /// stream with `digest` empty.
    pub digest: String,
}

impl RadioStream {
    fn compute_digest(&self) -> String {
        let mut bare = self.clone();
        bare.digest = String::new();
        let canonical = serde_json::to_string(&bare).expect("stream serialises");
        hex::encode(Sha256::digest(canonical.as_bytes()))
    }
}

impl<'a, S: Repository> ReadView<'a, S> {
    /// Compute the tenant's curated stream. `stream_kinds`
    /// is the curation — tenant data (a World Pack names
    /// it); an empty list is a stream that curates nothing,
    /// which is a legitimate configuration, not an error.
    pub fn radio_stream(
        &self,
        tenant: &TenantId,
        _reader: Option<&AuthenticatedPrincipal>,
        stream_kinds: &[String],
    ) -> Result<RadioStream, ProjectionError> {
        let store = self.kernel().store();
        if store.get_tenant(tenant).map_err(store_err)?.is_none() {
            return Err(ProjectionError::UnknownTenant(tenant.clone()));
        }
        let export = self.kernel().export_receipts(tenant).map_err(store_err)?;

        // Latest publish position per document, from the
        // chain: the stream's ordering evidence.
        let mut publish_seq: std::collections::BTreeMap<String, u64> =
            std::collections::BTreeMap::new();
        for r in &export {
            if r.event == ReceiptEvent::DocumentPublished {
                publish_seq.insert(r.entity.clone(), r.seq);
            }
        }

        let mut docs: Vec<(u64, StreamEntry)> = Vec::new();
        for kind in stream_kinds {
            for doc in store.documents_of_kind(tenant, kind).map_err(store_err)? {
                if doc.state != PublicationState::Published {
                    continue;
                }
                let (Some(&seq), Some(published_revision)) =
                    (publish_seq.get(&doc.id.to_string()), doc.published_revision)
                else {
                    continue;
                };
                docs.push((
                    seq,
                    StreamEntry::Document {
                        id: doc.id.to_string(),
                        kind: doc.kind,
                        title: doc.title,
                        published_revision,
                    },
                ));
            }
        }
        // Newest publication first; the sort is stable and
        // chain positions are unique, so the order is total.
        docs.sort_by_key(|a| std::cmp::Reverse(a.0));
        let mut docs = docs.into_iter().map(|(_, e)| e);
        let now = docs.next();
        let recent: Vec<StreamEntry> = docs.collect();

        // Events by earliest schedule start. An event with
        // no schedule has no next start and is not "up
        // next" — it may exist, but the stream cannot
        // honestly place it in a schedule order.
        let mut starts_by_event: std::collections::BTreeMap<String, i64> =
            std::collections::BTreeMap::new();
        for r in &export {
            if r.event != ReceiptEvent::ScheduleDefined {
                continue;
            }
            let sid = civic_core::ScheduleId::new(&r.entity);
            if let Some(s) = store.get_schedule(tenant, &sid).map_err(store_err)? {
                let key = s.event.to_string();
                starts_by_event
                    .entry(key)
                    .and_modify(|e| *e = (*e).min(s.first_start))
                    .or_insert(s.first_start);
            }
        }
        let mut up_next: Vec<(i64, String, StreamEntry)> = Vec::new();
        for (event_id, next_start) in &starts_by_event {
            let eid = civic_core::EventId::new(event_id);
            if let Some(e) = store.get_event(tenant, &eid).map_err(store_err)? {
                up_next.push((
                    *next_start,
                    e.id.to_string(),
                    StreamEntry::Event {
                        id: e.id.to_string(),
                        title: e.title,
                        place: e.place.map(|p| p.to_string()),
                        next_start: *next_start,
                    },
                ));
            }
        }
        up_next.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let up_next = up_next.into_iter().map(|(_, _, e)| e).collect();

        let mut stream = RadioStream {
            tenant: tenant.to_string(),
            kinds: stream_kinds.to_vec(),
            now,
            recent,
            up_next,
            digest: String::new(),
        };
        stream.digest = stream.compute_digest();
        Ok(stream)
    }
}
