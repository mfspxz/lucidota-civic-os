# Reporter's Notebook — Civic OS conversion

Short observations, captured while coding (mission §19).
Chronological; never rewritten, only appended to.

## Phase 1 — tenancy/identity core (2026-11-24)

Interesting:
`AuthenticatedPrincipal` — the one type §5 makes canonical —
took ~40 lines to define. Three generations of estate key
machinery (keystore, AdhKey, host grants) all stop one step
short of *person*. The gap was never effort; it was that nobody
had needed the type by name before.

Interesting:
MutationClass was a genuine drop-in. civic-core depends on
organelle-manifest by path and `Capability.mutation_class` *is*
the fabric enum. Zero adaptation code. This is what the
conversion thesis looks like when it works.

Bad result:
Expected organelle-host to absorb the §24 pipeline (005 called
it FITS, stage for stage). It could not absorb Phase 1's core,
because the host's grants are capability *strings*
(`Vec<String>` in the invocation binding) and §6 capabilities
are scoped, expiring, constraint-carrying values. Encoding them
as strings would repeat the stringly-typed move §14 forbids.
Phase 1 implements the pipeline natively in civic-core; host
binding is an open adapter task. Required ~1,400 lines of kernel
the map hoped to reuse. The thesis takes a real hit here —
recorded, not smoothed.

Bad result (smaller):
Same shape, policy side: ref-policy-gate evaluates ordered
gates over named numeric inputs; §7 policy is requirements over
capabilities. TenantPolicy is a small native type; the gate
composition is owed. Two of 005's "thin compositions" were not
thin.

Interesting:
The bootstrap problem is real and the source had it too — it
solved it with a default tenant and admin booleans. Ours:
deployment grants at kernel bind + a founder grant inside the
CreateTenant transaction, both inspectable data. "Who authorised
the first admin?" now has a receipt-shaped answer.

Security:
ST-01 became structural in a way the test then proved for free:
a request denied at tenant resolution cannot even append a
denial receipt, because receipts live on a tenant's chain and
there is no tenant yet. The store-digest assertion (byte-
identical after absent/unknown/ambiguous attempts) passes
because there is no code path that could make it fail.

Interesting:
Suspension fell out of a definition. Effective capabilities =
grants ∪ roles over *active* memberships; a suspended membership
contributes nothing, so "suspension pauses authority" needed no
code of its own. Autopsy row 8's release semantics will still
need explicit work when commitments land (Phase 4), but the
authority half was free.

Interesting:
The append-log store needed no format design. Because every
commit already carries an expected revision, a replay line is
just the committed entity, and the expected revision on replay
is `revision - 1`. The §9 contract designed the log format
before anyone wrote it.

Interesting:
Clippy caught the design, once: `Receipt::compute_id` and the
kernel's receipt appender grew to 9–10 arguments and the gate
refused them. The fix was a type the domain wanted anyway —
`ReceiptDraft` (a receipt before chain position seals it). The
lint improved the model; noted because §38's gates are usually
described as hygiene, and this one was architecture.

Unknown:
Whether the host's grant payload can grow typed capabilities
without a manifest v2 (005's open question). Phase 1 routed
around it. Phase 8/10 will have to answer it.

## Phase 2 — work model completed, receipts hardened (2026-11-24)

Interesting:
§34's receipt chain was written (in the mission) before the
lifecycle it receipts, and it designed Phase 2: the chain has
exactly one verification event, so there is exactly one
verification act — VerifyWorkOrder flips the completing
assignment to Verified in the same transaction. Nobody
debated "should assignments verify separately?" The chain
had already answered.

Interesting:
DependencyKind has two spellings (Blocks / BlockedBy) for one
fact. Normalising at the kernel boundary — storing only
(blocker, blocked), keeping the spelling as provenance — made
"duplicate declared the other way around" a non-case. The
test for it reads almost like a tautology. That is what a
structural fix feels like from inside the test suite.

Security:
Decline inherited suspension's shape for free. Autopsy row 8:
pausing a member releases their commitments. An assignee
declining an offer is the same release one level down — state
transition on the assignment, work order reopens — and it
needed no new machinery, just the same release shape applied
consistently. One release semantics in the system, two uses.

Interesting:
Receipt hardening was an interface, not a mechanism.
verify_chain already recomputed everything; what was missing
was a way to run it against text an auditor found on disk,
and a way to carve one tenant's subsequence out of a shared
chain and prove the carving honest. ~70 lines. The chain was
self-describing from Phase 1; Phase 2 just let other people
check.

Bad result (an honest boundary):
The concurrency proof serialises through a Mutex in the test,
because the kernel is `&mut self` single-writer by design. What
is proven is "two principals, one kernel, one winner, typed
conflict." What is NOT proven is two kernels racing on shared
storage — that is mesh's problem (Phase 10) and the journal
says so rather than letting "concurrency tests pass" imply
more than it does.

Unknown:
Whether the dependency gate belongs on completion only, or
also on acceptance (start-gating). Phase 2 gates completion —
"done" is the claim a blocker falsifies — but a tenant whose
work is expensive to start might disagree. That is a policy
question and the kernel currently has no policy surface for
it. Named, not decided.

Unknown:
Milestone ↔ work-order linkage. §13 puts Milestone on Project
and stops there. Whether a milestone should *gate* on a set of
work orders (derived achievement) or stay a purely declared
marker is undesigned; Phase 2 ships the declared marker only,
because deriving it silently would contradict the "nothing
promotes itself" rule the rest of the core follows.

## Phase 3 — events, schedules, reservations (2026-11-24)

Security:
The F-03 race did not get a lock, a check, or a retry loop.
It got deleted as a shape. `ReserveOccurrence` carries no
expected revision and no observed capacity, and the store
surface has no remaining-capacity read — so the
count-then-insert sequence cannot be written against this
API at all. The source fixed the same bug with an
advisory-locked RPC that only `service_role` may call; here
the fix is that an Attendee with a self-only capability makes
the claim and the claim is atomic. The bug class died and no
authority had to grow to kill it.

Interesting:
Capacity is a counter on the occurrence, not a count of
reservations. Counting would make every claim read the whole
reservation set and then race its own read; the counter makes
the claim a single-entity expected-revision commit. The
reservation rows remain the record of *who*; the counter is
the record of *how many*, and exactly two commands may move
it.

Interesting:
Deterministic expansion wants deterministic ids, and the
core's rule is "never invent an id." The reconciliation:
derive them — `{schedule}#occ-{index}`. An id that is a pure
function of its parent is not invented; it is computed, and
anyone can recompute it. Same input, same world.

Bad result:
My first replay test compared store digests across a kernel
rebind and failed: bootstrap grants are additive at bind, so
the operator grant existed twice after reopening. The store
had replayed perfectly; the comparison was wrong. Phase 1
semantics, Phase 3 lesson — compare the replayed store, not
the rebound kernel.

Process (recorded against myself):
The tests commit was made with `git add -A`, sweeping
earlier lanes' untracked scratch (a whole website checkout)
into `ac31e79`. Corrective commit `65fa504` untracks them;
history keeps the bloat because history here is append-only.
Selective staging is not a style preference; it is the rule
the same mistake keeps teaching.


## Phase 4 — resources, offers, needs, inventory (2026-11-24)

The board is gone, and that is the whole entry's headline.
F-06's kitchen board was one JSON row that every save
overwrote; Phase 4 is where its subject matter lands, and
there is no document to overwrite — needs, offers,
commitments, and observations are separate revisioned
entities, and the "board" a steward would look at is a
derived view over the commitment record. ST-06 was already
PROVEN on membership roles; it is now proven where the
failure actually lived. The evidence block says so, and the
state did not move, because it had already been earned.

Interesting:
The claim counter is `seats_taken` a second time. An offer's
`claimed` is a field on the entity, writable only inside the
accept and cancel transactions, and the accept command
carries no revision and no observed remainder — observation
and act are the same command, again. A pattern proven twice
in two domains (ST-03's seats, this phase's quantities) is
starting to look like the core's one concurrency idea:
counters live on entities, claims are transactions, and
nobody ever reads a number and then acts on it.

Interesting:
A need has no state field, on purpose. "Is this need met?"
is a question about the commitment record, so it is answered
by a pure function over that record at read time —
`committed_quantity`, `fulfilled_quantity` — and never by a
flag a command sets. Phase 2's Milestone rule (the core never
stores a derived fact) held without a fight. The cost is
real and named in the journal: there is no way to *close* a
need, because closure is a stored fact and nobody has yet
said what it means. That is an open design question wearing
no disguise.

Interesting:
The commitment binds the offerer, not the accepter. The
accepter's act creates it, but the obligation is the
offerer's — they are the one who must show up with the
tents. Fulfil and cancel therefore subject-check against the
offer's `offered_by`, and a steward with an any-subject grant
can record someone else's delivery. It reads backwards for
exactly one moment (the command is named Accept, the person
on the record is the other party) and then it is obviously
the only shape that makes fulfilment checkable.

Bad result:
My first double-claim test deadlocked, and it was my bug,
not the kernel's: I spawned the first racer and joined it
before spawning the second, so the first thread waited at
the two-party barrier for a partner who could never be
spawned. The run hung and had to be killed. Phase 3's tests
bind both handles before joining; I wrote one race that way
(`concurrent_editors_cannot_overwrite`, which passed first
try) and one the other way. The fix is one reorder. Recorded
because the failure mode — a test that hangs instead of
failing — is the expensive kind: it looks like the system's
fault until you read your own code.

Process note:
The race loser's refusal in this domain is `InvalidState`
naming the winner's state, not `Conflict`. The lifecycle arms
check state before revision (the Phase 2/3 precedent), and
the pipeline serialises whole commands, so a concurrent
loser always loads the already-moved entity. `Conflict` is
what a stale writer gets against a *live* entity. Both are
typed; neither is a silent overwrite; but a future reader of
the ST-06 evidence should not expect a Conflict receipt from
a terminal-state race. The test asserts the exact shape,
tightened in `542c0a2` after the loose version passed.

## Phase 5 — forms, submissions, private files (2026-11-24)

Security:
F-04 did not get a check, a policy, or a bucket flag. It got
a type with one variant. The source's bug needed a *choice*
— a visibility default a feature migration could pick
wrong — and `FileVisibility` offers no choice to pick:
`Private` is the only value, no command carries one, no
configuration names one. The named test's most important
assertion is not a denial; it is that the serialised
reference contains no URL-shaped field at all. You cannot
leak what the type cannot hold. That is the §19 category at
its purest: the architecture makes the bug unrepresentable,
not unlikely.

Interesting:
Five phases in, the core grew its first read surface.
Phases 1–4 reads were projections over the store, and no
privacy rule rode on them; the moment answers became
private data, "hand the client the store and trust it to
filter" stopped being an architecture. `file_access` and
`submission_answers` are kernel questions with typed
outcomes, and the outcome type keeps four facts apart that
list endpoints usually collapse into one empty response:
granted, denied, not-found, boundary violation. The denial
being *typed* is the feature — a member who cannot see an
application learns that they cannot see it, not that it
isn't there.

Interesting:
A capability means two things at a read and at a mutation,
and both are correct. `Capability::permits` refuses
ReadOnly outright — it guards mutations, where ReadOnly
must never authorise. The submission read predicate over
the same capabilities accepts a ReadOnly review capability
for the read while the pipeline still refuses it the
ReviewSubmission mutation. One capability, two questions;
the mistake would have been forcing one predicate to answer
both.

Interesting:
Review does not mint membership. The source's approval did
— one status flip and you were a member — and autopsy row 5
records it as the flow. The kernel keeps ReviewDecision a
state transition on the submission and leaves the minting
to a second, separately receipted GrantMembership the
client composes. It costs the join flow one extra command
and buys it an honest chain: two acts, two receipts, and
either can be inspected without the other pretending to
have happened.

Bad result:
My first test fixture assumed the file's owner could grant
access by ownership alone, capability-free. The pipeline
denied it at stage 4, correctly: §24 has no ownership
bypass, and ownership's proper place is the subject scope
that confines the grant capability to your own files. The
fixture learned what the architecture believes — authority
is capabilities all the way down, and "mine" is a scope,
not a skeleton key. Recorded because I wrote the wrong
mental model into a fixture before the kernel corrected it,
which is the experiment working on its author.

Interesting:
FormRevision ids are derived — `{form}#rev-{n}` — the
occurrence-id rule from Phase 3, a second time. And a need
from Phase 4 stayed unbuilt here on purpose: nothing in
this phase deletes a file reference, because deletion is
the irreversible act and no tenant has yet forced its
semantics. The core's silences are starting to be as
deliberate as its commands.

## Phase 6 — messaging, preferences, outbox (2026-11-24)

Security:
The suppression decision had to be *data*, not a verdict
on the queue command. My first instinct was to make
QueueNotification return Unknown when the preference read
failed — no mutation, nothing sent, done. But that repeats
the source's move in mirror image: a failure deciding
silently, just in the safer direction, and leaving no
trace of what was refused or why. Born-suppressed entries
fix the epistemics, not just the direction: the refusal is
an inspectable, receipted fact with the Unknown recorded
on it. Fail-closed is necessary; fail-closed *and
auditable* is the actual invariant.

Security:
ST-05's real shape is wider than "the read errored." The
corrupt-record test is the one that matters: an adapter
whose preference read returns *someone else's row, claiming
opt-in*. A scan-based adapter can't produce that; a SQL
adapter with a bad WHERE clause can, and the source's own
tenant fallback was the same failure one level up (another
community's data, served as yours). The coherence check
inside delivery_decision — the returned row must name the
person, channel, category, and tenant the question asked
about — is four comparisons, and it is the whole defence.
Consent isn't a value you read; it's a value you read
*about the right person*.

Interesting:
Essential versus optional turned out to be a question
about what *absence* means, not about importance. Absence
of a preference row suppresses optional mail and permits
essential mail — but a recorded opt-out suppresses both.
Consent on record outranks defaults in both directions;
only the unrecorded case is class-dependent. That felt
wrong for a day (surely essential should beat an opt-out?)
until it didn't: an opt-out is a person saying no, and a
system that overrides a recorded no because the message is
important has reinvented the source's bug with better
intentions.

Interesting:
`message.moderate` is the first action in KNOWN_ACTIONS
that no command requires. It exists purely so the read
question has an authority to check and a role has
something to carry. Phase 5 bent a command action
(submission.review) into read service; Phase 6 needed one
with no mutation behind it at all. The action table is
becoming a table of *authorities*, most of which back
commands and some of which back questions — worth watching
whether that split wants naming in the kernel contract.

Bad result:
Two of Phase 5's fixture lessons recurred in my own
fixture within the hour: a role-name collision (my
"Member" vs the neutral fixture's worker "Member" — the
kernel refused the duplicate role at tenant creation,
correctly) and the replay-digest comparison against a
rebound kernel (bootstrap grants are additive at bind;
Phase 3 wrote this down and I still walked into it). Both
fixes were one-liners because the earlier phases had
written the lessons down. That is the notebook working as
intended — and the recurrence is recorded because a lesson
that has to be relearned is data about the lesson's
placement, not just its author.

Bad result:
The fmt-pass commit (85d051c) was staged with a broad add
over crates/ and swept the untracked tests file into a
commit whose message says "fmt pass." Content verified
exclusively Phase 6 (five files, all mine this phase), so
nothing foreign shipped — but the message underdescribes
the commit, and the correction lives in the phase journal
rather than in a rewritten history. Phase 3 disclosed the
same species of error the same way; the pattern to fix is
mine, and it is now written down twice.

---

## Phase 7 — content documents, publication pointer (2026-11-24)

Interesting:
The whole CMS turned out to be one Option<u64> and one
three-value enum. The source had no publish pointer, so
"current" and "published" were the same row and every save
was a publish — an editor halfway through a rewrite was
live. Separating the two cost a pointer moved only by
command; everything else (drafts private, rollback as
republish, withdrawal keeping its history) fell out of
that one separation.

Interesting:
The placement of the revision check is the proof. In
ReviseDocument the expected-revision check runs BEFORE the
new ContentRevision is minted, so a racing loser leaves no
orphan revision in the store — the race test can assert
"exactly two revisions exist", not just "exactly one
command won". DefineForm had the same order in Phase 5;
the pattern generalises: validate against committed state
before creating anything, and failed attempts leave the
store byte-identical, not merely unsuccessful.

Security:
F-06 died twice, in two costumes, by the same move. The
kitchen board was a JSON document holding quantities —
Phase 4 replaced it with revisioned entities. The
page_content store was a JSON document holding text —
Phase 7 replaced it with revisioned entities. Same bug,
same structural answer, two phases apart: whenever the
source modelled shared state as a value to overwrite, the
conversion modelled it as entities mutated by commands,
and last-write-wins had nowhere left to live.

Bad result:
My first edit to `command_carried_subject` anchored on
the middle of the match and closed it early, leaving the
function's tail outside the function. `cargo check` caught
it before any commit and the fix was one edit — but it is
the third phase running where the recorded defect is an
edit whose author (me) misjudged the surrounding shape.
The earlier two were fixture collisions; this one was
structural. The common thread is worth naming: the
failures are all in *joins* — places where new code meets
existing shape — never in the new code standing alone.

## Phase 8 — hosted multi-tenant deployment (2026-11-24)

Interesting:
IdentityBinding sat in the store for seven phases with no
producer and no consumer. Phase 1 wrote the type and the
tenant-fenced store trait against §5's shape, no command
ever created a binding, nothing ever resolved one — and
when the hosted adapter finally arrived, it fit both
without a single core change. The seam held for eight
phases. That is the strongest organelle-leverage evidence
so far, and it was free: the deployment boundary cost 740
new lines and zero core lines.

Interesting:
008's dry observation — stage-1 denials cannot be
receipted, there is no chain for them to join — becomes
visible at the boundary. A missing-tenant HTTP request
dies before a Request exists, so the host renders the
kernel's verdict TYPE for a command that was never born.
The type is the contract; which side of the socket renders
it depends on where the request died.

Security:
F-01's fix was not to abandon host-based tenant selection.
The source's bug was never the table — it was the fallback
row under it. An unmapped host here is an absent selector,
and absent selectors deny. Same shape, one row removed,
opposite failure direction. Worth remembering when a
"never do X" reading tempts: the invariant is "absence
never resolves", not "host routing is bad".

Security:
Configuration fail-closed turned out to have two textures
with the same shape. Kernel::bind refuses a store that
cannot fence (a capability advertisement it cannot back).
Host::start refuses a config that cannot authenticate (a
credential it cannot resolve). Neither check lives inside
a handler; both are refusals to exist in the wider mode.
§23's "never convert infrastructure failure into
authorization" enforced at two different boundaries by the
same move: don't start.

Bad result:
The host serialises every request through one
Mutex<Kernel>. It is the Phases 2–7 single-kernel boundary
wearing a network cable, and throughput is UNKNOWN —
unmeasured, unclaimed. The slice-over-HTTP proof shows the
boundary is faithful; it says nothing about whether it is
fast. Phase 10 owns the multi-kernel question, and this
phase's journal names it rather than letting the socket
imply otherwise.

## Phase 9 — local deployment, sync posture, crash honesty (2026-11-24)

Interesting:
The local deployment was already built — twice. 008 wrote
in Phase 1 that the append-log adapter "is the local/
offline shape," and Phase 8 built the host generic over
the repository and named the one untested pairing. Phase
9's persistence work was assembly and proof: the slice
replayed digest-identical on the first full run. The
genuinely new code in a "deployment" phase is a vocabulary
(sync posture) and an error type (CorruptLog). That is the
conversion thesis at its strongest so far: the deployment
forms are falling out of the core instead of being built
per form.

Security:
§12's honesty rule — "do not lie by calling local-only
state globally confirmed" — turned out to be a type-level
fact waiting to be written down. There is no command
variant that targets Synced, and the transition table has
no LocalOnly -> Synced edge at all. A local admin with
every capability the tenant can mint still cannot declare
an entity replicated: the lie is not forbidden by a check,
it is unrepresentable in the command set. Same species as
Phase 5's one-variant FileVisibility, one level up — a
whole state unreachable by construction.

Security:
Crash honesty had a quiet half I almost missed: the
append handle is opened only AFTER replay completes, so a
failed open cannot have written anything — "the failed
open leaves the file byte-for-byte untouched" is not a
discipline the code follows, it is a consequence of the
open order. The test asserts the bytes anyway; invariants
you get by construction still deserve witnesses.

Interesting:
Posture is a record about the entity, not a field on it,
and the reason is revision semantics: a work order's
revision means its work state, so queueing it for sync
must not bump it — otherwise every sync bookkeeping act
would falsify the expected revisions other commands are
racing on. One entity, two revision counters, two
meanings, kept apart. Phase 4's "the core never stores a
derived fact" has a sibling now: the core never lets
bookkeeping impersonate a domain mutation.

Interesting:
The digest trap (bootstrap grants are additive at bind, so
compare the replayed store, not the rebound kernel) was
avoided by design this time — because Phases 3 and 6 wrote
it down after walking into it. Third occurrence of the
pattern, first time as a non-event. The notebook's
compounding interest, visible in a single avoided bug.

Bad result:
The posture question's authority rule is wider than the
Phase 5–7 read questions': any tenant-bound principal may
read any entity's posture. The defence is honest —
posture is four states of operational metadata, no
content — but it is a deliberate widening relative to the
established pattern, and it is recorded here and in the
code rather than passed over. Phase 10 may tighten it
when posture starts crossing the wire.

Unknown:
§27's `civic init` / `civic invite` CLI is not built. The
local deployment is a binary, a config file, and a log
path — installable by an operator, not yet by a pal. The
machinery it would project (§25) all exists; the surface
doesn't, and the journal says so instead of letting
"Deployment C stood up" imply a friend could install it.

## Phase 10 — mesh replication (2026-11-24)

Interesting:
The signed operation's format was already designed, the
same way §34's chain designed Phase 2's lifecycle. An op
is "the receipted command outcome" — and a receipt already
carries actor, action, entity, revision and a chain
position, so the envelope needed exactly three additions:
the command verbatim, the principal in full, and the
signature. §12's record list ("operation, local receipt,
causal parent, sync state") is the op log's schema,
written in the mission a phase before the code. Twice now
the mission's artefacts have specified a later phase more
precisely than the later phase's own planning did.

Interesting:
§12's six names waited two phases for their referents.
LocalOnly/PendingReplication/Replicated/Conflict became
Phase 9's four postures; RejectedRemote and Superseded —
which Phase 9 refused to make entity states, because they
are verdicts about *operations* — both earned their
definitions here, in one design: RejectedRemote is the
registry's verdict, Superseded is what a Local-wins
resolution records on the losing op. The vocabulary was
load-bearing: having the words already separated (posture
vs verdict) is why the import outcome type fell out in
one pass.

Security:
There is no mesh authorization code. That sentence is the
phase's security story. Import's powers are exactly
three: run `execute()`, write a registry record, write a
conflict record. Every §37 hostile question about the
mesh — bypasses kernel, unsigned events apply, admin
bypasses capabilities — fails for the same reason: the
door they imagine does not exist. The receiver's kernel
denying a validly signed op is not an edge case in this
design; it is the ordinary path, exercised by a test
where the role grant simply hadn't arrived yet.

Security:
The capacity answer is a refusal to lie at a larger
scale. Phase 3 made the last seat un-oversellable inside
one kernel; the mesh does not counterfeit that guarantee
across a partition. Both claims are honourable, both are
receipted, and on heal the second becomes a conflict — a
piece of evidence a human decides — instead of an
oversell (both honoured) or a silent drop (one quietly
dishonoured). §12's honesty rule, third application:
LocalOnly couldn't be called Synced (Phase 9), a torn log
couldn't be called intact (Phase 9), and two claims can't
be called one seat (Phase 10).

Bad result:
Terminal verdicts burn out-of-order ops. The registry is
never revised — that is what makes replays honest — so a
reservation delivered before its role grant is
RejectedRemote *forever*, even after the grant lands and
the op would pass. The test asserts this rather than
hiding it, and the journal names it, but it is a real
cost: the design chose verdict-finality over delivery
liveness, and a deployment that cannot promise in-order
delivery will feel it. A re-verdict model (superseding a
rejection with a later, receipted re-decision) is the
obvious candidate and is deliberately unbuilt — it would
need its own honesty analysis, because "the registry
answers replays" stops being a simple sentence.

Interesting:
Posture turned out to have *births*. Phase 9's table
governs transitions, and Synced/Conflicted were written
as states only peer validation could produce — which, for
an entity a node first learns about *from* a peer, means
the record is created already standing in one. The table
survived contact with the mesh unchanged; what needed
writing down was that creation is not a transition. The
one posture imports refuse to touch is a withdrawn
LocalOnly: the operator's "not this entity" outranks a
peer's traffic, while the conflict record — preservation
being unconditional — is still written.

Bad result (small):
`RevokeFileAccess` carries a wart into the conflict
machinery: its disputed-entity id is the *grant* id filed
under the FileReference kind (grants have no posture of
their own — Phase 9's exclusion). The record is
inspectable and nothing is keyed by it, but a reader of a
revocation conflict must know the id names a grant, not a
file. Recorded in mesh.rs at the mapping; fixing it
properly means giving FileAccessGrant a kind of its own,
which Phase 9 excluded on purpose. Left as found, named.

## Phase 11 — projections, World Packs, Radio as a view (2026-11-24)

Interesting:
The projection layer was already built — by accident, in
pieces, by phases solving their own problems. The receipt
export is an existence index. The published question is
exactly the reader's door a public view needs. Phase 10's
conflict trait literally documents itself as "a read for
projections and tests." Phase 11 added a crate of client
code and zero core lines, and the zero is the finding:
the read side of a system is designed by what the write
side refuses to do. Every fence the kernel built for
mutations turned out to be a fence a projection inherits
for free.

Interesting:
Clippy improved the architecture. My first view.rs
imported ten store traits by name; clippy called them
unused, because the `Repository` supertrait surface
already carries the methods. The correction is a design
fact worth more than the lint: the projection crate names
NO store trait. Its whole vocabulary for touching state
is `&Kernel` plus the kernel's own questions. A crate
that cannot name the store's traits cannot grow a
store-shaped side door later without someone noticing
the import appear.

Security:
The conflicted view is §12's honesty rule at the
presentation layer. It would have been easy — natural,
even — for the community view to render the tenant's
people, projects and published pages and quietly omit a
divergence that lives in a different module. Instead the
conflict is a section of the document, with the
entity's posture read back through the kernel's question
so it says `Conflicted` in the kernel's own words. A
projection that shows only the untroubled parts is
calling conflicted state clean, which is the LocalOnly/
Synced lie wearing a UI.

Bad result:
The view has no skin. §31-A imagines a living diorama;
what this phase delivers is a JSON document with a
digest. That is the honest boundary — a projection is
the contract a skin consumes, and building the diorama
inside the conversion would have mixed presentation
fashion into the evidence — but the notebook records it
plainly: nobody can *look* at Cute City yet. They can
verify it, which is a different pleasure.

Interesting (small):
Radio's "now" turned out to need no clock and no feed
table: the chain position of the latest
DocumentPublished receipt IS the editorial present. The
source kept a whole table to know what was on; the
receipt chain had been keeping that fact since Phase 1,
as a side effect of refusing to mutate without one.

## Phase 12 — hostile review, benchmarks, the verdict (2026-11-24)

Security:
ST-08 fell to the same move as ST-03, eleven phases
later: don't check the number, claim it. The budget
stage reads the accounting record and commits the
incremented counter inside the pipeline, so "the ledger
couldn't be read" has exactly one mapping — Unknown —
and "no budget was provisioned" is a different fact
with a different shape (an absent record, not a failed
read). The source collapsed those two facts into one
permissive value. Most of this conversion's security
story is that collapse, refused in different costumes:
tenant (Phase 1), consent (Phase 6), visibility
(Phase 5), and now cost.

Bad result (the review's one confirmed break):
verify_chain cannot see a tail-truncated export. It
checks consistency from GENESIS, and a shortened chain
is consistent. I went in expecting reorder/removal/
tamper to be the interesting attacks; they all failed,
boringly, and the boring one — just cut the end off —
walked through. It is a medium finding, not a high one:
nothing in-system is forged, and the kernel's own chain
is the independent source. But an auditor holding only
an export can be shown a history with the recent past
missing, and the verifier will call it whole. Recorded
as HR-2a, top open item, witnessed by a test asserting
the behaviour I wish weren't true.

Interesting:
The report generator's first act was to refuse two of
its own phase's claims. ST-08 and HR-2a sat in
BLOG_FACTS as PROVEN with receipt anchors that did not
exist yet; the tool reported them UNRESOLVED until the
receipts landed, then resolved 14/14. §35's separation
— journal interprets, machine measures — earned its
keep in the last hour of the experiment it was written
for.

Bad result:
BLOG_FACTS.jsonl did not exist until this phase. §20
required it from the start; eleven phases of lanes
(including several of mine) wrote journals, notebooks
and ledgers and never created the claim register. It
exists now, built from the record — but the honest
sentence is that the experiment ran most of its length
without one of its required instruments, and only the
phase that had to consume it noticed.

Interesting:
The benchmark inversion. The append-log store, doing
strictly more work per command, outran the memory store
— because append_receipt clones the receipt vector, so
cost grows with chain length and the shorter run wins.
A benchmark that contradicts its own intuition is the
useful kind: it found the one quadratic in the system
without anyone profiling for it.

## §38 — definition of done, item by item (final entry)

One core: PROVEN. One kernel (crates/civic-core/src/
kernel.rs) executes every mutation in every deployment
form; Phases 8–11 added transports and projections with,
in Phase 11's case, zero core lines (commit ebf7186,
receipt p11-001).

One command model: PROVEN. Typed Command enum, §14;
every phase extended the same enum through the same
pipeline; no deployment has a private command path
(proving_slice + hosted + local + mesh suites).

One authorization pipeline: PROVEN, with the Phase 1
scar recorded — the pipeline is native (~1,400 lines),
not organelle-host's, because host grants are strings
and §6 capabilities are values (notebook Phase 1;
BLOG_FACTS DISPROVEN entry). One pipeline, yes; the
borrowed one, no.

One receipt model: PROVEN. Hash-chained receipts from
Phase 1; standalone + per-tenant verification from
Phase 2; the chain designed Phase 2's lifecycle and
Phase 10's envelope. One caveat, HR-2a: an export
verifies standalone only against internal consistency
— tail truncation is invisible without an independent
head. The model is one; its standalone-export strength
is less than this notebook implied in Phase 2.

One tenant model: PROVEN. Tenant context is typed and
required from Phase 1; HR-1's five forgery variants all
failed in Phase 12.

One content model: PROVEN. ContentDocument +
ContentRevision + publication pointer (Phase 7),
consumed unchanged by hosted, local, mesh and the
Cute City projection.

Supports Cute City web: PROVEN at the level the phases
claimed — the slice over HTTP under the Cute City
tenant configuration (Phase 8) and the Cute City
projection + World Pack (Phase 11). NOT PROVEN beyond
that level: there is no rendered diorama skin; nobody
can *look* at Cute City yet (Phase 11's own bad result
stands).

Supports a neutral hosted tenant: PROVEN (Phase 8:
two tenants over one socket, identical chains,
cross-tenant forgery denied over HTTP).

Supports local pals: PROVEN as deployment machinery
(Phase 9: append-log local host, restart survival,
torn-log refusal; Phase 12's budget replay rides the
same log). NOT PROVEN as a product surface: `civic
init` / `civic invite` (§27) is not built — a pal
cannot yet install this; an operator can.

Supports mesh pals: PROVEN (Phase 10: replication,
idempotent replay, partition conflicts preserved and
resolvable, capacity over-claim surfacing as conflict;
Phase 12 HR-3: cross-tenant replay rejected). One
named cost stands: terminal verdicts burn out-of-order
ops (Phase 10; BLOG_FACTS DISPROVEN entry).

Without divergent domain logic: PROVEN. The four
deployments differ in configuration, transport and
provisioning only; the journals record zero
tenant-specific backend patches, and Phase 11 is the
extreme case (a new client crate, zero core changes).

cargo fmt --check: PROVEN (clean on the final tree).
cargo clippy --workspace --all-targets -- -D warnings:
PROVEN (clean on the final tree).
cargo test --workspace: PROVEN — 114/114 on the final
tree, run by this lane (98 at Phase 10's close, 103 at
Phase 11's, +11 in this phase).

Concurrency tests pass: PROVEN — at the boundary each
phase stated: single-kernel races exact (Phases 2, 3,
4, 7), multi-kernel divergence surfacing as preserved
conflict rather than oversell or overwrite (Phase 10).
No stronger claim is made.

Isolation tests pass: PROVEN (Phase 1 hostile suite,
Phase 8 hosted negative tests, Phase 12 HR-1/HR-3).

Offline tests pass: PROVEN (Phase 9 local suite +
append-log crash suite).

Mesh conflict tests pass: PROVEN (Phase 10).

Private storage tests pass: PROVEN (Phase 5, ST-04).

Capability tests pass: PROVEN (every phase's pipeline
tests; Phase 12 HR-4 for the composed-escalation form).

Hostile review passes: NOT PROVEN in the mission's
strict form. §37 asks that confirmed high-severity
findings be fixed before completion; this review
confirmed no high-severity finding — and one
medium-severity finding, HR-2a, left open by decision
and recorded as the top open item. The strict verdict
is therefore NOT PROVEN, and the reason is one named
finding, not a general gap.

Conversion ledger verifies: PROVEN. 170 receipts
(through p12-006), every line parses, consumed end to
end by the §35 generator on the final tree.

Article facts resolve to evidence: PROVEN. 14/14
PROVEN claims in BLOG_FACTS resolve every anchor
(receipt / commit / test / file) under the generator's
mechanical check; 5 UNKNOWN and 2 DISPROVEN claims are
carried verbatim in its output.

All UNKNOWN claims remain labeled UNKNOWN: PROVEN.
The conversion ratio is UNKNOWN (source LOC never
measurable). Hosted concurrent-load throughput is
UNKNOWN. The source's cron authentication is UNKNOWN.
The mesh re-verdict design is UNKNOWN. 10,000-tenant
scale is UNKNOWN. None of these is smoothed anywhere
in the journals, the facts file, or this verdict.

The milestone verdict, in one sentence: the conversion
is DONE as a conversion — one system, four deployment
forms, ten of ten source fault classes eliminated with
named tests — and it is NOT DONE as a product: no CLI
a pal can install, no skin a person can look at, one
verifier weakness open, and the headline efficiency
ratio unmeasurable because the source went dark before
anyone counted it. Both halves are the result.

## Postscript (2026-11-24) — HR-2a discharged

The §38 entry above left the hostile-review item NOT
PROVEN in strict form for one named reason: HR-2a, the
tail-truncation weakness, open by decision. The
follow-up lane has since built the expected-head
verifier the finding specified (journal `hr2a-fix.md`,
commit `d796c6a`, receipts `fix-001`/`fix-002`): against
an independently supplied head, a shortened export now
fails, and the witness asserts it. The condition the
verdict named no longer holds. Everything else in the
§38 entry stands as written — the pal CLI and the Cute
City skin remain unbuilt product surface, and the
conversion ratio remains UNKNOWN.

## Follow-up — organelle-host typed-capability binding (2026-11-24)

Interesting:
The Phase 1 bad result was half stale. "Grants are capability
strings" is true of one field and false of the payload: the
host's grant is an HMAC-signed record carrying identity, expiry,
audience and single-use — the typed carrier I wished for in
Phase 1 already existed, one crate over, and nobody had read
authority.rs end to end since. What was missing was never a
manifest v2. It was a layer that evaluates the value-shaped
parts of a §6 capability (scope, subject, tenant, expiry) with
the kernel's own predicate and mints only the residual. Names
are identifiers; values are evaluated, never encoded. That
sentence is the whole adapter (crates/civic-organelle,
11 tests).

Interesting:
The confinement was also already there. Single-use +
audience-scoped grants (issue_single_use_scoped_grant) are
exactly the shape a per-invocation residual wants: the civic
side decides, the host's fences keep the decision from leaking
sideways — replay denied, cross-codon presentation denied,
both receipted on the host's own chain. The adapter's original
code is mostly the decision; the enforcement is borrowed, and
borrowed enforcement with receipts is the conversion thesis
working as advertised, one phase too late for Phase 1's
estimate but in time for the record.

Bad result (the honest remainder):
The composition point is not wired. effective_capabilities is
private to the kernel, so the binding takes the effective set
as an input — callers who already hold it (role definitions,
bootstrap grants) can bind today; civic-host cannot yet gather
it per request. That is a one-accessor integration errand, and
it is recorded as the gap rather than widened from this lane
while two sibling lanes have uncommitted edits in kernel.rs.

Process note:
The workspace gates are not green end-to-end on this tree —
fmt, one clippy lint and one test all fail inside the sibling
CLI lane's in-flight files (civic-tools), which this lane did
not touch. The five packages this follow-up owns or neighbours
run 125/125. Recorded because "gates green" claimed against a
shared tree has to say whose red is showing.

## Follow-up — the `civic` CLI: init / invite / serve (2026-11-24)

Phase 9's named remainder, discharged. The §38 verdict's
product-level NOT PROVEN for the pal-installable CLI is now
PROVEN at the level the tests reach: `civic init` writes a
deployment directory and creates its tenant through the one
pipeline (bootstrap operator, kernel-minted founder grant,
receipted); `civic invite` receipts a CreatePerson and
provisions exactly one binding; `civic serve` runs it. An
init-produced deployment serves the full §33 slice — the
16-event chain verifies in order. Journal:
followup-cli.md; receipts f2-001…f2-003; commit ef3bf2c.

Interesting:
The CLI needed zero new mechanism — and one composition
lesson. The §33 slice's worker and verifier authenticate
with credentials, and in the CLI's world credentials arrive
WITH invitations, not with person records. The first test
draft assumed the Phase 8 fixture's shape (everyone
pre-provisioned); the surface's own flow — invite Bob,
invite Carol, then play the slice on the tokens the invites
printed — is both the fix and the more honest proof: the
pal flow is the fixture now.

Process note (answering the organelle lane's, above):
their red was this lane's in-flight files, as they said.
On the final tree the workspace gates run green end-to-end
by this lane: fmt clean, clippy -D warnings clean, cargo
test --workspace 129/129.

## Follow-up — hosted concurrent load (2026-11-24)

Phase 12's open item 6, discharged by measurement. The
host's throughput under concurrency was the conversion's
last UNKNOWN of its kind; it is now a number with a
shape. Through the shipped path — real `civic serve`
processes, deployments provisioned by the real CLI, raw
HTTP clients — throughput plateaus at ~143 req/s
(≈100 executed mutations/s) at 4 clients on this box,
and 16 clients buy nothing but latency. In 12,559
requests there were zero errors: the single-kernel host
degrades by queueing, never by failing. The control
proves the address of the bottleneck: `/health`, which
never touches the kernel lock, answers in ~2–3 ms at
every level, while everything behind the lock queues.
And the chain accounting closes exactly at all ten
(level, run) pairs — executed + denied + setup = the
exported chain — so the evidence discipline holds under
load, not just in the slice. Journal:
followup-hosted-load.md; receipts f8-001…f8-003;
commit 9535db1.

Interesting:
The most expensive request in the building is the
receipt export — the audit surface itself. It holds the
kernel lock while serialising the whole tenant chain,
so at ~1,000 receipts each export is ~180 KB and stalls
every mutation behind it. The system's most honest
feature is also its longest lock tenant; a future lane
that wants hosted throughput will start there, and the
denial path (which resolves principals under the same
lock) is second in line. Both are priced in the journal,
neither is fixed there — this lane was briefed to
measure, and a measurement that quietly becomes a
redesign stops being evidence.

## Follow-up — `civic mesh pair`: the §27 mesh surface (2026-11-24)

The CLI journal's named remainder, discharged. §27's
`civic mesh pair ...` now stands as a verb group on the
shipped CLI: `mesh enable` provisions a deployment's node
identity (an Ed25519 seed kept as deployment secret,
mode 0600); `mesh offer` issues a pairing artifact — a
self-certifying signed declaration of node, tenant,
public key and address, carried between deployments as a
file; `mesh pair` verifies it and records the
PeerDeclaration through `Kernel::bind_mesh`, proven on
record from the log alone; `mesh export` / `mesh import`
exchange Phase 10's signed operations with validation by
re-execution, the CLI adding no validation of its own.
Two real `civic init` deployments pair both ways and
exchange an operation each way in the end-to-end test —
an invitation one direction, a place the other — each
import Applied and receipted with its `mesh_origin`.
Journal: followup-mesh-pair.md; receipts f9-001…f9-003;
commit 459d3ec.

Interesting:
Pairing has no receipt, and that is the codebase being
consistent, not the lane being lazy. Trust decisions
about a deployment — bootstrap grants, identity
bindings, peer declarations — are deployment records
recorded at bind; the receipt chain is the tenant's
domain history, and no deployment act is written into
it. What a pairing gets instead is the invite idiom:
provision through the one sanctioned path, then prove
it from the log alone. And the verb that does not exist
says as much as the six that do: there is no
`mesh unpair`, because `PeerStore` is record-only — the
mesh has no peer-removal concept, so the surface names
the absence rather than inventing store semantics the
kernel never had.

## Follow-up — the rendered Cute City skin (2026-11-24)

§38's last product-level NOT PROVEN is discharged at the
level a fixture proves: "there is no rendered diorama
skin; nobody can *look* at Cute City yet" — now there is
a skin, and the §33 slice's end state can be looked at.
New crate civic-skin: one function from the two
projection snapshots (CommunityView + RadioStream) to a
static, self-contained HTML page — people, organizations
under the pack's own nouns, projects, the board, places,
events at readable times, published bodies, the radio
stream, and a conflicts section that stands even when
empty. Journal: followup-skin.md; receipts
fu11-001…fu11-003; commit bb040aa.

Interesting:
The skin's no-authority shape is stricter than the
projection's, and it fell out of the types rather than
being imposed: a projection holds an immutable borrow of
the kernel, but a renderer needs even less — the two
snapshot values, by reference. So the crate's only
dependency is civic-project, it never names a kernel, a
store or a read handle, and the names it resolves (an
event's place, a work order's project, a document's
author) are resolved inside the snapshot, because the
snapshot is all it is allowed to know. The fence is a
test, not a hope: the manifest's dependency section must
parse to exactly one crate, and the source scan forbids
the tokens that would name a way back.

Bad result (the honest remainder):
It is a page nobody serves. civic-host has no route for
it, and adding one is an authentication question — whose
read is the page rendered from? — that this lane
deliberately did not answer inside a rendering proof.
The diorama exists; the showroom door is a hosting
decision, still open.

Process note:
The shared tree currently carries three sibling lanes'
uncommitted work, one of which (relationships) had
civic-core not compiling at a neighbour's gate run. This
lane's gates ran on a clean export of HEAD (141/141),
and its commits went through a temporary index holding
exactly its own paths — the Cargo.lock hunk is the single
civic-skin package block, applied alone. The BLOG_FACTS
claim line is appended in the working tree and
uncommitted, because that file holds siblings' appends
too; follow-up 9's correction commit is the record of
what sweeping it would cost.

## Follow-up — cross-tenant relationships: the §28 exception (2026-11-24)

The Phase 12 open item "cross-tenant relationships —
undesigned" is designed and built. The shape the rule's own
text forced: a relationship is a *pair of matching
declarations*, one per tenant, each an ordinary command
through that tenant's own pipeline under its own
capabilities, receipted on its own chain. Status is never
stored — it is derived from both sides' live declarations at
every read — which is what makes revocation unilateral and
immediate: there is no cached "established" flag for a
revocation to miss. And a matched pair confers no capability
at all. It enables exactly one surface, the kernel's
`peer_address` question: the peer's display name, and the
contact the peer named in its own declaration when both
sides declared the directory scope. Matched scope is the
intersection — each side controls its own half of the
disclosure. Journal: followup-relationships.md; receipts
fu6-001…fu6-003.

Interesting:
The anti-enumeration discipline shaped two decisions that a
first draft got the other way. Declaring toward a tenant
that does not exist *executes* — checking existence would
make the command a tenant-existence oracle, so an unmatched
declaration is simply inert data in the declarer's own
records. And `peer_address` checks the caller's capability
*before* reading any relationship state, the one deliberate
deviation from the load-first shape of the Phase 5–7
questions: here the "entity" is another tenant's posture,
and a capability-less principal is owed no answer shaped by
its truth. Unrelated and nonexistent peers deny identically.

Process note:
The shared-index race took its cut again: follow-up 9's
journals commit b1ca199 carried this lane's staged
command/store/relationships code (byte-identical; follow-up
9 disclosed it themselves in 0ca9cda / f9-004 before this
lane even finalised). The remaining hunks stood in the
index with the re-verdict lane's staging. Attribution is
recorded in the journal; no history was rewritten by
anyone. Gates on the assembled tree, run by this lane:
fmt clean, clippy -D warnings clean, cargo test
--workspace 167/167.


## Follow-up — tenant lifecycle: the freeze, and the deletion that isn't (2026-11-24)

The last open item on the Phase 12 list was the first one
008-tenancy ever named: a tenant could be created and never
retired. The design pass found the two candidate retirements
are not symmetric. Deletion has nowhere honest to stand — a
tenant's receipts are its history's only evidence, the
completeness machinery (tenant exports, HR-2a's expected
head) presupposes they exist, and the tombstone a deletion
would owe has no surviving chain to stand in: chains here
are per-tenant, and writing the tombstone into another
tenant's chain leaks existence across the boundary §3
guards. So the kernel's answer is archival, and the archive
receipt is the tombstone — in the tenant's own chain,
naming the actor, sealing what follows.

The seal is the design's centre. Archival is an ordinary
revision-checked command (`ArchiveTenant`, the
`tenant.archive` capability, receipted) — but the denial an
archived tenant gives every later mutation is deliberately
*unreceipted*, the one unreceipted denial besides stage 1's.
A receipted denial would append, and every refused attempt
would move the head the archive receipt just fixed; an
auditor holding the archive-moment head could never verify
the export again. Unreceipted, the invariant is exact: from
the archive receipt until an unarchival, the tenant's
export and head do not move, whatever is attempted. Reads
and exports were never gated — archival freezes mutation,
not evidence. Journal: followup-tenant-lifecycle.md;
receipts f5-001…f5-003.

Interesting:
The completeness question splits by shape, and my first
two-tenant test tripped on it: `verify_chain_against_head`
is for exports that *are* a whole chain. A tenant export in
a multi-tenant store is a subsequence — global seqs, prev
links into the shared chain — and its completeness
expectation is the `ChainHead` count/head pair itself, with
`verify_tenant_export` supplying consistency against the
full chain. The pair together is the subsequence form of
HR-2a's fix.

Process note:
The shared-index race took its cut from this lane too, in
the mirror direction: I staged my hunks index-exactly, then
committed with a pathspec — which records *worktree*
content — so d005158 also carried follow-up 6's kernel.rs
remainder and follow-up 7's mesh/receipt/lib re-verdict
hunks (byte-identical, gates-passed; attribution corrected
in the journal and f5-001, per the f9-004 precedent; no
history rewritten). The lesson is now twice-proven in this
repo: in a shared tree, both the index and the worktree are
loaded weapons, and a lane's commit verb has to match where
its changes actually live.

Interesting:
Follow-up 14's fork — build a hosted mesh transport or
verdict against it — was settled by reading, not taste:
§11 prescribes a mechanism and no carrier, §25 makes
transports projections, and follow-up 9's "people carry
files" turned out to be a lane describing its own scope,
not a design ruling. The sentence that decided it was
Phase 10's own: "§25 makes clients projections, and a
mesh transport is one; it is unbuilt." Unbuilt is a
state, not a prohibition. `civic serve` now binds the
node identity when mesh.json exists and projects
export_ops/import_op over the host's authenticated
surface — verdict strings copied from the CLI verbatim,
so the two projections of one kernel verb cannot drift
apart in meaning. Journal: followup-serve-mesh.md;
receipts f14-001…f14-003.

Interesting:
The mesh surface inherited follow-up 12's lock lesson
without being asked twice: export snapshots the signed
operations under the kernel lock and serialises outside
it, because a new surface should arrive already knowing
what the load measurement taught the old ones.

## Follow-up — §35 refresh: the facts file catches up (2026-11-24)

The generated status was two months of follow-ups
stale — it still described the estate at follow-up 1's
close. This lane reconciled BLOG_FACTS against every
follow-up committed since and regenerated. The count
moved 15 → 24 proven-resolved, 0 unresolved, 5 UNKNOWN,
2 DISPROVEN, and the UNKNOWN list shrank in kind if not
in number: hosted throughput is no longer "never
measured" — the claim now carries follow-up 8's plateau
and keeps only the adequacy judgement as UNKNOWN, the
one text edit in the pass, disclosed in the journal
rather than smoothed.

Two closures the notebook owed itself: the follow-up-3
entry above left the organelle binding's composition
point unwired as its bad result — follow-up 4 wired it
(host accessor + the tools route), and a claim now
stands on its tests. And the HR-2a postscript's "the
pal CLI remains unbuilt" was already superseded by the
CLI entry beneath it; this entry is the pointer that
says so, the postscript itself untouched.

Interesting:
Two of this lane's claims died by their owners' hands,
and that is the system working. I wrote relationships
and skin claims from the follow-ups' test anchors;
follow-ups 6 and 11 then wrote their own — sharper,
better anchored (the directory-scope intersection, the
dependency test). Mine are deleted, theirs stand. A
facts file with two voices per capability would be a
liar by duplication: every number in the generated
report counts claims, so a duplicate inflates the
proven column without adding a fact.

Bad result (the honest remainder):
The committed tree does not compile on its own —
follow-up 6's code landed in two pieces across two
lanes' commits, and HEAD is missing the module wiring
that lives, uncommitted, in its kernel files. Every
gate in this lane ran on the shared tree because the
shared tree is the only whole one. The next refresh
owes the re-verdict claims (follow-up 7, staged as I
write) and should be run by whoever finds the tree
committed whole. Journal: followup-report-refresh.md;
receipts f13-001…f13-004.

## Follow-up — lock-time reduction: the snapshot leaves the lock (2026-11-24)

Follow-up 8 priced two critical sections and this lane
collected. The receipts export now snapshots the chain
under the kernel lock and serialises after releasing
it; principal resolution is startup state — `Host::
start` already refused to exist over an unresolvable
credential, so it keeps the principal it proved, and
no request ever again reads a binding store inside
the lock. The soundness fact is a grep: the store's
only binding write is called from exactly one place
in the workspace, the host's own startup provisioning.
Nothing in the kernel changed; no verdict, ordering,
or chain rule moved. Journal: followup-lock-time.md;
receipts f12-001…f12-003.

The re-measurement (same harness, same levels, same
capped box): 13,857 requests, 0 errors, chain
accounting exact at all ten pairs. At saturation the
plateau moved ~143 → ~155–175 req/s, overall p50 at
16 clients fell 64 → 35–47 ms, and the bad-credential
p50 at 8 clients divided by 2.3. The export's own p50
did *not* improve — at 4 clients it measured worse —
and the journal says so with its confounds rather
than letting the headline rows imply otherwise: the
fix took the rendering off everyone *else's* path,
never off the exporter's.

Process note:
The shared-index race, third documented cut, this
time as beneficiary: follow-up 14's mesh commit
`9793e5f` swept this lane's uncommitted host code and
race test into HEAD byte-identical — their handlers
need the new `resolve_principal` shape to compile —
disclosed in their commit message and f14-001, and
independently verified here before this entry was
written. This lane's gates stand on the pre-sweep
tree (168/168); its journal carries the full note,
including why the tracked lib.rs sidecar was restored
rather than committed (the signature was taken over
worktree bytes that also held follow-up 11's skin
wiring — an attestation no commit could back).

## Follow-up — invite crash-window repair: the torn invitation, completed (2026-11-24)

Follow-up 2 named the state and left it undesigned: if
the process dies between invite's `CreatePerson` and
its config write, the person exists without a binding —
receipted into the chain, unable to authenticate, and
plain invite cannot help (it refuses before executing;
the kernel would only add an `AlreadyExists` denial).
`civic repair-invite <name>` is the design that was
missing. It detects the tear from the deployment's own
two records — the chain (a `PersonCreated` receipt
naming the person) and the configuration (no binding,
no credential) — and completes exactly invite's
missing half: one binding + one credential through
`Host::start`'s agree-or-refuse, verified from the log
alone, the chain untouched because a binding is a
deployment record, not a receipt. Every other state
refuses and changes nothing: already bound (which is
also what a second repair sees — idempotent),
never created, an on-record binding that disagrees
with the one repair would provision, and no
deployment at all. The repaired pal's credential is a
working identity, proven end-to-end: the test's bob
accepts and completes real work under it, 17 chain
events in order. Journal: followup-invite-repair.md;
receipts f10-001…f10-003.

Process note:
The fourth documented cut of the shared-index race,
and a lane that died: the original follow-up 10 lane's
implementation was swept into follow-up 9's `459d3ec`
byte-identical, and the lane then errored at its
reporting step — no journal, no receipts, its test
file left untracked. A completion lane audited the
committed code against follow-up 2's named state
(kept, unchanged), identified the worktree's
uncommitted civic.rs diff as follow-up 17's by
content rather than mtime, ran the gates on a clean
export of HEAD + the test (fmt clean, clippy clean,
172/172), and wrote this record.

Follow-up 16 pinned the two clocks. The binding published
a grant expiry it recomputed from a second read of the
host's wall clock — an estimate wearing the token's
authority. Now the reported expiry is the token's own
signed `exp`, read back from the issued token: civic time
decides whether a grant may be minted and for how long;
the wall clock alone decides when it dies, and the token
is the only statement of that instant anyone quotes.
Proven with the clocks a million seconds apart in both
directions, and at the boundary: a held grant dies on the
wall clock while its civic frame still permits.

Follow-up 18 paginated the receipts export — follow-up
12's named next lever, collected. Any query string on
the export route now answers one bounded page: at most
500 receipts, cloned by a store read that copies
nothing more, together with the stream's head as of
the same snapshot — so a reader can walk a chain of
any length in bounded responses and check the
reassembled walk against the head it carried, the
HR-2a completeness shape carried by the walk itself.
The bare route is byte-identical, the parser is
strict and answered before credentials, and a cursor
past the head is an empty page carrying the current
head, not an error. Journal:
followup-export-pagination.md; receipts
f18-001…f18-003.

Process note: the first follow-up 18 lane died
without a report — the fourth documented instance of
the pattern — leaving the implementation uncommitted
in the shared worktree, no tests, no record. A
completion lane identified the code by content,
audited it line by line against follow-up 12's
remainder, and kept it: two lines changed, both
convicted by the gates (one rustfmt reformat, one
clippy predicate in the store read). The eight
missing tests were written (a walk reassembles the
export at six page sizes and verifies against its
head; truncation, drops and swaps fail that check;
both store adapters page identically; the hosted
gates did not move), and the gates ran on a clean
export of HEAD + this lane's patch only — fmt clean,
clippy clean, 182/182 across 48 suites. Both commits
went through temporary indexes holding only this
lane's paths; the shared index was never staged.

## Follow-up — the combined opening: organelles + mesh (2026-11-24)

Follow-up 14's unbuilt list named it plainly: "A
constructor serving organelles AND mesh at once is not
built." This lane went in expecting a composition
problem and found there wasn't one. `start_impl` has
taken the two openings as independent options since
the second of them landed — an identity binds the
kernel through `bind_mesh`, bindings validate against
the organelle host's live manifests, and neither
choice touches the other's machinery. Each public
constructor just passed one option as `None`. The
build is a fourth constructor that passes both
(`start_with_organelles_and_mesh`, commit 8a67794)
and the tests that prove the composition behaves:
both orders, exact chain accounting on both nodes,
and the two gates checked against each other's
presence — dave's expired capability refuses at
minting on a mesh node, and a third node's genuine,
validly signed operation is `RejectedRemote` on a
deployment with a tools surface, its non-application
proven functionally (author the same person locally
afterwards and it executes; an applied import would
have made it deny).

Two things this lane got wrong on the way, kept
because they're the instructive parts. First, its own
test asserted a rejected import would leave the
receiver's chain untouched; the chain grows by
exactly one receipt, because Phase 10 receipts its
verdicts — the test was wrong about the design, and
now states it. Second, the staged commit blob was
first built on a HEAD that follow-ups 15 and 18 then
landed past; committing it would have reverted their
lib.rs work. Re-extracting HEAD and comparing hashes
caught it — the rebuilt blob is byte-identical to the
gated worktree file (sha256 740996a1…), which is also
what let the lane sign lib.rs with a clear conscience.

The gates took most of the session's wall time, and
the journal says why without varnish: six lanes,
1.5 shared CPUs, a build lock, `--jobs 1` everywhere.
One run died in a runtime restart, one script was
SIGTERMed in the queue; both were re-run from durable
logs. The workspace clippy gate stood blocked on one
sibling lint (fu18's, since fixed in 707411e); the
scoped run for this crate is clean, and the numbers
in the journal are exactly the runs that completed —
44 tests across civic-host and civic-tools, plus
fu15's and fu18's green runs over the same tree.
What remains unbuilt is the consumer: `civic serve`
still cannot link organelles, because no bindings
configuration source exists. That's a deployment
design question, and the journal names it rather
than inventing one.

## Follow-up — peer revocation: the ceremony (2026-11-24)

Phase 10 left declarations with no retirement path and
follow-up 9 refused `civic mesh unpair` because the
concept did not exist. It exists now. A `PeerRevocation`
names the exact declaration it retires; the kernel
writes it as a deployment act — not a chain receipt,
follow-up 9's mapping — and the declaration leaves the
in-force set while both records survive in the
append-only log. Imports from a revoked origin refuse
as `PeerRevoked`, a verdict distinct from never-declared
because the record should say trust was withdrawn, not
that it never existed; verdicts recorded before the
revocation stand untouched, because idempotence is
step 1 of import and the peer check is step 3.
Rotation needed no primitive: revoke, then the ordinary
pairing path records the new key, and a captured
old-key operation dies at the signature check. The
CLI's `mesh unpair` refuses from a store read before
opening the kernel — a refused ceremony changes
nothing, not even the rebind trace — and `mesh peers`
lists in-force revocations as REVOKED lines. Two of
the lane's own bugs were caught by its tests: a restart
digest compared across a rebind (Phase 10's lesson,
re-learned), and an unpair that opened the kernel
before refusing. Journal: followup-peer-revocation.md;
receipts f17-001…f17-003.

## Follow-up — the hosted skin route: the page, served (2026-11-24)

Follow-up 11 rendered the Cute City page inside a
fixture and named the remaining step in its own
verdict: a host route that serves the page from a
reader's projection. That route exists now —
`GET /t/{tenant}/skin`, committed as `9344588` —
and it borrows everything it stands on. Its gates
are the receipts export's gates, a principal bound
to the route's tenant answered from startup
resolution before the lock; the projection is
computed as that reader through the ReadView; the
two snapshots are taken under the lock and the
skin renders outside it, so the renderer's
no-authority fence — a crate that depends only on
the projection crate — survives being served.
Stream curation is deployment configuration, and
the read appends nothing: the E2E renders twice,
byte-identical, with the receipt count unmoved,
and refuses POST at 405. This entry is written by
the record-completion lane: the original lane
committed the code and its scoped gates (serve_skin
2/2, every scoped group exit 0; its clippy reds
were sibling lanes' lints, since fixed) and ended
before the journal existed — consolidation 60
found the debt, and this lane paid it from the
lane's own logs, claiming nothing the logs do not
carry (the clean-export log records fmt and clippy
at exit 0 and no test verdict; this lane's two
re-run attempts were blocked by follow-up 20's
in-flight harness and are recorded as no verdict).
Journal: followup-hosted-skin.md; receipts
f15-001…f15-003.

## Follow-up — the paginated walk, priced (2026-11-24)

Follow-up 18 bounded the receipts export and left
its hosted price UNKNOWN in writing: the lock bound
was structural, the number was nobody's. The number
exists now. Follow-up 8's harness gained one mode —
`--walk-limit <n>` — under which the mix's read
slots stop taking the whole chain in one response
and walk follow-up 18's paginated form to the head
the pages carry, at the documented maximum page
size of 500. Measured on the shipped path (real
`civic serve`, real CLI provisioning, follow-up 8's
parameters and caveats): 16,719 requests, 0 errors,
and 2,194 walks of a chain growing under concurrent
mutation — every walk complete, reassembling
exactly the stream its final page's head named.
The trade prices out as the structure said it
would: the mutations get more of the lock
(118–138 executed/s at 8–16 clients, against
follow-up 8's ≈100 bare plateau), and the reader
pays for the bound in round trips (a whole-stream
read at 16 clients is p50 ~194–202 ms as a 2–4-page
walk against the bare export's ~99–156 ms as one
response). No response in the run exceeded one
page; the chain accounting closes exactly at all
ten (level, run) pairs. Gates on a clean export of
HEAD + the harness patch: fmt clean, clippy clean,
186/186 — the one clippy finding was this lane's
own (a tuple too complex; a named struct now), and
because the fix landed after the first full
measurement run, the measurement was re-run with
the final binary rather than argued equivalent.
Journal: followup-pagination-load.md; receipts
f20-001…f20-003.

## Follow-up — serve organelles: the configuration source (2026-11-24)

Follow-up 19's combined opening had exactly one consumer, and it was a
test. Now `civic serve` reads `organelles.json` — the deployment's tool
bindings in the binding layer's own data shape, plus its write roots —
registers the shipped reference organelles the bindings name (`la`,
`kv`: the purely local set, no network, no credentials), and opens
through follow-up 19's constructor when mesh is also present. No file,
and the openings are follow-up 14's, byte for byte. A torn file, a codon
the binary doesn't ship, a misdeclared capability, a write root that
isn't there: four typed refusals, four different reasons, all before
the socket opens. The E2E runs one deployment through both surfaces —
a granted tool call lands its line in the deployment's own ledger file
while the civic chain doesn't move a byte, then a signed op imports
Applied and the receiving chain grows by exactly one. The honest
wrinkle the test caught first: the host denied the fixture's own write
for addressing through `..`, receipted the denial, and was right.
Journal: followup-serve-organelles.md; receipts f21-001…f21-003.

## Follow-up — the hosted unpair verb: the ceremony, served (2026-11-24)

Follow-up 17 built the peer revocation ceremony and
named its own boundary: the ceremony was operator-local,
and no hosted unpair verb existed. It exists now —
`POST /t/{tenant}/mesh/unpair` on follow-up 14's mesh
surface performs `Kernel::revoke_peer` for the route's
tenant. The body names only the peer's node; the tenant
is the route's, so the route cannot be spent on another
tenant's peer state, and the gate is the surface's own
tenant-bound principal. Success answers the revocation
record itself — the same record the deployment log
holds, provable from either. The kernel's typed
refusals keep their names on the wire
(`PeerNotDeclared`, `PeerAlreadyRevoked`), and a
refused call writes nothing: the kernel reads before
it records, and the already-open host kernel has no
rebind trace for the CLI's read-before-write discipline
to fear. The E2E runs the whole arc over HTTP between
two real serve processes — exchange, hosted revocation,
refusals byte-identical, fresh ops refused
`PeerRevoked` while recorded verdicts stand — then
rotation the operator's way (re-key, re-pair, serves
restarted, since serve binds identity and peer state
at start) and exchange resumes. The gate had a story
the journal tells in full: the clean-export test run
was blocked for ~25 minutes by the VM's write-layer
EPERM episode, the code committed with that state
named, and the same export then ran 193/193 green
after the layer cleared — full gates, nothing owed.
Still open, recorded not settled: no hosted pair verb
exists, so pairing is operator-local while revocation
is both. Journal: followup-hosted-unpair.md;
receipts f22-001…f22-003.

## Follow-up 23 — Two deployments that keep each other current

Follow-up 14 left the mesh surface waiting for someone to
carry exports between deployments, and named the carrier
it didn't build: a sync loop. It exists now. A deployment
whose configuration declares mesh sync — an interval and
peer endpoints with bearer tokens, in the same
`config.json` that already holds its bind address and
credentials — runs a background loop that pulls the peer's
export and pushes its own, every cycle, through the exact
import path follow-up 9 built. The verdicts are the
one-shot import's because nothing else was built: the
loop is transport and timing, no semantics. The
declaration on record carries no address — follow-up 9
made it a keys-and-names record on purpose — so the
endpoint and the token live in configuration, and the
token is one the peer itself issued for the tenant, copied
across in the same ceremony that copies the public keys.
A failed cycle changes nothing the next cycle cannot
retry: the pull body is parsed whole before a single
import runs, cursors advance only over decided
operations, and a restart just re-offers history the
verdict registry has already answered. Revocation stops
the exchange typed, three ways — the local peer-state
read, and the peer's own `RejectedRemote(PeerRevoked)`
verdict, including the form where the refusal was already
recorded and comes back wrapped in `AlreadyRecorded`.
The proof runs two real serve processes exchanging both
ways with chain accounting to the receipt, and it
produced the build's one honest surprise: after the
hosted unpair, the chain at the revoking peer grew by
exactly one — the rejection receipt, Phase 10's standing
design for refused operations. The test's first draft
called that a leak; it was the design, and the test now
asserts the true accounting. The gate's own story is in
the journal: a write-layer EPERM episode waited out on
content-verified probes, a gate process killed by SIGTERM
and re-run to a log — 197/197, full gates, nothing owed.
Still named unbuilt: discovery, dialing beyond the
configured endpoints, durable cursors, and revocation
propagation — the loop learns of a revocation at the next
cycle or the next verdict; nothing pushes the news.
Journal: followup-serve-sync.md; receipts
f23-001…f23-003.

## Follow-up 7 — the re-verdict model, completed (2026-11-24)

Follow-up 7's code has been load-bearing for months of
lane-time — follow-ups 9, 14, 17 and 23 all built on its
verdict semantics — while the follow-up itself was never
closed: its journal sat worktree-only, its receipts were
never appended, and follow-up 13's refresh left its §35
claim pair explicitly pending "after its commits land."
Its code landed the way several early follow-ups did,
split across sibling sweep commits (follow-up 5's
`d005158`, follow-up 6's `d2526c6`), and the completion
lane's first job was archaeology: find the commits by
content, verify every named type, trait, kernel method
and test present at HEAD, and measure the code by item
spans (≈378 core + adapter lines, 407 test lines)
because no single diff counts a sweep landing.

The completion began from a damaged tree: a dead lane
had left the shared index holding a partial tree — 110
tracked paths diverged in the index alone, staged
deletions of files that sat intact on disk. The audit
found every worktree file byte-identical to HEAD except
two re-signed sidecars, and those two were the
incident's one piece of real work: the sidecars
committed at `c8d72c3` for SECURITY_TRANSFORMATION.md
and phase-12-review.md do not verify against their
files (proven in place), and the re-signatures do. The
index was restored path by path; the re-signatures were
kept and committed (`fee7db2`) rather than restored
away. Gates then ran on a clean export of the repaired
HEAD: fmt clean, clippy clean, 197/197.

What the model itself is, in one breath: Phase 10's
registry keeps the first verdict forever, which makes
replays honest and settlement invisible — after a
conflict resolves, the registry still says `Conflicted`
about operations that have since landed or been
compensated. The re-verdict is the receipted later word
that does not revise the first one: an append-only
record naming the subject op, the resolved conflict it
rests on, and a disposition — Stands, CompensatedBy a
named command whose op id must resolve to that very
command in the log, or Superseded. The effective
verdict is a fold, not an edit. The end-to-end test
settles the Phase 10 capacity over-claim at both nodes
and proves the healed chains remain prefixes of the
grown ones.

The §35 pair reconciles exactly as follow-up 13
pre-recorded it. The DISPROVEN claim — a mesh op
rejected before its authority can be re-decided once
the missing ops land — stands verbatim: this mechanism
sits beside Phase 10's verdict and does not rewrite it,
and a terminally rejected op still has no path back.
The UNKNOWN claim — a re-verdict model *for terminal
rejections* — also stands: what landed settles
conflicted operations, and a rejected operation has no
conflict to settle against, so the rejection half
remains undesigned and is named so in the journal. One
PROVEN claim joins BLOG_FACTS (line 36) for the
mechanism that did land. Still unbuilt, as the journal
names: re-deciding a terminal `RejectedRemote`,
re-verdict propagation across nodes, and any mesh
transport to carry dispositions.
Journal: followup-reverdict.md; receipts
f7-001…f7-003.

## Follow-up — §35 refresh #2: the deferred claims come home (2026-11-24)

Three follow-ups ended their journals with the same
sentence in different words — a `BLOG_FACTS` claim
for this is owed to the next §35 refresh — and this
was the refresh. Follow-up 18's pagination
mechanism, follow-up 15's hosted skin route and
follow-up 20's pricing of the paginated walk now
stand as claims on their own receipts and tests.
Follow-up 20's is the one that closes a named
UNKNOWN — follow-up 18's "nobody has priced a
500-limit walk of a long chain under concurrency" —
and it closes it with the reader's price stated,
not smoothed: the bounded form costs round trips,
and the claim says so in numbers.

Interesting:
The generator earned its keep three times in one
pass. Two of the newest claims (follow-ups 21 and
23) carried their evidence as prose — the facts
were true and the anchors were ungrammatical, so
both would have reported UNRESOLVED. And a claim
green since refresh #1 had quietly gone stale:
follow-up 17 renamed follow-up 9's gate test when
it built the unpair verb, and the old anchor
resolved to nothing. §35's resolution check is the
part of the report that reads backwards; a report
that only moved forward would have missed all
three. The anchors are repaired, the claim texts
untouched, each repair receipted.

Bad result (the environment's, not the code's):
The first gates attempt died in a write-layer
EPERM episode — rust-lld refused its outputs
inside a clean export and a log redirect failed
outright — and the re-run waited the episode out
on content-verified probes (an hour, most of it
with even appends refused). When the gates ran
they were green at the first asking: fmt clean,
clippy clean, 197/197 on a clean export of HEAD.

The pair refresh #1 left pending is settled as
standing: follow-up 7's completion confirmed the
terminal-rejection DISPROVEN verbatim and the
re-verdict-for-terminal-rejections UNKNOWN beside
it — the mechanism that landed settles conflicts,
and a rejected op still has no path back. The
count moved 25 → 32 proven-resolved, 0 unresolved,
5 UNKNOWN, 2 DISPROVEN. Journal:
followup-report-refresh-2.md; receipts
f24-001…f24-004.
