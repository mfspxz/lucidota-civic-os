//! ContentDocument, ContentRevision (mission §§13, 26, Phase 7).
//!
//! The source's content machinery, with the domain removed
//! (autopsy rows 37, 39, 44): page copy and admin configuration
//! kept as whole JSON values in `page_content` rows, saved by
//! whole-blob upsert — every save overwrote the entire
//! document, concurrent editors silently destroyed each other,
//! and there was no revision, no conflict, and no distinction
//! between the draft an editor was halfway through and the
//! copy a reader was looking at (F-06's second half: the
//! config-blob pattern that survived the kitchen board's
//! departure).
//!
//! Here the three things the source collapsed are separate:
//!
//! - A [`ContentDocument`] is a named, authored piece of
//!   content. Its *body* lives on immutable
//!   [`ContentRevision`]s: every `ReviseDocument` mints a new
//!   revision, and editing a document never rewrites what an
//!   earlier revision said (the source edited its blob in
//!   place — F-06's pattern, one table over).
//! - The body is *structured*: a list of named
//!   [`ContentSection`]s, validated by [`validate_sections`].
//!   There is no opaque blob standing in for the document —
//!   a section is the unit an editor revises and a reader
//!   renders, and what a section *means* is the tenant's
//!   presentation business (§26), never the kernel's.
//! - Publication is a *pointer*, moved only by command.
//!   `PublishDocument` names the revision readers see;
//!   revising afterwards moves nothing a reader can observe
//!   until a new publish moves the pointer. Draft content is
//!   private by kernel question (`Kernel::document_content`):
//!   the author, and holders of the tenant's content-review
//!   capability — everyone else receives a typed denial,
//!   never an empty result.
//!
//! Announcements (autopsy row 37) are this type with the
//! tenant's announcement kind, published — plus, when a tenant
//! wants members *notified*, a notification queued per member
//! through the Phase 6 outbox by a principal holding the
//! queue capability. That composition is deliberate: the
//! document is the canonical record, the outbox entry is the
//! delivery claim, and there is no broadcast primitive in the
//! kernel for the two to drift apart inside. Shoutouts
//! (row 39) are the same shape, member-authored.

use crate::id::{ContentDocumentId, ContentRevisionId, PersonId, Revision, TenantId};
use serde::{Deserialize, Serialize};

/// One named section of a content revision's body. The key is
/// the section's name within the document ("intro", "rules",
/// "menu" — tenant vocabulary, carried as data; the engine
/// never interprets it, §4). Sections are ordered: the list
/// order is the document's order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSection {
    pub key: String,
    /// The section's heading. May be empty (a section that is
    /// only body); carried, never interpreted.
    pub heading: String,
    /// The section's text. Non-empty: a section with no body
    /// is not a section (schema-enforced, see
    /// [`validate_sections`]).
    pub body: String,
}

/// Validate a revision body: at least one section, no section
/// key repeated, every key and body non-empty. Pure — this is
/// the shape question; existence and authority are the
/// kernel's.
pub fn validate_sections(sections: &[ContentSection]) -> Result<(), String> {
    if sections.is_empty() {
        return Err("a document revision must carry at least one section".to_string());
    }
    let mut seen: Vec<&str> = Vec::new();
    for section in sections {
        if section.key.is_empty() {
            return Err("section key must not be empty".to_string());
        }
        if seen.contains(&section.key.as_str()) {
            return Err(format!(
                "section key {} appears more than once",
                section.key
            ));
        }
        seen.push(section.key.as_str());
        if section.body.is_empty() {
            return Err(format!("section {} has an empty body", section.key));
        }
    }
    Ok(())
}

/// Where a document stands with respect to its readers. This
/// is entity state, changed only by `PublishDocument` and
/// `WithdrawDocument` — there is no flag a client can flip,
/// no "published" column a save can set as a side effect, and
/// no path from editing to visibility that does not pass
/// through a publish command and its receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PublicationState {
    /// Never published. Only the author and content reviewers
    /// can read it (the kernel's draft question).
    Draft,
    /// `published_revision` names the revision readers see.
    Published,
    /// Was published, then withdrawn by command. The
    /// last-published revision stays on the record — the
    /// history of what was public is evidence — but the
    /// published read question answers with a typed denial
    /// while the document stands withdrawn.
    Withdrawn,
}

/// A named, authored piece of tenant content (mission §13's
/// Page, §26's content engine; autopsy rows 37, 39, 44). The
/// document carries no body itself: its latest text is the
/// [`ContentRevision`] numbered `current_revision`, and what
/// readers see is the one numbered `published_revision` while
/// the state is [`PublicationState::Published`]. Both numbers
/// only ever move by command, inside expected-revision
/// transactions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentDocument {
    pub id: ContentDocumentId,
    pub tenant: TenantId,
    pub revision: Revision,
    /// The document's kind ("page", "announcement",
    /// "shoutout" — tenant vocabulary, carried as data; the
    /// engine never interprets it, §4). Kinds are how a
    /// tenant's presentation tells its content apart; the
    /// kernel's semantics — revise, publish, withdraw, the
    /// privacy questions — are identical for every kind.
    pub kind: String,
    pub title: String,
    /// Who authored the document. Authorship is the draft
    /// read question's first yes and the subject the revise /
    /// publish / withdraw commands are checked against.
    pub author: PersonId,
    /// The content revision most recently minted. Starts at
    /// 1; each `ReviseDocument` increments it by exactly 1
    /// and mints the matching [`ContentRevision`].
    pub current_revision: u64,
    /// The content revision readers see while the state is
    /// Published; the last-published revision once withdrawn;
    /// `None` while the document has never been published.
    /// Moved only by `PublishDocument`.
    pub published_revision: Option<u64>,
    pub state: PublicationState,
    /// Caller-supplied time of creation (the core never reads
    /// a clock).
    pub created_at: i64,
    /// Caller-supplied time of the last mutation.
    pub updated_at: i64,
}

/// One immutable body of a document: the sections as revised
/// at content revision `content_revision`. Never mutated after
/// creation (its entity revision stays at 1 — a change is a
/// new ContentRevision, not an edit), so a publish pointer
/// denotes exactly one body forever, and a reader mid-edit by
/// someone else can never observe a half-revised document:
/// the pointer names a finished revision or it names nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentRevision {
    pub id: ContentRevisionId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub document: ContentDocumentId,
    /// The content revision this body is (1-based).
    pub content_revision: u64,
    pub sections: Vec<ContentSection>,
    /// Who made this revision (the author, or an editor acting
    /// under an any-subject revise capability — the receipt
    /// names the actor either way).
    pub revised_by: PersonId,
    /// Caller-supplied time of the revision.
    pub revised_at: i64,
}

/// The id of content revision `n` of a document — derived, not
/// invented: a pure function of the document id and the
/// revision number, recomputable by anyone (the occurrence-id
/// rule, Phase 3; the form-revision rule, Phase 5).
pub fn content_revision_id(document: &ContentDocumentId, n: u64) -> ContentRevisionId {
    ContentRevisionId::new(format!("{}#rev-{}", document.as_str(), n))
}
