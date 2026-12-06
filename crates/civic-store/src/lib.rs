//! Storage adapters for Civic OS Phase 1 (mission §9).
//!
//! Two adapters behind civic-core's narrow repository traits:
//!
//! - `MemoryStore` — in-memory; honest limitation, stated like the
//!   fabric's kv-store states its own: state is lost on restart.
//! - `AppendLogStore` — the same state, with every committed
//!   mutation appended as one canonical JSON line to a log file;
//!   opening the log replays it. This is the ref-ledger-append
//!   pattern (005 §10) applied to entity state.
//!
//! Both are tenant-fenced by construction (every query takes a
//! tenant) and enforce expected-revision commits atomically
//! (single-threaded `&mut self` commit = the transaction).

// The MemoryStore digest builds one serde_json::json! snapshot
// with an entry per entity family; the macro's expansion crossed
// the default recursion limit as families were added
// (re-verdicts, then relationships). The limit is a compiler
// knob, not a design constraint.
#![recursion_limit = "256"]

use civic_core::capability::{CapabilityGrant, Membership, Role};
use civic_core::content::{ContentDocument, ContentRevision};
use civic_core::domain::{Assignment, Dependency, Milestone, Organization, Project, WorkOrder};
use civic_core::events::{Event, Place, Reservation, Schedule, ScheduleOccurrence};
use civic_core::forms::{FileAccessGrant, FileReference, FormDefinition, FormRevision, Submission};
use civic_core::id::{
    AssignmentId, ContentDocumentId, ContentRevisionId, DependencyId, EventId, FileGrantId,
    FileReferenceId, FormDefinitionId, FormRevisionId, InventoryObservationId, MembershipId,
    MessageId, MilestoneId, NotificationPreferenceId, OccurrenceId, OrganizationId, OutboxEntryId,
    PersonId, PlaceId, ProjectId, RelationshipId, ReservationId, ResourceCommitmentId, ResourceId,
    ResourceNeedId, ResourceOfferId, Revision, RoleId, ScheduleId, SubmissionId, TenantId,
    WorkOrderId,
};
use civic_core::identity::{IdentityBinding, Person};
use civic_core::mesh::{
    AppliedOpRecord, ConflictId, ConflictRecord, NodeId, OpRecord, PeerDeclaration, PeerRevocation,
    ReVerdictRecord,
};
use civic_core::messaging::{Message, NotificationChannel, NotificationPreference, OutboxEntry};
use civic_core::receipt::{ExportHead, Receipt, ReceiptPage};
use civic_core::relationships::RelationshipDeclaration;
use civic_core::resources::{
    InventoryObservation, Resource, ResourceCommitment, ResourceNeed, ResourceOffer,
};
use civic_core::store::{
    AssignmentStore, ConflictStore, ContentDocumentStore, DependencyStore, EventStore,
    FileAccessGrantStore, FileReferenceStore, FormDefinitionStore, GrantStore,
    IdentityBindingStore, InventoryObservationStore, MembershipStore, MessageStore, MilestoneStore,
    NotificationPreferenceStore, OccurrenceStore, OpLogStore, OrganizationStore, OutboxStore,
    PeerStore, PersonStore, PlaceStore, ProjectStore, ReVerdictStore, ReceiptStore,
    RelationshipStore, Repository, ReservationStore, ResourceCommitmentStore, ResourceNeedStore,
    ResourceOfferStore, ResourceStore, RoleStore, ScheduleStore, StoreCapabilities, StoreError,
    SubmissionStore, SyncStore, TenantStore, UsageStore, WorkOrderStore,
};
use civic_core::sync::{SyncEntityKind, SyncRecord};
use civic_core::tenant::Tenant;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;

type Key = (String, String);

fn key(tenant: &TenantId, id: &str) -> Key {
    (tenant.0.clone(), id.to_string())
}

fn check_commit(
    existing_rev: Option<Revision>,
    expected: Option<Revision>,
    entity: &str,
) -> Result<(), StoreError> {
    match (existing_rev, expected) {
        (Some(_), None) => Err(StoreError::AlreadyExists {
            entity: entity.to_string(),
        }),
        (Some(actual), Some(exp)) if actual != exp => Err(StoreError::RevisionConflict {
            entity: entity.to_string(),
            expected: exp.0,
            actual: actual.0,
        }),
        (None, Some(exp)) => Err(StoreError::RevisionConflict {
            entity: entity.to_string(),
            expected: exp.0,
            actual: 0,
        }),
        _ => Ok(()),
    }
}

#[derive(Default)]
pub struct MemoryStore {
    tenants: BTreeMap<String, Tenant>,
    persons: BTreeMap<Key, Person>,
    bindings: BTreeMap<Key, IdentityBinding>,
    organizations: BTreeMap<Key, Organization>,
    memberships: BTreeMap<Key, Membership>,
    roles: BTreeMap<Key, Role>,
    grants: Vec<CapabilityGrant>,
    projects: BTreeMap<Key, Project>,
    work_orders: BTreeMap<Key, WorkOrder>,
    assignments: BTreeMap<Key, Assignment>,
    dependencies: BTreeMap<Key, Dependency>,
    milestones: BTreeMap<Key, Milestone>,
    places: BTreeMap<Key, Place>,
    events: BTreeMap<Key, Event>,
    schedules: BTreeMap<Key, Schedule>,
    occurrences: BTreeMap<Key, ScheduleOccurrence>,
    reservations: BTreeMap<Key, Reservation>,
    resources: BTreeMap<Key, Resource>,
    needs: BTreeMap<Key, ResourceNeed>,
    offers: BTreeMap<Key, ResourceOffer>,
    commitments: BTreeMap<Key, ResourceCommitment>,
    observations: BTreeMap<Key, InventoryObservation>,
    forms: BTreeMap<Key, FormDefinition>,
    form_revisions: BTreeMap<Key, FormRevision>,
    submissions: BTreeMap<Key, Submission>,
    file_references: BTreeMap<Key, FileReference>,
    file_grants: BTreeMap<Key, FileAccessGrant>,
    messages: BTreeMap<Key, Message>,
    preferences: BTreeMap<Key, NotificationPreference>,
    outbox_entries: BTreeMap<Key, OutboxEntry>,
    documents: BTreeMap<Key, ContentDocument>,
    content_revisions: BTreeMap<Key, ContentRevision>,
    /// Sync records keyed by (tenant, entity kind name, entity
    /// id) — Phase 9. Absence of a record IS the LocalOnly
    /// posture; this map holds only entities whose posture has
    /// been moved by a command.
    sync_records: BTreeMap<(String, String, String), SyncRecord>,
    /// Mesh peer declarations keyed by (tenant, node) — Phase
    /// 10. Deployment records, written at kernel bind. Holds
    /// only declarations IN FORCE: a revocation removes its
    /// declaration from this map (the declaration itself
    /// survives in the append log's history).
    peers: BTreeMap<(String, String), PeerDeclaration>,
    /// Peer revocations in record order — follow-up 17.
    /// Append-only, like the conflicts map: a revocation is
    /// never deleted, and a re-pairing after it is a new
    /// declaration record, not an edit to this list.
    peer_revocations: Vec<PeerRevocation>,
    /// The op outbox: executed replicable commands keyed by
    /// (tenant, receipt chain position) — Phase 10.
    op_records: BTreeMap<(String, u64), OpRecord>,
    /// Verdicts on remote operations, keyed by op id — the
    /// idempotence registry, Phase 10.
    applied_ops: BTreeMap<String, AppliedOpRecord>,
    /// Preserved mesh conflicts keyed by (tenant, conflict
    /// id) — Phase 10. Resolved records stay; nothing here is
    /// ever deleted.
    conflicts: BTreeMap<Key, ConflictRecord>,
    /// Current re-verdict records keyed by subject op id —
    /// post-Phase 12 (the re-verdict model). One current
    /// record per subject; superseded revisions survive in
    /// the append log, and the applied-op registry's first
    /// verdicts are a separate map this never touches.
    reverdicts: BTreeMap<String, ReVerdictRecord>,
    receipts: Vec<Receipt>,
    advertised: Option<StoreCapabilities>,
    /// Test-facing fault injection (Phase 6): when set,
    /// preference reads fail with `StoreError::Unavailable`.
    /// Exists so the ST-05 named test can present an adapter
    /// whose preference store errors — the exact failure the
    /// source modelled as consent — the same precedent as
    /// `advertising` above. No production path sets it.
    preference_read_failure: Option<String>,
    /// Usage budgets keyed by (tenant, principal) — Phase 12.
    /// Deployment-provisioned records (ST-08).
    budgets: BTreeMap<Key, civic_core::UsageBudget>,
    /// Usage accounting records keyed by (tenant, principal)
    /// — Phase 12. One current record per principal; window
    /// rollovers replace it through revision-checked commits.
    usage: BTreeMap<Key, civic_core::UsageRecord>,
    /// Test-facing fault injection (Phase 12): when set,
    /// `get_usage` fails with `StoreError::Unavailable` —
    /// the F-08 failure (the accounting ledger cannot be
    /// read) presented to the ST-08 named test. Note the
    /// fault is scoped to the *accounting* read, exactly as
    /// the source's failure was scoped to its usage table:
    /// budget records still read, every other surface still
    /// works, and only budget-subject principals are gated
    /// by this surface at all. No production path sets it.
    usage_read_failure: Option<String>,
    /// Cross-tenant relationship declarations keyed by
    /// (declaring tenant, declaration id) — follow-up 6.
    /// Revoked declarations stay; nothing here is ever deleted.
    relationships: BTreeMap<Key, RelationshipDeclaration>,
    /// Test-facing fault injection (Phase 6): when set,
    /// `preference_for` returns a row naming a *different*
    /// person than the one asked about — an incoherent read,
    /// the wrong-row failure class (the source's tenant
    /// fallback returned another community's data the same
    /// way). Exists so the ST-05 test family can prove the
    /// kernel treats a corrupt record as Unknown, never as
    /// consent. No production path sets it.
    preference_read_corrupt: bool,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// A store that advertises the given capabilities. Exists so a
    /// deployment wrapper — and the ST-02 test — can present an
    /// adapter whose advertisement the kernel must refuse at bind
    /// time (§9: a backend that cannot provide an invariant cannot
    /// advertise the capability). The store's *behaviour* is
    /// unchanged; the advertisement is what bind checks.
    pub fn advertising(capabilities: StoreCapabilities) -> Self {
        Self {
            advertised: Some(capabilities),
            ..Self::default()
        }
    }

    /// A store whose usage-accounting reads fail. See the
    /// field's comment: this is the ST-08 test's failing
    /// accounting store, not a deployment mode.
    pub fn failing_usage_reads(message: &str) -> Self {
        Self {
            usage_read_failure: Some(message.to_string()),
            ..Self::default()
        }
    }

    /// A store whose preference reads fail. See the field's
    /// comment: this is the ST-05 test's failing preference
    /// store, not a deployment mode.
    pub fn failing_preference_reads(message: &str) -> Self {
        Self {
            preference_read_failure: Some(message.to_string()),
            ..Self::default()
        }
    }

    /// A store whose `preference_for` returns an incoherent
    /// row. See the field's comment: this is the ST-05 test's
    /// corrupt preference store, not a deployment mode.
    pub fn corrupt_preference_reads() -> Self {
        Self {
            preference_read_corrupt: true,
            ..Self::default()
        }
    }

    fn preference_read<T>(&self, value: T) -> Result<T, StoreError> {
        match &self.preference_read_failure {
            Some(m) => Err(StoreError::Unavailable(m.clone())),
            None => Ok(value),
        }
    }

    /// sha256 over a canonical serialisation of the entire store.
    /// Tests use it to prove a denied command left the store
    /// byte-identical (ST-01).
    pub fn digest(&self) -> String {
        let snapshot = serde_json::json!({
            "tenants": self.tenants.values().collect::<Vec<_>>(),
            "persons": self.persons.values().collect::<Vec<_>>(),
            "bindings": self.bindings.values().collect::<Vec<_>>(),
            "organizations": self.organizations.values().collect::<Vec<_>>(),
            "memberships": self.memberships.values().collect::<Vec<_>>(),
            "roles": self.roles.values().collect::<Vec<_>>(),
            "grants": self.grants,
            "projects": self.projects.values().collect::<Vec<_>>(),
            "work_orders": self.work_orders.values().collect::<Vec<_>>(),
            "assignments": self.assignments.values().collect::<Vec<_>>(),
            "dependencies": self.dependencies.values().collect::<Vec<_>>(),
            "milestones": self.milestones.values().collect::<Vec<_>>(),
            "places": self.places.values().collect::<Vec<_>>(),
            "events": self.events.values().collect::<Vec<_>>(),
            "schedules": self.schedules.values().collect::<Vec<_>>(),
            "occurrences": self.occurrences.values().collect::<Vec<_>>(),
            "reservations": self.reservations.values().collect::<Vec<_>>(),
            "resources": self.resources.values().collect::<Vec<_>>(),
            "needs": self.needs.values().collect::<Vec<_>>(),
            "offers": self.offers.values().collect::<Vec<_>>(),
            "commitments": self.commitments.values().collect::<Vec<_>>(),
            "observations": self.observations.values().collect::<Vec<_>>(),
            "forms": self.forms.values().collect::<Vec<_>>(),
            "form_revisions": self.form_revisions.values().collect::<Vec<_>>(),
            "submissions": self.submissions.values().collect::<Vec<_>>(),
            "file_references": self.file_references.values().collect::<Vec<_>>(),
            "file_grants": self.file_grants.values().collect::<Vec<_>>(),
            "messages": self.messages.values().collect::<Vec<_>>(),
            "preferences": self.preferences.values().collect::<Vec<_>>(),
            "outbox_entries": self.outbox_entries.values().collect::<Vec<_>>(),
            "documents": self.documents.values().collect::<Vec<_>>(),
            "content_revisions": self.content_revisions.values().collect::<Vec<_>>(),
            "sync_records": self.sync_records.values().collect::<Vec<_>>(),
            "peers": self.peers.values().collect::<Vec<_>>(),
            "peer_revocations": self.peer_revocations,
            "op_records": self.op_records.values().collect::<Vec<_>>(),
            "applied_ops": self.applied_ops.values().collect::<Vec<_>>(),
            "conflicts": self.conflicts.values().collect::<Vec<_>>(),
            "reverdicts": self.reverdicts.values().collect::<Vec<_>>(),
            "budgets": self.budgets.values().collect::<Vec<_>>(),
            "usage": self.usage.values().collect::<Vec<_>>(),
            "relationships": self.relationships.values().collect::<Vec<_>>(),
            "receipts": self.receipts,
        });
        hex::encode(Sha256::digest(
            serde_json::to_string(&snapshot)
                .expect("store snapshot serialises")
                .as_bytes(),
        ))
    }
}

impl TenantStore for MemoryStore {
    fn capabilities(&self) -> StoreCapabilities {
        self.advertised.unwrap_or(StoreCapabilities {
            tenant_fenced: true,
            revision_checked_commits: true,
        })
    }
    fn get_tenant(&self, id: &TenantId) -> Result<Option<Tenant>, StoreError> {
        Ok(self.tenants.get(&id.0).cloned())
    }
    fn commit_tenant(
        &mut self,
        expected: Option<Revision>,
        tenant: Tenant,
    ) -> Result<(), StoreError> {
        check_commit(
            self.tenants.get(&tenant.id.0).map(|t| t.revision),
            expected,
            "tenant",
        )?;
        self.tenants.insert(tenant.id.0.clone(), tenant);
        Ok(())
    }
}

impl PersonStore for MemoryStore {
    fn get_person(&self, tenant: &TenantId, id: &PersonId) -> Result<Option<Person>, StoreError> {
        Ok(self.persons.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_person(&self, id: &PersonId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .persons
            .values()
            .find(|p| p.id == *id)
            .map(|p| p.tenant.clone()))
    }
    fn commit_person(
        &mut self,
        expected: Option<Revision>,
        person: Person,
    ) -> Result<(), StoreError> {
        let k = key(&person.tenant, person.id.as_str());
        check_commit(self.persons.get(&k).map(|p| p.revision), expected, "person")?;
        self.persons.insert(k, person);
        Ok(())
    }
}

impl IdentityBindingStore for MemoryStore {
    fn get_binding(
        &self,
        tenant: &TenantId,
        id: &str,
    ) -> Result<Option<IdentityBinding>, StoreError> {
        Ok(self.bindings.get(&key(tenant, id)).cloned())
    }
    fn commit_binding(
        &mut self,
        expected: Option<Revision>,
        binding: IdentityBinding,
    ) -> Result<(), StoreError> {
        let k = key(&binding.tenant, &binding.id.clone());
        check_commit(
            self.bindings.get(&k).map(|b| b.revision),
            expected,
            "binding",
        )?;
        self.bindings.insert(k, binding);
        Ok(())
    }
    fn bindings_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<IdentityBinding>, StoreError> {
        Ok(self
            .bindings
            .values()
            .filter(|b| b.tenant == *tenant && b.person == *person)
            .cloned()
            .collect())
    }
}

impl OrganizationStore for MemoryStore {
    fn get_organization(
        &self,
        tenant: &TenantId,
        id: &OrganizationId,
    ) -> Result<Option<Organization>, StoreError> {
        Ok(self.organizations.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_organization(&self, id: &OrganizationId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .organizations
            .values()
            .find(|o| o.id == *id)
            .map(|o| o.tenant.clone()))
    }
    fn commit_organization(
        &mut self,
        expected: Option<Revision>,
        org: Organization,
    ) -> Result<(), StoreError> {
        let k = key(&org.tenant, org.id.as_str());
        check_commit(
            self.organizations.get(&k).map(|o| o.revision),
            expected,
            "organization",
        )?;
        self.organizations.insert(k, org);
        Ok(())
    }
}

impl MembershipStore for MemoryStore {
    fn get_membership(
        &self,
        tenant: &TenantId,
        id: &MembershipId,
    ) -> Result<Option<Membership>, StoreError> {
        Ok(self.memberships.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_membership(&self, id: &MembershipId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .memberships
            .values()
            .find(|m| m.id == *id)
            .map(|m| m.tenant.clone()))
    }
    fn memberships_of_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Membership>, StoreError> {
        Ok(self
            .memberships
            .values()
            .filter(|m| m.tenant == *tenant && m.person == *person)
            .cloned()
            .collect())
    }
    fn commit_membership(
        &mut self,
        expected: Option<Revision>,
        membership: Membership,
    ) -> Result<(), StoreError> {
        let k = key(&membership.tenant, membership.id.as_str());
        check_commit(
            self.memberships.get(&k).map(|m| m.revision),
            expected,
            "membership",
        )?;
        self.memberships.insert(k, membership);
        Ok(())
    }
}

impl RoleStore for MemoryStore {
    fn get_role_by_name(&self, tenant: &TenantId, name: &str) -> Result<Option<Role>, StoreError> {
        Ok(self.roles.get(&key(tenant, name)).cloned())
    }
    fn get_role(&self, tenant: &TenantId, id: &RoleId) -> Result<Option<Role>, StoreError> {
        Ok(self
            .roles
            .values()
            .find(|r| r.tenant == *tenant && r.id == *id)
            .cloned())
    }
    fn commit_role(&mut self, expected: Option<Revision>, role: Role) -> Result<(), StoreError> {
        let k = key(&role.tenant, &role.name.clone());
        check_commit(self.roles.get(&k).map(|r| r.revision), expected, "role")?;
        self.roles.insert(k, role);
        Ok(())
    }
}

impl GrantStore for MemoryStore {
    fn grants_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<CapabilityGrant>, StoreError> {
        Ok(self
            .grants
            .iter()
            .filter(|g| g.tenant == *tenant && g.person == *person)
            .cloned()
            .collect())
    }
    fn all_grants(&self) -> Result<Vec<CapabilityGrant>, StoreError> {
        Ok(self.grants.clone())
    }
    fn add_grant(&mut self, grant: CapabilityGrant) -> Result<(), StoreError> {
        self.grants.push(grant);
        Ok(())
    }
}

impl ProjectStore for MemoryStore {
    fn get_project(
        &self,
        tenant: &TenantId,
        id: &ProjectId,
    ) -> Result<Option<Project>, StoreError> {
        Ok(self.projects.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_project(&self, id: &ProjectId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .projects
            .values()
            .find(|p| p.id == *id)
            .map(|p| p.tenant.clone()))
    }
    fn commit_project(
        &mut self,
        expected: Option<Revision>,
        project: Project,
    ) -> Result<(), StoreError> {
        let k = key(&project.tenant, project.id.as_str());
        check_commit(
            self.projects.get(&k).map(|p| p.revision),
            expected,
            "project",
        )?;
        self.projects.insert(k, project);
        Ok(())
    }
}

impl WorkOrderStore for MemoryStore {
    fn get_work_order(
        &self,
        tenant: &TenantId,
        id: &WorkOrderId,
    ) -> Result<Option<WorkOrder>, StoreError> {
        Ok(self.work_orders.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_work_order(&self, id: &WorkOrderId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .work_orders
            .values()
            .find(|w| w.id == *id)
            .map(|w| w.tenant.clone()))
    }
    fn commit_work_order(
        &mut self,
        expected: Option<Revision>,
        work_order: WorkOrder,
    ) -> Result<(), StoreError> {
        let k = key(&work_order.tenant, work_order.id.as_str());
        check_commit(
            self.work_orders.get(&k).map(|w| w.revision),
            expected,
            "work order",
        )?;
        self.work_orders.insert(k, work_order);
        Ok(())
    }
}

impl AssignmentStore for MemoryStore {
    fn get_assignment(
        &self,
        tenant: &TenantId,
        id: &AssignmentId,
    ) -> Result<Option<Assignment>, StoreError> {
        Ok(self.assignments.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_assignment(&self, id: &AssignmentId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .assignments
            .values()
            .find(|a| a.id == *id)
            .map(|a| a.tenant.clone()))
    }
    fn assignments_for_work_order(
        &self,
        tenant: &TenantId,
        work_order: &WorkOrderId,
    ) -> Result<Vec<Assignment>, StoreError> {
        Ok(self
            .assignments
            .values()
            .filter(|a| a.tenant == *tenant && a.work_order == *work_order)
            .cloned()
            .collect())
    }
    fn commit_assignment(
        &mut self,
        expected: Option<Revision>,
        assignment: Assignment,
    ) -> Result<(), StoreError> {
        let k = key(&assignment.tenant, assignment.id.as_str());
        check_commit(
            self.assignments.get(&k).map(|a| a.revision),
            expected,
            "assignment",
        )?;
        self.assignments.insert(k, assignment);
        Ok(())
    }
}

impl DependencyStore for MemoryStore {
    fn get_dependency(
        &self,
        tenant: &TenantId,
        id: &DependencyId,
    ) -> Result<Option<Dependency>, StoreError> {
        Ok(self.dependencies.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_dependency(&self, id: &DependencyId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .dependencies
            .values()
            .find(|d| d.id == *id)
            .map(|d| d.tenant.clone()))
    }
    fn dependencies_in_tenant(&self, tenant: &TenantId) -> Result<Vec<Dependency>, StoreError> {
        Ok(self
            .dependencies
            .values()
            .filter(|d| d.tenant == *tenant)
            .cloned()
            .collect())
    }
    fn commit_dependency(
        &mut self,
        expected: Option<Revision>,
        dependency: Dependency,
    ) -> Result<(), StoreError> {
        let k = key(&dependency.tenant, dependency.id.as_str());
        check_commit(
            self.dependencies.get(&k).map(|d| d.revision),
            expected,
            "dependency",
        )?;
        self.dependencies.insert(k, dependency);
        Ok(())
    }
    fn remove_dependency(
        &mut self,
        tenant: &TenantId,
        id: &DependencyId,
        expected: Revision,
    ) -> Result<(), StoreError> {
        let k = key(tenant, id.as_str());
        let actual = self.dependencies.get(&k).map(|d| d.revision);
        check_commit(actual, Some(expected), "dependency")?;
        self.dependencies.remove(&k);
        Ok(())
    }
}

impl MilestoneStore for MemoryStore {
    fn get_milestone(
        &self,
        tenant: &TenantId,
        id: &MilestoneId,
    ) -> Result<Option<Milestone>, StoreError> {
        Ok(self.milestones.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_milestone(&self, id: &MilestoneId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .milestones
            .values()
            .find(|m| m.id == *id)
            .map(|m| m.tenant.clone()))
    }
    fn commit_milestone(
        &mut self,
        expected: Option<Revision>,
        milestone: Milestone,
    ) -> Result<(), StoreError> {
        let k = key(&milestone.tenant, milestone.id.as_str());
        check_commit(
            self.milestones.get(&k).map(|m| m.revision),
            expected,
            "milestone",
        )?;
        self.milestones.insert(k, milestone);
        Ok(())
    }
}

impl PlaceStore for MemoryStore {
    fn get_place(&self, tenant: &TenantId, id: &PlaceId) -> Result<Option<Place>, StoreError> {
        Ok(self.places.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_place(&self, id: &PlaceId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .places
            .values()
            .find(|p| p.id == *id)
            .map(|p| p.tenant.clone()))
    }
    fn commit_place(&mut self, expected: Option<Revision>, place: Place) -> Result<(), StoreError> {
        let k = key(&place.tenant, place.id.as_str());
        check_commit(self.places.get(&k).map(|p| p.revision), expected, "place")?;
        self.places.insert(k, place);
        Ok(())
    }
}

impl EventStore for MemoryStore {
    fn get_event(&self, tenant: &TenantId, id: &EventId) -> Result<Option<Event>, StoreError> {
        Ok(self.events.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_event(&self, id: &EventId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .events
            .values()
            .find(|e| e.id == *id)
            .map(|e| e.tenant.clone()))
    }
    fn commit_event(&mut self, expected: Option<Revision>, event: Event) -> Result<(), StoreError> {
        let k = key(&event.tenant, event.id.as_str());
        check_commit(self.events.get(&k).map(|e| e.revision), expected, "event")?;
        self.events.insert(k, event);
        Ok(())
    }
}

impl ScheduleStore for MemoryStore {
    fn get_schedule(
        &self,
        tenant: &TenantId,
        id: &ScheduleId,
    ) -> Result<Option<Schedule>, StoreError> {
        Ok(self.schedules.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_schedule(&self, id: &ScheduleId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .schedules
            .values()
            .find(|s| s.id == *id)
            .map(|s| s.tenant.clone()))
    }
    fn commit_schedule(
        &mut self,
        expected: Option<Revision>,
        schedule: Schedule,
    ) -> Result<(), StoreError> {
        let k = key(&schedule.tenant, schedule.id.as_str());
        check_commit(
            self.schedules.get(&k).map(|s| s.revision),
            expected,
            "schedule",
        )?;
        self.schedules.insert(k, schedule);
        Ok(())
    }
}

impl OccurrenceStore for MemoryStore {
    fn get_occurrence(
        &self,
        tenant: &TenantId,
        id: &OccurrenceId,
    ) -> Result<Option<ScheduleOccurrence>, StoreError> {
        Ok(self.occurrences.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_occurrence(&self, id: &OccurrenceId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .occurrences
            .values()
            .find(|o| o.id == *id)
            .map(|o| o.tenant.clone()))
    }
    fn occurrences_for_schedule(
        &self,
        tenant: &TenantId,
        schedule: &ScheduleId,
    ) -> Result<Vec<ScheduleOccurrence>, StoreError> {
        let mut found: Vec<ScheduleOccurrence> = self
            .occurrences
            .values()
            .filter(|o| o.tenant == *tenant && o.schedule == *schedule)
            .cloned()
            .collect();
        found.sort_by_key(|o| o.index);
        Ok(found)
    }
    fn commit_occurrence(
        &mut self,
        expected: Option<Revision>,
        occurrence: ScheduleOccurrence,
    ) -> Result<(), StoreError> {
        let k = key(&occurrence.tenant, occurrence.id.as_str());
        check_commit(
            self.occurrences.get(&k).map(|o| o.revision),
            expected,
            "occurrence",
        )?;
        self.occurrences.insert(k, occurrence);
        Ok(())
    }
}

impl ReservationStore for MemoryStore {
    fn get_reservation(
        &self,
        tenant: &TenantId,
        id: &ReservationId,
    ) -> Result<Option<Reservation>, StoreError> {
        Ok(self.reservations.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_reservation(&self, id: &ReservationId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .reservations
            .values()
            .find(|r| r.id == *id)
            .map(|r| r.tenant.clone()))
    }
    fn reservations_for_occurrence(
        &self,
        tenant: &TenantId,
        occurrence: &OccurrenceId,
    ) -> Result<Vec<Reservation>, StoreError> {
        Ok(self
            .reservations
            .values()
            .filter(|r| r.tenant == *tenant && r.occurrence == *occurrence)
            .cloned()
            .collect())
    }
    fn commit_reservation(
        &mut self,
        expected: Option<Revision>,
        reservation: Reservation,
    ) -> Result<(), StoreError> {
        let k = key(&reservation.tenant, reservation.id.as_str());
        check_commit(
            self.reservations.get(&k).map(|r| r.revision),
            expected,
            "reservation",
        )?;
        self.reservations.insert(k, reservation);
        Ok(())
    }
}

impl ResourceStore for MemoryStore {
    fn get_resource(
        &self,
        tenant: &TenantId,
        id: &ResourceId,
    ) -> Result<Option<Resource>, StoreError> {
        Ok(self.resources.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_resource(&self, id: &ResourceId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .resources
            .values()
            .find(|r| r.id == *id)
            .map(|r| r.tenant.clone()))
    }
    fn commit_resource(
        &mut self,
        expected: Option<Revision>,
        resource: Resource,
    ) -> Result<(), StoreError> {
        let k = key(&resource.tenant, resource.id.as_str());
        check_commit(
            self.resources.get(&k).map(|r| r.revision),
            expected,
            "resource",
        )?;
        self.resources.insert(k, resource);
        Ok(())
    }
}

impl ResourceNeedStore for MemoryStore {
    fn get_need(
        &self,
        tenant: &TenantId,
        id: &ResourceNeedId,
    ) -> Result<Option<ResourceNeed>, StoreError> {
        Ok(self.needs.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_need(&self, id: &ResourceNeedId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .needs
            .values()
            .find(|n| n.id == *id)
            .map(|n| n.tenant.clone()))
    }
    fn needs_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceNeed>, StoreError> {
        Ok(self
            .needs
            .values()
            .filter(|n| n.tenant == *tenant && n.resource == *resource)
            .cloned()
            .collect())
    }
    fn commit_need(
        &mut self,
        expected: Option<Revision>,
        need: ResourceNeed,
    ) -> Result<(), StoreError> {
        let k = key(&need.tenant, need.id.as_str());
        check_commit(self.needs.get(&k).map(|n| n.revision), expected, "need")?;
        self.needs.insert(k, need);
        Ok(())
    }
}

impl ResourceOfferStore for MemoryStore {
    fn get_offer(
        &self,
        tenant: &TenantId,
        id: &ResourceOfferId,
    ) -> Result<Option<ResourceOffer>, StoreError> {
        Ok(self.offers.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_offer(&self, id: &ResourceOfferId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .offers
            .values()
            .find(|o| o.id == *id)
            .map(|o| o.tenant.clone()))
    }
    fn offers_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceOffer>, StoreError> {
        Ok(self
            .offers
            .values()
            .filter(|o| o.tenant == *tenant && o.resource == *resource)
            .cloned()
            .collect())
    }
    fn commit_offer(
        &mut self,
        expected: Option<Revision>,
        offer: ResourceOffer,
    ) -> Result<(), StoreError> {
        let k = key(&offer.tenant, offer.id.as_str());
        check_commit(self.offers.get(&k).map(|o| o.revision), expected, "offer")?;
        self.offers.insert(k, offer);
        Ok(())
    }
}

impl ResourceCommitmentStore for MemoryStore {
    fn get_commitment(
        &self,
        tenant: &TenantId,
        id: &ResourceCommitmentId,
    ) -> Result<Option<ResourceCommitment>, StoreError> {
        Ok(self.commitments.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_commitment(&self, id: &ResourceCommitmentId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .commitments
            .values()
            .find(|c| c.id == *id)
            .map(|c| c.tenant.clone()))
    }
    fn commitments_for_offer(
        &self,
        tenant: &TenantId,
        offer: &ResourceOfferId,
    ) -> Result<Vec<ResourceCommitment>, StoreError> {
        Ok(self
            .commitments
            .values()
            .filter(|c| c.tenant == *tenant && c.offer == *offer)
            .cloned()
            .collect())
    }
    fn commitments_for_need(
        &self,
        tenant: &TenantId,
        need: &ResourceNeedId,
    ) -> Result<Vec<ResourceCommitment>, StoreError> {
        Ok(self
            .commitments
            .values()
            .filter(|c| c.tenant == *tenant && c.need.as_ref() == Some(need))
            .cloned()
            .collect())
    }
    fn commit_commitment(
        &mut self,
        expected: Option<Revision>,
        commitment: ResourceCommitment,
    ) -> Result<(), StoreError> {
        let k = key(&commitment.tenant, commitment.id.as_str());
        check_commit(
            self.commitments.get(&k).map(|c| c.revision),
            expected,
            "commitment",
        )?;
        self.commitments.insert(k, commitment);
        Ok(())
    }
}

impl InventoryObservationStore for MemoryStore {
    fn get_observation(
        &self,
        tenant: &TenantId,
        id: &InventoryObservationId,
    ) -> Result<Option<InventoryObservation>, StoreError> {
        Ok(self.observations.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_observation(
        &self,
        id: &InventoryObservationId,
    ) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .observations
            .values()
            .find(|o| o.id == *id)
            .map(|o| o.tenant.clone()))
    }
    fn observations_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<InventoryObservation>, StoreError> {
        Ok(self
            .observations
            .values()
            .filter(|o| o.tenant == *tenant && o.resource == *resource)
            .cloned()
            .collect())
    }
    fn commit_observation(
        &mut self,
        expected: Option<Revision>,
        observation: InventoryObservation,
    ) -> Result<(), StoreError> {
        let k = key(&observation.tenant, observation.id.as_str());
        check_commit(
            self.observations.get(&k).map(|o| o.revision),
            expected,
            "observation",
        )?;
        self.observations.insert(k, observation);
        Ok(())
    }
}

impl FormDefinitionStore for MemoryStore {
    fn get_form(
        &self,
        tenant: &TenantId,
        id: &FormDefinitionId,
    ) -> Result<Option<FormDefinition>, StoreError> {
        Ok(self.forms.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_form(&self, id: &FormDefinitionId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .forms
            .values()
            .find(|f| f.id == *id)
            .map(|f| f.tenant.clone()))
    }
    fn commit_form(
        &mut self,
        expected: Option<Revision>,
        form: FormDefinition,
    ) -> Result<(), StoreError> {
        let k = key(&form.tenant, form.id.as_str());
        check_commit(self.forms.get(&k).map(|f| f.revision), expected, "form")?;
        self.forms.insert(k, form);
        Ok(())
    }
    fn get_form_revision(
        &self,
        tenant: &TenantId,
        id: &FormRevisionId,
    ) -> Result<Option<FormRevision>, StoreError> {
        Ok(self.form_revisions.get(&key(tenant, id.as_str())).cloned())
    }
    fn revisions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<FormRevision>, StoreError> {
        Ok(self
            .form_revisions
            .values()
            .filter(|r| r.tenant == *tenant && r.form == *form)
            .cloned()
            .collect())
    }
    fn commit_form_revision(
        &mut self,
        expected: Option<Revision>,
        revision: FormRevision,
    ) -> Result<(), StoreError> {
        let k = key(&revision.tenant, revision.id.as_str());
        check_commit(
            self.form_revisions.get(&k).map(|r| r.revision),
            expected,
            "form revision",
        )?;
        self.form_revisions.insert(k, revision);
        Ok(())
    }
}

impl SubmissionStore for MemoryStore {
    fn get_submission(
        &self,
        tenant: &TenantId,
        id: &SubmissionId,
    ) -> Result<Option<Submission>, StoreError> {
        Ok(self.submissions.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_submission(&self, id: &SubmissionId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .submissions
            .values()
            .find(|s| s.id == *id)
            .map(|s| s.tenant.clone()))
    }
    fn submissions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<Submission>, StoreError> {
        Ok(self
            .submissions
            .values()
            .filter(|s| s.tenant == *tenant && s.form == *form)
            .cloned()
            .collect())
    }
    fn commit_submission(
        &mut self,
        expected: Option<Revision>,
        submission: Submission,
    ) -> Result<(), StoreError> {
        let k = key(&submission.tenant, submission.id.as_str());
        check_commit(
            self.submissions.get(&k).map(|s| s.revision),
            expected,
            "submission",
        )?;
        self.submissions.insert(k, submission);
        Ok(())
    }
}

impl FileReferenceStore for MemoryStore {
    fn get_file_reference(
        &self,
        tenant: &TenantId,
        id: &FileReferenceId,
    ) -> Result<Option<FileReference>, StoreError> {
        Ok(self.file_references.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_file_reference(&self, id: &FileReferenceId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .file_references
            .values()
            .find(|f| f.id == *id)
            .map(|f| f.tenant.clone()))
    }
    fn commit_file_reference(
        &mut self,
        expected: Option<Revision>,
        reference: FileReference,
    ) -> Result<(), StoreError> {
        let k = key(&reference.tenant, reference.id.as_str());
        check_commit(
            self.file_references.get(&k).map(|f| f.revision),
            expected,
            "file reference",
        )?;
        self.file_references.insert(k, reference);
        Ok(())
    }
}

impl FileAccessGrantStore for MemoryStore {
    fn get_file_grant(
        &self,
        tenant: &TenantId,
        id: &FileGrantId,
    ) -> Result<Option<FileAccessGrant>, StoreError> {
        Ok(self.file_grants.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_file_grant(&self, id: &FileGrantId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .file_grants
            .values()
            .find(|g| g.id == *id)
            .map(|g| g.tenant.clone()))
    }
    fn grants_for_file(
        &self,
        tenant: &TenantId,
        file: &FileReferenceId,
    ) -> Result<Vec<FileAccessGrant>, StoreError> {
        Ok(self
            .file_grants
            .values()
            .filter(|g| g.tenant == *tenant && g.file == *file)
            .cloned()
            .collect())
    }
    fn commit_file_grant(
        &mut self,
        expected: Option<Revision>,
        grant: FileAccessGrant,
    ) -> Result<(), StoreError> {
        let k = key(&grant.tenant, grant.id.as_str());
        check_commit(
            self.file_grants.get(&k).map(|g| g.revision),
            expected,
            "file grant",
        )?;
        self.file_grants.insert(k, grant);
        Ok(())
    }
}

impl MessageStore for MemoryStore {
    fn get_message(
        &self,
        tenant: &TenantId,
        id: &MessageId,
    ) -> Result<Option<Message>, StoreError> {
        Ok(self.messages.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_message(&self, id: &MessageId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .messages
            .values()
            .find(|m| m.id == *id)
            .map(|m| m.tenant.clone()))
    }
    fn messages_involving(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Message>, StoreError> {
        Ok(self
            .messages
            .values()
            .filter(|m| {
                m.tenant == *tenant && (m.sender == *person || m.recipients.contains(person))
            })
            .cloned()
            .collect())
    }
    fn commit_message(
        &mut self,
        expected: Option<Revision>,
        message: Message,
    ) -> Result<(), StoreError> {
        let k = key(&message.tenant, message.id.as_str());
        check_commit(
            self.messages.get(&k).map(|m| m.revision),
            expected,
            "message",
        )?;
        self.messages.insert(k, message);
        Ok(())
    }
}

impl NotificationPreferenceStore for MemoryStore {
    fn get_preference(
        &self,
        tenant: &TenantId,
        id: &NotificationPreferenceId,
    ) -> Result<Option<NotificationPreference>, StoreError> {
        Ok(self.preferences.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_preference(
        &self,
        id: &NotificationPreferenceId,
    ) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .preferences
            .values()
            .find(|p| p.id == *id)
            .map(|p| p.tenant.clone()))
    }
    fn preference_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
        channel: NotificationChannel,
        category: &str,
    ) -> Result<Option<NotificationPreference>, StoreError> {
        if self.preference_read_corrupt {
            // The wrong row: right tenant, channel, and
            // category — someone else's consent. Whether the
            // kernel mistakes this for the asker's preference
            // is exactly what ST-05's corrupt-record test
            // asks.
            return Ok(Some(NotificationPreference {
                id: NotificationPreferenceId::new("corrupt-row"),
                tenant: tenant.clone(),
                revision: Revision::initial(),
                person: PersonId::new("not-the-asker"),
                channel,
                category: category.to_string(),
                opted_in: true,
                updated_at: 0,
            }));
        }
        self.preference_read(
            self.preferences
                .values()
                .find(|p| {
                    p.tenant == *tenant
                        && p.person == *person
                        && p.channel == channel
                        && p.category == category
                })
                .cloned(),
        )
    }
    fn preferences_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<NotificationPreference>, StoreError> {
        self.preference_read(
            self.preferences
                .values()
                .filter(|p| p.tenant == *tenant && p.person == *person)
                .cloned()
                .collect(),
        )
    }
    fn commit_preference(
        &mut self,
        expected: Option<Revision>,
        preference: NotificationPreference,
    ) -> Result<(), StoreError> {
        let k = key(&preference.tenant, preference.id.as_str());
        check_commit(
            self.preferences.get(&k).map(|p| p.revision),
            expected,
            "notification preference",
        )?;
        self.preferences.insert(k, preference);
        Ok(())
    }
}

impl OutboxStore for MemoryStore {
    fn get_outbox_entry(
        &self,
        tenant: &TenantId,
        id: &OutboxEntryId,
    ) -> Result<Option<OutboxEntry>, StoreError> {
        Ok(self.outbox_entries.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_outbox_entry(&self, id: &OutboxEntryId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .outbox_entries
            .values()
            .find(|e| e.id == *id)
            .map(|e| e.tenant.clone()))
    }
    fn outbox_entries_for_recipient(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<OutboxEntry>, StoreError> {
        Ok(self
            .outbox_entries
            .values()
            .filter(|e| e.tenant == *tenant && e.recipient == *person)
            .cloned()
            .collect())
    }
    fn commit_outbox_entry(
        &mut self,
        expected: Option<Revision>,
        entry: OutboxEntry,
    ) -> Result<(), StoreError> {
        let k = key(&entry.tenant, entry.id.as_str());
        check_commit(
            self.outbox_entries.get(&k).map(|e| e.revision),
            expected,
            "outbox entry",
        )?;
        self.outbox_entries.insert(k, entry);
        Ok(())
    }
}

impl ContentDocumentStore for MemoryStore {
    fn get_document(
        &self,
        tenant: &TenantId,
        id: &ContentDocumentId,
    ) -> Result<Option<ContentDocument>, StoreError> {
        Ok(self.documents.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_document(&self, id: &ContentDocumentId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .documents
            .values()
            .find(|d| d.id == *id)
            .map(|d| d.tenant.clone()))
    }
    fn documents_of_kind(
        &self,
        tenant: &TenantId,
        kind: &str,
    ) -> Result<Vec<ContentDocument>, StoreError> {
        Ok(self
            .documents
            .values()
            .filter(|d| d.tenant == *tenant && d.kind == kind)
            .cloned()
            .collect())
    }
    fn commit_document(
        &mut self,
        expected: Option<Revision>,
        document: ContentDocument,
    ) -> Result<(), StoreError> {
        let k = key(&document.tenant, document.id.as_str());
        check_commit(
            self.documents.get(&k).map(|d| d.revision),
            expected,
            "document",
        )?;
        self.documents.insert(k, document);
        Ok(())
    }
    fn get_content_revision(
        &self,
        tenant: &TenantId,
        id: &ContentRevisionId,
    ) -> Result<Option<ContentRevision>, StoreError> {
        Ok(self
            .content_revisions
            .get(&key(tenant, id.as_str()))
            .cloned())
    }
    fn revisions_for_document(
        &self,
        tenant: &TenantId,
        document: &ContentDocumentId,
    ) -> Result<Vec<ContentRevision>, StoreError> {
        Ok(self
            .content_revisions
            .values()
            .filter(|r| r.tenant == *tenant && r.document == *document)
            .cloned()
            .collect())
    }
    fn commit_content_revision(
        &mut self,
        expected: Option<Revision>,
        revision: ContentRevision,
    ) -> Result<(), StoreError> {
        let k = key(&revision.tenant, revision.id.as_str());
        check_commit(
            self.content_revisions.get(&k).map(|r| r.revision),
            expected,
            "content revision",
        )?;
        self.content_revisions.insert(k, revision);
        Ok(())
    }
}

impl SyncStore for MemoryStore {
    fn get_sync_record(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<SyncRecord>, StoreError> {
        Ok(self
            .sync_records
            .get(&(
                tenant.0.clone(),
                kind.name().to_string(),
                entity_id.to_string(),
            ))
            .cloned())
    }
    fn locate_sync_record(
        &self,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .sync_records
            .values()
            .find(|r| r.entity_kind == kind && r.entity_id == entity_id)
            .map(|r| r.tenant.clone()))
    }
    fn sync_records_in_tenant(&self, tenant: &TenantId) -> Result<Vec<SyncRecord>, StoreError> {
        Ok(self
            .sync_records
            .values()
            .filter(|r| &r.tenant == tenant)
            .cloned()
            .collect())
    }
    fn commit_sync_record(
        &mut self,
        expected: Option<Revision>,
        record: SyncRecord,
    ) -> Result<(), StoreError> {
        let k = (
            record.tenant.0.clone(),
            record.entity_kind.name().to_string(),
            record.entity_id.clone(),
        );
        check_commit(
            self.sync_records.get(&k).map(|r| r.revision),
            expected,
            "sync record",
        )?;
        self.sync_records.insert(k, record);
        Ok(())
    }
}

impl PeerStore for MemoryStore {
    fn get_peer(
        &self,
        tenant: &TenantId,
        node: &NodeId,
    ) -> Result<Option<PeerDeclaration>, StoreError> {
        Ok(self.peers.get(&(tenant.0.clone(), node.0.clone())).cloned())
    }
    fn record_peer(&mut self, peer: PeerDeclaration) -> Result<(), StoreError> {
        let k = (peer.tenant.0.clone(), peer.node.0.clone());
        match self.peers.get(&k) {
            Some(existing) if *existing == peer => Ok(()),
            Some(_) => Err(StoreError::AlreadyExists {
                entity: format!("peer {} for tenant {}", peer.node, peer.tenant),
            }),
            None => {
                self.peers.insert(k, peer);
                Ok(())
            }
        }
    }
    fn peers_in_tenant(&self, tenant: &TenantId) -> Result<Vec<PeerDeclaration>, StoreError> {
        Ok(self
            .peers
            .values()
            .filter(|p| &p.tenant == tenant)
            .cloned()
            .collect())
    }
    fn record_peer_revocation(&mut self, revocation: PeerRevocation) -> Result<(), StoreError> {
        let k = (revocation.tenant.0.clone(), revocation.node.0.clone());
        match self.peers.get(&k) {
            Some(existing) if existing.public_key == revocation.public_key => {
                self.peers.remove(&k);
                self.peer_revocations.push(revocation);
                Ok(())
            }
            _ => Err(StoreError::AlreadyExists {
                entity: format!(
                    "peer revocation for {} in tenant {}: no declaration in force names key {}",
                    revocation.node, revocation.tenant, revocation.public_key
                ),
            }),
        }
    }
    fn get_peer_revocation(
        &self,
        tenant: &TenantId,
        node: &NodeId,
    ) -> Result<Option<PeerRevocation>, StoreError> {
        Ok(self
            .peer_revocations
            .iter()
            .rev()
            .find(|r| &r.tenant == tenant && &r.node == node)
            .cloned())
    }
    fn peer_revocations_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<PeerRevocation>, StoreError> {
        Ok(self
            .peer_revocations
            .iter()
            .filter(|r| &r.tenant == tenant)
            .cloned()
            .collect())
    }
}

impl OpLogStore for MemoryStore {
    fn record_op(&mut self, op: OpRecord) -> Result<(), StoreError> {
        let k = (op.tenant.0.clone(), op.receipt_seq);
        if self.op_records.contains_key(&k) {
            return Err(StoreError::AlreadyExists {
                entity: format!("op record {}#{}", op.tenant, op.receipt_seq),
            });
        }
        self.op_records.insert(k, op);
        Ok(())
    }
    fn ops_after(&self, tenant: &TenantId, after_seq: u64) -> Result<Vec<OpRecord>, StoreError> {
        Ok(self
            .op_records
            .values()
            .filter(|o| &o.tenant == tenant && o.receipt_seq > after_seq)
            .cloned()
            .collect())
    }
    fn get_applied(&self, op_id: &str) -> Result<Option<AppliedOpRecord>, StoreError> {
        Ok(self.applied_ops.get(op_id).cloned())
    }
    fn record_applied(&mut self, record: AppliedOpRecord) -> Result<(), StoreError> {
        if self.applied_ops.contains_key(&record.op_id) {
            return Err(StoreError::AlreadyExists {
                entity: format!("applied op {}", record.op_id),
            });
        }
        self.applied_ops.insert(record.op_id.clone(), record);
        Ok(())
    }
}

impl ConflictStore for MemoryStore {
    fn get_conflict(
        &self,
        tenant: &TenantId,
        id: &ConflictId,
    ) -> Result<Option<ConflictRecord>, StoreError> {
        Ok(self.conflicts.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_conflict(&self, id: &ConflictId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .conflicts
            .values()
            .find(|c| &c.id == id)
            .map(|c| c.tenant.clone()))
    }
    fn conflicts_in_tenant(&self, tenant: &TenantId) -> Result<Vec<ConflictRecord>, StoreError> {
        Ok(self
            .conflicts
            .values()
            .filter(|c| &c.tenant == tenant)
            .cloned()
            .collect())
    }
    fn commit_conflict(
        &mut self,
        expected: Option<Revision>,
        record: ConflictRecord,
    ) -> Result<(), StoreError> {
        let k = key(&record.tenant, record.id.as_str());
        check_commit(
            self.conflicts.get(&k).map(|c| c.revision),
            expected,
            "conflict",
        )?;
        self.conflicts.insert(k, record);
        Ok(())
    }
}

impl ReVerdictStore for MemoryStore {
    fn get_reverdict(&self, subject_op_id: &str) -> Result<Option<ReVerdictRecord>, StoreError> {
        Ok(self.reverdicts.get(subject_op_id).cloned())
    }
    fn reverdicts_in_tenant(&self, tenant: &TenantId) -> Result<Vec<ReVerdictRecord>, StoreError> {
        Ok(self
            .reverdicts
            .values()
            .filter(|r| &r.tenant == tenant)
            .cloned()
            .collect())
    }
    fn commit_reverdict(
        &mut self,
        expected: Option<Revision>,
        record: ReVerdictRecord,
    ) -> Result<(), StoreError> {
        check_commit(
            self.reverdicts
                .get(&record.subject_op_id)
                .map(|r| r.revision),
            expected,
            "re-verdict",
        )?;
        self.reverdicts.insert(record.subject_op_id.clone(), record);
        Ok(())
    }
}

impl UsageStore for MemoryStore {
    fn get_budget(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<civic_core::UsageBudget>, StoreError> {
        Ok(self.budgets.get(&key(tenant, principal.as_str())).cloned())
    }
    fn commit_budget(
        &mut self,
        expected: Option<Revision>,
        budget: civic_core::UsageBudget,
    ) -> Result<(), StoreError> {
        let k = key(&budget.tenant, budget.principal.as_str());
        check_commit(
            self.budgets.get(&k).map(|b| b.revision),
            expected,
            "usage budget",
        )?;
        self.budgets.insert(k, budget);
        Ok(())
    }
    fn get_usage(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<civic_core::UsageRecord>, StoreError> {
        // The ST-08 fault surface: when the injection is set,
        // the accounting read fails — the exact presentation
        // of the source's missing `assistant_usage` table.
        if let Some(m) = &self.usage_read_failure {
            return Err(StoreError::Unavailable(m.clone()));
        }
        Ok(self.usage.get(&key(tenant, principal.as_str())).cloned())
    }
    fn commit_usage(
        &mut self,
        expected: Option<Revision>,
        record: civic_core::UsageRecord,
    ) -> Result<(), StoreError> {
        let k = key(&record.tenant, record.principal.as_str());
        check_commit(
            self.usage.get(&k).map(|u| u.revision),
            expected,
            "usage record",
        )?;
        self.usage.insert(k, record);
        Ok(())
    }
}

impl ReceiptStore for MemoryStore {
    fn receipts(&self) -> Result<Vec<Receipt>, StoreError> {
        Ok(self.receipts.clone())
    }
    fn receipts_page(
        &self,
        tenant: &TenantId,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ReceiptPage, StoreError> {
        // The bounded read the trait promises: the scan
        // walks chain positions and tenant ids and clones
        // only the receipts that land in the page — never
        // the chain, never the whole stream. The stream's
        // head (count + last position + last content id) is
        // counted over the whole stream in the same pass,
        // so the page and its head describe one moment.
        let mut receipts = Vec::new();
        let mut count = 0u64;
        let mut last: Option<&Receipt> = None;
        for r in &self.receipts {
            if &r.tenant != tenant {
                continue;
            }
            count += 1;
            last = Some(r);
            if receipts.len() < limit && after_seq.is_none_or(|a| r.seq > a) {
                receipts.push(r.clone());
            }
        }
        Ok(ReceiptPage {
            receipts,
            head: ExportHead {
                count,
                seq: last.map(|r| r.seq),
                head: last.map(|r| r.id.clone()),
            },
        })
    }
    fn append_receipt(&mut self, receipt: Receipt) -> Result<(), StoreError> {
        self.receipts.push(receipt);
        Ok(())
    }
}

impl RelationshipStore for MemoryStore {
    fn get_relationship(
        &self,
        tenant: &TenantId,
        id: &RelationshipId,
    ) -> Result<Option<RelationshipDeclaration>, StoreError> {
        Ok(self.relationships.get(&key(tenant, id.as_str())).cloned())
    }
    fn locate_relationship(&self, id: &RelationshipId) -> Result<Option<TenantId>, StoreError> {
        Ok(self
            .relationships
            .values()
            .find(|d| d.id == *id)
            .map(|d| d.tenant.clone()))
    }
    fn relationships_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<RelationshipDeclaration>, StoreError> {
        Ok(self
            .relationships
            .values()
            .filter(|d| d.tenant == *tenant)
            .cloned()
            .collect())
    }
    fn commit_relationship(
        &mut self,
        expected: Option<Revision>,
        declaration: RelationshipDeclaration,
    ) -> Result<(), StoreError> {
        let k = key(&declaration.tenant, declaration.id.as_str());
        check_commit(
            self.relationships.get(&k).map(|d| d.revision),
            expected,
            "relationship",
        )?;
        self.relationships.insert(k, declaration);
        Ok(())
    }
}

impl Repository for MemoryStore {}

/// Append-log adapter: a `MemoryStore` whose every committed
/// mutation is also written as one JSON line to a log file.
/// Opening an existing log replays it into memory — all of it,
/// or not at all: a line that cannot be replayed fails the
/// open with `StoreError::CorruptLog` naming the line, so a
/// torn final write from a crash mid-append is surfaced, never
/// silently dropped (Phase 9). This adapter is the local
/// deployment's durable source of truth (§27, §31-C).
pub struct AppendLogStore {
    inner: MemoryStore,
    writer: BufWriter<std::fs::File>,
    #[allow(dead_code)]
    path: PathBuf,
}

impl AppendLogStore {
    pub fn open(path: PathBuf) -> Result<Self, StoreError> {
        let mut inner = MemoryStore::new();
        if path.exists() {
            let file = std::fs::File::open(&path)
                .map_err(|e| StoreError::Unavailable(format!("open log: {e}")))?;
            // Replay is all-or-nothing, and every failure names
            // its line (1-based, blank lines counted — the
            // number a human gets is the number in their
            // editor). A line that cannot be replayed is
            // corruption, whatever its cause: a torn final
            // line from a crash mid-append lands here as a
            // parse failure on the last line, and it is
            // REPORTED — never silently truncated, skipped, or
            // repaired in place. The store does not open over
            // a log it cannot fully account for (Phase 9).
            for (n, line) in BufReader::new(file).lines().enumerate() {
                let line = line.map_err(|e| StoreError::Unavailable(format!("read log: {e}")))?;
                if line.trim().is_empty() {
                    continue;
                }
                replay_line(&mut inner, &line).map_err(|e| StoreError::CorruptLog {
                    line: n + 1,
                    detail: format!("{e:?}"),
                })?;
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| StoreError::Unavailable(format!("open log for append: {e}")))?;
        Ok(Self {
            inner,
            writer: BufWriter::new(file),
            path,
        })
    }

    pub fn digest(&self) -> String {
        self.inner.digest()
    }

    fn log(&mut self, op: &str, entity: serde_json::Value) -> Result<(), StoreError> {
        let line = serde_json::json!({ "op": op, "entity": entity });
        writeln!(
            self.writer,
            "{}",
            serde_json::to_string(&line).expect("log line")
        )
        .and_then(|_| self.writer.flush())
        .map_err(|e| StoreError::Unavailable(format!("write log: {e}")))
    }
}

fn expected_for(revision: Revision) -> Option<Revision> {
    if revision.0 <= 1 {
        None
    } else {
        Some(Revision(revision.0 - 1))
    }
}

fn entity_from<T: serde::de::DeserializeOwned>(e: &serde_json::Value) -> Result<T, StoreError> {
    serde_json::from_value(e.clone())
        .map_err(|x| StoreError::Unavailable(format!("log entity: {x}")))
}

fn replay_line(inner: &mut MemoryStore, line: &str) -> Result<(), StoreError> {
    let v: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| StoreError::Unavailable(format!("log parse: {e}")))?;
    let op = v["op"].as_str().unwrap_or("");
    let entity = &v["entity"];
    match op {
        "put_tenant" => {
            let t: Tenant = entity_from(entity)?;
            inner.commit_tenant(expected_for(t.revision), t)
        }
        "put_person" => {
            let p: Person = entity_from(entity)?;
            inner.commit_person(expected_for(p.revision), p)
        }
        "put_binding" => {
            let b: IdentityBinding = entity_from(entity)?;
            inner.commit_binding(expected_for(b.revision), b)
        }
        "put_organization" => {
            let o: Organization = entity_from(entity)?;
            inner.commit_organization(expected_for(o.revision), o)
        }
        "put_membership" => {
            let m: Membership = entity_from(entity)?;
            inner.commit_membership(expected_for(m.revision), m)
        }
        "put_role" => {
            let r: Role = entity_from(entity)?;
            inner.commit_role(expected_for(r.revision), r)
        }
        "add_grant" => {
            let g: CapabilityGrant = entity_from(entity)?;
            inner.add_grant(g)
        }
        "put_project" => {
            let p: Project = entity_from(entity)?;
            inner.commit_project(expected_for(p.revision), p)
        }
        "put_work_order" => {
            let w: WorkOrder = entity_from(entity)?;
            inner.commit_work_order(expected_for(w.revision), w)
        }
        "put_assignment" => {
            let a: Assignment = entity_from(entity)?;
            inner.commit_assignment(expected_for(a.revision), a)
        }
        "put_dependency" => {
            let d: Dependency = entity_from(entity)?;
            inner.commit_dependency(expected_for(d.revision), d)
        }
        "remove_dependency" => {
            let tenant = TenantId::new(
                entity["tenant"]
                    .as_str()
                    .ok_or_else(|| StoreError::Unavailable("removal lacks tenant".into()))?,
            );
            let id = DependencyId::new(
                entity["id"]
                    .as_str()
                    .ok_or_else(|| StoreError::Unavailable("removal lacks id".into()))?,
            );
            let revision = entity["revision"]
                .as_u64()
                .ok_or_else(|| StoreError::Unavailable("removal lacks revision".into()))?;
            inner.remove_dependency(&tenant, &id, Revision(revision))
        }
        "put_milestone" => {
            let m: Milestone = entity_from(entity)?;
            inner.commit_milestone(expected_for(m.revision), m)
        }
        "put_place" => {
            let p: Place = entity_from(entity)?;
            inner.commit_place(expected_for(p.revision), p)
        }
        "put_event" => {
            let e: Event = entity_from(entity)?;
            inner.commit_event(expected_for(e.revision), e)
        }
        "put_schedule" => {
            let s: Schedule = entity_from(entity)?;
            inner.commit_schedule(expected_for(s.revision), s)
        }
        "put_occurrence" => {
            let o: ScheduleOccurrence = entity_from(entity)?;
            inner.commit_occurrence(expected_for(o.revision), o)
        }
        "put_reservation" => {
            let r: Reservation = entity_from(entity)?;
            inner.commit_reservation(expected_for(r.revision), r)
        }
        "put_resource" => {
            let r: Resource = entity_from(entity)?;
            inner.commit_resource(expected_for(r.revision), r)
        }
        "put_need" => {
            let n: ResourceNeed = entity_from(entity)?;
            inner.commit_need(expected_for(n.revision), n)
        }
        "put_offer" => {
            let o: ResourceOffer = entity_from(entity)?;
            inner.commit_offer(expected_for(o.revision), o)
        }
        "put_commitment" => {
            let c: ResourceCommitment = entity_from(entity)?;
            inner.commit_commitment(expected_for(c.revision), c)
        }
        "put_observation" => {
            let o: InventoryObservation = entity_from(entity)?;
            inner.commit_observation(expected_for(o.revision), o)
        }
        "put_form" => {
            let f: FormDefinition = entity_from(entity)?;
            inner.commit_form(expected_for(f.revision), f)
        }
        "put_form_revision" => {
            let r: FormRevision = entity_from(entity)?;
            inner.commit_form_revision(expected_for(r.revision), r)
        }
        "put_submission" => {
            let s: Submission = entity_from(entity)?;
            inner.commit_submission(expected_for(s.revision), s)
        }
        "put_file_reference" => {
            let f: FileReference = entity_from(entity)?;
            inner.commit_file_reference(expected_for(f.revision), f)
        }
        "put_file_grant" => {
            let g: FileAccessGrant = entity_from(entity)?;
            inner.commit_file_grant(expected_for(g.revision), g)
        }
        "put_message" => {
            let m: Message = entity_from(entity)?;
            inner.commit_message(expected_for(m.revision), m)
        }
        "put_notification_preference" => {
            let p: NotificationPreference = entity_from(entity)?;
            inner.commit_preference(expected_for(p.revision), p)
        }
        "put_outbox_entry" => {
            let e: OutboxEntry = entity_from(entity)?;
            inner.commit_outbox_entry(expected_for(e.revision), e)
        }
        "put_document" => {
            let d: ContentDocument = entity_from(entity)?;
            inner.commit_document(expected_for(d.revision), d)
        }
        "put_content_revision" => {
            let r: ContentRevision = entity_from(entity)?;
            inner.commit_content_revision(expected_for(r.revision), r)
        }
        "put_sync_record" => {
            let r: SyncRecord = entity_from(entity)?;
            inner.commit_sync_record(expected_for(r.revision), r)
        }
        "put_peer" => {
            let p: PeerDeclaration = entity_from(entity)?;
            inner.record_peer(p)
        }
        "revoke_peer" => {
            let r: PeerRevocation = entity_from(entity)?;
            inner.record_peer_revocation(r)
        }
        "put_op" => {
            let o: OpRecord = entity_from(entity)?;
            inner.record_op(o)
        }
        "put_applied" => {
            let a: AppliedOpRecord = entity_from(entity)?;
            inner.record_applied(a)
        }
        "put_conflict" => {
            let c: ConflictRecord = entity_from(entity)?;
            inner.commit_conflict(expected_for(c.revision), c)
        }
        "put_reverdict" => {
            let r: ReVerdictRecord = entity_from(entity)?;
            inner.commit_reverdict(expected_for(r.revision), r)
        }
        "put_budget" => {
            let b: civic_core::UsageBudget = entity_from(entity)?;
            inner.commit_budget(expected_for(b.revision), b)
        }
        "put_usage" => {
            let u: civic_core::UsageRecord = entity_from(entity)?;
            inner.commit_usage(expected_for(u.revision), u)
        }
        "put_relationship" => {
            let d: RelationshipDeclaration = entity_from(entity)?;
            inner.commit_relationship(expected_for(d.revision), d)
        }
        "append_receipt" => {
            let r: Receipt = entity_from(entity)?;
            inner.append_receipt(r)
        }
        other => Err(StoreError::Unavailable(format!("unknown log op {other}"))),
    }
}

macro_rules! delegate {
    ($this:expr, $op:expr, $entity:expr, $call:expr) => {{
        let result = $call;
        if result.is_ok() {
            $this.log($op, serde_json::to_value(&$entity).expect("entity"))?;
        }
        result
    }};
}

impl TenantStore for AppendLogStore {
    fn capabilities(&self) -> StoreCapabilities {
        self.inner.capabilities()
    }
    fn get_tenant(&self, id: &TenantId) -> Result<Option<Tenant>, StoreError> {
        self.inner.get_tenant(id)
    }
    fn commit_tenant(
        &mut self,
        expected: Option<Revision>,
        tenant: Tenant,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_tenant",
            tenant,
            self.inner.commit_tenant(expected, tenant.clone())
        )
    }
}

impl PersonStore for AppendLogStore {
    fn get_person(&self, tenant: &TenantId, id: &PersonId) -> Result<Option<Person>, StoreError> {
        self.inner.get_person(tenant, id)
    }
    fn locate_person(&self, id: &PersonId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_person(id)
    }
    fn commit_person(
        &mut self,
        expected: Option<Revision>,
        person: Person,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_person",
            person,
            self.inner.commit_person(expected, person.clone())
        )
    }
}

impl IdentityBindingStore for AppendLogStore {
    fn get_binding(
        &self,
        tenant: &TenantId,
        id: &str,
    ) -> Result<Option<IdentityBinding>, StoreError> {
        self.inner.get_binding(tenant, id)
    }
    fn commit_binding(
        &mut self,
        expected: Option<Revision>,
        binding: IdentityBinding,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_binding",
            binding,
            self.inner.commit_binding(expected, binding.clone())
        )
    }
    fn bindings_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<IdentityBinding>, StoreError> {
        self.inner.bindings_for_person(tenant, person)
    }
}

impl OrganizationStore for AppendLogStore {
    fn get_organization(
        &self,
        tenant: &TenantId,
        id: &OrganizationId,
    ) -> Result<Option<Organization>, StoreError> {
        self.inner.get_organization(tenant, id)
    }
    fn locate_organization(&self, id: &OrganizationId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_organization(id)
    }
    fn commit_organization(
        &mut self,
        expected: Option<Revision>,
        org: Organization,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_organization",
            org,
            self.inner.commit_organization(expected, org.clone())
        )
    }
}

impl MembershipStore for AppendLogStore {
    fn get_membership(
        &self,
        tenant: &TenantId,
        id: &MembershipId,
    ) -> Result<Option<Membership>, StoreError> {
        self.inner.get_membership(tenant, id)
    }
    fn locate_membership(&self, id: &MembershipId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_membership(id)
    }
    fn memberships_of_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Membership>, StoreError> {
        self.inner.memberships_of_person(tenant, person)
    }
    fn commit_membership(
        &mut self,
        expected: Option<Revision>,
        membership: Membership,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_membership",
            membership,
            self.inner.commit_membership(expected, membership.clone())
        )
    }
}

impl RoleStore for AppendLogStore {
    fn get_role_by_name(&self, tenant: &TenantId, name: &str) -> Result<Option<Role>, StoreError> {
        self.inner.get_role_by_name(tenant, name)
    }
    fn get_role(&self, tenant: &TenantId, id: &RoleId) -> Result<Option<Role>, StoreError> {
        self.inner.get_role(tenant, id)
    }
    fn commit_role(&mut self, expected: Option<Revision>, role: Role) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_role",
            role,
            self.inner.commit_role(expected, role.clone())
        )
    }
}

impl GrantStore for AppendLogStore {
    fn grants_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<CapabilityGrant>, StoreError> {
        self.inner.grants_for(tenant, person)
    }
    fn all_grants(&self) -> Result<Vec<CapabilityGrant>, StoreError> {
        self.inner.all_grants()
    }
    fn add_grant(&mut self, grant: CapabilityGrant) -> Result<(), StoreError> {
        delegate!(
            self,
            "add_grant",
            grant,
            self.inner.add_grant(grant.clone())
        )
    }
}

impl ProjectStore for AppendLogStore {
    fn get_project(
        &self,
        tenant: &TenantId,
        id: &ProjectId,
    ) -> Result<Option<Project>, StoreError> {
        self.inner.get_project(tenant, id)
    }
    fn locate_project(&self, id: &ProjectId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_project(id)
    }
    fn commit_project(
        &mut self,
        expected: Option<Revision>,
        project: Project,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_project",
            project,
            self.inner.commit_project(expected, project.clone())
        )
    }
}

impl WorkOrderStore for AppendLogStore {
    fn get_work_order(
        &self,
        tenant: &TenantId,
        id: &WorkOrderId,
    ) -> Result<Option<WorkOrder>, StoreError> {
        self.inner.get_work_order(tenant, id)
    }
    fn locate_work_order(&self, id: &WorkOrderId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_work_order(id)
    }
    fn commit_work_order(
        &mut self,
        expected: Option<Revision>,
        work_order: WorkOrder,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_work_order",
            work_order,
            self.inner.commit_work_order(expected, work_order.clone())
        )
    }
}

impl AssignmentStore for AppendLogStore {
    fn get_assignment(
        &self,
        tenant: &TenantId,
        id: &AssignmentId,
    ) -> Result<Option<Assignment>, StoreError> {
        self.inner.get_assignment(tenant, id)
    }
    fn locate_assignment(&self, id: &AssignmentId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_assignment(id)
    }
    fn assignments_for_work_order(
        &self,
        tenant: &TenantId,
        work_order: &WorkOrderId,
    ) -> Result<Vec<Assignment>, StoreError> {
        self.inner.assignments_for_work_order(tenant, work_order)
    }
    fn commit_assignment(
        &mut self,
        expected: Option<Revision>,
        assignment: Assignment,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_assignment",
            assignment,
            self.inner.commit_assignment(expected, assignment.clone())
        )
    }
}

impl DependencyStore for AppendLogStore {
    fn get_dependency(
        &self,
        tenant: &TenantId,
        id: &DependencyId,
    ) -> Result<Option<Dependency>, StoreError> {
        self.inner.get_dependency(tenant, id)
    }
    fn locate_dependency(&self, id: &DependencyId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_dependency(id)
    }
    fn dependencies_in_tenant(&self, tenant: &TenantId) -> Result<Vec<Dependency>, StoreError> {
        self.inner.dependencies_in_tenant(tenant)
    }
    fn commit_dependency(
        &mut self,
        expected: Option<Revision>,
        dependency: Dependency,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_dependency",
            dependency,
            self.inner.commit_dependency(expected, dependency.clone())
        )
    }
    fn remove_dependency(
        &mut self,
        tenant: &TenantId,
        id: &DependencyId,
        expected: Revision,
    ) -> Result<(), StoreError> {
        let result = self.inner.remove_dependency(tenant, id, expected);
        if result.is_ok() {
            self.log(
                "remove_dependency",
                serde_json::json!({
                    "tenant": tenant.as_str(),
                    "id": id.as_str(),
                    "revision": expected.0,
                }),
            )?;
        }
        result
    }
}

impl MilestoneStore for AppendLogStore {
    fn get_milestone(
        &self,
        tenant: &TenantId,
        id: &MilestoneId,
    ) -> Result<Option<Milestone>, StoreError> {
        self.inner.get_milestone(tenant, id)
    }
    fn locate_milestone(&self, id: &MilestoneId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_milestone(id)
    }
    fn commit_milestone(
        &mut self,
        expected: Option<Revision>,
        milestone: Milestone,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_milestone",
            milestone,
            self.inner.commit_milestone(expected, milestone.clone())
        )
    }
}

impl PlaceStore for AppendLogStore {
    fn get_place(&self, tenant: &TenantId, id: &PlaceId) -> Result<Option<Place>, StoreError> {
        self.inner.get_place(tenant, id)
    }
    fn locate_place(&self, id: &PlaceId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_place(id)
    }
    fn commit_place(&mut self, expected: Option<Revision>, place: Place) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_place",
            place,
            self.inner.commit_place(expected, place.clone())
        )
    }
}

impl EventStore for AppendLogStore {
    fn get_event(&self, tenant: &TenantId, id: &EventId) -> Result<Option<Event>, StoreError> {
        self.inner.get_event(tenant, id)
    }
    fn locate_event(&self, id: &EventId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_event(id)
    }
    fn commit_event(&mut self, expected: Option<Revision>, event: Event) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_event",
            event,
            self.inner.commit_event(expected, event.clone())
        )
    }
}

impl ScheduleStore for AppendLogStore {
    fn get_schedule(
        &self,
        tenant: &TenantId,
        id: &ScheduleId,
    ) -> Result<Option<Schedule>, StoreError> {
        self.inner.get_schedule(tenant, id)
    }
    fn locate_schedule(&self, id: &ScheduleId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_schedule(id)
    }
    fn commit_schedule(
        &mut self,
        expected: Option<Revision>,
        schedule: Schedule,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_schedule",
            schedule,
            self.inner.commit_schedule(expected, schedule.clone())
        )
    }
}

impl OccurrenceStore for AppendLogStore {
    fn get_occurrence(
        &self,
        tenant: &TenantId,
        id: &OccurrenceId,
    ) -> Result<Option<ScheduleOccurrence>, StoreError> {
        self.inner.get_occurrence(tenant, id)
    }
    fn locate_occurrence(&self, id: &OccurrenceId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_occurrence(id)
    }
    fn occurrences_for_schedule(
        &self,
        tenant: &TenantId,
        schedule: &ScheduleId,
    ) -> Result<Vec<ScheduleOccurrence>, StoreError> {
        self.inner.occurrences_for_schedule(tenant, schedule)
    }
    fn commit_occurrence(
        &mut self,
        expected: Option<Revision>,
        occurrence: ScheduleOccurrence,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_occurrence",
            occurrence,
            self.inner.commit_occurrence(expected, occurrence.clone())
        )
    }
}

impl ReservationStore for AppendLogStore {
    fn get_reservation(
        &self,
        tenant: &TenantId,
        id: &ReservationId,
    ) -> Result<Option<Reservation>, StoreError> {
        self.inner.get_reservation(tenant, id)
    }
    fn locate_reservation(&self, id: &ReservationId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_reservation(id)
    }
    fn reservations_for_occurrence(
        &self,
        tenant: &TenantId,
        occurrence: &OccurrenceId,
    ) -> Result<Vec<Reservation>, StoreError> {
        self.inner.reservations_for_occurrence(tenant, occurrence)
    }
    fn commit_reservation(
        &mut self,
        expected: Option<Revision>,
        reservation: Reservation,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_reservation",
            reservation,
            self.inner.commit_reservation(expected, reservation.clone())
        )
    }
}

impl ResourceStore for AppendLogStore {
    fn get_resource(
        &self,
        tenant: &TenantId,
        id: &ResourceId,
    ) -> Result<Option<Resource>, StoreError> {
        self.inner.get_resource(tenant, id)
    }
    fn locate_resource(&self, id: &ResourceId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_resource(id)
    }
    fn commit_resource(
        &mut self,
        expected: Option<Revision>,
        resource: Resource,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_resource",
            resource,
            self.inner.commit_resource(expected, resource.clone())
        )
    }
}

impl ResourceNeedStore for AppendLogStore {
    fn get_need(
        &self,
        tenant: &TenantId,
        id: &ResourceNeedId,
    ) -> Result<Option<ResourceNeed>, StoreError> {
        self.inner.get_need(tenant, id)
    }
    fn locate_need(&self, id: &ResourceNeedId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_need(id)
    }
    fn needs_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceNeed>, StoreError> {
        self.inner.needs_for_resource(tenant, resource)
    }
    fn commit_need(
        &mut self,
        expected: Option<Revision>,
        need: ResourceNeed,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_need",
            need,
            self.inner.commit_need(expected, need.clone())
        )
    }
}

impl ResourceOfferStore for AppendLogStore {
    fn get_offer(
        &self,
        tenant: &TenantId,
        id: &ResourceOfferId,
    ) -> Result<Option<ResourceOffer>, StoreError> {
        self.inner.get_offer(tenant, id)
    }
    fn locate_offer(&self, id: &ResourceOfferId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_offer(id)
    }
    fn offers_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<ResourceOffer>, StoreError> {
        self.inner.offers_for_resource(tenant, resource)
    }
    fn commit_offer(
        &mut self,
        expected: Option<Revision>,
        offer: ResourceOffer,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_offer",
            offer,
            self.inner.commit_offer(expected, offer.clone())
        )
    }
}

impl ResourceCommitmentStore for AppendLogStore {
    fn get_commitment(
        &self,
        tenant: &TenantId,
        id: &ResourceCommitmentId,
    ) -> Result<Option<ResourceCommitment>, StoreError> {
        self.inner.get_commitment(tenant, id)
    }
    fn locate_commitment(&self, id: &ResourceCommitmentId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_commitment(id)
    }
    fn commitments_for_offer(
        &self,
        tenant: &TenantId,
        offer: &ResourceOfferId,
    ) -> Result<Vec<ResourceCommitment>, StoreError> {
        self.inner.commitments_for_offer(tenant, offer)
    }
    fn commitments_for_need(
        &self,
        tenant: &TenantId,
        need: &ResourceNeedId,
    ) -> Result<Vec<ResourceCommitment>, StoreError> {
        self.inner.commitments_for_need(tenant, need)
    }
    fn commit_commitment(
        &mut self,
        expected: Option<Revision>,
        commitment: ResourceCommitment,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_commitment",
            commitment,
            self.inner.commit_commitment(expected, commitment.clone())
        )
    }
}

impl InventoryObservationStore for AppendLogStore {
    fn get_observation(
        &self,
        tenant: &TenantId,
        id: &InventoryObservationId,
    ) -> Result<Option<InventoryObservation>, StoreError> {
        self.inner.get_observation(tenant, id)
    }
    fn locate_observation(
        &self,
        id: &InventoryObservationId,
    ) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_observation(id)
    }
    fn observations_for_resource(
        &self,
        tenant: &TenantId,
        resource: &ResourceId,
    ) -> Result<Vec<InventoryObservation>, StoreError> {
        self.inner.observations_for_resource(tenant, resource)
    }
    fn commit_observation(
        &mut self,
        expected: Option<Revision>,
        observation: InventoryObservation,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_observation",
            observation,
            self.inner.commit_observation(expected, observation.clone())
        )
    }
}

impl FormDefinitionStore for AppendLogStore {
    fn get_form(
        &self,
        tenant: &TenantId,
        id: &FormDefinitionId,
    ) -> Result<Option<FormDefinition>, StoreError> {
        self.inner.get_form(tenant, id)
    }
    fn locate_form(&self, id: &FormDefinitionId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_form(id)
    }
    fn commit_form(
        &mut self,
        expected: Option<Revision>,
        form: FormDefinition,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_form",
            form,
            self.inner.commit_form(expected, form.clone())
        )
    }
    fn get_form_revision(
        &self,
        tenant: &TenantId,
        id: &FormRevisionId,
    ) -> Result<Option<FormRevision>, StoreError> {
        self.inner.get_form_revision(tenant, id)
    }
    fn revisions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<FormRevision>, StoreError> {
        self.inner.revisions_for_form(tenant, form)
    }
    fn commit_form_revision(
        &mut self,
        expected: Option<Revision>,
        revision: FormRevision,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_form_revision",
            revision,
            self.inner.commit_form_revision(expected, revision.clone())
        )
    }
}

impl SubmissionStore for AppendLogStore {
    fn get_submission(
        &self,
        tenant: &TenantId,
        id: &SubmissionId,
    ) -> Result<Option<Submission>, StoreError> {
        self.inner.get_submission(tenant, id)
    }
    fn locate_submission(&self, id: &SubmissionId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_submission(id)
    }
    fn submissions_for_form(
        &self,
        tenant: &TenantId,
        form: &FormDefinitionId,
    ) -> Result<Vec<Submission>, StoreError> {
        self.inner.submissions_for_form(tenant, form)
    }
    fn commit_submission(
        &mut self,
        expected: Option<Revision>,
        submission: Submission,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_submission",
            submission,
            self.inner.commit_submission(expected, submission.clone())
        )
    }
}

impl FileReferenceStore for AppendLogStore {
    fn get_file_reference(
        &self,
        tenant: &TenantId,
        id: &FileReferenceId,
    ) -> Result<Option<FileReference>, StoreError> {
        self.inner.get_file_reference(tenant, id)
    }
    fn locate_file_reference(&self, id: &FileReferenceId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_file_reference(id)
    }
    fn commit_file_reference(
        &mut self,
        expected: Option<Revision>,
        reference: FileReference,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_file_reference",
            reference,
            self.inner
                .commit_file_reference(expected, reference.clone())
        )
    }
}

impl FileAccessGrantStore for AppendLogStore {
    fn get_file_grant(
        &self,
        tenant: &TenantId,
        id: &FileGrantId,
    ) -> Result<Option<FileAccessGrant>, StoreError> {
        self.inner.get_file_grant(tenant, id)
    }
    fn locate_file_grant(&self, id: &FileGrantId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_file_grant(id)
    }
    fn grants_for_file(
        &self,
        tenant: &TenantId,
        file: &FileReferenceId,
    ) -> Result<Vec<FileAccessGrant>, StoreError> {
        self.inner.grants_for_file(tenant, file)
    }
    fn commit_file_grant(
        &mut self,
        expected: Option<Revision>,
        grant: FileAccessGrant,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_file_grant",
            grant,
            self.inner.commit_file_grant(expected, grant.clone())
        )
    }
}

impl MessageStore for AppendLogStore {
    fn get_message(
        &self,
        tenant: &TenantId,
        id: &MessageId,
    ) -> Result<Option<Message>, StoreError> {
        self.inner.get_message(tenant, id)
    }
    fn locate_message(&self, id: &MessageId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_message(id)
    }
    fn messages_involving(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Message>, StoreError> {
        self.inner.messages_involving(tenant, person)
    }
    fn commit_message(
        &mut self,
        expected: Option<Revision>,
        message: Message,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_message",
            message,
            self.inner.commit_message(expected, message.clone())
        )
    }
}

impl NotificationPreferenceStore for AppendLogStore {
    fn get_preference(
        &self,
        tenant: &TenantId,
        id: &NotificationPreferenceId,
    ) -> Result<Option<NotificationPreference>, StoreError> {
        self.inner.get_preference(tenant, id)
    }
    fn locate_preference(
        &self,
        id: &NotificationPreferenceId,
    ) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_preference(id)
    }
    fn preference_for(
        &self,
        tenant: &TenantId,
        person: &PersonId,
        channel: NotificationChannel,
        category: &str,
    ) -> Result<Option<NotificationPreference>, StoreError> {
        self.inner.preference_for(tenant, person, channel, category)
    }
    fn preferences_for_person(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<NotificationPreference>, StoreError> {
        self.inner.preferences_for_person(tenant, person)
    }
    fn commit_preference(
        &mut self,
        expected: Option<Revision>,
        preference: NotificationPreference,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_notification_preference",
            preference,
            self.inner.commit_preference(expected, preference.clone())
        )
    }
}

impl OutboxStore for AppendLogStore {
    fn get_outbox_entry(
        &self,
        tenant: &TenantId,
        id: &OutboxEntryId,
    ) -> Result<Option<OutboxEntry>, StoreError> {
        self.inner.get_outbox_entry(tenant, id)
    }
    fn locate_outbox_entry(&self, id: &OutboxEntryId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_outbox_entry(id)
    }
    fn outbox_entries_for_recipient(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<OutboxEntry>, StoreError> {
        self.inner.outbox_entries_for_recipient(tenant, person)
    }
    fn commit_outbox_entry(
        &mut self,
        expected: Option<Revision>,
        entry: OutboxEntry,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_outbox_entry",
            entry,
            self.inner.commit_outbox_entry(expected, entry.clone())
        )
    }
}

impl ContentDocumentStore for AppendLogStore {
    fn get_document(
        &self,
        tenant: &TenantId,
        id: &ContentDocumentId,
    ) -> Result<Option<ContentDocument>, StoreError> {
        self.inner.get_document(tenant, id)
    }
    fn locate_document(&self, id: &ContentDocumentId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_document(id)
    }
    fn documents_of_kind(
        &self,
        tenant: &TenantId,
        kind: &str,
    ) -> Result<Vec<ContentDocument>, StoreError> {
        self.inner.documents_of_kind(tenant, kind)
    }
    fn commit_document(
        &mut self,
        expected: Option<Revision>,
        document: ContentDocument,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_document",
            document,
            self.inner.commit_document(expected, document.clone())
        )
    }
    fn get_content_revision(
        &self,
        tenant: &TenantId,
        id: &ContentRevisionId,
    ) -> Result<Option<ContentRevision>, StoreError> {
        self.inner.get_content_revision(tenant, id)
    }
    fn revisions_for_document(
        &self,
        tenant: &TenantId,
        document: &ContentDocumentId,
    ) -> Result<Vec<ContentRevision>, StoreError> {
        self.inner.revisions_for_document(tenant, document)
    }
    fn commit_content_revision(
        &mut self,
        expected: Option<Revision>,
        revision: ContentRevision,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_content_revision",
            revision,
            self.inner
                .commit_content_revision(expected, revision.clone())
        )
    }
}

impl SyncStore for AppendLogStore {
    fn get_sync_record(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<SyncRecord>, StoreError> {
        self.inner.get_sync_record(tenant, kind, entity_id)
    }
    fn locate_sync_record(
        &self,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_sync_record(kind, entity_id)
    }
    fn sync_records_in_tenant(&self, tenant: &TenantId) -> Result<Vec<SyncRecord>, StoreError> {
        self.inner.sync_records_in_tenant(tenant)
    }
    fn commit_sync_record(
        &mut self,
        expected: Option<Revision>,
        record: SyncRecord,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_sync_record",
            record,
            self.inner.commit_sync_record(expected, record.clone())
        )
    }
}

impl PeerStore for AppendLogStore {
    fn get_peer(
        &self,
        tenant: &TenantId,
        node: &NodeId,
    ) -> Result<Option<PeerDeclaration>, StoreError> {
        self.inner.get_peer(tenant, node)
    }
    fn record_peer(&mut self, peer: PeerDeclaration) -> Result<(), StoreError> {
        // The delegate macro logs on success — including the
        // agree-with-existing no-op, whose replay is likewise
        // a no-op (record_peer is agree-or-refuse). A duplicate
        // line in the log is the honest trace of a rebind.
        delegate!(self, "put_peer", peer, self.inner.record_peer(peer.clone()))
    }
    fn peers_in_tenant(&self, tenant: &TenantId) -> Result<Vec<PeerDeclaration>, StoreError> {
        self.inner.peers_in_tenant(tenant)
    }
    fn record_peer_revocation(&mut self, revocation: PeerRevocation) -> Result<(), StoreError> {
        // Logged on success only: a refused revocation (no
        // matching declaration in force) leaves no line —
        // the log records acts that happened, and the typed
        // refusal is the record of the ones that did not.
        delegate!(
            self,
            "revoke_peer",
            revocation,
            self.inner.record_peer_revocation(revocation.clone())
        )
    }
    fn get_peer_revocation(
        &self,
        tenant: &TenantId,
        node: &NodeId,
    ) -> Result<Option<PeerRevocation>, StoreError> {
        self.inner.get_peer_revocation(tenant, node)
    }
    fn peer_revocations_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<PeerRevocation>, StoreError> {
        self.inner.peer_revocations_in_tenant(tenant)
    }
}

impl OpLogStore for AppendLogStore {
    fn record_op(&mut self, op: OpRecord) -> Result<(), StoreError> {
        delegate!(self, "put_op", op, self.inner.record_op(op.clone()))
    }
    fn ops_after(&self, tenant: &TenantId, after_seq: u64) -> Result<Vec<OpRecord>, StoreError> {
        self.inner.ops_after(tenant, after_seq)
    }
    fn get_applied(&self, op_id: &str) -> Result<Option<AppliedOpRecord>, StoreError> {
        self.inner.get_applied(op_id)
    }
    fn record_applied(&mut self, record: AppliedOpRecord) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_applied",
            record,
            self.inner.record_applied(record.clone())
        )
    }
}

impl ConflictStore for AppendLogStore {
    fn get_conflict(
        &self,
        tenant: &TenantId,
        id: &ConflictId,
    ) -> Result<Option<ConflictRecord>, StoreError> {
        self.inner.get_conflict(tenant, id)
    }
    fn locate_conflict(&self, id: &ConflictId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_conflict(id)
    }
    fn conflicts_in_tenant(&self, tenant: &TenantId) -> Result<Vec<ConflictRecord>, StoreError> {
        self.inner.conflicts_in_tenant(tenant)
    }
    fn commit_conflict(
        &mut self,
        expected: Option<Revision>,
        record: ConflictRecord,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_conflict",
            record,
            self.inner.commit_conflict(expected, record.clone())
        )
    }
}

impl ReVerdictStore for AppendLogStore {
    fn get_reverdict(&self, subject_op_id: &str) -> Result<Option<ReVerdictRecord>, StoreError> {
        self.inner.get_reverdict(subject_op_id)
    }
    fn reverdicts_in_tenant(&self, tenant: &TenantId) -> Result<Vec<ReVerdictRecord>, StoreError> {
        self.inner.reverdicts_in_tenant(tenant)
    }
    fn commit_reverdict(
        &mut self,
        expected: Option<Revision>,
        record: ReVerdictRecord,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_reverdict",
            record,
            self.inner.commit_reverdict(expected, record.clone())
        )
    }
}

impl UsageStore for AppendLogStore {
    fn get_budget(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<civic_core::UsageBudget>, StoreError> {
        self.inner.get_budget(tenant, principal)
    }
    fn commit_budget(
        &mut self,
        expected: Option<Revision>,
        budget: civic_core::UsageBudget,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_budget",
            budget,
            self.inner.commit_budget(expected, budget.clone())
        )
    }
    fn get_usage(
        &self,
        tenant: &TenantId,
        principal: &PersonId,
    ) -> Result<Option<civic_core::UsageRecord>, StoreError> {
        self.inner.get_usage(tenant, principal)
    }
    fn commit_usage(
        &mut self,
        expected: Option<Revision>,
        record: civic_core::UsageRecord,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_usage",
            record,
            self.inner.commit_usage(expected, record.clone())
        )
    }
}

impl ReceiptStore for AppendLogStore {
    fn receipts(&self) -> Result<Vec<Receipt>, StoreError> {
        self.inner.receipts()
    }
    fn receipts_page(
        &self,
        tenant: &TenantId,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ReceiptPage, StoreError> {
        // A read, like `receipts`: it delegates to the
        // in-memory image the log replays into and appends
        // nothing of its own.
        self.inner.receipts_page(tenant, after_seq, limit)
    }
    fn append_receipt(&mut self, receipt: Receipt) -> Result<(), StoreError> {
        delegate!(
            self,
            "append_receipt",
            receipt,
            self.inner.append_receipt(receipt.clone())
        )
    }
}

impl RelationshipStore for AppendLogStore {
    fn get_relationship(
        &self,
        tenant: &TenantId,
        id: &RelationshipId,
    ) -> Result<Option<RelationshipDeclaration>, StoreError> {
        self.inner.get_relationship(tenant, id)
    }
    fn locate_relationship(&self, id: &RelationshipId) -> Result<Option<TenantId>, StoreError> {
        self.inner.locate_relationship(id)
    }
    fn relationships_in_tenant(
        &self,
        tenant: &TenantId,
    ) -> Result<Vec<RelationshipDeclaration>, StoreError> {
        self.inner.relationships_in_tenant(tenant)
    }
    fn commit_relationship(
        &mut self,
        expected: Option<Revision>,
        declaration: RelationshipDeclaration,
    ) -> Result<(), StoreError> {
        delegate!(
            self,
            "put_relationship",
            declaration,
            self.inner
                .commit_relationship(expected, declaration.clone())
        )
    }
}

impl Repository for AppendLogStore {}
