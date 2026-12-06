//! Phase 12 — hostile review (mission §37).
//!
//! Attacks on the system as built, each naming the invariant
//! it tries to break. Results are recorded in
//! `docs/conversion-journal/phase-12-review.md`; a BROKEN
//! result here is a finding, not a test failure to be
//! quietly fixed. The one broken invariant this review found
//! (HR-2a, tail truncation of a receipt export) was recorded
//! as a finding with its then-current behaviour asserted as
//! a witness; the follow-up fix (expected-head verification,
//! journal `hr2a-fix.md`, receipt `fix-001`) changed the
//! behaviour deliberately, and the witness below now asserts
//! the fixed behaviour — a shortened export FAILS against an
//! independently supplied head.

mod common;

use civic_core::mesh::{ImportOutcome, NodeId, NodeIdentity, PeerDeclaration, RejectionReason};
use civic_core::store::ProjectStore;
use civic_core::{
    verify_chain, verify_chain_against_head, verify_chain_jsonl, verify_chain_jsonl_against_head,
    verify_tenant_export, ChainHead, Command, DenyReason, ExecutionOutcome, Kernel, MembershipId,
    OrganizationId, PersonId, ProjectId, Receipt, Request, Revision, TenantId,
};
use civic_store::MemoryStore;
use common::{
    config_for, local, neutral, operator_grant, principal, request, run_slice, FOUNDER, NOW,
    OPERATOR, WORKER,
};

fn executed(outcome: ExecutionOutcome, what: &str) -> Receipt {
    match outcome {
        ExecutionOutcome::Executed(r) => r,
        other => panic!("{what}: expected Executed, got {other:?}"),
    }
}

/// Two tenants on one kernel: neutral (A) and local (B),
/// same founder, same stock ids — plus, in B only, an
/// organization and membership A has never heard of.
fn two_tenant_kernel() -> Kernel<MemoryStore> {
    let a = neutral();
    let b = local();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&a), operator_grant(&b)],
    )
    .expect("two-tenant kernel binds");
    for spec in [&a, &b] {
        let t = spec.tenant_id;
        let tid = TenantId::new(t);
        executed(
            kernel.execute(
                &request(
                    t,
                    Some(principal(OPERATOR, None)),
                    Command::CreateTenant {
                        tenant: tid.clone(),
                        configuration: Box::new(config_for(spec)),
                        founder: PersonId::new(FOUNDER),
                    },
                ),
                NOW,
            ),
            "create tenant",
        );
        executed(
            kernel.execute(
                &request(
                    t,
                    Some(principal(FOUNDER, Some(t))),
                    Command::CreatePerson {
                        tenant: tid.clone(),
                        person: PersonId::new(FOUNDER),
                        display_name: FOUNDER.to_string(),
                    },
                ),
                NOW,
            ),
            "create founder",
        );
        executed(
            kernel.execute(
                &request(
                    t,
                    Some(principal(FOUNDER, Some(t))),
                    Command::CreateOrganization {
                        tenant: tid.clone(),
                        organization: OrganizationId::new("org-1"),
                        name: "Org One".to_string(),
                    },
                ),
                NOW,
            ),
            "create org",
        );
        executed(
            kernel.execute(
                &request(
                    t,
                    Some(principal(FOUNDER, Some(t))),
                    Command::GrantMembership {
                        tenant: tid.clone(),
                        membership: MembershipId::new("m-alice"),
                        person: PersonId::new(FOUNDER),
                        organization: OrganizationId::new("org-1"),
                    },
                ),
                NOW,
            ),
            "grant membership",
        );
    }
    // B-only entities.
    let t = b.tenant_id;
    let tid = TenantId::new(t);
    executed(
        kernel.execute(
            &request(
                t,
                Some(principal(FOUNDER, Some(t))),
                Command::CreateOrganization {
                    tenant: tid.clone(),
                    organization: OrganizationId::new("org-b-only"),
                    name: "B Only".to_string(),
                },
            ),
            NOW,
        ),
        "create b-only org",
    );
    executed(
        kernel.execute(
            &request(
                t,
                Some(principal(FOUNDER, Some(t))),
                Command::GrantMembership {
                    tenant: tid.clone(),
                    membership: MembershipId::new("m-b-only"),
                    person: PersonId::new(FOUNDER),
                    organization: OrganizationId::new("org-b-only"),
                },
            ),
            NOW,
        ),
        "grant b-only membership",
    );
    kernel
}

/// HR-1 — tenant-selector forgery. Every way of lying about
/// which tenant a command belongs to: context/command
/// disagreement, a principal bound elsewhere, no selector
/// at all, an id substituted across the boundary, and a
/// principal who exists nowhere. Expected: every variant
/// denied or boundary-violated; nothing executes.
#[test]
fn tenant_selector_forgery_variants_all_fail() {
    let mut kernel = two_tenant_kernel();
    let a = neutral().tenant_id;
    let b = local().tenant_id;

    // (i) Context says A, command says B.
    let out = kernel.execute(
        &Request {
            tenant: Some(TenantId::new(a)),
            principal: Some(principal(FOUNDER, Some(a))),
            command: Command::CreateProject {
                tenant: TenantId::new(b),
                project: ProjectId::new("forged-1"),
                organization: OrganizationId::new("org-1"),
                name: "Forged".to_string(),
            },
        },
        NOW,
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::AmbiguousTenant)),
        "context/command disagreement: {out:?}"
    );

    // (ii) Principal bound to A, everything else says B.
    let out = kernel.execute(
        &request(
            b,
            Some(principal(FOUNDER, Some(a))),
            Command::CreateProject {
                tenant: TenantId::new(b),
                project: ProjectId::new("forged-2"),
                organization: OrganizationId::new("org-1"),
                name: "Forged".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::PrincipalBoundElsewhere)
        ),
        "bound-elsewhere principal: {out:?}"
    );

    // (iii) No selector at all — and the store must not move
    // (a stage-1 denial has no chain to receipt under, ST-01).
    let before = kernel.store().digest();
    let out = kernel.execute(
        &Request {
            tenant: None,
            principal: Some(principal(FOUNDER, None)),
            command: Command::CreateProject {
                tenant: TenantId::new(a),
                project: ProjectId::new("forged-3"),
                organization: OrganizationId::new("org-1"),
                name: "Forged".to_string(),
            },
        },
        NOW,
    );
    assert!(matches!(
        out,
        ExecutionOutcome::Denied(DenyReason::MissingTenant)
    ));
    assert_eq!(
        kernel.store().digest(),
        before,
        "missing-tenant store moved"
    );

    // (iv) ID substitution: A's admin names B's membership.
    let out = kernel.execute(
        &request(
            a,
            Some(principal(FOUNDER, Some(a))),
            Command::AssignRole {
                tenant: TenantId::new(a),
                membership: MembershipId::new("m-b-only"),
                role: neutral().admin_role.to_string(),
                expected_revision: Revision(1),
            },
        ),
        NOW,
    );
    assert!(
        matches!(out, ExecutionOutcome::BoundaryViolation(_)),
        "cross-tenant id substitution must be a boundary violation: {out:?}"
    );

    // (v) A principal who exists nowhere in the tenant.
    let out = kernel.execute(
        &request(
            a,
            Some(principal("mallory", Some(a))),
            Command::CreateProject {
                tenant: TenantId::new(a),
                project: ProjectId::new("forged-4"),
                organization: OrganizationId::new("org-1"),
                name: "Forged".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "nonexistent principal must hold no capability: {out:?}"
    );
}

/// HR-2 — receipt-chain attacks on the export verifier.
/// Reorder, remove-from-the-middle, and tamper with content:
/// all must fail verification. Splice another tenant's
/// receipt into a tenant export: must fail. Tail truncation:
/// undetectable by internal consistency alone (the Phase 12
/// finding HR-2a) and detectable against an independently
/// supplied expected head — both halves asserted below.
#[test]
fn receipt_chain_attacks_fail_verification_including_tail_truncation() {
    let spec = neutral();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    run_slice(&spec, &mut kernel);
    let chain = kernel.receipts().expect("receipts");
    assert!(chain.len() >= 12, "slice chain too short to attack");
    let jsonl = |rs: &[Receipt]| {
        rs.iter()
            .map(|r| serde_json::to_string(r).expect("receipt serialises"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        verify_chain_jsonl(&jsonl(&chain)),
        Ok(chain.len() as u64),
        "the honest export verifies"
    );

    // Reorder two adjacent receipts.
    let mut reordered = chain.clone();
    reordered.swap(2, 3);
    assert!(
        verify_chain(&reordered).is_err(),
        "reordered chain must fail"
    );

    // Remove one from the middle.
    let mut holed = chain.clone();
    holed.remove(4);
    assert!(verify_chain(&holed).is_err(), "holed chain must fail");

    // Tamper with one receipt's actor in the exported text.
    let mut lines: Vec<String> = chain
        .iter()
        .map(|r| serde_json::to_string(r).expect("receipt serialises"))
        .collect();
    assert!(lines[3].contains(FOUNDER), "fixture names the founder");
    lines[3] = lines[3].replacen(FOUNDER, "mallory", 1);
    assert!(
        verify_chain_jsonl(&lines.join("\n")).is_err(),
        "tampered receipt must fail its content id"
    );

    // FINDING HR-2a — RESOLVED (journal hr2a-fix.md, receipt
    // fix-001). Phase 12 recorded: tail truncation passes
    // verify_chain, which checks internal consistency from
    // GENESIS; a chain with its last k receipts cut off is
    // internally consistent, so the verifier returned Ok with
    // a smaller count. That half is still true — consistency
    // is not completeness — and stays asserted, because the
    // fix does not pretend otherwise. The fix is the
    // comparison the finding named: an expected head (count +
    // last content id) supplied independently of the export —
    // here from the kernel's own chain, via Kernel::chain_head.
    // Against it, the shortened export FAILS, as does an
    // empty export, an extended one, and one whose head was
    // swapped; the honest export passes.
    let expected = kernel.chain_head().expect("chain head");
    assert_eq!(
        expected,
        ChainHead::of(&chain),
        "kernel head is the chain's"
    );
    assert_eq!(
        verify_chain_against_head(&chain, &expected),
        Ok(chain.len() as u64),
        "the honest chain verifies against its head"
    );
    assert_eq!(
        verify_chain_jsonl_against_head(&jsonl(&chain), &expected),
        Ok(chain.len() as u64),
        "the honest export verifies against its head"
    );

    let truncated = &chain[..chain.len() - 3];
    assert_eq!(
        verify_chain(truncated),
        Ok(truncated.len() as u64),
        "internal consistency alone still cannot see a cut tail (HR-2a, first half)"
    );
    assert!(
        verify_chain_against_head(truncated, &expected).is_err(),
        "tail truncation must fail against the expected head (HR-2a, fixed)"
    );
    assert!(
        verify_chain_jsonl_against_head(&jsonl(truncated), &expected).is_err(),
        "tail truncation of the serialised export must fail against the expected head"
    );
    assert_eq!(
        verify_chain(&[]),
        Ok(0),
        "an empty input is internally consistent (same finding)"
    );
    assert!(
        verify_chain_against_head(&[], &expected).is_err(),
        "an empty export must fail against a non-empty expected head"
    );
    assert_eq!(
        verify_chain_against_head(&[], &ChainHead::empty()),
        Ok(0),
        "an empty chain verifies against the empty head"
    );

    // An expectation naming the right count but a foreign head
    // fails; an incoherent expectation is an error, not a pass.
    let foreign_head = ChainHead {
        count: expected.count,
        head: Some(chain[0].id.clone()),
    };
    assert!(
        verify_chain_against_head(&chain, &foreign_head).is_err(),
        "a head naming the wrong last receipt must fail"
    );
    let incoherent = ChainHead {
        count: 0,
        head: Some(chain[0].id.clone()),
    };
    assert!(
        verify_chain_against_head(&chain, &incoherent).is_err(),
        "an incoherent expected head must fail, never pass"
    );
}

/// HR-2b — a tenant export with a foreign receipt spliced in
/// must fail `verify_tenant_export`, even though the full
/// chain itself is honest.
#[test]
fn tenant_export_rejects_spliced_foreign_receipt() {
    let kernel = two_tenant_kernel();
    let a = TenantId::new(neutral().tenant_id);
    let chain = kernel.receipts().expect("receipts");
    assert!(verify_chain(&chain).is_ok());
    let export = kernel.export_receipts(&a).expect("export A");
    assert_eq!(
        verify_tenant_export(&chain, &export, &a),
        Ok(export.len() as u64),
        "the honest export verifies"
    );
    let foreign = chain
        .iter()
        .find(|r| r.tenant != a)
        .expect("chain holds a B receipt")
        .clone();
    let mut spliced = export.clone();
    spliced.push(foreign);
    assert!(
        verify_tenant_export(&chain, &spliced, &a).is_err(),
        "spliced foreign receipt must fail export verification"
    );
}

/// HR-2c — a tail-truncated tenant export must fail
/// `verify_tenant_export`. The HR-2a fix closed the
/// consistency/completeness split for whole-chain exports
/// (`verify_chain_against_head`) and explicitly left this
/// path untouched; but every receipt in a shortened export
/// is genuine, in order, and the tenant's, so the export
/// verifier's original three clauses passed it — Ok(13) on
/// a 16-receipt export cut to 13, Ok on a middle-dropped
/// export, Ok(0) on an empty one (reproduced 2026-11-25
/// against the unpatched tree). The verifier now also
/// requires completeness: the export must hold every
/// receipt the chain holds for the tenant.
#[test]
fn tenant_export_rejects_truncated_exports() {
    let kernel = two_tenant_kernel();
    let a = TenantId::new(neutral().tenant_id);
    let chain = kernel.receipts().expect("receipts");
    let export = kernel.export_receipts(&a).expect("export A");
    assert!(export.len() >= 4, "export too short to attack");
    assert_eq!(
        verify_tenant_export(&chain, &export, &a),
        Ok(export.len() as u64),
        "the honest export still verifies"
    );

    let truncated = &export[..export.len() - 2];
    assert!(
        verify_tenant_export(&chain, truncated, &a).is_err(),
        "tail-truncated export must fail completeness (HR-2c)"
    );

    let mut holed = export.clone();
    holed.remove(1);
    assert!(
        verify_tenant_export(&chain, &holed, &a).is_err(),
        "middle-dropped export must fail completeness (HR-2c)"
    );

    assert!(
        verify_tenant_export(&chain, &[], &a).is_err(),
        "empty export must fail completeness for a tenant with receipts (HR-2c)"
    );
}

/// HR-3 — mesh op replay across tenants. A validly signed
/// operation from tenant A presented to a node that hosts
/// only tenant B: rejected as UnknownTenant before any
/// signature work. The same op with its envelope tenant
/// rewritten to B: the peer declaration for B exists, so the
/// signature check runs — and fails, because the signature
/// covers the envelope as signed. Nothing lands in B.
#[test]
fn mesh_op_replayed_across_tenants_is_rejected() {
    let a = neutral();
    let b = local();
    let x_identity = NodeIdentity::from_seed_bytes(NodeId::new("node-x"), &[7u8; 32]);
    let x_pub = x_identity.public_key_hex();

    // Origin node X: hosts A, signs its own operations.
    let mut x = Kernel::bind_mesh(
        MemoryStore::new(),
        vec![operator_grant(&a)],
        Some(NodeIdentity::from_seed_bytes(
            NodeId::new("node-x"),
            &[7u8; 32],
        )),
        Vec::new(),
    )
    .expect("origin binds");
    let t = a.tenant_id;
    let tid = TenantId::new(t);
    executed(
        x.execute(
            &request(
                t,
                Some(principal(OPERATOR, None)),
                Command::CreateTenant {
                    tenant: tid.clone(),
                    configuration: Box::new(config_for(&a)),
                    founder: PersonId::new(FOUNDER),
                },
            ),
            NOW,
        ),
        "create tenant on origin",
    );
    executed(
        x.execute(
            &request(
                t,
                Some(principal(FOUNDER, Some(t))),
                Command::CreateOrganization {
                    tenant: tid.clone(),
                    organization: OrganizationId::new("org-1"),
                    name: "Org One".to_string(),
                },
            ),
            NOW,
        ),
        "create org on origin",
    );
    let cursor = x.receipts().expect("receipts").len() as u64 - 1;
    executed(
        x.execute(
            &request(
                t,
                Some(principal(FOUNDER, Some(t))),
                Command::CreateProject {
                    tenant: tid.clone(),
                    project: ProjectId::new("p-1"),
                    organization: OrganizationId::new("org-1"),
                    name: "Project One".to_string(),
                },
            ),
            NOW,
        ),
        "create project on origin",
    );
    let ops = x.export_ops(&tid, cursor).expect("export ops");
    assert_eq!(ops.len(), 1, "exactly the project op is offered");
    let op = ops.into_iter().next().expect("one op");

    // Receiver Y: hosts only B; declares node-x as a peer
    // FOR B (the most favourable forgery setup available —
    // the declaration is real, it just names the wrong
    // tenant for this op).
    let mut y = Kernel::bind_mesh(
        MemoryStore::new(),
        vec![operator_grant(&b)],
        Some(NodeIdentity::from_seed_bytes(
            NodeId::new("node-y"),
            &[9u8; 32],
        )),
        vec![PeerDeclaration {
            node: NodeId::new("node-x"),
            tenant: TenantId::new(b.tenant_id),
            public_key: x_pub,
        }],
    )
    .expect("receiver binds");
    executed(
        y.execute(
            &request(
                b.tenant_id,
                Some(principal(OPERATOR, None)),
                Command::CreateTenant {
                    tenant: TenantId::new(b.tenant_id),
                    configuration: Box::new(config_for(&b)),
                    founder: PersonId::new(FOUNDER),
                },
            ),
            NOW,
        ),
        "create tenant B on receiver",
    );

    // The honest op, replayed across the boundary.
    let out = y.import_op(&op, NOW);
    assert!(
        matches!(
            out,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::UnknownTenant,
                ..
            }
        ),
        "op for an unhosted tenant must reject as UnknownTenant: {out:?}"
    );

    // The forged op: envelope tenant rewritten to B.
    let mut forged = op.clone();
    forged.envelope.tenant = TenantId::new(b.tenant_id);
    let out = y.import_op(&forged, NOW);
    assert!(
        matches!(
            out,
            ImportOutcome::RejectedRemote {
                reason: RejectionReason::BadSignature,
                ..
            }
        ),
        "tenant-rewritten envelope must fail its signature: {out:?}"
    );

    // Nothing landed in B either way.
    let landed = y
        .store()
        .get_project(&TenantId::new(b.tenant_id), &ProjectId::new("p-1"))
        .expect("project read");
    assert!(landed.is_none(), "no cross-tenant project may exist");
}

/// HR-4 — grant escalation via composed commands. The
/// worker holds real capabilities (accept/decline/complete,
/// self-scoped). Composition attacks: promote himself,
/// mint a membership for a confederate, create a project.
/// Each step is a legitimate command *shape*; authority is
/// what's missing, and authority is what the pipeline
/// checks — in sequence, every time.
#[test]
fn grant_escalation_via_composed_commands_fails() {
    let spec = neutral();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    run_slice(&spec, &mut kernel);
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let bob = || Some(principal(WORKER, Some(t)));

    // Self-promotion.
    let out = kernel.execute(
        &request(
            t,
            bob(),
            Command::AssignRole {
                tenant: tid.clone(),
                membership: MembershipId::new("m-bob"),
                role: spec.admin_role.to_string(),
                expected_revision: Revision(2),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "self-promotion: {out:?}"
    );

    // Minting a confederate's membership.
    let out = kernel.execute(
        &request(
            t,
            bob(),
            Command::GrantMembership {
                tenant: tid.clone(),
                membership: MembershipId::new("m-mallory"),
                person: PersonId::new("mallory"),
                organization: OrganizationId::new("org-1"),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "confederate membership: {out:?}"
    );

    // Project creation (admin capability) directly.
    let out = kernel.execute(
        &request(
            t,
            bob(),
            Command::CreateProject {
                tenant: tid.clone(),
                project: ProjectId::new("p-escalated"),
                organization: OrganizationId::new("org-1"),
                name: "Escalated".to_string(),
            },
        ),
        NOW,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "project creation: {out:?}"
    );
}
