//! Phase 4: Resources / Offers / Needs / Inventory.
//!
//! The centre of the phase is F-06 (ST-06 in the resource
//! domain): the source's kitchen board was ONE JSON document in
//! a single `page_content` row, overwritten whole on every
//! save — concurrent editors silently destroyed each other's
//! work, and its totals were whatever the last writer left.
//! Here the board does not exist. Needs, offers, commitments,
//! and observations are separate revisioned entities mutated by
//! typed commands; totals are derived from the commitment
//! record at read time. `concurrent_editors_cannot_overwrite`
//! and `double_claim_never_overcommits` are the proofs.

mod common;

use civic_core::store::{InventoryObservationStore, ResourceCommitmentStore};
use civic_core::{
    committed_quantity, fulfilled_quantity, verify_chain, Command, CommitmentState, DenyReason,
    ExecutionOutcome, InventoryObservationId, Kernel, MembershipId, OrganizationId, PersonId,
    ReceiptEvent, Repository, ResourceCommitmentId, ResourceId, ResourceNeedId, ResourceOfferId,
    Revision, RoleDefinition, TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, memory_kernel, neutral, operator_grant, principal, request,
    TenantSpec, FOUNDER, NOW, OPERATOR,
};
use std::sync::{Arc, Barrier, Mutex};

const CONTRIBUTOR: &str = "Contributor";
const STEWARD: &str = "Steward";
const BOB: &str = "bob";
const DAVE: &str = "dave";
const ERIN: &str = "erin";
const FRANK: &str = "frank";

/// The shared fixture config, extended for Phase 4: the admin
/// role gains the resource actions; a Contributor role
/// (self-only: post own needs/offers, record observations,
/// fulfil/cancel own commitments) and a Steward role
/// (any-subject: accept offers, fulfil/cancel for others)
/// exist. Configuration differs; the kernel does not.
fn resources_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "resource.register",
                    "need.post",
                    "offer.post",
                    "offer.accept",
                    "commitment.fulfil",
                    "commitment.cancel",
                    "observation.record",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: CONTRIBUTOR.to_string(),
        capability_actions: vec![
            "need.post".to_string(),
            "offer.post".to_string(),
            "observation.record".to_string(),
            "commitment.fulfil".to_string(),
            "commitment.cancel".to_string(),
        ],
        any_subject: false,
    });
    cfg.role_definitions.push(RoleDefinition {
        name: STEWARD.to_string(),
        capability_actions: vec![
            "offer.accept".to_string(),
            "commitment.fulfil".to_string(),
            "commitment.cancel".to_string(),
            "observation.record".to_string(),
        ],
        any_subject: true,
    });
    cfg
}

/// A booted tenant with founder + organization, on the
/// resources configuration.
fn boot_resources<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    exec_ok(
        kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(resources_config(spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(FOUNDER),
            display_name: "Alice".to_string(),
        },
        "create founder",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::CreateOrganization {
            tenant: tid,
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
}

/// Add a person with a membership and one role.
fn add_member<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, person: &str, role: &str) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(person),
            display_name: person.to_string(),
        },
        "create member",
    );
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::GrantMembership {
            tenant: tid.clone(),
            membership: MembershipId::new(format!("m-{person}")),
            person: PersonId::new(person),
            organization: OrganizationId::new("org-1"),
        },
        "grant membership",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::AssignRole {
            tenant: tid,
            membership: MembershipId::new(format!("m-{person}")),
            role: role.to_string(),
            expected_revision: Revision(1),
        },
        "assign role",
    );
}

fn register<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, resource: &str, unit: &str) {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::RegisterResource {
            tenant: TenantId::new(spec.tenant_id),
            resource: ResourceId::new(resource),
            name: resource.to_string(),
            unit: unit.to_string(),
        },
        "register resource",
    );
}

fn post_need<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    need: &str,
    resource: &str,
    quantity: u64,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::PostNeed {
                tenant: TenantId::new(spec.tenant_id),
                need: ResourceNeedId::new(need),
                resource: ResourceId::new(resource),
                quantity,
                person: PersonId::new(who),
            },
        ),
        NOW,
    )
}

fn post_offer<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    offer: &str,
    resource: &str,
    quantity: u64,
    need: Option<&str>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::PostOffer {
                tenant: TenantId::new(spec.tenant_id),
                offer: ResourceOfferId::new(offer),
                resource: ResourceId::new(resource),
                quantity,
                person: PersonId::new(who),
                need: need.map(ResourceNeedId::new),
            },
        ),
        NOW,
    )
}

fn accept<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    commitment: &str,
    offer: &str,
    need: Option<&str>,
    quantity: u64,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::AcceptOffer {
                tenant: TenantId::new(spec.tenant_id),
                commitment: ResourceCommitmentId::new(commitment),
                offer: ResourceOfferId::new(offer),
                need: need.map(ResourceNeedId::new),
                quantity,
            },
        ),
        NOW,
    )
}

fn claimed<S: Repository>(kernel: &Kernel<S>, spec: &TenantSpec, offer: &str) -> u64 {
    kernel
        .store()
        .get_offer(&TenantId::new(spec.tenant_id), &ResourceOfferId::new(offer))
        .expect("read offer")
        .expect("offer exists")
        .claimed
}

fn commitment<S: Repository>(
    kernel: &Kernel<S>,
    spec: &TenantSpec,
    id: &str,
) -> civic_core::ResourceCommitment {
    kernel
        .store()
        .get_commitment(
            &TenantId::new(spec.tenant_id),
            &ResourceCommitmentId::new(id),
        )
        .expect("read commitment")
        .expect("commitment exists")
}

fn coverage<S: Repository>(kernel: &Kernel<S>, spec: &TenantSpec, need: &str) -> (u64, u64) {
    let cs = kernel
        .store()
        .commitments_for_need(&TenantId::new(spec.tenant_id), &ResourceNeedId::new(need))
        .expect("commitments readable");
    (committed_quantity(&cs), fulfilled_quantity(&cs))
}

// ----------------------------------------------------------------
// The end-to-end shape: register -> need -> targeted offer ->
// accept -> open offer -> accept against the need -> derived
// coverage reaches the need's quantity -> fulfil both ->
// observations recorded as evidence. Coverage is computed from
// the commitment record at every step; nothing stores it.
// ----------------------------------------------------------------
#[test]
fn resources_workflow_end_to_end() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    add_member(&mut kernel, &spec, ERIN, CONTRIBUTOR);
    register(&mut kernel, &spec, "tent", "tent");

    assert!(post_need(&mut kernel, &spec, BOB, "need-1", "tent", 10).is_executed());
    assert!(post_offer(
        &mut kernel,
        &spec,
        BOB,
        "offer-1",
        "tent",
        6,
        Some("need-1")
    )
    .is_executed());
    assert_eq!(coverage(&kernel, &spec, "need-1"), (0, 0));

    // The steward accepts Bob's targeted offer. The commitment
    // binds the offerer (Bob), answers the offer's target, and
    // claims the quantity inside the same act.
    assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-1", None, 6).is_executed());
    let c1 = commitment(&kernel, &spec, "c-1");
    assert_eq!(c1.person, PersonId::new(BOB));
    assert_eq!(c1.need, Some(ResourceNeedId::new("need-1")));
    assert_eq!(c1.quantity, 6);
    assert_eq!(c1.state, CommitmentState::Active);
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 6);
    assert_eq!(coverage(&kernel, &spec, "need-1"), (6, 0));

    // Erin's open offer, accepted against the need for the
    // remaining 4: derived coverage reaches the need exactly.
    assert!(post_offer(&mut kernel, &spec, ERIN, "offer-2", "tent", 8, None).is_executed());
    assert!(accept(
        &mut kernel,
        &spec,
        DAVE,
        "c-2",
        "offer-2",
        Some("need-1"),
        4
    )
    .is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-2"), 4);
    assert_eq!(coverage(&kernel, &spec, "need-1"), (10, 0));

    // Fulfilment: Bob delivers his own; the steward records
    // Erin's delivery for her (any-subject).
    let tid = TenantId::new(spec.tenant_id);
    let fulfil = |kernel: &mut Kernel<MemoryStore>, who: &str, id: &str| {
        kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal(who, Some(spec.tenant_id))),
                Command::FulfilCommitment {
                    tenant: tid.clone(),
                    commitment: ResourceCommitmentId::new(id),
                    expected_revision: Revision(1),
                },
            ),
            NOW,
        )
    };
    assert!(fulfil(&mut kernel, BOB, "c-1").is_executed());
    assert!(fulfil(&mut kernel, DAVE, "c-2").is_executed());
    assert_eq!(coverage(&kernel, &spec, "need-1"), (10, 10));
    // Fulfilment consumes the claim; it does not release it.
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 6);
    assert_eq!(claimed(&kernel, &spec, "offer-2"), 4);

    // Observations: evidence about what is actually on hand.
    for (who, obs, qty) in [(BOB, "obs-1", 9u64), (ERIN, "obs-2", 10)] {
        let out = kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal(who, Some(spec.tenant_id))),
                Command::RecordObservation {
                    tenant: tid.clone(),
                    observation: InventoryObservationId::new(obs),
                    resource: ResourceId::new("tent"),
                    quantity: qty,
                    person: PersonId::new(who),
                },
            ),
            NOW,
        );
        assert!(out.is_executed(), "record {obs}: {out:?}");
    }

    let receipts = kernel.receipts().expect("receipts");
    let count = |e: ReceiptEvent| receipts.iter().filter(|r| r.event == e).count();
    assert_eq!(count(ReceiptEvent::ResourceRegistered), 1);
    assert_eq!(count(ReceiptEvent::NeedPosted), 1);
    assert_eq!(count(ReceiptEvent::OfferPosted), 2);
    assert_eq!(count(ReceiptEvent::OfferAccepted), 2);
    assert_eq!(count(ReceiptEvent::CommitmentFulfilled), 2);
    assert_eq!(count(ReceiptEvent::ObservationRecorded), 2);
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
}

// ----------------------------------------------------------------
// The double-claim proof: one offer of 5, two stewards race to
// accept all 5 of it, barrier-released through the full
// pipeline. Exactly one commitment is created; the loser gets
// the typed QuantityExhausted denial naming the remainder (0);
// the offered quantity is never over-committed. Then the same
// property sequentially, in partial claims.
// ----------------------------------------------------------------
#[test]
fn double_claim_never_overcommits() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    add_member(&mut kernel, &spec, FRANK, STEWARD);
    register(&mut kernel, &spec, "tent", "tent");
    assert!(post_offer(&mut kernel, &spec, BOB, "offer-1", "tent", 5, None).is_executed());

    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(2));
    let race = |who: &'static str, commitment: &'static str| {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                "cute-city",
                Some(principal(who, Some("cute-city"))),
                Command::AcceptOffer {
                    tenant: TenantId::new("cute-city"),
                    commitment: ResourceCommitmentId::new(commitment),
                    offer: ResourceOfferId::new("offer-1"),
                    need: None,
                    quantity: 5,
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    // Both racers must be spawned before either is joined:
    // each waits at the barrier for the other.
    let h_dave = race(DAVE, "c-dave");
    let h_frank = race(FRANK, "c-frank");
    let outcomes = vec![
        h_dave.join().expect("racer dave"),
        h_frank.join().expect("racer frank"),
    ];
    assert_eq!(
        outcomes.iter().filter(|o| o.is_executed()).count(),
        1,
        "exactly one claim may land: {outcomes:?}"
    );
    let loser = outcomes
        .iter()
        .find(|o| !o.is_executed())
        .expect("a loser exists");
    match loser {
        ExecutionOutcome::Denied(DenyReason::QuantityExhausted { remaining, .. }) => {
            assert_eq!(*remaining, 0)
        }
        other => panic!("loser must get the typed quantity denial, got {other:?}"),
    }

    let kernel = kernel.lock().expect("kernel lock");
    assert_eq!(
        claimed(&kernel, &spec, "offer-1"),
        5,
        "claimed exactly once"
    );
    let cs = kernel
        .store()
        .commitments_for_offer(
            &TenantId::new(spec.tenant_id),
            &ResourceOfferId::new("offer-1"),
        )
        .expect("commitments readable");
    assert_eq!(cs.len(), 1, "exactly one commitment exists");
    assert_eq!(committed_quantity(&cs), 5);
    let receipts = kernel.receipts().expect("receipts");
    assert_eq!(
        receipts
            .iter()
            .filter(|r| r.event == ReceiptEvent::OfferAccepted)
            .count(),
        1,
        "the chain shows one claim"
    );
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
    drop(kernel);

    // Sequentially, in partial claims: 3 of 5 lands, the next 3
    // is refused with the true remainder (2) and NO partial
    // claim is applied; the final 2 lands exactly.
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    register(&mut kernel, &spec, "chair", "chair");
    assert!(post_offer(&mut kernel, &spec, BOB, "offer-2", "chair", 5, None).is_executed());
    assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-2", None, 3).is_executed());
    match accept(&mut kernel, &spec, DAVE, "c-2", "offer-2", None, 3) {
        ExecutionOutcome::Denied(DenyReason::QuantityExhausted { remaining, .. }) => {
            assert_eq!(remaining, 2)
        }
        other => panic!("over-claim must be denied whole, got {other:?}"),
    }
    assert_eq!(
        claimed(&kernel, &spec, "offer-2"),
        3,
        "no partial claim was applied"
    );
    assert!(accept(&mut kernel, &spec, DAVE, "c-2", "offer-2", None, 2).is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-2"), 5);
}

// ----------------------------------------------------------------
// F-06's replacement under concurrency (ST-06, resource
// domain): two editors race opposite transitions on the same
// commitment from the same revision — the bound person cancels
// while a steward fulfils. Exactly one lands; the loser is
// refused by a typed outcome naming the state the winner left;
// and the (commitment state, offer claimed) pair is one of the
// two consistent outcomes — never a torn board. A later stale
// attempt is likewise refused and changes nothing.
// ----------------------------------------------------------------
#[test]
fn concurrent_editors_cannot_overwrite() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    register(&mut kernel, &spec, "tent", "tent");
    assert!(post_offer(&mut kernel, &spec, BOB, "offer-1", "tent", 4, None).is_executed());
    assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-1", None, 4).is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 4);

    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(2));
    let tid = TenantId::new("cute-city");
    let h_fulfil = {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        let tid = tid.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                "cute-city",
                Some(principal(DAVE, Some("cute-city"))),
                Command::FulfilCommitment {
                    tenant: tid,
                    commitment: ResourceCommitmentId::new("c-1"),
                    expected_revision: Revision(1),
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    let h_cancel = {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                "cute-city",
                Some(principal(BOB, Some("cute-city"))),
                Command::CancelCommitment {
                    tenant: tid,
                    commitment: ResourceCommitmentId::new("c-1"),
                    expected_revision: Revision(1),
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    let outcomes = vec![
        h_fulfil.join().expect("fulfil racer"),
        h_cancel.join().expect("cancel racer"),
    ];
    assert_eq!(
        outcomes.iter().filter(|o| o.is_executed()).count(),
        1,
        "exactly one editor may land: {outcomes:?}"
    );
    let loser = outcomes
        .iter()
        .find(|o| !o.is_executed())
        .expect("a loser exists");
    // The pipeline serialises whole commands, so the loser
    // loads the commitment after the winner's transition has
    // committed: the state check fires first and the refusal
    // names the state the winner left. (A stale writer racing
    // a *live* entity gets Conflict instead — Phase 2's
    // `racing_writers_exactly_one_wins` shape.)
    match loser {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(
                detail.contains("is not Active"),
                "the refusal names the winner's state: {detail}"
            )
        }
        other => panic!("loser must be refused by a typed outcome, got {other:?}"),
    }

    let mut kernel = kernel.lock().expect("kernel lock");
    let c = commitment(&kernel, &spec, "c-1");
    let claimed_now = claimed(&kernel, &spec, "offer-1");
    match c.state {
        // Fulfil won: delivered, claim consumed, nothing released.
        CommitmentState::Fulfilled => assert_eq!(claimed_now, 4),
        // Cancel won: released exactly once, in full.
        CommitmentState::Cancelled => assert_eq!(claimed_now, 0),
        CommitmentState::Active => panic!("the race left the commitment Active"),
    }
    assert_eq!(c.revision, Revision(2), "exactly one transition landed");
    let receipts = kernel.receipts().expect("receipts");
    let transitions = receipts
        .iter()
        .filter(|r| {
            matches!(
                r.event,
                ReceiptEvent::CommitmentFulfilled | ReceiptEvent::CommitmentCancelled
            )
        })
        .count();
    assert_eq!(transitions, 1, "the chain shows one transition");
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));

    // A stale writer arriving afterwards — armed with the
    // revision both racers read — is refused and the state the
    // winner left survives byte-for-byte.
    let stale = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(DAVE, Some(spec.tenant_id))),
            Command::FulfilCommitment {
                tenant: TenantId::new(spec.tenant_id),
                commitment: ResourceCommitmentId::new("c-1"),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(!stale.is_executed(), "stale write must not land: {stale:?}");
    assert_eq!(commitment(&kernel, &spec, "c-1"), c);
    assert_eq!(claimed(&kernel, &spec, "offer-1"), claimed_now);
}

// ----------------------------------------------------------------
// Cancel releases the claimed quantity exactly once: a second
// cancel is a state denial and frees nothing; a fulfilled
// commitment cannot be cancelled at all; another person's
// commitment is not yours to cancel (subject scope).
// ----------------------------------------------------------------
#[test]
fn cancel_releases_the_claim_exactly_once() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    add_member(&mut kernel, &spec, ERIN, CONTRIBUTOR);
    register(&mut kernel, &spec, "tent", "tent");
    assert!(post_offer(&mut kernel, &spec, BOB, "offer-1", "tent", 10, None).is_executed());
    assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-1", None, 4).is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 4);

    let tid = TenantId::new(spec.tenant_id);
    let cancel = |kernel: &mut Kernel<MemoryStore>, who: &str, id: &str, rev: u64| {
        kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal(who, Some(spec.tenant_id))),
                Command::CancelCommitment {
                    tenant: tid.clone(),
                    commitment: ResourceCommitmentId::new(id),
                    expected_revision: Revision(rev),
                },
            ),
            NOW,
        )
    };
    // Erin's contributor capabilities are self-only; c-1 binds
    // Bob. Her cancel is a capability denial, not a release.
    match cancel(&mut kernel, ERIN, "c-1", 1) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "commitment.cancel")
        }
        other => panic!("another's commitment is not yours to cancel, got {other:?}"),
    }
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 4);

    assert!(cancel(&mut kernel, BOB, "c-1", 1).is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 0, "released in full");
    match cancel(&mut kernel, BOB, "c-1", 2) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("double cancel must be denied, got {other:?}"),
    }
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 0, "no phantom release");

    // The freed quantity is claimable again; fulfilment then
    // makes the commitment terminal the other way.
    assert!(accept(&mut kernel, &spec, DAVE, "c-2", "offer-1", None, 10).is_executed());
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 10);
    let fulfil = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(BOB, Some(spec.tenant_id))),
            Command::FulfilCommitment {
                tenant: tid.clone(),
                commitment: ResourceCommitmentId::new("c-2"),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(fulfil.is_executed());
    match cancel(&mut kernel, BOB, "c-2", 2) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("a fulfilled commitment cannot be cancelled, got {other:?}"),
    }
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 10);
}

// ----------------------------------------------------------------
// Targeting discipline: an offer's target must be a need for
// the same resource; a targeted offer cannot be redirected at
// acceptance; an open offer cannot be accepted against a need
// for a different resource; zero quantities are schema errors.
// ----------------------------------------------------------------
#[test]
fn accept_offer_validates_need_targeting() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    register(&mut kernel, &spec, "tent", "tent");
    register(&mut kernel, &spec, "chair", "chair");
    assert!(post_need(&mut kernel, &spec, BOB, "need-tent", "tent", 5).is_executed());
    assert!(post_need(&mut kernel, &spec, BOB, "need-chair", "chair", 5).is_executed());

    // Posting an offer for tents targeted at the chair need:
    // refused at posting, nothing is created.
    match post_offer(
        &mut kernel,
        &spec,
        BOB,
        "offer-x",
        "tent",
        2,
        Some("need-chair"),
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("need-chair"), "{detail}")
        }
        other => panic!("mismatched target must be refused, got {other:?}"),
    }

    // A targeted offer cannot be redirected at acceptance.
    assert!(post_offer(
        &mut kernel,
        &spec,
        BOB,
        "offer-1",
        "tent",
        3,
        Some("need-tent")
    )
    .is_executed());
    match accept(
        &mut kernel,
        &spec,
        DAVE,
        "c-1",
        "offer-1",
        Some("need-chair"),
        3,
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("targeted"), "{detail}")
        }
        other => panic!("redirected accept must be refused, got {other:?}"),
    }
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 0, "no claim leaked");

    // An open offer cannot be accepted against a need for a
    // different resource.
    assert!(post_offer(&mut kernel, &spec, BOB, "offer-2", "tent", 3, None).is_executed());
    match accept(
        &mut kernel,
        &spec,
        DAVE,
        "c-2",
        "offer-2",
        Some("need-chair"),
        3,
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("cross-resource accept must be refused, got {other:?}"),
    }

    // Zero is a schema error everywhere a quantity is a claim
    // or a target — refused before state is touched.
    let tid = TenantId::new(spec.tenant_id);
    for out in [
        post_need(&mut kernel, &spec, BOB, "need-zero", "tent", 0),
        post_offer(&mut kernel, &spec, BOB, "offer-zero", "tent", 0, None),
        accept(&mut kernel, &spec, DAVE, "c-zero", "offer-2", None, 0),
    ] {
        match out {
            ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
            other => panic!("zero quantity must be a schema denial, got {other:?}"),
        }
    }
    let _ = tid;
}

// ----------------------------------------------------------------
// Hostile: resource acts aimed across a tenant boundary are
// BoundaryViolations, not claims; a person with no resource
// capability is denied at the capability stage; a self-only
// contributor cannot post in another person's name.
// ----------------------------------------------------------------
#[test]
fn resources_respect_boundary_and_capability() {
    let cute = cute_city();
    let neut = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neut)],
    )
    .expect("kernel binds");
    boot_resources(&cute, &mut kernel);
    boot_resources(&neut, &mut kernel);
    add_member(&mut kernel, &cute, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &neut, "mallory", STEWARD);
    add_member(&mut kernel, &neut, "mallory-jr", CONTRIBUTOR);
    register(&mut kernel, &cute, "tent", "tent");
    assert!(post_offer(&mut kernel, &cute, BOB, "offer-1", "tent", 5, None).is_executed());

    // Mallory is a legitimate Steward — in the neutral tenant.
    // The offer she accepts lives in Cute City.
    let out = accept(&mut kernel, &neut, "mallory", "c-x", "offer-1", None, 5);
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new("cute-city"));
            assert_eq!(v.context_tenant, TenantId::new("neutral-community"));
        }
        other => panic!("cross-tenant accept must be a boundary violation, got {other:?}"),
    }
    assert_eq!(
        claimed(&kernel, &cute, "offer-1"),
        0,
        "no quantity moved across the boundary"
    );

    // A need posted in the neutral tenant against Cute City's
    // resource: same violation, from the other side.
    let out = post_need(&mut kernel, &neut, "mallory-jr", "need-x", "tent", 1);
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new("cute-city"));
        }
        other => panic!("cross-tenant need must be a boundary violation, got {other:?}"),
    }

    // A Cute City person with no membership holds no need.post
    // capability at all.
    let tid = TenantId::new(cute.tenant_id);
    exec_ok(
        &mut kernel,
        cute.tenant_id,
        Some(principal(FOUNDER, Some(cute.tenant_id))),
        Command::CreatePerson {
            tenant: tid,
            person: PersonId::new("nobody"),
            display_name: "Nobody".to_string(),
        },
        "create nobody",
    );
    match post_need(&mut kernel, &cute, "nobody", "need-n", "tent", 1) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "need.post")
        }
        other => panic!("capability-less need must be denied, got {other:?}"),
    }

    // Bob's contributor capabilities are self-only: posting a
    // need in Erin's name is a capability denial (the subject
    // rides on the command, and it is not him).
    let out = kernel.execute(
        &request(
            cute.tenant_id,
            Some(principal(BOB, Some(cute.tenant_id))),
            Command::PostNeed {
                tenant: TenantId::new(cute.tenant_id),
                need: ResourceNeedId::new("need-forged"),
                resource: ResourceId::new("tent"),
                quantity: 1,
                person: PersonId::new(ERIN),
            },
        ),
        NOW,
    );
    match out {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "need.post")
        }
        other => panic!("posting for another must be denied, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Observations are records, not totals: recording counts —
// including a count of zero — changes no need, offer, or
// commitment; coverage still derives from commitments alone;
// an observation id is single-use and the record is immutable.
// ----------------------------------------------------------------
#[test]
fn observations_are_records_not_totals() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_resources(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
    add_member(&mut kernel, &spec, DAVE, STEWARD);
    register(&mut kernel, &spec, "tent", "tent");
    assert!(post_need(&mut kernel, &spec, BOB, "need-1", "tent", 10).is_executed());
    assert!(post_offer(
        &mut kernel,
        &spec,
        BOB,
        "offer-1",
        "tent",
        6,
        Some("need-1")
    )
    .is_executed());
    assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-1", None, 6).is_executed());

    let tid = TenantId::new(spec.tenant_id);
    let observe = |kernel: &mut Kernel<MemoryStore>, who: &str, id: &str, qty: u64| {
        kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal(who, Some(spec.tenant_id))),
                Command::RecordObservation {
                    tenant: tid.clone(),
                    observation: InventoryObservationId::new(id),
                    resource: ResourceId::new("tent"),
                    quantity: qty,
                    person: PersonId::new(who),
                },
            ),
            NOW,
        )
    };
    assert!(
        observe(&mut kernel, BOB, "obs-1", 0).is_executed(),
        "zero is a count"
    );
    assert!(observe(&mut kernel, DAVE, "obs-2", 4).is_executed());

    let observations = kernel
        .store()
        .observations_for_resource(&tid, &ResourceId::new("tent"))
        .expect("observations readable");
    assert_eq!(observations.len(), 2);
    assert!(observations.iter().all(|o| o.revision == Revision(1)));
    assert!(observations.iter().any(|o| o.quantity == 0));
    assert!(observations.iter().any(|o| o.quantity == 4));

    // Nothing else moved: the claim stands, coverage is still
    // derived from the commitment record alone — the counts
    // (0 and 4) are evidence about the shed, not edits to the
    // board that never existed.
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 6);
    assert_eq!(coverage(&kernel, &spec, "need-1"), (6, 0));
    assert_eq!(
        commitment(&kernel, &spec, "c-1").state,
        CommitmentState::Active
    );

    match observe(&mut kernel, BOB, "obs-1", 7) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("observation ids are single-use, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// The resources workflow survives an append-log round trip:
// replay reproduces the store digest, the claim included.
// ----------------------------------------------------------------
#[test]
fn resources_survive_append_log_replay() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/p4-resources-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let spec = cute_city();
    let (digest_before, receipts_before) = {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
        boot_resources(&spec, &mut kernel);
        add_member(&mut kernel, &spec, BOB, CONTRIBUTOR);
        add_member(&mut kernel, &spec, DAVE, STEWARD);
        register(&mut kernel, &spec, "tent", "tent");
        assert!(post_need(&mut kernel, &spec, BOB, "need-1", "tent", 10).is_executed());
        assert!(post_offer(
            &mut kernel,
            &spec,
            BOB,
            "offer-1",
            "tent",
            6,
            Some("need-1")
        )
        .is_executed());
        assert!(accept(&mut kernel, &spec, DAVE, "c-1", "offer-1", None, 6).is_executed());
        let fulfil = kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal(BOB, Some(spec.tenant_id))),
                Command::FulfilCommitment {
                    tenant: TenantId::new(spec.tenant_id),
                    commitment: ResourceCommitmentId::new("c-1"),
                    expected_revision: Revision(1),
                },
            ),
            NOW,
        );
        assert!(fulfil.is_executed());
        let receipts = kernel.receipts().expect("receipts");
        assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
        (kernel.store().digest(), receipts.len())
    };
    // Compare the replayed store itself, before any rebind
    // (Phase 3's lesson: bootstrap grants are additive at bind).
    let store = AppendLogStore::open(path.clone()).expect("reopen log");
    assert_eq!(store.digest(), digest_before, "replay is exact");
    let kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("rebind");
    let receipts = kernel.receipts().expect("receipts after replay");
    assert_eq!(receipts.len(), receipts_before);
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
    assert_eq!(claimed(&kernel, &spec, "offer-1"), 6, "the claim replayed");
    assert_eq!(
        commitment(&kernel, &spec, "c-1").state,
        CommitmentState::Fulfilled,
        "the fulfilment replayed"
    );
    assert_eq!(coverage(&kernel, &spec, "need-1"), (6, 6));
    let _ = std::fs::remove_file(&path);
}
