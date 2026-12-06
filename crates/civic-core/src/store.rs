//! Repository traits (mission §9).
//!
//! Narrow, per-entity traits. Every query takes tenant context —
//! there is no tenant-less read in this trait surface, by
//! construction (§3). Mutations are commits against an expected
//! revision: `None` means "must not exist yet" (create), `Some(r)`
//! means "current revision must equal r". A mismatch is a typed
//! conflict, never a silent overwrite (ST-06).
//!
//! `locate_*` methods answer one question only — *which tenant, if
//! any, holds this id* — returning no entity data. They exist so
//! the kernel can distinguish a boundary violation (§3) from an
//! ordinary not-found without leaking cross-tenant content.

use crate::capability::{CapabilityGrant, Membership, Role};
use crate::content::{ContentDocument, ContentRevision};
use crate::domain::{Assignment, Dependency, Milestone, Organization, Project, WorkOrder};
use crate::events::{Event, Place, Reservation, Schedule, ScheduleOccurrence};
use crate::forms::{FileAccessGrant, FileReference, FormDefinition, FormRevision, Submission};
use crate::id::{
    AssignmentId, ContentDocumentId, ContentRevisionId, DependencyId, EventId, FileGrantId,
    FileReferenceId, FormDefinitionId, FormRevisionId, InventoryObservationId, MembershipId,
    MessageId, MilestoneId, NotificationPreferenceId, OccurrenceId, OrganizationId, OutboxEntryId,
    PersonId, PlaceId, ProjectId, RelationshipId, ReservationId, ResourceCommitmentId, ResourceId,
    ResourceNeedId, ResourceOfferId, Revision, RoleId, ScheduleId, SubmissionId, TenantId,
    WorkOrderId,
};
use crate::identity::{IdentityBinding, Person};
use crate::messaging::{Message, NotificationChannel, NotificationPreference, OutboxEntry};
use crate::receipt::{Receipt, ReceiptPage};
use crate::relationships::RelationshipDeclaration;
use crate::resources::{
    InventoryObservation, Resource, ResourceCommitment, ResourceNeed, ResourceOffer,
};
use crate::sync::{SyncEntityKind, SyncRecord};
use crate::tenant::Tenant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// Commit expected-revision mismatch.
    RevisionConflict {
        entity: String,
        expected: u64,
        actual: u64,
    },
    /// Create attempted over an existing entity.
    AlreadyExists { entity: String },
    /// The backend cannot serve the request. The kernel maps this
    /// to `AuthorizationVerdict::Unknown` — infrastructure failure
    /// is never authorization (§23).
    Unavailable(String),
    /// A line of the append log could not be replayed: the log
    /// is corrupt at `line` (1-based). Loading fails closed —
    /// a torn final line from a crash mid-append is reported
    /// here, never silently truncated or skipped, and a store
    /// that cannot account for its whole log does not open
    /// (Phase 9).
    CorruptLog { line: usize, detail: String },
}

/// What a storage adapter can honestly advertise (§9: a backend
/// that cannot provide an invariant cannot advertise support for
/// the relevant capability). Checked by the kernel at bind time;
/// an unfenced adapter never binds (ST-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreCapabilities {
    /// Every query is fenced by tenant context.
    pub tenant_fenced: bool,
    /// Commits enforce expected revisions atomically.
    pub revision_checked_commits: bool,
}

pub trait TenantStore {
    fn capabilities(&self) -> StoreCapabilities;
    fn get_tenant(&self, id: &TenantId) -> Result<Option<Tenant>, StoreError>;
    fn commit_tenant(
        &mut self,
        expected: Option<Revision>,
        tenant: Tenant,
    ) -> Result<(), StoreError>;
}

pub trait PersonStore {
    fn get_person(&self, tenant: &TenantId, id: &PersonId) -> Result<Option<Person>, StoreError>;
    fn locate_person(&self, id: &PersonId) -> Result<Option<TenantId>, StoreError>;
    fn commit_person(
        &mut self,
        expected: Option<Revision>,
        person: Person,
    ) -> Result<(), StoreError>;
}

pub trait IdentityBindingStore {
    fn get_binding(
        &self,
        tenant: &TenantId,
        id: &str,
    ) -> Result<Option<IdentityBinding>, StoreError>;
    fn commit_binding(
        &mut self,
        expected: Option<Revision>,
        binding: IdentityBinding,
    ) -> Result<(), StoreError>;
    fn bindings_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<IdentityBinding>, StoreError>;
}

pub trait OrganizationStore {
    fn get_organization(
        &self,
        tenant: &TenantId,
        id: &OrganizationId,
    ) -> Result<Option<Organization>, StoreError>;
    fn locate_organization(&self, id: &OrganizationId) -> Result<Option<TenantId>, StoreError>;
    fn commit_organization(
        &mut self,
        expected: Option<Revision>,
        org: Organization,
    ) -> Result<(), StoreError>;
}

pub trait MembershipStore {
    fn get_membership(
        &self,
        tenant: &TenantId,
        id: &MembershipId,
    ) -> Result<Option<Membership>, StoreError>;
    fn locate_membership(&self, id: &MembershipId) -> Result<Option<TenantId>, StoreError>;
    fn memberships_of_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Membership>, StoreError>;
    fn commit_membership(
        &mut self,
        expected: Option<Revision>,
        membership: Membership,
    ) -> Result<(), StoreError>;
}

pub trait RoleStore {
    fn get_role_by_name(&self, tenant: &TenantId, name: &str) -> Result<Option<Role>, StoreError>;
    fn get_role(&self, tenant: &TenantId, id: &RoleId) -> Result<Option<Role>, StoreError>;
    fn commit_role(&mut self, expected: Option<Revision>, role: Role) -> Result<(), StoreError>;
}

pub trait GrantStore {
    fn grants_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<CapabilityGrant>, StoreError>;
    fn all_grants(&self) -> Result<Vec<CapabilityGrant>, StoreError>;
    fn add_grant(&mut self, grant: CapabilityGrant) -> Result<(), StoreError>;
}

pub trait ProjectStore {
    fn get_project(&self, tenant: &TenantId, id: &ProjectId)
        -> Result<Option<Project>, StoreError>;
    fn locate_project(&self, id: &ProjectId) -> Result<Option<TenantId>, StoreError>;
    fn commit_project(
        &mut self,
        expected: Option<Revision>,
        project: Project,
    ) -> Result<(), StoreError>;
}

pub trait WorkOrderStore {
    fn get_work_order(
        &self,
        tenant: &TenantId,
        id: &WorkOrderId,
    ) -> Result<Option<WorkOrder>, StoreError>;
    fn locate_work_order(&self, id: &WorkOrderId) -> Result<Option<TenantId>, StoreError>;
    fn commit_work_order(
        &mut self,
        expected: Option<Revision>,
        work_order: WorkOrder,
    ) -> Result<(), StoreError>;
}

pub trait AssignmentStore {
    fn get_assignment(
        &self,
        tenant: &TenantId,
        id: &AssignmentId,
    ) -> Result<Option<Assignment>, StoreError>;
    fn locate_assignment(&self, id: &AssignmentId) -> Result<Option<TenantId>, StoreError>;
    /// Every assignment ever made for one work order in this
    /// tenant, in no promised order. The kernel reads this to find
    /// the live/completed assignment a verify or reject acts on —
    /// history included, because a declined or rejected assignment
    /// is still part of the work order's record.
    fn assignments_for_work_order(
        &self,
        tenant: &TenantId,
        work_order: &WorkOrderId,
    ) -> Result<Vec<Assignment>, StoreError>;
    fn commit_assignment(
        &mut self,
        expected: Option<Revision>,
        assignment: Assignment,
    ) -> Result<(), StoreError>;
}

pub trait DependencyStore {
    fn get_dependency(
        &self,
        tenant: &TenantId,
        id: &DependencyId,
    ) -> Result<Option<Dependency>, StoreError>;
    fn locate_dependency(&self, id: &DependencyId) -> Result<Option<TenantId>, StoreError>;
    /// Every dependency edge in the tenant. The kernel reads the
    /// whole graph to refuse cycles and to gate completion: both
    /// are graph properties, not single-edge lookups.
    fn dependencies_in_tenant(&self, tenant: &TenantId) -> Result<Vec<Dependency>, StoreError>;
    fn commit_dependency(
        &mut self,
        expected: Option<Revision>,
        dependency: Dependency,
    ) -> Result<(), StoreError>;
    /// Remove an edge. Removal is a commit like any other: the
    /// caller names the expected revision it read, so a removal
    /// racing an edit conflicts instead of silently winning.
    fn remove_dependency(
        &mut self,
        tenant: &TenantId,
        id: &DependencyId,
        expected: Revision,
    ) -> Result<(), StoreError>;
}

pub trait MilestoneStore {
    fn get_milestone(
        &self,
        tenant: &TenantId,
        id: &MilestoneId,
    ) -> Result<Option<Milestone>, StoreError>;
    fn locate_milestone(&self, id: &MilestoneId) -> Result<Option<TenantId>, StoreError>;
    fn commit_milestone(
        &mut self,
        expected: Option<Revision>,
        milestone: Milestone,
    ) -> Result<(), StoreError>;
}

pub trait PlaceStore {
    fn get_place(&self, tenant: &TenantId, id: &PlaceId) -> Result<Option<Place>, StoreError>;
    fn locate_place(&self, id: &PlaceId) -> Result<Option<TenantId>, StoreError>;
    fn commit_place(&mut self, expected: Option<Revision>, place: Place) -> Result<(), StoreError>;
}

pub trait EventStore {
    fn get_event(&self, tenant: &TenantId, id: &EventId) -> Result<Option<Event>, StoreError>;
    fn locate_event(&self, id: &EventId) -> Result<Option<TenantId>, StoreError>;
    fn commit_event(&mut self, expected: Option<Revision>, event: Event) -> Result<(), StoreError>;
}

pub trait ScheduleStore {
    fn get_schedule(
        &self,
        tenant: &TenantId,
        id: &ScheduleId,
    ) -> Result<Option<Schedule>, StoreError>;
    fn locate_schedule(&self, id: &ScheduleId) -> Result<Option<TenantId>, StoreError>;
    fn commit_schedule(
        &mut self,
        expected: Option<Revision>,
        schedule: Schedule,
    ) -> Result<(), StoreError>;
}

pub trait OccurrenceStore {
    fn get_occurrence(
        &self,
        tenant: &TenantId,
        id: &OccurrenceId,
    ) -> Result<Option<ScheduleOccurrence>, StoreError>;
    fn locate_occurrence(&self, id: &OccurrenceId) -> Result<Option<TenantId>, StoreError>;
    /// Every materialised occurrence of one schedule in this
    /// tenant, in expansion order. A read for projections and
    /// tests — note what it is NOT: there is no method anywhere
    /// in this surface that reports remaining capacity, and no
    /// commit path for `seats_taken` outside the kernel's
    /// reserve/cancel transactions (ST-03).
    fn occurrences_for_schedule(
        &self,
        tenant: &TenantId,
        schedule: &ScheduleId,
    ) -> Result<Vec<ScheduleOccurrence>, StoreError>;
    fn commit_occurrence(
        &mut self,
        expected: Option<Revision>,
        occurrence: ScheduleOccurrence,
    ) -> Result<(), StoreError>;
}

pub trait ReservationStore {
    fn get_reservation(
        &self,
        tenant: &TenantId,
        id: &ReservationId,
    ) -> Result<Option<Reservation>, StoreError>;
    fn locate_reservation(&self, id: &ReservationId) -> Result<Option<TenantId>, StoreError>;
    /// Every reservation ever made against one occurrence in
    /// this tenant, cancelled ones included: the kernel reads
    /// this to refuse a duplicate hold, and the record of who
    /// held a seat is part of the occurrence's history.
    fn reservations_for_occurrence(
        &self,
        tenant: &TenantId,
        occurrence: &OccurrenceId,
    ) -> Result<Vec<Reservation>, StoreError>;
    fn commit_reservation(
        &mut self,
        expected: Option<Revision>,
        reservation: Reservation,
    ) -> Result<(), StoreError>;
}

pub trait ResourceStore {
    fn get_resource(
        &self,
        tenant: &TenantId,
        id: &ResourceId,
    ) -> Result<Option<Resource>, StoreError>;
    fn locate_resource(&self, id: &ResourceId) -> Result<Option<TenantId>, StoreError>;
    fn commit_resource(
        &mut self,
        expected: Option<Revision>,
        resource: Resource,
    ) -> Result<(), StoreError>;
}

pub trait ResourceNeedStore {
    fn get_need(
        &self,
        tenant: &TenantId,
        id: &ResourceNeedId,
    ) -> Result<Option<ResourceNeed>, StoreError>;
    fn locate_need(&self, id: &ResourceNeedId) -> Result<Option<TenantId>, StoreError>;
    /// Every need posted for one resource in this tenant. A
    /// read for projections and tests.
    fn needs_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceNeed>, StoreError>;
    fn commit_need(
        &mut self,
        expected: Option<Revision>,
        need: ResourceNeed,
    ) -> Result<(), StoreError>;
}

pub trait ResourceOfferStore {
    fn get_offer(
        &self,
        tenant: &TenantId,
        id: &ResourceOfferId,
    ) -> Result<Option<ResourceOffer>, StoreError>;
    fn locate_offer(&self, id: &ResourceOfferId) -> Result<Option<TenantId>, StoreError>;
    /// Every offer posted for one resource in this tenant. A
    /// read for projections and tests — note what it is NOT:
    /// there is no method anywhere in this surface that reports
    /// an offer's unclaimed quantity as an invitation to act,
    /// and no commit path for `claimed` outside the kernel's
    /// accept/cancel transactions (the atomic-claim discipline,
    /// ST-03 carried into quantities).
    fn offers_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceOffer>, StoreError>;
    fn commit_offer(
        &mut self,
        expected: Option<Revision>,
        offer: ResourceOffer,
    ) -> Result<(), StoreError>;
}

pub trait ResourceCommitmentStore {
    fn get_commitment(
        &self,
        tenant: &TenantId,
        id: &ResourceCommitmentId,
    ) -> Result<Option<ResourceCommitment>, StoreError>;
    fn locate_commitment(&self, id: &ResourceCommitmentId) -> Result<Option<TenantId>, StoreError>;
    /// Every commitment ever created against one offer in this
    /// tenant, cancelled ones included: the record of who
    /// claimed what is part of the offer's history.
    fn commitments_for_offer(
        &self,
        tenant: &TenantId,
        offer: &ResourceOfferId,
    ) -> Result<Vec<ResourceCommitment>, StoreError>;
    /// Every commitment answering one need in this tenant.
    /// Need coverage is derived from this set at read time
    /// (`resources::committed_quantity`) — never stored
    /// (autopsy row 34).
    fn commitments_for_need(
        &self,
        tenant: &TenantId,
        need: &ResourceNeedId,
    ) -> Result<Vec<ResourceCommitment>, StoreError>;
    fn commit_commitment(
        &mut self,
        expected: Option<Revision>,
        commitment: ResourceCommitment,
    ) -> Result<(), StoreError>;
}

pub trait InventoryObservationStore {
    fn get_observation(
        &self,
        tenant: &TenantId,
        id: &InventoryObservationId,
    ) -> Result<Option<InventoryObservation>, StoreError>;
    fn locate_observation(
        &self,
        id: &InventoryObservationId,
    ) -> Result<Option<TenantId>, StoreError>;
    /// Every observation recorded for one resource in this
    /// tenant, in no promised order (each carries its own
    /// `observed_at`; a projection that wants the latest count
    /// sorts by it). The history of counts is the inventory's
    /// memory; observations are never edited, so this list only
    /// grows.
    fn observations_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<InventoryObservation>, StoreError>;
    fn commit_observation(
        &mut self,
        expected: Option<Revision>,
        observation: InventoryObservation,
    ) -> Result<(), StoreError>;
}

pub trait FormDefinitionStore {
    fn get_form(
        &self,
        tenant: &TenantId,
        id: &FormDefinitionId,
    ) -> Result<Option<FormDefinition>, StoreError>;
    fn locate_form(&self, id: &FormDefinitionId) -> Result<Option<TenantId>, StoreError>;
    fn commit_form(
        &mut self,
        expected: Option<Revision>,
        form: FormDefinition,
    ) -> Result<(), StoreError>;
    /// One minted definition revision by its derived id.
    fn get_form_revision(
        &self,
        tenant: &TenantId,
        id: &FormRevisionId,
    ) -> Result<Option<FormRevision>, StoreError>;
    /// Every definition revision of one form, in no promised
    /// order (each carries its `form_revision` number). A read
    /// for projections and tests: old revisions stay readable
    /// because submissions pin them.
    fn revisions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<FormRevision>, StoreError>;
    /// FormRevisions are immutable: this commit is create-only
    /// (the kernel passes `None`; a second commit over the same
    /// derived id is AlreadyExists).
    fn commit_form_revision(
        &mut self,
        expected: Option<Revision>,
        revision: FormRevision,
    ) -> Result<(), StoreError>;
}

pub trait SubmissionStore {
    fn get_submission(
        &self,
        tenant: &TenantId,
        id: &SubmissionId,
    ) -> Result<Option<Submission>, StoreError>;
    fn locate_submission(&self, id: &SubmissionId) -> Result<Option<TenantId>, StoreError>;
    /// Every submission against one form in this tenant, in no
    /// promised order. A read for projections and tests — note
    /// it takes tenant context and is a *store* surface: the
    /// privacy rule (submitter or reviewer only) is enforced
    /// by the kernel's read question, not by this trait.
    fn submissions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<Submission>, StoreError>;
    fn commit_submission(
        &mut self,
        expected: Option<Revision>,
        submission: Submission,
    ) -> Result<(), StoreError>;
}

pub trait FileReferenceStore {
    fn get_file_reference(
        &self,
        tenant: &TenantId,
        id: &FileReferenceId,
    ) -> Result<Option<FileReference>, StoreError>;
    fn locate_file_reference(&self, id: &FileReferenceId) -> Result<Option<TenantId>, StoreError>;
    fn commit_file_reference(
        &mut self,
        expected: Option<Revision>,
        reference: FileReference,
    ) -> Result<(), StoreError>;
}

pub trait FileAccessGrantStore {
    fn get_file_grant(
        &self,
        tenant: &TenantId,
        id: &FileGrantId,
    ) -> Result<Option<FileAccessGrant>, StoreError>;
    fn locate_file_grant(&self, id: &FileGrantId) -> Result<Option<TenantId>, StoreError>;
    /// Every grant ever issued for one file in this tenant,
    /// revoked ones included: the kernel's access question
    /// reads this set (only Active grants confer), and the
    /// history of who had access is part of the file's record.
    /// Note what this surface does NOT offer: there is no
    /// tenant-wide or person-wide "all accessible files" read
    /// the kernel answers access from — access is asked per
    /// reference, and answered per reference (ST-04).
    fn grants_for_file(
        &self,
        tenant: &TenantId,
        file: &FileReferenceId,
    ) -> Result<Vec<FileAccessGrant>, StoreError>;
    fn commit_file_grant(
        &mut self,
        expected: Option<Revision>,
        grant: FileAccessGrant,
    ) -> Result<(), StoreError>;
}

pub trait MessageStore {
    fn get_message(&self, tenant: &TenantId, id: &MessageId)
        -> Result<Option<Message>, StoreError>;
    fn locate_message(&self, id: &MessageId) -> Result<Option<TenantId>, StoreError>;
    /// Every message in this tenant where the person is the
    /// sender or a recipient. A read for projections and
    /// tests — note it takes tenant context and is a *store*
    /// surface: the privacy rule (sender / recipients /
    /// moderator only) is enforced by the kernel's read
    /// question, not by this trait.
    fn messages_involving(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Message>, StoreError>;
    fn commit_message(
        &mut self,
        expected: Option<Revision>,
        message: Message,
    ) -> Result<(), StoreError>;
}

pub trait NotificationPreferenceStore {
    fn get_preference(
        &self,
        tenant: &TenantId,
        id: &NotificationPreferenceId,
    ) -> Result<Option<NotificationPreference>, StoreError>;
    fn locate_preference(
        &self,
        id: &NotificationPreferenceId,
    ) -> Result<Option<TenantId>, StoreError>;
    /// The one preference recorded for a (person, channel,
    /// category) triple, if any. This is the read the
    /// suppression decision is answered from, and its failure
    /// mode is the phase's subject: an `Err` here is mapped
    /// by the kernel to a suppressed entry carrying the
    /// Unknown — never to a default (ST-05). Note what this
    /// surface does NOT offer: no defaults read, no
    /// tenant-level fallback row, no "effective preference"
    /// that merges a failure into a value.
    fn preference_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
        channel: NotificationChannel,
        category: &str,
    ) -> Result<Option<NotificationPreference>, StoreError>;
    /// Every preference recorded for one person in this
    /// tenant. A read for projections and tests.
    fn preferences_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<NotificationPreference>, StoreError>;
    fn commit_preference(
        &mut self,
        expected: Option<Revision>,
        preference: NotificationPreference,
    ) -> Result<(), StoreError>;
}

pub trait OutboxStore {
    fn get_outbox_entry(
        &self,
        tenant: &TenantId,
        id: &OutboxEntryId,
    ) -> Result<Option<OutboxEntry>, StoreError>;
    fn locate_outbox_entry(&self, id: &OutboxEntryId) -> Result<Option<TenantId>, StoreError>;
    /// Every outbox entry addressed to one person in this
    /// tenant, suppressed ones included: the record of what
    /// was refused, and why, is part of the recipient's
    /// history — a suppression that left no trace would be
    /// indistinguishable from the source's silent defaults.
    fn outbox_entries_for_recipient(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<OutboxEntry>, StoreError>;
    fn commit_outbox_entry(
        &mut self,
        expected: Option<Revision>,
        entry: OutboxEntry,
    ) -> Result<(), StoreError>;
}

pub trait ContentDocumentStore {
    fn get_document(
        &self,
        tenant: &TenantId,
        id: &ContentDocumentId,
    ) -> Result<Option<ContentDocument>, StoreError>;
    fn locate_document(&self, id: &ContentDocumentId) -> Result<Option<TenantId>, StoreError>;
    /// Every document in this tenant of one kind, in no
    /// promised order. A read for projections and tests — note
    /// it takes tenant context and is a *store* surface: which
    /// bodies a principal may read is enforced by the kernel's
    /// read questions (published pointer / draft privacy), not
    /// by this trait. A projection building a public index
    /// reads the documents, then asks the kernel's published
    /// question per document — metadata here, bodies there.
    fn documents_of_kind(
        &self,
        tenant: &TenantId,
        kind: &str,
    ) -> Result<Vec<ContentDocument>, StoreError>;
    fn commit_document(
        &mut self,
        expected: Option<Revision>,
        document: ContentDocument,
    ) -> Result<(), StoreError>;
    /// One minted content revision by its derived id.
    fn get_content_revision(
        &self,
        tenant: &TenantId,
        id: &ContentRevisionId,
    ) -> Result<Option<ContentRevision>, StoreError>;
    /// Every content revision of one document, in no promised
    /// order (each carries its `content_revision` number). A
    /// read for projections and tests: old revisions stay
    /// readable because the publish pointer may name any of
    /// them, including an old one republished as a rollback.
    fn revisions_for_document(
        &self,
        tenant: &TenantId,
        document: &ContentDocumentId,
    ) -> Result<Vec<ContentRevision>, StoreError>;
    /// ContentRevisions are immutable: this commit is
    /// create-only (the kernel passes `None`; a second commit
    /// over the same derived id is AlreadyExists).
    fn commit_content_revision(
        &mut self,
        expected: Option<Revision>,
        revision: ContentRevision,
    ) -> Result<(), StoreError>;
}

pub trait SyncStore {
    /// The sync record for one entity in this tenant, if one
    /// exists. Absence is meaningful: it IS the `LocalOnly`
    /// posture (§12), not a missing row to be defaulted by the
    /// reader.
    fn get_sync_record(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<SyncRecord>, StoreError>;
    /// Which tenant, if any, holds a sync record for this
    /// entity — no record data. The posture counterpart of the
    /// entity `locate_*` methods (§3).
    fn locate_sync_record(
        &self,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<TenantId>, StoreError>;
    /// Every sync record in this tenant. A read for
    /// projections and tests — this is the set Phase 10's
    /// replication will offer to peers.
    fn sync_records_in_tenant(&self, tenant: &TenantId) -> Result<Vec<SyncRecord>, StoreError>;
    fn commit_sync_record(
        &mut self,
        expected: Option<Revision>,
        record: SyncRecord,
    ) -> Result<(), StoreError>;
}

pub trait ReceiptStore {
    fn receipts(&self) -> Result<Vec<Receipt>, StoreError>;
    /// One bounded page of one tenant's export stream (the
    /// tenant's subsequence of the chain), with the stream's
    /// head as of the same read. `after_seq` is the cursor:
    /// only receipts at global chain positions strictly
    /// after it are page candidates (`None` starts at the
    /// stream's first receipt). At most `limit` receipts are
    /// returned — and, in a store that holds the chain, at
    /// most `limit` are *cloned*: the scan reads positions
    /// and tenant ids and counts the stream's head in the
    /// same pass; it does not copy the chain to cut a page
    /// from it. The head counts the whole stream, not the
    /// page, so a caller walking pages holds the HR-2a
    /// expectation for the reassembled stream from the same
    /// snapshot that cut the page.
    fn receipts_page(
        &self,
        tenant: &TenantId,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ReceiptPage, StoreError>;
    fn append_receipt(&mut self, receipt: Receipt) -> Result<(), StoreError>;
}

/// Mesh peer declarations (Phase 10, §11's KnownPeers). A
/// declaration is keyed by (tenant, node): a node is a peer
/// *for a tenant*, never in the abstract. Recording is
/// agree-or-refuse: an identical record is a no-op, a
/// different key for the same (tenant, node) is
/// `AlreadyExists` — re-keying a peer is a new trust decision,
/// not an update.
///
/// Revocation (follow-up 17) is the second write: a
/// revocation record names the exact declaration it retires
/// and ends that declaration's force — `get_peer` answers
/// only declarations in force — while the declaration and
/// the revocation both stay in the record. Nothing is
/// deleted; a later declaration for the same (tenant, node)
/// is a new record standing on its own order (re-pairing,
/// the second half of key rotation).
pub trait PeerStore {
    fn get_peer(
        &self,
        tenant: &TenantId,
        node: &crate::mesh::NodeId,
    ) -> Result<Option<crate::mesh::PeerDeclaration>, StoreError>;
    fn record_peer(&mut self, peer: crate::mesh::PeerDeclaration) -> Result<(), StoreError>;
    /// Every peer declared for one tenant. A read for
    /// projections and tests.
    fn peers_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<crate::mesh::PeerDeclaration>, StoreError>;
    /// Record a revocation. The store refuses — typed
    /// `AlreadyExists`, the peer vocabulary's disagreement
    /// refusal — unless a declaration in force matches the
    /// revocation exactly (node, tenant, key): there is no
    /// revoking a peer that is not declared, no revoking a
    /// declaration by naming a different key, and no second
    /// revocation of the same declaration. The kernel reads
    /// the state first and names the case precisely
    /// (`MeshError::PeerNotDeclared` /
    /// `PeerAlreadyRevoked`); the store's refusal is the
    /// backstop that keeps a racing or bypassing writer
    /// from recording a revocation of nothing.
    fn record_peer_revocation(
        &mut self,
        revocation: crate::mesh::PeerRevocation,
    ) -> Result<(), StoreError>;
    /// The most recent revocation recorded for one
    /// (tenant, node), if any — whether or not a later
    /// declaration superseded it. The import path consults
    /// this only when no declaration is in force, to tell
    /// a revoked peer (`PeerRevoked`) from one never
    /// declared (`UndeclaredPeer`).
    fn get_peer_revocation(
        &self,
        tenant: &TenantId,
        node: &crate::mesh::NodeId,
    ) -> Result<Option<crate::mesh::PeerRevocation>, StoreError>;
    /// Every revocation recorded for one tenant, in record
    /// order. A read for projections and tests.
    fn peer_revocations_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<crate::mesh::PeerRevocation>, StoreError>;
}

/// The mesh operation log (Phase 10): the node's outbox of
/// executed, replicable commands (§12's operation record) and
/// its registry of verdicts on remote operations. The two
/// halves share one trait because they are one bookkeeping
/// surface — what this node sent, and what it decided about
/// what it received.
pub trait OpLogStore {
    /// Record one executed command as an exportable
    /// operation. Keyed by (tenant, receipt_seq): recording
    /// the same position twice is `AlreadyExists` — a chain
    /// position names one act.
    fn record_op(&mut self, op: crate::mesh::OpRecord) -> Result<(), StoreError>;
    /// Every recorded operation for one tenant after the
    /// given chain position, in chain order — the export
    /// surface a peer sync reads from.
    fn ops_after(
        &self,
        tenant: &TenantId,
        after_seq: u64,
    ) -> Result<Vec<crate::mesh::OpRecord>, StoreError>;
    /// The verdict already recorded for one op id, if any —
    /// the idempotence check. Absence means this node has
    /// never decided about that operation.
    fn get_applied(&self, op_id: &str) -> Result<Option<crate::mesh::AppliedOpRecord>, StoreError>;
    /// Record the verdict reached for a remote operation.
    /// Keyed by op id: a second record for the same op id is
    /// `AlreadyExists` — verdicts are not revised, they are
    /// superseded only by the conflict-resolution machinery
    /// acting on the conflict record, never by rewriting the
    /// registry.
    fn record_applied(&mut self, record: crate::mesh::AppliedOpRecord) -> Result<(), StoreError>;
}

/// Preserved mesh conflicts (Phase 10). Conflicts are
/// revisioned entities: detection creates the record,
/// resolution commits a new revision of it — the record is
/// never deleted, and a resolved conflict remains readable
/// with its preserved operation intact.
pub trait ConflictStore {
    fn get_conflict(
        &self,
        tenant: &TenantId,
        id: &crate::mesh::ConflictId,
    ) -> Result<Option<crate::mesh::ConflictRecord>, StoreError>;
    /// Which tenant, if any, holds this conflict — no record
    /// data (the `locate_*` discipline, §3).
    fn locate_conflict(&self, id: &crate::mesh::ConflictId)
        -> Result<Option<TenantId>, StoreError>;
    /// Every conflict recorded in this tenant, open and
    /// resolved. A read for projections and tests.
    fn conflicts_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<crate::mesh::ConflictRecord>, StoreError>;
    fn commit_conflict(
        &mut self,
        expected: Option<Revision>,
        record: crate::mesh::ConflictRecord,
    ) -> Result<(), StoreError>;
}

/// Re-verdict records (post-Phase 12, the mesh re-verdict
/// model). One current record per subject operation, keyed
/// by op id (op ids are globally unique: origin + chain
/// position). Records are revisioned: a later settlement
/// re-verdicts the same subject by committing a new revision
/// against the current one — the store holds the latest, the
/// append log preserves every revision, and the applied-op
/// registry's first verdict is a different record that this
/// surface never touches.
pub trait ReVerdictStore {
    /// The current re-verdict for one subject operation, if
    /// one has been recorded.
    fn get_reverdict(
        &self,
        subject_op_id: &str,
    ) -> Result<Option<crate::mesh::ReVerdictRecord>, StoreError>;
    /// Every current re-verdict record in this tenant. A read
    /// for projections and tests.
    fn reverdicts_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<crate::mesh::ReVerdictRecord>, StoreError>;
    fn commit_reverdict(
        &mut self,
        expected: Option<Revision>,
        record: crate::mesh::ReVerdictRecord,
    ) -> Result<(), StoreError>;
}

/// Usage budgets and their accounting records (Phase 12,
/// ST-08). Budgets are deployment-provisioned records, like
/// peer declarations: `commit_budget` is revision-checked so
/// a re-provision must name the revision it replaces. The
/// accounting surface is deliberately separate from every
/// other store surface: the kernel's budget check reads ONLY
/// through this trait, so an adapter whose accounting reads
/// fail fails exactly the budget-subject principals' commands
/// — with `Unknown`, never with a silent zero (F-08). Note
/// what this surface does NOT offer: no "usage so far across
/// all tenants" read, and no delete — a window rolls over by
/// committing a fresh record, the old count stays in the
/// adapter's history (append-log lines), never erased.
pub trait UsageStore {
    fn get_budget(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<crate::budget::UsageBudget>, StoreError>;
    fn commit_budget(
        &mut self,
        expected: Option<Revision>,
        budget: crate::budget::UsageBudget,
    ) -> Result<(), StoreError>;
    /// The current accounting record for one principal, if a
    /// claim has ever been made. An `Err` here is the F-08
    /// failure presented honestly: the kernel maps it to
    /// Unknown and the command does not run.
    fn get_usage(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<crate::budget::UsageRecord>, StoreError>;
    fn commit_usage(
        &mut self,
        expected: Option<Revision>,
        record: crate::budget::UsageRecord,
    ) -> Result<(), StoreError>;
}

/// Cross-tenant relationship declarations (follow-up 6, §28).
/// A declaration is a tenant-scoped entity like any other: it
/// lives under its *declaring* tenant's boundary, every read
/// takes the declaring tenant as context, and `locate_*`
/// answers only which tenant holds an id. The pair view is
/// derived by the kernel from two tenant-fenced list reads —
/// one per side — never from a cross-tenant query: there is no
/// method here that takes two tenants, and none that returns
/// one tenant's declarations to a caller asking about another.
pub trait RelationshipStore {
    fn get_relationship(
        &self,
        tenant: &TenantId,
        id: &RelationshipId,
    ) -> Result<Option<RelationshipDeclaration>, StoreError>;
    fn locate_relationship(&self, id: &RelationshipId) -> Result<Option<TenantId>, StoreError>;
    /// Every declaration ever made in this tenant, revoked ones
    /// included: the pair derivation reads this set, and the
    /// history of what was offered and withdrawn is part of the
    /// tenant's record.
    fn relationships_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<RelationshipDeclaration>, StoreError>;
    fn commit_relationship(
        &mut self,
        expected: Option<Revision>,
        declaration: RelationshipDeclaration,
    ) -> Result<(), StoreError>;
}

/// The full repository surface the kernel binds to. One adapter
/// implements all of it; the traits stay narrow so a later phase
/// can split backends per entity without touching the kernel.
pub trait Repository:
    TenantStore
    + PersonStore
    + IdentityBindingStore
    + OrganizationStore
    + MembershipStore
    + RoleStore
    + GrantStore
    + ProjectStore
    + WorkOrderStore
    + AssignmentStore
    + DependencyStore
    + MilestoneStore
    + PlaceStore
    + EventStore
    + ScheduleStore
    + OccurrenceStore
    + ReservationStore
    + ResourceStore
    + ResourceNeedStore
    + ResourceOfferStore
    + ResourceCommitmentStore
    + InventoryObservationStore
    + FormDefinitionStore
    + SubmissionStore
    + FileReferenceStore
    + FileAccessGrantStore
    + MessageStore
    + NotificationPreferenceStore
    + OutboxStore
    + ContentDocumentStore
    + SyncStore
    + ReceiptStore
    + PeerStore
    + OpLogStore
    + ConflictStore
    + ReVerdictStore
    + UsageStore
    + RelationshipStore
{
}
