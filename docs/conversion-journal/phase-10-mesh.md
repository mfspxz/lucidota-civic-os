# Phase 10 — Mesh Replication (2026-11-24)

Lane: Phase 10 (mesh replication).
Spec: `../../MISSION.md` §§10, 11, 12, 26, 27, 28,
31 (Deployment D), 32 (Phase 10). Read first:
008-tenancy.md, phase-9-local.md (the SyncState vocabulary
and honesty rule this phase builds on),
SECURITY_TRANSFORMATION.md (the multi-kernel boundaries
Phases 2/3/4/7 deferred to here), REPORTERS_NOTEBOOK.md.
Code: `crates/civic-core/src/mesh.rs` (new),
`crates/civic-core/src/{command,kernel,receipt,store}.rs`,
`crates/civic-store/src/lib.rs`. Tests:
`crates/civic-store/tests/mesh.rs`. Commits: `7738386`
(core), `f40b54e` (tests). Conversion receipts:
`p10-001`…`p10-004` in `../../conversion-ledger.jsonl`.

## What was built

**Deployment D — Mesh Pals, as a running form.** Two (then
three) independent nodes, each a kernel over its own
append-log store, each sovereign over its own log,
provisioned identically from the same tenant configuration.
What crosses between them is the **signed operation**: the
receipted outcome of one command at its origin — the
command verbatim, the principal who ran it, and the
origin's receipt carrying its chain position — signed with
the origin node's Ed25519 key (`ed25519-dalek` 2, the
estate's signature primitive: ref-keystore,
ref-verified-context and the proof-ledger's WSIG all use
it; it was already in the local registry cache. Hand-rolled
crypto is forbidden and none was written; `mesh.rs` is a
typed wrapper over the crate, ~720 lines including the
model documentation).

**The op log is §12's record, kept by the pipeline
itself.** Every executed, replicable command is recorded
at execution time (`OpRecord`: tenant, receipt seq +
id, principal, command) by a hook on `Kernel::execute` —
so export is a read of committed history, never a
reconstruction. Non-replicable by definition: tenant
provisioning (deployment provisions the same tenant on
every node; the tenant's *state* replicates), the sync
posture commands (posture is each node's own claim), and
conflict resolution (a local act — whose inner
re-execution, when the remote side wins, passes through
the hook as an ordinary command and *is* recorded, which
is how a resolution propagates). Commands executed under
an import are never recorded: an imported act is the
origin's operation, and re-exporting it under a second
origin would mint a second identity for the same act.
Transitive (gossip) replication is therefore undesigned,
named below.

**Receiving nodes validate independently — by
re-execution.** `Kernel::import_op` runs §11's validation
list in order: (1) idempotence — the applied-op registry
answers replays with their recorded verdict, and the same
op id with a different digest is an equivocation,
rejected, first record standing; (2) tenant boundary —
the receiver must host the tenant (no chain exists to
receipt under otherwise; the ST-01 construction from
008); (3) origin authority — a `PeerDeclaration` must
exist for (this tenant, this origin); declarations are
deployment records written at `Kernel::bind_mesh`,
agree-or-refuse like Phase 9's provisioning; (4)
signature — strict Ed25519 verification against the
declared key; (5) envelope coherence — command tenant,
receipt tenant, chain position and actor must agree, the
origin receipt's content id must recompute, and the
command must be one replication carries; (6)
**re-execution** — the command runs the ordinary pipeline
as the origin principal against the *receiver's* state.
There is no mesh authorization code: schema, capability,
policy, revision ancestry and state transition are
re-decided by the same stages every local command faces,
and the receipts an import causes are the pipeline's own,
their details prefixed with the origin's name and chain
position.

**The three verdicts are §12's names, now earned.**
*Applied* — the receiver's kernel executed the command.
*RejectedRemote* — the receiver's kernel would deny it:
bad signature, undeclared peer, incoherent envelope,
op-id collision, non-replicable command, or an
authorization-class denial from re-execution
(MissingCapability, PolicyDenied, SchemaInvalid,
NotFound, …). Recorded in the registry and, where a
tenant chain exists, receipted. *Conflicted* — the op
was legitimate at its origin and is authorized here, but
the states diverged: a revision conflict, or a
state-class denial (CapacityExhausted, QuantityExhausted,
InvalidState, AlreadyExists). The classification line is
§11's list read as two questions — authority rejects,
ancestry/state conflicts — and is one function
(`denial_is_state_divergence`) with the reasoning in its
comment. §12's last name, *Superseded*, is the verdict a
Local-wins resolution records on the remote operation.

**Conflicts are preserved, never last-write-wins.** A
divergence produces a `ConflictRecord`: the disputed
entity (kind + id — the command's *contended* entity:
`ReserveOccurrence` disputes the occurrence, `AcceptOffer`
the offer), the full remote operation (command + origin
receipt + principal), the base revision both sides
diverged from, and the local revision at detection. The
local entity stands untouched; the entity's posture moves
to `Conflicted` on Phase 9's table edges; an entity with
an unresolved conflict holds further ops about it as
conflicts too. Resolution is a command —
`ResolveConflict` (`sync.resolve`), naming the conflict,
carrying its expected revision. *Local* leaves the entity
untouched and supersedes the remote op. *Remote*
re-executes the preserved command with its expected
revision **translated** to the entity's current local
revision — authority re-checked by the full pipeline at
resolution time — and resolves only if it executes; a
resolver who must first free a seat cancels the local
hold with an ordinary command and then resolves, which
the capacity test does verbatim. The record is retained,
resolved; resolution is a state of the record, never its
deletion.

**The capacity semantic, stated plainly (the deferred
boundary, discharged).** Phases 2, 3, 4 and 7 each closed
with the same honest limit: the race proofs serialise
through one kernel; multi-kernel races are Phase 10's
problem. This is the answer, and it is a *limit*, not a
victory: the mesh **cannot promise global capacity**. Two
nodes partitioned can each honourably claim the last seat
— ST-03 holds on both, internally. What the mesh must do,
and does, is refuse to let both claims stand silently:
on heal the second claim is a preserved conflict naming
the occurrence, the first holder keeps the seat, and a
human decides. The over-claim becomes evidence instead
of either a silent oversell or a silent drop.
SECURITY_TRANSFORMATION's ST-03 and ST-06 entries gain
PHASE 10 EVIDENCE blocks recording exactly this; neither
state changes (both were already PROVEN at the boundary
they claimed).

**Posture bookkeeping.** A clean import advances the
entity's posture: `PendingSync → Synced` on the table's
edge; an entity with no record is *born* into the
bookkeeping at `Synced` (or at `Conflicted`, on a
conflict) — a record's creation is not a transition, and
the table governs transitions. Phase 9's honesty rule is
not violated: `Synced` claims a peer validated the entity,
and a validated peer operation is precisely what
established it — the rule binds claims a node makes about
*itself*, and no local command gained the power to mint
either state. A record standing at `LocalOnly` (an
operator withdrew the entity) is left exactly there by
imports and by conflict detection alike: the operator's
decision outranks the peer's traffic; the conflict
*record* is still created, because preservation is
unconditional even when posture is not moved.

## §18 questions

- **What did we encounter?** Four phases of deferred
  boundaries arriving at once, and a vocabulary that had
  been waiting for them: Phase 9 defined `SyncState` with
  two of §12's six names deliberately unclaimed
  (`RejectedRemote`, `Superseded` — "verdicts about a
  remote operation"), and §12's own record list —
  "operation, local receipt, causal parent, sync state" —
  turned out to be a specification of the op log written
  a phase before the code. The same shape as Phase 2's
  discovery (§34's chain designed the lifecycle): the
  mission's artefacts keep designing the phases that
  follow them.
- **What assumption did the source make?** That there is
  one database and it is hosted: replication is not a
  mode the source has, sync is the client's problem,
  unmodelled (Phase 9's row S-1). A second node is not a
  harder deployment of the source; it is a category the
  source cannot express.
- **Why is it domain-specific?** It isn't. Node identity,
  peer declarations, signed operations, verdicts and
  conflict records name no tenant concept; the Mesh Pals
  fixture differs from Local Pals only in having peers.
- **What is the generic primitive?** Three: the signed
  operation (`OpEnvelope`/`SignedOp` + the op log that
  produces it), the verdict registry (idempotence +
  `RejectedRemote`), and the preserved conflict
  (`ConflictRecord` + `ResolveConflict`).
- **Did an organelle already exist?** For the signature,
  yes — the estate's Ed25519 machinery, consumed as the
  same crate the keystore organelle uses (no new
  cryptographic surface was designed here). For the rest,
  the primitives are compositions of things the core
  already had: the receipt chain supplied the op's
  identity skeleton (receipt + chain position), Phase 9's
  table supplied the posture moves, and re-execution
  supplied *all* of the validation — the phase's largest
  reuse is that import contains no authorization logic of
  its own. CodonRegistry remains MISSING (005) and was
  not needed.
- **What code was actually necessary?** 1,899 new src
  lines + 1,351 test lines. By file: mesh.rs 722 (the
  model: identity, envelope, verdicts, conflict record,
  and the per-command entity/expected-revision tables),
  kernel.rs ~780 (bind_mesh, the op-log hook, export,
  import, conflict recording, posture moves, the
  entity-revision probe — Phase 9's 25-kind bulk paid a
  second time — and the ResolveConflict arm), civic-store
  230 (three narrow traits on both adapters, four new log
  ops, digest coverage), store.rs 94 (the traits),
  command.rs 35 (ResolveConflict + `sync.resolve`),
  receipt.rs 21 (three events), manifests ~10 (one
  justified dependency).
- **What failed?** No test failed on its first full run;
  the failures were earlier and smaller. (1) Two clippy
  lints in mesh.rs (a needless borrow, a collapsible
  match) — the §38 gate doing its ordinary work. (2) A
  fixture-design error caught in review before the first
  run: my first provisioning draft gave carol the
  Attendee role on *both* nodes, which silently destroyed
  the denied-op test's premise (she would have held the
  capability at the receiver) — the divergence had to be
  manufactured post-provisioning, at one node, which is
  also the more honest simulation. Recorded because a
  fixture that cannot fail its own premise is the
  expensive kind of wrong.
- **What did the tests prove?** 11 new tests, workspace
  **98/98** (87 baseline + 11), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane; cargo test output sha256
  `3649150545f2e4b7ea8efc0a958a165e9a09f86414a0ff6d8c66b84c0e5cc166`.
  Named: `replication_applies_signed_ops_and_replays_
  idempotently` (clean flow; import receipts name the
  origin; posture Synced at the receiver, PendingSync at
  the declarer; replays return recorded verdicts and
  append nothing), `forged_signature_is_rejected_and_
  recorded`, `undeclared_peer_is_rejected_and_recorded`,
  `tampered_envelope_fails_its_signature` (the §37
  question — unsigned/tampered mesh events do not apply),
  `op_id_collision_is_rejected_and_the_first_record_
  stands` (equivocation with a *valid* signature),
  `op_the_receiver_would_deny_is_rejected_remote`
  (authority re-checked against receiver state: a
  reservation whose role grant never arrived is
  MissingCapability at the receiver, signature
  notwithstanding), `partition_divergent_edits_conflict_
  and_resolve` (both versions survive; resolution by a
  capability-less principal denied; Remote wins by
  translated re-execution at one node, Local wins at the
  other, content converges), `partition_capacity_
  overclaim_surfaces_as_conflict` (the deferred boundary:
  both claims honourable locally, the second a preserved
  conflict on heal, seat never oversold; resolution by
  composition — cancel, then resolve — lands the remote
  claim), `three_node_mesh_converges`,
  `mesh_state_survives_restart` (conflict, registry and
  posture replay digest-identical over the append log;
  digest compared on the replayed store before rebind,
  per the Phase 3/6/9 lesson), `mesh_bind_rules` (no
  identity → no export; peer re-key at bind refuses).
- **What remains Unknown?** (a) **Out-of-order delivery
  burns authorization-dependent ops.** Verdicts are
  terminal (the registry is never revised), so a
  reservation delivered before its role grant is
  RejectedRemote forever, even after the grant lands —
  proven as designed behaviour in
  `op_the_receiver_would_deny_is_rejected_remote`.
  Delivery is in origin chain order; a deployment that
  cannot promise order needs a retry/re-verdict model
  that does not exist yet. Named, not smoothed. (b)
  **No transport.** Ops move as values; there is no wire
  protocol, no sync loop, no peer discovery — the host
  has no mesh surface. §25 makes clients projections, and
  a mesh transport is one; it is unbuilt. (c) **No gossip:
  ** imported ops are not re-exported (by design, above),
  so replication is origin-direct; multi-hop topologies
  are undesigned. (d) **Peer lifecycle:** declarations
  are bind-time and agree-or-refuse; revocation and key
  rotation have no ceremony — rotating a peer's key is
  currently impossible without a new store, which is a
  fail-closed shape but an operational gap. (e)
  **Cross-tenant mesh:** an op for a tenant the receiver
  does not host rejects as UnknownTenant; §28's modelled
  cross-tenant relationships remain undesigned (open
  since Phase 1). (f) **Equivocation handling stops at
  rejection:** an origin that signs two ops for one chain
  position is detected and the second is refused, but no
  trust-state consequence (peer suspension, operator
  alert) is modelled — §11's TrustState is a name without
  machinery. (g) One wart, recorded in mesh.rs:
  `RevokeFileAccess` conflicts are recorded against the
  grant id under the FileReference kind (the grant's
  posture is its file's, per Phase 9's exclusion); the
  record is inspectable, no posture is keyed by it.

## §16 rows — Phase 10

This phase converts the deployment FORM (§31-D) and the
replication mechanics (§§11–12); source_LOC is UNKNOWN
(the source repo is dark; Phase 0 census). target_new_LOC
is the phase total (1,899 src lines) shared by all rows.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| D-D | Multi-node operation (a community running on 2+ sovereign nodes with a partition between them) | (the source has no second node: its only topology is clients over one hosted Supabase Postgres) | One hosted database is the truth; a second node is not a deployment option, it is a category error | The SAME core on independent append-log stores, exchanging signed operations; tenant provisioned identically by deployment, state replicated by ops (§31 Deployment D fixture: Mesh Pals) | append-log adapter + receipt chain + kernel (all pre-existing) | no — the Phase 1/9 adapter, promoted by proof a second time | no (rows M-1/M-2 aside) | ~1,899 (shared) | three_node_mesh_converges, mesh_state_survives_restart, mesh_bind_rules | none of F-01…F-10 (they are single-host faults); the §37 hostile questions "mesh bypasses kernel" and "unsigned mesh events apply" are answered structurally — there is no mesh mutation path besides the kernel, and an unsigned/tampered op does not apply (tampered_envelope_fails_its_signature) | converted (§31 Deployment D stood up: partition, independent mutation, reconnection, replication, explicit conflict test — the fixture's own list) | p10-001 |
| M-1 | Replication of mutations between nodes (the source has no model: hosted Postgres is the only state, "sync" is the client's problem, unmodelled) | (none in the source) | State propagates because there is only one copy of it | Signed operation (command + principal + origin receipt + chain position, Ed25519) + op log written by the execute hook + independent validation by re-execution + verdict registry (Applied / RejectedRemote / Conflicted) with op identity = origin + chain position + digest | Ed25519 (ed25519-dalek, the estate primitive — ref-keystore/ref-verified-context/WSIG); receipt chain as the op's identity skeleton; Phase 9 SyncState table for posture | no new adapter — signing is a thin typed wrapper over the estate crate | yes — mesh.rs + kernel import/export + three store traits | (shared) | replication_applies_signed_ops_and_replays_idempotently, forged_signature_is_rejected_and_recorded, undeclared_peer_is_rejected_and_recorded, op_id_collision_is_rejected_and_the_first_record_stands, op_the_receiver_would_deny_is_rejected_remote | none removed; two dishonesties made unrepresentable — a remote op cannot apply on its signature's say-so (authority is re-derived from receiver state), and a replay cannot re-decide a verdict (the registry answers) | converted (validation is re-execution; there is no mesh authorization code to audit separately) | p10-002 |
| M-2 | Divergence between copies (the source has no copies, hence no divergence model; its nearest relative is F-06's last-write-wins blob, where divergence was resolved by silent destruction) | (none in the source; cf. docs/database.md:804–806 for the blob) | Copies cannot diverge because there is one copy; where the source did keep shared state in one value, last write won silently | ConflictRecord (both versions preserved: live local entity + whole remote operation) + Conflicted posture + ResolveConflict command (Local supersedes; Remote wins by translated re-execution with authority re-checked at resolution time) | Phase 9 transition table (Conflicted's edges); the revision machinery (ST-06) as the divergence detector | no | yes — conflict record + resolution arm, inside the M-1 code | (shared) | partition_divergent_edits_conflict_and_resolve, partition_capacity_overclaim_surfaces_as_conflict | F-06's semantics inverted at mesh scale: last-write-wins is as impossible between nodes as within one — a divergent write is preserved and decided by an authorized human, receipted, with the record retained after resolution | converted (the multi-kernel boundary deferred by Phases 2/3/4/7 is discharged in its designed form: conflicts surface, they are never silently honoured — including for capacity, where no global promise is made) | p10-003 |

reuse_percentage: UNKNOWN per row (not honestly
computable; the phase-level fact is that validation cost
zero new authorization machinery — import's only powers
are `execute()`, a registry write, and a conflict record —
and durability cost zero new mechanism). time_started /
time_completed: 2026-11-24, this lane's session (see
ledger receipt timestamps). commit_sha: `7738386`,
`f40b54e`.
