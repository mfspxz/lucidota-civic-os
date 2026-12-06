//! Typed commands (mission §14). Every state change is one of
//! these; there is no stringly-typed `{action, stuff}` path.
//! Serde representations are transport projections of these Rust
//! contracts.
//!
//! The Phase 1 subset is exactly the §33 proving slice. Every
//! variant carries its tenant explicitly — a command without a
//! tenant cannot be constructed, and the *request* additionally
//! carries transport tenant context which must agree with it
//! (§3: disagreement is ambiguity, and ambiguity is DENY).

use crate::content::ContentSection;
use crate::domain::DependencyKind;
use crate::events::MAX_OCCURRENCES;
use crate::forms::{FileAttachment, FormFieldDefinition, ReviewDecision};
use crate::id::{
    AssignmentId, ContentDocumentId, DependencyId, EventId, FileGrantId, FileReferenceId,
    FormDefinitionId, InventoryObservationId, MembershipId, MessageId, MilestoneId,
    NotificationPreferenceId, OccurrenceId, OrganizationId, OutboxEntryId, PersonId, PlaceId,
    ProjectId, RelationshipId, ReservationId, ResourceCommitmentId, ResourceId, ResourceNeedId,
    ResourceOfferId, Revision, ScheduleId, SubmissionId, TenantId, WorkOrderId,
};
use crate::messaging::{NotificationChannel, NotificationClass};
use crate::relationships::RelationshipScope;
use crate::tenant::TenantConfiguration;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    CreateTenant {
        tenant: TenantId,
        configuration: Box<TenantConfiguration>,
        founder: PersonId,
    },
    /// Follow-up 5: retire the tenant — freeze it. The
    /// transition is revision-checked like every other state
    /// transition (ST-06) and receipted (`TenantArchived`);
    /// the receipt seals the tenant's chain position. There
    /// is deliberately no `DeleteTenant`: the follow-up 5
    /// journal records the negative result and its reasoning.
    ArchiveTenant {
        tenant: TenantId,
        expected_revision: Revision,
    },
    /// Follow-up 5: return an archived tenant to active
    /// service. The one command the archival gate lets
    /// through, judged by the full pipeline like any other;
    /// against an active tenant it is a typed state denial.
    UnarchiveTenant {
        tenant: TenantId,
        expected_revision: Revision,
    },
    CreatePerson {
        tenant: TenantId,
        person: PersonId,
        display_name: String,
    },
    CreateOrganization {
        tenant: TenantId,
        organization: OrganizationId,
        name: String,
    },
    GrantMembership {
        tenant: TenantId,
        membership: MembershipId,
        person: PersonId,
        organization: OrganizationId,
    },
    AssignRole {
        tenant: TenantId,
        membership: MembershipId,
        role: String,
        expected_revision: Revision,
    },
    CreateProject {
        tenant: TenantId,
        project: ProjectId,
        organization: OrganizationId,
        name: String,
    },
    CreateWorkOrder {
        tenant: TenantId,
        work_order: WorkOrderId,
        project: ProjectId,
        title: String,
    },
    AssignWorkOrder {
        tenant: TenantId,
        assignment: AssignmentId,
        work_order: WorkOrderId,
        assignee: PersonId,
    },
    AcceptAssignment {
        tenant: TenantId,
        assignment: AssignmentId,
        expected_revision: Revision,
    },
    DeclineAssignment {
        tenant: TenantId,
        assignment: AssignmentId,
        expected_revision: Revision,
        /// Why the assignee declines. Required and non-empty: a
        /// decline without a reason is not evidence (§34's chain
        /// is inspectable; "no" alone explains nothing).
        reason: String,
    },
    CompleteWorkOrder {
        tenant: TenantId,
        work_order: WorkOrderId,
        assignment: AssignmentId,
        expected_revision: Revision,
    },
    VerifyWorkOrder {
        tenant: TenantId,
        work_order: WorkOrderId,
        expected_revision: Revision,
    },
    RejectAssignment {
        tenant: TenantId,
        assignment: AssignmentId,
        expected_revision: Revision,
        /// Why the verifier rejects the completed work. Required
        /// and non-empty, for the same reason as a decline.
        reason: String,
    },
    AddDependency {
        tenant: TenantId,
        dependency: DependencyId,
        from: WorkOrderId,
        to: WorkOrderId,
        kind: DependencyKind,
    },
    RemoveDependency {
        tenant: TenantId,
        dependency: DependencyId,
        expected_revision: Revision,
    },
    CreateMilestone {
        tenant: TenantId,
        milestone: MilestoneId,
        project: ProjectId,
        name: String,
    },
    AchieveMilestone {
        tenant: TenantId,
        milestone: MilestoneId,
        expected_revision: Revision,
    },
    CreatePlace {
        tenant: TenantId,
        place: PlaceId,
        name: String,
    },
    CreateEvent {
        tenant: TenantId,
        event: EventId,
        title: String,
        place: Option<PlaceId>,
    },
    DefineSchedule {
        tenant: TenantId,
        schedule: ScheduleId,
        event: EventId,
        /// Unix seconds at which occurrence 0 starts.
        first_start: i64,
        /// Days between consecutive occurrence starts (>= 1).
        interval_days: u32,
        /// Occurrences to materialise (1..=MAX_OCCURRENCES).
        occurrence_count: u32,
        /// Length of each occurrence, seconds (> 0).
        duration_seconds: i64,
        /// Per-occurrence reservation cap; `None` = uncapped,
        /// `Some(0)` is a schema error.
        capacity: Option<u32>,
    },
    ReserveOccurrence {
        tenant: TenantId,
        reservation: ReservationId,
        occurrence: OccurrenceId,
        /// Whose seat this is (subject-checked: a self-only
        /// capability may only reserve for the principal).
        person: PersonId,
        // Deliberately NO expected revision and NO observed
        // capacity: the claim is evaluated against committed
        // state inside the kernel transaction (ST-03). A
        // client-side capacity observation carried on the
        // command would be the source's count-then-insert race
        // wearing a typed costume.
    },
    CancelReservation {
        tenant: TenantId,
        reservation: ReservationId,
        expected_revision: Revision,
    },
    RegisterResource {
        tenant: TenantId,
        resource: ResourceId,
        name: String,
        /// What one quantity counts ("tent", "crate", "kg").
        /// Tenant vocabulary, carried as data (§4).
        unit: String,
    },
    PostNeed {
        tenant: TenantId,
        need: ResourceNeedId,
        resource: ResourceId,
        /// Target amount needed. Must be positive: a need for
        /// zero of something is not a need.
        quantity: u64,
        /// Who states the need (subject-checked: a self-only
        /// capability posts only its holder's needs).
        person: PersonId,
    },
    PostOffer {
        tenant: TenantId,
        offer: ResourceOfferId,
        resource: ResourceId,
        /// Total amount offered. Must be positive.
        quantity: u64,
        /// Who offers (subject-checked, as `PostNeed`). The
        /// commitments this offer later creates bind this
        /// person.
        person: PersonId,
        /// The need this offer answers, when targeted. Must be
        /// a need for the same resource (kernel-checked).
        need: Option<ResourceNeedId>,
    },
    AcceptOffer {
        tenant: TenantId,
        commitment: ResourceCommitmentId,
        offer: ResourceOfferId,
        /// The need this commitment answers, when the offer is
        /// untargeted and the accepter names one. A targeted
        /// offer's need governs; naming a different one is
        /// refused (kernel-checked).
        need: Option<ResourceNeedId>,
        /// Amount claimed against the offer. Must be positive
        /// and no more than the offer's unclaimed remainder.
        quantity: u64,
        // Deliberately NO expected revision and NO observed
        // remaining quantity: the claim is evaluated against
        // committed state inside the kernel transaction, the
        // same atomic-claim discipline as ReserveOccurrence
        // (ST-03). A client-side remainder observation carried
        // on the command would be a count-then-claim race in a
        // typed costume, and a partial claim is never applied:
        // the full quantity claims, or the command is denied.
    },
    FulfilCommitment {
        tenant: TenantId,
        commitment: ResourceCommitmentId,
        expected_revision: Revision,
    },
    CancelCommitment {
        tenant: TenantId,
        commitment: ResourceCommitmentId,
        expected_revision: Revision,
    },
    RecordObservation {
        tenant: TenantId,
        observation: InventoryObservationId,
        resource: ResourceId,
        /// Amount counted on hand. Zero is meaningful here
        /// ("the shed is empty") and schema-valid, unlike
        /// needs/offers/claims.
        quantity: u64,
        /// Who counted (subject-checked, as `PostNeed`).
        person: PersonId,
    },
    DefineForm {
        tenant: TenantId,
        form: FormDefinitionId,
        name: String,
        /// The form's fields as of this definition. Tenant
        /// content (autopsy R3's camp-paper questions live
        /// here, as data) — the kernel validates their shape,
        /// never their meaning.
        fields: Vec<FormFieldDefinition>,
        /// `None` creates the form (it must not exist) at
        /// definition revision 1; `Some(r)` redefines it (its
        /// entity revision must equal `r`) and mints definition
        /// revision `current + 1`. A definition revision pins
        /// the schema submissions answer; redefining never
        /// rewrites a pinned revision.
        expected_revision: Option<Revision>,
    },
    SubmitForm {
        tenant: TenantId,
        submission: SubmissionId,
        form: FormDefinitionId,
        /// Structured answers, one typed value per declared
        /// field, validated against the form's current
        /// definition revision in the kernel (the revision the
        /// submission then pins). No free-text blob stands in
        /// for fields.
        answers: Vec<crate::forms::Answer>,
        /// Who submits (subject-checked: a self-only capability
        /// submits only its holder's answers).
        person: PersonId,
    },
    ReviewSubmission {
        tenant: TenantId,
        submission: SubmissionId,
        decision: ReviewDecision,
        /// Required and non-empty for a decline — a decline
        /// without a reason is not evidence (Phase 2's
        /// discipline). Optional note on acceptance.
        reason: Option<String>,
        expected_revision: Revision,
    },
    AttachFile {
        tenant: TenantId,
        file: FileReferenceId,
        /// Who owns the file (subject-checked: a self-only
        /// capability attaches only its holder's files). The
        /// owner always has access; everyone else needs an
        /// explicit grant.
        owner: PersonId,
        /// sha256 (hex) of the stored content. The core stores
        /// the reference, never the bytes — and never a URL.
        content_digest: String,
        media_type: String,
        size_bytes: u64,
        /// What the file is bound to: a submission it was
        /// attached for, or a person it belongs to.
        attached_to: FileAttachment,
    },
    GrantFileAccess {
        tenant: TenantId,
        grant: FileGrantId,
        file: FileReferenceId,
        /// Who receives access. The grant's subject check runs
        /// against the file's owner in the kernel: the owner,
        /// or an any-subject holder of the grant capability,
        /// may grant.
        grantee: PersonId,
    },
    RevokeFileAccess {
        tenant: TenantId,
        grant: FileGrantId,
        expected_revision: Revision,
    },
    SendMessage {
        tenant: TenantId,
        message: MessageId,
        /// Who sends (subject-checked: a self-only capability
        /// sends only its holder's messages). The sender is a
        /// person — or an automation principal, which is how
        /// "the system" authors a note (§8); there is no
        /// anonymous or system sender value.
        sender: PersonId,
        /// Who receives. Non-empty, no duplicates (schema);
        /// every recipient must exist in the tenant (kernel).
        recipients: Vec<PersonId>,
        /// May be empty (a chat-shaped message has no
        /// subject); carried, never interpreted.
        subject: String,
        /// The content. Non-empty: a message with no body is
        /// not a message.
        body: String,
    },
    SetNotificationPreference {
        tenant: TenantId,
        preference: NotificationPreferenceId,
        /// Whose consent this records (subject-checked: a
        /// self-only capability sets only its holder's
        /// preferences — consent is personal, and an
        /// any-subject holder setting another's is an
        /// administrative act the receipt names).
        person: PersonId,
        channel: NotificationChannel,
        /// The category name (tenant vocabulary).
        category: String,
        /// The consent recorded: `true` = opt-in, `false` =
        /// opt-out. Both are positive records.
        opted_in: bool,
        /// `None` records the first preference for this
        /// (person, channel, category) — none may already
        /// exist; `Some(r)` revises the named preference (its
        /// revision must equal `r`). One entity per triple,
        /// ever: consent has exactly one current value, with
        /// its history on the receipt chain.
        expected_revision: Option<Revision>,
    },
    QueueNotification {
        tenant: TenantId,
        entry: OutboxEntryId,
        /// Who the notification addresses (subject-checked:
        /// a self-only capability queues only its holder's
        /// notifications; an automation queuing for a whole
        /// tenant holds the any-subject form).
        recipient: PersonId,
        channel: NotificationChannel,
        /// The category name (tenant vocabulary).
        category: String,
        /// Essential or optional — decides what preference
        /// absence means (see `messaging::delivery_decision`).
        class: NotificationClass,
        subject: String,
        body: String,
        /// The message this notification is about, when it is
        /// about one. Must exist in the tenant when named.
        related_message: Option<MessageId>,
        // Deliberately NO preference observation and NO
        // expected revision of anything: the consent question
        // is answered by the kernel, from committed state,
        // inside this command's transaction. A client-side
        // "they opted in, I checked" carried on the command
        // would be the source's fail-open read wearing a
        // typed costume (ST-05).
    },
    MarkDelivered {
        tenant: TenantId,
        entry: OutboxEntryId,
        expected_revision: Revision,
    },
    MarkFailed {
        tenant: TenantId,
        entry: OutboxEntryId,
        /// Why delivery failed. Required and non-empty: a
        /// failure without a reason is not evidence.
        reason: String,
        expected_revision: Revision,
    },
    CreateDocument {
        tenant: TenantId,
        document: ContentDocumentId,
        /// The document's kind ("page", "announcement" —
        /// tenant vocabulary, carried, never interpreted).
        kind: String,
        title: String,
        /// Who authors the document (subject-checked: a
        /// self-only capability authors only its holder's
        /// documents). Authorship is the draft read question's
        /// first yes.
        author: PersonId,
        /// The body's first revision: structured sections,
        /// validated for shape here and minted as content
        /// revision 1 by the kernel. The document is born a
        /// Draft — creating content never publishes it.
        sections: Vec<ContentSection>,
    },
    ReviseDocument {
        tenant: TenantId,
        document: ContentDocumentId,
        /// The new body, whole: a revision replaces the
        /// section list, it does not patch it — the previous
        /// revision stays stored and readable under its own
        /// number, which is what makes a publish pointer
        /// meaningful. There is no partial-save path, because
        /// a partial save is the source's whole-blob upsert
        /// with extra steps (F-06).
        sections: Vec<ContentSection>,
        /// The document entity revision the editor read. A
        /// stale editor receives a typed Conflict — never a
        /// silent overwrite of the revision another editor
        /// just minted.
        expected_revision: Revision,
    },
    PublishDocument {
        tenant: TenantId,
        document: ContentDocumentId,
        /// The content revision readers will see (1-based;
        /// must already exist — publishing names a finished
        /// revision, it does not create one). The pointer may
        /// name any existing revision, including an older one:
        /// rolling back is republishing what was, not editing
        /// history.
        content_revision: u64,
        expected_revision: Revision,
    },
    WithdrawDocument {
        tenant: TenantId,
        document: ContentDocumentId,
        expected_revision: Revision,
    },
    QueueForSync {
        tenant: TenantId,
        /// Which entity family the target belongs to.
        entity_kind: crate::sync::SyncEntityKind,
        /// The target entity's id in this tenant. The entity
        /// must exist here — posture for a phantom is refused,
        /// and an entity that lives under another tenant is a
        /// boundary violation, not a queue entry (§3).
        entity_id: String,
        // Deliberately NO target state and NO expected
        // revision of the sync record: the transition is
        // computed by the kernel from committed posture
        // against the one transition table (§12) — a client
        // naming the state it wants would be asking the
        // kernel to ratify an observation, the count-then-act
        // shape this codebase keeps deleting. And there is
        // deliberately no command that targets `Synced` or
        // `Conflicted`: no local act can produce them (§12's
        // honesty rule); Phase 10's validated remote
        // operations will.
    },
    WithdrawFromSync {
        tenant: TenantId,
        entity_kind: crate::sync::SyncEntityKind,
        entity_id: String,
    },
    ResolveConflict {
        tenant: TenantId,
        /// The preserved conflict this resolution decides
        /// (Phase 10). Naming it is the point: a resolution is
        /// an act *about a specific recorded divergence*, not
        /// a general "accept remote state" switch.
        conflict: crate::mesh::ConflictId,
        /// Which version stands. `Local`: the local entity is
        /// untouched and the remote operation is superseded.
        /// `Remote`: the preserved remote command is
        /// re-executed against current local state — its
        /// expected revision translated to the entity's
        /// current revision, its authority re-checked by the
        /// full pipeline at resolution time — and only if it
        /// executes is the conflict resolved in its favour.
        winner: crate::mesh::ConflictWinner,
        /// The conflict record's revision as the resolver read
        /// it. Two resolvers racing one conflict produce one
        /// resolution and one typed Conflict, like every other
        /// revisioned entity (ST-06).
        expected_revision: Revision,
    },
    DeclareRelationship {
        tenant: TenantId,
        relationship: RelationshipId,
        /// The tenant this declaration is addressed to. The
        /// declaration is a statement in the *declaring*
        /// tenant's records: it asserts nothing about the peer,
        /// confers nothing, and discloses nothing until the
        /// peer's own matching declaration stands (§28,
        /// follow-up 6). The peer's existence is deliberately
        /// not checked — a declaration toward a tenant that
        /// does not exist simply never matches, and checking
        /// would make the command a tenant-existence oracle.
        peer: TenantId,
        /// What the declaring tenant offers to disclose.
        scope: RelationshipScope,
        /// One of the declaring tenant's own persons, named as
        /// the relationship contact. Kernel-checked to exist in
        /// the declaring tenant. Disclosed to the peer only
        /// under a matched `directory` scope.
        contact: Option<PersonId>,
    },
    RevokeRelationship {
        tenant: TenantId,
        relationship: RelationshipId,
        /// The declaration's revision as the revoker read it.
        /// Revocation is unilateral — it needs no peer consent
        /// and no peer act — and takes effect for new
        /// operations the moment it commits, because the
        /// relationship status is derived from live records at
        /// every read, never cached.
        expected_revision: Revision,
    },
}

/// The capability a command requires: `(action, object_type)`.
/// This table is part of the kernel contract — like the fabric's
/// manifest `required_capability`, it is not tenant configuration.
pub struct RequiredCapability {
    pub action: &'static str,
    pub object_type: &'static str,
}

/// Every capability action the kernel knows. Tenant policy
/// requirements and role definitions may only name actions from
/// this table (plus actions a role carries, which are themselves
/// drawn from it — enforced at tenant creation).
pub const KNOWN_ACTIONS: &[(&str, &str)] = &[
    ("tenant.create", "Tenant"),
    // Follow-up 5: tenant lifecycle administration — archive
    // and unarchive share one action, as two directions of one
    // transition under one authority. There is no
    // "tenant.delete" row, by design (follow-up 5 journal).
    ("tenant.archive", "Tenant"),
    ("person.create", "Person"),
    ("organization.create", "Organization"),
    ("membership.grant", "Membership"),
    ("role.assign", "Membership"),
    ("project.create", "Project"),
    ("workorder.create", "WorkOrder"),
    ("workorder.assign", "WorkOrder"),
    ("assignment.accept", "Assignment"),
    ("assignment.decline", "Assignment"),
    ("workorder.complete", "WorkOrder"),
    ("workorder.verify", "WorkOrder"),
    ("assignment.reject", "Assignment"),
    ("dependency.create", "Dependency"),
    ("dependency.remove", "Dependency"),
    ("milestone.create", "Milestone"),
    ("milestone.achieve", "Milestone"),
    ("place.create", "Place"),
    ("event.create", "Event"),
    ("schedule.define", "Schedule"),
    ("reservation.create", "Reservation"),
    ("reservation.cancel", "Reservation"),
    ("resource.register", "Resource"),
    ("need.post", "ResourceNeed"),
    ("offer.post", "ResourceOffer"),
    ("offer.accept", "ResourceOffer"),
    ("commitment.fulfil", "ResourceCommitment"),
    ("commitment.cancel", "ResourceCommitment"),
    ("observation.record", "InventoryObservation"),
    ("form.define", "FormDefinition"),
    ("submission.submit", "Submission"),
    ("submission.review", "Submission"),
    ("file.attach", "FileReference"),
    ("file.grant", "FileReference"),
    ("file.revoke", "FileReference"),
    ("message.send", "Message"),
    // No command requires this action: it is the read-side
    // authority the kernel's message-privacy question checks
    // (Phase 6, the Phase 5 read-question pattern). It lives
    // in the table so role definitions may carry it and
    // tenant policy may name it.
    ("message.moderate", "Message"),
    ("preference.set", "NotificationPreference"),
    ("notification.queue", "OutboxEntry"),
    ("notification.deliver", "OutboxEntry"),
    ("notification.fail", "OutboxEntry"),
    ("content.create", "ContentDocument"),
    ("content.revise", "ContentDocument"),
    ("content.publish", "ContentDocument"),
    ("content.withdraw", "ContentDocument"),
    // No command requires this action: it is the read-side
    // authority the kernel's draft-content question checks
    // (Phase 7, the Phase 6 read-question pattern). It lives
    // in the table so role definitions may carry it and
    // tenant policy may name it.
    ("content.review", "ContentDocument"),
    ("sync.queue", "SyncRecord"),
    ("sync.withdraw", "SyncRecord"),
    // Phase 10: the authority to resolve a preserved mesh
    // conflict. Object type is the conflict record itself.
    ("sync.resolve", "SyncConflict"),
    // Follow-up 6 (§28 exception): the authority to declare /
    // revoke this tenant's own cross-tenant relationship
    // declaration. Object type is the declaration itself.
    ("relationship.declare", "TenantRelationship"),
    ("relationship.revoke", "TenantRelationship"),
    // No command requires this action: it is the read-side
    // authority the kernel's cross-tenant addressing question
    // checks (follow-up 6, the Phase 6 read-question pattern).
    // It lives in the table so role definitions may carry it
    // and tenant policy may name it.
    ("relationship.address", "TenantRelationship"),
];

pub fn object_type_for_action(action: &str) -> Option<&'static str> {
    KNOWN_ACTIONS
        .iter()
        .find(|(a, _)| *a == action)
        .map(|(_, t)| *t)
}

impl Command {
    pub fn tenant(&self) -> &TenantId {
        match self {
            Command::CreateTenant { tenant, .. }
            | Command::ArchiveTenant { tenant, .. }
            | Command::UnarchiveTenant { tenant, .. }
            | Command::CreatePerson { tenant, .. }
            | Command::CreateOrganization { tenant, .. }
            | Command::GrantMembership { tenant, .. }
            | Command::AssignRole { tenant, .. }
            | Command::CreateProject { tenant, .. }
            | Command::CreateWorkOrder { tenant, .. }
            | Command::AssignWorkOrder { tenant, .. }
            | Command::AcceptAssignment { tenant, .. }
            | Command::DeclineAssignment { tenant, .. }
            | Command::CompleteWorkOrder { tenant, .. }
            | Command::VerifyWorkOrder { tenant, .. }
            | Command::RejectAssignment { tenant, .. }
            | Command::AddDependency { tenant, .. }
            | Command::RemoveDependency { tenant, .. }
            | Command::CreateMilestone { tenant, .. }
            | Command::AchieveMilestone { tenant, .. }
            | Command::CreatePlace { tenant, .. }
            | Command::CreateEvent { tenant, .. }
            | Command::DefineSchedule { tenant, .. }
            | Command::ReserveOccurrence { tenant, .. }
            | Command::CancelReservation { tenant, .. }
            | Command::RegisterResource { tenant, .. }
            | Command::PostNeed { tenant, .. }
            | Command::PostOffer { tenant, .. }
            | Command::AcceptOffer { tenant, .. }
            | Command::FulfilCommitment { tenant, .. }
            | Command::CancelCommitment { tenant, .. }
            | Command::RecordObservation { tenant, .. }
            | Command::DefineForm { tenant, .. }
            | Command::SubmitForm { tenant, .. }
            | Command::ReviewSubmission { tenant, .. }
            | Command::AttachFile { tenant, .. }
            | Command::GrantFileAccess { tenant, .. }
            | Command::RevokeFileAccess { tenant, .. }
            | Command::SendMessage { tenant, .. }
            | Command::SetNotificationPreference { tenant, .. }
            | Command::QueueNotification { tenant, .. }
            | Command::MarkDelivered { tenant, .. }
            | Command::MarkFailed { tenant, .. }
            | Command::CreateDocument { tenant, .. }
            | Command::ReviseDocument { tenant, .. }
            | Command::PublishDocument { tenant, .. }
            | Command::WithdrawDocument { tenant, .. }
            | Command::QueueForSync { tenant, .. }
            | Command::WithdrawFromSync { tenant, .. }
            | Command::ResolveConflict { tenant, .. }
            | Command::DeclareRelationship { tenant, .. }
            | Command::RevokeRelationship { tenant, .. } => tenant,
        }
    }

    /// The capability this command requires.
    pub fn required_capability(&self) -> RequiredCapability {
        let (action, object_type) = match self {
            Command::CreateTenant { .. } => ("tenant.create", "Tenant"),
            Command::ArchiveTenant { .. } => ("tenant.archive", "Tenant"),
            Command::UnarchiveTenant { .. } => ("tenant.archive", "Tenant"),
            Command::CreatePerson { .. } => ("person.create", "Person"),
            Command::CreateOrganization { .. } => ("organization.create", "Organization"),
            Command::GrantMembership { .. } => ("membership.grant", "Membership"),
            Command::AssignRole { .. } => ("role.assign", "Membership"),
            Command::CreateProject { .. } => ("project.create", "Project"),
            Command::CreateWorkOrder { .. } => ("workorder.create", "WorkOrder"),
            Command::AssignWorkOrder { .. } => ("workorder.assign", "WorkOrder"),
            Command::AcceptAssignment { .. } => ("assignment.accept", "Assignment"),
            Command::DeclineAssignment { .. } => ("assignment.decline", "Assignment"),
            Command::CompleteWorkOrder { .. } => ("workorder.complete", "WorkOrder"),
            Command::VerifyWorkOrder { .. } => ("workorder.verify", "WorkOrder"),
            Command::RejectAssignment { .. } => ("assignment.reject", "Assignment"),
            Command::AddDependency { .. } => ("dependency.create", "Dependency"),
            Command::RemoveDependency { .. } => ("dependency.remove", "Dependency"),
            Command::CreateMilestone { .. } => ("milestone.create", "Milestone"),
            Command::AchieveMilestone { .. } => ("milestone.achieve", "Milestone"),
            Command::CreatePlace { .. } => ("place.create", "Place"),
            Command::CreateEvent { .. } => ("event.create", "Event"),
            Command::DefineSchedule { .. } => ("schedule.define", "Schedule"),
            Command::ReserveOccurrence { .. } => ("reservation.create", "Reservation"),
            Command::CancelReservation { .. } => ("reservation.cancel", "Reservation"),
            Command::RegisterResource { .. } => ("resource.register", "Resource"),
            Command::PostNeed { .. } => ("need.post", "ResourceNeed"),
            Command::PostOffer { .. } => ("offer.post", "ResourceOffer"),
            Command::AcceptOffer { .. } => ("offer.accept", "ResourceOffer"),
            Command::FulfilCommitment { .. } => ("commitment.fulfil", "ResourceCommitment"),
            Command::CancelCommitment { .. } => ("commitment.cancel", "ResourceCommitment"),
            Command::RecordObservation { .. } => ("observation.record", "InventoryObservation"),
            Command::DefineForm { .. } => ("form.define", "FormDefinition"),
            Command::SubmitForm { .. } => ("submission.submit", "Submission"),
            Command::ReviewSubmission { .. } => ("submission.review", "Submission"),
            Command::AttachFile { .. } => ("file.attach", "FileReference"),
            Command::GrantFileAccess { .. } => ("file.grant", "FileReference"),
            Command::RevokeFileAccess { .. } => ("file.revoke", "FileReference"),
            Command::SendMessage { .. } => ("message.send", "Message"),
            Command::SetNotificationPreference { .. } => {
                ("preference.set", "NotificationPreference")
            }
            Command::QueueNotification { .. } => ("notification.queue", "OutboxEntry"),
            Command::MarkDelivered { .. } => ("notification.deliver", "OutboxEntry"),
            Command::MarkFailed { .. } => ("notification.fail", "OutboxEntry"),
            Command::CreateDocument { .. } => ("content.create", "ContentDocument"),
            Command::ReviseDocument { .. } => ("content.revise", "ContentDocument"),
            Command::PublishDocument { .. } => ("content.publish", "ContentDocument"),
            Command::WithdrawDocument { .. } => ("content.withdraw", "ContentDocument"),
            Command::QueueForSync { .. } => ("sync.queue", "SyncRecord"),
            Command::WithdrawFromSync { .. } => ("sync.withdraw", "SyncRecord"),
            Command::ResolveConflict { .. } => ("sync.resolve", "SyncConflict"),
            Command::DeclareRelationship { .. } => ("relationship.declare", "TenantRelationship"),
            Command::RevokeRelationship { .. } => ("relationship.revoke", "TenantRelationship"),
        };
        RequiredCapability {
            action,
            object_type,
        }
    }

    /// Schema validation: structural well-formedness only (non-empty
    /// ids and names). Semantic checks (existence, state, boundary)
    /// belong to later pipeline stages.
    pub fn validate(&self) -> Result<(), String> {
        fn non_empty(what: &str, v: &str) -> Result<(), String> {
            if v.is_empty() {
                Err(format!("{what} must not be empty"))
            } else {
                Ok(())
            }
        }
        match self {
            Command::CreateTenant {
                tenant,
                configuration,
                founder,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("founder id", founder.as_str())?;
                non_empty("tenant display name", &configuration.display_name)?;
                non_empty("admin role", &configuration.admin_role)?;
                for role in &configuration.role_definitions {
                    non_empty("role name", &role.name)?;
                    if role.capability_actions.is_empty() {
                        return Err(format!(
                            "role {} must carry at least one capability action",
                            role.name
                        ));
                    }
                    for action in &role.capability_actions {
                        if object_type_for_action(action).is_none() {
                            return Err(format!(
                                "role {} names unknown capability action {action}",
                                role.name
                            ));
                        }
                    }
                }
                if configuration
                    .role_definition(&configuration.admin_role)
                    .is_none()
                {
                    return Err(format!(
                        "admin_role {} is not among role_definitions",
                        configuration.admin_role
                    ));
                }
            }
            Command::ArchiveTenant { tenant, .. } | Command::UnarchiveTenant { tenant, .. } => {
                non_empty("tenant id", tenant.as_str())?;
            }
            Command::CreatePerson {
                tenant,
                person,
                display_name,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("person id", person.as_str())?;
                non_empty("display name", display_name)?;
            }
            Command::CreateOrganization {
                tenant,
                organization,
                name,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("organization id", organization.as_str())?;
                non_empty("organization name", name)?;
            }
            Command::GrantMembership {
                tenant,
                membership,
                person,
                organization,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("membership id", membership.as_str())?;
                non_empty("person id", person.as_str())?;
                non_empty("organization id", organization.as_str())?;
            }
            Command::AssignRole {
                tenant,
                membership,
                role,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("membership id", membership.as_str())?;
                non_empty("role name", role)?;
            }
            Command::CreateProject {
                tenant,
                project,
                organization,
                name,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("project id", project.as_str())?;
                non_empty("organization id", organization.as_str())?;
                non_empty("project name", name)?;
            }
            Command::CreateWorkOrder {
                tenant,
                work_order,
                project,
                title,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("work order id", work_order.as_str())?;
                non_empty("project id", project.as_str())?;
                non_empty("work order title", title)?;
            }
            Command::AssignWorkOrder {
                tenant,
                assignment,
                work_order,
                assignee,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("assignment id", assignment.as_str())?;
                non_empty("work order id", work_order.as_str())?;
                non_empty("assignee id", assignee.as_str())?;
            }
            Command::AcceptAssignment {
                tenant, assignment, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("assignment id", assignment.as_str())?;
            }
            Command::CompleteWorkOrder {
                tenant,
                work_order,
                assignment,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("work order id", work_order.as_str())?;
                non_empty("assignment id", assignment.as_str())?;
            }
            Command::VerifyWorkOrder {
                tenant, work_order, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("work order id", work_order.as_str())?;
            }
            Command::DeclineAssignment {
                tenant,
                assignment,
                reason,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("assignment id", assignment.as_str())?;
                non_empty("decline reason", reason)?;
            }
            Command::RejectAssignment {
                tenant,
                assignment,
                reason,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("assignment id", assignment.as_str())?;
                non_empty("reject reason", reason)?;
            }
            Command::AddDependency {
                tenant,
                dependency,
                from,
                to,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("dependency id", dependency.as_str())?;
                non_empty("dependency from id", from.as_str())?;
                non_empty("dependency to id", to.as_str())?;
            }
            Command::RemoveDependency {
                tenant, dependency, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("dependency id", dependency.as_str())?;
            }
            Command::CreateMilestone {
                tenant,
                milestone,
                project,
                name,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("milestone id", milestone.as_str())?;
                non_empty("project id", project.as_str())?;
                non_empty("milestone name", name)?;
            }
            Command::AchieveMilestone {
                tenant, milestone, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("milestone id", milestone.as_str())?;
            }
            Command::CreatePlace {
                tenant,
                place,
                name,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("place id", place.as_str())?;
                non_empty("place name", name)?;
            }
            Command::CreateEvent {
                tenant,
                event,
                title,
                place,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("event id", event.as_str())?;
                non_empty("event title", title)?;
                if let Some(p) = place {
                    non_empty("place id", p.as_str())?;
                }
            }
            Command::DefineSchedule {
                tenant,
                schedule,
                event,
                interval_days,
                occurrence_count,
                duration_seconds,
                capacity,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("schedule id", schedule.as_str())?;
                non_empty("event id", event.as_str())?;
                if *occurrence_count == 0 || *occurrence_count > MAX_OCCURRENCES {
                    return Err(format!("occurrence_count must be in 1..={MAX_OCCURRENCES}"));
                }
                if *interval_days == 0 {
                    return Err("interval_days must be at least 1".to_string());
                }
                if *duration_seconds <= 0 {
                    return Err("duration_seconds must be positive".to_string());
                }
                if *capacity == Some(0) {
                    return Err("capacity Some(0) admits no one; use None for uncapped".to_string());
                }
            }
            Command::ReserveOccurrence {
                tenant,
                reservation,
                occurrence,
                person,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("reservation id", reservation.as_str())?;
                non_empty("occurrence id", occurrence.as_str())?;
                non_empty("person id", person.as_str())?;
            }
            Command::CancelReservation {
                tenant,
                reservation,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("reservation id", reservation.as_str())?;
            }
            Command::RegisterResource {
                tenant,
                resource,
                name,
                unit,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("resource id", resource.as_str())?;
                non_empty("resource name", name)?;
                non_empty("resource unit", unit)?;
            }
            Command::PostNeed {
                tenant,
                need,
                resource,
                quantity,
                person,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("need id", need.as_str())?;
                non_empty("resource id", resource.as_str())?;
                non_empty("person id", person.as_str())?;
                if *quantity == 0 {
                    return Err("need quantity must be positive".to_string());
                }
            }
            Command::PostOffer {
                tenant,
                offer,
                resource,
                quantity,
                person,
                need,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("offer id", offer.as_str())?;
                non_empty("resource id", resource.as_str())?;
                non_empty("person id", person.as_str())?;
                if *quantity == 0 {
                    return Err("offer quantity must be positive".to_string());
                }
                if let Some(n) = need {
                    non_empty("need id", n.as_str())?;
                }
            }
            Command::AcceptOffer {
                tenant,
                commitment,
                offer,
                need,
                quantity,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("commitment id", commitment.as_str())?;
                non_empty("offer id", offer.as_str())?;
                if *quantity == 0 {
                    return Err("claim quantity must be positive".to_string());
                }
                if let Some(n) = need {
                    non_empty("need id", n.as_str())?;
                }
            }
            Command::FulfilCommitment {
                tenant, commitment, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("commitment id", commitment.as_str())?;
            }
            Command::CancelCommitment {
                tenant, commitment, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("commitment id", commitment.as_str())?;
            }
            Command::RecordObservation {
                tenant,
                observation,
                resource,
                person,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("observation id", observation.as_str())?;
                non_empty("resource id", resource.as_str())?;
                non_empty("person id", person.as_str())?;
                // quantity is deliberately unchecked: zero is a
                // meaningful count ("the shed is empty").
            }
            Command::DefineForm {
                tenant,
                form,
                name,
                fields,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("form id", form.as_str())?;
                non_empty("form name", name)?;
                if fields.is_empty() {
                    return Err("a form must declare at least one field".to_string());
                }
                let mut keys: Vec<&str> = Vec::new();
                for field in fields {
                    non_empty("field key", &field.key)?;
                    if keys.contains(&field.key.as_str()) {
                        return Err(format!("field key {} declared twice", field.key));
                    }
                    keys.push(field.key.as_str());
                    match field.kind {
                        crate::forms::FieldKind::Choice => {
                            if field.choices.is_empty() {
                                return Err(format!(
                                    "choice field {} must offer at least one choice",
                                    field.key
                                ));
                            }
                            for choice in &field.choices {
                                non_empty("choice value", choice)?;
                            }
                        }
                        _ => {
                            if !field.choices.is_empty() {
                                return Err(format!(
                                    "field {} is not a choice field but offers choices",
                                    field.key
                                ));
                            }
                        }
                    }
                }
            }
            Command::SubmitForm {
                tenant,
                submission,
                form,
                answers,
                person,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("submission id", submission.as_str())?;
                non_empty("form id", form.as_str())?;
                non_empty("person id", person.as_str())?;
                for answer in answers {
                    non_empty("answer field key", &answer.field)?;
                    if let crate::forms::AnswerValue::File(f) = &answer.value {
                        non_empty("answer file id", f.as_str())?;
                    }
                }
                // Whether the answers fit the form is a check
                // against the pinned definition revision — state
                // the schema stage does not load; the kernel arm
                // runs it and denies SchemaInvalid there.
            }
            Command::ReviewSubmission {
                tenant,
                submission,
                decision,
                reason,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("submission id", submission.as_str())?;
                match (decision, reason) {
                    (ReviewDecision::Decline, None) => {
                        return Err("a decline requires a reason".to_string());
                    }
                    (_, Some(r)) => non_empty("review reason", r)?,
                    _ => {}
                }
            }
            Command::AttachFile {
                tenant,
                file,
                owner,
                content_digest,
                media_type,
                attached_to,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("file id", file.as_str())?;
                non_empty("owner id", owner.as_str())?;
                // The digest is the reference's evidence about
                // content the core never holds: it must at
                // least be shaped like the sha256 it claims to
                // be.
                if content_digest.len() != 64
                    || !content_digest.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Err("content_digest must be 64 hex characters (sha256)".to_string());
                }
                non_empty("media type", media_type)?;
                match attached_to {
                    FileAttachment::Submission(s) => {
                        non_empty("attached submission id", s.as_str())?
                    }
                    FileAttachment::Person(p) => non_empty("attached person id", p.as_str())?,
                }
            }
            Command::GrantFileAccess {
                tenant,
                grant,
                file,
                grantee,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("grant id", grant.as_str())?;
                non_empty("file id", file.as_str())?;
                non_empty("grantee id", grantee.as_str())?;
            }
            Command::RevokeFileAccess { tenant, grant, .. } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("grant id", grant.as_str())?;
            }
            Command::SendMessage {
                tenant,
                message,
                sender,
                recipients,
                body,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("message id", message.as_str())?;
                non_empty("sender id", sender.as_str())?;
                if recipients.is_empty() {
                    return Err("a message must name at least one recipient".to_string());
                }
                let mut seen: Vec<&str> = Vec::new();
                for recipient in recipients {
                    non_empty("recipient id", recipient.as_str())?;
                    if seen.contains(&recipient.as_str()) {
                        return Err(format!("recipient {recipient} named more than once"));
                    }
                    seen.push(recipient.as_str());
                }
                non_empty("message body", body)?;
                // The subject is deliberately unchecked: it
                // may be empty.
            }
            Command::SetNotificationPreference {
                tenant,
                preference,
                person,
                category,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("preference id", preference.as_str())?;
                non_empty("person id", person.as_str())?;
                non_empty("category", category)?;
            }
            Command::QueueNotification {
                tenant,
                entry,
                recipient,
                category,
                body,
                related_message,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("outbox entry id", entry.as_str())?;
                non_empty("recipient id", recipient.as_str())?;
                non_empty("category", category)?;
                non_empty("notification body", body)?;
                if let Some(m) = related_message {
                    non_empty("related message id", m.as_str())?;
                }
            }
            Command::MarkDelivered { tenant, entry, .. } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("outbox entry id", entry.as_str())?;
            }
            Command::MarkFailed {
                tenant,
                entry,
                reason,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("outbox entry id", entry.as_str())?;
                non_empty("failure reason", reason)?;
            }
            Command::CreateDocument {
                tenant,
                document,
                kind,
                title,
                author,
                sections,
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("document id", document.as_str())?;
                non_empty("document kind", kind)?;
                non_empty("document title", title)?;
                non_empty("author id", author.as_str())?;
                crate::content::validate_sections(sections)?;
            }
            Command::ReviseDocument {
                tenant,
                document,
                sections,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("document id", document.as_str())?;
                crate::content::validate_sections(sections)?;
            }
            Command::PublishDocument {
                tenant,
                document,
                content_revision,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("document id", document.as_str())?;
                if *content_revision == 0 {
                    return Err(
                        "content revisions are 1-based; revision 0 does not exist".to_string()
                    );
                }
            }
            Command::WithdrawDocument {
                tenant, document, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("document id", document.as_str())?;
            }
            Command::QueueForSync {
                tenant, entity_id, ..
            }
            | Command::WithdrawFromSync {
                tenant, entity_id, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("sync target entity id", entity_id)?;
            }
            Command::ResolveConflict {
                tenant, conflict, ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("conflict id", conflict.as_str())?;
            }
            Command::DeclareRelationship {
                tenant,
                relationship,
                peer,
                contact,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("relationship id", relationship.as_str())?;
                non_empty("peer tenant id", peer.as_str())?;
                if peer == tenant {
                    return Err("a tenant cannot declare a relationship with itself".to_string());
                }
                if let Some(contact) = contact {
                    non_empty("contact person id", contact.as_str())?;
                }
            }
            Command::RevokeRelationship {
                tenant,
                relationship,
                ..
            } => {
                non_empty("tenant id", tenant.as_str())?;
                non_empty("relationship id", relationship.as_str())?;
            }
        }
        Ok(())
    }
}

/// A request as it arrives at the kernel: transport tenant context,
/// the authenticated principal (or its absence), and the typed
/// command. Both tenant fields must agree; either being absent or
/// unknown is a typed DENY (§3).
#[derive(Clone, Debug)]
pub struct Request {
    pub tenant: Option<TenantId>,
    pub principal: Option<crate::identity::AuthenticatedPrincipal>,
    pub command: Command,
}
