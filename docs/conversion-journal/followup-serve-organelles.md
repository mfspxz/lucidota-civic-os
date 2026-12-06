# Follow-up — serve organelles: the configuration source (2026-11-24)

**Question (follow-up 19's named remainder).** Follow-up 19 built and proved
`Host::start_with_organelles_and_mesh`, but `civic serve` had no organelle
configuration source, so the combined opening had no second consumer: the only
way to open a served deployment with tools was a test process. What is the
smallest honest configuration source, in the idiom follow-ups 9 and 14
established for `mesh.json`?

**Answer.** A deployment-side `organelles.json` beside `mesh.json` and
`config.json`, declaring the deployment's **tool bindings** — the binding
layer's own data shape (`ToolBinding` is serde data: codon, op, action,
object type, host capability, max TTL) — plus the deployment's **write
roots** for the organelle host. The CLI registers the shipped reference
organelles the bindings name and validates every binding through the
existing `TypedBinding` path inside host startup, before the socket opens.
No file → follow-up 14's openings, byte-identical. File + mesh → follow-up
19's combined opening gets its second consumer.

## What shipped (commit `82a880e`)

- `crates/civic-tools/src/bin/civic.rs` (+167 lines, the only code file):
  - `OrganellesMeta` / `read_organelles` — mesh.json's idiom verbatim in
    shape: a version pin (`UnsupportedVersion` on anything but 1), the same
    "present but unreadable / not valid JSON" refusal strings. One
    deliberate difference: **no secret material** — mesh.json carries the
    node signing key because a mesh node must sign; an organelle binding
    signs nothing, so the file holds declarations only.
  - `build_organelle_host` — registers exactly the codons the bindings
    name, once each, from the shipped registry; approves the file's write
    roots through `OrganelleHost::set_write_roots` (its canonicalisation
    and existence checks are the validation; an unusable root refuses the
    start with the host's own error). A codon the binary does not ship
    refuses the start typed — `OrganelleNotShipped` — naming the codon and
    the shipped set, rather than silently dropping the binding.
  - `cmd_serve` is now a four-way match over (mesh?, organelles?):
    combined → `start_with_organelles_and_mesh`; organelles-only →
    `start_with_organelles`; mesh-only and plain are follow-up 14's arms
    unchanged. A torn `organelles.json` refuses the start exactly as a torn
    `mesh.json` does; bindings themselves are *not* validated in the CLI —
    that is `TypedBinding::new`'s work in host startup, and its refusal
    surfaces as `HostError::ToolBinding`, the same typed path follow-up 3's
    tests pin.
- The shipped registry (`la`, `kv`): the estate's real reference
  organelles, chosen by a deliberate line — **purely local,
  self-contained, no network, no credentials** — so a served deployment
  gains tools without gaining a new trust surface. `la` is
  `ref-ledger-append` (its manifest requires `ledger.write` — note: *not*
  follow-up 4's test-fixture capability `ledger.append`; the real
  organelle's own declaration governs), `kv` is `ref-kv-store` (`kv.put` /
  `kv.delete` require `kv.write`; `kv.get` / `kv.list` require none).
  Everything else in `~/workspace/organelles/crates/ref-*` stays unshipped
  until a deployment design names it.
- Write roots are **default-deny** because the host's are: with no roots
  approved, a write op is denied at the host and receipted there. `la`
  writes only through approved roots, and the file's roots are resolved
  relative to the deployment directory, so a deployment is relocatable.
- What did *not* change: zero lines in civic-core, civic-store,
  civic-host, civic-project, civic-organelle, organelle-host, and the
  estate's organelle crates. Workspace manifests gain the two path
  dependencies (`Cargo.lock`: +24 lines, the two package entries and
  civic-tools' new edges — nothing else).

## The proof (`crates/civic-tools/tests/serve_organelles.rs`, 2 tests)

Real `civic` processes over raw HTTP, follow-up 14's harness shape:

- `served_deployment_with_organelles_answers_tool_calls_and_imports_mesh_ops`
  — A and B paired by invitation; both configured identically
  (la + kv bindings, `write_roots: ["."]`, founder tool grants in
  `config.json`'s `bootstrap_grants` — deployment configuration, no CLI
  verb invented). On the one deployment A: `la.append` answers 200 under a
  live grant, exactly one line lands in the deployment's ledger file;
  `kv.put` answers 200; **A's civic receipt chain is byte-identical after
  both tool calls** (tool executions receipt in the host's own store,
  never as civic domain events). The same A exports its signed invite op;
  B imports it — **Applied**, B's chain grows by **exactly one** receipt
  naming `mesh_origin=node-a`; B's own `kv.put` answers 200 under B's
  grant.
- `organelles_surface_absent_without_file_and_refusals_are_typed` — no
  file: serve starts, tools route 404, mesh export 404 (follow-up 14's
  pinned shapes hold). Empty bindings: serve starts, tools 404. Torn
  file: refuses, file untouched. Unshipped codon `zz`: refuses
  `OrganelleNotShipped`. A binding misdeclaring `la`'s capability as
  `ledger.append`: refuses `ToolBinding`. Write root naming a nonexistent
  directory: refuses `cannot approve write roots`.

**Gates** — clean export of HEAD `9c9b41c` plus this lane's five files
(the worktree carries sibling lanes' uncommitted work; the export's
`civic.rs` sha256 `7967db13…` is the signed worktree file byte for byte):
`cargo metadata --locked` exit 0 (the lock carries exactly this change),
`cargo fmt --check` clean, `cargo clippy --workspace --all-targets --
-D warnings` clean, `cargo test --workspace` **193/193 across 52 suites**.
(HEAD has since gained follow-up 20's harness-only commits; they touch
none of these files, and follow-up 20's own export gate read 186/186 on
the same base.)

## What failed, kept

- The E2E's first `la.append` was denied by the host — `write denied:
  path must not contain ..` — **with a host receipt id**: the host's write
  policy was right and the *fixture* was wrong (it addressed the ledger
  file through a scratch path containing `..`). The fixture now
  canonicalises the deployment directory first. The denial being receipted
  is the design working; the episode is recorded in the test's own
  comment.
- The export gate's first two test-phase attempts died on the VM's write
  layer (`rustc-LLVM ERROR: IO failure on output stream: Operation not
  permitted` compiling an unrelated bin; content-verified probes showed
  new-file writes failing estate-wide while appends succeeded — the
  documented overlay flake). The phase was re-run after writes recovered
  and passed in full; the failed attempts are in this lane's gate log,
  not edited away.
- Bootstrap grants re-record at every serve start (the host's `bind`
  re-runs follow-up 2's bootstrap; `add_grant` does not deduplicate).
  That is the standing Phase 9 behaviour every CLI verb already
  exercises, not something this follow-up introduced; organelle
  configuration changes none of it — serve provisions nothing into domain
  state, and the E2E's exact chain accounting is taken across tool calls
  and the import, after the starts.

## §18 answers for this slice

- **§18.1–18.4 (tenancy, authority, organelles):** the configuration is
  deployment-side, like `mesh.json` and `config.json`: it names bindings
  and roots for *this* deployment and provisions nothing into any tenant's
  domain state. Bindings are validated by the same `TypedBinding` path as
  every other consumer; authority to invoke still comes only from grants
  (the founder's tool grants ride `config.json`'s bootstrap, as before).
  Nothing here widens a grant, a capability, or a tenant boundary.
- **What remains unbuilt, named:** organelles beyond `la`/`kv` — the
  network- and credential-carrying reference organelles are a
  deployment-design question (what may a served process reach?), not a
  registry edit. No CLI verb writes `organelles.json`; operators author
  it, as they author `config.json`'s grants. The sync loop follow-up 14
  named is still unbuilt. §35 is untouched by this slice: the combined
  opening's second consumer is an existence proof for a configuration
  source, and no claim's state changes on it.

## §16 row

| receipt_id | phase | item | verdict |
|---|---|---|---|
| f21-001 | Follow-up 21 | `organelles.json` configuration source: CLI loads bindings + write roots, registers shipped `la`/`kv`, combined and organelles-only serve openings; torn/unshipped/misdeclared/unrootable configs refuse typed | PROVEN (commit `82a880e`; E2E 2/2 in-suite, workspace 193/193 on clean export) |
