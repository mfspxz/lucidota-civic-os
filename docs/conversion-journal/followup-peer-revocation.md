# Follow-up — peer revocation: the ceremony Phase 10 named missing (2026-11-24)

Lane: post-Phase-12 follow-up 17 (peer lifecycle).
Spec: `../../MISSION.md` §§11, 12, 27; Phase 10's journal
("What remains Unknown: (d) Peer lifecycle: declarations
are bind-time and agree-or-refuse; revocation and key
rotation have no ceremony — rotating a peer's key is
currently impossible without a new store"), and
follow-up 9's journal, which refused `civic mesh unpair`
because the concept did not exist and named the gap as
this lane's to close.
Read first: phase-10-mesh.md, followup-mesh-pair.md.
Code: `crates/civic-core/src/mesh.rs` (the
`PeerRevocation` record, `RejectionReason::PeerRevoked`,
two `MeshError` refusals), `crates/civic-core/src/
store.rs` (the `PeerStore` revocation surface),
`crates/civic-core/src/kernel.rs` (`Kernel::revoke_peer`,
import's step 3), `crates/civic-store/src/lib.rs` (both
adapters + the `revoke_peer` log op),
`crates/civic-tools/src/bin/civic.rs` (`mesh unpair`,
the `peers` REVOKED listing). Tests:
`crates/civic-store/tests/peer_revocation.rs` (kernel/
store level) and `crates/civic-tools/tests/
mesh_revoke.rs` (the shipped CLI, two real deployments);
follow-up 9's `mesh_pair.rs` gate test updated (below).
Conversion receipts: `f17-001`…`f17-003` in
`../../conversion-ledger.jsonl`.

## What was built

**The record.** A `PeerRevocation { node, tenant,
public_key }` — it names the exact declaration it
retires. A revocation is a deployment record of the same
class as the declaration: written to the store, never a
tenant-chain receipt. Follow-up 9 established that
mapping for pairing (trust decisions about a deployment
are recorded at the deployment layer; the receipt chain
is the tenant's domain history, and no deployment act is
written into it), and revocation inherits it — inventing
a receipted unpair command would be a new core command
for a deployment act, against §11's "do not build
mesh-specific CRUD". What the revocation gets instead is
the same provability pairing got: it is verifiable from
the log alone.

**The semantics — a later record ends an earlier
record's force; nothing is edited.** The store holds
only declarations *in force*. `record_peer_revocation`
removes the named declaration from that set and appends
the revocation to an append-only list; the declaration
itself survives in the append log's history, retired,
not deleted. A declaration recorded after a revocation
(a re-pairing) stands on its own order in the log. The
store refuses — `AlreadyExists`, the peer vocabulary's
disagreement refusal — any revocation that does not
exactly match a declaration in force: no revoking a peer
that is not declared, no retiring a declaration by
naming a different key, no second revocation of the
same declaration. The kernel reads state first and names
the case precisely: `MeshError::PeerNotDeclared` (no
peer record at all) versus `MeshError::PeerAlreadyRevoked`
(a revocation already stands). The ceremony is
deliberately not idempotent: a second revocation record
would claim a second act that did not happen.

**The kernel act.** `Kernel::revoke_peer(tenant, node)`
is the one writer, a deployment act beside `bind_mesh`'s
provisioning. From the next read after it records:
`get_peer` answers nothing for the pair, and
`peers_in_tenant` no longer lists the peer.

**Import refuses, typed.** Import's step 3 (origin
authority) now distinguishes the two absences: never
declared is `UndeclaredPeer`, as before; declared and
revoked is the new `RejectionReason::PeerRevoked`,
recorded in the verdict registry and receipted on the
receiver's chain like every rejection — the record says
trust was *withdrawn*, not that it never existed.
Already-decided operations are untouched: idempotence
is step 1, before the peer check, so an op decided
before the revocation answers its recorded verdict
forever (proven: an Applied op re-imported after
revocation returns `AlreadyRecorded(Applied)`; the
PeerRevoked rejection itself is likewise recorded and
re-answered). Conflicts and posture records are not
consulted or modified by the ceremony at all.

**Export.** Exports in this mesh are unaddressed —
`export_ops` produces a tenant's signed operations for
an operator to carry, and follow-up 14's hosted export
is the same shape over HTTP; there is no per-peer export
channel in either surface to switch off. What revocation
removes is the peer from `peers_in_tenant`, the list
every exchange surface reads to know who its peers are:
a revoked peer is no longer an addressee of anything.
The enforceable direction of "the relationship stops"
is the receiving one, and it is enforced in the kernel,
not the surface — a revoked origin's operations cannot
land, whoever carries them, including over follow-up
14's hosted import, which is `import_op` verbatim.

**Key rotation is revoke + re-pair — no rotation
primitive.** The peer re-keys (a new seed: at the CLI,
the deliberate act follow-up 9 already prescribed for
re-keying a *node* — remove `mesh.json`, `mesh enable`
again), issues a new pairing artifact, and this side
pairs with it: the revocation left no declaration in
force, so pairing is the ordinary fresh-declaration
path. Proven end-to-end at both levels, including the
corpse of the old key: an operation signed with the
pre-rotation key, captured before the ceremony and
delivered after, dies at the signature check against
the rotated declaration (`BadSignature`). And the
registry outlives the rotation: an op rejected while
the peer stood revoked keeps its recorded verdict even
after re-pairing, because export re-signs the same
envelope and op identity is envelope-keyed, not
key-keyed.

**The surface.** `civic mesh unpair --node <name>`
records the revocation through `Kernel::revoke_peer`
and verifies it from the log alone (the invite idiom:
no declaration in force; the revocation on record is
the one just written). Its refusals follow the pair
idiom — the record is read before any write, so a
refused unpair changes nothing at all, not even the
rebind trace a kernel open appends: never-paired (or
this deployment's own node) is `UnknownPeer`; already
revoked is `AlreadyRevoked`. `civic mesh peers` lists
revocations still in force as `REVOKED` lines; a node
re-paired after revocation lists as a peer, not as
revoked — the later declaration superseded the
revocation, and the listing says which record stands.
`mesh pair`'s `PeerDisagreement` refusal now names the
remedy (unpair, then pair) instead of declaring
re-keying somebody else's problem.

## §18 questions

- **What did we encounter?** The gap was smaller than
  its reputation: every mechanism needed already
  existed (a store trait with two adapters, an append
  log with a replay fold, a kernel that owns all
  deployment acts, a verdict registry that already
  recorded *why*). What was missing was exactly one
  record type and the discipline decision — that
  revocation is a deployment record, not a receipt —
  which follow-up 9's pairing analysis had already
  made. The one genuine subtlety: idempotence precedes
  the peer check in `import_op`, so revocation cannot
  rewrite decided history even by accident; the design
  leans on that ordering rather than adding a guard.
- **What assumption did the source make?** The source
  has no peers, hence no peer lifecycle: hosted
  infrastructure does not get revoked, it gets
  deprovisioned by the platform. A sovereign node's
  trust decisions are its own continuing acts, so the
  lifecycle — declare, revoke, re-declare — has to be
  modelled as records, not as configuration.
- **Why is it domain-specific?** It isn't. Nodes,
  tenants, keys, revocations — no tenant business
  anywhere; the Mesh Pals fixture differs from any
  other only in having peers to revoke.
- **What is the generic primitive?** The revocation
  record: a later deployment record that ends an
  earlier one's force by naming it exactly, inside an
  append-only store where both survive. It is the
  peer-store instance of the discipline the whole
  system runs on (conflict records resolve but are
  retained; re-verdicts supersede but never edit).
- **Did an organelle already exist?** For every
  mechanism, yes — that is the phase's recurring fact.
  The store trait pattern (fu6's RelationshipStore,
  fu7's ReVerdictStore) supplied the shape for the
  trait extension; the `delegate!` + replay-arm pattern
  supplied the log op; the CLI's read-before-write
  refusal idiom came from follow-up 9 verbatim.
- **What code was actually necessary?** ~90 lines in
  civic-core (record, trait surface, kernel act, one
  import branch), ~110 in civic-store (state, digest,
  both adapters, one replay arm), ~120 in the CLI bin
  (verb, listing, remedy text), ~600 lines of tests.
  No new crate, no new dependency, no new command —
  revocation is not a `Command` and never enters the
  pipeline.
- **What failed?** Two of this lane's own, both caught
  by its tests. (1) The first restart proof compared
  digests across a rebind: a rebind re-records its
  bootstrap grant in the log, so the post-rebind digest
  legitimately differs — Phase 10's own lesson
  (compare on the replayed store *before* rebind),
  re-learned and applied. (2) The first `cmd_mesh_
  unpair` opened the kernel before refusing, and the
  bind's grant trace appended to the log made a
  *refused* unpair change the deployment — the exact
  failure follow-up 9's read-before-write idiom exists
  to prevent; the CLI now refuses from a store read and
  opens the kernel only to act. Around the lane: the
  shared tree's build lock was contended by four
  sibling lanes for most of the session (fu15/fu16/
  fu19 gates), and one gate run was lost to a service
  restart mid-compile; every number below was re-run
  after, on the converged tree.
- **What did the tests prove?** 4 new kernel/store
  tests (`peer_revocation.rs`): revocation refuses
  imports as `PeerRevoked` with the refusal itself
  recorded and receipted, the op unapplied, the chain
  verifying; verdicts recorded before revocation stand
  (`AlreadyRecorded(Applied)` after it); the typed
  refusals (`PeerNotDeclared`, `PeerAlreadyRevoked`,
  the store backstop on a mismatched key); rotation —
  revoke, re-pair under a rotated key, new-key ops
  apply, a captured old-key op dies at `BadSignature`;
  restart — the revocation replays from the log alone
  (digest equal on the replayed store) and still
  refuses. 1 new CLI test (`mesh_revoke.rs`) runs the
  whole ceremony through the shipped binary on two
  real deployments, including log-alone provability,
  the `peers` REVOKED listing, both typed surface
  refusals leaving the log byte-identical, and the
  recorded-verdict-survives-rotation proof. Follow-up
  9's `mesh_verbs_require_enable_and_there_is_no_
  unpair` was updated to `mesh_verbs_require_enable`:
  the claim it pinned (no unpair exists) is the claim
  this lane retired, and the test now pins the
  ceremony's gate behaviour instead — the rename and
  the reason are recorded here, per the notebook's
  supersede-don't-stack discipline. Workspace gates
  (all `--jobs 1`, under four-lane build-lock
  contention, two service restarts survived): `cargo
  fmt --check` clean on the whole tree (this lane's
  files formatted individually first — the receipts-
  paging files then in flight were follow-up 18's and
  were left to that lane, which formatted them as it
  converged); `cargo clippy --workspace --all-targets
  -- -D warnings` exit 0; `cargo test --workspace`
  191/191. One earlier workspace clippy attempt failed
  on exactly one lint — `unnecessary_map_or` in
  follow-up 18's then-unconverged receipts-paging hunk
  in civic-store — proven not this lane's by path and
  hunk, fixed by that lane before the green re-run;
  scoped runs on the same tree agree (clippy exit 0 on
  civic-core + civic-tools and on civic-store +
  civic-host separately; 167/167 tests across those
  four packages).
- **What remains Unknown / unbuilt?** (a) Revocation is
  unilateral and local — as it must be: a node cannot
  reach into a peer's store, so "A revoked B" says
  nothing about B's record of A; each side unpaired the
  other in the tests only because the fixture did both
  acts. There is no revocation *propagation*, and none
  is implied. (b) A revoked peer's already-preserved
  conflicts stay resolvable by the ordinary machinery —
  revocation gates *imports*, not local acts on local
  records; whether an operator should be able to
  resolve a conflict whose origin they have since
  revoked is a policy question the mission does not
  answer, and this lane did not invent one. (c)
  Follow-up 14's hosted surface inherits the refusal
  (its import is `import_op`), but no hosted *unpair*
  verb exists — the ceremony is operator-local by
  design, and the host's admin surface is a different
  lane's question. (d) §11's TrustState remains a name
  without machinery: an equivocating origin (op-id
  collision) still draws rejection per-op, with no
  trust-state consequence; revocation is the manual
  ceremony an operator performs *after* deciding, not
  an automatic consequence, and modelling the automatic
  kind is still undesigned.

## §16 row — follow-up 17

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §11/§27 | Peer lifecycle: revoking a declared peer and rotating its key (the source has no peers; Phase 10 built declarations with no retirement path, follow-up 9 surfaced the absence) | (source: none; target-side Phase 10 mesh in civic-core + follow-up 9's CLI) | Trust, once granted to infrastructure, is permanent until the platform deprovisions it | A revocation record naming the exact declaration it retires, written by the kernel as a deployment act (not a chain receipt — follow-up 9's mapping), ending the declaration's force while both records survive append-only; imports from a revoked origin refuse with the typed `PeerRevoked` verdict; rotation is revoke + the ordinary re-pairing path | PeerStore + both adapters, the append log's delegate/replay pattern, `bind_mesh` provisioning, the verdict registry — all pre-existing | no new adapter — the PeerStore trait grew three methods, both existing adapters implement them | yes — one record type, one kernel act, one import branch (~90 lines) | ~320 (src) + ~600 (tests) | revocation_refuses_imports_and_recorded_verdicts_stand, revocation_refusals_are_typed, rotation_revoke_repair_and_the_old_key_dies, revocation_survives_restart, unpair_revokes_and_rotation_repairs (+ follow-up 9's gate test updated) | none of F-01…F-10; a standing exposure closed — before this lane, a compromised or simply retired peer key remained trusted forever, removable only by deleting the deployment | converted (the peer lifecycle stands: declare at bind/pair, revoke by ceremony, rotate by revoke + re-pair; propagation and automatic trust-state consequences named unbuilt) | f17-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that the ceremony cost one record
type and no new mechanism — the store, the log, the
kernel-act pattern and the verdict registry all predate
this lane).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: ee57aa7 (code — committed through a
temporary index holding only this lane's paths, after
verifying the worktree-vs-HEAD diffs of the two shared
files were exactly this lane's hunks: follow-up 15's
and follow-up 18's hunks in them had already landed in
HEAD; the committed blobs are byte-identical to the
gated worktree files, sha256-checked); this journal's
commit.
