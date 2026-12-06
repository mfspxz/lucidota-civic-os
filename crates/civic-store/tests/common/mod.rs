#![allow(dead_code)]
//! Shared fixtures for the Phase 1 integration tests.
//!
//! The §33 proving slice is written ONCE here and run unchanged
//! under three tenant configurations. Only configuration differs
//! (display name, vocabulary, role names) — the command stream,
//! entity ids, and expected receipt chain are identical, which is
//! the whole point of the slice.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    AssignmentId, AuthenticatedPrincipal, Command, ExecutionOutcome, IdentityAssurance, Kernel,
    MembershipId, OrganizationId, PersonId, ProjectId, ReceiptEvent, Repository, Request, Revision,
    RoleDefinition, TenantConfiguration, TenantId, WorkOrderId,
};
use civic_store::MemoryStore;
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

pub const NOW: i64 = 1_800_000_000;
pub const OPERATOR: &str = "operator";
pub const FOUNDER: &str = "alice";
pub const WORKER: &str = "bob";
pub const VERIFIER: &str = "carol";

pub struct TenantSpec {
    pub tenant_id: &'static str,
    pub display_name: &'static str,
    pub org_noun: &'static str,
    pub admin_role: &'static str,
    pub worker_role: &'static str,
    pub verifier_role: &'static str,
}

pub fn cute_city() -> TenantSpec {
    TenantSpec {
        tenant_id: "cute-city",
        display_name: "Cute City",
        org_noun: "City Hall Department",
        admin_role: "CityAdministrator",
        worker_role: "Resident",
        verifier_role: "RecordsClerk",
    }
}

pub fn neutral() -> TenantSpec {
    TenantSpec {
        tenant_id: "neutral-community",
        display_name: "Neutral Community",
        org_noun: "Committee",
        admin_role: "Owner",
        worker_role: "Member",
        verifier_role: "Reviewer",
    }
}

pub fn local() -> TenantSpec {
    TenantSpec {
        tenant_id: "local-pals",
        display_name: "Local Pals",
        org_noun: "Crew",
        admin_role: "Owner",
        worker_role: "Member",
        verifier_role: "Reviewer",
    }
}

const ADMIN_ACTIONS: &[&str] = &[
    "person.create",
    "organization.create",
    "membership.grant",
    "role.assign",
    "project.create",
    "workorder.create",
    "workorder.assign",
    "workorder.verify",
    "dependency.create",
    "dependency.remove",
    "milestone.create",
    "milestone.achieve",
];

pub fn config_for(spec: &TenantSpec) -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), spec.org_noun.to_string());
    TenantConfiguration {
        display_name: spec.display_name.to_string(),
        vocabulary,
        role_definitions: vec![
            RoleDefinition {
                name: spec.admin_role.to_string(),
                capability_actions: ADMIN_ACTIONS.iter().map(|s| s.to_string()).collect(),
                any_subject: true,
            },
            RoleDefinition {
                name: spec.worker_role.to_string(),
                capability_actions: vec![
                    "assignment.accept".to_string(),
                    "assignment.decline".to_string(),
                    "workorder.complete".to_string(),
                ],
                any_subject: false,
            },
            RoleDefinition {
                name: spec.verifier_role.to_string(),
                capability_actions: vec![
                    "workorder.verify".to_string(),
                    "assignment.reject".to_string(),
                ],
                any_subject: true,
            },
        ],
        admin_role: spec.admin_role.to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

/// The deployment bootstrap grant: a platform operator may create
/// this tenant. Keyed by the *new* tenant's id — it says nothing
/// in any other tenant (ST-07).
pub fn operator_grant(spec: &TenantSpec) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(spec.tenant_id),
        person: PersonId::new(OPERATOR),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(spec.tenant_id),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

pub fn principal(person: &str, tenant: Option<&str>) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(
        PersonId::new(person),
        IdentityAssurance::LocalAccount,
        tenant.map(TenantId::new),
    )
}

pub fn request(
    tenant: &str,
    principal: Option<AuthenticatedPrincipal>,
    command: Command,
) -> Request {
    Request {
        tenant: Some(TenantId::new(tenant)),
        principal,
        command,
    }
}

pub fn memory_kernel(spec: &TenantSpec) -> Kernel<MemoryStore> {
    Kernel::bind(MemoryStore::new(), vec![operator_grant(spec)]).expect("memory store binds")
}

fn expect_executed(outcome: ExecutionOutcome, what: &str) -> civic_core::Receipt {
    match outcome {
        ExecutionOutcome::Executed(r) => r,
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

/// The §33 workflow, unchanged for every tenant configuration:
/// create tenant -> persons -> organization -> memberships ->
/// roles -> project -> work order -> assign -> accept -> complete
/// -> verify. Returns the receipt events in order.
pub fn run_slice<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) -> Vec<ReceiptEvent> {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let mut events = Vec::new();
    let mut step = |kernel: &mut Kernel<S>,
                    who: Option<AuthenticatedPrincipal>,
                    cmd: Command,
                    what: &str|
     -> civic_core::Receipt {
        let r = expect_executed(kernel.execute(&request(t, who, cmd), NOW), what);
        events.push(r.event);
        r
    };

    step(
        kernel,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(config_for(spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    for person in [FOUNDER, WORKER, VERIFIER] {
        step(
            kernel,
            Some(principal(FOUNDER, Some(t))),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
            "create person",
        );
    }
    step(
        kernel,
        Some(principal(FOUNDER, Some(t))),
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
    for (membership, person) in [
        ("m-alice", FOUNDER),
        ("m-bob", WORKER),
        ("m-carol", VERIFIER),
    ] {
        step(
            kernel,
            Some(principal(FOUNDER, Some(t))),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            "grant membership",
        );
    }
    for (membership, role) in [("m-bob", spec.worker_role), ("m-carol", spec.verifier_role)] {
        step(
            kernel,
            Some(principal(FOUNDER, Some(t))),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role: role.to_string(),
                expected_revision: Revision(1),
            },
            "assign role",
        );
    }
    step(
        kernel,
        Some(principal(FOUNDER, Some(t))),
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
        "create project",
    );
    step(
        kernel,
        Some(principal(FOUNDER, Some(t))),
        Command::CreateWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Do the thing".to_string(),
        },
        "create work order",
    );
    step(
        kernel,
        Some(principal(FOUNDER, Some(t))),
        Command::AssignWorkOrder {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
        "assign work order",
    );
    step(
        kernel,
        Some(principal(WORKER, Some(t))),
        Command::AcceptAssignment {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
        },
        "accept assignment",
    );
    step(
        kernel,
        Some(principal(WORKER, Some(t))),
        Command::CompleteWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(2),
        },
        "complete work order",
    );
    step(
        kernel,
        Some(principal(VERIFIER, Some(t))),
        Command::VerifyWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(3),
        },
        "verify work order",
    );
    events
}

/// Phase 2 fixture: a booted tenant with the full cast — founder
/// (admin), worker and verifier persons with memberships and
/// roles assigned, one organization, one project. The work-order
/// tests start from here.
pub fn booted_project() -> (TenantSpec, Kernel<MemoryStore>) {
    let spec = cute_city();
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let mut kernel = memory_kernel(&spec);
    let alice = Some(principal(FOUNDER, Some(t)));
    let run = |kernel: &mut Kernel<MemoryStore>,
               who: Option<civic_core::AuthenticatedPrincipal>,
               cmd: Command,
               what: &str| {
        let out = kernel.execute(&request(t, who, cmd), NOW);
        assert!(out.is_executed(), "booted_project {what}: {out:?}");
    };
    run(
        &mut kernel,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(config_for(&spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    for person in [FOUNDER, WORKER, VERIFIER] {
        run(
            &mut kernel,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
            "create person",
        );
    }
    run(
        &mut kernel,
        alice.clone(),
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
    for (membership, person) in [
        ("m-alice", FOUNDER),
        ("m-bob", WORKER),
        ("m-carol", VERIFIER),
    ] {
        run(
            &mut kernel,
            alice.clone(),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            "grant membership",
        );
    }
    for (membership, role) in [("m-bob", spec.worker_role), ("m-carol", spec.verifier_role)] {
        run(
            &mut kernel,
            alice.clone(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role: role.to_string(),
                expected_revision: Revision(1),
            },
            "assign role",
        );
    }
    run(
        &mut kernel,
        alice,
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
        "create project",
    );
    (spec, kernel)
}

/// Execute and require success; returns the receipt.
pub fn exec_ok<S: Repository>(
    kernel: &mut Kernel<S>,
    tenant: &str,
    who: Option<civic_core::AuthenticatedPrincipal>,
    cmd: Command,
    what: &str,
) -> civic_core::Receipt {
    expect_executed(kernel.execute(&request(tenant, who, cmd), NOW), what)
}

/// Create a work order in project p-1 as the founder.
pub fn make_work_order<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    id: &str,
    title: &str,
) {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::CreateWorkOrder {
            tenant: TenantId::new(spec.tenant_id),
            work_order: WorkOrderId::new(id),
            project: ProjectId::new("p-1"),
            title: title.to_string(),
        },
        "create work order",
    );
}

/// Assign a work order to the standard worker as the founder.
pub fn assign<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    assignment: &str,
    work_order: &str,
    assignee: &str,
) {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::AssignWorkOrder {
            tenant: TenantId::new(spec.tenant_id),
            assignment: AssignmentId::new(assignment),
            work_order: WorkOrderId::new(work_order),
            assignee: PersonId::new(assignee),
        },
        "assign work order",
    );
}

/// Mission §34's receipt chain for the slice, verbatim.
pub fn expected_chain() -> Vec<ReceiptEvent> {
    use ReceiptEvent::*;
    vec![
        TenantCreated,
        PersonCreated,
        PersonCreated,
        PersonCreated,
        OrganizationCreated,
        MembershipGranted,
        MembershipGranted,
        MembershipGranted,
        RoleGranted,
        RoleGranted,
        ProjectCreated,
        WorkOrderCreated,
        AssignmentCreated,
        AssignmentAccepted,
        WorkOrderCompleted,
        WorkOrderVerified,
    ]
}
