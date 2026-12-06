//! FormDefinition, FormRevision, Submission, ReviewDecision,
//! FileReference, FileAccessGrant (mission §13, Phase 5).
//!
//! The source's application machinery, with the domain removed
//! (autopsy rows 4, 5, 43, 52): a camp application defined by a
//! config blob (`config_member_form`), answered into a wide row
//! whose paper-form columns (vehicle, structures,
//! `shrimp_relationship`) were schema and data at once, reviewed
//! by flipping `applications.status`, with attachments in a
//! storage bucket that spent its first life public (F-04).
//!
//! Here the three things the source collapsed are separate
//! revisioned entities:
//!
//! - A [`FormDefinition`] is a named form. Its *schema* lives on
//!   immutable [`FormRevision`]s: every `DefineForm` change
//!   mints a new definition revision, and a [`Submission`] pins
//!   the revision it answers, so a form can evolve without
//!   rewriting what earlier answers meant (the source edited
//!   its config blob in place — F-06's pattern, one row over).
//! - A submission's answers are structured data — one typed
//!   value per declared field — validated against the pinned
//!   revision by [`validate_answers`]. There is no free-text
//!   blob standing in for fields; the camp-paper columns of
//!   autopsy R3 are field *instances* in a tenant's definition,
//!   never columns in this kernel.
//! - A [`FileReference`] is a typed handle to privately stored
//!   content. The core stores references, never bytes, and
//!   there is no URL anywhere in this type — nothing to leak,
//!   nothing to guess, nothing to fetch. Visibility has exactly
//!   one value, [`FileVisibility::Private`]: private is not a
//!   setting the type offers a way to change (F-04 / ST-04).
//!   Access is a kernel question answered from
//!   [`FileAccessGrant`]s — explicit, capability-gated to
//!   create, receipted, revocable — and it fails closed.

use crate::id::{
    FileGrantId, FileReferenceId, FormDefinitionId, FormRevisionId, PersonId, Revision,
    SubmissionId, TenantId,
};
use serde::{Deserialize, Serialize};

/// The kind of a declared form field. The kind decides which
/// [`AnswerValue`] variant an answer must carry; a mismatch is
/// a schema denial, never a coercion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldKind {
    Text,
    Number,
    Boolean,
    Choice,
    /// The answer is a [`FileReferenceId`] — an attachment,
    /// referenced, never embedded.
    File,
}

/// One declared field of a form revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormFieldDefinition {
    /// The field's name within the form ("vehicle",
    /// "space_requirements" — tenant vocabulary, carried as
    /// data; the engine never interprets it, §4).
    pub key: String,
    pub kind: FieldKind,
    /// A required field must be answered exactly once.
    pub required: bool,
    /// The permitted values of a `Choice` field. Non-empty iff
    /// the kind is `Choice` (schema-enforced at define time).
    pub choices: Vec<String>,
}

/// A named form (autopsy row 4). The definition carries no
/// fields itself: its current schema is the [`FormRevision`]
/// numbered `current_revision`, and earlier revisions remain
/// stored and readable, because submissions pin them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormDefinition {
    pub id: FormDefinitionId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub name: String,
    /// The definition revision new submissions answer. Starts
    /// at 1; each redefinition increments it by exactly 1 and
    /// mints the matching [`FormRevision`].
    pub current_revision: u64,
}

/// One immutable schema of a form: the fields as defined at
/// definition revision `form_revision`. Never mutated after
/// creation (its entity revision stays at 1 — a change is a
/// new FormRevision, not an edit), so a submission's pinned
/// revision denotes exactly one field set forever.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormRevision {
    pub id: FormRevisionId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub form: FormDefinitionId,
    /// The definition revision this schema is (1-based).
    pub form_revision: u64,
    pub fields: Vec<FormFieldDefinition>,
}

/// The id of definition revision `n` of a form — derived, not
/// invented: a pure function of the form id and the revision
/// number, recomputable by anyone (the occurrence-id rule,
/// Phase 3).
pub fn form_revision_id(form: &FormDefinitionId, n: u64) -> FormRevisionId {
    FormRevisionId::new(format!("{}#rev-{}", form.as_str(), n))
}

/// A typed answer value. Exactly one variant per field kind;
/// there is deliberately no catch-all string variant — an
/// answer that fits no declared kind has no representation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnswerValue {
    Text(String),
    Number(i64),
    Boolean(bool),
    Choice(String),
    File(FileReferenceId),
}

impl AnswerValue {
    /// The field kind this value answers.
    pub fn kind(&self) -> FieldKind {
        match self {
            AnswerValue::Text(_) => FieldKind::Text,
            AnswerValue::Number(_) => FieldKind::Number,
            AnswerValue::Boolean(_) => FieldKind::Boolean,
            AnswerValue::Choice(_) => FieldKind::Choice,
            AnswerValue::File(_) => FieldKind::File,
        }
    }
}

/// One field's answer within a submission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The declared field's key.
    pub field: String,
    pub value: AnswerValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubmissionState {
    /// Answered, awaiting review.
    Submitted,
    /// Accepted by a reviewer. Terminal.
    Accepted,
    /// Declined by a reviewer, with a reason. Terminal.
    Declined,
}

/// A person's answers to one form, pinned to the definition
/// revision they answer (autopsy rows 4–5; polls, row 43, are
/// this same shape with a one-field definition).
///
/// The answers are private data: they are readable through the
/// kernel only by the submitter or by a principal holding the
/// tenant's review capability (`Kernel::submission_answers`).
/// A capability-less read attempt is a typed denial, never an
/// empty result — absence of authority and absence of data
/// are different facts and this type's access path keeps them
/// different.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Submission {
    pub id: SubmissionId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub form: FormDefinitionId,
    /// The definition revision these answers answer. Pinned at
    /// submission time to the form's then-current revision;
    /// later redefinitions do not move it.
    pub form_revision: u64,
    pub submitted_by: PersonId,
    pub answers: Vec<Answer>,
    pub state: SubmissionState,
    /// The reviewer's reason (required for a decline; an
    /// optional note on acceptance). Evidence, never authority.
    pub review_note: Option<String>,
    /// Who reviewed, once reviewed.
    pub reviewed_by: Option<PersonId>,
    /// Caller-supplied time of submission (the core never
    /// reads a clock).
    pub submitted_at: i64,
}

/// The review act's decision (mission §13 names ReviewDecision
/// a primitive; autopsy rows 5, 11–13 are its source shapes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewDecision {
    Accept,
    Decline,
}

/// Validate a set of answers against one form revision's
/// declared fields. Pure: existence and ownership of any
/// referenced file are the kernel's checks (they need the
/// store); everything about the answers' *shape* is decided
/// here. Rules: no field answered twice; no answer for an
/// undeclared field; every value's kind matches its field's
/// kind; a `Choice` value is one of the declared choices;
/// every required field is answered.
pub fn validate_answers(revision: &FormRevision, answers: &[Answer]) -> Result<(), String> {
    let mut seen: Vec<&str> = Vec::new();
    for answer in answers {
        if seen.contains(&answer.field.as_str()) {
            return Err(format!("field {} answered more than once", answer.field));
        }
        seen.push(answer.field.as_str());
        let field = revision
            .fields
            .iter()
            .find(|f| f.key == answer.field)
            .ok_or_else(|| format!("answer for undeclared field {}", answer.field))?;
        if answer.value.kind() != field.kind {
            return Err(format!(
                "field {} is {:?} but the answer is {:?}",
                field.key,
                field.kind,
                answer.value.kind()
            ));
        }
        if let AnswerValue::Choice(value) = &answer.value {
            if !field.choices.iter().any(|c| c == value) {
                return Err(format!(
                    "field {} does not offer the choice {value}",
                    field.key
                ));
            }
        }
    }
    for field in &revision.fields {
        if field.required && !seen.contains(&field.key.as_str()) {
            return Err(format!("required field {} is unanswered", field.key));
        }
    }
    Ok(())
}

/// The visibility of stored file content. Exactly one value
/// exists. The source's failure (F-04) was visibility as a
/// bucket-creation *default* a feature migration could get
/// wrong; here there is no second value for a default to pick,
/// no configuration that names one, and no command that sets
/// one — a tenant cannot configure private file protection
/// away because the type gives it nothing to configure (§29).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileVisibility {
    Private,
}

/// What a file reference is bound to: the submission it was
/// attached for, or the person it belongs to (an avatar-class
/// attachment, autopsy row 52's private half). The binding is
/// part of the reference: a file answer inside a submission
/// must reference a file bound to that submission or to the
/// submitter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileAttachment {
    Submission(SubmissionId),
    Person(PersonId),
}

/// A typed handle to privately stored content (autopsy row
/// 52). The core stores references, never bytes: the storage
/// adapter holds the content; this record is how the kernel
/// reasons about it — who owns it, which tenant fences it,
/// what its content digest is, what it is bound to.
///
/// There is no URL field, no public-read flag, and no path an
/// unauthenticated reader could construct: the only way to
/// obtain this handle through the kernel is
/// `Kernel::file_access`, which answers from ownership and
/// [`FileAccessGrant`]s and fails closed (ST-04).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileReference {
    pub id: FileReferenceId,
    pub tenant: TenantId,
    pub revision: Revision,
    /// Who attached the file. The owner always has access;
    /// everyone else needs an explicit grant.
    pub owner: PersonId,
    /// sha256 (hex) of the stored content, recorded by the
    /// attaching client/adapter at attach time. The reference
    /// is evidence about content the core never holds.
    pub content_digest: String,
    /// Media type ("application/pdf") — tenant/client data,
    /// carried, never interpreted.
    pub media_type: String,
    pub size_bytes: u64,
    /// Always [`FileVisibility::Private`] — see the enum.
    pub visibility: FileVisibility,
    pub attached_to: FileAttachment,
    /// Caller-supplied time of attachment.
    pub attached_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileGrantState {
    Active,
    /// Revoked by `RevokeFileAccess`. Terminal: a revoked
    /// grant confers nothing, and revocation is itself a
    /// revisioned, receipted act — never a deletion, so the
    /// history of who had access survives the access.
    Revoked,
}

/// An explicit grant of access to one file reference, to one
/// person. Grants are the *only* way a non-owner reaches a
/// private file: there is no ambient access, no role that
/// implies it, and no configuration that widens it. Created
/// and revoked only through the kernel pipeline, by the
/// file's owner or an any-subject holder of the grant
/// capability.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAccessGrant {
    pub id: FileGrantId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub file: FileReferenceId,
    pub grantee: PersonId,
    /// Who issued the grant (the actor of the grant command).
    pub granted_by: PersonId,
    pub state: FileGrantState,
}

/// Does this grant set give `person` access to `reference`?
/// Pure projection over the grant record, used by the kernel's
/// access question: the owner, or the holder of an Active
/// grant naming them. Anything else — no grant, a revoked
/// grant, a grant for another file or another person — is no
/// access. There is no third answer for the kernel to soften
/// into; absence of a positive grant *is* the denial.
pub fn file_access_permitted(
    reference: &FileReference,
    grants: &[FileAccessGrant],
    person: &PersonId,
) -> bool {
    if reference.owner == *person {
        return true;
    }
    grants.iter().any(|g| {
        g.file == reference.id && g.grantee == *person && g.state == FileGrantState::Active
    })
}
