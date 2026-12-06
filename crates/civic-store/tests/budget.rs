//! Phase 12 — usage budgets (ST-08, mission §8).
//!
//! The source's AI helper read its turn caps from a table
//! whose absence it treated as "no usage yet": missing
//! `assistant_usage` → "warns once and runs uncapped"
//! (autopsy F-08). The named test below presents the civic
//! form of that failure — an adapter whose accounting reads
//! error — and proves the conversion: the budget-subject
//! principal's commands come back `Unknown` and mutate
//! nothing, while an unbudgeted human on the same store is
//! entirely unaffected.

mod common;

use civic_core::store::UsageStore;
use civic_core::{
    Command, DenyReason, ExecutionOutcome, Kernel, OrganizationId, PersonId, ProjectId, Revision,
    TenantId, UnknownReason, UsageBudget,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{config_for, neutral, operator_grant, principal, request, FOUNDER, NOW, OPERATOR};

/// The assistant: an automation principal (§8). In this
/// system an automation is a principal with declared
/// capabilities — a Person record the deployment operates —
/// exactly as Phase 6's Notifier was.
const HELPER: &str = "helper";

fn budget(limit: u64, period_seconds: i64, revision: u64) -> UsageBudget {
    UsageBudget {
        tenant: TenantId::new(neutral().tenant_id),
        principal: PersonId::new(HELPER),
        revision: Revision(revision),
        limit,
        period_seconds,
    }
}

/// Tenant + founder (admin) + helper (admin role, so its
/// capability set is not the variable under test) on the
/// given store.
fn setup<S: civic_core::Repository>(kernel: &mut Kernel<S>) {
    let spec = neutral();
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let run = |kernel: &mut Kernel<S>, who: &str, cmd: Command, what: &str| match kernel
        .execute(&request(t, Some(principal(who, Some(t))), cmd), NOW)
    {
        ExecutionOutcome::Executed(_) => {}
        other => panic!("{what}: expected Executed, got {other:?}"),
    };
    match kernel.execute(
        &request(
            t,
            Some(principal(OPERATOR, None)),
            Command::CreateTenant {
                tenant: tid.clone(),
                configuration: Box::new(config_for(&spec)),
                founder: PersonId::new(FOUNDER),
            },
        ),
        NOW,
    ) {
        ExecutionOutcome::Executed(_) => {}
        other => panic!("create tenant: {other:?}"),
    }
    for person in [FOUNDER, HELPER] {
        run(
            kernel,
            FOUNDER,
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
            "create person",
        );
    }
    run(
        kernel,
        FOUNDER,
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
    for (membership, person) in [("m-alice", FOUNDER), ("m-helper", HELPER)] {
        run(
            kernel,
            FOUNDER,
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: civic_core::MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            "grant membership",
        );
    }
    run(
        kernel,
        FOUNDER,
        Command::AssignRole {
            tenant: tid.clone(),
            membership: civic_core::MembershipId::new("m-helper"),
            role: spec.admin_role.to_string(),
            expected_revision: Revision(1),
        },
        "assign helper admin role",
    );
}

fn create_project<S: civic_core::Repository>(
    kernel: &mut Kernel<S>,
    who: &str,
    id: &str,
    now: i64,
) -> ExecutionOutcome {
    let t = neutral().tenant_id;
    kernel.execute(
        &request(
            t,
            Some(principal(who, Some(t))),
            Command::CreateProject {
                tenant: TenantId::new(t),
                project: ProjectId::new(id),
                organization: OrganizationId::new("org-1"),
                name: format!("Project {id}"),
            },
        ),
        now,
    )
}

/// ST-08's named test (SECURITY_TRANSFORMATION): the
/// accounting ledger cannot be read → AI-proposed commands
/// are refused with Unknown and nothing mutates; a human
/// principal on the same failing store is unaffected,
/// because the budget gate reads only the budget surface
/// and only for budget-subject principals.
#[test]
fn missing_usage_ledger_never_authorizes_ai() {
    let spec = neutral();
    let store = MemoryStore::failing_usage_reads("assistant_usage: relation does not exist");
    let mut kernel =
        Kernel::bind(store, vec![operator_grant(&spec)]).expect("failing-usage store binds");
    setup(&mut kernel);
    kernel
        .provision_budget(budget(10, 86_400, 1))
        .expect("budget provisions (budget records still read)");

    let before = kernel.store().digest();
    let outcome = create_project(&mut kernel, HELPER, "p-ai-1", NOW);
    assert!(
        matches!(
            outcome,
            ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(_))
        ),
        "unreadable accounting must be Unknown, got {outcome:?}"
    );
    assert_eq!(
        kernel.store().digest(),
        before,
        "an Unknown verdict must leave the store byte-identical"
    );

    // The human on the same store, same failure: unaffected.
    let human = create_project(&mut kernel, FOUNDER, "p-human-1", NOW);
    assert!(
        human.is_executed(),
        "unbudgeted human must be unaffected by the accounting failure, got {human:?}"
    );
}

/// The cap itself: claims land exactly at the limit, the
/// next command is a typed BudgetExhausted denial (receipted,
/// like every post-resolution denial), and a new window
/// re-opens the budget.
#[test]
fn budget_cap_claims_exactly_at_limit_and_window_rolls_over() {
    let spec = neutral();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("memory store binds");
    setup(&mut kernel);
    kernel
        .provision_budget(budget(2, 86_400, 1))
        .expect("provision");

    assert!(create_project(&mut kernel, HELPER, "p-1", NOW).is_executed());
    assert!(create_project(&mut kernel, HELPER, "p-2", NOW).is_executed());
    let third = create_project(&mut kernel, HELPER, "p-3", NOW);
    assert!(
        matches!(
            third,
            ExecutionOutcome::Denied(DenyReason::BudgetExhausted { limit: 2 })
        ),
        "third command over a limit of 2 must deny BudgetExhausted, got {third:?}"
    );
    let usage = kernel
        .store()
        .get_usage(&TenantId::new(spec.tenant_id), &PersonId::new(HELPER))
        .expect("usage reads")
        .expect("a usage record exists");
    assert_eq!(usage.used, 2, "exactly the limit was claimed, no more");

    // One second before the window ends: still capped.
    let late = create_project(&mut kernel, HELPER, "p-4", NOW + 86_399);
    assert!(matches!(
        late,
        ExecutionOutcome::Denied(DenyReason::BudgetExhausted { .. })
    ));
    // The window rolls: a fresh claim opens a new window.
    let rolled = create_project(&mut kernel, HELPER, "p-4", NOW + 86_400);
    assert!(rolled.is_executed(), "new window must re-open: {rolled:?}");
    let usage = kernel
        .store()
        .get_usage(&TenantId::new(spec.tenant_id), &PersonId::new(HELPER))
        .expect("usage reads")
        .expect("usage record");
    assert_eq!(usage.used, 1);
    assert_eq!(usage.window_start, NOW + 86_400);
}

/// No budget record → no gate. The founder runs well past
/// the helper's limit on the same kernel.
#[test]
fn unbudgeted_principal_is_never_capped() {
    let spec = neutral();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("memory store binds");
    setup(&mut kernel);
    kernel
        .provision_budget(budget(1, 86_400, 1))
        .expect("provision");
    for i in 0..5 {
        let out = create_project(&mut kernel, FOUNDER, &format!("f-{i}"), NOW);
        assert!(out.is_executed(), "founder command {i}: {out:?}");
    }
}

/// Provisioning discipline: a budget that cannot cap is
/// refused (zero limit / zero period — the F-08 shape as
/// configuration), and re-provisioning must name the
/// revision it replaces.
#[test]
fn budget_provisioning_refuses_non_caps_and_stale_revisions() {
    let spec = neutral();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("memory store binds");
    setup(&mut kernel);
    assert!(kernel.provision_budget(budget(0, 86_400, 1)).is_err());
    assert!(kernel.provision_budget(budget(5, 0, 1)).is_err());
    kernel
        .provision_budget(budget(1, 86_400, 1))
        .expect("provision");
    // Stale re-provision (still claiming revision 1).
    assert!(kernel.provision_budget(budget(9, 86_400, 1)).is_err());
    // Correct re-provision raises the cap, and the cap follows.
    kernel
        .provision_budget(budget(3, 86_400, 2))
        .expect("re-provision at revision 2");
    assert!(create_project(&mut kernel, HELPER, "p-1", NOW).is_executed());
    assert!(create_project(&mut kernel, HELPER, "p-2", NOW).is_executed());
    assert!(create_project(&mut kernel, HELPER, "p-3", NOW).is_executed());
    let fourth = create_project(&mut kernel, HELPER, "p-4", NOW);
    assert!(matches!(
        fourth,
        ExecutionOutcome::Denied(DenyReason::BudgetExhausted { limit: 3 })
    ));
}

/// Budgets and accounting survive the append log: replay
/// restores both, and the cap still binds after a restart.
#[test]
fn budget_survives_append_log_replay() {
    let spec = neutral();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("budget-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    {
        let store = AppendLogStore::open(path.clone()).expect("log opens");
        let mut kernel =
            Kernel::bind(store, vec![operator_grant(&spec)]).expect("append-log store binds");
        setup(&mut kernel);
        kernel
            .provision_budget(budget(1, 86_400, 1))
            .expect("provision");
        assert!(create_project(&mut kernel, HELPER, "p-1", NOW).is_executed());
    }
    let store = AppendLogStore::open(path.clone()).expect("log replays");
    let mut kernel =
        Kernel::bind(store, vec![operator_grant(&spec)]).expect("replayed store binds");
    // Note: bind re-records the operator grant (additive, the
    // Phase 3 digest lesson) — what is asserted is behaviour,
    // not a digest comparison against the pre-restart kernel.
    let out = create_project(&mut kernel, HELPER, "p-2", NOW);
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::BudgetExhausted { limit: 1 })
        ),
        "the replayed budget must still cap: {out:?}"
    );
    let _ = std::fs::remove_file(&path);
}
