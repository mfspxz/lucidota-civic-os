//! Hostile tests: the Phase 1 security invariants from
//! SECURITY_TRANSFORMATION.md, attacked directly.
//!
//! ST-01 missing/unknown/ambiguous tenant · ST-02 unfenced storage
//! · ST-06 stale writes · ST-07 scope confusion · ST-09 config
//! minting principals · plus cross-tenant boundary violations,
//! unauthenticated mutation, and fail-closed tenant policy (§7).

mod common;

use civic_core::capability::{Capability, CapabilityRequest, ObjectScope, SubjectScope};
use civic_core::store::{
    GrantStore, MembershipStore, PersonStore, ProjectStore, StoreCapabilities, WorkOrderStore,
};
use civic_core::{
    AssignmentId, BindError, Command, DenyReason, ExecutionOutcome, Kernel, MembershipId,
    OrganizationId, PersonId, ProjectId, Request, Revision, TenantId, UnknownReason, WorkOrderId,
};
use civic_store::MemoryStore;
use common::{
    config_for, cute_city, memory_kernel, neutral, operator_grant, principal, request, TenantSpec,
    FOUNDER, NOW, OPERATOR, WORKER,
};
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

fn create_tenant<S: civic_core::Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec) {
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config_for(spec)),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert!(
        out.is_executed(),
        "create tenant {}: {out:?}",
        spec.tenant_id
    );
}

/// A kernel with the Cute City tenant created and its founder
/// person registered.
fn booted() -> (TenantSpec, Kernel<MemoryStore>) {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    create_tenant(&mut kernel, &spec);
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::CreatePerson {
                tenant: TenantId::new(spec.tenant_id),
                person: PersonId::new(FOUNDER),
                display_name: "Alice".to_string(),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "boot person: {out:?}");
    (spec, kernel)
}

// ----------------------------------------------------------------
// ST-01 — unknown tenant must never resolve to a default tenant.
// SECURITY_TRANSFORMATION test name, adopted verbatim.
// ----------------------------------------------------------------
#[test]
fn missing_tenant_never_mutates() {
    let spec_a = cute_city();
    let spec_b = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&spec_a), operator_grant(&spec_b)],
    )
    .expect("bind");
    create_tenant(&mut kernel, &spec_a);
    create_tenant(&mut kernel, &spec_b);
    let before = kernel.store().digest();

    let person_cmd = |tenant: &str| Command::CreatePerson {
        tenant: TenantId::new(tenant),
        person: PersonId::new("mallory"),
        display_name: "Mallory".to_string(),
    };
    let founder_a = Some(principal(FOUNDER, Some(spec_a.tenant_id)));

    // Absent tenant context.
    let out = kernel.execute(
        &Request {
            tenant: None,
            principal: founder_a.clone(),
            command: person_cmd(spec_a.tenant_id),
        },
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::MissingTenant));

    // Ambiguous: context names tenant B, command names tenant A.
    let out = kernel.execute(
        &Request {
            tenant: Some(TenantId::new(spec_b.tenant_id)),
            principal: founder_a.clone(),
            command: person_cmd(spec_a.tenant_id),
        },
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::AmbiguousTenant));

    // Unknown: context and command agree on a tenant that does
    // not exist. It must NOT fall back to any real tenant.
    let out = kernel.execute(
        &Request {
            tenant: Some(TenantId::new("no-such-tenant")),
            principal: founder_a.clone(),
            command: person_cmd("no-such-tenant"),
        },
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::UnknownTenant));

    // CreateTenant itself: absent and ambiguous contexts deny.
    let out = kernel.execute(
        &Request {
            tenant: None,
            principal: Some(principal(OPERATOR, None)),
            command: Command::CreateTenant {
                tenant: TenantId::new("third"),
                configuration: Box::new(config_for(&spec_a)),
                founder: PersonId::new(FOUNDER),
            },
        },
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::MissingTenant));
    let out = kernel.execute(
        &Request {
            tenant: Some(TenantId::new(spec_a.tenant_id)),
            principal: Some(principal(OPERATOR, None)),
            command: Command::CreateTenant {
                tenant: TenantId::new("third"),
                configuration: Box::new(config_for(&spec_a)),
                founder: PersonId::new(FOUNDER),
            },
        },
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::AmbiguousTenant));

    assert_eq!(
        kernel.store().digest(),
        before,
        "a tenant-resolution denial mutated the store"
    );
}

// ----------------------------------------------------------------
// ST-02 — a storage adapter that cannot fence by tenant never
// binds; absence of fencing is a startup Deny, never a wider key.
// ----------------------------------------------------------------
#[test]
fn unfenced_storage_never_binds() {
    let unfenced = MemoryStore::advertising(StoreCapabilities {
        tenant_fenced: false,
        revision_checked_commits: true,
    });
    assert_eq!(
        Kernel::bind(unfenced, vec![]).err(),
        Some(BindError::UnfencedStorage)
    );
    let unrevised = MemoryStore::advertising(StoreCapabilities {
        tenant_fenced: true,
        revision_checked_commits: false,
    });
    assert_eq!(
        Kernel::bind(unrevised, vec![]).err(),
        Some(BindError::RevisionsNotChecked)
    );
}

// ----------------------------------------------------------------
// ST-06 — a stale writer gets a typed conflict, never a silent
// overwrite. SECURITY_TRANSFORMATION test name, adopted verbatim.
// ----------------------------------------------------------------
#[test]
fn stale_write_never_wins() {
    let (spec, mut kernel) = booted();
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    for cmd in [
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(WORKER),
            display_name: "Bob".to_string(),
        },
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org".to_string(),
        },
        Command::GrantMembership {
            tenant: tid.clone(),
            membership: MembershipId::new("m-bob"),
            person: PersonId::new(WORKER),
            organization: OrganizationId::new("org-1"),
        },
    ] {
        let out = kernel.execute(&request(t, alice.clone(), cmd), NOW);
        assert!(out.is_executed(), "setup: {out:?}");
    }

    // Stale: membership is at revision 1, writer believes 7.
    let out = kernel.execute(
        &request(
            t,
            alice.clone(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new("m-bob"),
                role: spec.worker_role.to_string(),
                expected_revision: Revision(7),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 7);
            assert_eq!(c.actual, 1);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }
    let m = kernel
        .store()
        .get_membership(&tid, &MembershipId::new("m-bob"))
        .expect("read membership")
        .expect("membership exists");
    assert_eq!(m.revision, Revision(1), "stale write changed revision");
    assert!(m.roles.is_empty(), "stale write changed roles");

    // The current writer succeeds, advancing the revision...
    let out = kernel.execute(
        &request(
            t,
            alice.clone(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new("m-bob"),
                role: spec.worker_role.to_string(),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "fresh write: {out:?}");

    // ...and now the previously-fresh revision is stale.
    let out = kernel.execute(
        &request(
            t,
            alice,
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new("m-bob"),
                role: spec.verifier_role.to_string(),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Conflict(c) => assert_eq!(c.actual, 2),
        other => panic!("expected Conflict, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// ST-07 — scope is capability-bound. A capability scoped to one
// tenant / object / lifetime cannot authorise outside it.
// SECURITY_TRANSFORMATION test name, adopted verbatim.
// ----------------------------------------------------------------
#[test]
fn unknown_scope_never_mutates() {
    let tenant_a = TenantId::new("tenant-a");
    let tenant_b = TenantId::new("tenant-b");
    let bob = PersonId::new(WORKER);
    let cap = Capability {
        action: "workorder.complete".to_string(),
        object_type: "WorkOrder".to_string(),
        object_scope: ObjectScope::Specific("wo-1".to_string()),
        subject_scope: SubjectScope::Any,
        tenant_scope: tenant_a.clone(),
        mutation_class: MutationClass::Write,
        constraints: BTreeMap::new(),
        expiry: None,
    };
    fn req<'a>(
        tenant: &'a TenantId,
        object: &'a str,
        now: i64,
        bob: &'a PersonId,
    ) -> CapabilityRequest<'a> {
        CapabilityRequest {
            action: "workorder.complete",
            object_type: "WorkOrder",
            object_id: Some(object),
            subject: None,
            tenant,
            principal: bob,
            now,
        }
    }
    assert!(
        cap.permits(&req(&tenant_a, "wo-1", NOW, &bob)),
        "in-scope permits"
    );
    assert!(
        !cap.permits(&req(&tenant_b, "wo-1", NOW, &bob)),
        "a capability for tenant A must say nothing in tenant B"
    );
    assert!(
        !cap.permits(&req(&tenant_a, "wo-2", NOW, &bob)),
        "an object-scoped capability must not reach another object"
    );
    let expired = Capability {
        expiry: Some(NOW),
        ..cap.clone()
    };
    assert!(
        !expired.permits(&req(&tenant_a, "wo-1", NOW, &bob)),
        "an expired capability must not permit"
    );
    let read_only = Capability {
        mutation_class: MutationClass::ReadOnly,
        ..cap.clone()
    };
    assert!(
        !read_only.permits(&req(&tenant_a, "wo-1", NOW, &bob)),
        "a ReadOnly capability must never authorise a mutation"
    );

    // Kernel level: the operator's tenant.create grant for Cute
    // City does not leak into creating any other tenant.
    let spec_a = cute_city();
    let spec_b = neutral();
    let mut kernel = Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec_a)]).expect("bind");
    let out = kernel.execute(
        &request(
            spec_b.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec_b.tenant_id),
                configuration: Box::new(config_for(&spec_b)),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "tenant.create".to_string()
        })
    );
}

// ----------------------------------------------------------------
// ST-09 — no configuration value mints a principal. The source's
// demo flag granted guest organizer entry; here the same flags in
// tenant settings change nothing. Test name adopted verbatim.
// ----------------------------------------------------------------
#[test]
fn no_config_value_mints_a_principal() {
    let spec = cute_city();
    let mut config = config_for(&spec);
    config
        .settings
        .insert("demo".to_string(), serde_json::json!(true));
    config
        .settings
        .insert("guest_organizer_entry".to_string(), serde_json::json!(true));
    let mut kernel = memory_kernel(&spec);
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "create demo-flagged tenant: {out:?}");

    // With the demo flags set, an unauthenticated mutation attempt
    // still denies.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            None,
            Command::CreatePerson {
                tenant: TenantId::new(spec.tenant_id),
                person: PersonId::new("guest"),
                display_name: "Guest".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::Unauthenticated));

    // And the grant store contains only deployment/tenant
    // bootstrap grants — nothing issued by configuration.
    let grants = kernel.store().all_grants().expect("grants readable");
    assert!(!grants.is_empty());
    for g in &grants {
        assert!(
            g.granted_by == "deployment-bootstrap" || g.granted_by == "tenant-bootstrap",
            "unexpected grant issuer: {}",
            g.granted_by
        );
    }
}

// ----------------------------------------------------------------
// §3 — cross-tenant access is a boundary violation, not a lookup
// failure; and a tenant-fenced read returns nothing across the
// boundary.
// ----------------------------------------------------------------
#[test]
fn cross_tenant_access_is_boundary_violation() {
    let spec_a = cute_city();
    let spec_b = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&spec_a), operator_grant(&spec_b)],
    )
    .expect("bind");
    create_tenant(&mut kernel, &spec_a);
    create_tenant(&mut kernel, &spec_b);
    let (a, b) = (spec_a.tenant_id, spec_b.tenant_id);
    let alice_a = Some(principal(FOUNDER, Some(a)));
    for cmd in [
        Command::CreateOrganization {
            tenant: TenantId::new(a),
            organization: OrganizationId::new("org-1"),
            name: "Org".to_string(),
        },
        Command::CreateProject {
            tenant: TenantId::new(a),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project".to_string(),
        },
        Command::CreateWorkOrder {
            tenant: TenantId::new(a),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Secret plans".to_string(),
        },
    ] {
        let out = kernel.execute(&request(a, alice_a.clone(), cmd), NOW);
        assert!(out.is_executed(), "setup in A: {out:?}");
    }

    // Repository level: tenant B's fenced read of A's work order
    // returns nothing; the locator reports only the owning tenant.
    let tid_b = TenantId::new(b);
    let wo = WorkOrderId::new("wo-1");
    assert!(kernel
        .store()
        .get_work_order(&tid_b, &wo)
        .expect("fenced read")
        .is_none());
    assert_eq!(
        kernel.store().locate_work_order(&wo).expect("locate"),
        Some(TenantId::new(a))
    );
    assert!(kernel
        .store()
        .get_project(&tid_b, &ProjectId::new("p-1"))
        .expect("fenced read")
        .is_none());

    // Command level: B's founder (fully authorised *in B*) tries
    // to build on A's project and assign A's work order. Both are
    // boundary violations naming A's boundary.
    let alice_b = Some(principal(FOUNDER, Some(b)));
    let out = kernel.execute(
        &request(
            b,
            alice_b.clone(),
            Command::CreateWorkOrder {
                tenant: tid_b.clone(),
                work_order: WorkOrderId::new("wo-2"),
                project: ProjectId::new("p-1"),
                title: "Intrusion".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(a));
            assert_eq!(v.context_tenant, tid_b);
        }
        other => panic!("expected BoundaryViolation, got {other:?}"),
    }
    let out = kernel.execute(
        &request(
            b,
            alice_b,
            Command::AssignWorkOrder {
                tenant: tid_b.clone(),
                assignment: AssignmentId::new("a-x"),
                work_order: wo.clone(),
                assignee: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(a));
        }
        other => panic!("expected BoundaryViolation, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// §5 / §23 — unauthenticated mutation always denies.
// ----------------------------------------------------------------
#[test]
fn unauthenticated_mutation_fails() {
    let (spec, mut kernel) = booted();
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    for cmd in [
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new("mallory"),
            display_name: "Mallory".to_string(),
        },
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-x"),
            name: "X".to_string(),
        },
        Command::VerifyWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-x"),
            expected_revision: Revision(1),
        },
    ] {
        let out = kernel.execute(&request(t, None, cmd), NOW);
        assert_eq!(
            out,
            ExecutionOutcome::Denied(DenyReason::Unauthenticated),
            "unauthenticated command must deny"
        );
    }
    // Even tenant creation requires a principal.
    let out = kernel.execute(
        &request(
            "brand-new",
            None,
            Command::CreateTenant {
                tenant: TenantId::new("brand-new"),
                configuration: Box::new(config_for(&spec)),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert_eq!(out, ExecutionOutcome::Denied(DenyReason::Unauthenticated));
}

// ----------------------------------------------------------------
// §7 — tenant policy: Deny is typed, an unmet additional
// requirement denies, and an unresolvable requirement is Unknown
// (which never mutates).
// ----------------------------------------------------------------
#[test]
fn tenant_policy_fails_closed() {
    // (a) Outright denial of an action.
    let spec = cute_city();
    let mut config = config_for(&spec);
    config
        .policy
        .denied_actions
        .insert("person.create".to_string());
    let mut kernel = memory_kernel(&spec);
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "create tenant: {out:?}");
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::CreatePerson {
                tenant: TenantId::new(spec.tenant_id),
                person: PersonId::new(FOUNDER),
                display_name: "Alice".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::PolicyDenied(_)) => {}
        other => panic!("expected PolicyDenied, got {other:?}"),
    }

    // (b) Additional requirement the founder does not hold.
    let spec = cute_city();
    let mut config = config_for(&spec);
    config.policy.additional_requirements.insert(
        "person.create".to_string(),
        vec!["assignment.accept".to_string()],
    );
    let mut kernel = memory_kernel(&spec);
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "create tenant: {out:?}");
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::CreatePerson {
                tenant: TenantId::new(spec.tenant_id),
                person: PersonId::new(FOUNDER),
                display_name: "Alice".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::PolicyRequirementUnmet {
            action: "assignment.accept".to_string()
        })
    );

    // (c) A requirement naming an action nothing can resolve is
    // Unknown — and Unknown does not mutate.
    let spec = cute_city();
    let mut config = config_for(&spec);
    config.policy.additional_requirements.insert(
        "person.create".to_string(),
        vec!["bogus.action".to_string()],
    );
    let mut kernel = memory_kernel(&spec);
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "create tenant: {out:?}");
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::CreatePerson {
                tenant: TenantId::new(spec.tenant_id),
                person: PersonId::new(FOUNDER),
                display_name: "Alice".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Unknown(UnknownReason::PolicyUnresolvable(_)) => {}
        other => panic!("expected Unknown(PolicyUnresolvable), got {other:?}"),
    }
    let person = kernel
        .store()
        .get_person(&TenantId::new(spec.tenant_id), &PersonId::new(FOUNDER))
        .expect("read person");
    assert!(person.is_none(), "Unknown verdict mutated state");
}
