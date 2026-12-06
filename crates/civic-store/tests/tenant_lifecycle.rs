//! Follow-up 5: tenant lifecycle — archival semantics.
//!
//! The claims under test (journal:
//! `docs/conversion-journal/followup-tenant-lifecycle.md`):
//!
//! 1. Archival is a state transition executed through the one
//!    pipeline and receipted (`TenantArchived`), guarded by the
//!    `tenant.archive` capability and an expected revision like
//!    every other transition (ST-06).
//! 2. An archived tenant is frozen: every mutation — content,
//!    lifecycle, and sync bookkeeping alike — is denied with
//!    the typed `DenyReason::TenantArchived`, and the denial is
//!    unreceipted, so the tenant's chain head at archival is
//!    its head forever (until unarchival). An auditor holding
//!    the head from the archive moment verifies the tenant's
//!    export at any later time; a tail-truncated export —
//!    the archive receipt itself cut — fails (HR-2a at tenant
//!    scale).
//! 3. Reads and exports are still served: archival freezes
//!    mutation, not evidence.
//! 4. `UnarchiveTenant` is the one transition out, under the
//!    same capability and revision discipline.
//! 5. Archiving one tenant leaves every other tenant's state
//!    and chain positions untouched.
//! 6. There is no deletion path: no `tenant.delete` action
//!    exists in the kernel's table, and no command variant
//!    removes a tenant. Retirement is archival; the archive
//!    receipt is the tombstone, preserved in the tenant's own
//!    chain.

mod common;

use civic_core::command::{object_type_for_action, KNOWN_ACTIONS};
use civic_core::receipt::{verify_chain_against_head, verify_tenant_export, ChainHead};
use civic_core::tenant::TenantStatus;
use civic_core::{
    Command, DenyReason, ExecutionOutcome, Kernel, MembershipId, PersonId, ReceiptEvent,
    Repository, Revision, SyncEntityKind, TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, memory_kernel, neutral, operator_grant, principal, request,
    TenantSpec, FOUNDER, NOW, OPERATOR, WORKER,
};

/// The §33 fixture configuration, extended with the lifecycle
/// action on the admin role. Tenant creation materialises the
/// founder's grants from the role definitions, so this is the
/// whole provisioning difference.
fn lifecycle_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    let admin = cfg
        .role_definitions
        .iter_mut()
        .find(|r| r.name == spec.admin_role)
        .expect("fixture config defines its admin role");
    admin.capability_actions.push("tenant.archive".to_string());
    cfg
}

fn boot_with<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: TenantId::new(spec.tenant_id),
            configuration: Box::new(lifecycle_config(spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
}

fn boot(spec: &TenantSpec) -> Kernel<MemoryStore> {
    let mut kernel = memory_kernel(spec);
    boot_with(spec, &mut kernel);
    kernel
}

fn create_person<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, person: &str) {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::CreatePerson {
            tenant: TenantId::new(spec.tenant_id),
            person: PersonId::new(person),
            display_name: person.to_string(),
        },
        "create person",
    );
}

fn archive<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    expected: u64,
) -> civic_core::Receipt {
    exec_ok(
        kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::ArchiveTenant {
            tenant: TenantId::new(spec.tenant_id),
            expected_revision: Revision(expected),
        },
        "archive tenant",
    )
}

fn tenant_status<S: Repository>(kernel: &Kernel<S>, spec: &TenantSpec) -> (TenantStatus, u64) {
    let tenant = kernel
        .store()
        .get_tenant(&TenantId::new(spec.tenant_id))
        .expect("tenant read")
        .expect("tenant exists");
    (tenant.status, tenant.revision.0)
}

fn expect_archived_denial(outcome: ExecutionOutcome, what: &str) {
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::TenantArchived),
        "{what}: expected Denied(TenantArchived)"
    );
}

#[test]
fn archive_is_a_receipted_transition_that_seals_the_tenant_chain() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = boot(&spec);
    create_person(&mut kernel, &spec, "dave");
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Active, 1));

    let receipt = archive(&mut kernel, &spec, 1);
    assert_eq!(receipt.event, ReceiptEvent::TenantArchived);
    assert_eq!(receipt.action, "tenant.archive");
    assert_eq!(receipt.tenant, tid);
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Archived, 2));

    // The seal: the export and its head at the archive moment.
    let export = kernel.export_receipts(&tid).expect("export after archival");
    let head_at_archive = ChainHead::of(&export);
    let chain_len = kernel.receipts().expect("chain").len();
    let digest_at_archive = kernel.store().digest();

    // Every class of mutation is denied, typed, and unreceipted:
    // a content mutation, a role mutation, sync bookkeeping,
    // and a second archival.
    let founder = Some(principal(FOUNDER, Some(spec.tenant_id)));
    expect_archived_denial(
        kernel.execute(
            &request(
                spec.tenant_id,
                founder.clone(),
                Command::CreatePerson {
                    tenant: tid.clone(),
                    person: PersonId::new("mallory"),
                    display_name: "mallory".to_string(),
                },
            ),
            NOW,
        ),
        "create person on archived tenant",
    );
    expect_archived_denial(
        kernel.execute(
            &request(
                spec.tenant_id,
                founder.clone(),
                Command::AssignRole {
                    tenant: tid.clone(),
                    membership: MembershipId::new("m-dave"),
                    role: spec.worker_role.to_string(),
                    expected_revision: Revision(1),
                },
            ),
            NOW,
        ),
        "assign role on archived tenant",
    );
    expect_archived_denial(
        kernel.execute(
            &request(
                spec.tenant_id,
                founder.clone(),
                Command::QueueForSync {
                    tenant: tid.clone(),
                    entity_kind: SyncEntityKind::Person,
                    entity_id: "dave".to_string(),
                },
            ),
            NOW,
        ),
        "sync bookkeeping on archived tenant",
    );
    expect_archived_denial(
        kernel.execute(
            &request(
                spec.tenant_id,
                founder,
                Command::ArchiveTenant {
                    tenant: tid.clone(),
                    expected_revision: Revision(2),
                },
            ),
            NOW,
        ),
        "second archival",
    );

    // Nothing moved: no denial receipts, no state change.
    assert_eq!(kernel.receipts().expect("chain").len(), chain_len);
    assert_eq!(kernel.store().digest(), digest_at_archive);
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Archived, 2));

    // The export still verifies — against the full chain, and
    // against the head captured at the archive moment.
    let export_after = kernel.export_receipts(&tid).expect("export after attempts");
    assert_eq!(export_after, export);
    let full = kernel.receipts().expect("chain");
    assert_eq!(verify_tenant_export(&full, &export_after, &tid), Ok(3));
    assert_eq!(
        verify_chain_against_head(&export_after, &head_at_archive),
        Ok(3)
    );

    // HR-2a at tenant scale: cutting the tail — which is the
    // archive receipt itself, the tombstone — is convicted by
    // the independently held head, even though the shortened
    // export remains internally consistent.
    let truncated = &export_after[..export_after.len() - 1];
    assert!(
        verify_chain_against_head(truncated, &head_at_archive).is_err(),
        "tail-truncated export passed against the archive head"
    );
}

#[test]
fn archive_requires_the_lifecycle_capability() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = boot(&spec);

    // The worker holds no grants in this tenant at all; the
    // denial names the missing lifecycle action.
    let outcome = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(WORKER, Some(spec.tenant_id))),
            Command::ArchiveTenant {
                tenant: tid.clone(),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "tenant.archive".to_string()
        })
    );
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Active, 1));

    // An unknown tenant is still stage 1's typed denial —
    // archival did not change resolution.
    let outcome = kernel.execute(
        &request(
            "no-such-tenant",
            Some(principal(FOUNDER, Some("no-such-tenant"))),
            Command::ArchiveTenant {
                tenant: TenantId::new("no-such-tenant"),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert_eq!(outcome, ExecutionOutcome::Denied(DenyReason::UnknownTenant));
    let _ = tid;
}

#[test]
fn archive_with_a_stale_revision_conflicts_and_changes_nothing() {
    let spec = cute_city();
    let mut kernel = boot(&spec);
    let digest_before = kernel.store().digest();

    let outcome = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::ArchiveTenant {
                tenant: TenantId::new(spec.tenant_id),
                expected_revision: Revision(99),
            },
        ),
        NOW,
    );
    match outcome {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 99);
            assert_eq!(c.actual, 1);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Active, 1));
    assert_eq!(kernel.store().digest(), digest_before);
}

#[test]
fn unarchive_is_the_one_way_back_and_is_itself_gated() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let mut kernel = boot(&spec);
    archive(&mut kernel, &spec, 1);

    // The lifecycle capability is required to leave the state,
    // not just to enter it.
    let outcome = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(WORKER, Some(spec.tenant_id))),
            Command::UnarchiveTenant {
                tenant: tid.clone(),
                expected_revision: Revision(2),
            },
        ),
        NOW,
    );
    assert_eq!(
        outcome,
        ExecutionOutcome::Denied(DenyReason::MissingCapability {
            action: "tenant.archive".to_string()
        })
    );

    // A stale revision conflicts; the tenant stays archived.
    let outcome = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::UnarchiveTenant {
                tenant: tid.clone(),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(matches!(outcome, ExecutionOutcome::Conflict(_)));
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Archived, 2));

    // The real transition: receipted, and mutation flows again.
    let receipt = exec_ok(
        &mut kernel,
        spec.tenant_id,
        Some(principal(FOUNDER, Some(spec.tenant_id))),
        Command::UnarchiveTenant {
            tenant: tid.clone(),
            expected_revision: Revision(2),
        },
        "unarchive tenant",
    );
    assert_eq!(receipt.event, ReceiptEvent::TenantUnarchived);
    assert_eq!(tenant_status(&kernel, &spec), (TenantStatus::Active, 3));
    create_person(&mut kernel, &spec, "erin");

    // Unarchiving an active tenant is a typed state denial.
    let outcome = kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(FOUNDER, Some(spec.tenant_id))),
            Command::UnarchiveTenant {
                tenant: tid.clone(),
                expected_revision: Revision(3),
            },
        ),
        NOW,
    );
    match outcome {
        ExecutionOutcome::Denied(DenyReason::InvalidState { entity, .. }) => {
            assert!(
                entity.contains("tenant"),
                "entity names the tenant: {entity}"
            );
        }
        other => panic!("expected Denied(InvalidState), got {other:?}"),
    }
}

#[test]
fn archiving_one_tenant_leaves_the_other_untouched() {
    let a = cute_city();
    let b = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&a), operator_grant(&b)],
    )
    .expect("two-tenant kernel binds");
    boot_with(&a, &mut kernel);
    boot_with(&b, &mut kernel);
    create_person(&mut kernel, &b, "frank");

    let a_tid = TenantId::new(a.tenant_id);
    archive(&mut kernel, &a, 1);
    let a_export = kernel.export_receipts(&a_tid).expect("export a");
    let a_head = ChainHead::of(&a_export);

    // The other tenant keeps working; its chain positions grow
    // the shared chain without touching tenant A's export.
    create_person(&mut kernel, &b, "grace");
    assert_eq!(tenant_status(&kernel, &b), (TenantStatus::Active, 1));
    expect_archived_denial(
        kernel.execute(
            &request(
                a.tenant_id,
                Some(principal(FOUNDER, Some(a.tenant_id))),
                Command::CreatePerson {
                    tenant: a_tid.clone(),
                    person: PersonId::new("mallory"),
                    display_name: "mallory".to_string(),
                },
            ),
            NOW,
        ),
        "mutation on archived tenant A",
    );

    let full = kernel.receipts().expect("chain");
    let a_export_after = kernel.export_receipts(&a_tid).expect("export a again");
    assert_eq!(a_export_after, a_export);
    assert_eq!(
        verify_tenant_export(&full, &a_export_after, &a_tid),
        Ok(a_export.len() as u64)
    );
    // Completeness for a subsequence is the count/head pair
    // itself: `verify_chain_against_head` applies where the
    // export *is* the whole chain (the single-tenant tests
    // above); a tenant subsequence's receipts carry global
    // seqs and prev links into the shared chain, so its
    // internal consistency is `verify_tenant_export`'s
    // question and its completeness is the head's.
    assert_eq!(ChainHead::of(&a_export_after), a_head);
}

#[test]
fn archival_survives_append_log_replay() {
    let spec = cute_city();
    let tid = TenantId::new(spec.tenant_id);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("tenant-lifecycle-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let store = AppendLogStore::open(path.clone()).expect("open log store");
    let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
    boot_with(&spec, &mut kernel);
    create_person(&mut kernel, &spec, "dave");
    archive(&mut kernel, &spec, 1);
    let export = kernel.export_receipts(&tid).expect("export");
    let head = ChainHead::of(&export);
    let digest = kernel.store().digest();
    drop(kernel);

    let replayed = AppendLogStore::open(path.clone()).expect("replay log store");
    assert_eq!(replayed.digest(), digest, "replayed store differs");
    let mut kernel2 = Kernel::bind(replayed, vec![]).expect("replayed store binds");
    assert_eq!(tenant_status(&kernel2, &spec), (TenantStatus::Archived, 2));
    expect_archived_denial(
        kernel2.execute(
            &request(
                spec.tenant_id,
                Some(principal(FOUNDER, Some(spec.tenant_id))),
                Command::CreatePerson {
                    tenant: tid.clone(),
                    person: PersonId::new("mallory"),
                    display_name: "mallory".to_string(),
                },
            ),
            NOW,
        ),
        "mutation on replayed archived tenant",
    );
    let export2 = kernel2.export_receipts(&tid).expect("export after replay");
    assert_eq!(export2, export);
    assert_eq!(verify_chain_against_head(&export2, &head), Ok(3));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn there_is_no_deletion_path() {
    // The kernel's action table is the contract: lifecycle
    // administration exists, deletion does not — under any
    // name. (The design reasoning is the follow-up 5 journal's
    // negative result; this test pins it so a future lane
    // cannot add a deletion action without revisiting it.)
    assert_eq!(object_type_for_action("tenant.archive"), Some("Tenant"));
    assert_eq!(object_type_for_action("tenant.delete"), None);
    assert!(
        KNOWN_ACTIONS
            .iter()
            .all(|(action, _)| !action.contains("delete")),
        "a deletion action entered the kernel's table"
    );
}
