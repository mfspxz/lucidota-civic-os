//! Organization, Project, WorkOrder, Assignment, Dependency,
//! Milestone (mission §13). The §33 proving-slice entities plus
//! Phase 2's completion of the work model. No domain vocabulary
//! lives here: a tenant may *call* an Organization a "City Hall
//! Department" or a "Crew"; the engine sees `Organization` (§4).

use crate::id::{
    AssignmentId, DependencyId, MilestoneId, OrganizationId, PersonId, ProjectId, Revision,
    TenantId, WorkOrderId,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Organization {
    pub id: OrganizationId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub organization: OrganizationId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkOrderState {
    /// Created, not yet held by anyone.
    Open,
    /// Held by a live (offered or accepted) assignment.
    Assigned,
    /// The assignee reports the work done; awaiting verification.
    Completed,
    /// A verifier accepted the completed work.
    Verified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkOrder {
    pub id: WorkOrderId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub project: ProjectId,
    pub title: String,
    pub state: WorkOrderState,
}

/// The direction of a dependency as *declared* by its creator
/// (mission §13: Dependency is typed, never a bare pair of ids).
/// The kernel normalises every declaration to the same stored
/// `(blocker, blocked)` pair, so the two spellings of one fact
/// are one edge — a duplicate in either spelling is a duplicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DependencyKind {
    /// `from` blocks `to`: `to` cannot complete until `from` has.
    Blocks,
    /// `from` is blocked by `to`: `to` blocks `from`.
    BlockedBy,
}

impl DependencyKind {
    /// Normalise a declaration `(from, to, kind)` to the stored
    /// `(blocker, blocked)` pair.
    pub fn normalise(self, from: &WorkOrderId, to: &WorkOrderId) -> (WorkOrderId, WorkOrderId) {
        match self {
            DependencyKind::Blocks => (from.clone(), to.clone()),
            DependencyKind::BlockedBy => (to.clone(), from.clone()),
        }
    }
}

/// A dependency between two work orders in one tenant: `blocked`
/// cannot complete while `blocker` is incomplete (neither
/// Completed nor Verified). The graph is acyclic by construction —
/// the kernel refuses an edge that would close a cycle, because a
/// cycle is a set of work orders none of which can ever complete.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub id: DependencyId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub blocker: WorkOrderId,
    pub blocked: WorkOrderId,
    /// The spelling the creator used; provenance only. All
    /// semantics read `blocker` / `blocked`.
    pub declared_kind: DependencyKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilestoneState {
    Open,
    Achieved,
}

/// A named marker on a project (mission §13). Achieving one is a
/// state transition by command, like everything else; nothing
/// derives it silently from work-order states.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: MilestoneId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub project: ProjectId,
    pub name: String,
    pub state: MilestoneState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssignmentState {
    /// Offered to the assignee; not yet answered.
    Offered,
    /// The assignee accepted the work.
    Accepted,
    /// The assignee declined the offer, with a reason. Terminal:
    /// the work order returns to Open and may be re-offered.
    Declined,
    /// The assignee reports the work done; awaiting verification.
    Completed,
    /// A verifier accepted the completed work. Terminal. Reached
    /// through `VerifyWorkOrder` — verifying the work *is*
    /// verifying the assignment that did it; there is one act,
    /// one receipt (§34).
    Verified,
    /// A verifier rejected the completed work, with a reason.
    /// Terminal: the work order returns to Open and the work
    /// must be re-offered, not silently redone.
    Rejected,
}

/// An assignment of one work order to one person. Acceptance,
/// decline, and completion are the assignee's own acts
/// (subject-scoped capabilities); verification and rejection are
/// a separate act by a separate capability (§33 workflow).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub id: AssignmentId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub work_order: WorkOrderId,
    pub assignee: PersonId,
    pub state: AssignmentState,
    /// The reason recorded by a decline or a rejection. Evidence,
    /// never authority; `None` in every other state.
    pub resolution_note: Option<String>,
}
