//! Tenant, tenant boundary, tenant configuration (mission §3, §4).
//!
//! Tenancy is first-class: every tenant-scoped entity carries its
//! `TenantId` explicitly, every repository query requires tenant
//! context, and there is no default tenant anywhere in the core.
//! Missing / unknown / ambiguous tenant is a typed `Deny`, never a
//! fallback (ST-01).

use crate::id::{Revision, TenantId};
use crate::policy::TenantPolicy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A named bundle of capability *actions* defined by tenant
/// configuration. The full `Capability` values (with tenant scope)
/// are materialised when the tenant is created; the definition is
/// configuration data, not authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleDefinition {
    /// Name within the tenant, e.g. "CityAdministrator", "Owner".
    pub name: String,
    /// Capability action names this role carries, e.g.
    /// "workorder.complete". Object types are resolved by the kernel
    /// from the action table; a definition naming an action the
    /// kernel does not know is a configuration error at tenant
    /// creation, not a runtime surprise.
    pub capability_actions: Vec<String>,
    /// `true` if the role may complete work it was not assigned.
    /// Kept explicit: subject scope is part of the role definition
    /// so it is visible in configuration, not hidden in code.
    pub any_subject: bool,
}

/// Tenant configuration: vocabulary, roles, policy, presentation
/// settings. Decides business policy only. It cannot mint a
/// principal, waive the kernel, or name a default tenant (§29,
/// ST-09).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantConfiguration {
    /// Human display name, e.g. "Cute City".
    pub display_name: String,
    /// Presentation vocabulary: semantic object -> tenant noun
    /// (§4). E.g. `{"organization": "City Hall Department"}`.
    /// Presentation only; the kernel still sees `Organization`.
    pub vocabulary: BTreeMap<String, String>,
    /// Role definitions available in this tenant.
    pub role_definitions: Vec<RoleDefinition>,
    /// Name of the role definition whose capabilities the tenant
    /// founder receives as a direct grant at `CreateTenant`. Must
    /// name one of `role_definitions`; otherwise tenant creation
    /// is denied as a configuration error.
    pub admin_role: String,
    /// Tenant business policy (§7).
    pub policy: TenantPolicy,
    /// Arbitrary presentation/feature settings (the source's
    /// `communities.settings` JSONB, genericised). Flipping any
    /// value here — including a `demo: true` flag — never mints a
    /// principal or a capability (ST-09).
    pub settings: BTreeMap<String, serde_json::Value>,
}

impl TenantConfiguration {
    pub fn role_definition(&self, name: &str) -> Option<&RoleDefinition> {
        self.role_definitions.iter().find(|r| r.name == name)
    }
}

/// A tenant's lifecycle state (follow-up 5: tenant retirement
/// semantics, `docs/conversion-journal/followup-tenant-lifecycle.md`).
///
/// `Active` is the state a tenant is created in and the state
/// every pre-lifecycle record deserialises to (the `#[serde(default)]`
/// on `Tenant::status`): an append log written before this field
/// existed holds active tenants, which is what they were.
/// `Archived` is the retirement state — the tenant is frozen:
/// the kernel denies every mutation against it with
/// `DenyReason::TenantArchived`, while reads and receipt exports
/// continue to be served from the preserved state. Archival is
/// a state transition executed and receipted through the one
/// pipeline (`Command::ArchiveTenant` / `Command::UnarchiveTenant`),
/// never a store-level edit. There is no deletion state and no
/// deletion path: the negative result and its reasoning are
/// recorded in the follow-up 5 journal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TenantStatus {
    #[default]
    Active,
    Archived,
}

/// A tenant. The kernel never holds a tenant value without its id;
/// the id *is* the boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tenant {
    pub id: TenantId,
    pub revision: Revision,
    pub configuration: TenantConfiguration,
    /// Lifecycle state (follow-up 5). Defaulted on
    /// deserialisation so pre-lifecycle store records load as
    /// the active tenants they were.
    #[serde(default)]
    pub status: TenantStatus,
}

/// The boundary of a tenant, as a first-class value. An entity
/// belongs to exactly one boundary; a query or command naming a
/// different boundary for that entity is a boundary violation (§3),
/// not a failed lookup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantBoundary(pub TenantId);

impl TenantBoundary {
    /// `true` iff the entity's tenant is inside this boundary.
    pub fn contains(&self, entity_tenant: &TenantId) -> bool {
        &self.0 == entity_tenant
    }
}

/// Marker type for a resolved tenant context. Constructible only
/// through the kernel's resolution step, which verifies the tenant
/// exists; a missing or unknown tenant never yields one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TenantContext {
    pub tenant_id: TenantId,
}

impl TenantContext {
    pub fn boundary(&self) -> TenantBoundary {
        TenantBoundary(self.tenant_id.clone())
    }
}
