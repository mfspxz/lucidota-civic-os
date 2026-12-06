# Phase 7 — CMS / Content Entities (2026-11-24)

Lane: Phase 7 (CMS / content entities).
Spec: `../../MISSION.md` §§13, 14, 26, 32 (Phase 7), §23, §29.
Code: `crates/civic-core/src/{content,id,command,kernel,receipt,store}.rs`,
`crates/civic-store/src/lib.rs`, tests in
`crates/civic-store/tests/content.rs`.
Commits: `76c8a09` (core types), `67cb972` (commands +
receipt events), `c9eb59d` (store trait), `0b1bb6a` (kernel),
`42233a6` (stores), `83c3d67` (fmt pass), `aec7573` (tests).
Conversion receipts: `p7-001`…`p7-005` in
`../../conversion-ledger.jsonl`.

## What was built

Two types — `ContentDocument`, `ContentRevision` — tenant +
revision on both. Four typed commands through the SAME
pipeline as Phases 1–6: `CreateDocument`, `ReviseDocument`,
`PublishDocument`, `WithdrawDocument`. No second mutation
path; no new framework. Both store adapters gained the two
entity kinds (memory + append-log `put_document` /
`put_content_revision` replay), and the receipt chain gained
four events (`DocumentCreated`, `DocumentRevised`,
`DocumentPublished`, `DocumentWithdrawn`).

The semantics that matter:

- **The body is structured, and it lives on immutable
  revisions.** A document carries no text itself: its body
  is a list of named `ContentSection`s on a
  `ContentRevision`, validated for shape by the pure
  `validate_sections` (at least one section, keys unique,
  bodies non-empty). Revisions are never mutated — their
  entity revision stays at 1, their ids are derived
  (`{document}#rev-{n}`, the Phase 3/5 rule), and a change
  is a new revision, not an edit. There is deliberately no
  partial-save command: a revision replaces the section
  list whole, because a patch-save against a shared body is
  the source's whole-blob upsert with extra steps.
- **Publication is a pointer, moved only by command.** The
  document's state — Draft / Published / Withdrawn — and its
  `published_revision` change only inside `PublishDocument`
  / `WithdrawDocument` transactions. `ReviseDocument` cannot
  move the pointer: editing a published document changes
  nothing a reader can observe until a publish names the new
  revision. The pointer may name *any* existing revision,
  including an older one — rollback is republishing what
  was, not editing history — and naming a revision beyond
  the latest is a typed `InvalidState` refusal, with the
  kernel additionally requiring the named revision to be on
  record (a gap in the record is a store inconsistency:
  Unknown, never a pointer at a missing body).
- **Two read questions, because content has two audiences.**
  `Kernel::published_content` answers from the pointer
  alone: any authenticated tenant principal receives exactly
  the published revision while the document stands
  Published, and a typed `InvalidState` denial while it is a
  Draft or Withdrawn — "not published" stated as a fact,
  never an empty result, never the draft body through the
  reader's door. `Kernel::document_content` answers the
  draft question — the *current* body — for exactly the
  author and holders of the tenant's `content.review`
  capability; everyone else receives a typed
  `MissingCapability` denial. `content.review` is the second
  action in `KNOWN_ACTIONS` that no command requires
  (`message.moderate` was the first): authority that exists
  only to answer a read question.
- **Authorship is the subject.** `CreateDocument` carries
  its author on its face (stage-4 subject check, like
  `SendMessage`'s sender); revise / publish / withdraw check
  against the document's author in the kernel stage, so a
  self-only holder authors and manages only their own
  documents while an any-subject editor manages anyone's —
  the same command, the same pipeline, the difference
  carried entirely by capability scope.
- **Announcements are a composition, not a primitive.** An
  announcement is a document of the tenant's announcement
  kind, published; notifying members is a `QueueNotification`
  per member by a principal holding the queue capability,
  carrying the body the client read through the published
  question. The document is the canonical record, the outbox
  entry is the delivery claim, and there is no broadcast
  primitive in the kernel for the two to drift apart inside.
  Consent still governs delivery (Phase 6's question,
  unchanged); publication governs readability; the test
  proves the two are different facts — a member whose
  notification is Suppressed reads the announcement fine.

## The structural point: F-06's second half

ST-06 was already PROVEN — for entities (Phases 1–2) and for
the kitchen board's own subject matter (Phase 4). What
remained was the pattern's surviving half: F-06 records that
after the board left, the whole-blob upsert still backed
every admin-edited `page_content` document — page copy and
platform configuration alike (`config_member_form`,
`config_attunement_tasks`, `dashboard_layout`, …). That is
the half this phase kills. Content here has no blob to
overwrite: `racing_editors_exactly_one_revision_minted`
races two editors on one document from one expected
revision, barrier-released — exactly one executes, the
loser receives `Conflict{expected: 1, actual: 2}`, and
because the kernel checks the revision *before* minting,
the loser leaves no orphan revision behind; the document
holds exactly the winner's new body. The reader side is
`publish_pointer_names_exactly_one_revision`: with the
source's model, "current" and "published" were one row, so
every save was a publish and a reader could be served a
half-edited document; here the pointer makes that
unrepresentable. `SECURITY_TRANSFORMATION.md` ST-06 gained
a PHASE 7 EVIDENCE block; its state was already PROVEN and
does not change — what changed is that the invariant now
covers the content surface too. The honest boundary is the
one Phases 2–4 stated: one kernel serialises the race;
multi-kernel races are Phase 10's question.

## §18 questions

- **What did we encounter?** The source's content machinery
  (autopsy rows 37, 38, 39, 42, 44): announcements with pin
  + expiry posted to all approved members; a curated Radio
  feed whose Now/Up-next was derived at read; member
  shoutouts on the dashboard; a push-token registry; and
  underneath all of it `page_content` — one key-value table
  holding every page's copy and every configuration
  document, saved whole, last writer wins.
- **What assumption did the source make?** That content is
  a *value* — a document is something you overwrite,
  publication is a property of the save, a feed is a table
  of its own, and a device token is a row a send reads.
  Each assumption represents a generic fact (authored text
  is revised over time; being readable is an act distinct
  from being edited; a stream is a view over published
  things; an endpoint is identity machinery) as something
  weaker.
- **Why is it domain-specific?** The kinds are Glåüm
  vocabulary — announcements, shoutouts, a camp radio. The
  mechanics are any community's: someone authors text, it
  is revised, someone decides readers may see it, drafts
  stay private until then, and members are notified through
  the consent machinery they already have.
- **What is the generic primitive?** ContentDocument +
  ContentRevision + PublicationState — §13's Page, given the
  Phase 5 form treatment: an entity whose changing part
  lives on immutable, derived-id revisions. One genuinely
  new *action*, not primitive: `content.review`, the
  read-side authority for the draft question. Two explicit
  non-conversions, recorded in the §16 rows rather than
  claimed: Radio (row 38), rejected as a core primitive —
  a curated stream is a projection over published
  documents, and projections are client machinery (§25),
  not kernel semantics; and the push-token registry
  (row 42), deferred — an endpoint registry is
  IdentityBinding / deployment machinery, and nothing in
  this phase changes Phase 6's verdict on it.
- **Did an organelle already exist?** Yes — the Phase 1
  kernel pipeline, receipt chain, both store adapters,
  Phase 5's immutable-revision pattern, and Phase 6's
  read-question pattern absorbed all four commands and both
  questions. The CMS class in the organelle map (005) is
  kernel-native here: §26's "Civic Content Engine" is these
  two types and the publish pointer, with presentation —
  kinds, sections' meanings, stream curation — left to
  tenants and clients where the mission puts it. Organelle
  leverage is recorded qualitatively, not as an invented
  percentage.
- **What code was actually necessary?** 1,021 new src lines
  (git insertions, Phase 6 HEAD → Phase 7 src commits; core
  858, store adapters 163) + 938 test lines. Per file:
  `content.rs` 187, `kernel.rs` 461, `civic-store/lib.rs`
  163, `command.rs` 122, `store.rs` 58, `receipt.rs` 18,
  `lib.rs` 10, `id.rs` 2.
- **What failed?** One defect, mine, caught before any
  commit: my first edit extending `command_carried_subject`
  anchored on the match's middle and closed it early,
  leaving the function's tail outside it — `cargo check`
  named it immediately and the fix was merging the arms into
  one match. Recorded because it is the same species as the
  earlier phases' fixture lessons: an edit that does exactly
  what was written, where what was written was wrong about
  the surrounding shape. Everything else — the seven tests
  included — passed on its first full run; that is stated
  plainly rather than padded with invented failures.
- **What did the tests prove?** 7 new tests, 66/66
  workspace green (59 baseline + 7), `cargo fmt --check`
  and `cargo clippy --workspace --all-targets -- -D
  warnings` clean, all run by this lane: the end-to-end
  workflow (create → revise → publish rev 1 → revise →
  publish rev 3 → withdraw, receipt order + chain, the
  withdrawn document keeping its last-published revision on
  record); the publish pointer (revise-after-publish
  invisibility, forward publish, rollback republish,
  nonexistent revision refused, revision 0 a schema
  refusal); the editor race (above); draft invisibility
  (author and reviewer Granted, member typed-denied,
  unauthenticated denied, ghost NotFound, cross-tenant
  BoundaryViolation, the reader's door serving no draft to
  anyone); the announcement composition (opted-in member
  Pending, unrecorded member Suppressed, both reading the
  published announcement); state and schema discipline
  (withdraw of Draft/Withdrawn refused, duplicate id
  AlreadyExists, malformed bodies SchemaInvalid, stale
  revise Conflict, self-only author refused on another's
  document and permitted on their own, republish after
  withdraw); append-log replay with digest equality — a
  document published and then revised replays to the same
  digest, and both read questions answer identically after
  the restart.
- **What remains Unknown?** (a) Pin and expiry, from row
  37's source shape, are NOT carried: pin is projection
  ordering (client machinery), and expiry — a document
  ceasing to be published at a time — has no honest kernel
  form yet, because the core never reads a clock; it would
  arrive as a scheduled WithdrawDocument by an automation
  principal (§8) or not at all. Named, not decided. (b)
  Media: §26 names Media a CMS primitive; sections here are
  text. A section referencing a Phase 5 FileReference is
  the obvious composition — private content referencing
  private files through the grant question — and it is
  unbuilt. (c) Collections and relationships between
  documents (a page naming other pages; §26's Collection /
  Relationship) are unbuilt; they are projection and World
  Pack territory (Phase 11), named rather than smuggled in
  as fields. (d) Radio's curation — who may curate, ordering
  as data — is deferred with the projection it belongs to.
  (e) Kind names are unregistered tenant vocabulary: a
  typo'd kind creates a new content silo. The failure
  direction is closed (kinds never cross-read), but a kind
  registry is undesigned — Phase 6's category point,
  recurring on schedule. (f) Multi-kernel races on shared
  storage remain Phase 10's question, as in Phases 2–6.

## §16 mapping rows — Phase 7 features

source_LOC is UNKNOWN for every row (the source repo is
dark; Phase 0 census). target_reused_LOC is not honestly
separable per row — the rows share the Phase 1–6 pipeline,
receipt chain, read-question surface, and store plumbing,
which the phase reused wholesale; target_new_LOC per row
counts that row's primary artifacts (types + commands +
kernel arms + read questions, approximate, marked ~), with
the shared command/store/receipt plumbing (~360 lines:
command variants + validation + action table, receipt
events, store trait + both adapters, ids, exports) counted
once in the phase total (1,021 src lines), not per row.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 44 | Page content + config store | `page_content` (018); `lib/site-config.ts`, `lib/theme.ts` | Copy and all platform configuration live in one key-value table, saved by whole-blob upsert; last writer wins | ContentDocument + ContentRevision (copy) + TenantConfiguration (the `config_*` keys — Phase 1) | kernel pipeline + receipt chain + Phase 5 immutable-revision pattern | no | yes (types + 4 commands + 2 read questions) | ~660 | content_workflow_end_to_end, publish_pointer_names_exactly_one_revision, racing_editors_exactly_one_revision_minted, draft_invisibility_is_typed, document_state_machine_discipline, content_survives_append_log_replay | F-06, second half (ST-06 evidence extended; state already PROVEN) | converted (copy half this phase; config half was Phase 1's TenantConfiguration) | p7-001 |
| 37 | Announcements | `announcements` (020) | Admin posts updates to all approved members, with pin + expiry | Announcement (§13) = ContentDocument of the tenant's announcement kind + per-member QueueNotification through the Phase 6 outbox | kernel pipeline + Phase 6 outbox + consent question | no — the composition is client behaviour over existing commands; no broadcast primitive exists or was added | no (0 beyond row 44's machinery; the kind field and the composition test are the conversion) | ~0 (shared with row 44) | announcement_composes_document_and_outbox | — (F-05's consent discipline inherited via the outbox, not re-claimed) | converted — pin + expiry NOT carried (pin = projection ordering; expiry undesigned, see Unknowns) | p7-002 |
| 39 | Shoutouts | `shoutouts` (031); `app/ShoutoutWidget.tsx` | Members post 1–250-char public notes to the dashboard | ContentDocument, member-authored (the announcement shape with a member as author) | kernel pipeline (via row 37) | no | no | 0 (shared with rows 37/44) | — (no dedicated test; converted by rows 37/44's machinery, stated plainly rather than claimed as separately proven. The 250-char cap is tenant presentation policy, not kernel semantics) | — | converted (as rows 37/44) | p7-002 |
| 38 | Radio (curated feed) | `radio_events` (061); `lib/radio.ts`; `config_radio` | An editorial feed of moments; Now/Up-next derived at read | Curated stream over published documents — a **projection**, not a mutation primitive | — | — | — | 0 | — | — | REJECTED as a core primitive: nothing in a feed mutates; ordering, curation and Now/Up-next are read-side presentation (§25). Its substrate — published announcement documents — is converted under row 37; the stream itself is Phase 11 client territory | p7-005 |
| 42 | Push tokens | `push_tokens` (062); `lib/push.ts`; `POST /api/push/register` | A device token is a delivery endpoint owned by a person | NotificationChannel::Push (the channel value, Phase 6) — the token *registration* is an IdentityBinding (device) concern | identity (ADAPTER per 005) | yes — endpoint registration is identity/deployment machinery | no | 0 | — | — | NOT converted — deferred, verdict unchanged from Phase 6: no endpoint registry exists in the core, and Phase 7 gives it no new reason to exist | p7-005 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that all four commands and both read
questions run on the unmodified Phase 1 pipeline, both
pre-existing store adapters, Phase 5's revision pattern, and
Phase 6's read-question pattern, and the phase's only new
surface is the publish pointer plus one read-only action).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps). commit_sha:
`76c8a09`, `67cb972`, `c9eb59d`, `0b1bb6a`, `42233a6`,
`83c3d67`, `aec7573`.
