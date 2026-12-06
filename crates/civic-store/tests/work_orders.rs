//! Phase 2: the completed work model — assignment lifecycle
//! (decline / verify / reject), dependency gating with cycle
//! refusal, and milestones. All through the same kernel pipeline;
//! no test here touches a store except to *read* the results.

mod common;

use civic_core::store::{AssignmentStore, DependencyStore, MilestoneStore, WorkOrderStore};
use civic_core::{
    AssignmentId, AssignmentState, Command, DenyReason, DependencyId, DependencyKind,
    ExecutionOutcome, Kernel, MilestoneId, MilestoneState, OrganizationId, PersonId, ProjectId,
    ReceiptEvent, Revision, TenantId, WorkOrderId, WorkOrderState,
};
use civic_store::MemoryStore;
use common::{
    assign, booted_project, config_for, cute_city, exec_ok, make_work_order, neutral,
    operator_grant, principal, request, FOUNDER, NOW, OPERATOR, VERIFIER, WORKER,
};

fn tid(spec: &common::TenantSpec) -> TenantId {
    TenantId::new(spec.tenant_id)
}

fn as_principal(
    spec: &common::TenantSpec,
    who: &str,
) -> Option<civic_core::AuthenticatedPrincipal> {
    Some(principal(who, Some(spec.tenant_id)))
}

fn assignment_state(
    kernel: &Kernel<MemoryStore>,
    spec: &common::TenantSpec,
    id: &str,
) -> civic_core::Assignment {
    kernel
        .store()
        .get_assignment(&tid(spec), &AssignmentId::new(id))
        .expect("read assignment")
        .expect("assignment exists")
}

fn work_order_state(
    kernel: &Kernel<MemoryStore>,
    spec: &common::TenantSpec,
    id: &str,
) -> WorkOrderState {
    kernel
        .store()
        .get_work_order(&tid(spec), &WorkOrderId::new(id))
        .expect("read work order")
        .expect("work order exists")
        .state
}

/// Drive one work order through assign -> accept -> complete as
/// the standard cast. Returns nothing; asserts every step.
fn drive_to_completed(
    kernel: &mut Kernel<MemoryStore>,
    spec: &common::TenantSpec,
    assignment: &str,
    work_order: &str,
) {
    assign(kernel, spec, assignment, work_order, WORKER);
    exec_ok(
        kernel,
        spec.tenant_id,
        as_principal(spec, WORKER),
        Command::AcceptAssignment {
            tenant: tid(spec),
            assignment: AssignmentId::new(assignment),
            expected_revision: Revision(1),
        },
        "accept",
    );
    exec_ok(
        kernel,
        spec.tenant_id,
        as_principal(spec, WORKER),
        Command::CompleteWorkOrder {
            tenant: tid(spec),
            work_order: WorkOrderId::new(work_order),
            assignment: AssignmentId::new(assignment),
            expected_revision: Revision(2),
        },
        "complete",
    );
}

// ----------------------------------------------------------------
// Decline: the assignee's own act, with a reason; the work order
// is released back to Open and can be offered again.
// ----------------------------------------------------------------
#[test]
fn decline_releases_the_work_order() {
    let (spec, mut kernel) = booted_project();
    make_work_order(&mut kernel, &spec, "wo-1", "Sweep the hall");
    assign(&mut kernel, &spec, "a-1", "wo-1", WORKER);

    // Someone else cannot decline Bob's offer (subject scope):
    // Carol holds no assignment.decline capability at all.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, VERIFIER),
            Command::DeclineAssignment {
                tenant: tid(&spec),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(1),
                reason: "not mine to decline".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "assignment.decline".to_string()
        })
    );

    // An empty reason is a schema failure, not a decline.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::DeclineAssignment {
                tenant: tid(&spec),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(1),
                reason: String::new(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
        other => panic!("expected SchemaInvalid, got {other:?}"),
    }

    // A stale revision conflicts.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::DeclineAssignment {
                tenant: tid(&spec),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(9),
                reason: "double-booked".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 9);
            assert_eq!(c.actual, 1);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }

    // The real decline.
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::DeclineAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
            reason: "double-booked that night".to_string(),
        },
        "decline",
    );
    assert_eq!(receipt.event, ReceiptEvent::AssignmentDeclined);
    let a = assignment_state(&kernel, &spec, "a-1");
    assert_eq!(a.state, AssignmentState::Declined);
    assert_eq!(
        a.resolution_note.as_deref(),
        Some("double-booked that night")
    );
    assert_eq!(
        work_order_state(&kernel, &spec, "wo-1"),
        WorkOrderState::Open,
        "declined work returns to Open"
    );

    // The work can be offered again, to the same person, and the
    // new assignment lives its own life.
    assign(&mut kernel, &spec, "a-2", "wo-1", WORKER);
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::AcceptAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-2"),
            expected_revision: Revision(1),
        },
        "accept second offer",
    );
    // And a declined assignment cannot be declined twice.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::DeclineAssignment {
                tenant: tid(&spec),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(2),
                reason: "again".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("expected InvalidState, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Verify: one act verifies both the work order and the assignment
// that did the work (§34's single WorkOrderVerified event).
// ----------------------------------------------------------------
#[test]
fn verify_marks_assignment_verified() {
    let (spec, mut kernel) = booted_project();
    make_work_order(&mut kernel, &spec, "wo-1", "Fix the gate");
    drive_to_completed(&mut kernel, &spec, "a-1", "wo-1");
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, VERIFIER),
        Command::VerifyWorkOrder {
            tenant: tid(&spec),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(3),
        },
        "verify",
    );
    assert_eq!(receipt.event, ReceiptEvent::WorkOrderVerified);
    assert_eq!(
        work_order_state(&kernel, &spec, "wo-1"),
        WorkOrderState::Verified
    );
    let a = assignment_state(&kernel, &spec, "a-1");
    assert_eq!(
        a.state,
        AssignmentState::Verified,
        "verifying the work verifies the assignment"
    );
    assert_eq!(a.revision, Revision(4));
    let receipts = kernel.receipts().expect("receipts");
    assert_eq!(
        civic_core::verify_chain(&receipts),
        Ok(receipts.len() as u64)
    );
}

// ----------------------------------------------------------------
// Reject: the verifier sends completed work back, with a reason.
// The assignment is terminal; the work order reopens and must be
// re-offered — the rejected assignment cannot complete again.
// ----------------------------------------------------------------
#[test]
fn reject_sends_work_back_with_reason() {
    let (spec, mut kernel) = booted_project();
    make_work_order(&mut kernel, &spec, "wo-1", "Paint the fence");
    drive_to_completed(&mut kernel, &spec, "a-1", "wo-1");

    // The worker cannot reject their own work (no capability).
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::RejectAssignment {
                tenant: tid(&spec),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(3),
                reason: "undo".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "assignment.reject".to_string()
        })
    );

    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, VERIFIER),
        Command::RejectAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(3),
            reason: "paint on the gate, not the fence".to_string(),
        },
        "reject",
    );
    assert_eq!(receipt.event, ReceiptEvent::AssignmentRejected);
    let a = assignment_state(&kernel, &spec, "a-1");
    assert_eq!(a.state, AssignmentState::Rejected);
    assert_eq!(
        a.resolution_note.as_deref(),
        Some("paint on the gate, not the fence")
    );
    assert_eq!(
        work_order_state(&kernel, &spec, "wo-1"),
        WorkOrderState::Open,
        "rejected work reopens"
    );

    // The rejected assignment is dead: it cannot complete again.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::CompleteWorkOrder {
                tenant: tid(&spec),
                work_order: WorkOrderId::new("wo-1"),
                assignment: AssignmentId::new("a-1"),
                expected_revision: Revision(4),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("expected InvalidState, got {other:?}"),
    }

    // A fresh assignment redoes the work and verifies cleanly.
    // (Work order revisions so far: create 1, assign 2, complete
    // 3, reject-reopen 4 — the redo continues from there.)
    assign(&mut kernel, &spec, "a-2", "wo-1", WORKER);
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::AcceptAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-2"),
            expected_revision: Revision(1),
        },
        "accept redo",
    );
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::CompleteWorkOrder {
            tenant: tid(&spec),
            work_order: WorkOrderId::new("wo-1"),
            assignment: AssignmentId::new("a-2"),
            expected_revision: Revision(5),
        },
        "complete redo",
    );
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, VERIFIER),
        Command::VerifyWorkOrder {
            tenant: tid(&spec),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(6),
        },
        "verify after redo",
    );
    assert_eq!(
        assignment_state(&kernel, &spec, "a-2").state,
        AssignmentState::Verified
    );
}

// ----------------------------------------------------------------
// Dependencies gate completion, in both declared spellings.
// ----------------------------------------------------------------
#[test]
fn dependency_gates_completion() {
    let (spec, mut kernel) = booted_project();
    make_work_order(&mut kernel, &spec, "wo-a", "Pour the slab");
    make_work_order(&mut kernel, &spec, "wo-b", "Frame the walls");
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, FOUNDER),
        Command::AddDependency {
            tenant: tid(&spec),
            dependency: DependencyId::new("dep-1"),
            from: WorkOrderId::new("wo-a"),
            to: WorkOrderId::new("wo-b"),
            kind: DependencyKind::Blocks,
        },
        "add dependency",
    );
    assert_eq!(receipt.event, ReceiptEvent::DependencyAdded);

    assign(&mut kernel, &spec, "a-b", "wo-b", WORKER);
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::AcceptAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-b"),
            expected_revision: Revision(1),
        },
        "accept blocked work",
    );
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::CompleteWorkOrder {
                tenant: tid(&spec),
                work_order: WorkOrderId::new("wo-b"),
                assignment: AssignmentId::new("a-b"),
                expected_revision: Revision(2),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(
                detail.contains("wo-a"),
                "gate denial must name the blocker: {detail}"
            );
        }
        other => panic!("expected gated InvalidState, got {other:?}"),
    }

    // Completing the blocker (Completed suffices; Verified is not
    // required) lifts the gate.
    drive_to_completed(&mut kernel, &spec, "a-a", "wo-a");
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::CompleteWorkOrder {
            tenant: tid(&spec),
            work_order: WorkOrderId::new("wo-b"),
            assignment: AssignmentId::new("a-b"),
            expected_revision: Revision(2),
        },
        "complete formerly blocked work",
    );

    // The BlockedBy spelling declares the same edge the other way
    // around and gates identically.
    make_work_order(&mut kernel, &spec, "wo-c", "Wire the panel");
    make_work_order(&mut kernel, &spec, "wo-d", "Hang the drywall");
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, FOUNDER),
        Command::AddDependency {
            tenant: tid(&spec),
            dependency: DependencyId::new("dep-2"),
            from: WorkOrderId::new("wo-d"),
            to: WorkOrderId::new("wo-c"),
            kind: DependencyKind::BlockedBy,
        },
        "add blocked-by dependency",
    );
    let dep = kernel
        .store()
        .get_dependency(&tid(&spec), &DependencyId::new("dep-2"))
        .expect("read dependency")
        .expect("dependency exists");
    assert_eq!(dep.blocker, WorkOrderId::new("wo-c"));
    assert_eq!(dep.blocked, WorkOrderId::new("wo-d"));
    assign(&mut kernel, &spec, "a-d", "wo-d", WORKER);
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, WORKER),
        Command::AcceptAssignment {
            tenant: tid(&spec),
            assignment: AssignmentId::new("a-d"),
            expected_revision: Revision(1),
        },
        "accept drywall",
    );
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::CompleteWorkOrder {
                tenant: tid(&spec),
                work_order: WorkOrderId::new("wo-d"),
                assignment: AssignmentId::new("a-d"),
                expected_revision: Revision(2),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("wo-c"), "gate names blocker: {detail}");
        }
        other => panic!("expected gated InvalidState, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// The dependency graph stays acyclic and duplicate-free, and an
// edge can be removed against its expected revision.
// ----------------------------------------------------------------
#[test]
fn dependency_cycles_duplicates_and_removal() {
    let (spec, mut kernel) = booted_project();
    for wo in ["wo-x", "wo-y", "wo-z"] {
        make_work_order(&mut kernel, &spec, wo, "Task");
    }
    let add = |kernel: &mut Kernel<MemoryStore>,
               id: &str,
               from: &str,
               to: &str,
               kind: DependencyKind|
     -> ExecutionOutcome {
        kernel.execute(
            &request(
                spec.tenant_id,
                as_principal(&spec, FOUNDER),
                Command::AddDependency {
                    tenant: tid(&spec),
                    dependency: DependencyId::new(id),
                    from: WorkOrderId::new(from),
                    to: WorkOrderId::new(to),
                    kind,
                },
            ),
            NOW,
        )
    };
    assert!(add(
        &mut kernel,
        "dep-xy",
        "wo-x",
        "wo-y",
        DependencyKind::Blocks
    )
    .is_executed());
    assert!(add(
        &mut kernel,
        "dep-yz",
        "wo-y",
        "wo-z",
        DependencyKind::Blocks
    )
    .is_executed());

    // Self-dependency.
    match add(
        &mut kernel,
        "dep-self",
        "wo-x",
        "wo-x",
        DependencyKind::Blocks,
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("itself"), "{detail}");
        }
        other => panic!("expected self-dependency denial, got {other:?}"),
    }
    // Duplicate, declared in the other spelling: still one edge.
    match add(
        &mut kernel,
        "dep-dup",
        "wo-y",
        "wo-x",
        DependencyKind::BlockedBy,
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("already blocks"), "{detail}");
        }
        other => panic!("expected duplicate denial, got {other:?}"),
    }
    // Cycle: z blocks x would close x -> y -> z -> x.
    match add(
        &mut kernel,
        "dep-cycle",
        "wo-z",
        "wo-x",
        DependencyKind::Blocks,
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("cycle"), "{detail}");
        }
        other => panic!("expected cycle denial, got {other:?}"),
    }

    // Removal with a stale revision conflicts; with the read
    // revision it succeeds and is receipted.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, FOUNDER),
            Command::RemoveDependency {
                tenant: tid(&spec),
                dependency: DependencyId::new("dep-xy"),
                expected_revision: Revision(9),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 9);
            assert_eq!(c.actual, 1);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, FOUNDER),
        Command::RemoveDependency {
            tenant: tid(&spec),
            dependency: DependencyId::new("dep-xy"),
            expected_revision: Revision(1),
        },
        "remove dependency",
    );
    assert_eq!(receipt.event, ReceiptEvent::DependencyRemoved);
    assert!(kernel
        .store()
        .get_dependency(&tid(&spec), &DependencyId::new("dep-xy"))
        .expect("read dependency")
        .is_none());
    // With the edge gone, the cycle that needed it is addable.
    assert!(add(
        &mut kernel,
        "dep-zx",
        "wo-z",
        "wo-x",
        DependencyKind::Blocks
    )
    .is_executed());
}

// ----------------------------------------------------------------
// A dependency naming another tenant's work order is a boundary
// violation, exactly like Phase 1's entity loads.
// ----------------------------------------------------------------
#[test]
fn dependency_across_tenants_is_boundary_violation() {
    let spec_a = cute_city();
    let spec_b = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&spec_a), operator_grant(&spec_b)],
    )
    .expect("bind");
    for spec in [&spec_a, &spec_b] {
        exec_ok(
            &mut kernel,
            spec.tenant_id,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: TenantId::new(spec.tenant_id),
                configuration: Box::new(config_for(spec)),
                founder: PersonId::new(FOUNDER),
            },
            "create tenant",
        );
        exec_ok(
            &mut kernel,
            spec.tenant_id,
            as_principal(spec, FOUNDER),
            Command::CreateOrganization {
                tenant: TenantId::new(spec.tenant_id),
                organization: OrganizationId::new("org-1"),
                name: "Org".to_string(),
            },
            "create org",
        );
        exec_ok(
            &mut kernel,
            spec.tenant_id,
            as_principal(spec, FOUNDER),
            Command::CreateProject {
                tenant: TenantId::new(spec.tenant_id),
                project: ProjectId::new("p-1"),
                organization: OrganizationId::new("org-1"),
                name: "Project".to_string(),
            },
            "create project",
        );
    }
    make_work_order(&mut kernel, &spec_a, "wo-a1", "A's work");
    make_work_order(&mut kernel, &spec_b, "wo-b1", "B's work");

    let out = kernel.execute(
        &request(
            spec_b.tenant_id,
            as_principal(&spec_b, FOUNDER),
            Command::AddDependency {
                tenant: tid(&spec_b),
                dependency: DependencyId::new("dep-x"),
                from: WorkOrderId::new("wo-b1"),
                to: WorkOrderId::new("wo-a1"),
                kind: DependencyKind::Blocks,
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, tid(&spec_a));
            assert_eq!(v.context_tenant, tid(&spec_b));
        }
        other => panic!("expected BoundaryViolation, got {other:?}"),
    }
    // A work order that exists nowhere is NotFound, not a violation.
    let out = kernel.execute(
        &request(
            spec_b.tenant_id,
            as_principal(&spec_b, FOUNDER),
            Command::AddDependency {
                tenant: tid(&spec_b),
                dependency: DependencyId::new("dep-y"),
                from: WorkOrderId::new("wo-b1"),
                to: WorkOrderId::new("wo-ghost"),
                kind: DependencyKind::Blocks,
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("expected NotFound, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Milestones: created on a project, achieved by command, and the
// transition is one-way.
// ----------------------------------------------------------------
#[test]
fn milestones_open_and_achieve() {
    let (spec, mut kernel) = booted_project();
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, FOUNDER),
        Command::CreateMilestone {
            tenant: tid(&spec),
            milestone: MilestoneId::new("ms-1"),
            project: ProjectId::new("p-1"),
            name: "First snow".to_string(),
        },
        "create milestone",
    );
    assert_eq!(receipt.event, ReceiptEvent::MilestoneCreated);

    // A milestone on a project that does not exist is NotFound.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, FOUNDER),
            Command::CreateMilestone {
                tenant: tid(&spec),
                milestone: MilestoneId::new("ms-ghost"),
                project: ProjectId::new("p-ghost"),
                name: "Nowhere".to_string(),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("expected NotFound, got {other:?}"),
    }

    // The worker holds no milestone capabilities.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, WORKER),
            Command::AchieveMilestone {
                tenant: tid(&spec),
                milestone: MilestoneId::new("ms-1"),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "milestone.achieve".to_string()
        })
    );

    // Stale revision conflicts; the read revision achieves.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, FOUNDER),
            Command::AchieveMilestone {
                tenant: tid(&spec),
                milestone: MilestoneId::new("ms-1"),
                expected_revision: Revision(7),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Conflict(c) => assert_eq!(c.actual, 1),
        other => panic!("expected Conflict, got {other:?}"),
    }
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        as_principal(&spec, FOUNDER),
        Command::AchieveMilestone {
            tenant: tid(&spec),
            milestone: MilestoneId::new("ms-1"),
            expected_revision: Revision(1),
        },
        "achieve milestone",
    );
    assert_eq!(receipt.event, ReceiptEvent::MilestoneAchieved);
    let m = kernel
        .store()
        .get_milestone(&tid(&spec), &MilestoneId::new("ms-1"))
        .expect("read milestone")
        .expect("milestone exists");
    assert_eq!(m.state, MilestoneState::Achieved);

    // Achieved is terminal.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            as_principal(&spec, FOUNDER),
            Command::AchieveMilestone {
                tenant: tid(&spec),
                milestone: MilestoneId::new("ms-1"),
                expected_revision: Revision(2),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("expected InvalidState, got {other:?}"),
    }
}
