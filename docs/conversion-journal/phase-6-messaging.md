# Phase 6 — Messaging / Notifications / Outbox (2026-11-24)

Lane: Phase 6 (Messaging, Notifications, Outbox).
Spec: `../../MISSION.md` §§13, 14, 32 (Phase 6), §23, §29.
Code: `crates/civic-core/src/{messaging,id,command,kernel,receipt,store}.rs`,
`crates/civic-store/src/lib.rs`, tests in
`crates/civic-store/tests/messaging.rs`.
Commits: `622b964` (core types), `652a076` (commands +
receipt events), `648a9c4` (store traits), `eda28e8`
(kernel), `8780951` (stores), `85d051c` (fmt pass — see the
disclosure in "What failed"), `1ec142e` (tests).
Conversion receipts: `p6-001`…`p6-005` in
`../../conversion-ledger.jsonl`.

## What was built

Three types — `Message`, `NotificationPreference`,
`OutboxEntry` — tenant + revision on every one. Five typed
commands through the SAME pipeline as Phases 1–5:
`SendMessage`, `SetNotificationPreference`,
`QueueNotification`, `MarkDelivered`, `MarkFailed`. No
second mutation path; no new framework. Both store adapters
gained the three entity kinds (memory + append-log `put_*`
ops with replay), and the receipt chain gained five events
(`MessageSent`, `NotificationPreferenceSet`,
`NotificationQueued`, `NotificationDelivered`,
`NotificationFailed`).

The semantics that matter:

- **A message is content with a privacy rule, so it got a
  kernel read question** — Phase 5's pattern, a second time.
  `Kernel::message_content` grants exactly the sender, a
  named recipient, and holders of the tenant's
  `message.moderate` capability; everyone else gets a typed
  `MissingCapability` denial — never an empty result.
  `message.moderate` is the first action in `KNOWN_ACTIONS`
  that no command requires: authority that exists only to
  answer a read question, recorded in the table's comment.
- **A preference is an entity, not a default.** One
  `NotificationPreference` per (person, channel, category),
  kernel-enforced: a second record for a triple is
  `AlreadyExists`, revisions are checked, and the record's
  history is the receipt chain. `SetNotificationPreference`
  is subject-checked — a self-only holder sets only their
  own consent; an administrator setting another's is an
  any-subject act the receipt names. There is no defaults
  table anywhere in the store surface for absence to fall
  back into.
- **Queueing and delivering are different acts.** The
  outbox entry is the idempotent claim §23 requires before
  an external side effect: a worker (deployment machinery)
  delivers *an entry, by id* and reports the outcome back
  through `MarkDelivered` / `MarkFailed` against its
  revision. The entry's state machine — Pending → Sent /
  Failed(reason), with Suppressed(reason) born at queue
  time — is terminal outside Pending: a retry is a new
  entry, never a resurrection. Reports are capability- and
  subject-scoped (a self-only reporter reports only entries
  addressed to themselves).
- **The suppression decision is data, not a verdict on the
  queue command.** `QueueNotification` executes and creates
  its entry whether the consent answer is Send or Suppress;
  the answer is the entry's birth state and a line in the
  receipt. Making the command *fail* on a bad preference
  read would have repeated the source's move in mirror
  image — a failure deciding silently, leaving no trace of
  what was refused or why.

## The structural kill: F-05 / ST-05

The source's `getNotificationPreferences` "fails open to
all-defaults-ON" — verbatim, twice (migrations `056` and
`066`): a member whose preference row could not be read was
emailed as if they had opted in to everything. The cause,
per the autopsy: preference absence/error and preference
consent shared one representation — defaults-ON.

Here the representations cannot collide, because there is
no default for them to share. The consent question is the
pure function `messaging::delivery_decision`, answered by
the kernel from committed state inside the queue
transaction (the command carries no client-side preference
observation — that would be the fail-open read in a typed
costume). Every input has a defined, closed answer:

- coherent opt-in → Send; coherent opt-out →
  Suppress(OptedOut) — for essential and optional alike: a
  recorded "no" outranks a default in either direction;
- no record → Suppress(NoOptInRecorded) for optional
  communication (a positively read opt-in is required,
  §23), Send for essential (essential is precisely the
  class whose delivery may not hinge on a row existing);
- a record naming a different person, channel, category,
  or tenant than the question → incoherent →
  Suppress(PreferenceUnknown): the store returned something
  that is not this person's consent, and a corrupt row can
  no more manufacture consent than a missing one can;
- a failed read never reaches the function: the kernel
  maps the store error to Suppress(PreferenceUnknown)
  directly, with the failure detail recorded on the entry
  and on the receipt.

The named test (`preference_lookup_failure_never_sends`)
injects the failing store, runs the reminder automation,
and proves zero entries become deliverable, both classes
suppress, delivery reports against suppressed entries are
refused, and the run's receipts record the Unknown.
`suppression_decision_matrix` proves the rest, including
the corrupt-record case (a wrong-row read *claiming
opt-in* still suppresses). `SECURITY_TRANSFORMATION.md`
ST-05 is now **PROVEN**, with the honest boundary stated
there: the send itself is a worker's act behind the state
machine; a worker that bypasses the outbox violates an
adapter contract this phase cannot test (Phases 8–9 own
that machinery).

## §18 questions

- **What did we encounter?** The source's communication
  machinery (autopsy rows 29, 30, 35, 36, 40, 41, 42): two
  cron email senders deduplicated by a ledger table,
  conversations in three tables with group access derived
  from group membership, system notes via a magic sender
  string, bell notifications split into two tables by
  audience, per-person preference columns defaulting ON —
  and the preference read that failed open, twice, in
  writing.
- **What assumption did the source make?** That consent is
  a column default, a send is a cron job's side effect, a
  thread's privacy is a join, and "the system" is a sender
  value. Each assumption is a place where the generic fact
  (consent is a recorded act; delivery is a state machine;
  privacy is a question the kernel answers; an automation
  is a principal) was represented as something weaker.
- **Why is it domain-specific?** The categories are
  (attunement nudges, event reminders — tenant vocabulary).
  The mechanics are any community's: write to named people,
  record who wants what on which channel, queue deliveries,
  prove what was sent, refused, and why.
- **What is the generic primitive?** Message +
  NotificationPreference + OutboxEntry — all three already
  named in §13. One genuinely new *action*, not primitive:
  `message.moderate`, the read-side authority for the
  privacy question. Two honest non-conversions, recorded
  in the §16 rows rather than claimed: Conversation
  (threading) and Announcement are §13 primitives this
  phase did not build.
- **Did an organelle already exist?** Yes — the Phase 1
  kernel pipeline, receipt chain, both store adapters, and
  Phase 5's read-question surface absorbed all five
  commands and the privacy question. The messaging/outbox
  organelle class (005 §16) remains ADAPTER-shaped: the
  kernel owns the consent question and the state machine;
  the delivery worker is the adapter, and it does not exist
  yet — it is deployment machinery for Phases 8–9.
  Organelle leverage is recorded qualitatively, not as an
  invented percentage.
- **What code was actually necessary?** 1,461 new src
  lines (git insertions, Phase 5 HEAD → Phase 6 src
  commits; core 1,111, store adapters 350) + 1,405 test
  lines. Per file: `messaging.rs` 289, `kernel.rs` ~515,
  `civic-store/lib.rs` 350, `command.rs` ~181, `store.rs`
  ~94, `receipt.rs` 20, `lib.rs` ~9, `id.rs` 3.
- **What failed?** Three defects, all mine. (1) My first
  fixture added a role named `Member`, colliding with the
  neutral fixture's own worker role of that name — tenant
  creation correctly refused the duplicate; the fixture now
  extends the worker role instead. This is Phase 5's
  role-collision lesson recurring in my own fixture a phase
  later; recorded because the experiment working on its
  author is only useful if the repeats are written down
  too. (2) The first replay run compared a *rebound*
  kernel's digest and failed — bootstrap grants are
  additive at bind (Phase 3's recorded lesson); the test
  now compares the reopened store's digest before binding,
  as Phase 4's does. (3) A commit-hygiene disclosure: the
  fmt-pass commit (`85d051c`) was staged with a broad add
  over `crates/` and also carried the then-untracked tests
  file into the tree. Its content is exclusively Phase 6
  files (verified against the commit's stat: kernel,
  messaging, store, civic-store lib, tests/messaging) — no
  foreign file was swept — but the commit message
  underdescribes it, and the discrepancy is recorded here
  rather than rewritten (history is append-only in this
  project; Phase 3's disclosure set the precedent).
- **What did the tests prove?** 8 new tests, 59/59
  workspace green (51 baseline + 8), `cargo fmt --check`
  and `cargo clippy --workspace --all-targets -- -D
  warnings` clean, all run by this lane: the end-to-end
  workflow (send → opt-in → queue Pending → delivered;
  second entry failed with reason; receipt order + chain);
  ST-05's named test (above); the suppression matrix
  (absence/opt-out/opt-in × essential/optional, consent
  scoped per channel and per category, corrupt record);
  message privacy (sender/recipient/moderator Granted,
  member typed-denied, unauthenticated denied, ghost
  NotFound, cross-tenant BoundaryViolation); the outbox
  state machine (suppressed/sent refuse reports, stale
  reporter conflicts, reasonless failure is schema-denied,
  subject-scoped reporting); preference discipline (one
  record per triple, revision conflicts, triple-mismatch
  refusal, personal consent, ghost NotFound); boundary and
  capability across the surface; append-log replay with
  digest equality — a suppression decided before the
  restart is still the decision after it.
- **What remains Unknown?** (a) Conversation: threading
  and group-derived access (autopsy row 35's other half)
  are unbuilt — messages here are addressed, not threaded;
  a group conversation whose membership *is* the recipient
  set, evaluated at read time, is the undesigned question.
  (b) Announcement (row 37) and the curated announcement
  stream (row 38, Radio) are unbuilt; a broadcast is not a
  message to enumerated recipients, and claiming otherwise
  would inflate the conversion. (c) Automation scheduling:
  automations act as principals and their acts receipt,
  but `AutomationSchedule` / `AutomationRun` (§13) are not
  entities — a run is visible only as its commands'
  receipts under the automation's person id. Whether a run
  needs its own receipted entity is a deployment question
  (Phases 8–9), named, not decided. (d) Reminder dedup: the
  source's send ledger was a UNIQUE constraint; here dedup
  is a client discipline (deterministic entry ids +
  AlreadyExists), not kernel-enforced — a careless
  automation can queue the same reminder twice under two
  ids, and both will deliver. (e) Category names are
  tenant vocabulary strings: a typo'd category creates a
  new consent silo. The failure direction is closed
  (optional mail to the typo'd category suppresses as
  unrecorded), but a category registry is undesigned.
  (f) The delivery worker itself: SMTP/push adapters
  behind the state machine are Phases 8–9 machinery, and
  their fidelity to the verdicts is an adapter contract.
  (g) Multi-kernel races on shared storage remain
  Phase 10's question, as in Phases 2–5.

## §16 mapping rows — Phase 6 features

source_LOC is UNKNOWN for every row (the source repo is
dark; Phase 0 census). target_reused_LOC is not honestly
separable per row — the rows share the Phase 1–5 pipeline,
receipt chain, read-question surface, and store plumbing,
which the phase reused wholesale; target_new_LOC per row
counts that row's primary artifacts (types + command +
kernel arm + read question, approximate, marked ~), with
the shared command/store/kernel plumbing (~396 lines:
command variants + validation + action table, receipt
events, store fault knobs, ids, exports) counted once in
the phase total (1,461 src lines), not per row.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 41 | Notification preferences | `notification_preferences` (026, 056, 066); `getNotificationPreferences` | Consent is a column default (ON); a failed read of it is indistinguishable from consent | NotificationPreference (explicit entity, one per person/channel/category) + `delivery_decision` (fail-closed pure question) | kernel pipeline + receipt chain (Phases 1–5) | no | yes (type + command + decision function + kernel question) | ~390 | preference_lookup_failure_never_sends, suppression_decision_matrix, preference_set_discipline | F-05 (ST-05 → PROVEN) | converted | p6-003 |
| 29 | Attunement nudges | `attunement_nudges` (056); `/api/cron/attunement-nudges` | A cron emails members on an admin cadence; the send is the cron's side effect and its authority is the cron's | AutomationPrincipal (the Notifier role: a principal with declared capabilities) + NotificationPreference + OutboxEntry | kernel pipeline; automations-as-principals (§8) | yes — the scheduler/delivery worker is deployment machinery (Phases 8–9); AutomationSchedule/AutomationRun entities NOT built, named in the phase unknowns | yes (shared with rows 30/41) | ~200 (shared) | preference_lookup_failure_never_sends (the automation's run), messaging_workflow_end_to_end | F-05 (via row 41) | converted (sending path; scheduler unbuilt) | p6-003 |
| 30 | Event reminders + confirmations | `event_reminders_sent` (066) | Day-before/morning-of emails; dedup by a ledger table whose UNIQUE is the lock; the send and the record are one cron act | OutboxEntry (the entry IS the send ledger: one intent, one state machine, receipted queue + report) | kernel pipeline + receipt chain | yes — delivery worker (as row 29) | yes (outbox type + 3 commands + 2 kernel arms) | ~400 | messaging_workflow_end_to_end, outbox_state_machine_discipline, messaging_survives_append_log_replay | F-05 (via row 41) | converted (dedup is deterministic-id discipline, not a kernel UNIQUE — named in the phase unknowns) | p6-001 |
| 35 | Conversations + messages | `conversations`, `conversation_participants`, `messages` (022, 033); `lib/conversations.ts` | A thread is direct (pair key) or group-bound; group access derived from group membership | Message (addressed content, kernel privacy question). **Conversation — threading and group-derived recipient sets — NOT built** | kernel pipeline + Phase 5 read-question surface | no | yes (type + command + read question) | ~275 | messaging_workflow_end_to_end, message_privacy_is_typed, messaging_respects_boundary_and_capability | — | converted (messages); threading deferred, stated plainly | p6-002 |
| 36 | System / welcome notes | `messages.visible_to`, sender `'system'` (071) | A private note authored by a magic sender string only one member sees | Message with an automation principal as sender (§8) — no system-sender value exists or is needed; single-recipient privacy is the read question's ordinary answer | kernel pipeline (via row 35) | no | no | 0 (shared with row 35) | — (no dedicated test; converted by row 35's machinery, stated plainly rather than claimed as separately proven) | — | converted (as row 35) | p6-002 |
| 40 | Bell notifications | `user_notifications` (017), `admin_notifications` | One concept split into two tables by audience | OutboxEntry on the InApp channel / Message — audience is the recipient field, not a table choice | kernel pipeline (via rows 30/35) | no | no | 0 (shared with rows 30/35) | — (no dedicated test; the split-table shape has no representation here, which is the conversion) | — | converted (as rows 30/35) | p6-001 |
| 37 | Announcements | `announcements` (020) | Admin posts updates to all approved members, with pin + expiry | Announcement (§13) — **NOT built this phase**: a broadcast to a derived audience is not a message to enumerated recipients | — | — | — | 0 | — | — | NOT converted — deferred, named rather than smuggled into Message | p6-005 |
| 38 | Radio (curated feed) | `radio_events` (061); `lib/radio.ts`; `config_radio` | An editorial feed of moments; Now/Up-next derived at read | Announcement stream (curated) + derived projection — **NOT built** (depends on row 37) | — | — | — | 0 | — | — | NOT converted — deferred with row 37 | p6-005 |
| 42 | Push tokens | `push_tokens` (062); `lib/push.ts`; `POST /api/push/register` | A device token is a delivery endpoint owned by a person | NotificationChannel::Push (the channel value) — the token *registration* is an IdentityBinding (device) concern, **NOT built**: no endpoint registry exists in the core | identity (ADAPTER per 005) | yes — endpoint registration is identity/deployment machinery | no (channel variant only, counted in messaging.rs) | ~0 | — | — | NOT converted (channel named; registry deferred to the identity/deployment phases) | p6-005 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that all five commands run on the
unmodified Phase 1 pipeline, both pre-existing store
adapters, and Phase 5's read-question surface, and the
phase's only new surface is the outbox state machine plus
one read-only action). time_started / time_completed:
2026-11-24, this lane's session (see ledger receipt
timestamps). commit_sha: `622b964`, `652a076`, `648a9c4`,
`eda28e8`, `8780951`, `85d051c`, `1ec142e`.
