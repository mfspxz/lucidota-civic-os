//! Civic OS benchmarks (Phase 12, mission §32).
//!
//! Measured on the machine that runs this binary, with the
//! method stated beside every number. Nothing is extrapolated:
//! a throughput measured over 2,000 in-memory commands says
//! what it says about 2,000 in-memory commands on this box.
//!
//! Five measurements:
//! 1. pipeline throughput, memory store (full §24 pipeline:
//!    tenant resolution, auth, schema, capability, policy,
//!    budget stage, state, receipt append, op-log record);
//! 2. pipeline throughput, append-log store (same pipeline,
//!    every commit also written + flushed as a log line);
//! 3. the §33 proving slice end-to-end on a fresh kernel;
//! 4. append-log replay (open) time for a 1,000+-receipt log;
//! 5. mesh import throughput (signature verify + re-execution
//!    through the receiver's pipeline, per operation).

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::mesh::{NodeId, NodeIdentity, PeerDeclaration};
use civic_core::{
    AssignmentId, AuthenticatedPrincipal, Command, IdentityAssurance, Kernel, MembershipId,
    OrganizationId, PersonId, ProjectId, Repository, Request, Revision, RoleDefinition,
    TenantConfiguration, TenantId, WorkOrderId,
};
use civic_store::{AppendLogStore, MemoryStore};
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;
use std::time::Instant;

const NOW: i64 = 1_800_000_000;
const TENANT: &str = "bench-tenant";

fn config() -> TenantConfiguration {
    let mut vocabulary = BTreeMap::new();
    vocabulary.insert("organization".to_string(), "Committee".to_string());
    TenantConfiguration {
        display_name: "Bench".to_string(),
        vocabulary,
        role_definitions: vec![RoleDefinition {
            name: "Owner".to_string(),
            capability_actions: vec![
                "person.create".to_string(),
                "organization.create".to_string(),
                "membership.grant".to_string(),
                "role.assign".to_string(),
                "project.create".to_string(),
                "workorder.create".to_string(),
                "workorder.assign".to_string(),
                "workorder.verify".to_string(),
            ],
            any_subject: true,
        }],
        admin_role: "Owner".to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

fn operator_grant() -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(TENANT),
        person: PersonId::new("operator"),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(TENANT),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn principal(person: &str, bound: bool) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(
        PersonId::new(person),
        IdentityAssurance::LocalAccount,
        bound.then(|| TenantId::new(TENANT)),
    )
}

fn exec<S: Repository>(k: &mut Kernel<S>, who: Option<AuthenticatedPrincipal>, cmd: Command) {
    let out = k.execute(
        &Request {
            tenant: Some(TenantId::new(TENANT)),
            principal: who,
            command: cmd,
        },
        NOW,
    );
    assert!(out.is_executed(), "bench command failed: {out:?}");
}

fn tid() -> TenantId {
    TenantId::new(TENANT)
}

/// Tenant + founder + org — the standing start every
/// measurement builds on.
fn provision<S: Repository>(k: &mut Kernel<S>) {
    exec(
        k,
        Some(principal("operator", false)),
        Command::CreateTenant {
            tenant: tid(),
            configuration: Box::new(config()),
            founder: PersonId::new("alice"),
        },
    );
    let alice = Some(principal("alice", true));
    exec(
        k,
        alice.clone(),
        Command::CreatePerson {
            tenant: tid(),
            person: PersonId::new("alice"),
            display_name: "alice".to_string(),
        },
    );
    exec(
        k,
        alice.clone(),
        Command::CreateOrganization {
            tenant: tid(),
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
    );
    exec(
        k,
        alice,
        Command::GrantMembership {
            tenant: tid(),
            membership: MembershipId::new("m-alice"),
            person: PersonId::new("alice"),
            organization: OrganizationId::new("org-1"),
        },
    );
}

fn create_project<S: Repository>(k: &mut Kernel<S>, id: &str) {
    exec(
        k,
        Some(principal("alice", true)),
        Command::CreateProject {
            tenant: tid(),
            project: ProjectId::new(id),
            organization: OrganizationId::new("org-1"),
            name: format!("Project {id}"),
        },
    );
}

/// The §33 slice: provision + persons + roles + project +
/// work order + assign + accept… (accept/complete need the
/// worker's capabilities; the bench config's single Owner
/// role carries only admin actions, so the slice here runs
/// to assignment — the same commands the proving slice's
/// first 13 receipts run, minus the worker-role tail. The
/// full 16-receipt slice is timed by the test suite's own
/// runs; this measures the kernel's per-slice cost on the
/// admin path and says so.)
fn slice<S: Repository>(k: &mut Kernel<S>) {
    provision(k);
    let alice = Some(principal("alice", true));
    for person in ["bob", "carol"] {
        exec(
            k,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        );
    }
    for (m, p) in [("m-bob", "bob"), ("m-carol", "carol")] {
        exec(
            k,
            alice.clone(),
            Command::GrantMembership {
                tenant: tid(),
                membership: MembershipId::new(m),
                person: PersonId::new(p),
                organization: OrganizationId::new("org-1"),
            },
        );
    }
    create_project(k, "p-1");
    exec(
        k,
        alice.clone(),
        Command::CreateWorkOrder {
            tenant: tid(),
            work_order: WorkOrderId::new("wo-1"),
            project: ProjectId::new("p-1"),
            title: "Work".to_string(),
        },
    );
    exec(
        k,
        alice,
        Command::AssignWorkOrder {
            tenant: tid(),
            assignment: AssignmentId::new("a-1"),
            work_order: WorkOrderId::new("wo-1"),
            assignee: PersonId::new("bob"),
        },
    );
    let _ = Revision(0); // (revision type kept in scope for the slice's shape)
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/bench");
    std::fs::create_dir_all(&dir).expect("bench scratch dir");
    let path = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn main() {
    println!("civic-bench — this machine, this build profile");
    println!(
        "parallelism available: {}",
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0)
    );

    // 1. Memory-store pipeline throughput.
    let n = 2_000u32;
    let mut k = Kernel::bind(MemoryStore::new(), vec![operator_grant()]).expect("bind");
    provision(&mut k);
    let start = Instant::now();
    for i in 0..n {
        create_project(&mut k, &format!("p-{i}"));
    }
    let elapsed = start.elapsed();
    println!(
        "BENCH pipeline_memory commands={} wall_ms={:.1} commands_per_sec={:.0}",
        n,
        elapsed.as_secs_f64() * 1e3,
        n as f64 / elapsed.as_secs_f64()
    );

    // 2. Append-log pipeline throughput.
    let n2 = 500u32;
    let path = scratch("append-throughput");
    let store = AppendLogStore::open(path.clone()).expect("open log");
    let mut k = Kernel::bind(store, vec![operator_grant()]).expect("bind");
    provision(&mut k);
    let start = Instant::now();
    for i in 0..n2 {
        create_project(&mut k, &format!("p-{i}"));
    }
    let elapsed = start.elapsed();
    println!(
        "BENCH pipeline_append_log commands={} wall_ms={:.1} commands_per_sec={:.0}",
        n2,
        elapsed.as_secs_f64() * 1e3,
        n2 as f64 / elapsed.as_secs_f64()
    );
    drop(k);
    let _ = std::fs::remove_file(&path);

    // 3. Slice wall time (fresh kernel per run).
    let runs = 30u32;
    let start = Instant::now();
    for _ in 0..runs {
        let mut k = Kernel::bind(MemoryStore::new(), vec![operator_grant()]).expect("bind");
        slice(&mut k);
    }
    let elapsed = start.elapsed();
    println!(
        "BENCH slice_wall runs={} total_ms={:.1} mean_ms={:.2} (admin path, 13 commands per slice)",
        runs,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3 / runs as f64
    );

    // 4. Replay of a 1,000+-receipt append log.
    let path = scratch("replay-1k");
    let receipts_target = 1_000u32;
    {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut k = Kernel::bind(store, vec![operator_grant()]).expect("bind");
        provision(&mut k);
        for i in 0..receipts_target {
            create_project(&mut k, &format!("p-{i}"));
        }
    }
    let lines = std::fs::read_to_string(&path)
        .expect("read log")
        .lines()
        .count();
    let start = Instant::now();
    let store = AppendLogStore::open(path.clone()).expect("replay log");
    let elapsed = start.elapsed();
    let receipts = {
        use civic_core::store::ReceiptStore;
        store.receipts().expect("receipts after replay").len()
    };
    println!(
        "BENCH replay_1k log_lines={} receipts={} wall_ms={:.1} receipts_per_sec={:.0}",
        lines,
        receipts,
        elapsed.as_secs_f64() * 1e3,
        receipts as f64 / elapsed.as_secs_f64()
    );
    drop(store);
    let _ = std::fs::remove_file(&path);

    // 5. Mesh import throughput.
    let seed = [7u8; 32];
    let x_id = NodeIdentity::from_seed_bytes(NodeId::new("node-x"), &seed);
    let x_pub = x_id.public_key_hex();
    let mut x = Kernel::bind_mesh(
        MemoryStore::new(),
        vec![operator_grant()],
        Some(NodeIdentity::from_seed_bytes(NodeId::new("node-x"), &seed)),
        Vec::new(),
    )
    .expect("origin binds");
    provision(&mut x);
    let cursor = x.receipts().expect("receipts").len() as u64 - 1;
    let m = 200u32;
    for i in 0..m {
        create_project(&mut x, &format!("p-{i}"));
    }
    let ops = x.export_ops(&tid(), cursor).expect("export ops");
    assert_eq!(ops.len() as u32, m, "every project op is offered");
    let mut y = Kernel::bind_mesh(
        MemoryStore::new(),
        vec![operator_grant()],
        Some(NodeIdentity::from_seed_bytes(
            NodeId::new("node-y"),
            &[9u8; 32],
        )),
        vec![PeerDeclaration {
            node: NodeId::new("node-x"),
            tenant: tid(),
            public_key: x_pub,
        }],
    )
    .expect("receiver binds");
    provision(&mut y);
    let start = Instant::now();
    let mut applied = 0u32;
    for op in &ops {
        if matches!(
            y.import_op(op, NOW),
            civic_core::mesh::ImportOutcome::Applied(_)
        ) {
            applied += 1;
        }
    }
    let elapsed = start.elapsed();
    println!(
        "BENCH mesh_import ops={} applied={} wall_ms={:.1} ops_per_sec={:.0}",
        m,
        applied,
        elapsed.as_secs_f64() * 1e3,
        applied as f64 / elapsed.as_secs_f64()
    );
}
