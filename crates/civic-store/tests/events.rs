//! Phase 3: Events / Schedule / Reservations.
//!
//! The centre of the phase is ST-03: the source's shift-signup
//! capacity race (count occupants, then insert — two concurrent
//! signups could both take the last slot; the source's own fix
//! was an advisory-locked RPC). Here the claim is one command
//! whose capacity check and seat increment happen inside the
//! kernel transaction against the revision read in that same
//! call, and the API surface offers no capacity read to race
//! against. `last_slot_claimed_exactly_once` is the test named
//! in SECURITY_TRANSFORMATION ST-03.

mod common;

use civic_core::store::{OccurrenceStore, ReservationStore};
use civic_core::{
    verify_chain, Command, DenyReason, EventId, ExecutionOutcome, Kernel, MembershipId,
    OccurrenceId, OrganizationId, PersonId, PlaceId, ReceiptEvent, Repository, ReservationId,
    ReservationState, Revision, RoleDefinition, Schedule, ScheduleId, TenantConfiguration,
    TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, memory_kernel, neutral, operator_grant, principal, request,
    TenantSpec, FOUNDER, NOW, OPERATOR,
};
use std::sync::{Arc, Barrier, Mutex};

const ATTENDEE: &str = "Attendee";
const DAY: i64 = 86_400;

/// The shared fixture config, extended for Phase 3: the admin
/// role gains the events actions, and an Attendee role (self-only
/// reservation rights) exists. Configuration differs; the kernel
/// does not.
fn events_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "place.create",
                    "event.create",
                    "schedule.define",
                    "reservation.create",
                    "reservation.cancel",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: ATTENDEE.to_string(),
        capability_actions: vec![
            "reservation.create".to_string(),
            "reservation.cancel".to_string(),
        ],
        any_subject: false,
    });
    cfg
}

/// A booted tenant with founder + organization, on the events
/// configuration.
fn boot_events<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    exec_ok(
        kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(events_config(spec)),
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

/// Add a person whose only power is reserving and cancelling
/// their own reservations.
fn add_reserver<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, person: &str) {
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
        "create reserver",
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
            role: ATTENDEE.to_string(),
            expected_revision: Revision(1),
        },
        "assign attendee role",
    );
}

/// Place + event + a weekly 3-occurrence schedule with the given
/// capacity, all as the founder.
fn make_schedule<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, capacity: Option<u32>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreatePlace {
            tenant: tid.clone(),
            place: PlaceId::new("place-1"),
            name: "Main Hall".to_string(),
        },
        "create place",
    );
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("event-1"),
            title: "Night Market".to_string(),
            place: Some(PlaceId::new("place-1")),
        },
        "create event",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::DefineSchedule {
            tenant: tid,
            schedule: ScheduleId::new("sched-1"),
            event: EventId::new("event-1"),
            first_start: NOW,
            interval_days: 7,
            occurrence_count: 3,
            duration_seconds: 7_200,
            capacity,
        },
        "define schedule",
    );
}

fn occ_id(index: u32) -> OccurrenceId {
    civic_core::occurrence_id(&ScheduleId::new("sched-1"), index)
}

fn reserve<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    reservation: &str,
    occurrence: &OccurrenceId,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::ReserveOccurrence {
                tenant: TenantId::new(spec.tenant_id),
                reservation: ReservationId::new(reservation),
                occurrence: occurrence.clone(),
                person: PersonId::new(who),
            },
        ),
        NOW,
    )
}

fn seats<S: Repository>(kernel: &Kernel<S>, spec: &TenantSpec, occurrence: &OccurrenceId) -> u32 {
    kernel
        .store()
        .get_occurrence(&TenantId::new(spec.tenant_id), occurrence)
        .expect("read occurrence")
        .expect("occurrence exists")
        .seats_taken
}

// ----------------------------------------------------------------
// The end-to-end shape: place -> event -> schedule -> reserve to
// capacity -> typed denial -> cancel frees a seat -> reserve
// again. Occurrence times are the schedule's expansion, exactly.
// ----------------------------------------------------------------
#[test]
fn events_workflow_end_to_end() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, Some(2));
    for r in ["racer-1", "racer-2", "racer-3"] {
        add_reserver(&mut kernel, &spec, r);
    }
    let tid = TenantId::new(spec.tenant_id);

    let occurrences = kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("sched-1"))
        .expect("occurrences readable");
    assert_eq!(occurrences.len(), 3);
    for (i, occ) in occurrences.iter().enumerate() {
        assert_eq!(occ.index, i as u32);
        assert_eq!(occ.starts_at, NOW + i as i64 * 7 * DAY);
        assert_eq!(occ.ends_at, occ.starts_at + 7_200);
        assert_eq!(occ.capacity, Some(2));
        assert_eq!(occ.seats_taken, 0);
        assert_eq!(occ.event, EventId::new("event-1"));
    }

    let occ0 = occ_id(0);
    assert!(reserve(&mut kernel, &spec, "racer-1", "res-1", &occ0).is_executed());
    assert!(reserve(&mut kernel, &spec, "racer-2", "res-2", &occ0).is_executed());
    assert_eq!(seats(&kernel, &spec, &occ0), 2);
    match reserve(&mut kernel, &spec, "racer-3", "res-3", &occ0) {
        ExecutionOutcome::Denied(DenyReason::CapacityExhausted { capacity, .. }) => {
            assert_eq!(capacity, 2)
        }
        other => panic!("third claim on a full occurrence must be denied, got {other:?}"),
    }

    // Cancel frees exactly one seat; the denied racer takes it.
    let out = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal("racer-1", Some(spec.tenant_id))),
            Command::CancelReservation {
                tenant: tid.clone(),
                reservation: ReservationId::new("res-1"),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(out.is_executed(), "cancel: {out:?}");
    assert_eq!(seats(&kernel, &spec, &occ0), 1);
    assert!(reserve(&mut kernel, &spec, "racer-3", "res-3", &occ0).is_executed());
    assert_eq!(seats(&kernel, &spec, &occ0), 2);

    let receipts = kernel.receipts().expect("receipts");
    let reserved = receipts
        .iter()
        .filter(|r| r.event == ReceiptEvent::OccurrenceReserved)
        .count();
    assert_eq!(reserved, 3, "two claims + the post-cancel claim");
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
}

// ----------------------------------------------------------------
// Expansion is a pure function: same schedule value in, same
// occurrences out — and what DefineSchedule materialised is
// exactly that function applied to the defined schedule.
// ----------------------------------------------------------------
#[test]
fn schedule_expansion_is_deterministic() {
    let schedule = Schedule {
        id: ScheduleId::new("sched-x"),
        tenant: TenantId::new("t-1"),
        revision: Revision(1),
        event: EventId::new("event-x"),
        first_start: NOW,
        interval_days: 1,
        occurrence_count: 4,
        duration_seconds: 3_600,
        capacity: Some(5),
    };
    let a = civic_core::expand(&schedule);
    let b = civic_core::expand(&schedule);
    assert_eq!(a, b, "pure function: identical input, identical output");
    assert_eq!(a.len(), 4);
    assert_eq!(a[3].starts_at, NOW + 3 * DAY);
    assert_eq!(a[3].id, civic_core::occurrence_id(&schedule.id, 3));

    // And through the kernel: the materialised set equals expand()
    // of the schedule the command described.
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, Some(2));
    let described = Schedule {
        id: ScheduleId::new("sched-1"),
        tenant: TenantId::new(spec.tenant_id),
        revision: Revision(1),
        event: EventId::new("event-1"),
        first_start: NOW,
        interval_days: 7,
        occurrence_count: 3,
        duration_seconds: 7_200,
        capacity: Some(2),
    };
    let stored = kernel
        .store()
        .occurrences_for_schedule(&TenantId::new(spec.tenant_id), &ScheduleId::new("sched-1"))
        .expect("occurrences readable");
    assert_eq!(stored, civic_core::expand(&described));
}

// ----------------------------------------------------------------
// ST-03, the named test: N principals race for the last seat of
// a capacity-1 occurrence, released on a barrier through the
// full pipeline. Exactly one claim executes; N-1 receive the
// typed CapacityExhausted denial; the chain shows one claim.
// ----------------------------------------------------------------
#[test]
fn last_slot_claimed_exactly_once() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, Some(1));
    let racers: Vec<String> = (0..8).map(|i| format!("racer-{i}")).collect();
    for r in &racers {
        add_reserver(&mut kernel, &spec, r);
    }
    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(racers.len()));
    let occ0 = occ_id(0);

    let handles: Vec<_> = racers
        .iter()
        .enumerate()
        .map(|(i, racer)| {
            let kernel = Arc::clone(&kernel);
            let barrier = Arc::clone(&barrier);
            let occ = occ0.clone();
            let racer = racer.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let req = request(
                    "cute-city",
                    Some(principal(&racer, Some("cute-city"))),
                    Command::ReserveOccurrence {
                        tenant: TenantId::new("cute-city"),
                        reservation: ReservationId::new(format!("res-race-{i}")),
                        occurrence: occ,
                        person: PersonId::new(racer),
                    },
                );
                kernel.lock().expect("kernel lock").execute(&req, NOW)
            })
        })
        .collect();
    let outcomes: Vec<ExecutionOutcome> = handles
        .into_iter()
        .map(|h| h.join().expect("racer thread"))
        .collect();

    let executed = outcomes.iter().filter(|o| o.is_executed()).count();
    assert_eq!(executed, 1, "exactly one claim may land: {outcomes:?}");
    let denied = outcomes
        .iter()
        .filter(|o| {
            matches!(
                o,
                ExecutionOutcome::Denied(DenyReason::CapacityExhausted { capacity: 1, .. })
            )
        })
        .count();
    assert_eq!(denied, 7, "every loser gets the typed denial: {outcomes:?}");

    let kernel = kernel.lock().expect("kernel lock");
    let tid = TenantId::new("cute-city");
    let occ = kernel
        .store()
        .get_occurrence(&tid, &occ0)
        .expect("read occurrence")
        .expect("occurrence exists");
    assert_eq!(occ.seats_taken, 1, "the seat was claimed exactly once");
    let held = kernel
        .store()
        .reservations_for_occurrence(&tid, &occ0)
        .expect("reservations readable")
        .into_iter()
        .filter(|r| r.state == ReservationState::Held)
        .count();
    assert_eq!(held, 1, "exactly one live hold exists");
    let receipts = kernel.receipts().expect("receipts");
    let claims = receipts
        .iter()
        .filter(|r| r.event == ReceiptEvent::OccurrenceReserved)
        .count();
    assert_eq!(claims, 1, "the chain shows one claim");
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
}

// ----------------------------------------------------------------
// The same race at capacity 3 with 10 racers: exactly 3 claims
// land, 7 typed denials, no oversell.
// ----------------------------------------------------------------
#[test]
fn capacity_never_oversells_under_race() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, Some(3));
    let racers: Vec<String> = (0..10).map(|i| format!("racer-{i}")).collect();
    for r in &racers {
        add_reserver(&mut kernel, &spec, r);
    }
    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(racers.len()));
    let occ0 = occ_id(0);

    let handles: Vec<_> = racers
        .iter()
        .enumerate()
        .map(|(i, racer)| {
            let kernel = Arc::clone(&kernel);
            let barrier = Arc::clone(&barrier);
            let occ = occ0.clone();
            let racer = racer.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let req = request(
                    "cute-city",
                    Some(principal(&racer, Some("cute-city"))),
                    Command::ReserveOccurrence {
                        tenant: TenantId::new("cute-city"),
                        reservation: ReservationId::new(format!("res-race-{i}")),
                        occurrence: occ,
                        person: PersonId::new(racer),
                    },
                );
                kernel.lock().expect("kernel lock").execute(&req, NOW)
            })
        })
        .collect();
    let outcomes: Vec<ExecutionOutcome> = handles
        .into_iter()
        .map(|h| h.join().expect("racer thread"))
        .collect();

    assert_eq!(
        outcomes.iter().filter(|o| o.is_executed()).count(),
        3,
        "exactly capacity-many claims land: {outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| matches!(
                o,
                ExecutionOutcome::Denied(DenyReason::CapacityExhausted { .. })
            ))
            .count(),
        7
    );
    let kernel = kernel.lock().expect("kernel lock");
    assert_eq!(seats(&kernel, &spec, &occ0), 3, "no oversell");
    let receipts = kernel.receipts().expect("receipts");
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
}

// ----------------------------------------------------------------
// Cancel releases the seat; a cancelled hold does not block its
// holder from reserving again; a second cancel is denied by
// state.
// ----------------------------------------------------------------
#[test]
fn cancel_releases_the_seat_and_the_holder_may_return() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, Some(1));
    add_reserver(&mut kernel, &spec, "racer-1");
    add_reserver(&mut kernel, &spec, "racer-2");
    let tid = TenantId::new(spec.tenant_id);
    let occ0 = occ_id(0);

    assert!(reserve(&mut kernel, &spec, "racer-1", "res-1", &occ0).is_executed());
    match reserve(&mut kernel, &spec, "racer-2", "res-2", &occ0) {
        ExecutionOutcome::Denied(DenyReason::CapacityExhausted { .. }) => {}
        other => panic!("full occurrence must deny, got {other:?}"),
    }
    let cancel = |kernel: &mut Kernel<MemoryStore>, rev: u64| {
        kernel.execute(
            &request(
                spec.tenant_id,
                Some(principal("racer-1", Some(spec.tenant_id))),
                Command::CancelReservation {
                    tenant: tid.clone(),
                    reservation: ReservationId::new("res-1"),
                    expected_revision: Revision(rev),
                },
            ),
            NOW,
        )
    };
    assert!(cancel(&mut kernel, 1).is_executed());
    assert_eq!(seats(&kernel, &spec, &occ0), 0);
    // The cancelled reservation is terminal: cancelling again is
    // a state denial, not a second seat release.
    match cancel(&mut kernel, 2) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("double cancel must be denied, got {other:?}"),
    }
    assert_eq!(seats(&kernel, &spec, &occ0), 0, "no phantom release");
    // The same holder may return under a new reservation id.
    assert!(reserve(&mut kernel, &spec, "racer-1", "res-1b", &occ0).is_executed());
    assert_eq!(seats(&kernel, &spec, &occ0), 1);
}

// ----------------------------------------------------------------
// One live hold per person per occurrence — even uncapped, a
// second hold by the same person is a state denial, and a
// reservation id cannot be reused.
// ----------------------------------------------------------------
#[test]
fn duplicate_hold_is_denied() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, None);
    add_reserver(&mut kernel, &spec, "racer-1");
    add_reserver(&mut kernel, &spec, "racer-2");
    let occ0 = occ_id(0);
    let occ1 = occ_id(1);

    assert!(reserve(&mut kernel, &spec, "racer-1", "res-a", &occ0).is_executed());
    match reserve(&mut kernel, &spec, "racer-1", "res-b", &occ0) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { detail, .. }) => {
            assert!(detail.contains("already holds"), "{detail}")
        }
        other => panic!("duplicate hold must be denied, got {other:?}"),
    }
    assert_eq!(seats(&kernel, &spec, &occ0), 1, "no second seat taken");
    // A different occurrence is a different hold — allowed.
    assert!(reserve(&mut kernel, &spec, "racer-1", "res-b", &occ1).is_executed());
    // But the reservation id itself is single-use.
    match reserve(&mut kernel, &spec, "racer-2", "res-a", &occ1) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("reservation id reuse must be denied, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Uncapped occurrences admit everyone; seats_taken still counts
// the holds (the count is the record, not a gate).
// ----------------------------------------------------------------
#[test]
fn uncapped_occurrence_admits_everyone() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    make_schedule(&mut kernel, &spec, None);
    let occ0 = occ_id(0);
    for i in 0..5 {
        let racer = format!("racer-{i}");
        add_reserver(&mut kernel, &spec, &racer);
        let out = reserve(&mut kernel, &spec, &racer, &format!("res-{i}"), &occ0);
        assert!(out.is_executed(), "uncapped claim {i}: {out:?}");
    }
    assert_eq!(seats(&kernel, &spec, &occ0), 5);
}

// ----------------------------------------------------------------
// Hostile: a reservation aimed across a tenant boundary is a
// BoundaryViolation, not a claim; a person with no reservation
// capability is denied at the capability stage.
// ----------------------------------------------------------------
#[test]
fn reservation_respects_boundary_and_capability() {
    let cute = cute_city();
    let neut = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neut)],
    )
    .expect("kernel binds");
    boot_events(&cute, &mut kernel);
    make_schedule(&mut kernel, &cute, Some(1));
    boot_events(&neut, &mut kernel);
    add_reserver(&mut kernel, &neut, "mallory");

    // Mallory is a legitimate Attendee — in the neutral tenant.
    // The occurrence she names lives in Cute City.
    let out = reserve(&mut kernel, &neut, "mallory", "res-x", &occ_id(0));
    match out {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new("cute-city"));
            assert_eq!(v.context_tenant, TenantId::new("neutral-community"));
        }
        other => panic!("cross-tenant claim must be a boundary violation, got {other:?}"),
    }
    assert_eq!(
        seats(&kernel, &cute, &occ_id(0)),
        0,
        "no seat moved across the boundary"
    );

    // A Cute City person with no membership and no role holds no
    // reservation capability at all.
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
    match reserve(&mut kernel, &cute, "nobody", "res-n", &occ_id(0)) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "reservation.create")
        }
        other => panic!("capability-less claim must be denied, got {other:?}"),
    }
}

// ----------------------------------------------------------------
// Schema guards on DefineSchedule: a schedule that cannot mean
// anything is refused before state is touched.
// ----------------------------------------------------------------
#[test]
fn define_schedule_schema_guards() {
    let spec = cute_city();
    let mut kernel = memory_kernel(&spec);
    boot_events(&spec, &mut kernel);
    let tid = TenantId::new(spec.tenant_id);
    let alice = Some(principal(FOUNDER, Some(spec.tenant_id)));
    exec_ok(
        &mut kernel,
        spec.tenant_id,
        alice.clone(),
        Command::CreateEvent {
            tenant: tid.clone(),
            event: EventId::new("event-1"),
            title: "Guards".to_string(),
            place: None,
        },
        "create event",
    );
    let attempt = |kernel: &mut Kernel<MemoryStore>,
                   id: &str,
                   count: u32,
                   interval: u32,
                   duration: i64,
                   capacity: Option<u32>| {
        kernel.execute(
            &request(
                spec.tenant_id,
                alice.clone(),
                Command::DefineSchedule {
                    tenant: tid.clone(),
                    schedule: ScheduleId::new(id),
                    event: EventId::new("event-1"),
                    first_start: NOW,
                    interval_days: interval,
                    occurrence_count: count,
                    duration_seconds: duration,
                    capacity,
                },
            ),
            NOW,
        )
    };
    for (id, count, interval, duration, capacity) in [
        ("s-zero-count", 0, 7, 7_200, None),
        ("s-zero-interval", 3, 0, 7_200, None),
        ("s-zero-duration", 3, 7, 0, None),
        ("s-zero-capacity", 3, 7, 7_200, Some(0)),
    ] {
        match attempt(&mut kernel, id, count, interval, duration, capacity) {
            ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
            other => panic!("{id}: expected SchemaInvalid denial, got {other:?}"),
        }
    }
    // Nothing was materialised by the refused definitions.
    let stored = kernel
        .store()
        .occurrences_for_schedule(&tid, &ScheduleId::new("s-zero-count"))
        .expect("readable");
    assert!(stored.is_empty());
}

// ----------------------------------------------------------------
// The events workflow survives an append-log round trip: replay
// reproduces the store digest, seats included.
// ----------------------------------------------------------------
#[test]
fn events_survive_append_log_replay() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/p3-events-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let spec = cute_city();
    let (digest_before, receipts_before) = {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
        boot_events(&spec, &mut kernel);
        make_schedule(&mut kernel, &spec, Some(2));
        add_reserver(&mut kernel, &spec, "racer-1");
        assert!(reserve(&mut kernel, &spec, "racer-1", "res-1", &occ_id(0)).is_executed());
        let receipts = kernel.receipts().expect("receipts");
        assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
        (kernel.store().digest(), receipts.len())
    };
    // Compare the replayed store itself, before any rebind:
    // binding records the deployment's bootstrap grants additively
    // (Phase 1 semantics), so a post-bind digest would count the
    // operator grant twice and prove nothing about replay.
    let store = AppendLogStore::open(path.clone()).expect("reopen log");
    assert_eq!(store.digest(), digest_before, "replay is exact");
    let kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("rebind");
    let receipts = kernel.receipts().expect("receipts after replay");
    assert_eq!(receipts.len(), receipts_before);
    assert_eq!(verify_chain(&receipts), Ok(receipts.len() as u64));
    assert_eq!(seats(&kernel, &spec, &occ_id(0)), 1, "the claim replayed");
    let _ = std::fs::remove_file(&path);
}
