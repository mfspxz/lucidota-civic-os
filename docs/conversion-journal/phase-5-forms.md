# Phase 5 — Forms / Submissions / Private Files (2026-11-24)

Lane: Phase 5 (Forms, Submissions, private file references).
Spec: `../../MISSION.md` §§13, 14, 32 (Phase 5), §23, §29.
Code: `crates/civic-core/src/{forms,id,command,kernel,receipt,store,verdict}.rs`,
`crates/civic-store/src/lib.rs`, tests in
`crates/civic-store/tests/forms.rs`.
Commits: `2afb976` (core types), `3095ff6` (commands +
verdicts + receipt events), `7f80034` (store traits),
`c244281` (kernel), `0387309` (stores), `a36e563` (fmt pass),
`41ed276` (tests).
Conversion receipts: `p5-001`…`p5-005` in
`../../conversion-ledger.jsonl`.

## What was built

Three types for the form machinery — `FormDefinition`,
`FormRevision`, `Submission` (plus the `ReviewDecision` act) —
and two for private files — `FileReference`,
`FileAccessGrant` — tenant + revision on every one. Six typed
commands through the SAME pipeline as Phases 1–4:
`DefineForm`, `SubmitForm`, `ReviewSubmission`, `AttachFile`,
`GrantFileAccess`, `RevokeFileAccess`. No second mutation
path; no new framework. Both store adapters gained the five
entity kinds (memory + append-log `put_*` ops with replay),
and the receipt chain gained six events (`FormDefined`,
`FormSubmitted`, `SubmissionReviewed`, `FileAttached`,
`FileAccessGranted`, `FileAccessRevoked`).

The semantics that matter:

- A **definition revision pins the schema a submission
  answers**. `DefineForm` creates a form at definition
  revision 1 or — against an expected entity revision —
  redefines it, minting definition revision *n*+1 as a new
  immutable `FormRevision` (derived id `{form}#rev-{n}`, the
  occurrence-id rule a second time). `SubmitForm` validates
  the answers against the form's *current* revision and pins
  that number on the submission; later redefinitions cannot
  move it, and the workflow test proves a pinned submission
  survives a redefinition byte-for-byte.
- **Answers are structured data**: one typed `AnswerValue`
  per declared field, validated by the pure
  `validate_answers` — no undeclared fields, no duplicates,
  kind must match kind, a choice must be offered, every
  required field answered. There is no catch-all string
  variant for an answer to hide in, and no free-text blob
  standing in for fields: autopsy R3's camp-paper columns
  (vehicle, structures, `shrimp_relationship`) are field
  *instances* in a tenant's definition, never kernel columns.
- **Review** is Phase 2's discipline a third time: a decline
  requires a non-empty reason (schema stage), a decided
  submission cannot be re-reviewed (state denial), a stale
  reviewer conflicts. What review deliberately does NOT do
  is mint a Membership: the source's approval did (autopsy
  row 5), but that is the tenant's join *workflow* — two
  receipted commands composed by a client — not a kernel
  side effect hiding inside a review.
- A **file reference** is a handle, not a location: owner,
  tenant, content digest, size, binding (to a submission or
  a person). The core stores references, never bytes — and
  never a URL. Its `visibility` field can only ever be
  `FileVisibility::Private`, because that enum has one
  variant; see the ST-04 section below.
- **Submission answers are private data with a kernel read
  path.** `Kernel::submission_answers` grants exactly the
  submitter and holders of the tenant's `submission.review`
  capability; everyone else gets a typed
  `MissingCapability` denial — never an empty result, so
  "you may not see this" and "there is nothing to see"
  (a `NotFound` denial) stay different facts.
- **File answers bind the two halves**: an answer may
  reference only the submitter's own file, bound to this
  submission or to the submitter. Filing someone else's
  document under your name is `FileAccessDenied`; a read
  grant is not a filing basis.

## The structural kill: F-04 / ST-04

The source's `application-files` bucket was created public
(migration `029`); applicant attachments were world-readable
by anyone holding the object URL until migration `072` made
the bucket private. The cause, per the autopsy: visibility
was a bucket-creation *default* chosen by the feature
migration — private data inherited a public choice.

Here the choice does not exist. `FileVisibility` has exactly
one variant. No command carries a visibility, no tenant
configuration names one, and there is no URL field anywhere
in the type for a leak to consist of — the named test
(`private_upload_never_publicly_readable`) asserts the
serialised reference contains no URL-shaped field or value,
then walks the only access path the API offers, the kernel's
`file_access` question:

- unauthenticated → `Deny(Unauthenticated)`;
- a fellow tenant member with no grant →
  `Deny(FileAccessDenied)` — a new typed reason, because
  file access is grant-based and a capability denial would
  misdescribe a fully capable principal who simply holds no
  grant for this file;
- the tenant's reviewer → denied too: the review capability
  reads *answers*, and conflating that with attachment
  access is exactly the ambient-authority move this phase
  exists to refuse — the reviewer gets the file when the
  owner grants it, as an explicit receipted act;
- the owner → `Granted`; after `GrantFileAccess` the
  grantee → `Granted`; after `RevokeFileAccess` → denied
  again;
- the same id asked under another tenant →
  `BoundaryViolation`;
- an unreadable grant record → `Unknown`, and `Unknown`
  grants nothing (§23).

Grants themselves are revisioned entities: duplicate active
grants deny, revocation is a state transition (never a
deletion — who *had* access stays on the record), and both
acts receipt. `SECURITY_TRANSFORMATION.md` ST-04 is now
**PROVEN**, with the honest boundary stated there: byte
serving behind a `Granted` verdict is deployment machinery
(Phases 8–9); this phase proves the kernel question and
that no other path exists in the core.

## A new surface, named: kernel read questions

Phases 1–4 never needed one — their reads were projections
and tests reading the store directly, and no privacy rule
rode on them. Privacy forced the surface: two `&self`
methods on the kernel returning `ReadOutcome<T>` (`Granted`
/ `Denied` / `Unknown` / `BoundaryViolation`). Reads mutate
nothing and receipt nothing, but they are answered by the
kernel, from grants and capabilities — not by handing
clients the store and trusting them to filter. One
consequence worth recording: `Capability::permits` is
mutation-shaped (it refuses `ReadOnly` outright), so the
submission read uses a read-shaped predicate over the same
capabilities — a ReadOnly review capability authorises
*reading* answers while the pipeline still refuses it the
review *mutation*. Same capability, two questions, two
correct answers.

## §18 questions

- **What did we encounter?** The source's application
  machinery (autopsy rows 4, 5, 43, 52): a config-blob form
  (`config_member_form`), answers in a wide row whose
  columns were schema and data at once, review as a status
  flip on that row, polls as a separate two-table feature,
  and five storage buckets of which the private one started
  public (F-04).
- **What assumption did the source make?** That a form is a
  blob you edit in place, an answer is a column, approval
  is a flag, and storage visibility is a default a feature
  migration picks. Each assumption is a place where the
  generic fact (schemas version; answers are data; review
  is an act; private is a property of the type) was
  represented as something weaker.
- **Why is it domain-specific?** The fields are (vehicle,
  structures, the shrimp question — R3, tenant content).
  The mechanics are any community's: ask structured
  questions, receive private answers, review them, hold
  people's documents without exposing them.
- **What is the generic primitive?** FormDefinition +
  FormRevision + Submission + ReviewDecision (§13 already
  named all four, FormRevision included) and, for the
  private half of row 52, FileReference + FileAccessGrant.
  One genuinely new *surface*, not primitive: the kernel
  read question (`ReadOutcome`), recorded above.
- **Did an organelle already exist?** Yes — the Phase 1
  kernel pipeline, receipt chain, and both store adapters
  absorbed all six commands exactly as in Phases 3–4. The
  subject-check shape (FulfilCommitment's) carried grant
  and revoke authority without modification. Organelle
  leverage is recorded qualitatively, not as an invented
  percentage.
- **What code was actually necessary?** 1,809 new src lines
  (git insertions, Phase 4 HEAD → Phase 5 src commits; core
  1,440, store adapters 369) + 1,560 test lines. Per file:
  `forms.rs` 347, `kernel.rs` ~709, `civic-store/lib.rs`
  369, `command.rs` ~228, `store.rs` ~116, `verdict.rs` 24,
  `receipt.rs` 19, `lib.rs` ~19, `id.rs` 5.
- **What failed?** Two fixture defects, both mine, both
  instructive. (1) My test config named a role `Reviewer`,
  colliding with the neutral fixture's own verifier role
  name — tenant creation correctly refused the duplicate
  role; renamed to `FormReviewer`. (2) My first Applicant
  fixture carried no `file.grant` capability, so the owner's
  own grant commands denied at the capability stage. The
  kernel was right and the fixture was wrong: §24 admits no
  ownership bypass — the owner needs the capability like
  anyone, and ownership enters as the *subject scope* that
  confines it. The fixture now grants applicants self-only
  grant/revoke, and the denial the pipeline produced on the
  way is the phase's best evidence the pipeline has no
  side doors. A third, smaller repeat: the replay test
  initially compared a rebound kernel's digest and hit
  Phase 3's recorded lesson (bootstrap grants are additive
  at bind); it now compares the replayed store, as Phase
  4's test does.
- **What did the tests prove?** 8 new tests, 51/51 workspace
  green (43 baseline + 8), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane: the end-to-end workflow
  (define → attach → submit pinning rev 1 → redefine →
  submit pinning rev 2 → accept + decline, receipt sequence
  and chain verified); ST-04's named test (above); the
  grant lifecycle (subject-confined granting, duplicate
  active grant, single-use ids, ghost grantee, stale-revoke
  conflict, double-revoke state denial, re-grant after
  revoke); submission privacy (submitter and reviewer read,
  capability-less member typed-denied, unauthenticated
  denied, missing submission NotFound, cross-tenant
  BoundaryViolation); pinned-revision validation (five
  malformed-answer shapes, four definition-shape failures,
  old-shape answers refused after redefinition, file-answer
  ownership and binding discipline); review discipline
  (reasonless decline, capability-less review, re-review,
  stale conflict, self-only reviewer confined to own
  submissions); boundary and capability across two tenants;
  append-log replay reproducing the store digest with an
  active grant still opening and a revoked one still
  denying.
- **What remains Unknown?** (a) The byte-serving adapter:
  the core proves the access *question*; an adapter that
  serves content only behind `Granted` is deployment
  machinery for Phases 8–9, and its fidelity to the verdict
  is an adapter contract this phase cannot test. (b)
  Answering a *non-current* definition revision
  deliberately (a tenant re-opening last year's form) is
  undesigned: submissions pin current, period — named, not
  decided. (c) Whether acceptance of an application
  submission should be *composable in one transaction*
  with GrantMembership (the source's single act) — today
  it is two receipted commands a client composes; a
  tenant burned by a half-joined member would force the
  question. (d) File retention/deletion: references are
  never deleted by any command this phase; content
  lifecycle is undesigned, deliberately — deletion is the
  irreversible act and no tenant has forced its semantics.
  (e) Multi-kernel races on shared storage remain Phase
  10's question, as in Phases 2–4.

## §16 mapping rows — Phase 5 features

source_LOC is UNKNOWN for every row (the source repo is
dark; Phase 0 census). target_reused_LOC is not honestly
separable per row — the rows share the Phase 1–4 pipeline,
receipt chain, and store plumbing, which the phase reused
wholesale; target_new_LOC per row counts that row's primary
artifacts (types + command + kernel arm + read question,
approximate, marked ~), with the shared store-trait /
adapter lines (485) counted once in the phase total
(1,809 src lines), not per row.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 4 | Camp application | `applications`; `config_member_form`; `lib/form-config.ts`; `POST /api/apply` | Joining = applying to one camp, on paper-form fields; the form is a config blob edited in place | FormDefinition + FormRevision (immutable, pinned) + Submission (structured answers) | kernel pipeline + receipt chain (Phases 1–4) | no | yes (types + 2 commands + answer validation) | ~390 | forms_workflow_end_to_end, answers_validate_against_pinned_revision, forms_survive_append_log_replay | — | converted | p5-001 |
| 5 | Application review flow | `applications.status`, `reviewed_by/at`, `admin_notes` | An admin approves people into the camp; approval mints membership as a side effect | ReviewDecision on Submission (accept/decline, reason discipline); membership minting is a separate composed command, not a review side effect | kernel pipeline; Phase 2's reason discipline | no | yes (command + read question) | ~200 | review_reason_discipline, submission_answers_are_private, forms_workflow_end_to_end | — | converted | p5-002 |
| 43 | Polls + votes | `polls`, `poll_votes` (024); `members.can_manage_polls` | Dashboard polls are their own feature with their own tables; changing an answer deletes and re-inserts votes | FormDefinition (single question) + Submission — the row's own autopsy decomposition; no poll code exists or is needed. (Vote *replacement* semantics are a submission-revision question, named in the phase's unknowns by analogy with (b); not built.) | kernel pipeline (via row 4) | no | no | 0 (shared with row 4) | — (no dedicated test; converted by row 4's machinery, stated plainly rather than claimed as separately proven) | — | converted (as row 4) | p5-001 |
| 52 | File uploads (avatars, application files, icons) | Storage buckets `avatars`, `application-files`, `group-badges`, `schedule-icons`, `lead-up-images`; `lib/tenant-db.ts` `objectPath()`, `lib/application-files.ts` | Objects namespaced per community; visibility is a bucket default — one bucket private, the rest public, and the private one started public | FileReference (typed handle: owner, tenant, digest, binding; no URL, no bytes in core) + FileAccessGrant (explicit, revocable). The public buckets' content is presentation/tenant content, outside the kernel's private-file machinery | kernel authorization + receipt chain; object storage stays an adapter concern behind the access verdict | no (adapter owed at deployment, Phases 8–9) | yes (types + 3 commands + access question) | ~480 | private_upload_never_publicly_readable, file_grants_are_explicit_and_revocable, forms_respect_boundary_and_capability | F-04 (ST-04 → PROVEN) | converted | p5-003 |
| R3 | `shrimp_relationship` and the camp-paper fields | `applications` columns | Tenant *content*, not concepts (autopsy's own verdict) | Field instances inside a tenant's FormDefinition — they ride row 4's machinery as data | kernel pipeline (via row 4) | no | no | 0 (shared with row 4) | — | — | converted (as data in row 4) | p5-001 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that all six commands run on the
unmodified Phase 1 pipeline and both pre-existing store
adapters, and the phase's only new surface is the read
question two privacy rules required). time_started /
time_completed: 2026-11-24, this lane's session (see ledger
receipt timestamps). commit_sha: `2afb976`, `3095ff6`,
`7f80034`, `c244281`, `0387309`, `a36e563`, `41ed276`.
