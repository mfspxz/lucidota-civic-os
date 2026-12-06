//! The §27 CLI surface, proven end-to-end against the real
//! `civic` binary (follow-up to Phase 9, whose journal named
//! this surface unbuilt):
//!
//! - `init_produces_a_deployment_that_serves_the_slice` —
//!   `civic init` writes a deployment whose tenant already
//!   exists (created through the pipeline by init itself),
//!   and the served deployment then runs the remainder of
//!   the §33 proving slice over its HTTP surface; the full
//!   16-event chain verifies in order.
//! - `invite_creates_exactly_one_binding_and_receipts_it` —
//!   `civic invite` adds exactly one `IdentityBinding` to the
//!   store and exactly one `PersonCreated` receipt to the
//!   chain; a second invite of the same name refuses and
//!   changes nothing.
//! - `reinit_refuses_and_changes_nothing` — `civic init`
//!   over an existing deployment exits non-zero and leaves
//!   configuration and log byte-identical.
//! - `invite_without_a_deployment_refuses` — no silent
//!   creation of state by the invite path.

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
        .join(format!("cli-{name}-{}", std::process::id()));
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("tenant:  local-pals"),
        "init output: {stdout}"
    );
    assert!(
        stdout.contains("founder: Alice (alice)"),
        "init output: {stdout}"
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

#[test]
fn init_produces_a_deployment_that_serves_the_slice() {
    let dir = test_dir("slice");
    init(&dir);
    for file in ["config.json", "deployment.json", "civic-log.jsonl"] {
        assert!(dir.join(file).exists(), "init wrote {file}");
    }
    // The pals arrive the pal way: by invitation. Each invite
    // is the receipted CreatePerson for that pal and gives
    // them the credential the slice steps authenticate with.
    for pal in ["Bob", "Carol"] {
        let out = civic(&dir, &["invite", pal]);
        assert!(
            out.status.success(),
            "invite {pal} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let host = open_host(&dir);
    // Init itself ran step 1 of the §33 slice through the
    // pipeline: the first receipt is TenantCreated, by the
    // deployment operator, naming the founder; the two
    // invites follow as PersonCreated receipts.
    let receipts = host.kernel_receipts();
    assert_eq!(receipts.len(), 3, "init + two invites = three receipts");
    assert_eq!(receipts[0].event, ReceiptEvent::TenantCreated);
    assert_eq!(receipts[0].actor, PersonId::new("operator"));
    assert!(
        receipts[0].detail.contains("founder=alice"),
        "founder grant anchor: {}",
        receipts[0].detail
    );
    assert_eq!(receipts[1].event, ReceiptEvent::PersonCreated);
    assert_eq!(receipts[1].entity, WORKER);
    assert_eq!(receipts[2].event, ReceiptEvent::PersonCreated);
    assert_eq!(receipts[2].entity, VERIFIER);

    // The remainder of the §33 slice, over the served HTTP
    // surface, with the same commands/ids/order as the
    // in-process and Phase 9 slices. (The founder's own
    // Person record is created here, as in those slices:
    // the founder grant precedes the record.)
    let tid = TenantId::new(TENANT);
    let mut events = vec![
        ReceiptEvent::TenantCreated,
        ReceiptEvent::PersonCreated,
        ReceiptEvent::PersonCreated,
    ];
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
        "accept assignment",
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
        "complete work order",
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

    assert_eq!(events.len(), 16, "the full §33 slice ran");
    let receipts = host.kernel_receipts();
    let served_events: Vec<ReceiptEvent> = receipts.iter().map(|r| r.event).collect();
    assert_eq!(
        served_events, events,
        "chain events are the §33 sequence in order"
    );
    assert_eq!(verify_chain(&receipts), Ok(16));
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invite_creates_exactly_one_binding_and_receipts_it() {
    let dir = test_dir("invite");
    init(&dir);

    let out = civic(&dir, &["invite", "Bob"]);
    assert!(
        out.status.success(),
        "invite failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("invited bob to local-pals"),
        "invite output: {stdout}"
    );

    // Exactly one binding, in configuration AND on record in
    // the store (read from the log alone, no host).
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
    let store = AppendLogStore::open(dir.join("civic-log.jsonl")).expect("log opens");
    let on_record = store
        .get_binding(&TenantId::new(TENANT), "bind-bob")
        .expect("binding read")
        .expect("binding on record");
    assert_eq!(&on_record, in_config[0]);
    assert_eq!(on_record.provider, "local");

    // Receipted: the chain is TenantCreated (init) + exactly
    // one PersonCreated for bob (the invite), nothing else.
    let receipts = store.receipts().expect("receipts read");
    assert_eq!(receipts.len(), 2, "init + invite = two receipts");
    assert_eq!(receipts[1].event, ReceiptEvent::PersonCreated);
    assert_eq!(receipts[1].entity, WORKER);
    assert_eq!(receipts[1].actor, PersonId::new(FOUNDER));
    assert_eq!(verify_chain(&receipts), Ok(2));
    drop(store);

    // A second invite of the same pal refuses and changes
    // nothing — configuration and log byte-identical.
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let log_bytes = std::fs::read(dir.join("civic-log.jsonl")).expect("log bytes");
    let out = civic(&dir, &["invite", "Bob"]);
    assert!(!out.status.success(), "second invite must refuse");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already invited"),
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
fn reinit_refuses_and_changes_nothing() {
    let dir = test_dir("reinit");
    init(&dir);
    let config_bytes = std::fs::read(dir.join("config.json")).expect("config bytes");
    let meta_bytes = std::fs::read(dir.join("deployment.json")).expect("meta bytes");
    let log_bytes = std::fs::read(dir.join("civic-log.jsonl")).expect("log bytes");
    assert!(
        !log_bytes.is_empty(),
        "init's log carries the tenant creation"
    );

    let out = civic(&dir, &["init", "--name", "Mallory"]);
    assert!(!out.status.success(), "re-init must refuse");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already exists"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join("config.json")).unwrap(),
        config_bytes
    );
    assert_eq!(
        std::fs::read(dir.join("deployment.json")).unwrap(),
        meta_bytes
    );
    assert_eq!(
        std::fs::read(dir.join("civic-log.jsonl")).unwrap(),
        log_bytes
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invite_without_a_deployment_refuses() {
    let dir = test_dir("no-deployment");
    let out = civic(&dir, &["invite", "Bob"]);
    assert!(
        !out.status.success(),
        "invite with no deployment must refuse"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no deployment"),
        "refusal names the reason: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.exists(), "a refused invite creates nothing");
}
