//! Civic OS core — Phase 1: tenancy, identity, capability
//! authority, the typed command model, ONE mutation pipeline, and
//! the receipt chain.
//!
//! One canonical domain engine (mission §1): every interface —
//! web tenant, local browser, CLI, MCP, mesh peer, automation —
//! reaches the same mutation path in `kernel::Kernel`. Deployment
//! topology and tenant vocabulary vary; semantics do not.

pub mod budget;
pub mod capability;
pub mod command;
pub mod content;
pub mod domain;
pub mod events;
pub mod forms;
pub mod id;
pub mod identity;
pub mod kernel;
pub mod mesh;
pub mod messaging;
pub mod policy;
pub mod receipt;
pub mod relationships;
pub mod resources;
pub mod store;
pub mod sync;
pub mod tenant;
pub mod verdict;

pub use budget::{UsageBudget, UsageRecord};
pub use capability::{
    Capability, CapabilityGrant, CapabilityRequest, Membership, MembershipState, ObjectScope, Role,
    SubjectScope,
};
pub use command::{Command, Request};
pub use content::{
    content_revision_id, validate_sections, ContentDocument, ContentRevision, ContentSection,
    PublicationState,
};
pub use domain::{
    Assignment, AssignmentState, Dependency, DependencyKind, Milestone, MilestoneState,
    Organization, Project, WorkOrder, WorkOrderState,
};
pub use events::{
    expand, occurrence_id, Event, Place, Reservation, ReservationState, Schedule,
    ScheduleOccurrence, MAX_OCCURRENCES,
};
pub use forms::{
    file_access_permitted, form_revision_id, validate_answers, Answer, AnswerValue, FieldKind,
    FileAccessGrant, FileAttachment, FileGrantState, FileReference, FileVisibility, FormDefinition,
    FormFieldDefinition, FormRevision, ReviewDecision, Submission, SubmissionState,
};
pub use id::{
    AssignmentId, ContentDocumentId, ContentRevisionId, DependencyId, EventId, FileGrantId,
    FileReferenceId, FormDefinitionId, FormRevisionId, InventoryObservationId, MembershipId,
    MessageId, MilestoneId, NotificationPreferenceId, OccurrenceId, OrganizationId, OutboxEntryId,
    PersonId, PlaceId, ProjectId, RelationshipId, ReservationId, ResourceCommitmentId, ResourceId,
    ResourceNeedId, ResourceOfferId, Revision, RoleId, ScheduleId, SubmissionId, TenantId,
    WorkOrderId,
};
pub use identity::{AuthenticatedPrincipal, IdentityAssurance, IdentityBinding, Person};
pub use kernel::{BindError, Kernel};
pub use mesh::{
    command_entity, command_expected_revision, replicable_command, translate_expected_revision,
    AppliedOpRecord, ConflictId, ConflictRecord, ConflictState, ConflictWinner, EffectiveVerdict,
    ImportOutcome, MeshError, NodeId, NodeIdentity, OpEnvelope, OpRecord, PeerDeclaration,
    PeerRevocation, ReVerdict, ReVerdictError, ReVerdictId, ReVerdictRecord, RecordedVerdict,
    RejectionReason, SignedOp,
};
pub use messaging::{
    delivery_decision, Message, NotificationChannel, NotificationClass, NotificationPreference,
    OutboxEntry, OutboxState, SuppressionDecision, SuppressionReason,
};
pub use policy::TenantPolicy;
pub use receipt::{
    verify_chain, verify_chain_against_head, verify_chain_jsonl, verify_chain_jsonl_against_head,
    verify_tenant_export, ChainHead, ExportHead, Receipt, ReceiptDraft, ReceiptEvent, ReceiptPage,
};
pub use relationships::{
    derive_view, live_declaration, DeclarationState, PeerAddress, PeerContact,
    RelationshipDeclaration, RelationshipScope, RelationshipStatus, RelationshipView,
};
pub use resources::{
    committed_quantity, fulfilled_quantity, CommitmentState, InventoryObservation, Resource,
    ResourceCommitment, ResourceNeed, ResourceOffer,
};
pub use store::Repository;
pub use sync::{SyncEntityKind, SyncRecord, SyncState};
pub use tenant::{
    RoleDefinition, Tenant, TenantBoundary, TenantConfiguration, TenantContext, TenantStatus,
};
pub use verdict::{
    AuthorizationVerdict, BoundaryViolation, DenyReason, ExecutionOutcome, ReadOutcome,
    RevisionConflict, UnknownReason,
};
