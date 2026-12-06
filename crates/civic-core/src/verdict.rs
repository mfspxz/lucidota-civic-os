//! Authorization verdicts and execution outcomes (mission §7).
//!
//! Verdicts are typed: `Allow` / `Deny(reason)` / `Unknown(reason)`.
//! `Unknown` never mutates. Cross-tenant access is a boundary
//! violation — a distinct outcome, not an ordinary failed lookup
//! (§3). A stale-revision write is a typed conflict, never a
//! silent overwrite (ST-06).

use crate::id::TenantId;
use crate::receipt::Receipt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DenyReason {
    /// No tenant context was supplied (§3: missing => DENY).
    MissingTenant,
    /// The named tenant does not exist (§3: unknown => DENY).
    UnknownTenant,
    /// The tenant is archived (follow-up 5): retired and
    /// frozen. Every mutation against an archived tenant is
    /// denied with this reason — the one exception is
    /// `UnarchiveTenant`, the transition out of the state.
    /// Unlike denials against an active tenant, this one is
    /// returned *unreceipted*: the archive receipt seals the
    /// tenant's position in the chain, and appending a denial
    /// receipt would move the very head the seal fixes (the
    /// tenant-scale form of HR-2a — an auditor holding the
    /// head named by the archive receipt must be able to
    /// verify the tenant's export at any later time). Reads
    /// and exports are unaffected: archival freezes mutation,
    /// not evidence.
    TenantArchived,
    /// Tenant context and command disagree (§3: ambiguous => DENY).
    AmbiguousTenant,
    /// No authenticated principal. Every mutation requires one (§5).
    Unauthenticated,
    /// The principal's session is bound to a different tenant.
    PrincipalBoundElsewhere,
    /// The command failed schema validation.
    SchemaInvalid(String),
    /// No effective capability permits the command.
    MissingCapability { action: String },
    /// Tenant policy denies the action.
    PolicyDenied(String),
    /// A tenant-policy additional requirement is unmet.
    PolicyRequirementUnmet { action: String },
    /// A referenced entity does not exist in this tenant.
    NotFound { entity: String },
    /// An entity with this id already exists in this tenant.
    AlreadyExists { entity: String },
    /// The entity is in a state that forbids the transition.
    InvalidState { entity: String, detail: String },
    /// A capped occurrence has no seat left (Phase 3). The claim
    /// was evaluated inside the claim transaction itself, so this
    /// denial is a fact about committed state, never about a
    /// stale read (ST-03).
    CapacityExhausted { entity: String, capacity: u32 },
    /// An offer has less unclaimed quantity than an accept
    /// requests (Phase 4). Like `CapacityExhausted`, the
    /// remainder was computed inside the claim transaction
    /// itself, so this denial is a fact about committed state,
    /// never about a stale read — and the claim is never
    /// partially applied.
    QuantityExhausted { entity: String, remaining: u64 },
    /// Tenant configuration is invalid (e.g. admin role undefined).
    Configuration(String),
    /// No grant gives the principal access to this private file
    /// (Phase 5). File access is grant-based, not
    /// capability-based, so a capability denial would
    /// misdescribe it: the principal may be fully authenticated
    /// and capable, and still hold no grant for this reference
    /// (ST-04).
    FileAccessDenied { entity: String },
    /// A budget-subject principal (an automation / assistant,
    /// §8) has exhausted its provisioned usage budget for the
    /// current window (Phase 12, ST-08). The count behind this
    /// denial was claimed inside the pipeline itself, so it is
    /// a fact about committed accounting state, never about a
    /// stale read — and an *unreadable* accounting record is
    /// not this denial but `Unknown`: the two failures are
    /// never collapsed (F-08).
    BudgetExhausted { limit: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnknownReason {
    /// The store could not be read; infrastructure failure is
    /// never converted into authorization (§23).
    StoreUnavailable(String),
    /// Tenant policy names an unresolvable requirement (§7).
    PolicyUnresolvable(String),
}

/// The §7 verdict of the authorization stages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthorizationVerdict {
    Allow,
    Deny(DenyReason),
    Unknown(UnknownReason),
}

/// A cross-tenant access attempt: the entity exists, but under a
/// different tenant boundary than the command's context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundaryViolation {
    pub entity: String,
    pub entity_tenant: TenantId,
    pub context_tenant: TenantId,
}

/// A revision conflict: the writer's expected revision is stale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionConflict {
    pub entity: String,
    pub expected: u64,
    pub actual: u64,
}

/// The full outcome of `Kernel::execute`. Only `Executed` mutates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionOutcome {
    Executed(Receipt),
    Denied(DenyReason),
    Unknown(UnknownReason),
    BoundaryViolation(BoundaryViolation),
    Conflict(RevisionConflict),
}

impl ExecutionOutcome {
    pub fn is_executed(&self) -> bool {
        matches!(self, ExecutionOutcome::Executed(_))
    }
}

/// The outcome of a kernel read-authorization question (Phase
/// 5: file access, submission answers). Reads never mutate and
/// never receipt, but they are answered by the kernel — from
/// grants and capabilities, not by handing clients the store —
/// and they fail closed: only `Granted` yields the protected
/// data, `Unknown` yields nothing (§23), and a cross-tenant
/// target is a boundary violation, not an empty result (§3).
/// A capability-less read attempt is `Denied`, a distinct fact
/// from "no such entity": the two are never collapsed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadOutcome<T> {
    Granted(T),
    Denied(DenyReason),
    Unknown(UnknownReason),
    BoundaryViolation(BoundaryViolation),
}
