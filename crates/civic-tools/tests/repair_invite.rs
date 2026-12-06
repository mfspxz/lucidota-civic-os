//! The invite crash-window repair, proven end-to-end
//! against the real `civic` binary (follow-up 10 to the
//! §27 CLI lane, whose journal named this state: a process
//! dying between invite's `CreatePerson` and its config
//! write leaves a person on the chain with no binding;
//! re-running invite there surfaces the kernel's
//! AlreadyExists denial and writes no binding — the repair
//! was undesigned).
//!
//! - `repair_completes_a_crashed_invite_and_the_pal_can_work`
//!   — the crash state is constructed directly (invite's
//!   receipted half, then the process "dies"), plain invite
//!   is shown refusing there, `civic repair-invite` then
//!   provisions exactly one binding + one credential, the
//!   chain is untouched by the repair, and the repaired pal
//!   authenticates with the repaired credential through the
//!   §33-style slice (accept + complete), the whole chain
//!   verifying in order.
//! - `repair_refuses_the_bound_and_changes_nothing` — a
//!   person who already has a binding (a healthy invite, or
//!   a repair already done) is refused; running repair
//!   twice repairs once; configuration and log stay
//!   byte-identical across every refusal.
//! - `repair_refuses_a_person_who_was_never_created` — no
//!   `PersonCreated` receipt, no binding: repair completes
//!   invitations that happened, it cannot create a person.
//! - `repair_refuses_when_the_on_record_binding_disagrees`
//!   — a different binding already on record in the store
//!   under the repair's id is a disagreement to surface,
//!   never an overwrite.
//! - `repair_without_a_deployment_refuses` — no silent
//!   creation of state by the repair path.

use civic_core::store::{IdentityBindingStore, ReceiptStore};
use civic_core::{
    verify_chain, AssignmentId, Command, ExecutionOutcome, IdentityBinding, MembershipId,
    OrganizationId, PersonId, ProjectId, ReceiptEvent, Revision, TenantId, WorkOrderId,
};
use civic_host::http::HttpRequest;
use civic_host::{Host, HostConfig};
use civic_store::AppendLogStore;
use std::path::PathBuf;
use std::process::Output;

const NOW: i64 = 1_800_000_000;
const TENANT: &str = "local-pals";
const FOUNDER: &str = "alice";
const WORKER: &str = "bob";
const VERIFIER: &str = "carol";

fn test_dir(name: &str) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scratch/test-logs")
        .join(format!("repair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn civic(dir: &std::path::Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_civic"))
        .args(args)
        .arg("--dir")
        .arg(dir)
        .output()
        .expect("civic binary runs")
}

fn init(dir: &std::path::Path) {
    let out = civic(dir, &["init", "--name", "Alice"]);
    assert!(
        out.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn read_config(dir: &std::path::Path) -> HostConfig {
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config readable");
    serde_json::from_str(&text).expect("config parses as HostConfig")
}

fn open_host(dir: &std::path::Path) -> Host<AppendLogStore> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    Host::start(store, read_config(dir)).expect("deployment starts")
}

fn token_for(dir: &std::path::Path, person: &str) -> String {
    read_config(dir)
        .credentials
        .iter()
        .find(|c| c.binding == format!("bind-{person}"))
        .map(|c| c.token.clone())
        .expect("credential exists")
}

fn post_in(
    dir: &std::path::Path,
    host: &Host<AppendLogStore>,
    who: &str,
    command: &Command,
) -> ExecutionOutcome {
    let req = HttpRequest {
        method: "POST".to_string(),
        path: format!("/t/{TENANT}/commands"),
        headers: vec![
            ("host".to_string(), "localhost".to_string()),
            (
                "authorization".to_string(),
                format!("Bearer {}", token_for(dir, who)),
            ),
        ],
        body: serde_json::to_vec(command).expect("command serializes"),
    };
    let resp = host.handle(&req, NOW);
    serde_json::from_slice(&resp.body).expect("response is an ExecutionOutcome projection")
}

fn expect_event(outcome: &ExecutionOutcome, event: ReceiptEvent, what: &str) {
    match outcome {
        ExecutionOutcome::Executed(r) => assert_eq!(r.event, event, "{what}: wrong event"),
        other => panic!("{what}: expected Executed({event:?}), got {other:?}"),
    }
}

/// Invite's receipted half, and then the process "dies":
/// the `CreatePerson` executes as the founder and the
/// `PersonCreated` receipt lands in the chain, but no
/// binding or credential is ever written to the
/// configuration. This is the crash window, constructed
/// directly — the exact state the follow-up 2 journal
/// named ("the person exists without a binding").
fn crash_invite(dir: &std::path::Path, display: &str, person: &str) {
    let host = open_host(dir);
    let outcome = post_in(
        dir,
        &host,
        FOUNDER,
        &Command::CreatePerson {
            tenant: TenantId::new(TENANT),
            person: PersonId::new(person),
            display_name: display.to_string(),
        },
    );
    expect_event(
        &outcome,
        ReceiptEvent::PersonCreated,
        "crash-state CreatePerson",
    );
    drop(host);
    // The tear, asserted: chain has the person, configuration
    // and store have no binding for them.
    let config = read_config(dir);
    assert!(
        config
            .bindings
            .iter()
            .all(|b| b.person != PersonId::new(person)),
        "crash state: no binding in configuration for {person}"
    );
    assert!(
        config
            .credentials
            .iter()
            .all(|c| c.binding != format!("bind-{person}")),
        "crash state: no credential in configuration for {person}"
    );
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    let on_record = store
        .get_binding(&TenantId::new(TENANT), &format!("bind-{person}"))
        .expect("binding read");
    assert!(on_record.is_none(), "crash state: no binding on record");
    drop(store);
}

fn chain_events(dir: &std::path::Path) -> Vec<ReceiptEvent> {
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    store
        .receipts()
        .expect("receipts read")
        .iter()
        .map(|r| r.event)
        .collect()
}

#[test]
fn repair_completes_a_crashed_invite_and_the_pal_can_work() {
    let dir = test_dir("crash");
    init(&dir);
    crash_invite(&dir, "Bob", WORKER);
    assert_eq!(
        chain_events(&dir),
        vec![ReceiptEvent::TenantCreated, ReceiptEvent::PersonCreated],
        "the torn chain: tenant + the crashed invite's receipt"
    );

    // The named symptom: plain invite in the crash state
    // refuses (the kernel's AlreadyExists denial) and writes
    // no binding — configuration byte-identical, the chain
    // grows only by the receipted denial.
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let out = civic(&dir, &["invite", "Bob"]);
    assert!(
        !out.status.success(),
        "invite in the crash state must refuse"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("did not execute"),
        "refusal names the failed execution: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        config_bytes,
        "the refused invite wrote no binding"
    );
    assert_eq!(
        chain_events(&dir),
        vec![
            ReceiptEvent::TenantCreated,
            ReceiptEvent::PersonCreated,
            ReceiptEvent::AuthorizationDenied,
        ],
        "the refusal is itself receipted, and nothing else landed"
    );

    // The repair. Snapshot the chain: repair must not grow it
    // (the invitation's receipt already exists; a binding is
    // a deployment record, not a chain receipt).
    let receipts_before = chain_events(&dir).len();
    let out = civic(&dir, &["repair-invite", "Bob"]);
    assert!(
        out.status.success(),
        "repair failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("repaired the invitation for bob to local-pals"),
        "repair output: {stdout}"
    );
    let printed_token = stdout
        .split("their credential token: ")
        .nth(1)
        .and_then(|s| s.lines().next())
        .map(|s| s.trim().to_string())
        .expect("repair prints the token once");
    assert_eq!(
        printed_token,
        token_for(&dir, WORKER),
        "the printed token is the credential the configuration now holds"
    );

    // Exactly one binding + one credential, in configuration
    // AND on record in the store, read from the log alone.
    let config = read_config(&dir);
    let in_config: Vec<&IdentityBinding> = config
        .bindings
        .iter()
        .filter(|b| b.person == PersonId::new(WORKER))
        .collect();
    assert_eq!(
        in_config.len(),
        1,
        "exactly one binding for bob in configuration"
    );
    assert_eq!(
        config
            .credentials
            .iter()
            .filter(|c| c.binding == "bind-bob")
            .count(),
        1,
        "exactly one credential for bob in configuration"
    );
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    let on_record = store
        .get_binding(&TenantId::new(TENANT), "bind-bob")
        .expect("binding read")
        .expect("binding on record");
    assert_eq!(&on_record, in_config[0]);
    let receipts = store.receipts().expect("receipts read");
    assert_eq!(
        receipts.len(),
        receipts_before,
        "repair wrote no receipt: the chain is untouched"
    );
    assert_eq!(verify_chain(&receipts), Ok(receipts_before as u64));
    drop(store);

    // The second pal arrives the ordinary way, then the
    // §33-style slice runs — with the repaired pal doing the
    // worker's steps on the credential the repair issued.
    let out = civic(&dir, &["invite", "Carol"]);
    assert!(
        out.status.success(),
        "invite Carol failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let host = open_host(&dir);
    let tid = TenantId::new(TENANT);
    let mut events = chain_events(&dir);
    let mut step = |who: &str, cmd: Command, event: ReceiptEvent, what: &str| {
        let outcome = post_in(&dir, &host, who, &cmd);
        expect_event(&outcome, event, what);
        events.push(event);
    };
    step(
        FOUNDER,
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(FOUNDER),
            display_name: FOUNDER.to_string(),
        },
        ReceiptEvent::PersonCreated,
        "create founder person",
    );
    step(
        FOUNDER,
        Command::CreateOrganization {
            tenant: tid.clone(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        ReceiptEvent::OrganizationCreated,
        "create organization",
    );
    for (membership, person) in [
        ("m-alice", FOUNDER),
        ("m-bob", WORKER),
        ("m-carol", VERIFIER),
    ] {
        step(
            FOUNDER,
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                person: PersonId::new(person),
                organization: OrganizationId::new("org-1"),
            },
            ReceiptEvent::MembershipGranted,
            "grant membership",
        );
    }
    for (membership, role) in [("m-bob", "Member"), ("m-carol", "Reviewer")] {
        step(
            FOUNDER,
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new(membership),
                role: role.to_string(),
                expected_revision: Revision(1),
            },
            ReceiptEvent::RoleGranted,
            "assign role",
        );
    }
    step(
        FOUNDER,
        Command::CreateProject {
            tenant: tid.clone(),
            project: ProjectId::new("p-1"),
            organization: OrganizationId::new("org-1"),
            name: "Project One".to_string(),
        },
        ReceiptEvent::ProjectCreated,
        "create project",
    );
    step(
        FOUNDER,
        Command::CreateWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Do the thing".to_string(),
        },
        ReceiptEvent::WorkOrderCreated,
        "create work order",
    );
    step(
        FOUNDER,
        Command::AssignWorkOrder {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new(WORKER),
        },
        ReceiptEvent::AssignmentCreated,
        "assign work order",
    );
    step(
        WORKER,
        Command::AcceptAssignment {
            tenant: tid.clone(),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(1),
        },
        ReceiptEvent::AssignmentAccepted,
        "repaired pal accepts the assignment",
    );
    step(
        WORKER,
        Command::CompleteWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            assignment: AssignmentId::new("a-1"),
            expected_revision: Revision(2),
        },
        ReceiptEvent::WorkOrderCompleted,
        "repaired pal completes the work",
    );
    step(
        VERIFIER,
        Command::VerifyWorkOrder {
            tenant: tid.clone(),
            work_order: WorkOrderId::new("wo-1"),
            expected_revision: Revision(3),
        },
        ReceiptEvent::WorkOrderVerified,
        "verify work order",
    );

    assert_eq!(
        events.len(),
        17,
        "crash + denial + repair + the §33 remainder"
    );
    let receipts = host.kernel_receipts();
    let served_events: Vec<ReceiptEvent> = receipts.iter().map(|r| r.event).collect();
    assert_eq!(served_events, events, "chain events in order");
    assert_eq!(verify_chain(&receipts), Ok(17));
    drop(host);

    // And after the repair, a fresh invite of the same pal
    // refuses cleanly — the deployment is healthy again, and
    // healthy means one binding per person, enforced by
    // refusal on both verbs.
    let out = civic(&dir, &["invite", "Bob"]);
    assert!(!out.status.success(), "invite after repair must refuse");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already invited"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repair_refuses_the_bound_and_changes_nothing() {
    let dir = test_dir("bound");
    init(&dir);

    // A healthy invite: repair has nothing to complete and
    // must not mint a second binding.
    let out = civic(&dir, &["invite", "Bob"]);
    assert!(out.status.success(), "invite Bob failed");
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let log_bytes = std::fs::read(dir.join("civic-log.jsonl")).expect("log bytes");
    let out = civic(&dir, &["repair-invite", "Bob"]);
    assert!(!out.status.success(), "repair of a bound pal must refuse");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already has a binding"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        config_bytes
    );
    assert_eq!(
        std::fs::read(dir.join("civic-log.jsonl")).unwrap(),
        log_bytes
    );

    // Idempotent: a crashed invite repaired once cannot be
    // repaired again — the second run is the same refusal,
    // and the deployment stays byte-identical.
    crash_invite(&dir, "Carol", VERIFIER);
    let out = civic(&dir, &["repair-invite", "Carol"]);
    assert!(
        out.status.success(),
        "first repair failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let log_bytes = std::fs::read(dir.join("civic-log.jsonl")).expect("log bytes");
    let out = civic(&dir, &["repair-invite", "Carol"]);
    assert!(!out.status.success(), "second repair must refuse");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already has a binding"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        config_bytes
    );
    assert_eq!(
        std::fs::read(dir.join("civic-log.jsonl")).unwrap(),
        log_bytes
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repair_refuses_a_person_who_was_never_created() {
    let dir = test_dir("never-created");
    init(&dir);
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let log_bytes = std::fs::read(dir.join("civic-log.jsonl")).expect("log bytes");

    let out = civic(&dir, &["repair-invite", "Mallory"]);
    assert!(
        !out.status.success(),
        "repair of a person who does not exist must refuse"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no PersonCreated receipt"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        config_bytes
    );
    assert_eq!(
        std::fs::read(dir.join("civic-log.jsonl")).unwrap(),
        log_bytes
    );
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    assert!(
        store
            .get_binding(&TenantId::new(TENANT), "bind-mallory")
            .expect("binding read")
            .is_none(),
        "no binding was minted for a person who does not exist"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repair_refuses_when_the_on_record_binding_disagrees() {
    let dir = test_dir("disagreement");
    init(&dir);
    crash_invite(&dir, "Bob", WORKER);

    // A different binding for bob is provisioned onto the
    // store's record by hand (a deployment whose records
    // were edited outside the CLI): repair's own binding
    // would disagree with it, agree-or-refuse.
    let original_config = std::fs::read(dir.join("config.json")).expect("config bytes");
    let mut config = read_config(&dir);
    config.bindings.push(IdentityBinding {
        id: "bind-bob".to_string(),
        tenant: TenantId::new(TENANT),
        revision: Revision(1),
        person: PersonId::new(WORKER),
        provider: "other".to_string(),
        external_subject: WORKER.to_string(),
    });
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&config).expect("config serializes"),
    )
    .expect("config written");
    let host = open_host(&dir); // provisions the foreign binding
    drop(host);
    std::fs::write(dir.join("config.json"), &original_config).expect("config restored");

    let out = civic(&dir, &["repair-invite", "Bob"]);
    assert!(
        !out.status.success(),
        "repair must refuse rather than overwrite a disagreement"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("disagrees"),
        "refusal names the disagreement: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        original_config,
        "the refused repair wrote nothing"
    );
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    let on_record = store
        .get_binding(&TenantId::new(TENANT), "bind-bob")
        .expect("binding read")
        .expect("binding on record");
    assert_eq!(
        on_record.provider, "other",
        "the foreign binding stands, unreplaced"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn repair_without_a_deployment_refuses() {
    let dir = test_dir("no-deployment");
    let out = civic(&dir, &["repair-invite", "Bob"]);
    assert!(
        !out.status.success(),
        "repair with no deployment must refuse"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no deployment"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.exists(), "a refused repair creates nothing");
}
