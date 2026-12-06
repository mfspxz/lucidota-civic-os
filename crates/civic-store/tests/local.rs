//! Phase 9 — the Local Pals deployment (§31-C) at kernel
//! level, and the sync-posture vocabulary (§12).
//!
//! The deployment claims proven here:
//!
//! - ONE tenant on ONE machine, kernel over the append-log
//!   store as the durable source of truth: the §33 slice plus
//!   a mixed command stream (Phases 3/4/6/7 machinery) runs,
//!   the process state is dropped, the log replays, and the
//!   replayed store is digest-identical with an identical,
//!   verifying receipt chain.
//! - Offline is the normal state: nothing in the command path
//!   reaches a network — the kernel has no network surface at
//!   all — and the deployment's one tenant is all it can name;
//!   any other tenant is stage-1 `UnknownTenant` (hosted-side
//!   proof in civic-host/tests/local.rs).
//! - Posture is vocabulary + transitions-by-command: the
//!   transition table is total and explicit, `Synced` /
//!   `Conflicted` have no incoming edge a local command can
//!   drive (§12: a local node may not call its own state
//!   globally confirmed), posture changes are receipted, and
//!   a posture record survives replay like any other state.

mod common;

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    verify_chain, BoundaryViolation, Command, ContentSection, DenyReason, EventId,
    ExecutionOutcome, Kernel, MessageId, OccurrenceId, PersonId, PlaceId, ReadOutcome,
    ReservationId, ResourceId, ResourceOfferId, Revision, ScheduleId, SyncEntityKind, SyncState,
    TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    expected_chain, local, principal, request, run_slice, FOUNDER, NOW, OPERATOR, WORKER,
};
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

fn grant(person: &str, action: &str, object_type: &str) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new("local-pals"),
        person: PersonId::new(person),
        capability: Capability {
            action: action.to_string(),
            object_type: object_type.to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new("local-pals"),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

/// Direct grants for the founder covering the mixed stream and
/// the sync commands — deployment bootstrap data, the same
/// standing as the operator's `tenant.create` grant.
fn founder_grants() -> Vec<CapabilityGrant> {
    [
        ("place.create", "Place"),
        ("event.create", "Event"),
        ("schedule.define", "Schedule"),
        ("reservation.create", "Reservation"),
        ("resource.register", "Resource"),
        ("offer.post", "ResourceOffer"),
        ("offer.accept", "ResourceOffer"),
        ("content.create", "ContentDocument"),
        ("content.publish", "ContentDocument"),
        ("message.send", "Message"),
        ("sync.queue", "SyncRecord"),
        ("sync.withdraw", "SyncRecord"),
    ]
    .iter()
    .map(|(a, t)| grant(FOUNDER, a, t))
    .collect()
}

fn local_kernel<S: civic_core::Repository>(store: S) -> Kernel<S> {
    let spec = local();
    let mut grants = vec![common::operator_grant(&spec)];
    grants.extend(founder_grants());
    Kernel::bind(store, grants).expect("local kernel binds")
}

fn alice() -> Option<civic_core::AuthenticatedPrincipal> {
    Some(principal(FOUNDER, Some("local-pals")))
}

fn exec_ok<S: civic_core::Repository>(
    kernel: &mut Kernel<S>,
    cmd: Command,
    what: &str,
) -> civic_core::Receipt {
    match kernel.execute(&request("local-pals", alice(), cmd), NOW) {
        ExecutionOutcome::Executed(r) => r,
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

/// A mixed stream across the phase machinery, run after the
/// slice: events + reservations (Phase 3), resources (Phase
/// 4), a message (Phase 6), a published document (Phase 7),
/// and one posture declaration (Phase 9). Returns the number
/// of commands executed.
fn run_mixed_stream<S: civic_core::Repository>(kernel: &mut Kernel<S>) -> usize {
    let tid = TenantId::new("local-pals");
    let mut n = 0;
    let mut run = |kernel: &mut Kernel<S>, cmd: Command, what: &str| {
        exec_ok(kernel, cmd, what);
        n += 1;
    };
    run(
        kernel,
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("place-1"),
            name: "The Hall".to_string(),
        },
        "create place",
    );
    run(
        kernel,
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("event-1"),
            title: "Cleanup Day".to_string(),
            place: Some(PlaceId::new("place-1")),
        },
        "create event",
    );
    run(
        kernel,
        Command::DefineSchedule {
            tenant: tid.clone(),
            schedule: ScheduleId::new("sched-1"),
            event: EventId::new("event-1"),
            first_start: NOW + 86_400,
            interval_days: 7,
            occurrence_count: 2,
            duration_seconds: 3600,
            capacity: Some(2),
        },
        "define schedule",
    );
    run(
        kernel,
        Command::ReserveOccurrence {
            tenant: tid.clone(),
            reservation: ReservationId::new("res-1"),
            occurrence: OccurrenceId::new("sched-1#occ-0"),
            person: PersonId::new(FOUNDER),
        },
        "reserve occurrence",
    );
    run(
        kernel,
        Command::RegisterResource {
            tenant: tid.clone(),
            resource: ResourceId::new("tents"),
            name: "Tents".to_string(),
            unit: "tent".to_string(),
        },
        "register resource",
    );
    run(
        kernel,
        Command::PostOffer {
            tenant: tid.clone(),
            offer: ResourceOfferId::new("offer-1"),
            resource: ResourceId::new("tents"),
            quantity: 4,
            person: PersonId::new(FOUNDER),
            need: None,
        },
        "post offer",
    );
    run(
        kernel,
        Command::AcceptOffer {
            tenant: tid.clone(),
            commitment: civic_core::ResourceCommitmentId::new("commitment-1"),
            offer: ResourceOfferId::new("offer-1"),
            need: None,
            quantity: 2,
        },
        "accept offer",
    );
    run(
        kernel,
        Command::CreateDocument {
            tenant: tid.clone(),
            document: civic_core::ContentDocumentId::new("doc-1"),
            kind: "page".to_string(),
            title: "Welcome".to_string(),
            author: PersonId::new(FOUNDER),
            sections: vec![ContentSection {
                key: "intro".to_string(),
                heading: "Welcome".to_string(),
                body: "The hall is ours on Saturdays.".to_string(),
            }],
        },
        "create document",
    );
    run(
        kernel,
        Command::PublishDocument {
            tenant: tid.clone(),
            document: civic_core::ContentDocumentId::new("doc-1"),
            content_revision: 1,
            expected_revision: Revision(1),
        },
        "publish document",
    );
    run(
        kernel,
        Command::SendMessage {
            tenant: tid.clone(),
            message: MessageId::new("msg-1"),
            sender: PersonId::new(FOUNDER),
            recipients: vec![PersonId::new(WORKER)],
            subject: String::new(),
            body: "Cleanup is Saturday.".to_string(),
        },
        "send message",
    );
    run(
        kernel,
        Command::QueueForSync {
            tenant: tid.clone(),
            entity_kind: SyncEntityKind::WorkOrder,
            entity_id: "wo-1".to_string(),
        },
        "queue work order for sync",
    );
    n
}

fn log_path(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn local_pals_restart_replays_mixed_stream_digest_equal() {
    let spec = local();
    let path = log_path("local-restart");
    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel = local_kernel(store);

    let events = run_slice(&spec, &mut kernel);
    assert_eq!(events, expected_chain(), "slice chain under Local Pals");
    let mixed = run_mixed_stream(&mut kernel);
    let total = 16 + mixed as u64;

    let receipts_before = kernel.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts_before), Ok(total));
    let digest_before = kernel.store().digest();
    // The posture declaration is part of the state that must
    // survive: check it before the drop.
    assert_eq!(
        kernel.sync_state(
            &TenantId::new("local-pals"),
            SyncEntityKind::WorkOrder,
            "wo-1",
            alice().as_ref(),
        ),
        ReadOutcome::Granted(SyncState::PendingSync)
    );
    drop(kernel);

    // Replay: compare the replayed STORE (not a rebound
    // kernel — bootstrap grants are additive at bind, the
    // Phase 3 lesson) against the live store's digest.
    let replayed = AppendLogStore::open(path.clone()).expect("replay log store");
    assert_eq!(
        replayed.digest(),
        digest_before,
        "replayed store differs from the live store"
    );
    let mut kernel2 = Kernel::bind(replayed, vec![]).expect("replayed store binds");
    let receipts_after = kernel2.receipts().expect("receipts readable after replay");
    assert_eq!(receipts_after, receipts_before, "receipt chain changed");
    assert_eq!(verify_chain(&receipts_after), Ok(total));
    assert_eq!(
        kernel2.sync_state(
            &TenantId::new("local-pals"),
            SyncEntityKind::WorkOrder,
            "wo-1",
            alice().as_ref(),
        ),
        ReadOutcome::Granted(SyncState::PendingSync),
        "posture did not survive replay"
    );
    // And the restarted deployment is live, not a museum: the
    // chain continues from where it left off.
    exec_ok(
        &mut kernel2,
        Command::CreatePlace {
            tenant: TenantId::new("local-pals"),
            place: PlaceId::new("place-2"),
            name: "The Yard".to_string(),
        },
        "post-restart place",
    );
    let receipts_final = kernel2.receipts().expect("receipts readable");
    assert_eq!(verify_chain(&receipts_final), Ok(total + 1));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sync_posture_moves_only_by_command_through_the_table() {
    let spec = local();
    let mut kernel = local_kernel(MemoryStore::new());
    run_slice(&spec, &mut kernel);
    let tid = TenantId::new("local-pals");
    let posture = |kernel: &Kernel<MemoryStore>| {
        kernel.sync_state(&tid, SyncEntityKind::WorkOrder, "wo-1", alice().as_ref())
    };

    // Absence of a record IS LocalOnly.
    assert_eq!(posture(&kernel), ReadOutcome::Granted(SyncState::LocalOnly));

    // LocalOnly -> LocalOnly is not an edge: withdrawing what
    // was never queued is a typed InvalidState, receipted.
    let out = kernel.execute(
        &request(
            "local-pals",
            alice(),
            Command::WithdrawFromSync {
                tenant: tid.clone(),
                entity_kind: SyncEntityKind::WorkOrder,
                entity_id: "wo-1".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "withdraw from LocalOnly: {out:?}"
    );

    // Queue: LocalOnly -> PendingSync, receipted as its own
    // event with the transition in the detail.
    let receipt = exec_ok(
        &mut kernel,
        Command::QueueForSync {
            tenant: tid.clone(),
            entity_kind: SyncEntityKind::WorkOrder,
            entity_id: "wo-1".to_string(),
        },
        "queue for sync",
    );
    assert_eq!(receipt.event, civic_core::ReceiptEvent::SyncQueued);
    assert!(receipt.detail.contains("from=LocalOnly to=PendingSync"));
    assert_eq!(
        posture(&kernel),
        ReadOutcome::Granted(SyncState::PendingSync)
    );

    // PendingSync -> PendingSync is not an edge either.
    let out = kernel.execute(
        &request(
            "local-pals",
            alice(),
            Command::QueueForSync {
                tenant: tid.clone(),
                entity_kind: SyncEntityKind::WorkOrder,
                entity_id: "wo-1".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "re-queue: {out:?}"
    );

    // Withdraw: PendingSync -> LocalOnly.
    let receipt = exec_ok(
        &mut kernel,
        Command::WithdrawFromSync {
            tenant: tid.clone(),
            entity_kind: SyncEntityKind::WorkOrder,
            entity_id: "wo-1".to_string(),
        },
        "withdraw from sync",
    );
    assert_eq!(receipt.event, civic_core::ReceiptEvent::SyncWithdrawn);
    assert_eq!(posture(&kernel), ReadOutcome::Granted(SyncState::LocalOnly));

    // Posture for a phantom is refused: the entity must exist.
    let out = kernel.execute(
        &request(
            "local-pals",
            alice(),
            Command::QueueForSync {
                tenant: tid.clone(),
                entity_kind: SyncEntityKind::WorkOrder,
                entity_id: "wo-nope".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::NotFound { .. })),
        "queue a phantom: {out:?}"
    );
    assert_eq!(
        kernel.sync_state(&tid, SyncEntityKind::WorkOrder, "wo-nope", alice().as_ref()),
        ReadOutcome::Denied(DenyReason::NotFound {
            entity: "WorkOrder wo-nope".to_string()
        })
    );

    // The posture commands are capability-gated like every
    // other mutation: the worker holds no sync capability.
    let out = kernel.execute(
        &request(
            "local-pals",
            Some(principal(WORKER, Some("local-pals"))),
            Command::QueueForSync {
                tenant: tid.clone(),
                entity_kind: SyncEntityKind::WorkOrder,
                entity_id: "wo-1".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "sync.queue".to_string()
        })
    );
    assert_eq!(posture(&kernel), ReadOutcome::Granted(SyncState::LocalOnly));

    // The posture question needs an authenticated, tenant-
    // bound principal, like every kernel question.
    assert_eq!(
        kernel.sync_state(&tid, SyncEntityKind::WorkOrder, "wo-1", None),
        ReadOutcome::Denied(DenyReason::Unauthenticated)
    );
    assert_eq!(
        kernel.sync_state(
            &tid,
            SyncEntityKind::WorkOrder,
            "wo-1",
            Some(principal(FOUNDER, Some("neutral-community"))).as_ref(),
        ),
        ReadOutcome::Denied(DenyReason::PrincipalBoundElsewhere)
    );
}

#[test]
fn sync_posture_respects_the_tenant_boundary() {
    // Two tenants in one store; the neutral founder holds the
    // sync capability in NEUTRAL (so the pipeline reaches the
    // kernel-authorization stage) and names local's work
    // order: a boundary violation, not a queue entry.
    let local_spec = local();
    let neutral_spec = common::neutral();
    let mut grants = vec![
        common::operator_grant(&local_spec),
        common::operator_grant(&neutral_spec),
    ];
    grants.extend(founder_grants());
    grants.push(CapabilityGrant {
        tenant: TenantId::new("neutral-community"),
        person: PersonId::new(FOUNDER),
        capability: Capability {
            action: "sync.queue".to_string(),
            object_type: "SyncRecord".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new("neutral-community"),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    });
    let mut kernel = Kernel::bind(MemoryStore::new(), grants).expect("kernel binds");
    run_slice(&local_spec, &mut kernel);
    // Neutral exists (its founder can act there) but holds no
    // work orders.
    common::exec_ok(
        &mut kernel,
        "neutral-community",
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: TenantId::new("neutral-community"),
            configuration: Box::new(common::config_for(&neutral_spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create neutral tenant",
    );

    let out = kernel.execute(
        &request(
            "neutral-community",
            Some(principal(FOUNDER, Some("neutral-community"))),
            Command::QueueForSync {
                tenant: TenantId::new("neutral-community"),
                entity_kind: SyncEntityKind::WorkOrder,
                entity_id: "wo-1".to_string(),
            },
        ),
        NOW,
    );
    assert_eq!(
        out,
        ExecutionOutcome::BoundaryViolation(BoundaryViolation {
            entity: "WorkOrder wo-1".to_string(),
            entity_tenant: TenantId::new("local-pals"),
            context_tenant: TenantId::new("neutral-community"),
        })
    );
    // The posture question answers the same way across the
    // boundary.
    assert_eq!(
        kernel.sync_state(
            &TenantId::new("neutral-community"),
            SyncEntityKind::WorkOrder,
            "wo-1",
            Some(principal(FOUNDER, Some("neutral-community"))).as_ref(),
        ),
        ReadOutcome::BoundaryViolation(BoundaryViolation {
            entity: "WorkOrder wo-1".to_string(),
            entity_tenant: TenantId::new("local-pals"),
            context_tenant: TenantId::new("neutral-community"),
        })
    );
    // And local's posture was not touched by the attempt.
    assert_eq!(
        kernel.sync_state(
            &TenantId::new("local-pals"),
            SyncEntityKind::WorkOrder,
            "wo-1",
            alice().as_ref(),
        ),
        ReadOutcome::Granted(SyncState::LocalOnly)
    );
}

#[test]
fn sync_transition_table_is_total_and_honest() {
    use SyncState::*;
    // The eight legal edges.
    for (from, to) in [
        (LocalOnly, PendingSync),
        (PendingSync, LocalOnly),
        (PendingSync, Synced),
        (PendingSync, Conflicted),
        (Synced, PendingSync),
        (Synced, Conflicted),
        (Conflicted, PendingSync),
        (Conflicted, LocalOnly),
    ] {
        assert!(
            from.can_transition_to(to),
            "{from:?} -> {to:?} must be legal"
        );
    }
    // Everything else is refused — including every self-loop.
    for from in [LocalOnly, PendingSync, Synced, Conflicted] {
        for to in [LocalOnly, PendingSync, Synced, Conflicted] {
            if from == to {
                assert!(!from.can_transition_to(to), "no self-transition {from:?}");
            }
        }
    }
    // §12's honesty rule, as table entries: from LocalOnly
    // there is NO edge to Synced or Conflicted — a local node
    // cannot declare its own state globally confirmed or
    // globally contested; both arrive only via a peer
    // (Phase 10), out of PendingSync.
    assert!(!LocalOnly.can_transition_to(Synced));
    assert!(!LocalOnly.can_transition_to(Conflicted));
    assert!(!Synced.can_transition_to(LocalOnly));
    assert!(!Conflicted.can_transition_to(Synced));
}
