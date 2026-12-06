# Follow-up — `civic serve` is mesh-aware (2026-11-24)

Lane: post-Phase-12 follow-up 14 (serve mesh-awareness:
investigate, then build or verdict).
Spec: `../../MISSION.md` §§1, 10, 11, 25, 27.
Read first: phase-10-mesh.md (which named the gap:
"**No transport.** Ops move as values; there is no wire
protocol, no sync loop, no peer discovery — the host has
no mesh surface. §25 makes clients projections, and a
mesh transport is one; it is unbuilt"), followup-mesh-pair.md
(which named it again from the CLI side: "`civic serve`
does not mesh… a live mesh-aware serve is a host change,
named here as unbuilt rather than implied by this lane").
Code: `crates/civic-host/src/lib.rs` (the mesh surface),
`crates/civic-tools/src/bin/civic.rs` (`cmd_serve` binds
the identity). Tests: `crates/civic-tools/tests/
serve_mesh.rs`, end-to-end against the compiled binary —
two real `civic serve` processes, real TCP, raw HTTP.
Conversion receipts: `f14-001`…`f14-003` in
`../../conversion-ledger.jsonl`.

## The investigation, and why the answer is BUILD

The lane's fork: does the design make operator-carried
files THE mesh transport (→ verdict, no build), or is a
hosted exchange within the design (→ build the minimal
version)? The mission's text, read closely:

- **§11 prescribes a mechanism, not a transport.**
  "Mutation occurs locally through the ordinary kernel.
  Then replication transmits: signed operation / event,
  receipt, entity revision information, provenance.
  Receiving nodes independently validate." Nothing in
  §11 names files, sockets, or any carrier; what it
  forbids is mesh-specific CRUD and authority-by-arrival.
- **§25 makes transports projections.** "Clients are
  projections… Mesh: Same UI pointed at local node."
  Phase 10's own framing of the gap is a projection
  unbuilt, not a transport forbidden.
- **§27 leaves the blank where the transport goes.**
  "`civic mesh pair ...` adds a peer relationship" — the
  pairing is specified; how operations travel between
  paired nodes is not, in either direction.
- **Follow-up 9's "people carry files" is a lane scope,
  not a design ruling.** Its §18 answers "what assumption
  did the source make" for the surface IT built ("the
  honest local-pals shape is the one this lane built"),
  and its unbuilt list names live serve as "a host
  change" — future work, not a prohibition.

Verdict: hosted mesh exchange is within the design, in
exactly the bounded shape the brief named — bind the
identity at serve, project `export_ops`/`import_op` over
the host's existing authenticated surface, add no trust.
What remains outside, still unbuilt and now named in the
host's own docs: any sync loop, peer dialing, or
discovery. Operations arrive because someone presents
them; the transport moved, the discipline did not.

## What was built

**Host (`crates/civic-host`).** `Host::start_with_mesh(
store, config, node: NodeIdentity)` — a third constructor
in the `start_with_organelles` idiom. `start_impl` binds
the kernel through `Kernel::bind_mesh` with the identity
and **no peer declarations to provision**: the
declarations on record in the store are the peer state,
and serve re-provisioning them from a second source
would give pairing two writers. (The CLI's mesh verbs
open the kernel exactly this way.) The identity is a
start parameter, never `HostConfig` material — the CLI
keeps the seed in `mesh.json`, deployment-secret class,
and configuration is not where this deployment keeps its
secrets. The `Host` records one bool: the mesh surface
exists here.

Two routes, in the route table's existing shape:

- `GET /t/{tenant}/mesh/export[?after=<seq>]` renders
  `Kernel::export_ops`' signed operations in their
  ordinary serde projection — byte-for-byte the shape
  `civic mesh export` writes to its file. The `after`
  cursor is the first query-string consumer in the host;
  a present-but-unparseable cursor is a `SchemaInvalid`
  refusal, never a silent 0. Operations are snapshotted
  under the lock and serialised outside it (follow-up
  12's shape, applied to a new surface on arrival).
- `POST /t/{tenant}/mesh/import` takes the file
  exchange's projection (a signed-operation list) and
  feeds every operation to `Kernel::import_op` — Phase
  10's validation list verbatim, re-execution and all.
  The response carries each op's id and verdict in the
  CLI's own verdict strings (`Applied`,
  `AlreadyRecorded(…)`, `RejectedRemote(…)`,
  `Conflicted(…)`, `Unknown(…)`), so the two projections
  of the same kernel verb agree textually. Verdicts are
  data (200); any `Unknown` renders 503 — the CLI's
  non-zero exit in transport shape, re-import safe by
  idempotence.

The gates narrow only, in the receipts export's idiom:
the caller must be a principal bound to the route's
tenant (no principal → `Unauthenticated`; bound
elsewhere → `PrincipalBoundElsewhere`), and an import
body naming another tenant's operations is refused
whole — `SchemaInvalid`, before the kernel is touched —
so this route cannot be spent on a tenant the caller's
credential does not belong to. A deployment bound
without an identity answers both routes 404, "no mesh
surface in this deployment", exactly as an undeclared
tools surface answers. §10 holds throughout: the network
carries operations; it confers nothing — an op's
authority is re-derived by `import_op` from the declared
peer's key and the receiver's own state, and the bearer
credential gates only who may *present* operations to
this node, the standing the operator's file hand had.

**CLI (`civic serve`).** When `mesh.json` exists in the
deployment directory, serve derives the identity from it
(the follow-up 9 helpers, reused verbatim) and starts
through `start_with_mesh`, printing the node name. A
`mesh.json` that exists but does not read refuses the
start with its named error — a deployment that believes
it is a node but cannot sign does not silently serve as
a lesser thing (F-02's shape at this boundary, again).
No `mesh.json`: `Host::start`, byte for byte the old
behaviour. A constructor serving organelles AND mesh at
once is not built — no consumer exists; `serve` is the
mesh consumer and the tools surface has its own.

## §18 questions

- **What did we encounter?** A design question with a
  textual answer, and then a build that was again pure
  composition: every mechanism predates the lane
  (`bind_mesh`, `export_ops`, `import_op`, the CLI's
  mesh.json helpers, the receipts gates). The one
  genuinely new surface decision — the whole-body
  foreign-tenant refusal — is the receipts gate's logic
  at a second route, and the one new rendering decision
  (verdict strings) deliberately copies the CLI's so the
  projections cannot drift apart in meaning.
- **What assumption did the source make?** The source
  has one hosted database; "a second node" is a category
  it cannot express (Phase 10's row). Nothing in this
  lane's surface speaks source at all — the question was
  entirely inside Civic's own documents, which is why
  the lane read them before writing code.
- **Why is it domain-specific?** It isn't. The routes
  know tenants, operations, verdicts — the deployment's
  own tenant comes from the path, never from a default.
- **What is the generic primitive?** None new. The mesh
  surface is a projection of Phase 10's two kernel verbs
  onto the host, the §25 shape Phase 10 predicted for it.
- **Did an organelle already exist?** For every moving
  part, yes — listed above. New code is routing, gates,
  one query-cursor parse, one verdict-string projection,
  and the serve-time identity bind.
- **What code was actually necessary?** civic-host
  ~300 lines (docs, the constructor, two handlers, two
  small helpers), civic.rs ~45 (serve's mesh branch +
  doc), tests ~490. Zero lines in civic-core, civic-store,
  civic-project, civic-organelle.
- **What failed?** One workspace test failure, not this
  lane's and not reproduced: the first full
  `cargo test --workspace` run failed one civic-store
  `events` test (9/10) while sibling lanes were mid-edit
  in civic-store (the file stood `MM` — staged and
  unstaged changes — when checked). The same suite then
  passed package-scoped (10/10), the whole civic-store
  package passed, and a full `--no-fail-fast` workspace
  re-run passed **170/170** across 44 suites (output
  preserved at `scratch/fu14-test-run.txt`, sha256
  3910fd0d…). Recorded rather than smoothed: the failure
  is unexplained beyond its conditions — a shared tree
  under parallel load at 1.5 CPUs, with the owning lane
  actively editing the crate — and it did not recur in
  three subsequent runs.
- **What did the tests prove?** 2 new tests in
  `crates/civic-tools/tests/serve_mesh.rs`, against the
  compiled binary and two real `civic serve` processes
  over raw TCP: `served_deployments_exchange_ops_over_
  http` (init/enable/pair via the CLI verbs; A's invite
  exports over HTTP as exactly one op; the cursor
  answers empty after 999 and refuses `after=abc` as
  SchemaInvalid; the export body crosses verbatim and
  imports at B `Applied`; B's chain — read over B's own
  receipts surface — names `mesh_origin=node-a`;
  re-import answers `AlreadyRecorded(…)`; B's export is
  empty, proving imports are never re-exported; a place
  B's founder authors over B's served surface crosses
  back, applies at A, and A's chain names
  `mesh_origin=node-b`) and `mesh_surface_gates_narrow_
  and_never_widen` (a never-enabled deployment answers
  both routes 404 "no mesh surface"; no token, a nonsense
  token, and the peer's genuine token each answer 403
  `Unauthenticated` on export; an unauthenticated import
  leaves B's log byte-identical; a body with a foreign
  tenant in an envelope is refused whole, 400, log
  byte-identical; a malformed body is 400 SchemaInvalid,
  log byte-identical; the genuine import then still
  applies). Gates run by this lane on the combined tree:
  `cargo fmt --check` clean, `cargo clippy --workspace
  --all-targets -- -D warnings` clean, `cargo test
  --workspace` 170/170 (see the failure note above).
- **What remains Unknown / unbuilt?** (a) No sync loop,
  no dialing, no discovery — presentation is still an
  act someone performs; automating it is an §8
  automation-principal design, not a transport detail.
  (b) No combined organelles+mesh constructor (above).
  (c) The pairing artifact's `address` is now *usable*
  — it names where a peer serves — but nothing verifies
  a peer listens there, and pairing still does not
  consult it; the exchange surface does not change the
  artifact's standing as declared data. (d) Import over
  HTTP holds the kernel lock for the whole batch (each
  `import_op` may execute); the CLI's in-process import
  has the same serial shape without a lock, and
  follow-up 8's plateau is the context — batch-size
  discipline is the presenter's, as it was with files.
  (e) Per-peer exchange cursors remain the presenter's
  bookkeeping, over HTTP exactly as over files
  (follow-up 9's note (d), unchanged).

## §16 row — follow-up 14

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §27/§11 | Mesh operation exchange between served deployments (the source has no second node; Phase 10 built the mechanism, follow-up 9 the file projection) | (source: none; target-side Phase 10 mesh in civic-core, Phase 8 host) | Replication needs infrastructure someone operates; a hosted node and a mesh node are different products | A host projection of the kernel's two mesh verbs: serve binds the node identity (`bind_mesh`, no re-provisioning); export renders `export_ops`' signed ops in the file exchange's own projection; import feeds `import_op`, whose re-execution is the only validation; transport gates (tenant-bound principal, whole-body tenant match) only narrow, in the receipts idiom | Kernel::bind_mesh / export_ops / import_op, the §5 credential adapter, the receipts export's gates, the CLI's mesh.json helpers — all pre-existing | no new adapter — the host is the adapter, extended by two routes | no — zero core lines | ~345 (host + bin) + ~490 (tests) | served_deployments_exchange_ops_over_http, mesh_surface_gates_narrow_and_never_widen | none of F-01…F-10; two widenings made unrepresentable — a served node cannot silently serve as a lesser non-node when its identity is unreadable (start refuses), and the mesh route cannot be spent on a tenant the presenter's credential does not belong to (whole-body gate, log byte-identical in test) | converted (the host has a mesh surface; Phase 10's "no transport" unknown is discharged in its bounded form — presentation over HTTP, no sync loop implied) | f14-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that the hosted exchange cost zero
new mechanism — signing, validation, verdicts, gates and
identity handling all predate the lane; the new code is
projection and refusal discipline).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: recorded in receipt f14-003.

## Post-commit note (same day, at the code commit)

The code commit also carries follow-up 12's (lock-time)
then-uncommitted work in `crates/civic-host/src/lib.rs`
and `crates/civic-host/tests/hosted.rs`: its
startup-resolved principals and its receipts-export
snapshot, complete with their crate docs and updated
tests. (The tests ride along deliberately: landing the
code without them would strand HEAD with a suite
written against the pre-rewrite behaviour.) The sweep was
structural, not careless: this lane's handlers call
`resolve_principal` in follow-up 12's new shape (the
signature changed under the rewrite), so the mesh code
cannot compile against HEAD without follow-up 12's half
of the file, and a hunk-exact commit would have landed
a tree that does not build. Follow-up 12's content is
byte-identical to its worktree state, unmodified by
this lane, and its tests pass in this lane's workspace
run (170/170). Per the f9-004 / f5-001 precedent the
attribution is corrected here and in receipt f14-001
rather than by rewriting history; follow-up 12's own
journal should cite this commit as the one its host
code landed in.

A standalone check of this commit (fresh worktree at
HEAD, `cargo test -p civic-host -p civic-tools`) failed
to compile `civic-core` — E0599, no `get_reverdict` /
`commit_reverdict` on the store traits. Proven
pre-existing, not this lane's: the identical failure
reproduces at HEAD~1 (313ef39). The cause is follow-up
7's split landing — its kernel/mesh half rode follow-up
5's commit `d005158` while its civic-store trait
implementations were still staged in the main worktree
(the combined tree this lane gated on has them, which
is why the workspace run is green). The missing half
has since landed in the lanes' own follow-on commits
(d2526c6 and after; the methods are present in HEAD's
civic-store as this note is written). Named here
because a lane that checks only the combined tree
would never have seen it: in this repo, HEAD and the
worktree are different claims, and both deserve a
receipt.
