//! Phase 2 concurrency proof: two principals racing the same
//! expected revision through the full kernel pipeline. Exactly
//! one wins; the loser gets a typed outcome (Conflict, or a
//! typed Deny where state has moved past them); the store and
//! the receipt chain are intact afterwards.
//!
//! The kernel is single-writer by construction (`execute` takes
//! `&mut self` — the transaction boundary of §9). The race here
//! is therefore the honest one for this architecture: two
//! threads contend for the kernel, both armed with the same
//! stale expected revision, released simultaneously on a
//! barrier. Serialization is the store's contract; the *typed
//! conflict* is the kernel's. This extends ST-06's proof from
//! sequential stale writes to genuinely concurrent writers.

mod common;

use civic_core::store::{AssignmentStore, MembershipStore, WorkOrderStore};
use civic_core::{
    AssignmentId, Command, DenyReason, ExecutionOutcome, Kernel, MembershipId, PersonId,
    ReceiptEvent, Revision, TenantId, WorkOrderId,
};
use civic_store::MemoryStore;
use common::{booted_project, exec_ok, make_work_order, principal, request, FOUNDER, NOW, WORKER};
use std::sync::{Arc, Barrier, Mutex};

const SECOND_ADMIN: &str = "dave";

/// Add a second administrator (Dave) to the booted tenant, so
/// two distinct principals hold `role.assign`.
fn add_second_admin(kernel: &mut Kernel<MemoryStore>, spec: &common::TenantSpec) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(SECOND_ADMIN),
            display_name: "Dave".to_string(),
        },
        "create dave",
    );
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::GrantMembership {
            tenant: tid.clone(),
            membership: MembershipId::new("m-dave"),
            person: PersonId::new(SECOND_ADMIN),
            organization: civic_core::OrganizationId::new("org-1"),
        },
        "grant dave membership",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::AssignRole {
            tenant: tid,
            membership: MembershipId::new("m-dave"),
            role: spec.admin_role.to_string(),
            expected_revision: Revision(1),
        },
        "make dave admin",
    );
}

// ----------------------------------------------------------------
// ST-06 under concurrency: two administrators race AssignRole on
// the same membership from the same expected revision, released
// on a barrier. Exactly one executes; the other receives a
// typed Conflict naming the revision the winner created. The
// membership ends with exactly one of the two raced roles, and
// the chain verifies.
// ----------------------------------------------------------------
#[test]
fn racing_writers_exactly_one_wins() {
    let (spec, mut kernel) = booted_project();
    add_second_admin(&mut kernel, &spec);
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    // Carol's membership is at revision 2 (created, verifier role
    // assigned by the fixture). Both racers read revision 2.
    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(2));

    let race = |who: &'static str, role: String| {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        let tid = tid.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                t,
                Some(principal(who, Some(t))),
                Command::AssignRole {
                    tenant: tid,
                    membership: MembershipId::new("m-carol"),
                    role,
                    expected_revision: Revision(2),
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    let h1 = race(FOUNDER, spec.worker_role.to_string());
    let h2 = race(SECOND_ADMIN, spec.admin_role.to_string());
    let outcomes = vec![h1.join().expect("racer 1"), h2.join().expect("racer 2")];

    let executed = outcomes.iter().filter(|o| o.is_executed()).count();
    assert_eq!(executed, 1, "exactly one racer may win: {outcomes:?}");
    let loser = outcomes
        .iter()
        .find(|o| !o.is_executed())
        .expect("a loser exists");
    match loser {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 2);
            assert_eq!(c.actual, 3, "loser sees the winner's revision");
        }
        other => panic!("loser must get a typed Conflict, got {other:?}"),
    }

    let kernel = kernel.lock().expect("kernel lock");
    let m = kernel
        .store()
        .get_membership(&tid, &MembershipId::new("m-carol"))
        .expect("read membership")
        .expect("membership exists");
    assert_eq!(m.revision, Revision(3), "exactly one write landed");
    let raced_roles = m
        .roles
        .iter()
        .filter(|r| r.as_str() == spec.worker_role || r.as_str() == spec.admin_role)
        .count();
    assert_eq!(
        raced_roles, 1,
        "exactly one raced role present: {:?}",
        m.roles
    );
    assert!(
        m.roles.iter().any(|r| r == spec.verifier_role),
        "pre-existing role untouched"
    );
    // Exactly one RoleGranted receipt for Carol's membership came
    // out of the race (the fixture's grant makes two in total),
    // and the whole chain still verifies.
    let receipts = kernel.receipts().expect("receipts");
    let grants_for_carol = receipts
        .iter()
        .filter(|r| r.event == ReceiptEvent::RoleGranted && r.entity == "m-carol")
        .count();
    assert_eq!(grants_for_carol, 2, "fixture grant + exactly one race win");
    assert_eq!(
        civic_core::verify_chain(&receipts),
        Ok(receipts.len() as u64),
        "chain intact after the race"
    );
}

// ----------------------------------------------------------------
// Creation race: two administrators offer the same open work
// order to two different people at the same moment. Exactly one
// assignment is created; the loser is denied by the state the
// winner created (the work order is no longer Open) — a typed
// Deny, never a second live assignment.
// ----------------------------------------------------------------
#[test]
fn racing_assignments_create_exactly_one() {
    let (spec, mut kernel) = booted_project();
    add_second_admin(&mut kernel, &spec);
    make_work_order(&mut kernel, &spec, "wo-race", "Race target");
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(2));

    let race = |who: &'static str, assignment: &'static str, assignee: &'static str| {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        let tid = tid.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                t,
                Some(principal(who, Some(t))),
                Command::AssignWorkOrder {
                    tenant: tid,
                    assignment: AssignmentId::new(assignment),
                    work_order: WorkOrderId::new("wo-race"),
                    assignee: PersonId::new(assignee),
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    let h1 = race(FOUNDER, "a-r1", WORKER);
    let h2 = race(SECOND_ADMIN, "a-r2", "carol");
    let outcomes = vec![h1.join().expect("racer 1"), h2.join().expect("racer 2")];

    let executed = outcomes.iter().filter(|o| o.is_executed()).count();
    assert_eq!(
        executed, 1,
        "exactly one assignment may be created: {outcomes:?}"
    );
    let loser = outcomes
        .iter()
        .find(|o| !o.is_executed())
        .expect("a loser exists");
    match loser {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("not Open"), "{detail}");
        }
        other => panic!("loser must be denied by state, got {other:?}"),
    }

    let kernel = kernel.lock().expect("kernel lock");
    let assignments = kernel
        .store()
        .assignments_for_work_order(&tid, &WorkOrderId::new("wo-race"))
        .expect("assignments readable");
    assert_eq!(assignments.len(), 1, "store holds exactly one assignment");
    let wo = kernel
        .store()
        .get_work_order(&tid, &WorkOrderId::new("wo-race"))
        .expect("read work order")
        .expect("work order exists");
    assert_eq!(wo.state, civic_core::WorkOrderState::Assigned);
    assert_eq!(wo.revision, Revision(2), "work order mutated exactly once");
    let receipts = kernel.receipts().expect("receipts");
    assert_eq!(
        civic_core::verify_chain(&receipts),
        Ok(receipts.len() as u64)
    );
}
