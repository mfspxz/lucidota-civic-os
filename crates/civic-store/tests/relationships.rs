//! Follow-up 6 — cross-tenant relationships (§28's named
//! exception).
//!
//! The proofs, in the order the design makes them:
//!
//! 1. A unilateral declaration establishes nothing and
//!    discloses nothing — in either direction.
//! 2. A matched pair enables exactly the designed surface:
//!    the addressing question, scoped by the *intersection*
//!    of the two declarations' scopes, and no capability
//!    anywhere.
//! 3. Revocation is unilateral and immediate: the surface
//!    closes with the revocation receipt, because status is
//!    derived from live records at every read.
//! 4. The surface leaks nothing: an unrelated peer and a
//!    nonexistent peer deny identically; a declaration id
//!    substituted across the boundary is a boundary
//!    violation; a contact may only name the declarer's own
//!    people.
//! 5. The declaration rules: one live declaration per pair,
//!    no self-relationship, declarations toward nonexistent
//!    tenants execute but never match (no existence oracle),
//!    and every act is receipted on the declarer's own chain.
//! 6. Declarations are durable: the pair survives an
//!    append-log reopen.

use civic_core::capability::{Capability, CapabilityGrant, ObjectScope, SubjectScope};
use civic_core::{
    derive_view, live_declaration, verify_chain, AuthenticatedPrincipal, Command, DenyReason,
    ExecutionOutcome, IdentityAssurance, Kernel, PersonId, ReadOutcome, ReceiptEvent,
    RelationshipId, RelationshipScope, RelationshipStatus, Request, Revision, RoleDefinition,
    TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use organelle_manifest::MutationClass;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000;
const ALPHA: &str = "alpha";
const BETA: &str = "beta";
const GAMMA: &str = "gamma";

fn config(display_name: &str) -> TenantConfiguration {
    TenantConfiguration {
        display_name: display_name.to_string(),
        vocabulary: BTreeMap::new(),
        role_definitions: vec![RoleDefinition {
            name: "Owner".to_string(),
            capability_actions: vec![
                "person.create".to_string(),
                "relationship.declare".to_string(),
                "relationship.revoke".to_string(),
                "relationship.address".to_string(),
            ],
            any_subject: true,
        }],
        admin_role: "Owner".to_string(),
        policy: Default::default(),
        settings: BTreeMap::new(),
    }
}

fn operator_grant(tenant: &str) -> CapabilityGrant {
    CapabilityGrant {
        tenant: TenantId::new(tenant),
        person: PersonId::new("operator"),
        capability: Capability {
            action: "tenant.create".to_string(),
            object_type: "Tenant".to_string(),
            object_scope: ObjectScope::Any,
            subject_scope: SubjectScope::Any,
            tenant_scope: TenantId::new(tenant),
            mutation_class: MutationClass::Write,
            constraints: BTreeMap::new(),
            expiry: None,
        },
        granted_by: "deployment-bootstrap".to_string(),
    }
}

fn principal(person: &str, tenant: &str) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(
        PersonId::new(person),
        IdentityAssurance::LocalAccount,
        Some(TenantId::new(tenant)),
    )
}

fn unbound(person: &str) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::new(PersonId::new(person), IdentityAssurance::LocalAccount, None)
}

fn exec<S: civic_core::Repository>(
    kernel: &mut Kernel<S>,
    tenant: &str,
    who: AuthenticatedPrincipal,
    command: Command,
) -> ExecutionOutcome {
    kernel.execute(
        &Request {
            tenant: Some(TenantId::new(tenant)),
            principal: Some(who),
            command,
        },
        NOW,
    )
}

fn expect_executed(outcome: ExecutionOutcome, what: &str) -> civic_core::Receipt {
    match outcome {
        ExecutionOutcome::Executed(r) => r,
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

fn create_tenant<S: civic_core::Repository>(kernel: &mut Kernel<S>, tenant: &str, founder: &str) {
    expect_executed(
        exec(
            kernel,
            tenant,
            unbound("operator"),
            Command::CreateTenant {
                tenant: TenantId::new(tenant),
                configuration: Box::new(config(match tenant {
                    ALPHA => "Alpha",
                    BETA => "Beta",
                    _ => "Gamma",
                })),
                founder: PersonId::new(founder),
            },
        ),
        "create tenant",
    );
}

fn create_person<S: civic_core::Repository>(
    kernel: &mut Kernel<S>,
    tenant: &str,
    founder: &str,
    person: &str,
) {
    expect_executed(
        exec(
            kernel,
            tenant,
            principal(founder, tenant),
            Command::CreatePerson {
                tenant: TenantId::new(tenant),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        ),
        "create person",
    );
}

fn declare(
    tenant: &str,
    id: &str,
    peer: &str,
    addressing: bool,
    directory: bool,
    contact: Option<&str>,
) -> Command {
    Command::DeclareRelationship {
        tenant: TenantId::new(tenant),
        relationship: RelationshipId::new(id),
        peer: TenantId::new(peer),
        scope: RelationshipScope {
            addressing,
            directory,
        },
        contact: contact.map(PersonId::new),
    }
}

fn revoke(tenant: &str, id: &str, expected: u64) -> Command {
    Command::RevokeRelationship {
        tenant: TenantId::new(tenant),
        relationship: RelationshipId::new(id),
        expected_revision: Revision(expected),
    }
}

/// A kernel holding three tenants: alpha (founder alice),
/// beta (founder bob, plus person bea), gamma (founder gail).
/// Plus wanda, a person in alpha holding no capabilities.
fn three_tenants() -> Kernel<MemoryStore> {
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![
            operator_grant(ALPHA),
            operator_grant(BETA),
            operator_grant(GAMMA),
        ],
    )
    .expect("memory store binds");
    create_tenant(&mut kernel, ALPHA, "alice");
    create_tenant(&mut kernel, BETA, "bob");
    create_tenant(&mut kernel, GAMMA, "gail");
    create_person(&mut kernel, BETA, "bob", "bea");
    create_person(&mut kernel, ALPHA, "alice", "wanda");
    kernel
}

fn pair_view<S: civic_core::Repository>(
    kernel: &Kernel<S>,
    own: &str,
    peer: &str,
) -> civic_core::RelationshipView {
    let own_decls = kernel
        .store()
        .relationships_in_tenant(&TenantId::new(own))
        .expect("own declarations read");
    let peer_decls = kernel
        .store()
        .relationships_in_tenant(&TenantId::new(peer))
        .expect("peer declarations read");
    derive_view(
        live_declaration(&own_decls, &TenantId::new(peer)),
        live_declaration(&peer_decls, &TenantId::new(own)),
    )
}

#[test]
fn unilateral_declaration_establishes_nothing_and_discloses_nothing() {
    let mut kernel = three_tenants();
    let receipt = expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a1", BETA, true, true, None),
        ),
        "alpha declares toward beta",
    );
    assert_eq!(receipt.event, ReceiptEvent::RelationshipDeclared);

    // The pair view: one-sided, no scope enabled.
    let view = pair_view(&kernel, ALPHA, BETA);
    assert_eq!(
        view.status,
        RelationshipStatus::Declared {
            by: TenantId::new(ALPHA)
        }
    );
    assert_eq!(view.scope, RelationshipScope::none());

    // The addressing question discloses nothing, in either
    // direction: the declarer learns nothing about the peer,
    // and the peer learns nothing about the declarer.
    for (from, to, who) in [(ALPHA, BETA, "alice"), (BETA, ALPHA, "bob")] {
        match kernel.peer_address(
            &TenantId::new(from),
            &TenantId::new(to),
            Some(&principal(who, from)),
            NOW,
        ) {
            ReadOutcome::Denied(DenyReason::NotFound { .. }) => {}
            other => panic!("one-sided pair must disclose nothing, got {other:?}"),
        }
    }

    // And the declaration minted no capability: alice, acting
    // unbound in beta's context, is still a stranger there.
    match exec(
        &mut kernel,
        BETA,
        unbound("alice"),
        Command::CreatePerson {
            tenant: TenantId::new(BETA),
            person: PersonId::new("mallory"),
            display_name: "Mallory".to_string(),
        },
    ) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { .. }) => {}
        other => panic!("declaration must confer no capability, got {other:?}"),
    }
}

#[test]
fn matched_pair_enables_exactly_the_addressing_surface() {
    let mut kernel = three_tenants();
    // Alpha offers addressing only; beta offers addressing +
    // directory and names its own person bea as contact.
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a1", BETA, true, false, None),
        ),
        "alpha declares",
    );
    expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            declare(BETA, "rel-b1", ALPHA, true, true, Some("bea")),
        ),
        "beta declares",
    );

    let view = pair_view(&kernel, ALPHA, BETA);
    assert_eq!(view.status, RelationshipStatus::Established);
    // The matched scope is the intersection: directory is
    // beta's to offer but alpha never declared it, so the
    // pair's surface does not carry it.
    assert_eq!(
        view.scope,
        RelationshipScope {
            addressing: true,
            directory: false
        }
    );

    // Alpha may address beta: display name yes, contact NO —
    // beta named bea, but the pair's directory scope is not
    // matched, so bea is not disclosed.
    match kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(BETA),
        Some(&principal("alice", ALPHA)),
        NOW,
    ) {
        ReadOutcome::Granted(addr) => {
            assert_eq!(addr.display_name, "Beta");
            assert_eq!(addr.contact, None);
        }
        other => panic!("established pair must answer addressing, got {other:?}"),
    }

    // Alpha widens its own half (revoke + re-declare, two
    // receipted acts): now the directory scope matches and
    // beta's declared contact is disclosed — exactly the
    // person beta named, read from beta's own records.
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            revoke(ALPHA, "rel-a1", 1),
        ),
        "alpha revokes",
    );
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a2", BETA, true, true, None),
        ),
        "alpha re-declares wider",
    );
    match kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(BETA),
        Some(&principal("alice", ALPHA)),
        NOW,
    ) {
        ReadOutcome::Granted(addr) => {
            let contact = addr.contact.expect("directory matched: contact disclosed");
            assert_eq!(contact.person, PersonId::new("bea"));
            assert_eq!(contact.display_name, "bea");
        }
        other => panic!("established pair must answer addressing, got {other:?}"),
    }

    // The reverse direction: alpha named no contact, so beta
    // addressing alpha receives the name and no contact.
    match kernel.peer_address(
        &TenantId::new(BETA),
        &TenantId::new(ALPHA),
        Some(&principal("bob", BETA)),
        NOW,
    ) {
        ReadOutcome::Granted(addr) => {
            assert_eq!(addr.display_name, "Alpha");
            assert_eq!(addr.contact, None);
        }
        other => panic!("established pair must answer addressing, got {other:?}"),
    }

    // Even established, the surface is capability-gated:
    // wanda holds no relationship.address capability in alpha.
    match kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(BETA),
        Some(&principal("wanda", ALPHA)),
        NOW,
    ) {
        ReadOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "relationship.address");
        }
        other => panic!("capability-less principal must be denied, got {other:?}"),
    }
}

#[test]
fn revocation_closes_the_surface_immediately() {
    let mut kernel = three_tenants();
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a1", BETA, true, true, None),
        ),
        "alpha declares",
    );
    expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            declare(BETA, "rel-b1", ALPHA, true, true, None),
        ),
        "beta declares",
    );
    assert!(matches!(
        kernel.peer_address(
            &TenantId::new(ALPHA),
            &TenantId::new(BETA),
            Some(&principal("alice", ALPHA)),
            NOW,
        ),
        ReadOutcome::Granted(_)
    ));

    // Beta revokes — unilaterally, no act from alpha. The very
    // next read finds the surface closed, because status is
    // derived from live records, never cached.
    let receipt = expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            revoke(BETA, "rel-b1", 1),
        ),
        "beta revokes",
    );
    assert_eq!(receipt.event, ReceiptEvent::RelationshipRevoked);
    match kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(BETA),
        Some(&principal("alice", ALPHA)),
        NOW,
    ) {
        ReadOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("revoked pair must disclose nothing, got {other:?}"),
    }
    // Alpha's declaration still stands — one-sided again, not
    // deleted by beta's act.
    assert_eq!(
        pair_view(&kernel, ALPHA, BETA).status,
        RelationshipStatus::Declared {
            by: TenantId::new(ALPHA)
        }
    );

    // Revoking the already-revoked declaration is a typed
    // state denial; a stale-revision revoke is a conflict.
    match exec(
        &mut kernel,
        BETA,
        principal("bob", BETA),
        revoke(BETA, "rel-b1", 2),
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("double revoke must be InvalidState, got {other:?}"),
    }
    expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            declare(BETA, "rel-b2", ALPHA, true, false, None),
        ),
        "beta re-declares",
    );
    match exec(
        &mut kernel,
        BETA,
        principal("bob", BETA),
        revoke(BETA, "rel-b2", 99),
    ) {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 99);
            assert_eq!(c.actual, 1);
        }
        other => panic!("stale revoke must conflict, got {other:?}"),
    }
    // The honest revoke lands and the pair re-opens only when
    // beta declares again — revocation is a state, not a ban.
    expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            revoke(BETA, "rel-b2", 1),
        ),
        "beta revokes rel-b2",
    );
    expect_executed(
        exec(
            &mut kernel,
            BETA,
            principal("bob", BETA),
            declare(BETA, "rel-b3", ALPHA, true, true, None),
        ),
        "beta declares a third time",
    );
    assert!(matches!(
        kernel.peer_address(
            &TenantId::new(ALPHA),
            &TenantId::new(BETA),
            Some(&principal("alice", ALPHA)),
            NOW,
        ),
        ReadOutcome::Granted(_)
    ));
}

#[test]
fn relationship_surface_leaks_nothing() {
    let mut kernel = three_tenants();
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a1", BETA, true, true, None),
        ),
        "alpha declares toward beta",
    );

    // Anti-enumeration: an unrelated existing tenant (gamma)
    // and a tenant that does not exist at all deny with the
    // same shape, naming only the id the caller supplied.
    let unrelated = kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(GAMMA),
        Some(&principal("alice", ALPHA)),
        NOW,
    );
    let nonexistent = kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new("nowhere"),
        Some(&principal("alice", ALPHA)),
        NOW,
    );
    match (unrelated, nonexistent) {
        (
            ReadOutcome::Denied(DenyReason::NotFound { entity: e1 }),
            ReadOutcome::Denied(DenyReason::NotFound { entity: e2 }),
        ) => {
            assert_eq!(e1, "peer tenant gamma");
            assert_eq!(e2, "peer tenant nowhere");
        }
        other => panic!("unrelated and nonexistent peers must deny identically, got {other:?}"),
    }

    // ID substitution: bob, in beta's context, names alpha's
    // declaration id for a revoke. The id exists — under
    // alpha's boundary — so the outcome is a boundary
    // violation, not a not-found and never a success.
    match exec(
        &mut kernel,
        BETA,
        principal("bob", BETA),
        revoke(BETA, "rel-a1", 1),
    ) {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(ALPHA));
            assert_eq!(v.context_tenant, TenantId::new(BETA));
        }
        other => panic!("cross-boundary id substitution must violate, got {other:?}"),
    }

    // A declaration may name only the declarer's own people
    // as contact: bea exists, but in beta — from alpha the
    // reference is a boundary violation, not a disclosure
    // channel into beta's roster.
    match exec(
        &mut kernel,
        ALPHA,
        principal("alice", ALPHA),
        declare(ALPHA, "rel-a2", GAMMA, true, true, Some("bea")),
    ) {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(BETA));
        }
        other => panic!("foreign contact must violate the boundary, got {other:?}"),
    }
    // And a contact that exists nowhere is a plain not-found.
    match exec(
        &mut kernel,
        ALPHA,
        principal("alice", ALPHA),
        declare(ALPHA, "rel-a3", GAMMA, true, true, Some("ghost")),
    ) {
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("phantom contact must be NotFound, got {other:?}"),
    }
}

#[test]
fn declaration_rules_and_receipts() {
    let mut kernel = three_tenants();
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a1", BETA, true, false, None),
        ),
        "alpha declares",
    );

    // One live declaration per pair: a second, under a fresh
    // id, is AlreadyExists — scope changes are revoke +
    // declare, never a silent second offer.
    match exec(
        &mut kernel,
        ALPHA,
        principal("alice", ALPHA),
        declare(ALPHA, "rel-a2", BETA, false, false, None),
    ) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("second live declaration must be AlreadyExists, got {other:?}"),
    }
    // Reusing the same declaration id is AlreadyExists too.
    match exec(
        &mut kernel,
        ALPHA,
        principal("alice", ALPHA),
        declare(ALPHA, "rel-a1", GAMMA, true, false, None),
    ) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("reused declaration id must be AlreadyExists, got {other:?}"),
    }
    // A tenant cannot declare a relationship with itself:
    // schema-invalid, denied by the pipeline's schema stage.
    match exec(
        &mut kernel,
        ALPHA,
        principal("alice", ALPHA),
        declare(ALPHA, "rel-self", ALPHA, true, true, None),
    ) {
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
        other => panic!("self-relationship must be SchemaInvalid, got {other:?}"),
    }
    // Declaring toward a tenant that does not exist EXECUTES
    // — the command is not an existence oracle — and never
    // matches.
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            declare(ALPHA, "rel-a9", "nowhere", true, true, None),
        ),
        "declare toward nowhere",
    );
    assert_eq!(
        pair_view(&kernel, ALPHA, "nowhere").status,
        RelationshipStatus::Declared {
            by: TenantId::new(ALPHA)
        }
    );

    // Declarations are node-local: they never enter the mesh
    // op log as replicable commands.
    assert!(!civic_core::replicable_command(&declare(
        ALPHA, "rel-x", BETA, true, true, None
    )));
    assert!(!civic_core::replicable_command(&revoke(ALPHA, "rel-x", 1)));

    // Every act stands on the declarer's own chain: alpha's
    // export carries the declaration naming its peer; the
    // whole chain verifies.
    expect_executed(
        exec(
            &mut kernel,
            ALPHA,
            principal("alice", ALPHA),
            revoke(ALPHA, "rel-a1", 1),
        ),
        "alpha revokes",
    );
    let alpha_receipts = kernel
        .export_receipts(&TenantId::new(ALPHA))
        .expect("alpha export");
    let declared = alpha_receipts
        .iter()
        .find(|r| r.event == ReceiptEvent::RelationshipDeclared && r.entity == "rel-a1")
        .expect("declaration receipted on alpha's chain");
    assert!(declared.detail.contains("peer=beta"), "{}", declared.detail);
    assert!(alpha_receipts
        .iter()
        .any(|r| r.event == ReceiptEvent::RelationshipRevoked && r.entity == "rel-a1"));
    // Beta's chain holds no relationship receipt: alpha's
    // declaration is alpha's record, not beta's.
    let beta_receipts = kernel
        .export_receipts(&TenantId::new(BETA))
        .expect("beta export");
    assert!(beta_receipts.iter().all(|r| {
        r.event != ReceiptEvent::RelationshipDeclared
            && r.event != ReceiptEvent::RelationshipRevoked
    }));
    let all = kernel.receipts().expect("all receipts");
    assert!(verify_chain(&all).is_ok());
}

#[test]
fn declarations_survive_append_log_reopen() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/test-logs");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(format!("relationships-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let grants = vec![operator_grant(ALPHA), operator_grant(BETA)];
    {
        let store = AppendLogStore::open(path.clone()).expect("log opens");
        let mut kernel = Kernel::bind(store, grants.clone()).expect("log store binds");
        create_tenant(&mut kernel, ALPHA, "alice");
        create_tenant(&mut kernel, BETA, "bob");
        create_person(&mut kernel, BETA, "bob", "bea");
        expect_executed(
            exec(
                &mut kernel,
                ALPHA,
                principal("alice", ALPHA),
                declare(ALPHA, "rel-a1", BETA, true, true, None),
            ),
            "alpha declares",
        );
        expect_executed(
            exec(
                &mut kernel,
                BETA,
                principal("bob", BETA),
                declare(BETA, "rel-b1", ALPHA, true, true, Some("bea")),
            ),
            "beta declares",
        );
    }
    let store = AppendLogStore::open(path.clone()).expect("log reopens");
    let kernel = Kernel::bind(store, grants).expect("reopened store binds");
    match kernel.peer_address(
        &TenantId::new(ALPHA),
        &TenantId::new(BETA),
        Some(&principal("alice", ALPHA)),
        NOW,
    ) {
        ReadOutcome::Granted(addr) => {
            assert_eq!(addr.display_name, "Beta");
            assert_eq!(
                addr.contact.expect("contact survives reopen").person,
                PersonId::new("bea")
            );
        }
        other => panic!("established pair must survive reopen, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}
