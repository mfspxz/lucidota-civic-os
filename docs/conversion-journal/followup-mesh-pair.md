# Follow-up — `civic mesh pair` and the mesh verbs (2026-11-24)

Lane: post-Phase-12 follow-up 9 (the §27 mesh surface).
Spec: `../../MISSION.md` §27 (+ §§11, 12, 26; Phase 10's
mesh model).
Read first: followup-cli.md (which named this surface NOT
built: "§27's `civic mesh pair …` is NOT built — pairing is
Phase 10 machinery behind a CLI verb"), phase-10-mesh.md.
Code: `crates/civic-tools/src/bin/civic.rs` (the `mesh`
verb group, in the existing CLI bin — no new bin, no new
crate). Tests: `crates/civic-tools/tests/mesh_pair.rs`,
end-to-end against the compiled binary and two real
`civic init` deployments. Conversion receipts:
`f9-001`…`f9-003` in `../../conversion-ledger.jsonl`.

## What was built

**`civic mesh enable [--node <name>]`** — provisions the
deployment's node signing identity: a 32-byte Ed25519 seed
from the OS RNG (the estate's `rand_core::OsRng`, the same
source as the CLI's credential tokens), written to
`mesh.json` in the deployment directory, mode 0600.
`mesh.json` is CLI bookkeeping of the deployment-secret
class — the kernel never reads it; the CLI derives the
`NodeIdentity` from it at bind time, exactly as it derives
principals from `config.json`. The node name defaults to
the tenant id; two deployments of one tenant must be given
distinct node names (node names name nodes, and a
collision surfaces as a self-pairing refusal, below).
Re-enable refuses (`AlreadyEnabled`) rather than
re-keying: a new key for an existing node name is a new
trust decision, and the operator makes it deliberately
(remove the file), never by re-running a verb.

**`civic mesh offer [--out <file>]`** — writes the
pairing artifact: a JSON declaration
`{kind: "civic-pairing/1", node, tenant, public_key,
address, signature}` where the signature is Ed25519 over
the canonical serialisation of the other five fields (the
`OpEnvelope::canonical_bytes` discipline). The address is
the deployment's configured bind address — §27's
"addresses", carried as declared reachability data. The
signature is the artifact's whole claim to belief: it
proves the artifact was issued by the holder of the
secret half of the very public key it declares, so a
pairing cannot declare a key its issuer does not hold,
and any edit after issuance invalidates it. The artifact
is public material (it exists to be carried), so it is
written with ordinary permissions, unlike the seed.

**`civic mesh pair --with <file>`** — imports a peer's
artifact and records the pairing. Refusals are typed, in
the import discipline's order of damningness, and every
refusal leaves the deployment untouched:

- `PairingWithSelf` — the artifact names this
  deployment's own node;
- `PairingTenantMismatch` — the artifact declares a peer
  for a tenant this deployment does not host (peer
  declarations are per-tenant; a local deployment hosts
  exactly one);
- `PairingSignatureInvalid` — the signature does not
  verify against the artifact's own declared key;
- `AlreadyPaired` — the node is already declared for this
  tenant with this key. **Convention chosen: typed
  refusal.** The kernel's bind is agree-or-refuse
  (identical declarations re-provision as a no-op), but
  the CLI's own standing convention is refusal —
  re-init refuses, re-invite refuses — and pair follows
  the surface it lives on. Nothing is written either way;
  the test proves the log byte-identical.
- `PeerDisagreement` — the node is already declared with
  a DIFFERENT key: the kernel's own named error for the
  same condition at bind.

The recording itself is provisioning through
`Kernel::bind_mesh` with the deployment's bootstrap
grants and node identity — the only path that writes peer
declarations, agree-or-refuse at the store, durable as a
`put_peer` record in the append log. On the brief's
"receipted": peer declarations in this codebase are
**deployment records, not chain receipts** — the same
standing as bootstrap grants and identity bindings
(Phase 8/10's design: trust decisions about a deployment
are recorded at bind, and the receipt chain is the
tenant's domain history, into which no deployment act is
written; `CreateTenant` is the boundary and it is not a
precedent — it is tenant provisioning, and pairing is
not). Inventing a receipted pairing command would mean a
new core command for a deployment act, against §11's
"do not build mesh-specific CRUD"; the lane records the
mapping instead of smuggling it. What the pairing does
get is the invite idiom's verification: after binding,
the CLI reopens the log and proves the declaration on
record equals the artifact's declaration — a pairing that
happened is provable from the log alone.

**`civic mesh export [--out <file>] [--after <seq>]` /
`civic mesh import --from <file>`** — the op exchange,
operator-carried as files, in the pairing artifact's
transport class. Export binds the kernel with the
deployment's identity and writes `Kernel::export_ops`'
signed operations as JSON (signing happens in the kernel,
at read time, over the committed op log — ops authored
through `civic serve`/`civic invite` are in the log
whether or not mesh was enabled when they executed; the
hook records every replicable execution and only export
needs the key). Import binds the same way and feeds each
operation to `Kernel::import_op` — Phase 10's independent
validation verbatim: idempotence, tenant boundary,
declared-peer check, signature, envelope coherence, then
re-execution through the one pipeline against this
node's own state. The CLI adds no validation of its own;
it prints each op's verdict (`Applied`,
`AlreadyRecorded`, `RejectedRemote(…)`, `Conflicted(…)`)
and a summary. Verdicts are data and exit 0; only an
`Unknown` outcome (infrastructure failure — nothing was
decided) fails the command, with the re-import remedy
named. `civic mesh peers` lists the declarations on
record for the tenant.

**Unpair/revoke: NOT built, because it does not exist.**
`PeerStore` is record-only (`get_peer`, `record_peer`,
`peers_in_tenant`) — the mesh has no peer-removal
concept, no tombstone, no revocation record. A
`mesh unpair` verb would have to invent store semantics
the kernel does not have, so the surface names its
absence instead: the unknown-verb error and this journal
both say so, and a test asserts `civic mesh unpair` is
refused as unknown. Removing a pairing today is removing
the deployment — the same deliberate-operator-act class
as re-init.

**`civic serve` does not mesh.** The host binds through
`Kernel::bind` (no identity, no peers — `HostConfig` has
no mesh fields, and follow-up 4's host work did not add
any). A served deployment authors ops into its log, and
the mesh verbs exchange them; a live mesh-aware serve is
a host change, named here as unbuilt rather than implied
by this lane.

## §18 questions

- **What did we encounter?** A verb group that was pure
  composition again — and one genuine gap the composition
  exposed: the CLI's deployments had no node identity at
  all. Phase 10's machinery assumed a deployment *has* a
  keypair (its tests provision seeds by hand); nothing in
  the shipped product surface ever minted one. `mesh
  enable` is that missing provisioning step, shaped like
  the CLI's existing secret material.
- **What assumption did the source make?** §27 assumes
  peers find each other ("civic mesh pair ..." with the
  transport left blank). The honest local-pals shape is
  the one this lane built: people carry files. No network
  transport is assumed, dialed, or implied — the
  artifact's address field is declared data, and the
  journal says nothing dials it.
- **Why is it domain-specific?** It isn't. The verbs know
  nodes, tenants, keys and operations — no tenant
  business. The one tenant-flavoured input is the
  deployment's own tenant id, read from its metadata.
- **What is the generic primitive?** None new in the
  core. At the surface: the signed pairing artifact — a
  self-certifying identity declaration, the pairing-time
  counterpart of Phase 10's signed operation.
- **Did an organelle already exist?** For every mechanism,
  yes: `bind_mesh` provisioning, `export_ops`,
  `import_op`, the store's peer records, the OS RNG. The
  only new cryptography-adjacent code is the artifact's
  sign/verify, which is `ed25519-dalek` called the same
  way `SignedOp::verify` calls it — hand-rolled crypto
  remains forbidden and none was written.
- **What code was actually necessary?** The `mesh` verb
  group in the existing bin (~470 lines incl. docs), one
  dependency line (`ed25519-dalek`, already a workspace
  dependency of the core), and 3 integration tests
  (~380 lines). Zero lines changed in civic-core,
  civic-store, civic-host, civic-project.
- **What failed?** Nothing in this lane's code: the three
  tests passed on their first run, and no defect of the
  lane's was caught and fixed because none fired. What
  failed around the lane, three times, was the shared
  tree: sibling follow-ups were mid-edit at each of this
  lane's first gate attempts — follow-up 5's `Tenant`
  status field landed before its kernel initializer
  (civic-core would not compile), a sibling's civic-store
  snapshot edit crossed serde_json's macro recursion
  limit, and follow-up 5's lifecycle tests referenced
  `UnarchiveTenant` variants not yet added. Each was
  proven exclusively the siblings' by package-scoped runs
  (`cargo test -p civic-tools` green throughout: clippy
  clean, cli 4/4, mesh_pair 3/3), none was touched by this
  lane, and the full workspace gates below ran green
  once the siblings landed their other halves. One
  staging hazard, handled: `Cargo.lock` carried three
  lanes' hunks; this lane staged only its own
  single-line hunk (the civic-tools entry gaining
  `ed25519-dalek`) via a filtered patch applied to the
  index, leaving the civic-host and civic-skin hunks in
  the worktree for their owners.
- **What did the tests prove?** 3 new tests in
  `crates/civic-tools/tests/mesh_pair.rs`, end-to-end
  against the compiled binary and two real `civic init`
  deployments of one tenant: `mesh_pairing_and_op_
  exchange_end_to_end` (enable both, offer both, pair
  both ways — declarations verified on record from each
  log alone; A's `civic invite` of Bob exports as one
  signed op and imports at B Applied, receipted
  `mesh_origin=node-a`, chain verifies; re-import returns
  `AlreadyRecorded` and appends nothing; B's founder
  authors a `CreatePlace` over B's served surface, which
  exports and imports at A Applied, receipted
  `mesh_origin=node-b`), `mesh_pair_refusals_are_typed_
  and_change_nothing` (self, tampered artifact,
  already-paired, same-name-different-key, and
  tenant-mismatch refusals — each with its typed name and
  the deployment log byte-identical around it),
  `mesh_verbs_require_enable_and_there_is_no_unpair`
  (export/peers/offer refuse `MeshNotEnabled` before
  enable; re-enable refuses `AlreadyEnabled` with
  `mesh.json` byte-identical; `mesh unpair` is an unknown
  verb). Workspace gates, run by this lane on the final
  tree (HEAD 9535db1 + this lane's code commit 459d3ec,
  sibling lanes' worktree state as it stood at gate time):
  `cargo fmt --check` clean, `cargo clippy --workspace
  --all-targets -- -D warnings` clean, `cargo test
  --workspace` **161/161** across every suite (129 at
  follow-up 2's close; the growth is the sibling
  follow-ups' tests — host/organelle wiring, civic-load,
  relationships, tenant lifecycle, invite repair — plus
  the 3 here).
- **What remains Unknown / unbuilt?** (a) No unpair /
  peer revocation — the mesh has no such concept (see
  above). (b) `civic serve` is not mesh-aware; exchange
  is by CLI verbs over carried files, and no live
  transport (sockets, Reticulum, anything) is built or
  implied. (c) The pairing artifact's address is declared,
  never verified — nothing proves the peer actually
  listens there; at this layer pals hand each other files
  and the address is for their own use. (d) Op-exchange
  cursors are the operator's: `--after` exists, but no
  per-peer sync state is tracked (Phase 10's posture
  vocabulary is per-entity, and the CLI keeps no second
  bookkeeping of what a given peer has been sent — exports
  are idempotent at import, so re-sending history is
  safe, merely wasteful). (e) A deployment's mesh identity
  and its host credentials are separate secret files
  (`mesh.json`, `config.json`) with separate rotations;
  nothing links them, by the same separation invite keeps
  between person records and bindings.

## §16 row — follow-up 9

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §27 | Mesh pairing between local deployments (the source has no local mesh surface; Phase 10 is the nearest analogue) | (source: none; target-side Phase 10 mesh in civic-core) | Peers discover and trust each other through infrastructure someone operates | A CLI projection over Phase 10: `mesh enable` provisions the node identity (seed as deployment secret); `mesh offer` issues a self-certifying signed pairing artifact; `mesh pair` verifies it (self / tenant / signature / record, typed refusals) and records the PeerDeclaration through `Kernel::bind_mesh`, verified from the log alone; `mesh export`/`import` exchange signed ops validated by `import_op`'s re-execution — the CLI adds no validation of its own | kernel bind_mesh provisioning, export_ops, import_op, PeerStore, rand_core — all pre-existing | no new adapter — the CLI composes the kernel in-process | no — zero core lines | ~470 (bin) + ~380 (tests) | mesh_pairing_and_op_exchange_end_to_end, mesh_pair_refusals_are_typed_and_change_nothing, mesh_verbs_require_enable_and_there_is_no_unpair | none of F-01…F-10; pairing-boundary refusals added — a pairing artifact cannot declare a key its issuer does not hold, cannot pair a node with itself, cannot cross tenants, and cannot re-key a declared peer | converted (§27 mesh surface stands: enable/offer/pair/peers/export/import; unpair named nonexistent in the mesh) | f9-001 |

reuse_percentage: UNKNOWN (not honestly computable; the
phase-level fact is that pairing and exchange cost zero
new mechanism — every moving part predates this lane; the
new code is identity provisioning, one signed file format,
and refusal discipline).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps).
commit_sha: `459d3ec` (code), this journal's commit.

## Post-commit note (same day, after the docs commit)

Commit `b1ca199` (this journal's commit) also carries the
follow-up 6 lane's code: `crates/civic-core/src/
command.rs`, `id.rs`, `relationships.rs`, `store.rs` and
`crates/civic-store/tests/relationships.rs`. That lane
had staged its work in the shared index between this
lane's `git status` check and its `git add`; the staged
set rode into the commit unexamined (the `--stat` output
and the commit were one command — the lane's error, not
the tool's). The content is byte-identical to what
follow-up 6 staged, its tests pass in this lane's
workspace run (relationships 6/6), and nothing was
rewritten or lost — but the attribution is wrong: those
files are follow-up 6's work under a follow-up 9 message.
Recorded here and in receipt `f9-004` rather than
rewritten: the ledger is append-only and so, in this
repo's discipline, is the history that carries it.
Follow-up 6's own journal should cite `b1ca199` as the
commit its code landed in.
