//! Phase 5: Forms / Submissions / private file references.
//!
//! The centre of the phase is F-04 (ST-04): the source kept
//! applicant attachments in a PUBLIC bucket, world-readable by
//! URL until migration 072. Here a FileReference has no URL,
//! no public-read path, and no ambient access — the only way
//! to it is the kernel's `file_access` question, answered from
//! ownership and explicit grants, fail-closed.
//! `private_upload_never_publicly_readable` is ST-04's named
//! test. Around it: versioned form definitions with pinned
//! submission revisions, structured answers validated against
//! the pinned revision, review with Phase 2's reason
//! discipline, and submission privacy as a typed denial.

mod common;

use civic_core::store::{FileAccessGrantStore, FileReferenceStore, FormDefinitionStore};
use civic_core::{
    verify_chain, Answer, AnswerValue, Command, DenyReason, ExecutionOutcome, FieldKind,
    FileAttachment, FileGrantId, FileGrantState, FileReferenceId, FormDefinitionId,
    FormFieldDefinition, Kernel, MembershipId, OrganizationId, PersonId, ReadOutcome, ReceiptEvent,
    Repository, ReviewDecision, Revision, RoleDefinition, SubmissionId, SubmissionState,
    TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, neutral, operator_grant, principal, request, TenantSpec,
    FOUNDER, NOW, OPERATOR,
};

const APPLICANT: &str = "Applicant";
const REVIEWER: &str = "FormReviewer";
const SELF_REVIEWER: &str = "SelfReviewer";
const BOB: &str = "bob";
const CAROL: &str = "carol";
const DAVE: &str = "dave";

/// sha256 of "test" — a well-formed content digest.
const DIGEST: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

/// The shared fixture config, extended for Phase 5: the admin
/// role gains the form/submission/file actions; an Applicant
/// role (self-only: submit own forms, attach own files) and a
/// Reviewer role (any-subject: review submissions) exist.
/// Configuration differs; the kernel does not.
fn forms_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "form.define",
                    "submission.submit",
                    "submission.review",
                    "file.attach",
                    "file.grant",
                    "file.revoke",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: APPLICANT.to_string(),
        // Self-only throughout: an applicant submits and
        // attaches their own, and may grant/revoke access to
        // their own files — the subject check confines the
        // grant actions to files they own.
        capability_actions: vec![
            "submission.submit".to_string(),
            "file.attach".to_string(),
            "file.grant".to_string(),
            "file.revoke".to_string(),
        ],
        any_subject: false,
    });
    cfg.role_definitions.push(RoleDefinition {
        name: REVIEWER.to_string(),
        capability_actions: vec!["submission.review".to_string()],
        any_subject: true,
    });
    cfg.role_definitions.push(RoleDefinition {
        name: SELF_REVIEWER.to_string(),
        capability_actions: vec!["submission.review".to_string()],
        any_subject: false,
    });
    cfg
}

/// A booted tenant with founder + organization, on the forms
/// configuration.
fn boot_forms<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    exec_ok(
        kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(forms_config(spec)),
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
    add_member_membership(kernel, spec, person, &format!("m-{person}"), role);
}

/// Add a person (if new) with an additional membership + role.
fn add_member_membership<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    person: &str,
    membership: &str,
    role: &str,
) {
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
            membership: MembershipId::new(membership),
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
            membership: MembershipId::new(membership),
            role: role.to_string(),
            expected_revision: Revision(1),
        },
        "assign role",
    );
}

fn text_field(key: &str, required: bool) -> FormFieldDefinition {
    FormFieldDefinition {
        key: key.to_string(),
        kind: FieldKind::Text,
        required,
        choices: vec![],
    }
}

fn number_field(key: &str, required: bool) -> FormFieldDefinition {
    FormFieldDefinition {
        key: key.to_string(),
        kind: FieldKind::Number,
        required,
        choices: vec![],
    }
}

fn bool_field(key: &str, required: bool) -> FormFieldDefinition {
    FormFieldDefinition {
        key: key.to_string(),
        kind: FieldKind::Boolean,
        required,
        choices: vec![],
    }
}

fn choice_field(key: &str, required: bool, choices: &[&str]) -> FormFieldDefinition {
    FormFieldDefinition {
        key: key.to_string(),
        kind: FieldKind::Choice,
        required,
        choices: choices.iter().map(|s| s.to_string()).collect(),
    }
}

fn file_field(key: &str, required: bool) -> FormFieldDefinition {
    FormFieldDefinition {
        key: key.to_string(),
        kind: FieldKind::File,
        required,
        choices: vec![],
    }
}

fn define_form<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    form: &str,
    fields: Vec<FormFieldDefinition>,
    expected_revision: Option<Revision>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::DefineForm {
                tenant: TenantId::new(spec.tenant_id),
                form: FormDefinitionId::new(form),
                name: form.to_string(),
                fields,
                expected_revision,
            },
        ),
        NOW,
    )
}

fn submit<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    submission: &str,
    form: &str,
    answers: Vec<Answer>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::SubmitForm {
                tenant: TenantId::new(spec.tenant_id),
                submission: SubmissionId::new(submission),
                form: FormDefinitionId::new(form),
                answers,
                person: PersonId::new(who),
            },
        ),
        NOW,
    )
}

fn review<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    submission: &str,
    decision: ReviewDecision,
    reason: Option<&str>,
    expected_revision: Revision,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::ReviewSubmission {
                tenant: TenantId::new(spec.tenant_id),
                submission: SubmissionId::new(submission),
                decision,
                reason: reason.map(|s| s.to_string()),
                expected_revision,
            },
        ),
        NOW,
    )
}

fn attach<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    file: &str,
    owner: &str,
    attached_to: FileAttachment,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::AttachFile {
                tenant: TenantId::new(spec.tenant_id),
                file: FileReferenceId::new(file),
                owner: PersonId::new(owner),
                content_digest: DIGEST.to_string(),
                media_type: "application/pdf".to_string(),
                size_bytes: 1024,
                attached_to,
            },
        ),
        NOW,
    )
}

fn grant_access<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    grant: &str,
    file: &str,
    grantee: &str,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::GrantFileAccess {
                tenant: TenantId::new(spec.tenant_id),
                grant: FileGrantId::new(grant),
                file: FileReferenceId::new(file),
                grantee: PersonId::new(grantee),
            },
        ),
        NOW,
    )
}

fn revoke_access<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    grant: &str,
    expected_revision: Revision,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::RevokeFileAccess {
                tenant: TenantId::new(spec.tenant_id),
                grant: FileGrantId::new(grant),
                expected_revision,
            },
        ),
        NOW,
    )
}

fn access<S: Repository>(
    kernel: &Kernel<S>,
    spec: &TenantSpec,
    file: &str,
    who: Option<&str>,
) -> ReadOutcome<civic_core::FileReference> {
    let p = who.map(|w| principal(w, Some(spec.tenant_id)));
    kernel.file_access(
        &TenantId::new(spec.tenant_id),
        &FileReferenceId::new(file),
        p.as_ref(),
    )
}

fn answers_of<S: Repository>(
    kernel: &Kernel<S>,
    spec: &TenantSpec,
    submission: &str,
    who: Option<&str>,
) -> ReadOutcome<civic_core::Submission> {
    let p = who.map(|w| principal(w, Some(spec.tenant_id)));
    kernel.submission_answers(
        &TenantId::new(spec.tenant_id),
        &SubmissionId::new(submission),
        p.as_ref(),
        NOW,
    )
}

fn stored_submission<S: Repository>(
    kernel: &Kernel<S>,
    spec: &TenantSpec,
    id: &str,
) -> civic_core::Submission {
    kernel
        .store()
        .get_submission(&TenantId::new(spec.tenant_id), &SubmissionId::new(id))
        .expect("read submission")
        .expect("submission exists")
}

fn text_answer(field: &str, value: &str) -> Answer {
    Answer {
        field: field.to_string(),
        value: AnswerValue::Text(value.to_string()),
    }
}

#[test]
fn forms_workflow_end_to_end() {
    let spec = cute_city();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    boot_forms(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, APPLICANT);
    add_member(&mut kernel, &spec, CAROL, REVIEWER);

    // The camp application, domain removed: v1 has a text name,
    // an optional vehicle, a night count, an optional file.
    let v1 = vec![
        text_field("name", true),
        text_field("vehicle", false),
        number_field("nights", true),
        file_field("photo", false),
    ];
    assert!(define_form(&mut kernel, &spec, FOUNDER, "application", v1, None).is_executed());

    // Bob attaches his photo, bound to himself, then answers.
    assert!(attach(
        &mut kernel,
        &spec,
        BOB,
        "file-1",
        BOB,
        FileAttachment::Person(PersonId::new(BOB))
    )
    .is_executed());
    let answers = vec![
        text_answer("name", "Bob"),
        Answer {
            field: "nights".to_string(),
            value: AnswerValue::Number(3),
        },
        Answer {
            field: "photo".to_string(),
            value: AnswerValue::File(FileReferenceId::new("file-1")),
        },
    ];
    assert!(submit(&mut kernel, &spec, BOB, "sub-1", "application", answers).is_executed());
    let sub1 = stored_submission(&kernel, &spec, "sub-1");
    assert_eq!(sub1.form_revision, 1, "sub-1 pins definition revision 1");
    assert_eq!(sub1.state, SubmissionState::Submitted);

    // The form evolves: vehicle/photo go, a waiver arrives.
    // Redefinition mints revision 2 and never touches revision 1.
    let v2 = vec![
        text_field("name", true),
        number_field("nights", true),
        bool_field("waiver", true),
    ];
    assert!(define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        v2,
        Some(Revision(1))
    )
    .is_executed());
    let revisions = kernel
        .store()
        .revisions_for_form(
            &TenantId::new(spec.tenant_id),
            &FormDefinitionId::new("application"),
        )
        .expect("read revisions");
    assert_eq!(revisions.len(), 2, "both definition revisions are stored");
    let sub1_after = stored_submission(&kernel, &spec, "sub-1");
    assert_eq!(
        sub1_after, sub1,
        "redefinition left the pinned submission byte-identical"
    );

    // A new submission answers revision 2 — and needs no photo.
    let answers2 = vec![
        text_answer("name", "Bob"),
        Answer {
            field: "nights".to_string(),
            value: AnswerValue::Number(2),
        },
        Answer {
            field: "waiver".to_string(),
            value: AnswerValue::Boolean(true),
        },
    ];
    assert!(submit(&mut kernel, &spec, BOB, "sub-2", "application", answers2).is_executed());
    assert_eq!(stored_submission(&kernel, &spec, "sub-2").form_revision, 2);

    // Review: accept sub-1, decline sub-2 with a reason.
    assert!(review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-1",
        ReviewDecision::Accept,
        None,
        Revision(1)
    )
    .is_executed());
    let sub1 = stored_submission(&kernel, &spec, "sub-1");
    assert_eq!(sub1.state, SubmissionState::Accepted);
    assert_eq!(sub1.reviewed_by, Some(PersonId::new(CAROL)));
    assert!(review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-2",
        ReviewDecision::Decline,
        Some("waiver unsigned"),
        Revision(1)
    )
    .is_executed());
    let sub2 = stored_submission(&kernel, &spec, "sub-2");
    assert_eq!(sub2.state, SubmissionState::Declined);
    assert_eq!(sub2.review_note.as_deref(), Some("waiver unsigned"));

    // The phase's receipt events, in order, on a chain that
    // verifies.
    let receipts = kernel.receipts().expect("receipts");
    verify_chain(&receipts).expect("chain verifies");
    let phase5: Vec<ReceiptEvent> = receipts
        .iter()
        .map(|r| r.event)
        .filter(|e| {
            matches!(
                e,
                ReceiptEvent::FormDefined
                    | ReceiptEvent::FormSubmitted
                    | ReceiptEvent::SubmissionReviewed
                    | ReceiptEvent::FileAttached
            )
        })
        .collect();
    assert_eq!(
        phase5,
        vec![
            ReceiptEvent::FormDefined,
            ReceiptEvent::FileAttached,
            ReceiptEvent::FormSubmitted,
            ReceiptEvent::FormDefined,
            ReceiptEvent::FormSubmitted,
            ReceiptEvent::SubmissionReviewed,
            ReceiptEvent::SubmissionReviewed,
        ]
    );
}

/// ST-04's named test. The source's applicant attachments were
/// world-readable by URL for the life of migrations 029→072.
/// Here there is no URL — the serialised reference is asserted
/// to contain nothing of the kind — and the kernel's access
/// question is the only path: unauthenticated denied, ungranted
/// denied (typed), owner granted, grant granted, revoke denied
/// again, cross-tenant a boundary violation.
#[test]
fn private_upload_never_publicly_readable() {
    let cute = cute_city();
    let neut = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neut)],
    )
    .expect("kernel binds");
    boot_forms(&cute, &mut kernel);
    boot_forms(&neut, &mut kernel);
    add_member(&mut kernel, &cute, BOB, APPLICANT);
    add_member(&mut kernel, &cute, CAROL, REVIEWER);
    add_member(&mut kernel, &cute, DAVE, APPLICANT);
    add_member(&mut kernel, &neut, "mallory", APPLICANT);

    assert!(attach(
        &mut kernel,
        &cute,
        BOB,
        "file-1",
        BOB,
        FileAttachment::Person(PersonId::new(BOB))
    )
    .is_executed());

    // Structural: the reference itself carries nothing
    // fetchable. No URL key, no URL-shaped value, visibility
    // the single Private value.
    let reference = kernel
        .store()
        .get_file_reference(
            &TenantId::new(cute.tenant_id),
            &FileReferenceId::new("file-1"),
        )
        .expect("read reference")
        .expect("reference exists");
    let json = serde_json::to_value(&reference).expect("serialise reference");
    let obj = json.as_object().expect("reference is an object");
    for (k, v) in obj {
        assert!(
            !k.to_lowercase().contains("url"),
            "file reference carries a URL-shaped field: {k}"
        );
        if let Some(s) = v.as_str() {
            assert!(
                !s.contains("http"),
                "file reference field {k} carries a URL-shaped value: {s}"
            );
        }
    }
    assert_eq!(
        obj.get("visibility").and_then(|v| v.as_str()),
        Some("Private")
    );

    // Unauthenticated: denied, typed.
    match access(&kernel, &cute, "file-1", None) {
        ReadOutcome::Denied(DenyReason::Unauthenticated) => {}
        other => panic!("unauthenticated access must deny Unauthenticated, got {other:?}"),
    }
    // A fellow tenant member with no grant: denied, typed —
    // FileAccessDenied, not an empty result.
    match access(&kernel, &cute, "file-1", Some(DAVE)) {
        ReadOutcome::Denied(DenyReason::FileAccessDenied { .. }) => {}
        other => panic!("ungranted access must deny FileAccessDenied, got {other:?}"),
    }
    // Even the tenant's reviewer: the review capability reads
    // answers; it is not file access.
    match access(&kernel, &cute, "file-1", Some(CAROL)) {
        ReadOutcome::Denied(DenyReason::FileAccessDenied { .. }) => {}
        other => panic!("reviewer without grant must deny, got {other:?}"),
    }
    // The owner: granted.
    match access(&kernel, &cute, "file-1", Some(BOB)) {
        ReadOutcome::Granted(r) => assert_eq!(r.id, FileReferenceId::new("file-1")),
        other => panic!("owner access must grant, got {other:?}"),
    }
    // An explicit grant opens it…
    assert!(grant_access(&mut kernel, &cute, BOB, "grant-1", "file-1", CAROL).is_executed());
    match access(&kernel, &cute, "file-1", Some(CAROL)) {
        ReadOutcome::Granted(_) => {}
        other => panic!("granted access must grant, got {other:?}"),
    }
    // …and revocation closes it again.
    assert!(revoke_access(&mut kernel, &cute, BOB, "grant-1", Revision(1)).is_executed());
    match access(&kernel, &cute, "file-1", Some(CAROL)) {
        ReadOutcome::Denied(DenyReason::FileAccessDenied { .. }) => {}
        other => panic!("revoked access must deny again, got {other:?}"),
    }
    // Cross-tenant: Mallory asks inside her own tenant for a
    // file that lives in Cute City — a boundary violation, not
    // a denial and not a miss.
    let mallory = principal("mallory", Some(neut.tenant_id));
    match kernel.file_access(
        &TenantId::new(neut.tenant_id),
        &FileReferenceId::new("file-1"),
        Some(&mallory),
    ) {
        ReadOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(cute.tenant_id));
            assert_eq!(v.context_tenant, TenantId::new(neut.tenant_id));
        }
        other => panic!("cross-tenant access must be a boundary violation, got {other:?}"),
    }
}

#[test]
fn file_grants_are_explicit_and_revocable() {
    let spec = cute_city();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    boot_forms(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, APPLICANT);
    add_member(&mut kernel, &spec, CAROL, REVIEWER);
    add_member(&mut kernel, &spec, DAVE, APPLICANT);
    assert!(attach(
        &mut kernel,
        &spec,
        BOB,
        "file-1",
        BOB,
        FileAttachment::Person(PersonId::new(BOB))
    )
    .is_executed());

    // Dave's file.grant capability is self-only and the file
    // is Bob's: the subject check refuses — a capability to
    // grant exists, but it reaches only his own files.
    match grant_access(&mut kernel, &spec, DAVE, "g-x", "file-1", CAROL) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "file.grant")
        }
        other => panic!("capability-less grant must deny, got {other:?}"),
    }
    // The founder (admin, any-subject) may grant another
    // person's file; the owner may grant his own.
    assert!(grant_access(&mut kernel, &spec, FOUNDER, "grant-1", "file-1", CAROL).is_executed());
    assert!(grant_access(&mut kernel, &spec, BOB, "grant-2", "file-1", DAVE).is_executed());
    // A second ACTIVE grant for the same (file, grantee) is a
    // duplicate, not a no-op.
    match grant_access(&mut kernel, &spec, BOB, "grant-3", "file-1", DAVE) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("duplicate active grant must deny, got {other:?}"),
    }
    // Grant ids are single-use, like every id in the core.
    match grant_access(&mut kernel, &spec, BOB, "grant-2", "file-1", CAROL) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("grant id reuse must deny, got {other:?}"),
    }
    // A grantee who does not exist in the tenant: NotFound.
    match grant_access(&mut kernel, &spec, BOB, "grant-4", "file-1", "ghost") {
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("grant to a ghost must deny NotFound, got {other:?}"),
    }
    // Revoke: Carol (no file.revoke capability) cannot; a stale
    // revision conflicts; the founder's correct revoke lands.
    match revoke_access(&mut kernel, &spec, CAROL, "grant-2", Revision(1)) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "file.revoke")
        }
        other => panic!("capability-less revoke must deny, got {other:?}"),
    }
    match revoke_access(&mut kernel, &spec, FOUNDER, "grant-2", Revision(9)) {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 9);
            assert_eq!(c.actual, 1);
        }
        other => panic!("stale revoke must conflict, got {other:?}"),
    }
    assert!(revoke_access(&mut kernel, &spec, FOUNDER, "grant-2", Revision(1)).is_executed());
    // A revoked grant is terminal: revoking again is a state
    // denial, and the grant record survives as history.
    match revoke_access(&mut kernel, &spec, FOUNDER, "grant-2", Revision(2)) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("double revoke must deny InvalidState, got {other:?}"),
    }
    let grant = kernel
        .store()
        .get_file_grant(&TenantId::new(spec.tenant_id), &FileGrantId::new("grant-2"))
        .expect("read grant")
        .expect("grant exists");
    assert_eq!(grant.state, FileGrantState::Revoked);
    assert_eq!(grant.granted_by, PersonId::new(BOB));
    // After revocation a fresh grant to the same person is a
    // new act with a new id — permitted, and access returns.
    assert!(grant_access(&mut kernel, &spec, BOB, "grant-5", "file-1", DAVE).is_executed());
    assert!(matches!(
        access(&kernel, &spec, "file-1", Some(DAVE)),
        ReadOutcome::Granted(_)
    ));
}

#[test]
fn submission_answers_are_private() {
    let cute = cute_city();
    let neut = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neut)],
    )
    .expect("kernel binds");
    boot_forms(&cute, &mut kernel);
    boot_forms(&neut, &mut kernel);
    add_member(&mut kernel, &cute, BOB, APPLICANT);
    add_member(&mut kernel, &cute, CAROL, REVIEWER);
    add_member(&mut kernel, &cute, DAVE, APPLICANT);
    assert!(define_form(
        &mut kernel,
        &cute,
        FOUNDER,
        "application",
        vec![text_field("name", true)],
        None
    )
    .is_executed());
    assert!(submit(
        &mut kernel,
        &cute,
        BOB,
        "sub-1",
        "application",
        vec![text_answer("name", "Bob's private answer")]
    )
    .is_executed());

    // The submitter reads his own answers.
    match answers_of(&kernel, &cute, "sub-1", Some(BOB)) {
        ReadOutcome::Granted(s) => {
            assert_eq!(
                s.answers[0].value,
                AnswerValue::Text("Bob's private answer".into())
            )
        }
        other => panic!("submitter must read own answers, got {other:?}"),
    }
    // A reviewer reads what she may review.
    assert!(matches!(
        answers_of(&kernel, &cute, "sub-1", Some(CAROL)),
        ReadOutcome::Granted(_)
    ));
    // A fellow member without the review capability: a typed
    // denial — explicitly NOT an empty/Granted nothing.
    match answers_of(&kernel, &cute, "sub-1", Some(DAVE)) {
        ReadOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "submission.review")
        }
        other => panic!("capability-less read must deny typed, got {other:?}"),
    }
    // Unauthenticated: denied.
    match answers_of(&kernel, &cute, "sub-1", None) {
        ReadOutcome::Denied(DenyReason::Unauthenticated) => {}
        other => panic!("unauthenticated read must deny, got {other:?}"),
    }
    // A submission that does not exist: NotFound — a different
    // fact from the denial above, kept different.
    match answers_of(&kernel, &cute, "sub-nope", Some(BOB)) {
        ReadOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("missing submission must deny NotFound, got {other:?}"),
    }
    // Cross-tenant: the same id asked under the neutral tenant
    // is a boundary violation.
    let neut_founder = principal(FOUNDER, Some(neut.tenant_id));
    match kernel.submission_answers(
        &TenantId::new(neut.tenant_id),
        &SubmissionId::new("sub-1"),
        Some(&neut_founder),
        NOW,
    ) {
        ReadOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(cute.tenant_id));
        }
        other => panic!("cross-tenant read must be a boundary violation, got {other:?}"),
    }
}

#[test]
fn answers_validate_against_pinned_revision() {
    let spec = cute_city();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    boot_forms(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, APPLICANT);
    add_member(&mut kernel, &spec, DAVE, APPLICANT);

    let v1 = vec![
        text_field("name", true),
        choice_field("size", true, &["S", "M", "L"]),
    ];
    assert!(define_form(&mut kernel, &spec, FOUNDER, "application", v1, None).is_executed());

    let schema_invalid = |out: ExecutionOutcome, what: &str| match out {
        ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
        other => panic!("{what} must deny SchemaInvalid, got {other:?}"),
    };
    // Missing a required field.
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-1",
            "application",
            vec![text_answer("name", "Bob")],
        ),
        "missing required",
    );
    // An answer for an undeclared field.
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-2",
            "application",
            vec![
                text_answer("name", "Bob"),
                Answer {
                    field: "size".into(),
                    value: AnswerValue::Choice("M".into()),
                },
                text_answer("bogus", "x"),
            ],
        ),
        "undeclared field",
    );
    // A value of the wrong kind.
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-3",
            "application",
            vec![
                Answer {
                    field: "name".into(),
                    value: AnswerValue::Number(7),
                },
                Answer {
                    field: "size".into(),
                    value: AnswerValue::Choice("M".into()),
                },
            ],
        ),
        "wrong kind",
    );
    // A choice the field does not offer.
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-4",
            "application",
            vec![
                text_answer("name", "Bob"),
                Answer {
                    field: "size".into(),
                    value: AnswerValue::Choice("XL".into()),
                },
            ],
        ),
        "unoffered choice",
    );
    // The same field answered twice.
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-5",
            "application",
            vec![
                text_answer("name", "Bob"),
                text_answer("name", "Bob Again"),
                Answer {
                    field: "size".into(),
                    value: AnswerValue::Choice("M".into()),
                },
            ],
        ),
        "duplicate answer",
    );
    // Well-formed answers land and pin revision 1.
    assert!(submit(
        &mut kernel,
        &spec,
        BOB,
        "s-ok",
        "application",
        vec![
            text_answer("name", "Bob"),
            Answer {
                field: "size".into(),
                value: AnswerValue::Choice("S".into()),
            },
        ]
    )
    .is_executed());
    assert_eq!(stored_submission(&kernel, &spec, "s-ok").form_revision, 1);

    // Definition-shape failures are schema failures too.
    schema_invalid(
        define_form(&mut kernel, &spec, FOUNDER, "broken-1", vec![], None),
        "no fields",
    );
    schema_invalid(
        define_form(
            &mut kernel,
            &spec,
            FOUNDER,
            "broken-2",
            vec![text_field("a", true), text_field("a", false)],
            None,
        ),
        "duplicate field keys",
    );
    schema_invalid(
        define_form(
            &mut kernel,
            &spec,
            FOUNDER,
            "broken-3",
            vec![choice_field("c", true, &[])],
            None,
        ),
        "choice without choices",
    );
    schema_invalid(
        define_form(
            &mut kernel,
            &spec,
            FOUNDER,
            "broken-4",
            vec![FormFieldDefinition {
                key: "t".into(),
                kind: FieldKind::Text,
                required: true,
                choices: vec!["x".into()],
            }],
            None,
        ),
        "choices on a text field",
    );
    // Redefinition discipline: create-over-existing denies,
    // a stale expected revision conflicts.
    match define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        vec![text_field("n", true)],
        None,
    ) {
        ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. }) => {}
        other => panic!("redefine without revision must deny, got {other:?}"),
    }
    match define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        vec![text_field("n", true)],
        Some(Revision(9)),
    ) {
        ExecutionOutcome::Conflict(c) => assert_eq!(c.actual, 1),
        other => panic!("stale redefine must conflict, got {other:?}"),
    }

    // v2 drops size S and adds a required waiver. Old-shape
    // answers — valid under revision 1 — now fail: a submission
    // answers the CURRENT revision, and pins it.
    let v2 = vec![
        text_field("name", true),
        choice_field("size", true, &["M", "L"]),
        bool_field("waiver", true),
    ];
    assert!(define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        v2,
        Some(Revision(1))
    )
    .is_executed());
    schema_invalid(
        submit(
            &mut kernel,
            &spec,
            BOB,
            "s-old",
            "application",
            vec![
                text_answer("name", "Bob"),
                Answer {
                    field: "size".into(),
                    value: AnswerValue::Choice("S".into()),
                },
            ],
        ),
        "old shape against new revision",
    );
    let v2_answers = |photo: Option<&str>| {
        let mut a = vec![
            text_answer("name", "Bob"),
            Answer {
                field: "size".into(),
                value: AnswerValue::Choice("M".into()),
            },
            Answer {
                field: "waiver".into(),
                value: AnswerValue::Boolean(true),
            },
        ];
        if let Some(f) = photo {
            a.push(Answer {
                field: "photo".into(),
                value: AnswerValue::File(FileReferenceId::new(f)),
            });
        }
        a
    };
    assert!(submit(
        &mut kernel,
        &spec,
        BOB,
        "s-v2",
        "application",
        v2_answers(None)
    )
    .is_executed());
    assert_eq!(stored_submission(&kernel, &spec, "s-v2").form_revision, 2);

    // v3 adds an optional file field; file answers carry their
    // own discipline.
    let v3 = vec![
        text_field("name", true),
        choice_field("size", true, &["M", "L"]),
        bool_field("waiver", true),
        file_field("photo", false),
    ];
    assert!(define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        v3,
        Some(Revision(2))
    )
    .is_executed());
    assert!(attach(
        &mut kernel,
        &spec,
        BOB,
        "file-b",
        BOB,
        FileAttachment::Person(PersonId::new(BOB))
    )
    .is_executed());
    assert!(attach(
        &mut kernel,
        &spec,
        DAVE,
        "file-d",
        DAVE,
        FileAttachment::Person(PersonId::new(DAVE))
    )
    .is_executed());
    // Another person's file cannot be filed as your answer.
    match submit(
        &mut kernel,
        &spec,
        BOB,
        "s-f1",
        "application",
        v2_answers(Some("file-d")),
    ) {
        ExecutionOutcome::Denied(DenyReason::FileAccessDenied { .. }) => {}
        other => panic!("filing another's file must deny, got {other:?}"),
    }
    // A file that does not exist: NotFound.
    match submit(
        &mut kernel,
        &spec,
        BOB,
        "s-f2",
        "application",
        v2_answers(Some("file-nope")),
    ) {
        ExecutionOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("filing a missing file must deny NotFound, got {other:?}"),
    }
    // His own file: lands.
    assert!(submit(
        &mut kernel,
        &spec,
        BOB,
        "s-f3",
        "application",
        v2_answers(Some("file-b"))
    )
    .is_executed());
    // A file bound to THAT submission cannot answer a different
    // one.
    assert!(attach(
        &mut kernel,
        &spec,
        BOB,
        "file-s",
        BOB,
        FileAttachment::Submission(SubmissionId::new("s-f3"))
    )
    .is_executed());
    match submit(
        &mut kernel,
        &spec,
        BOB,
        "s-f4",
        "application",
        v2_answers(Some("file-s")),
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("filing a file bound elsewhere must deny, got {other:?}"),
    }
}

#[test]
fn review_reason_discipline() {
    let spec = cute_city();
    let mut kernel =
        Kernel::bind(MemoryStore::new(), vec![operator_grant(&spec)]).expect("kernel binds");
    boot_forms(&spec, &mut kernel);
    add_member(&mut kernel, &spec, BOB, APPLICANT);
    add_member(&mut kernel, &spec, CAROL, REVIEWER);
    add_member(&mut kernel, &spec, DAVE, APPLICANT);
    add_member_membership(&mut kernel, &spec, DAVE, "m-dave-2", SELF_REVIEWER);
    assert!(define_form(
        &mut kernel,
        &spec,
        FOUNDER,
        "application",
        vec![text_field("name", true)],
        None
    )
    .is_executed());
    for (sub, who) in [
        ("sub-1", BOB),
        ("sub-3", DAVE),
        ("sub-4", BOB),
        ("sub-5", BOB),
    ] {
        assert!(submit(
            &mut kernel,
            &spec,
            who,
            sub,
            "application",
            vec![text_answer("name", who)]
        )
        .is_executed());
    }

    // A decline without a reason — or with an empty one — is a
    // schema failure (Phase 2's discipline).
    for reason in [None, Some("")] {
        match review(
            &mut kernel,
            &spec,
            CAROL,
            "sub-1",
            ReviewDecision::Decline,
            reason,
            Revision(1),
        ) {
            ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_)) => {}
            other => panic!("reasonless decline must deny SchemaInvalid, got {other:?}"),
        }
    }
    // Bob holds no review capability.
    match review(
        &mut kernel,
        &spec,
        BOB,
        "sub-1",
        ReviewDecision::Accept,
        None,
        Revision(1),
    ) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "submission.review")
        }
        other => panic!("capability-less review must deny, got {other:?}"),
    }
    // A proper decline lands, with its reason on the record.
    assert!(review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-1",
        ReviewDecision::Decline,
        Some("missing waiver"),
        Revision(1)
    )
    .is_executed());
    let sub1 = stored_submission(&kernel, &spec, "sub-1");
    assert_eq!(sub1.state, SubmissionState::Declined);
    assert_eq!(sub1.review_note.as_deref(), Some("missing waiver"));
    // A decided submission cannot be re-reviewed.
    match review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-1",
        ReviewDecision::Accept,
        None,
        Revision(2),
    ) {
        ExecutionOutcome::Denied(DenyReason::InvalidState { .. }) => {}
        other => panic!("re-review must deny InvalidState, got {other:?}"),
    }
    // Stale revision conflicts; the fresh one lands.
    match review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-4",
        ReviewDecision::Accept,
        None,
        Revision(9),
    ) {
        ExecutionOutcome::Conflict(c) => {
            assert_eq!(c.expected, 9);
            assert_eq!(c.actual, 1);
        }
        other => panic!("stale review must conflict, got {other:?}"),
    }
    assert!(review(
        &mut kernel,
        &spec,
        CAROL,
        "sub-4",
        ReviewDecision::Accept,
        None,
        Revision(1)
    )
    .is_executed());
    // Dave's SelfReviewer capability is self-only: his own
    // submission he may review…
    assert!(review(
        &mut kernel,
        &spec,
        DAVE,
        "sub-3",
        ReviewDecision::Accept,
        None,
        Revision(1)
    )
    .is_executed());
    // …Bob's he may not — the subject check runs against the
    // submitter in state, not the command's face.
    match review(
        &mut kernel,
        &spec,
        DAVE,
        "sub-5",
        ReviewDecision::Accept,
        None,
        Revision(1),
    ) {
        ExecutionOutcome::Denied(DenyReason::MissingCapability { .. }) => {}
        other => panic!("self-only review of another's submission must deny, got {other:?}"),
    }
}

#[test]
fn forms_respect_boundary_and_capability() {
    let cute = cute_city();
    let neut = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neut)],
    )
    .expect("kernel binds");
    boot_forms(&cute, &mut kernel);
    boot_forms(&neut, &mut kernel);
    add_member(&mut kernel, &cute, BOB, APPLICANT);
    add_member(&mut kernel, &neut, "mallory", APPLICANT);

    // The neutral tenant has a form and a submission; Cute City
    // has neither.
    assert!(define_form(
        &mut kernel,
        &neut,
        FOUNDER,
        "application",
        vec![text_field("name", true)],
        None
    )
    .is_executed());
    assert!(submit(
        &mut kernel,
        &neut,
        "mallory",
        "sub-n",
        "application",
        vec![text_answer("name", "Mallory")]
    )
    .is_executed());
    assert!(attach(
        &mut kernel,
        &neut,
        "mallory",
        "file-n",
        "mallory",
        FileAttachment::Person(PersonId::new("mallory"))
    )
    .is_executed());

    // Bob submits in Cute City against the neutral form's id:
    // boundary violation, not a miss.
    match submit(
        &mut kernel,
        &cute,
        BOB,
        "sub-x",
        "application",
        vec![text_answer("name", "Bob")],
    ) {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(neut.tenant_id));
            assert_eq!(v.context_tenant, TenantId::new(cute.tenant_id));
        }
        other => panic!("cross-tenant submit must be a boundary violation, got {other:?}"),
    }
    // Attaching in Cute City to the neutral submission: same.
    match attach(
        &mut kernel,
        &cute,
        BOB,
        "file-x",
        BOB,
        FileAttachment::Submission(SubmissionId::new("sub-n")),
    ) {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(neut.tenant_id));
        }
        other => panic!("cross-tenant attach must be a boundary violation, got {other:?}"),
    }
    // Granting in Cute City over the neutral file: same.
    match grant_access(&mut kernel, &cute, FOUNDER, "g-x", "file-n", BOB) {
        ExecutionOutcome::BoundaryViolation(v) => {
            assert_eq!(v.entity_tenant, TenantId::new(neut.tenant_id));
        }
        other => panic!("cross-tenant grant must be a boundary violation, got {other:?}"),
    }

    // Erin exists as a principal but holds nothing in Cute
    // City: every phase-5 command denies MissingCapability.
    for out in [
        define_form(
            &mut kernel,
            &cute,
            "erin",
            "f",
            vec![text_field("n", true)],
            None,
        ),
        submit(&mut kernel, &cute, "erin", "s", "application", vec![]),
    ] {
        match out {
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. }) => {}
            other => panic!("capability-less command must deny, got {other:?}"),
        }
    }
    // And no principal at all: Unauthenticated.
    match kernel.execute(
        &request(
            cute.tenant_id,
            None,
            Command::SubmitForm {
                tenant: TenantId::new(cute.tenant_id),
                submission: SubmissionId::new("s-anon"),
                form: FormDefinitionId::new("application"),
                answers: vec![],
                person: PersonId::new(BOB),
            },
        ),
        NOW,
    ) {
        ExecutionOutcome::Denied(DenyReason::Unauthenticated) => {}
        other => panic!("unauthenticated submit must deny, got {other:?}"),
    }
}

#[test]
fn forms_survive_append_log_replay() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/p5-forms-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let spec = cute_city();
    let (digest_before, receipts_before) = {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
        boot_forms(&spec, &mut kernel);
        add_member(&mut kernel, &spec, BOB, APPLICANT);
        add_member(&mut kernel, &spec, CAROL, REVIEWER);
        add_member(&mut kernel, &spec, DAVE, APPLICANT);
        assert!(define_form(
            &mut kernel,
            &spec,
            FOUNDER,
            "application",
            vec![text_field("name", true), file_field("photo", false)],
            None
        )
        .is_executed());
        assert!(attach(
            &mut kernel,
            &spec,
            BOB,
            "file-1",
            BOB,
            FileAttachment::Person(PersonId::new(BOB))
        )
        .is_executed());
        assert!(submit(
            &mut kernel,
            &spec,
            BOB,
            "sub-1",
            "application",
            vec![
                text_answer("name", "Bob"),
                Answer {
                    field: "photo".into(),
                    value: AnswerValue::File(FileReferenceId::new("file-1")),
                },
            ]
        )
        .is_executed());
        // One grant left active, one granted then revoked: both
        // states must survive the replay exactly.
        assert!(grant_access(&mut kernel, &spec, BOB, "grant-1", "file-1", CAROL).is_executed());
        assert!(grant_access(&mut kernel, &spec, BOB, "grant-2", "file-1", DAVE).is_executed());
        assert!(revoke_access(&mut kernel, &spec, BOB, "grant-2", Revision(1)).is_executed());
        assert!(review(
            &mut kernel,
            &spec,
            CAROL,
            "sub-1",
            ReviewDecision::Accept,
            None,
            Revision(1)
        )
        .is_executed());
        let digest = kernel.store().digest();
        let receipts = kernel.receipts().expect("receipts").len();
        (digest, receipts)
    };
    // Compare the replayed store itself, before any rebind
    // (Phase 3's lesson: bootstrap grants are additive at bind).
    let store = AppendLogStore::open(path.clone()).expect("reopen log");
    assert_eq!(store.digest(), digest_before, "replay reproduces the store");
    let kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("rebind");
    assert_eq!(kernel.receipts().expect("receipts").len(), receipts_before);
    // Access state after replay: the active grant still opens,
    // the revoked one still denies.
    assert!(matches!(
        access(&kernel, &spec, "file-1", Some(CAROL)),
        ReadOutcome::Granted(_)
    ));
    assert!(matches!(
        access(&kernel, &spec, "file-1", Some(DAVE)),
        ReadOutcome::Denied(DenyReason::FileAccessDenied { .. })
    ));
    assert!(matches!(
        answers_of(&kernel, &spec, "sub-1", Some(BOB)),
        ReadOutcome::Granted(_)
    ));
    let _ = std::fs::remove_file(&path);
}
