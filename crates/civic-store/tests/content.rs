//! Phase 7: Content documents / revisions / publication.
//!
//! The centre of the phase is F-06's second half: the source
//! kept page copy and admin configuration as whole JSON values
//! in `page_content` rows, saved by whole-blob upsert — every
//! save overwrote the entire document, concurrent editors
//! silently destroyed each other, and nothing distinguished
//! the draft an editor was halfway through from the copy a
//! reader was looking at.
//!
//! Here content is revisioned entities: a body lives on
//! immutable ContentRevisions, editing mints a new one against
//! an expected revision (a stale editor gets a typed Conflict,
//! and a racing editor mints nothing at all), and publication
//! is a pointer moved only by command — what readers see is
//! exactly the published revision, never a half-edited draft.
//! Drafts are private by kernel question: author and content
//! reviewers read them, everyone else gets a typed denial.
//! Announcements are a document kind plus the Phase 6 outbox,
//! composed — no broadcast primitive, no parallel system.

mod common;

use civic_core::store::{ContentDocumentStore, OutboxStore};
use civic_core::{
    verify_chain, Command, ContentDocumentId, ContentSection, DenyReason, ExecutionOutcome, Kernel,
    MembershipId, NotificationChannel, NotificationClass, NotificationPreferenceId, OrganizationId,
    OutboxEntryId, OutboxState, PersonId, PublicationState, ReadOutcome, ReceiptEvent, Repository,
    Revision, RoleDefinition, SuppressionReason, TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, neutral, operator_grant, principal, request, TenantSpec,
    FOUNDER, NOW, OPERATOR,
};
use std::sync::{Arc, Barrier, Mutex};

const EDITOR: &str = "Editor";
const CONTENT_REVIEWER: &str = "ContentReviewer";
const BOB: &str = "bob";
const CAROL: &str = "carol";
const DAVE: &str = "dave";
const MIA: &str = "mia";
const ANNOUNCEMENTS: &str = "announcements";

/// The shared fixture config, extended for Phase 7: the admin
/// role gains the content actions and notification queueing;
/// the worker role gains content authoring (self-only — its
/// holders author and revise *their own* documents) and
/// preference setting; an Editor role (any-subject content
/// authority plus the read-side `content.review`) and a
/// ContentReviewer role (the read-side authority alone) are
/// added. Configuration differs; the kernel does not.
fn content_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "content.create",
                    "content.revise",
                    "content.publish",
                    "content.withdraw",
                    "notification.queue",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
        if def.name == spec.worker_role {
            def.capability_actions.extend(
                ["content.create", "content.revise", "preference.set"]
                    .iter()
                    .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: EDITOR.to_string(),
        capability_actions: vec![
            "content.create".to_string(),
            "content.revise".to_string(),
            "content.publish".to_string(),
            "content.withdraw".to_string(),
            "content.review".to_string(),
        ],
        any_subject: true,
    });
    cfg.role_definitions.push(RoleDefinition {
        name: CONTENT_REVIEWER.to_string(),
        capability_actions: vec!["content.review".to_string()],
        any_subject: true,
    });
    cfg
}

/// A booted tenant with founder + organization, on the
/// content configuration.
fn boot_content<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    exec_ok(
        kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(content_config(spec)),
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
    let _ = kernel.execute(
        &request(
            t,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        ),
        NOW,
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

/// A cast: bob and carol as members, dave as editor, mia as
/// content reviewer.
fn boot_cast<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    boot_content(spec, kernel);
    let member = spec.worker_role;
    add_member(kernel, spec, BOB, member);
    add_member(kernel, spec, CAROL, member);
    add_member(kernel, spec, DAVE, EDITOR);
    add_member(kernel, spec, MIA, CONTENT_REVIEWER);
}

fn sections(pairs: &[(&str, &str)]) -> Vec<ContentSection> {
    pairs
        .iter()
        .map(|(k, b)| ContentSection {
            key: k.to_string(),
            heading: String::new(),
            body: b.to_string(),
        })
        .collect()
}

fn create_doc<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    document: &str,
    kind: &str,
    author: &str,
    body: Vec<ContentSection>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::CreateDocument {
                tenant: TenantId::new(spec.tenant_id),
                document: ContentDocumentId::new(document),
                kind: kind.to_string(),
                title: format!("Title of {document}"),
                author: PersonId::new(author),
                sections: body,
            },
        ),
        NOW,
    )
}

fn revise_doc<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    document: &str,
    body: Vec<ContentSection>,
    expected_revision: u64,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::ReviseDocument {
                tenant: TenantId::new(spec.tenant_id),
                document: ContentDocumentId::new(document),
                sections: body,
                expected_revision: Revision(expected_revision),
            },
        ),
        NOW,
    )
}

fn publish_doc<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    document: &str,
    content_revision: u64,
    expected_revision: u64,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::PublishDocument {
                tenant: TenantId::new(spec.tenant_id),
                document: ContentDocumentId::new(document),
                content_revision,
                expected_revision: Revision(expected_revision),
            },
        ),
        NOW,
    )
}

fn withdraw_doc<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    document: &str,
    expected_revision: u64,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::WithdrawDocument {
                tenant: TenantId::new(spec.tenant_id),
                document: ContentDocumentId::new(document),
                expected_revision: Revision(expected_revision),
            },
        ),
        NOW,
    )
}

fn published<S: Repository>(
    kernel: &Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    document: &str,
) -> ReadOutcome<civic_core::ContentRevision> {
    kernel.published_content(
        &TenantId::new(spec.tenant_id),
        &ContentDocumentId::new(document),
        Some(&principal(who, Some(spec.tenant_id))),
    )
}

fn doc_events<S: Repository>(kernel: &Kernel<S>, document: &str) -> Vec<ReceiptEvent> {
    kernel
        .receipts()
        .expect("receipts")
        .iter()
        .filter(|r| r.entity == document)
        .map(|r| r.event)
        .collect()
}

// ----------------------------------------------------------------
// The workflow, end to end: author creates a draft, revises
// it, an editor publishes the FIRST revision, the author
// revises again (readers unmoved), the editor publishes the
// new revision, then withdraws it. The receipt chain records
// every act in order and verifies.
// ----------------------------------------------------------------
#[test]
fn content_workflow_end_to_end() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    let v1 = sections(&[("intro", "Welcome, neighbours."), ("rules", "Be kind.")]);
    let v2 = sections(&[
        ("intro", "Welcome, neighbours!"),
        ("rules", "Be kind. Twice."),
    ]);
    let v3 = sections(&[("intro", "Welcome, all."), ("rules", "Be kind. Always.")]);

    assert!(create_doc(&mut kernel, &spec, BOB, "doc-1", "page", BOB, v1.clone()).is_executed());
    // A draft is not readable through the reader's door.
    assert!(matches!(
        published(&kernel, &spec, CAROL, "doc-1"),
        ReadOutcome::Denied(DenyReason::InvalidState { .. })
    ));
    assert!(revise_doc(&mut kernel, &spec, BOB, "doc-1", v2.clone(), 1).is_executed());
    // The editor publishes revision 1 — not the latest.
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-1", 1, 2).is_executed());
    match published(&kernel, &spec, CAROL, "doc-1") {
        ReadOutcome::Granted(r) => {
            assert_eq!(r.content_revision, 1);
            assert_eq!(r.sections, v1);
        }
        other => panic!("expected published revision 1, got {other:?}"),
    }
    // The author revises again; readers stay on revision 1.
    assert!(revise_doc(&mut kernel, &spec, BOB, "doc-1", v3.clone(), 3).is_executed());
    match published(&kernel, &spec, CAROL, "doc-1") {
        ReadOutcome::Granted(r) => assert_eq!(r.content_revision, 1),
        other => panic!("readers must stay on revision 1, got {other:?}"),
    }
    // Publish the new revision; withdraw; the reader's door
    // closes with a typed denial, and the document keeps its
    // last-published revision on the record.
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-1", 3, 4).is_executed());
    match published(&kernel, &spec, CAROL, "doc-1") {
        ReadOutcome::Granted(r) => {
            assert_eq!(r.content_revision, 3);
            assert_eq!(r.sections, v3);
        }
        other => panic!("expected published revision 3, got {other:?}"),
    }
    assert!(withdraw_doc(&mut kernel, &spec, DAVE, "doc-1", 5).is_executed());
    assert!(matches!(
        published(&kernel, &spec, CAROL, "doc-1"),
        ReadOutcome::Denied(DenyReason::InvalidState { .. })
    ));
    let doc = kernel
        .store()
        .get_document(
            &TenantId::new(spec.tenant_id),
            &ContentDocumentId::new("doc-1"),
        )
        .expect("store")
        .expect("document exists");
    assert_eq!(doc.state, PublicationState::Withdrawn);
    assert_eq!(doc.published_revision, Some(3));
    assert_eq!(doc.current_revision, 3);

    assert_eq!(
        doc_events(&kernel, "doc-1"),
        vec![
            ReceiptEvent::DocumentCreated,
            ReceiptEvent::DocumentRevised,
            ReceiptEvent::DocumentPublished,
            ReceiptEvent::DocumentRevised,
            ReceiptEvent::DocumentPublished,
            ReceiptEvent::DocumentWithdrawn,
        ]
    );
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
}

// ----------------------------------------------------------------
// The publish pointer names exactly one revision. Revising
// after publishing moves nothing a reader can observe until
// a new PublishDocument moves the pointer — and the pointer
// may move BACK to an older revision (rollback is
// republishing what was, not editing history). Publishing a
// revision that does not exist is refused, typed.
// ----------------------------------------------------------------
#[test]
fn publish_pointer_names_exactly_one_revision() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    let v1 = sections(&[("body", "First text.")]);
    let v2 = sections(&[("body", "Second text.")]);
    let v3 = sections(&[("body", "Third text.")]);

    assert!(create_doc(&mut kernel, &spec, BOB, "doc-p", "page", BOB, v1.clone()).is_executed());
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-p", 1, 1).is_executed());
    assert!(revise_doc(&mut kernel, &spec, BOB, "doc-p", v2, 2).is_executed());
    assert!(revise_doc(&mut kernel, &spec, BOB, "doc-p", v3.clone(), 3).is_executed());
    match published(&kernel, &spec, CAROL, "doc-p") {
        ReadOutcome::Granted(r) => {
            assert_eq!(r.content_revision, 1);
            assert_eq!(r.sections, v1);
        }
        other => panic!("pointer must still name revision 1, got {other:?}"),
    }
    // Forward to 3, then back to 1: both are publishes of
    // revisions that exist.
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-p", 3, 4).is_executed());
    match published(&kernel, &spec, CAROL, "doc-p") {
        ReadOutcome::Granted(r) => assert_eq!(r.sections, v3),
        other => panic!("pointer must name revision 3, got {other:?}"),
    }
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-p", 1, 5).is_executed());
    match published(&kernel, &spec, CAROL, "doc-p") {
        ReadOutcome::Granted(r) => assert_eq!(r.sections, v1),
        other => panic!("rollback must name revision 1 again, got {other:?}"),
    }
    // A revision beyond the latest does not exist: typed
    // refusal, pointer unmoved. Revision 0 is not a revision:
    // schema refusal.
    assert!(matches!(
        publish_doc(&mut kernel, &spec, DAVE, "doc-p", 9, 6),
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
    ));
    assert!(matches!(
        publish_doc(&mut kernel, &spec, DAVE, "doc-p", 0, 6),
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))
    ));
    match published(&kernel, &spec, CAROL, "doc-p") {
        ReadOutcome::Granted(r) => assert_eq!(r.content_revision, 1),
        other => panic!("failed publishes must not move the pointer, got {other:?}"),
    }
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
}

// ----------------------------------------------------------------
// F-06 under concurrency for content: two editors race
// ReviseDocument on the same document from the same expected
// revision, barrier-released through the full pipeline.
// Exactly one executes; the loser receives a typed Conflict
// naming the revision the winner created — and, because the
// kernel checks the revision before minting, the loser leaves
// NO orphan content revision behind. The document holds
// exactly the winner's new revision.
// ----------------------------------------------------------------
#[test]
fn racing_editors_exactly_one_revision_minted() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    assert!(create_doc(
        &mut kernel,
        &spec,
        BOB,
        "doc-race",
        "page",
        BOB,
        sections(&[("body", "Original.")])
    )
    .is_executed());
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let kernel = Arc::new(Mutex::new(kernel));
    let barrier = Arc::new(Barrier::new(2));

    let race = |who: &'static str, text: &'static str| {
        let kernel = Arc::clone(&kernel);
        let barrier = Arc::clone(&barrier);
        let tid = tid.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let req = request(
                t,
                Some(principal(who, Some(t))),
                Command::ReviseDocument {
                    tenant: tid,
                    document: ContentDocumentId::new("doc-race"),
                    sections: sections(&[("body", text)]),
                    expected_revision: Revision(1),
                },
            );
            kernel.lock().expect("kernel lock").execute(&req, NOW)
        })
    };
    // The founder (admin) and the editor both hold
    // any-subject revise authority over bob's document.
    let h1 = race(FOUNDER, "Alice's edit.");
    let h2 = race(DAVE, "Dave's edit.");
    let outcomes = vec![h1.join().expect("racer 1"), h2.join().expect("racer 2")];

    let executed = outcomes.iter().filter(|o| o.is_executed()).count();
    assert_eq!(executed, 1, "exactly one editor may win: {outcomes:?}");
    let loser = outcomes
        .iter()
        .find(|o| !o.is_executed())
        .expect("a loser exists");
    match loser {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 1);
            assert_eq!(c.actual, 2);
        }
        other => panic!("the loser must receive a typed Conflict, got {other:?}"),
    }

    let kernel = kernel.lock().expect("kernel lock");
    let doc = kernel
        .store()
        .get_document(&TenantId::new(t), &ContentDocumentId::new("doc-race"))
        .expect("store")
        .expect("document exists");
    assert_eq!(doc.current_revision, 2);
    assert_eq!(doc.revision, Revision(2));
    // Exactly two content revisions exist: the original and
    // the winner's. The loser minted nothing.
    let revisions = kernel
        .store()
        .revisions_for_document(&TenantId::new(t), &ContentDocumentId::new("doc-race"))
        .expect("store");
    assert_eq!(
        revisions.len(),
        2,
        "the loser must mint nothing: {revisions:?}"
    );
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
}

// ----------------------------------------------------------------
// Draft invisibility, typed: the author reads the draft; a
// content reviewer reads it; a fellow member receives a
// MissingCapability denial (not an empty result); the
// unauthenticated receive Unauthenticated; a ghost id is
// NotFound; the same id under another tenant is a boundary
// violation. The reader's door (published_content) serves no
// draft to anyone, author included.
// ----------------------------------------------------------------
#[test]
fn draft_invisibility_is_typed() {
    let cute = cute_city();
    let neutral_spec = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neutral_spec)],
    )
    .expect("bind");
    boot_cast(&cute, &mut kernel);
    boot_content(&neutral_spec, &mut kernel);
    let draft = sections(&[("body", "Unpublished thoughts.")]);
    assert!(create_doc(
        &mut kernel,
        &cute,
        BOB,
        "doc-draft",
        "page",
        BOB,
        draft.clone()
    )
    .is_executed());
    let t = TenantId::new(cute.tenant_id);
    let doc_id = ContentDocumentId::new("doc-draft");

    // The author reads the current body.
    match kernel.document_content(
        &t,
        &doc_id,
        Some(&principal(BOB, Some(cute.tenant_id))),
        NOW,
    ) {
        ReadOutcome::Granted((doc, rev)) => {
            assert_eq!(doc.state, PublicationState::Draft);
            assert_eq!(rev.sections, draft);
        }
        other => panic!("author must read the draft, got {other:?}"),
    }
    // A content reviewer reads it.
    assert!(matches!(
        kernel.document_content(
            &t,
            &doc_id,
            Some(&principal(MIA, Some(cute.tenant_id))),
            NOW
        ),
        ReadOutcome::Granted(_)
    ));
    // A fellow member: typed denial, never an empty result.
    assert!(matches!(
        kernel.document_content(
            &t,
            &doc_id,
            Some(&principal(CAROL, Some(cute.tenant_id))),
            NOW
        ),
        ReadOutcome::Denied(DenyReason::MissingCapability { .. })
    ));
    // Unauthenticated: typed denial.
    assert!(matches!(
        kernel.document_content(&t, &doc_id, None, NOW),
        ReadOutcome::Denied(DenyReason::Unauthenticated)
    ));
    // A ghost id: NotFound — a different fact from the denial
    // above, and the two are never collapsed.
    assert!(matches!(
        kernel.document_content(
            &t,
            &ContentDocumentId::new("doc-ghost"),
            Some(&principal(MIA, Some(cute.tenant_id))),
            NOW
        ),
        ReadOutcome::Denied(DenyReason::NotFound { .. })
    ));
    // The same id under the other tenant: boundary violation.
    assert!(matches!(
        kernel.document_content(
            &TenantId::new(neutral_spec.tenant_id),
            &doc_id,
            Some(&principal(BOB, Some(neutral_spec.tenant_id))),
            NOW
        ),
        ReadOutcome::BoundaryViolation(_)
    ));
    // The reader's door serves no draft — not even to its
    // author.
    assert!(matches!(
        kernel.published_content(&t, &doc_id, Some(&principal(BOB, Some(cute.tenant_id)))),
        ReadOutcome::Denied(DenyReason::InvalidState { .. })
    ));
}

// ----------------------------------------------------------------
// Announcements (autopsy row 37), converted by composition: an
// announcement is a document of the tenant's announcement
// kind, published; notifying members is the Phase 6 outbox,
// queued per member by a principal holding the queue
// capability, carrying the published body the client read
// through the published question. Consent still governs
// delivery — bob opted in and is Pending; carol did not and
// is Suppressed — while publication itself is readable by
// both: delivery consent and publication are different facts.
// ----------------------------------------------------------------
#[test]
fn announcement_composes_document_and_outbox() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    let body = sections(&[("body", "The hall is booked for Saturday.")]);
    assert!(create_doc(
        &mut kernel,
        &spec,
        FOUNDER,
        "ann-1",
        "announcement",
        FOUNDER,
        body.clone()
    )
    .is_executed());
    assert!(publish_doc(&mut kernel, &spec, FOUNDER, "ann-1", 1, 1).is_executed());

    // Bob opts in to announcements on email; carol records
    // nothing.
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    assert!(kernel
        .execute(
            &request(
                t,
                Some(principal(BOB, Some(t))),
                Command::SetNotificationPreference {
                    tenant: tid.clone(),
                    preference: NotificationPreferenceId::new("pref-bob-ann"),
                    person: PersonId::new(BOB),
                    channel: NotificationChannel::Email,
                    category: ANNOUNCEMENTS.to_string(),
                    opted_in: true,
                    expected_revision: None,
                },
            ),
            NOW,
        )
        .is_executed());

    // The notifying client reads the published body through
    // the published question and queues per member — the
    // composition a deployment's announcement feature is.
    let published_body = match published(&kernel, &spec, FOUNDER, "ann-1") {
        ReadOutcome::Granted(r) => r.sections[0].body.clone(),
        other => panic!("announcement must be published, got {other:?}"),
    };
    for (entry, recipient) in [("ann-entry-bob", BOB), ("ann-entry-carol", CAROL)] {
        assert!(kernel
            .execute(
                &request(
                    t,
                    Some(principal(FOUNDER, Some(t))),
                    Command::QueueNotification {
                        tenant: tid.clone(),
                        entry: OutboxEntryId::new(entry),
                        recipient: PersonId::new(recipient),
                        channel: NotificationChannel::Email,
                        category: ANNOUNCEMENTS.to_string(),
                        class: NotificationClass::Optional,
                        subject: "Announcement".to_string(),
                        body: published_body.clone(),
                        related_message: None,
                    },
                ),
                NOW,
            )
            .is_executed());
    }
    let entry_state = |kernel: &Kernel<MemoryStore>, id: &str| {
        kernel
            .store()
            .get_outbox_entry(&tid, &OutboxEntryId::new(id))
            .expect("store")
            .expect("entry exists")
            .state
    };
    assert_eq!(entry_state(&kernel, "ann-entry-bob"), OutboxState::Pending);
    assert_eq!(
        entry_state(&kernel, "ann-entry-carol"),
        OutboxState::Suppressed(SuppressionReason::NoOptInRecorded)
    );
    // Carol's suppressed delivery does not make the
    // announcement itself unreadable: publication is the
    // document's fact, consent is the delivery's.
    assert!(matches!(
        published(&kernel, &spec, CAROL, "ann-1"),
        ReadOutcome::Granted(_)
    ));
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
}

// ----------------------------------------------------------------
// State-machine and schema discipline: withdrawing what was
// never published (or is already withdrawn) is a typed
// InvalidState; duplicate ids are AlreadyExists; malformed
// bodies are SchemaInvalid; a stale revise conflicts; a
// self-only author cannot revise another's document but can
// revise their own; a withdrawn document can be republished.
// ----------------------------------------------------------------
#[test]
fn document_state_machine_discipline() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    let v1 = sections(&[("body", "Text.")]);

    assert!(create_doc(&mut kernel, &spec, BOB, "doc-s", "page", BOB, v1.clone()).is_executed());
    // Duplicate id.
    assert!(matches!(
        create_doc(&mut kernel, &spec, BOB, "doc-s", "page", BOB, v1.clone()),
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. })
    ));
    // Withdraw a draft: not Published.
    assert!(matches!(
        withdraw_doc(&mut kernel, &spec, DAVE, "doc-s", 1),
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
    ));
    // Malformed bodies are schema refusals before any state
    // is touched: no sections, a duplicated section key, an
    // empty section body.
    assert!(matches!(
        create_doc(&mut kernel, &spec, BOB, "doc-bad-1", "page", BOB, vec![]),
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))
    ));
    assert!(matches!(
        create_doc(
            &mut kernel,
            &spec,
            BOB,
            "doc-bad-2",
            "page",
            BOB,
            sections(&[("a", "one"), ("a", "two")])
        ),
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))
    ));
    assert!(matches!(
        create_doc(
            &mut kernel,
            &spec,
            BOB,
            "doc-bad-3",
            "page",
            BOB,
            sections(&[("a", "")])
        ),
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))
    ));
    // A stale revise conflicts, naming both revisions.
    assert!(revise_doc(
        &mut kernel,
        &spec,
        BOB,
        "doc-s",
        sections(&[("body", "New.")]),
        1
    )
    .is_executed());
    assert!(matches!(
        revise_doc(&mut kernel, &spec, BOB, "doc-s", v1.clone(), 1),
        ExecutionOutcome::Conflict(c) if c.expected == 1 && c.actual == 2
    ));
    // Subject discipline: alice's document is beyond bob's
    // self-only revise capability; his own is not.
    assert!(create_doc(
        &mut kernel,
        &spec,
        FOUNDER,
        "doc-alice",
        "page",
        FOUNDER,
        v1.clone()
    )
    .is_executed());
    assert!(matches!(
        revise_doc(&mut kernel, &spec, BOB, "doc-alice", v1.clone(), 1),
        ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
    ));
    assert!(revise_doc(&mut kernel, &spec, BOB, "doc-s", v1.clone(), 2).is_executed());
    // Publish, withdraw, withdraw again (typed refusal),
    // republish: a withdrawn document returns to Published by
    // command, naming an existing revision.
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-s", 1, 3).is_executed());
    assert!(withdraw_doc(&mut kernel, &spec, DAVE, "doc-s", 4).is_executed());
    assert!(matches!(
        withdraw_doc(&mut kernel, &spec, DAVE, "doc-s", 5),
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
    ));
    assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-s", 1, 5).is_executed());
    assert!(matches!(
        published(&kernel, &spec, CAROL, "doc-s"),
        ReadOutcome::Granted(_)
    ));
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
}

// ----------------------------------------------------------------
// The append-log adapter replays content state to an
// identical digest, and the replayed document still answers
// both read questions: the published revision through the
// reader's door, the newer draft revision only to its author
// and reviewers.
// ----------------------------------------------------------------
#[test]
fn content_survives_append_log_replay() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/p7-content-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let spec = cute_city();
    let (digest_before, receipts_before) = {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
        boot_cast(&spec, &mut kernel);
        assert!(create_doc(
            &mut kernel,
            &spec,
            BOB,
            "doc-r",
            "page",
            BOB,
            sections(&[("body", "Replayed text.")])
        )
        .is_executed());
        assert!(publish_doc(&mut kernel, &spec, DAVE, "doc-r", 1, 1).is_executed());
        assert!(revise_doc(
            &mut kernel,
            &spec,
            BOB,
            "doc-r",
            sections(&[("body", "Draftier text.")]),
            2
        )
        .is_executed());
        let digest = kernel.store().digest();
        let receipts = kernel.receipts().expect("receipts").len();
        (digest, receipts)
    };
    // The digest is compared on the reopened store BEFORE
    // rebinding: bootstrap grants are additive at bind
    // (Phase 3's recorded lesson).
    let store = AppendLogStore::open(path.clone()).expect("reopen log");
    assert_eq!(store.digest(), digest_before);
    let kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("rebind");
    assert_eq!(kernel.receipts().expect("receipts").len(), receipts_before);
    let t = TenantId::new(spec.tenant_id);
    let doc_id = ContentDocumentId::new("doc-r");
    // Readers still see revision 1; the author sees the
    // current draft (revision 2); a fellow member is denied
    // the draft.
    match kernel.published_content(&t, &doc_id, Some(&principal(CAROL, Some(spec.tenant_id)))) {
        ReadOutcome::Granted(r) => assert_eq!(r.sections[0].body, "Replayed text."),
        other => panic!("published content must survive replay, got {other:?}"),
    }
    match kernel.document_content(
        &t,
        &doc_id,
        Some(&principal(BOB, Some(spec.tenant_id))),
        NOW,
    ) {
        ReadOutcome::Granted((_, r)) => assert_eq!(r.sections[0].body, "Draftier text."),
        other => panic!("author draft must survive replay, got {other:?}"),
    }
    assert!(matches!(
        kernel.document_content(
            &t,
            &doc_id,
            Some(&principal(CAROL, Some(spec.tenant_id))),
            NOW
        ),
        ReadOutcome::Denied(DenyReason::MissingCapability { .. })
    ));
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
    let _ = std::fs::remove_file(&path);
}
