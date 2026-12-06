//! Replication posture (mission §12, Phase 9).
//!
//! Offline is a normal operating state, and a local node's
//! state is *local* until a peer has actually validated it.
//! §12 names the honesty rule: "Do not lie by calling
//! local-only state globally confirmed." This module is the
//! vocabulary that rule is stated in — the states an entity's
//! replication posture can be in, and the transitions between
//! them. Phase 9 defines the vocabulary and the operator
//! commands that move it locally; Phase 10's mesh validation
//! will drive the peer-facing transitions with signed remote
//! operations checked against this same table.
//!
//! §12 lists six possible states. Four are representable now:
//!
//! - §12 `LocalOnly` — [`SyncState::LocalOnly`]
//! - §12 `PendingReplication` — [`SyncState::PendingSync`]
//! - §12 `Replicated` — [`SyncState::Synced`]
//! - §12 `Conflict` — [`SyncState::Conflicted`]
//!
//! §12's remaining two — `RejectedRemote` and `Superseded` —
//! are verdicts *about a remote operation*, not postures of a
//! local entity; they arrive with the operations they judge,
//! in Phase 10, and are deliberately not variants here.
//!
//! Posture is a record about an entity, not a field on it:
//! entities keep exactly one revision counter (their own),
//! and replication bookkeeping never rewrites domain state.
//! An entity with no record is `LocalOnly` — absence IS the
//! local-only state, so a node that never meshes carries no
//! sync overhead at all.

use crate::id::{Revision, TenantId};
use serde::{Deserialize, Serialize};

/// The replication posture of one tenant-scoped entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncState {
    /// The entity exists only on this node. This is the
    /// default — and the state of every entity that has no
    /// sync record at all.
    LocalOnly,
    /// The entity is declared for replication: when a peer
    /// relationship exists, this entity is offered. Nothing
    /// has been acknowledged by anyone.
    PendingSync,
    /// A peer has validated and accepted the entity at its
    /// current revision. Reachable ONLY by a validated remote
    /// acknowledgement (Phase 10) — no local command may mint
    /// it, because a local node cannot confirm global state
    /// by itself (§12).
    Synced,
    /// A peer holds a divergent revision and the divergence
    /// is preserved, unresolved (§11: conflict is preserved
    /// explicitly, never blind last-write-wins). Reachable
    /// only from a validated remote operation (Phase 10).
    Conflicted,
}

impl SyncState {
    /// The transition table. Every posture change in the
    /// system — by operator command now, by validated remote
    /// operation in Phase 10 — is checked against this one
    /// table; a transition not listed here does not happen.
    ///
    /// - `LocalOnly -> PendingSync`: declared for replication.
    /// - `PendingSync -> LocalOnly`: declaration withdrawn.
    /// - `PendingSync -> Synced`: peer acknowledgement.
    /// - `PendingSync -> Conflicted`: peer divergence found.
    /// - `Synced -> PendingSync`: locally mutated after sync —
    ///   the peer's copy is stale, so the entity is owed again.
    /// - `Synced -> Conflicted`: a peer's divergent revision
    ///   arrives against a synced entity.
    /// - `Conflicted -> PendingSync`: the conflict was
    ///   resolved locally; the resolution is offered.
    /// - `Conflicted -> LocalOnly`: replication of this
    ///   entity abandoned; the local copy stands alone.
    ///
    /// A state never "transitions" to itself.
    pub fn can_transition_to(self, next: SyncState) -> bool {
        use SyncState::*;
        matches!(
            (self, next),
            (LocalOnly, PendingSync)
                | (PendingSync, LocalOnly)
                | (PendingSync, Synced)
                | (PendingSync, Conflicted)
                | (Synced, PendingSync)
                | (Synced, Conflicted)
                | (Conflicted, PendingSync)
                | (Conflicted, LocalOnly)
        )
    }
}

/// The tenant-scoped entity families a sync record can name.
///
/// Deliberately absent: `Tenant` (the boundary itself, not an
/// entity inside one), `Role` (materialised from tenant
/// configuration — the configuration is what replicates),
/// `IdentityBinding` (deployment-provisioned, §5 adapter
/// state), `CapabilityGrant` (authority; how grants cross a
/// mesh is Phase 10's open question, not a posture), and the
/// immutable derived-id children `FormRevision` /
/// `ContentRevision` / `FileAccessGrant` — their posture is
/// their parent's (`FormDefinition`, `ContentDocument`,
/// `FileReference`), because they are never replicated apart
/// from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SyncEntityKind {
    Person,
    Organization,
    Membership,
    Project,
    WorkOrder,
    Assignment,
    Dependency,
    Milestone,
    Place,
    Event,
    Schedule,
    Occurrence,
    Reservation,
    Resource,
    ResourceNeed,
    ResourceOffer,
    ResourceCommitment,
    InventoryObservation,
    FormDefinition,
    Submission,
    FileReference,
    Message,
    NotificationPreference,
    OutboxEntry,
    ContentDocument,
}

impl SyncEntityKind {
    /// Stable name: the store key component and the receipt
    /// detail vocabulary. Never renumbered or renamed — a
    /// name in a written log line must mean the same kind
    /// forever.
    pub fn name(self) -> &'static str {
        match self {
            SyncEntityKind::Person => "Person",
            SyncEntityKind::Organization => "Organization",
            SyncEntityKind::Membership => "Membership",
            SyncEntityKind::Project => "Project",
            SyncEntityKind::WorkOrder => "WorkOrder",
            SyncEntityKind::Assignment => "Assignment",
            SyncEntityKind::Dependency => "Dependency",
            SyncEntityKind::Milestone => "Milestone",
            SyncEntityKind::Place => "Place",
            SyncEntityKind::Event => "Event",
            SyncEntityKind::Schedule => "Schedule",
            SyncEntityKind::Occurrence => "Occurrence",
            SyncEntityKind::Reservation => "Reservation",
            SyncEntityKind::Resource => "Resource",
            SyncEntityKind::ResourceNeed => "ResourceNeed",
            SyncEntityKind::ResourceOffer => "ResourceOffer",
            SyncEntityKind::ResourceCommitment => "ResourceCommitment",
            SyncEntityKind::InventoryObservation => "InventoryObservation",
            SyncEntityKind::FormDefinition => "FormDefinition",
            SyncEntityKind::Submission => "Submission",
            SyncEntityKind::FileReference => "FileReference",
            SyncEntityKind::Message => "Message",
            SyncEntityKind::NotificationPreference => "NotificationPreference",
            SyncEntityKind::OutboxEntry => "OutboxEntry",
            SyncEntityKind::ContentDocument => "ContentDocument",
        }
    }
}

/// One entity's replication posture, as a revisioned record.
///
/// The record has its own revision counter, distinct from the
/// entity's: posture changes are bookkeeping about the
/// entity, and must not masquerade as mutations OF it (a
/// work order's revision means its work state; queueing it
/// for sync does not change the work). Posture changes only
/// ever happen through kernel commands checked against
/// [`SyncState::can_transition_to`] — the store surface
/// offers no other writer, and there is no ambient process
/// that moves posture on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub tenant: TenantId,
    pub revision: Revision,
    pub entity_kind: SyncEntityKind,
    pub entity_id: String,
    pub state: SyncState,
}
