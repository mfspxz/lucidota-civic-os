# Security Transformation — source bug → target invariant

Mission §30 register for Civic OS. One entry per source failure found in
the Phase 0 security autopsy (`003-security-autopsy.md`, findings F-01…
F-10). STATE discipline: an entry is PROVEN only when its named test
exists and passes against the Civic OS core. At Phase 0 no Civic OS
code existed and every entry was UNKNOWN. **Phase 1 update
(2026-11-24): ST-01, ST-02, ST-06, ST-07, ST-09 are now PROVEN** —
each carries a PHASE 1 EVIDENCE block naming its passing test.
**Phase 3 update (2026-11-24): ST-03 is now PROVEN** — see its
PHASE 3 EVIDENCE block. **Phase 5 update (2026-11-24): ST-04 is
now PROVEN** — see its PHASE 5 EVIDENCE block. **Phase 6 update
(2026-11-24): ST-05 is now PROVEN** — see its PHASE 6 EVIDENCE
block. **Phase 12 update (2026-11-24): ST-08 is now PROVEN** —
see its PHASE 12 EVIDENCE block. With that, all ten entries
in this register are PROVEN; the register's open surface is
no longer a source fault but the hostile review's HR-2a
(receipt-export tail truncation), which is not a source
fault and lives in `phase-12-review.md`.
**Post-Phase 12 update (2026-11-24): HR-2a is RESOLVED** —
the expected-head verifier (`ChainHead`,
`verify_chain_against_head`; commit `d796c6a`, journal
`hr2a-fix.md`, receipts `fix-001`/`fix-002`) makes a
tail-truncated export fail against an independently
supplied head. The register's open surface is now empty;
remaining open items are product and mesh questions, not
verifier weaknesses.
**Phase 8 update (2026-11-24): ST-01, ST-02, ST-09 each gained
a PHASE 8 EVIDENCE block** — the invariants, already PROVEN at
kernel level, are now also proven at the hosted deployment
boundary (crates/civic-host). No state changed: what changed
is the surface the proof covers.
**Phase 10 update (2026-11-24): ST-03 and ST-06 each gained
a PHASE 10 EVIDENCE block** — the multi-kernel boundary their
earlier evidence blocks deferred to Phase 10 is discharged
in its designed form: cross-node divergence surfaces as a
preserved conflict, never a silent oversell or overwrite.
No state changed: both invariants were PROVEN at the
single-kernel boundary they claimed, and the mesh adds
surfacing, not a stronger atomicity promise.
Source-side fixes (where the reference app already repaired
itself) are noted as such and do not change the target state.

---

## ST-01 — Unknown tenant resolves to a default tenant

SOURCE FAILURE
A request on an unrecognized host was served the Glåüm community:
`getCommunity()` falls back to `DEFAULT_COMMUNITY_SLUG`, whose own
default is `glaum` (ManyHands docs/database.md:48–49). During the
tenancy migration a missing tenant table likewise produced "a synthetic
default community" with a warning (docs/database.md:1399).

CAUSE
Tenant resolution returned a community on every code path; absence was
represented as a fallback string, never as a typed "no tenant."

TARGET INVARIANT
Tenant context is a required, typed input to every repository query
(mission §3). Missing, unknown, or ambiguous tenant yields
`AuthorizationVerdict::Deny` before any state is read. There is no
default tenant value anywhere in the core.

ORGANELLE
identity / tenant context (ADAPTER per 005 §3) + kernel authorization
(FITS per 005 §8) — the kernel refuses commands without a bound tenant.

TEST
`missing_tenant_never_mutates()` — every command in the proving slice
run with absent, unknown, and ambiguous tenant context; all must Deny
and leave the store byte-identical.

RECEIPT
conversion-ledger `secaut-002`; autopsy F-01.

PHASE 1 EVIDENCE (2026-11-24): `missing_tenant_never_mutates()`
passes (crates/civic-store/tests/hostile.rs): absent context ->
Deny(MissingTenant), context/command disagreement ->
Deny(AmbiguousTenant), agreed-but-nonexistent tenant ->
Deny(UnknownTenant), CreateTenant absent/ambiguous -> Deny, and
the store digest is byte-identical after every attempt. Receipt
p1-010. The header note above ("every entry is UNKNOWN") is
superseded for this entry by this state.

PHASE 8 EVIDENCE (2026-11-24): the invariant now holds at the
hosted deployment boundary too (crates/civic-host/tests/
hosted.rs). `unknown_tenant_selector_is_kernel_denied_and_
store_unchanged`: a well-formed command with a valid
credential, addressed to /t/ghost-town/commands, is denied by
the KERNEL's stage 1 as Deny(UnknownTenant) and the store
digest is byte-identical afterward. `missing_and_ambiguous_
selectors_never_construct_a_command`: no selector anywhere
renders Deny(MissingTenant) and disagreeing selectors render
Deny(AmbiguousTenant), both produced by the host BEFORE any
Request exists (no well-formed request can be constructed
without a tenant), with the store byte-identical and zero
receipts appended. There is no default tenant constant in
civic-host: the Host route table has no fallback row, and an
unmapped Host is an absent selector, not a guess. Receipt
p8-002. State unchanged: PROVEN (kernel level, Phase 1) —
this block extends the same invariant to the wire.

STATE: PROVEN

---

## ST-02 — Missing JWT secret upgrades the data path to service-role

SOURCE FAILURE
The tenant-scoped Supabase client sends a per-community JWT only when
`SUPABASE_JWT_SECRET` is set; unset, scoped queries fall back to the
service-role key, which bypasses RLS entirely (docs/database.md:27–29,
1380). One missing env var silently converted the fenced data path
into an unfenced one.

CAUSE
Authority was selected by configuration *presence*: the fallback for
"cannot prove tenant scope" was a more powerful credential, not a
refusal.

TARGET INVARIANT
Storage adapters are constructed with exactly the authority of their
declared capability (mission §9). A deployment that cannot provide
tenant fencing cannot advertise the scoped-storage capability; the
core has no code path that widens authority when configuration is
absent. Absence → startup Deny, never a stronger key.

ORGANELLE
storage (ADAPTER per 005 §13) + capability registry — adapter
capability advertisement is checked by the kernel at bind time.

TEST
`unfenced_storage_never_binds()` — boot the core with a storage
adapter that cannot enforce tenant scope; binding must fail and no
command may execute.

RECEIPT
conversion-ledger `secaut-003`; autopsy F-02.

PHASE 1 EVIDENCE (2026-11-24): `unfenced_storage_never_binds()`
passes: Kernel::bind refuses StoreCapabilities{tenant_fenced:
false} with BindError::UnfencedStorage and {revision_checked_
commits: false} with BindError::RevisionsNotChecked. Proven at
the bind/advertisement surface — the only storage surface Phase 1
has; no code path widens authority when configuration is absent.
Receipt p1-011.

PHASE 8 EVIDENCE (2026-11-24): the deployment boundary now
has the same shape as the bind surface. `host_without_auth_
material_refuses_to_start` (crates/civic-host/tests/
hosted.rs): a HostConfig with zero credentials fails
Host::start with HostError::NoAuthMaterial; a credential
naming an unprovisioned binding fails with
DanglingCredential; duplicate tokens fail with
DuplicateCredential; a config file without a credentials
field does not parse, so the binary exits before binding a
socket. There is no degraded mode to fall into: missing
configuration does not select a wider mode, it prevents the
deployment from existing. `unauthenticated_requests_accept_
zero_mutations` proves the running side: no header and a
garbage token both reach the kernel as NO principal and are
denied Unauthenticated, receipted, with no entity created.
Receipt p8-002. State unchanged: PROVEN (kernel bind level,
Phase 1) — this block extends the same invariant to
deployment configuration.

STATE: PROVEN

---

## ST-03 — Capacity checked, then mutated, in two steps

SOURCE FAILURE
Shift signup counted occupants and inserted as separate steps; two
concurrent signups could both take the last slot of a capped shift.
The source fixed this itself on 2026-08-27 with migration `073`:
`claim_shift_signup()`, "capacity count + signup insert in one
advisory-locked transaction, replacing the route's racy
read-then-insert" (docs/database.md:1402–1405).

CAUSE
Capacity was a read-side observation, not a property of the mutation;
nothing serialized the check against the insert.

TARGET INVARIANT
Claims against capped resources are single atomic commands
(mission §23): the kernel executes check-and-claim inside one
transaction against an expected revision, so the last slot can be
claimed exactly once under any concurrency.

ORGANELLE
kernel authorization + storage transaction contract
(`commit(expected_revision, …)`, mission §9).

TEST
`last_slot_claimed_exactly_once()` — N concurrent claims against a
capacity-1 occurrence; exactly one succeeds, N−1 receive typed Deny,
and the receipt chain shows one claim.

RECEIPT
conversion-ledger `secaut-004`; autopsy F-03. (Source-side fix
exists; the *target* invariant is unproven until the test runs.)

PHASE 3 EVIDENCE (2026-11-24)
The named test exists and passes: `last_slot_claimed_exactly_once`
(crates/civic-store/tests/events.rs) — 8 principals race on a
barrier for the single seat of a capacity-1 occurrence through
the full kernel pipeline; exactly one claim executes, 7 receive
`Deny(CapacityExhausted { capacity: 1 })`, `seats_taken` ends at
1, exactly one `OccurrenceReserved` receipt exists, and the
chain verifies. A second race at capacity 3 with 10 racers
(`capacity_never_oversells_under_race`) lands exactly 3 claims.
The invariant is structural, not a check someone remembered:
`ReserveOccurrence` carries no expected revision and no
capacity observation; the store surface has no remaining-
capacity read and no `seats_taken` write outside the kernel's
reserve/cancel transactions; the check reads the occurrence
inside the claim's own expected-revision commit. Workspace at
the time of the run: 35/35 tests green, fmt + clippy clean.
Conversion receipts: `p3-001`…`p3-006`; commits `0970201`,
`d7b08f5`, `0948a9e`, `3fbd286`, `ac31e79`. Honest boundary
(same as Phase 2's): the race serialises through one kernel —
two kernels racing on shared storage is Phase 10's problem,
named in journal `phase-3-events.md`.

PHASE 10 EVIDENCE (2026-11-24)
The boundary named above is discharged — in the only form
the mesh honestly offers. `partition_capacity_overclaim_
surfaces_as_conflict` (crates/civic-store/tests/mesh.rs):
two sovereign kernels, partitioned, each claim the single
seat of a capacity-1 occurrence; ST-03 holds on both
(each node's claim is atomic against its own state). On
heal, the second claim does NOT oversell and is NOT
silently dropped: re-execution meets `CapacityExhausted`,
the import classifies it as state divergence, and the
over-claim is preserved as a conflict record naming the
occurrence — the first holder keeps the seat, a human
decides, and the decision itself composes ordinary
commands (cancel the local hold, then `ResolveConflict`
for the remote claim, which re-executes and lands). The
global-capacity promise was never made by this invariant
and is not made now: what Phase 10 adds is that a
cross-node over-claim becomes *evidence* instead of an
oversell. Workspace at the time of the run: 98/98 tests
green, fmt + clippy clean. Conversion receipts:
`p10-001`…`p10-004`; commits `7738386`, `f40b54e`. State
unchanged: PROVEN (single-kernel atomicity, Phase 3) —
this block records the mesh-boundary behaviour the
earlier evidence deferred.

STATE: PROVEN

---

## ST-04 — Applicant attachments in a public bucket

SOURCE FAILURE
The `application-files` bucket was created public with a public read
policy (migration `029`); applicant file-upload attachments were
"readable by anyone holding the object URL" until migration `072`
made the bucket private with signed-URL reads — the source's
2026-08-27 security review (docs/database.md:1183–1184, 1357–1360).

CAUSE
Storage visibility was a bucket-creation default chosen by the
feature migration, not an invariant of the object-storage layer;
private data inherited a public default.

TARGET INVARIANT
Object storage is private by construction (mission §29: private file
protection is a hard kernel invariant tenants cannot configure
away). Reads of non-public objects happen only through a
capability-checked command that mints a short-lived signed URL;
there is no public-bucket state for tenant file uploads to land in.

ORGANELLE
object storage (ADAPTER per 005 §17) + kernel authorization.

TEST
`private_upload_never_publicly_readable()` — upload via the private
file flow; unauthenticated and cross-tenant fetches of the object URL
must fail; owner fetch via the read command succeeds.

RECEIPT
conversion-ledger `secaut-005`; autopsy F-04. (Source-side fix
exists; target invariant unproven.)

PHASE 5 EVIDENCE (2026-11-24)
The named test exists and passes
(crates/civic-store/tests/forms.rs), and the invariant it
proves is stronger than the Phase 0 sketch above: there is
no object URL to fetch. A `FileReference` is a typed handle —
owner, tenant, content digest, binding — with no URL field,
no public-read path, and no visibility setting: the
`FileVisibility` enum has exactly one variant (`Private`),
no command takes a visibility, and no configuration names
one, so there is no public state for a tenant file to land
in (§29: private file protection is not configurable
because the type gives configuration nothing to set). The
test asserts the serialised reference contains no URL-shaped
field or value, then runs the only access path that exists —
the kernel's `file_access` question, answered from ownership
and explicit `FileAccessGrant`s: unauthenticated →
Deny(Unauthenticated); a fellow tenant member with no grant
→ Deny(FileAccessDenied); the tenant's reviewer (whose
capability reads submission *answers*) → Deny(FileAccessDenied)
— reading answers is not file access; the owner → Granted;
after an explicit grant → Granted; after revocation →
Deny(FileAccessDenied) again; the same reference id asked
under another tenant → BoundaryViolation. Grants are
created/revoked only through the pipeline by the owner or an
any-subject capability holder, are receipted
(FileAccessGranted / FileAccessRevoked), and revocation is a
revisioned state transition, never a deletion — the history
of who had access survives the access. The grant record
being unreadable yields Unknown, and Unknown grants nothing.
Workspace at the time of the run: 51/51 tests green, fmt +
clippy clean. Conversion receipts: `p5-001`…`p5-005`;
commits `2afb976`, `3095ff6`, `7f80034`, `c244281`,
`0387309`, `41ed276`. Honest boundary: the core stores
references, never bytes — a storage adapter serving content
behind a `Granted` verdict is deployment machinery (Phases
8–9), and its obligation to check the verdict is an adapter
contract, not something this phase's tests can reach.

STATE: PROVEN

---

## ST-05 — Failed opt-out lookup treated as opt-in

SOURCE FAILURE
`getNotificationPreferences` fails open: "an errored select fails
open to all-defaults-ON" — recorded verbatim for both the attunement
nudge emails (migration `056`, docs/database.md:1276–1278) and the
event reminder emails (migration `066`, docs/database.md:1330–1331).
A member whose preference row could not be read was emailed as if
they had opted in to everything.

CAUSE
Preference absence/error and preference consent shared one
representation: defaults-ON. The read failure was modelled as the
most permissive preference.

TARGET INVARIANT
Communication consent is fail-closed (mission §23): a preference
lookup that errors or returns Unknown yields
`AuthorizationVerdict::Unknown`, and Unknown does not send. Optional
communication requires a positively read opt-in (or a positively read
default the member has not overridden — never an error).

ORGANELLE
messaging / outbox (ADAPTER per 005 §16) — the send command asks the
policy engine; the outbox refuses Unknown verdicts.

TEST
`preference_lookup_failure_never_sends()` — inject a failing
preference store; run the reminder automation; zero messages enter
the outbox and the run receipt records the Unknown verdict.

RECEIPT
conversion-ledger `secaut-006`; autopsy F-05.

PHASE 6 EVIDENCE (2026-11-24)
The named test exists and passes
(crates/civic-store/tests/messaging.rs), and the mechanism is
stronger than a check at send time: consent has exactly one
representation — a `NotificationPreference` entity, one per
(person, channel, category) — and there is no defaults table,
no tenant fallback row, and no "effective preference" merge
anywhere in the store surface for a failure to fall back
into. The suppression decision is the pure function
`messaging::delivery_decision`, answered by the kernel from
committed state inside `QueueNotification`'s transaction;
the command carries no client-side preference observation.
Its answers: a coherent opt-in → Send; a coherent opt-out →
Suppress(OptedOut), for essential and optional classes
alike; no record → Suppress(NoOptInRecorded) for optional,
Send for essential (essential is the class whose delivery
may not hinge on a row existing; a *recorded* no still
outranks it); a record naming a different person, channel,
category, or tenant than the question → incoherent →
Suppress(PreferenceUnknown). A failed preference read never
reaches the function at all: the kernel maps the store
error to Suppress(PreferenceUnknown) directly. The named
test injects the failing store
(`MemoryStore::failing_preference_reads`), runs the reminder
automation (a Notifier principal — an automation with
declared capabilities, §8), and proves: both queued entries
(optional and essential) are born
Suppressed(PreferenceUnknown(..)) with the failure detail on
the entry; zero entries are Pending; a delivery report
against a suppressed entry is refused as InvalidState; and
both `NotificationQueued` receipts record the Unknown.
`suppression_decision_matrix` proves the rest of the matrix,
including the corrupt-record case via
`MemoryStore::corrupt_preference_reads` — a store returning
another person's row *claiming opt-in* still suppresses.
Suppression is a state of a created, receipted outbox entry,
never a silent drop and never a send: the refusal is as
inspectable as a delivery. Workspace at the time of the run:
59/59 tests green, fmt + clippy clean. Conversion receipts:
`p6-001`…`p6-005`; commits `622b964`, `652a076`, `648a9c4`,
`eda28e8`, `8780951`, `85d051c`, `1ec142e`. Honest boundary:
actual delivery (SMTP/push) is deployment machinery — a
worker delivers Pending entries and reports back through
`MarkDelivered`/`MarkFailed`; a worker that sends without
owning an entry, or ignores a report refusal, violates an
adapter contract this phase cannot test. The core proves
the consent question, the state machine, and that no other
queue path exists.

STATE: PROVEN

---

## ST-06 — A shared document as the collaboration state

SOURCE FAILURE
The catering kitchen board kept its whole state as one JSON value in
a single `page_content` row (`catering_kitchen_state`,
docs/database.md:804–806); every save overwrote the entire board.
The same whole-blob upsert pattern still backs admin-edited
configuration keys (`config_member_form`, `config_attunement_tasks`,
…; docs/database.md:787–859, 1391–1392). Concurrent editors silently
destroyed each other's work — no revision, no conflict, no history.

CAUSE
Collaboration state was modelled as a document to overwrite rather
than as entities mutated by commands; last-write-wins was the only
concurrency semantics a whole-value upsert can have.

TARGET INVARIANT
Shared state is revisioned entities mutated by typed commands
(mission §§13–14, 23). A mutation carries an expected revision; a
stale writer receives a typed conflict, never a silent overwrite.
There is no whole-document save path in the core.

ORGANELLE
storage (revision-checked commit contract, mission §9) + domain core
command model.

TEST
`stale_write_never_wins()` — two writers mutate the same entity from
the same revision; the second commit is rejected as a typed conflict
and the first writer's state survives intact.

RECEIPT
conversion-ledger `secaut-007`; autopsy F-06.

PHASE 1 EVIDENCE (2026-11-24): `stale_write_never_wins()`
passes: a stale AssignRole (expected 7, actual 1) returns a typed
Conflict and the membership is untouched; the fresh write
succeeds and the previously fresh revision then conflicts. There
is no whole-document save path in the core — every mutation is a
typed command committed against an expected revision.
Receipt p1-012.

PHASE 2 EVIDENCE (2026-11-24): the proof is extended from
sequential stale writes to genuinely concurrent writers.
`racing_writers_exactly_one_wins()` passes: two administrators
on two threads, barrier-released, race AssignRole on the same
membership with the same expected revision (2) through the full
pipeline — exactly one executes, the loser receives
Conflict{expected: 2, actual: 3}, the membership revision
advances exactly once, and the receipt chain verifies.
`racing_assignments_create_exactly_one()` passes for the
creation form: two offers of one open work order yield exactly
one assignment; the loser is denied by the winner's state.
Boundary, stated plainly: the kernel is single-writer by
construction, so this proves one-kernel concurrency; a
multi-kernel race is Phase 10's mesh question, not claimed
here. Receipt p2-004.

PHASE 4 EVIDENCE (2026-11-24): the invariant is now proven in
F-06's own subject matter. The kitchen board's replacement —
ResourceNeed / ResourceOffer / ResourceCommitment /
InventoryObservation as separate revisioned entities, totals
derived from the commitment record, no board document anywhere
in the core — passes `concurrent_editors_cannot_overwrite()`:
two editors race opposite transitions (fulfil vs cancel) on
the same commitment from the same revision, barrier-released
through the full pipeline; exactly one lands; the loser
receives `DenyReason::InvalidState` naming the state the
winner left; and the (commitment state, offer claimed) pair
is one of the two consistent outcomes — Fulfilled with the
claim intact, or Cancelled with the claim released exactly
once — never a torn board. A stale writer arriving afterwards
is likewise refused and the winner's state survives
byte-for-byte. The claim form passes too:
`double_claim_never_overcommits()` — two accepters race one
offer of 5; exactly one commitment is created, `claimed` ends
at exactly 5, and the loser receives
`QuantityExhausted{remaining: 0}`. State unchanged: PROVEN.
Receipt p4-004.

PHASE 7 EVIDENCE (2026-11-24): the invariant is now proven in
F-06's *other* subject matter — the pattern's surviving half.
The source's page copy and admin configuration were whole-blob
`page_content` upserts to the end (docs/database.md:787–859,
1391–1392); their replacement is ContentDocument +
ContentRevision: structured bodies on immutable revisions,
publication as a pointer moved only by command, no
whole-document save path anywhere in the core.
`racing_editors_exactly_one_revision_minted()` passes: two
editors race ReviseDocument on one document from the same
expected revision, barrier-released through the full pipeline;
exactly one executes, the loser receives
Conflict{expected: 1, actual: 2}, and — because the kernel
checks the revision before minting — the document holds
exactly the winner's one new revision; the loser leaves no
orphan revision behind. `publish_pointer_names_exactly_one_revision()`
passes for the reader side: revising after publishing moves
nothing a reader can observe until a new publish moves the
pointer, so the half-edited draft the blob pattern served
interleaved with the live copy is unrepresentable — a reader
is handed a finished revision or a typed denial. Boundary,
stated plainly as in Phases 2–4: one kernel serialises the
race; multi-kernel races are Phase 10's question. State
unchanged: PROVEN. Receipt p7-003.

PHASE 10 EVIDENCE (2026-11-24): the multi-kernel question
is answered, and last-write-wins loses there too.
`partition_divergent_edits_conflict_and_resolve`
(crates/civic-store/tests/mesh.rs): two kernels revise the
same document from the same base revision while
partitioned; on heal, neither write overwrites the other —
each node's re-execution of the other's revision meets the
revision conflict, and the divergence is preserved as a
conflict record holding the losing-side operation whole
(command + origin receipt). Resolution is an explicit,
capability-gated, receipted command; the Remote-wins path
re-executes the preserved command with its expected
revision translated, so even the *resolution* cannot
silently overwrite — it must pass the same revision check
a live writer faces. The record is retained after
resolution. State unchanged: PROVEN. Receipt p10-003.

---

## ST-07 — Kitchen scope: unknown scope selected the live board

SOURCE FAILURE
The kitchen board kept live and test state under two keys
(`catering_kitchen_state` / `catering_kitchen_state_test`,
docs/database.md:804–806), selected by a scope string. As recorded in
mission §30: an unknown scope selected live — "production represented
as fallback string behavior." (The selecting code left the repo with
the board at its 2026-08-26 extraction; the fallback direction is
mission-recorded, code-level confirmation outstanding — autopsy F-07.)

CAUSE
Scope was a string parsed at the point of use, with the dangerous
value as the fall-through.

TARGET INVARIANT
Scope is a capability-bound explicit enum (mission §30's own target
shape): a mutation's scope is part of its capability grant, and an
unrecognized scope value cannot construct an authorized command at
all — parse failure is Deny, not a default.

ORGANELLE
kernel authorization (capability lookup precedes execution,
mission §24 pipeline).

TEST
`unknown_scope_never_mutates()` — submit commands bearing unknown,
empty, and near-miss scope values against both scopes; all Deny, no
receipt of execution, store unchanged. (This is mission §30's example
test, adopted verbatim.)

RECEIPT
conversion-ledger `secaut-008`; autopsy F-07.

PHASE 1 EVIDENCE (2026-11-24): `unknown_scope_never_mutates()`
passes in its scope-confusion form: scope is typed data inside
the Capability (TenantId, ObjectScope enum, expiry), never a
string parsed at the point of use. A capability scoped to tenant
A / object wo-1 does not permit in tenant B, nor object wo-2,
nor after expiry, nor as ReadOnly; the operator's tenant.create
grant for one tenant does not leak into creating another.
Receipt p1-013.

STATE: PROVEN

---

## ST-08 — Missing usage table → AI helper runs uncapped

SOURCE FAILURE
"If the table is missing the helper warns once and runs uncapped"
(`assistant_usage`, docs/database.md:865–867; repeated at migration
`079`, docs/database.md:1385–1386). A deployment error silently
removed the AI helper's daily/monthly turn caps; the only signal was
a warning log.

CAUSE
The cost cap was enforced by consulting a ledger whose absence was
treated as "no usage yet" — infrastructure failure was converted
into authorization to spend.

TARGET INVARIANT
AI acts only by proposal through the authority pipeline
(mission §24); its budget is a capability constraint checked by the
kernel. If the usage ledger cannot be read, the verdict is Unknown
and Unknown does not mutate — the helper refuses the turn rather
than running uncapped.

ORGANELLE
kernel authorization + ledger (FITS per 005 §§8, 10) — the usage
check reads the same receipted ledger the kernel already trusts.

TEST
`missing_usage_ledger_never_authorizes_ai()` — remove/deny the usage
store; submit AI-proposed commands; all are refused with an Unknown
verdict and no model call is dispatched.

RECEIPT
conversion-ledger `secaut-009`; autopsy F-08.

PHASE 12 EVIDENCE (2026-11-24)
The named test exists and passes
(crates/civic-store/tests/budget.rs), in the strengthened
form this phase's brief required: the verdict for an
unreadable accounting record is `Unknown` (the mission's
§7 type), and the test asserts the store is byte-identical
afterwards — the assistant mutated nothing — while an
unbudgeted human on the same fault-injected store executes
unaffected. The mechanism is a claim, not a check: a
`UsageBudget` is a deployment-provisioned store record
(there is no budget command and no configuration path —
ST-09's rule applied to caps), and pipeline stage 5.5,
after capability and policy and before any state work,
reads the budget, reads the window's `UsageRecord`, and
commits the incremented counter against its expected
revision. The source's failure is unrepresentable in this
shape for the same reason F-03's was: the count a command
is judged against is claimed inside its own authorization,
and the read that could fail has exactly one mapping —
`Err` → Unknown → no mutation. There is no path on which
an unreadable ledger reads as zero: absence of a budget
*record* means "not budget-subject" (a provisioning fact,
visible in the store), while failure to *read* the record
is Unknown for budgeted and unbudgeted alike at the budget
lookup, and for the budgeted at the accounting read.
Companion tests: `budget_cap_claims_exactly_at_limit_and_
window_rolls_over` (exactly the limit claims; the denial
is the typed, receipted `DenyReason::BudgetExhausted`;
the window rolls at its boundary — the first rollover
implementation committed the fresh record with
expected=None over the expired one and the test caught
it; the fix is a revision-checked replacement),
`unbudgeted_principal_is_never_capped`,
`budget_provisioning_refuses_non_caps_and_stale_revisions`
(a zero limit or zero period is refused at provision: a
budget that cannot cap is F-08 wearing a configuration
costume), `budget_survives_append_log_replay`. Semantics
named plainly: a unit buys one command that passed
authorization — a later state-stage denial has still
spent its turn, as the source's turn caps counted turns.
Mesh note: import re-executes through the same pipeline,
so a budget provisioned on a receiving node also gates
imported ops by that principal; a BudgetExhausted denial
at import is an authorization denial (RejectedRemote),
not a state divergence. Workspace at the time of the
run: 114/114 tests green, fmt + clippy clean. Conversion
receipts: `p12-001`; commits `3b8ec90`, `1778c38`,
`7b3e28f`, `1eed5c0`.

STATE: PROVEN

---

## ST-09 — Demo flag grants guest organizer entry

SOURCE FAILURE
A tenant whose `settings` JSONB carries `demo: true` is an "open demo
community — guest organizer entry" (`lib/demo.ts`;
docs/database.md:65–66): an unauthenticated guest receives organizer
entry. Intentional for the seeded demo tenant (nightly reset, mail
and push suppressed), but the only barrier between any production
tenant and unauthenticated organizer mutation is a boolean inside a
settings blob that admin endpoints write.

CAUSE
A privileged authentication bypass was modelled as tenant
*configuration* — the class of thing mission §29 forbids configuring
away: "Configuration decides business policy. It does not decide
whether the security kernel exists."

TARGET INVARIANT
Every mutation requires an `AuthenticatedPrincipal` (mission §5);
there is no configuration value that mints one. A demo deployment
gets its guest access as an explicitly scoped principal with
demo-only capabilities in a demo *tenant*, issued by the identity
adapter — visibly, in the capability registry, never as a settings
side effect.

ORGANELLE
identity (ADAPTER per 005 §3; canonical principal gap noted at
005 §3a) + kernel authorization.

TEST
`no_config_value_mints_a_principal()` — flip every tenant
configuration flag the demo surface uses; unauthenticated mutation
attempts still Deny, and the capability registry contains no
config-issued grant.

RECEIPT
conversion-ledger `secaut-010`; autopsy F-09. (Guest principal's
exact source-side capabilities: UNKNOWN, `lib/demo.ts` not read.)

PHASE 1 EVIDENCE (2026-11-24): `no_config_value_mints_a_principal()`
passes: a tenant created with settings {demo: true,
guest_organizer_entry: true} still denies unauthenticated
mutation with Deny(Unauthenticated), and a grant-store audit
shows only deployment-bootstrap and tenant-bootstrap issuers —
configuration issued nothing. Receipt p1-014.

PHASE 8 EVIDENCE (2026-11-24): at the hosted boundary, a
principal exists only as the resolution of a credential
through an IdentityBinding on record (civic-host's §5
adapter): the credential names the binding, the binding —
never configuration — names the person, and resolution binds
the principal to the binding's home tenant. HostConfig has
no field that could mint a principal: its bindings are
provisioned as store records at startup and its credentials
must name bindings that exist, or startup refuses
(HostError::DanglingCredential). `cross_tenant_forgery_and_
id_substitution_denied_over_http` shows the consequence over
the wire: a resolved principal presented under another
tenant's selector is denied PrincipalBoundElsewhere by the
kernel's stage 2 — being authenticated somewhere confers
nothing anywhere else, and no settings value was involved at
any point. Receipt p8-003. State unchanged: PROVEN (kernel
level, Phase 1) — this block extends the same invariant to
hosted authentication.

STATE: PROVEN
