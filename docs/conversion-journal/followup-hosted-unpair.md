# Follow-up — the hosted unpair verb: the ceremony, served (2026-11-24)

Lane: post-Phase-12 follow-up 22 (peer lifecycle,
hosted surface).
Spec: `../../MISSION.md` §§10, 11, 25, 27; follow-up
17's journal ("What remains Unknown / unbuilt: (c)
Follow-up 14's hosted surface inherits the refusal (its
import is `import_op`), but no hosted *unpair* verb
exists — the ceremony is operator-local by design, and
the host's admin surface is a different lane's
question"). This lane is that question, asked and
answered in follow-up 14's shape.
Read first: followup-peer-revocation.md (the ceremony),
followup-serve-mesh.md (the surface precedent).
Code: `crates/civic-host/src/lib.rs` (one route, one
handler, one request struct, crate docs). Tests:
`crates/civic-tools/tests/serve_unpair.rs`, end-to-end
against the compiled binary — two real `civic serve`
processes, real TCP, raw HTTP.
Conversion receipts: `f22-001`…`f22-003` in
`../../conversion-ledger.jsonl`.

## What was built

**The route.** `POST /t/{tenant}/mesh/unpair`, a third
route on follow-up 14's mesh surface beside export and
import. The body is a small projection naming only the
peer: `{"node": "<name>"}` — the CLI's
`mesh unpair --node` in transport shape. The tenant is
the route's, never the body's, so the route cannot be
spent on another tenant's peer state; there is no
foreign-tenant body check to write because the body
cannot name a tenant at all.

**The act is the kernel's, verbatim.**
`Kernel::revoke_peer` for the route's tenant — follow-up
17's deployment-record act, unchanged. The kernel reads
the peer state first and either records the revocation
or refuses typed, writing nothing. One CLI subtlety
evaporates here by construction: the CLI refuses from
a store read *before opening the kernel*, because
opening appends the rebind's grant trace and a refused
unpair must change nothing. The host's kernel is opened
once, at start; there is no per-call rebind, so a
refused hosted unpair appends nothing either — proven
byte for byte against the deployment log, the same
standard follow-up 17 set for the CLI and follow-up 14
set for gated imports. The ceremony stays what follow-up
9's mapping made it: a deployment record beside the
pipeline, never a command in it, never a tenant-chain
receipt.

**The gate is the surface's own.** The caller must be
a principal bound to the route's tenant — no principal
renders `Unauthenticated`, a principal bound elsewhere
renders `PrincipalBoundElsewhere`, both from startup
resolution state before the lock, in the receipts
idiom. The credential gates only who may *ask* this
node to revoke; the revocation's force is the node's
own record, not the network (§10).

**The answers keep the kernel's names.** Success is
200 with the revocation record itself — `PeerRevocation`
in its ordinary serde projection (node, tenant, the
exact key retired) — the same record the deployment
log holds, so the act is provable from the response
and from the record alone. The host had no precedent
for rendering a `MeshError`, so the refusal mapping is
built from the host's own standing status summaries
(the table `outcome_response` already keeps):
`PeerNotDeclared` renders 404 (no such peer stands for
this tenant — the NotFound summary), `PeerAlreadyRevoked`
renders 409 (the act conflicts with the revocation
that already stands — the Conflict summary), a body
that is not the request projection renders
`SchemaInvalid` 400, and an infrastructure failure
renders 503 in the mesh export's idiom
(`mesh unpair unavailable: …`). A deployment bound
without an identity answers 404 "no mesh surface in
this deployment", exactly as the exchange routes do,
and the verb is POST-only (405).

**Zero lines outside the host and the new test.**
No core, store, tools-bin, project, organelle or skin
code: `revoke_peer`, the `PeerStore` surface, the
record type and its projection all predate the lane.

## §18 questions

- **What did we encounter?** A ceremony that was
  already surface-shaped. Follow-up 17 built
  `revoke_peer` to read first, refuse typed and write
  a record with a serde projection; projecting it onto
  the host was routing, gates and one refusal mapping.
  The only genuinely new decision was that mapping —
  the host rendered kernel *outcomes* and binding
  denials, but no `MeshError` had ever crossed the
  wire — and it was settled from the host's own
  standing summaries rather than invented. Around the
  lane: HEAD moved twice under it (follow-up 15's
  journal + the lockfile commit, then follow-up 20);
  neither touched the host file, verified by sha256 at
  each step — the gated file is byte-identical to the
  committed blob.
- **What assumption did the source make?** The one
  follow-up 17 already named: hosted infrastructure
  is deprovisioned by the platform, not revoked by
  its operator. A served node in the source's world
  has no peers, so it has no admin verbs over them;
  the verb exists here because a sovereign node's
  trust decisions are its own continuing acts, and
  some of those nodes serve.
- **Why is it domain-specific?** It isn't. Nodes,
  tenants, keys, revocations — the route knows the
  deployment's own tenant from the path and a node
  name from the body, nothing else.
- **What is the generic primitive?** None new. A host
  projection of an existing kernel act, the §25 shape
  follow-up 14 established for the exchange verbs:
  the transport moved; the ceremony did not.
- **Did an organelle already exist?** For every
  moving part, yes — `Kernel::revoke_peer`, the
  `PeerStore` trait and both adapters, the record and
  its projection, the credential adapter, the receipts
  gates. New code is one route arm, one handler, one
  request struct, and documentation.
- **What code was actually necessary?** civic-host
  ~140 lines (the handler and its docs, the struct,
  the route arm, the import line, the crate docs),
  tests ~570. No new crate, no new dependency, no new
  core code — revocation was already not a `Command`,
  and it still never enters the pipeline.
- **What failed?** The environment, once, at length —
  recorded, not smoothed. The clean-export gate
  (HEAD `3826e7d` + this lane's patch, in
  `~/workspace/civic-f22-export`) completed
  `cargo fmt --check` exit 0 and
  `cargo clippy --workspace --all-targets -- -D warnings`
  exit 0 — every target in the workspace type-checked
  and linted clean with the patch. The test execution
  then hit the VM's write-layer EPERM episode
  (the estate's known flaky overlay: content writes
  fail while reads and small appends intermittently
  succeed): `rustc-LLVM ERROR: IO failure on output
  stream: Operation not permitted` linking civic-host's
  `tools` test binary, cargo's own cache reporting
  `disk I/O error` (code 778). Seven attempts over
  ~25 minutes (one foreground, six in the sanctioned
  retry loop) all died at a write, none at a test;
  a later scoped attempt failed earlier still, on a
  fingerprint timestamp write. Sibling lanes hit the
  same episode in the same hours (follow-up 21's lane
  ran a write-recovery wait-loop). No suite ran red
  anywhere: every failure was at link or fingerprint
  time, before any test executed. Two signing calls
  hit the same episode (a new-file `.sig` write
  refused repeatedly while an existing-file `.sig`
  landed). The episode then cleared with a service
  restart: the outstanding `.sig` signed and verified,
  the code committed (2078325 — its message preserves
  the blocked state exactly as it stood when written),
  and the same export's `cargo test --workspace`
  re-run completed green, 193/193 across 52 suites
  (~31 minutes wall under heavy sibling contention;
  a tally re-run confirmed 193 passed, 0 failed).
  The gate this lane first recorded as owed was
  therefore discharged the same session, after the
  code commit and before this journal's — the sequence
  is the record, and nothing in it is smoothed.
- **What did the tests prove?** 2 new tests in
  `crates/civic-tools/tests/serve_unpair.rs`, against
  the compiled binary and two real `civic serve`
  processes over raw TCP, run green on the shared tree
  (`cargo test -p civic-tools --test serve_unpair`:
  2 passed). `hosted_unpair_revokes_and_rotation_
  repairs`: pair via the CLI verbs, both serve; A's
  invite crosses over HTTP and applies at B; B unpairs
  node-a over HTTP and the 200 answer IS the
  revocation record (node, tenant, A's exact v1 key);
  the act is then proven from B's deployment record
  alone while B still serves (a fresh store read: no
  declaration in force, the revocation on record
  naming the retired key; `civic mesh peers` lists
  the REVOKED line); every refusal after it — a second
  unpair (`PeerAlreadyRevoked`, 409), a never-paired
  node and the deployment's own node
  (`PeerNotDeclared`, 404), no credential, a nonsense
  credential and the peer deployment's real credential
  (`Unauthenticated`, 403), two malformed bodies
  (`SchemaInvalid`, 400), a GET (405) — leaves B's log
  byte-identical; a fresh op A authors over its served
  surface refuses `RejectedRemote(PeerRevoked)` at
  import while the first op answers
  `AlreadyRecorded(Applied)`; rotation is the operator
  ceremony (serves stopped — serve binds identity and
  peer state at start — A re-keys, B re-pairs, serves
  restart) and the full re-export answers
  `AlreadyRecorded(Applied)`, the verdict recorded
  during the revocation still standing for the second
  op, and `Applied` for the third, receipted
  `mesh_origin=node-a` on B's chain.
  `hosted_unpair_gates_and_refusals_change_nothing`:
  a never-enabled deployment answers 404 "no mesh
  surface"; a mesh deployment with no peers answers
  the typed `PeerNotDeclared`; unauthenticated and
  malformed calls refuse typed; none appends a byte.
  Gates as run, all on the clean export of
  HEAD `3826e7d` + this lane's patch: fmt clean,
  clippy clean, `cargo test --workspace` 193/193
  (52 suites) — the full gate, discharged after the
  write-layer episode recorded above.
- **What remains Unknown / unbuilt?** (a) Revocation
  propagation — unchanged from follow-up 17, by
  design: a node cannot reach into a peer's store.
  (b) There is still no hosted *pair* verb: pairing
  remains operator-local while revocation is now
  both. Whether that asymmetry is right — pair is how
  trust is *granted*, unpair how it is *withdrawn*,
  and a design could defensibly hold either or both
  to the console — is a question this lane records
  rather than settles; nothing in the mission's text
  answers it, and this lane did not invent an answer.
  (c) §11's TrustState remains a name without
  machinery, as follow-up 17 left it.

## §16 row — follow-up 22

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §11/§27 | Peer revocation, hosted: the ceremony follow-up 17 built operator-local, named unbuilt on follow-up 14's served mesh surface (the source has no peers; a served node there has no admin verbs) | (source: none; target-side follow-up 14 mesh surface in civic-host, follow-up 17's Kernel::revoke_peer in civic-core) | Trust decisions about infrastructure are made by the platform that deprovisions it, never by the served node itself | A host projection of the kernel's revocation act: the route names a peer node for the route's tenant (the body cannot name a tenant), the surface's tenant-bound principal gate decides who may ask, and the kernel act decides everything else — its typed refusals and its record are the response | Kernel::revoke_peer + PeerStore (both adapters), PeerRevocation's serde projection, the §5 credential adapter, the receipts/mesh gates — all pre-existing | no new adapter — the host is the adapter, extended by one route | no — zero core lines | ~140 (host) + ~570 (tests) | hosted_unpair_revokes_and_rotation_repairs, hosted_unpair_gates_and_refusals_change_nothing | none of F-01…F-10; one widening made unrepresentable — a revocation cannot be recorded for a tenant other than the caller's own, because the request body names a node and never a tenant | converted (the ceremony now has both projections, CLI and hosted; propagation, the hosted pair question and TrustState named unbuilt) | f22-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that the hosted verb cost one route
and no new mechanism — the act, the record, the gates
and the refusal vocabulary all predate this lane).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: 2078325 (code — committed through a
temporary index holding only this lane's paths, after
verifying HEAD's host file was still the byte-identical
base this lane edited through two HEAD movements;
the committed blobs are sha256-verified byte-identical
to the gated worktree files — lib.rs baba9b5c…,
serve_unpair.rs 2a4f4752…); this journal's commit.
