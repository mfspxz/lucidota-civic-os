//! The community view: one tenant's committed state,
//! projected into a single deterministic document.
//!
//! Enumeration runs over the tenant's receipt export — the
//! chain is the index of what exists — and each entity is
//! then read through the store's shared-reference getters.
//! Bodies of published content come from the kernel's
//! published question, never from the store directly: a
//! projection inherits the reader's door, it does not build
//! a second one. Posture comes from the kernel's sync-state
//! question, so a `Conflicted` entity renders as conflicted
//! — projections render state, including the uncomfortable
//! parts (§11, §12).

// Store reads go through the kernel's shared store
// reference; the per-entity trait methods arrive via the
// `Repository` supertrait surface, so no store trait is
// imported — or needed — by name.
use civic_core::{
    verify_chain, AuthenticatedPrincipal, Kernel, PublicationState, ReadOutcome, ReceiptEvent,
    Repository, SyncEntityKind, TenantId,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    /// A store read failed underneath the projection.
    Store(String),
    /// The kernel holds no tenant under this id. A
    /// projection of nothing is an error, not an empty
    /// view — an empty view would be a claim about a
    /// tenant that does not exist.
    UnknownTenant(TenantId),
}

impl fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectionError::Store(e) => write!(f, "store read failed: {e}"),
            ProjectionError::UnknownTenant(t) => write!(f, "unknown tenant: {t}"),
        }
    }
}

impl std::error::Error for ProjectionError {}

pub(crate) fn store_err<E: fmt::Debug>(e: E) -> ProjectionError {
    ProjectionError::Store(format!("{e:?}"))
}

/// The read handle. An immutable borrow of a kernel and
/// nothing else: this type is the whole of a projection's
/// access to the world. It cannot be constructed from a
/// store, a receipt list, or anything a caller could have
/// fabricated — the reads it performs are the kernel's own.
///
/// The no-mutation property is compile-level, and the
/// Phase 12 hostile review proves it with a doctest that
/// must NOT compile — a projection attempting the kernel's
/// mutation path through its read handle:
///
/// ```compile_fail
/// use civic_project::ReadView;
/// use civic_core::Request;
///
/// fn projection_attempts_mutation<S: civic_core::Repository>(
///     view: &ReadView<'_, S>,
///     req: &Request,
/// ) {
///     // `execute` takes `&mut self`; the view holds only
///     // `&Kernel`, so this line is the compile error the
///     // whole projection layer's safety rests on.
///     view.kernel().execute(req, 0);
/// }
/// ```
pub struct ReadView<'a, S: Repository> {
    kernel: &'a Kernel<S>,
}

impl<'a, S: Repository> ReadView<'a, S> {
    pub fn new(kernel: &'a Kernel<S>) -> Self {
        Self { kernel }
    }

    /// The kernel behind the handle, for the kernel's own
    /// read questions. Still an immutable borrow.
    pub fn kernel(&self) -> &Kernel<S> {
        self.kernel
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PersonView {
    pub id: String,
    pub display_name: String,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OrganizationView {
    pub id: String,
    pub name: String,
    /// The tenant's presentation noun for an organization,
    /// from the tenant configuration's vocabulary — data,
    /// resolved here because a view is presentation (§4).
    pub noun: String,
    pub revision: u64,
    pub sync_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectView {
    pub id: String,
    pub organization: String,
    pub name: String,
    pub revision: u64,
    pub sync_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkOrderView {
    pub id: String,
    pub project: String,
    pub title: String,
    pub state: String,
    pub revision: u64,
    pub sync_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlaceView {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub sync_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EventView {
    pub id: String,
    pub title: String,
    pub place: Option<String>,
    /// Start times of the event's schedule occurrences'
    /// first instances, ascending — when it next happens
    /// is read-side arithmetic over committed schedules.
    pub schedule_first_starts: Vec<i64>,
    pub revision: u64,
    pub sync_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SectionView {
    pub key: String,
    pub heading: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PublishedDocumentView {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub author: String,
    pub published_revision: u64,
    pub sections: Vec<SectionView>,
}

/// A preserved mesh conflict, rendered — never resolved,
/// hidden, or summarised away by the projection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConflictView {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    /// `open`, or `resolved` with the winner named.
    pub state: String,
    /// The entity's posture as the kernel's question
    /// answers it now: an open conflict reads `Conflicted`.
    pub entity_sync_state: String,
    pub origin: String,
    pub origin_seq: u64,
    pub local_revision: u64,
    pub remote_expected_revision: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChainView {
    /// Receipts in this tenant's export.
    pub tenant_receipts: usize,
    /// Whether the full chain the export was drawn from
    /// verifies (sequence, links, content ids recomputed).
    pub chain_verified: bool,
    /// Content id of the full chain's head receipt.
    pub head: Option<String>,
}

/// One tenant, projected. Deterministic: every list is
/// sorted by id, every map is a `BTreeMap`, and the digest
/// is taken over the canonical serialisation of the view
/// itself — the same committed state projects to the same
/// document, byte for byte, on every run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommunityView {
    pub tenant: String,
    pub display_name: String,
    /// The tenant's presentation vocabulary, verbatim from
    /// its configuration.
    pub nouns: BTreeMap<String, String>,
    pub people: Vec<PersonView>,
    pub organizations: Vec<OrganizationView>,
    pub projects: Vec<ProjectView>,
    pub work_orders: Vec<WorkOrderView>,
    pub places: Vec<PlaceView>,
    pub events: Vec<EventView>,
    pub published_documents: Vec<PublishedDocumentView>,
    pub conflicts: Vec<ConflictView>,
    pub chain: ChainView,
    /// sha256 over the canonical serialisation of this
    /// view with `digest` empty.
    pub digest: String,
}

impl CommunityView {
    fn compute_digest(&self) -> String {
        let mut bare = self.clone();
        bare.digest = String::new();
        let canonical = serde_json::to_string(&bare).expect("view serialises");
        hex::encode(Sha256::digest(canonical.as_bytes()))
    }
}

/// Entity ids of one kind, in chain order, deduplicated —
/// the receipt export read as an index.
fn ids_for(receipts: &[civic_core::Receipt], event: ReceiptEvent) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for r in receipts {
        if r.event == event && !ids.contains(&r.entity) {
            ids.push(r.entity.clone());
        }
    }
    ids
}

impl<'a, S: Repository> ReadView<'a, S> {
    /// One entity's posture, asked of the kernel. Any
    /// outcome other than a grant is rendered as its typed
    /// name: a projection reports the question's answer, it
    /// does not invent a posture.
    fn posture(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
        reader: Option<&AuthenticatedPrincipal>,
    ) -> String {
        match self.kernel.sync_state(tenant, kind, entity_id, reader) {
            ReadOutcome::Granted(state) => format!("{state:?}"),
            ReadOutcome::Denied(_) => "Denied".to_string(),
            ReadOutcome::Unknown(_) => "Unknown".to_string(),
            ReadOutcome::BoundaryViolation(_) => "BoundaryViolation".to_string(),
        }
    }

    /// Project one tenant's committed state into a
    /// [`CommunityView`]. Pure: reads only, through the
    /// handle, and returns a value.
    pub fn community_view(
        &self,
        tenant: &TenantId,
        reader: Option<&AuthenticatedPrincipal>,
    ) -> Result<CommunityView, ProjectionError> {
        let store = self.kernel.store();
        let tenant_rec = store
            .get_tenant(tenant)
            .map_err(store_err)?
            .ok_or_else(|| ProjectionError::UnknownTenant(tenant.clone()))?;
        let config = tenant_rec.configuration;
        let org_noun = config
            .vocabulary
            .get("organization")
            .cloned()
            .unwrap_or_else(|| "Organization".to_string());

        let export = self.kernel.export_receipts(tenant).map_err(store_err)?;
        let full_chain = self.kernel.receipts().map_err(store_err)?;
        let chain = ChainView {
            tenant_receipts: export.len(),
            chain_verified: verify_chain(&full_chain).is_ok(),
            head: full_chain.last().map(|r| r.id.clone()),
        };

        let mut people = Vec::new();
        for id in ids_for(&export, ReceiptEvent::PersonCreated) {
            let pid = civic_core::PersonId::new(&id);
            if let Some(p) = store.get_person(tenant, &pid).map_err(store_err)? {
                people.push(PersonView {
                    id: p.id.to_string(),
                    display_name: p.display_name,
                    revision: p.revision.0,
                });
            }
        }
        people.sort_by(|a, b| a.id.cmp(&b.id));

        let mut organizations = Vec::new();
        for id in ids_for(&export, ReceiptEvent::OrganizationCreated) {
            let oid = civic_core::OrganizationId::new(&id);
            if let Some(o) = store.get_organization(tenant, &oid).map_err(store_err)? {
                organizations.push(OrganizationView {
                    sync_state: self.posture(
                        tenant,
                        SyncEntityKind::Organization,
                        &o.id.to_string(),
                        reader,
                    ),
                    id: o.id.to_string(),
                    name: o.name,
                    noun: org_noun.clone(),
                    revision: o.revision.0,
                });
            }
        }
        organizations.sort_by(|a, b| a.id.cmp(&b.id));

        let mut projects = Vec::new();
        for id in ids_for(&export, ReceiptEvent::ProjectCreated) {
            let pid = civic_core::ProjectId::new(&id);
            if let Some(p) = store.get_project(tenant, &pid).map_err(store_err)? {
                projects.push(ProjectView {
                    sync_state: self.posture(
                        tenant,
                        SyncEntityKind::Project,
                        &p.id.to_string(),
                        reader,
                    ),
                    id: p.id.to_string(),
                    organization: p.organization.to_string(),
                    name: p.name,
                    revision: p.revision.0,
                });
            }
        }
        projects.sort_by(|a, b| a.id.cmp(&b.id));

        let mut work_orders = Vec::new();
        for id in ids_for(&export, ReceiptEvent::WorkOrderCreated) {
            let wid = civic_core::WorkOrderId::new(&id);
            if let Some(w) = store.get_work_order(tenant, &wid).map_err(store_err)? {
                work_orders.push(WorkOrderView {
                    sync_state: self.posture(
                        tenant,
                        SyncEntityKind::WorkOrder,
                        &w.id.to_string(),
                        reader,
                    ),
                    id: w.id.to_string(),
                    project: w.project.to_string(),
                    title: w.title,
                    state: format!("{:?}", w.state),
                    revision: w.revision.0,
                });
            }
        }
        work_orders.sort_by(|a, b| a.id.cmp(&b.id));

        let mut places = Vec::new();
        for id in ids_for(&export, ReceiptEvent::PlaceCreated) {
            let pid = civic_core::PlaceId::new(&id);
            if let Some(p) = store.get_place(tenant, &pid).map_err(store_err)? {
                places.push(PlaceView {
                    sync_state: self.posture(
                        tenant,
                        SyncEntityKind::Place,
                        &p.id.to_string(),
                        reader,
                    ),
                    id: p.id.to_string(),
                    name: p.name,
                    revision: p.revision.0,
                });
            }
        }
        places.sort_by(|a, b| a.id.cmp(&b.id));

        // Schedules grouped by their event, for the events
        // section's first-start list.
        let mut starts_by_event: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for id in ids_for(&export, ReceiptEvent::ScheduleDefined) {
            let sid = civic_core::ScheduleId::new(&id);
            if let Some(s) = store.get_schedule(tenant, &sid).map_err(store_err)? {
                starts_by_event
                    .entry(s.event.to_string())
                    .or_default()
                    .push(s.first_start);
            }
        }
        for starts in starts_by_event.values_mut() {
            starts.sort_unstable();
        }

        let mut events = Vec::new();
        for id in ids_for(&export, ReceiptEvent::EventCreated) {
            let eid = civic_core::EventId::new(&id);
            if let Some(e) = store.get_event(tenant, &eid).map_err(store_err)? {
                events.push(EventView {
                    schedule_first_starts: starts_by_event
                        .get(&e.id.to_string())
                        .cloned()
                        .unwrap_or_default(),
                    sync_state: self.posture(
                        tenant,
                        SyncEntityKind::Event,
                        &e.id.to_string(),
                        reader,
                    ),
                    id: e.id.to_string(),
                    title: e.title,
                    place: e.place.map(|p| p.to_string()),
                    revision: e.revision.0,
                });
            }
        }
        events.sort_by(|a, b| a.id.cmp(&b.id));

        let mut published_documents = Vec::new();
        for id in ids_for(&export, ReceiptEvent::DocumentCreated) {
            let did = civic_core::ContentDocumentId::new(&id);
            let Some(doc) = store.get_document(tenant, &did).map_err(store_err)? else {
                continue;
            };
            if doc.state != PublicationState::Published {
                continue;
            }
            // The body comes through the kernel's published
            // question — the reader's door — not from the
            // store. A non-grant here means the committed
            // state and the question disagree; the document
            // is omitted rather than served from a side
            // channel, and the omission is visible in the
            // receipt counts.
            if let ReadOutcome::Granted(rev) = self.kernel.published_content(tenant, &did, reader) {
                published_documents.push(PublishedDocumentView {
                    id: doc.id.to_string(),
                    kind: doc.kind,
                    title: doc.title,
                    author: doc.author.to_string(),
                    published_revision: rev.content_revision,
                    sections: rev
                        .sections
                        .into_iter()
                        .map(|s| SectionView {
                            key: s.key,
                            heading: s.heading,
                            body: s.body,
                        })
                        .collect(),
                });
            }
        }
        published_documents.sort_by(|a, b| a.id.cmp(&b.id));

        let mut conflicts = Vec::new();
        for c in store.conflicts_in_tenant(tenant).map_err(store_err)? {
            let state = match &c.state {
                civic_core::ConflictState::Open => "open".to_string(),
                civic_core::ConflictState::Resolved { winner, .. } => {
                    format!("resolved-{winner:?}")
                }
            };
            conflicts.push(ConflictView {
                entity_sync_state: self.posture(tenant, c.entity_kind, &c.entity_id, reader),
                id: c.id.to_string(),
                entity_kind: c.entity_kind.name().to_string(),
                entity_id: c.entity_id,
                state,
                origin: c.origin.to_string(),
                origin_seq: c.origin_seq,
                local_revision: c.local_revision,
                remote_expected_revision: c.remote_expected_revision.map(|r| r.0),
            });
        }
        conflicts.sort_by(|a, b| a.id.cmp(&b.id));

        let mut view = CommunityView {
            tenant: tenant.to_string(),
            display_name: config.display_name,
            nouns: config.vocabulary,
            people,
            organizations,
            projects,
            work_orders,
            places,
            events,
            published_documents,
            conflicts,
            chain,
            digest: String::new(),
        };
        view.digest = view.compute_digest();
        Ok(view)
    }
}
