# Follow-up — the combined opening: organelles + mesh (2026-11-24)

Lane: post-Phase-12 follow-up 19 (combined host start).
Spec: `../../MISSION.md` §§10, 11, 25.
Read first: followup-host-organelle-wiring.md (follow-up
4, the tools opening), followup-serve-mesh.md (follow-up
14, the mesh opening — which named this lane's subject
in its unbuilt list: "A constructor serving organelles
AND mesh at once is not built — no consumer exists").
Code: `crates/civic-host/src/lib.rs` (one constructor +
crate docs). Tests: `crates/civic-host/tests/combined.rs`
(new, 4 tests, in-process HTTP — the surface `civic
serve` serves). Conversion receipts: `f19-001`…`f19-003`
in `../../conversion-ledger.jsonl`.

## The investigation: the composition already existed

Follow-up 14's framing — "a host change," future work —
suggested a piece of engineering. Reading `start_impl`
before writing anything showed the engineering was
already done, by the two lanes that built the openings:
`start_impl` takes the organelle link and the node
identity as **independent options**. Given an identity
it binds the kernel through `Kernel::bind_mesh`; given
bindings it validates them against the organelle host's
live manifests and builds the `TypedBinding`; the two
choices share nothing but the kernel they start. Each
public constructor simply passes one option as `None`.

So this lane's build is the smallest honest one: a
fourth constructor, `Host::start_with_organelles_and_
mesh`, that passes both through — in the same order,
under the same fail-closed startup — plus the crate-doc
paragraph that says the openings compose. No new
semantics, no new refusal vocabulary, zero lines in any
other crate. The CLI is untouched, deliberately:
`civic serve` binds an identity when `mesh.json` exists,
but the CLI has no organelle configuration source at
all — a deployment that links organelles is composed
in code, and until a configuration source for bindings
exists there is no second consumer for the combined
opening to serve. Named here, as fu14 named this lane.

## What the tests prove

`combined.rs` (4 tests, against two real combined
deployments over the host's in-process HTTP):

- `tool_call_then_mesh_import_on_one_deployment` — one
  deployment answers alice's tool call with a live
  grant (200, the organelle host's receipt chain grows
  by exactly one and verifies; the civic chain does not
  move — follow-up 4's boundary intact on a mesh node),
  then alice authors a person, the signed operation
  exports, crosses, and imports at the peer `Applied`.
  Chain accounting exact: the export appends nothing at
  the origin; the import appends exactly one receipt at
  the receiver, and the receiver's chain names
  `mesh_origin=node-a`.
- `mesh_import_then_tool_call_and_neither_gate_widens` —
  the same pair of acts in the other order (import
  first, then the tool call on the importing node),
  then the two gates, each checked against the other
  surface's presence: dave's expired capability still
  refuses at minting — typed `CapabilityExpired`, no
  organelle call — on a mesh node; and a genuine,
  validly signed operation from a third node the
  receiver never declared is `RejectedRemote` on a
  deployment with a tools surface. The rejection is
  itself receipted (exactly one receipt — Phase 10's
  design: a verdict about a remote operation is
  evidence), and the proof it did not apply is
  functional: authoring the same person locally at the
  receiver then executes, where an applied import would
  have made it deny `AlreadyExists`.
- `the_single_surface_openings_keep_their_shapes` — a
  mesh-only deployment answers the tools route 404; a
  tools-only deployment answers mesh export 404 with
  fu14's exact "no mesh surface in this deployment";
  the combined opening with an empty binding set
  declares no tools surface (follow-up 4's semantics in
  composition) while its mesh surface answers 200.
- `misdeclared_binding_refuses_the_combined_startup` —
  a binding naming a capability the manifest does not
  require refuses the combined start with
  `HostError::ToolBinding`, exactly as it refuses the
  tools-only one: the identity does not soften the
  tools half's startup discipline.

The mesh fixture is Phase 10's at host scale:
deterministic seed identities; each node's store
carries the other's `PeerDeclaration` on record before
the host starts — the record the pairing path writes at
bind, which the host's contract takes as the peer state
(serve provisions none, follow-up 14).

## Gates

Run by this lane on the converged tree (the tree
carrying follow-ups 15/17/18's then-uncommitted work;
the committed lib.rs is byte-identical to the gated
worktree file, sha256 740996a1…, so the test results
below stand on the committed bytes):

- `cargo fmt --check`: diffs only in sibling lanes'
  files (follow-up 18's pagination hunk in this crate's
  lib.rs, follow-up 17's peer_revocation/mesh_revoke
  test files). This lane's two files are fmt-clean; it
  reformatted nothing of theirs.
- `cargo clippy --workspace --all-targets -- -D
  warnings`: fails on one sibling line —
  `clippy::unnecessary_map_or` at
  crates/civic-store/src/lib.rs:1796, follow-up 18's
  pagination code, in flight at the time (follow-up
  15's scoped clippy hit the identical line; the fix,
  `is_none_or`, has since landed in 707411e). Scoped
  proof for this lane's crate: `cargo clippy -p
  civic-host --all-targets -- -D warnings -A
  clippy::unnecessary-map-or` — clean, exit 0, after
  fixing one lint of this lane's own
  (`type_complexity` on the test's node-pair return
  type; a `Node` type alias, no semantics).
- `cargo test -p civic-host` exit 0 and `cargo test
  -p civic-tools` exit 0 — 44 tests across 18 suites,
  0 failures, in this lane's final gate run (combined
  4/4; hosted, local, tools, receipts_page and the CLI
  suites all green). Corroboration on the same tree:
  follow-up 15's scoped sequence finished
  test_core_exit=0 and test_host_exit=0; follow-up 18's
  clean-export workspace gate at 707411e ran 182/182
  (48 suites) over every crate except this lane's two
  files; and this lane's parent commit (589bf28, the
  consolidation) is itself a clean-export verification
  of HEAD at 174/174.
- The gate runs queued behind sibling lanes' gate
  sequences on the build lock for long stretches
  (1.5 shared CPUs, several lanes at `--jobs 1`); one
  early combined-test run was lost to a runtime restart
  mid-compile with no result recorded, and one gate
  script was SIGTERMed while lock-queued. Both were
  re-run from durable logs; every number above is from
  a completed run.

## §18 questions

- **What did we encounter?** A named gap that turned
  out to be a missing public opening over a composition
  the implementation already had. Both prior lanes
  built their surface as an independent option on one
  `start_impl`; neither needed the other's, so neither
  passed both. The work was reading before writing —
  the constructor is eleven lines because the design
  work was done in follow-ups 4 and 14.
- **What assumption did the source make?** None that
  reaches here: the source has one hosted database and
  no second node, and no organelles. The question was
  entirely inside Civic's own host, and its documents
  (fu14's unbuilt list) framed it as larger than it
  was — recorded because a named gap's stated size is
  a claim like any other, and this one did not survive
  contact with the code.
- **Why is it domain-specific?** It isn't. The
  constructor knows a store, a configuration, an
  organelle host, bindings and a node identity — no
  tenant concept.
- **What is the generic primitive?** None new. Two
  deployment openings composed by passing both options
  to the one startup path that already held them.
- **Did an organelle already exist?** For every moving
  part, yes — that is the finding. `bind_mesh`,
  `TypedBinding::new`, the receipts-idiom gates and both
  route surfaces predate the lane; the new code is one
  pass-through constructor and its docs.
- **What code was actually necessary?** civic-host:
  ~25 lines (the constructor) + ~15 crate-doc lines.
  Tests ~560 lines. Zero lines elsewhere.
- **What failed?** One assertion of this lane's, on
  its first run — instructive, recorded: the rejected-
  import test first asserted the receiver's chain would
  not grow. It grows by exactly one receipt, because
  Phase 10 receipts a `RejectedRemote` verdict where a
  tenant chain exists. The test was wrong about the
  design, not the code about the test; the assertion
  now states the design (one receipt, a denial) and
  proves non-application functionally (the local
  authoring of the same person executes).
- **What did the tests prove?** See above: both
  orders, exact chain accounting on both nodes, both
  gates unwidened in the other's presence, the single-
  surface openings' shapes unchanged, and the combined
  startup's refusal vocabulary unchanged.
- **What remains Unknown / unbuilt?** (a) No CLI
  consumer: `civic serve` cannot link organelles —
  there is no bindings configuration source, and
  inventing one is a deployment-design question, not
  a composition detail. (b) Import over HTTP still
  holds the kernel lock for the whole batch (fu14's
  note (d), unchanged — the combined surface inherits
  it verbatim). (c) A sync loop remains unbuilt
  (fu14's note (a), unchanged).

## §16 row — follow-up 19

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §25/§27 | One deployment serving organelle tool calls AND mesh exchange (the source has neither organelles nor a second node; follow-ups 4 and 14 built the two openings separately and fu14 named the composition unbuilt) | (source: none; target-side follow-up 4 host wiring + Phase 10 mesh + follow-up 14 host surface) | A hosted tool surface and a replication node are different products, started differently | The one startup path's two independent options — kernel identity (`bind_mesh`) and declared tool bindings (`TypedBinding`) — passed together by one public constructor; each surface keeps its own gates over the shared kernel/pipeline/lock, and neither surface's authority is exercisable through the other | Kernel::bind_mesh / export_ops / import_op, civic-organelle TypedBinding, the §5 credential adapter, both route surfaces — all pre-existing | no — the host is the adapter; the constructor is its fourth opening | no — zero core lines | ~40 (host docs + constructor) + ~560 (tests) | tool_call_then_mesh_import_on_one_deployment, mesh_import_then_tool_call_and_neither_gate_widens, the_single_surface_openings_keep_their_shapes, misdeclared_binding_refuses_the_combined_startup | none of F-01…F-10; two widenings proven absent by test — a live mesh surface does not soften the tools gate (expired capability still refuses at minting, no organelle call), and a tools surface does not soften the mesh gate (an undeclared peer's genuine operation is RejectedRemote and does not apply) | converted (the combined opening exists and is proven in both orders; the CLI consumer remains unbuilt for want of a bindings configuration source, named) | f19-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane-level fact is that the composition cost zero
new mechanism — startup, binding, signing, validation,
verdicts and gates all predate it; the new code is one
pass-through opening and its proof).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: recorded in receipt f19-003.

## Disclosures

- This lane's gates ran on the combined worktree, in a
  tree carrying sibling lanes' uncommitted work
  (follow-up 15's skin wiring, follow-up 18's receipts
  pagination, follow-up 17's peer revocation), under
  heavy parallel load — the build lock queued this
  lane's runs behind sibling gate sequences for long
  stretches, and one early run was lost to a runtime
  restart mid-compile (no result recorded; re-run from
  the durable log). The fmt diffs standing in the tree
  are in siblings' files (fu18's pagination hunk in
  civic-host's lib.rs, fu17's test files); this lane's
  files are fmt-clean, and it reformatted nothing of
  theirs.
- The workspace clippy gate was blocked, while this
  lane gated, by a sibling lint —
  `clippy::unnecessary_map_or` at
  crates/civic-store/src/lib.rs:1796 (follow-up 18's
  pagination line, then in flight) — which failed
  every `-D warnings` run that compiled civic-store,
  this lane's included (fu15's scoped clippy hit the
  same line). This lane proved its own crate clean
  with that single named lint allowed (see Gates) and
  touched nothing in civic-store; the fix has since
  landed in fu18's own commit (707411e).
- `combined.rs`' fixture sets `HostConfig.stream_
  kinds`, a field follow-up 15's host work adds (the
  fixture is follow-up 4's, updated by fu15's +1 line
  in each host test file, this lane's included by
  construction). When this lane began, that field was
  uncommitted and the suite compiled only on the
  combined tree; follow-up 15 landed before this
  lane's commit, so at the committed HEAD the field
  exists and the suite compiles there too. The staged
  blob was rebuilt on the then-current HEAD before
  committing (an earlier blob, built on the pre-fu15/
  fu18 HEAD, would have reverted their lib.rs work —
  caught by re-extracting HEAD and comparing hashes,
  not by luck).
- The code commit (8a67794) is exact via a temporary
  index (the fu11 precedent): current HEAD's lib.rs
  plus this lane's two hunks — verified byte-identical
  to the gated worktree file (sha256 740996a1…) — the
  new test file, and the two signature sidecars. The
  shared index carried other lanes' staged residue
  throughout (its `MM` states are theirs); this lane
  neither used nor cleaned it.
