//! Capability, Role, Membership, CapabilityGrant (mission §6, §13).
//!
//! RBAC is convenience; capabilities are authority. A Role is a
//! *named bundle* of capabilities defined by tenant configuration.
//! `mutation_class` reuses the fabric's canonical
//! `organelle_manifest::MutationClass` unchanged (organelle map
//! 005 §5 — a real path dependency, not a re-declaration).

use crate::id::{MembershipId, OrganizationId, PersonId, Revision, RoleId, TenantId};
use organelle_manifest::MutationClass;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Which objects a capability reaches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjectScope {
    /// Any object of the capability's object type in the tenant.
    Any,
    /// Exactly one object, by id.
    Specific(String),
}

/// Whose objects a capability may act on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubjectScope {
    /// Any subject (e.g. a verifier acting on someone else's work).
    Any,
    /// Only the principal's own (e.g. accepting one's own
    /// assignment). The kernel checks this against entity state.
    SelfOnly,
    /// Exactly one person.
    SpecificPerson(PersonId),
}

/// A capability, per mission §6. Authority is always scoped to
/// exactly one tenant: a capability minted for tenant A says
/// nothing in tenant B (ST-07: scope is capability-bound, never a
/// string parsed at the point of use).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    pub action: String,
    pub object_type: String,
    pub object_scope: ObjectScope,
    pub subject_scope: SubjectScope,
    pub tenant_scope: TenantId,
    pub mutation_class: MutationClass,
    pub constraints: BTreeMap<String, String>,
    /// Unix seconds; `None` = no expiry. Checked against the
    /// caller-supplied `now` (the core never reads a clock).
    pub expiry: Option<i64>,
}

/// A request to exercise a capability, assembled by the kernel from
/// the command + entity state.
#[derive(Clone, Debug)]
pub struct CapabilityRequest<'a> {
    pub action: &'a str,
    pub object_type: &'a str,
    pub object_id: Option<&'a str>,
    /// The person the action acts *on* (assignee, member, ...),
    /// when the command has one.
    pub subject: Option<&'a PersonId>,
    pub tenant: &'a TenantId,
    pub principal: &'a PersonId,
    pub now: i64,
}

impl Capability {
    /// Does this capability permit this request? Pure predicate;
    /// the kernel aggregates it over a principal's effective set.
    pub fn permits(&self, req: &CapabilityRequest<'_>) -> bool {
        if self.action != req.action || self.object_type != req.object_type {
            return false;
        }
        // Every slice command is a Write; a ReadOnly capability can
        // never authorise a mutation (fabric manifest rule, 005 §1).
        if self.mutation_class == MutationClass::ReadOnly {
            return false;
        }
        if self.tenant_scope != *req.tenant {
            return false;
        }
        if let Some(expiry) = self.expiry {
            if req.now >= expiry {
                return false;
            }
        }
        match &self.object_scope {
            ObjectScope::Any => {}
            ObjectScope::Specific(id) => {
                if req.object_id != Some(id.as_str()) {
                    return false;
                }
            }
        }
        match &self.subject_scope {
            SubjectScope::Any => true,
            // SelfOnly constrains commands that act *on a subject*:
            // the subject, when there is one, must be the principal.
            // A command with no subject is not acting on anyone
            // else, so it is not blocked.
            SubjectScope::SelfOnly => req.subject.is_none() || req.subject == Some(req.principal),
            SubjectScope::SpecificPerson(p) => req.principal == p,
        }
    }
}

/// A role: a named bundle of capabilities, tenant-scoped.
/// Materialised from the tenant's `RoleDefinition`s at tenant
/// creation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: RoleId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub name: String,
    pub capabilities: Vec<Capability>,
}

/// A direct grant of one capability to one person in one tenant,
/// outside any role. Grants enter the store only via deployment
/// bootstrap (kernel bind) or as the recorded effect of an
/// authorised command — never via tenant configuration (ST-09).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityGrant {
    pub tenant: TenantId,
    pub person: PersonId,
    pub capability: Capability,
    /// Who issued the grant: a person id, or a deployment marker
    /// such as "deployment-bootstrap" / "tenant-bootstrap".
    pub granted_by: String,
}

/// Membership lifecycle state. Suspension (autopsy row 8) is a
/// state of the membership, not of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MembershipState {
    Active,
    Suspended,
}

/// A person's membership in one organization, carrying their role
/// names in that organization. Authority derives from the union of
/// role capabilities over all of a person's memberships in a
/// tenant, plus their direct grants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub id: MembershipId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub person: PersonId,
    pub organization: OrganizationId,
    pub roles: Vec<String>,
    pub state: MembershipState,
}
