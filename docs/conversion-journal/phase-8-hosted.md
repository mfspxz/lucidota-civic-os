# Phase 8 — Hosted Multi-Tenant Deployment (2026-11-24)

Lane: Phase 8 (hosted multi-tenant deployment).
Spec: `../../MISSION.md` §§1, 3, 5, 23, 25, 28, 29, 31, 32
(Phase 8). Read first: 008-tenancy.md, 003-security-autopsy.md
(F-01, F-02), SECURITY_TRANSFORMATION.md (ST-01, ST-02,
ST-09), phase-7-content.md, REPORTERS_NOTEBOOK.md.
Code: `crates/civic-host/` (new crate: `src/lib.rs`,
`src/http.rs`, `src/main.rs`, `tests/hosted.rs`).
Commits: `e65f7e3` (crate), `e32af29` (fmt pass), `4a88a45`
(tests). Conversion receipts: `p8-001`…`p8-004` in
`../../conversion-ledger.jsonl`.

## What was built

A new crate, `civic-host`, that binds the existing kernel
behind a real HTTP surface. **Zero lines changed in
civic-core or civic-store.** The phase's whole claim is that
the deployment boundary needed nothing from the core: the
kernel's one pipeline, its read questions, its receipt
export, and Phase 1's identity types were sufficient as they
stood.

- **Transport is std-only** (`src/http.rs`, 178 lines):
  one request per connection, `Connection: close`,
  Content-Length bodies only, header/body size caps. The
  workspace's dependency list is unchanged (serde,
  serde_json, sha2, hex, one path dependency) — an HTTP
  framework would have been the largest dependency in the
  project to move bytes the kernel already typed. The
  transport parses and renders; it contains no routing, no
  authority, and no defaults.
- **The host is a client of the kernel, shaped like every
  other client (§25).** `POST /t/{tenant}/commands` takes a
  command's serde projection (§14: the transport projection
  of the typed contract), builds ONE `Request`, calls
  `Kernel::execute`, and renders the `ExecutionOutcome`
  verbatim as the response body — the HTTP status is a
  summary of the verdict, never a replacement for it.
  `GET /t/{tenant}/content/{id}` answers through the
  kernel's `published_content` read question; the host never
  touches the store for domain data. `GET /health` returns
  no tenant data and mutates nothing.
- **Tenant selection is explicit, and absence is typed.**
  Two selector sources: the `/t/{tenant}` path prefix, and
  the Host header against the deployment's route table.
  Both present and disagreeing => the host renders
  `Deny(AmbiguousTenant)`; neither present => it renders
  `Deny(MissingTenant)`. Both renderings happen BEFORE any
  `Request` exists, because no well-formed request can be
  constructed without a tenant — the host renders the
  kernel's own verdict type for a request that was never
  born (008 recorded why stage-1 denials cannot be
  receipted; at the boundary, this is where that fact
  becomes visible). A selector naming a tenant the kernel
  does not hold is NOT pre-judged: the request is built and
  the kernel itself denies `UnknownTenant` at stage 1.
  **There is no default tenant constant in the crate** — no
  fallback row in the route table, no first-tenant rule.
- **Authentication is the §5 adapter, and this crate is
  it.** A bearer credential (deployment configuration)
  names an `IdentityBinding` by (home tenant, binding id);
  resolution reads the binding through the tenant-fenced
  binding store and produces the canonical
  `AuthenticatedPrincipal`, bound to the binding's home
  tenant. The binding on record is the authority for who
  the principal is; the credential only names it, and the
  secret lives in deployment configuration — a binding
  never carries one (identity.rs). Resolution failure of
  any kind yields NO principal, never a stronger one.
- **Configuration fails closed at startup (F-02's shape,
  at the boundary).** `Host::start` validates the
  configuration's shape, provisions its identity bindings
  into the store (adapter provisioning — the same standing
  as bootstrap grants at `Kernel::bind`, and idempotent: a
  binding already on record must agree byte-for-byte),
  proves every credential resolves against the store as it
  now stands, and only then binds the kernel (which runs
  its own ST-02 capability checks). Zero credentials =>
  `HostError::NoAuthMaterial`; a credential naming an
  unprovisioned binding => `DanglingCredential`; duplicate
  tokens => `DuplicateCredential`; a config file missing
  the credentials field does not parse, so the binary exits
  before binding a socket. There is no degraded mode.
- **The receipt export is gated tighter than the method it
  wraps.** `GET /t/{tenant}/receipts` answers only a
  principal bound to the tenant it names.
  `Kernel::export_receipts` is tenant-filtered but not
  principal-gated (it is an operator surface); the host's
  gate decides who may ask, and it can only narrow.

## The two structural kills

**F-01 (unknown host silently became Glåüm).** The source's
failure was not host-based selection — it was the fallback
row: `DEFAULT_COMMUNITY_SLUG`, default `glaum`, a tenant
produced by absence. Here host selection survives (it is
genuinely how hosted tenants are addressed) but the table
is total over nothing: an unmapped Host is an *absent
selector*, and absent selectors deny. The kill is proven
three ways in `hosted.rs`:
`unknown_tenant_selector_is_kernel_denied_and_store_unchanged`
(a valid credential + well-formed command to a nonexistent
tenant => the kernel's own stage-1 `UnknownTenant`, store
digest byte-identical), `missing_and_ambiguous_selectors_
never_construct_a_command` (Missing/Ambiguous rendered
pre-Request, digest byte-identical, zero receipts), and
`host_header_alone_selects_the_tenant` (the table working
as intended when the host IS mapped). SECURITY_TRANSFORMATION
ST-01 gained a PHASE 8 EVIDENCE block; its state was already
PROVEN at kernel level and does not change — the invariant
now also holds at the deployment boundary, which is exactly
what the block says and no more.

**F-02 (missing config increased authority).** The source
selected authority by configuration presence: no JWT secret
=> the service-role key. Here configuration absence
narrows authority to zero, at two enforcement points with
the same shape: `Kernel::bind` refuses a store that cannot
fence (Phase 1), and `Host::start` refuses a configuration
that cannot authenticate (this phase) — neither is a check
inside a handler, both are refusals to exist in the wider
mode. `host_without_auth_material_refuses_to_start` proves
the startup half; `unauthenticated_requests_accept_zero_
mutations` proves the running half (no header and a garbage
token both arrive as NO principal and are denied
`Unauthenticated`, receipted, creating nothing — and the
legitimate founder command executes immediately afterward,
so the denials corrupted nothing). ST-02 and ST-09 gained
PHASE 8 EVIDENCE blocks on the same terms as ST-01.

## The §31 fixtures, over the wire

Deployments A (Cute City) and B (Neutral) stand as one
fixture configuration: one process, one kernel, one store,
both tenants' credentials, bindings, bootstrap grants, and
host routes in a single `HostConfig` — differing only in
configuration values, in one build, with no tenant-specific
code. Deployment C (Local Pals) is Phase 9 and D (Mesh
Pals) is Phase 10; this phase stands up the first two, as
briefed. `slice_over_http_two_tenants_identical_chains`
runs the §33 command stream — the same commands, ids, and
order as the in-process slice — through HTTP against both:
each tenant's receipt events equal the §34 chain exactly,
the two chains equal each other, the full chain verifies
(32 receipts), and each tenant's HTTP receipt export
verifies against the full chain with
`verify_tenant_export`. The Phase 1 proof, unchanged,
arriving over a socket: `host_serves_the_slice_entry_over_
a_real_socket` additionally drives a raw `TcpStream`
round-trip (health, tenant creation, the ghost-tenant
denial) so the proof is not only handler-deep.

**Isolation over HTTP (§28)** is
`cross_tenant_forgery_and_id_substitution_denied_over_http`
plus `published_content_reads_through_the_kernel_question_
over_http`: tenant A's founder credential under tenant B's
selector => stage-2 `PrincipalBoundElsewhere`, B's chain
gaining exactly one receipted denial; A's founder exporting
B's receipts => denied by the host gate before the kernel
method runs; B's own founder naming A's work order in B's
own tenant => `BoundaryViolation` naming A's boundary (ID
substitution, §28's named hostile test, now over the wire);
a published document read cross-tenant three ways —
Granted at home, `PrincipalBoundElsewhere` under the home
selector with foreign credentials, `BoundaryViolation`
under the foreign selector.

## §18 questions

- **What did we encounter?** A seam Phase 1 built and
  nobody had used: `IdentityBinding` and its store trait
  have existed since the first phase — with no producer
  (no command creates a binding) and no consumer (nothing
  resolved one). The type and the tenant-fenced store
  surface were written against §5's shape in Phase 1, and
  the adapter that finally arrived in Phase 8 fit them
  without a single core change. Also: the deployment
  boundary is the first place 008's "stage-1 denials cannot
  be receipted" stops being an internal fact — a missing-
  tenant request over HTTP dies before a chain exists to
  record it on, and the honest rendering of that is the
  verdict type itself, produced by the transport.
- **What assumption did the source make?** That a request
  without a resolvable tenant is a request for the default
  community, and that authority can be selected by whether
  configuration is present. Both are the same assumption
  wearing two hats: absence means something convenient.
  Here absence means a denial or a refusal to start.
- **Why is it domain-specific?** It isn't — that is the
  phase's finding. Hosted serving turned out to contain no
  domain assumptions at all once tenancy and identity were
  typed: selection, authentication, and verdict rendering
  are deployment mechanics, and the two reference tenants
  exercise them identically.
- **What is the generic primitive?** No new core primitive.
  The new component is the §5 identity adapter for hosted
  deployments (credential -> binding -> principal), which
  lives outside the kernel by design, plus a transport.
  The phase added a crate and changed zero core lines.
- **Did an organelle already exist?** Yes — everything the
  phase needed: the kernel pipeline and its verdict types,
  the read questions, the receipt export, the binding
  store, `Kernel::bind`'s capability checks. The organelle
  map (005 §3) graded identity an ADAPTER; this crate is
  that adapter for the hosted form. Organelle leverage is
  recorded qualitatively: the deployment boundary is 740
  new lines wrapped around an unmodified core.
- **What code was actually necessary?** 740 new src lines
  + 990 test lines, all in the new crate: `lib.rs` 502
  (config, startup validation, provisioning, resolution,
  routing, verdict rendering, server loop), `http.rs` 178
  (std-only HTTP/1.1), `main.rs` 60 (the binary),
  `tests/hosted.rs` 990 (fixtures + 9 tests). Workspace
  `Cargo.toml` gained one member line; `Cargo.lock` the
  new crate. civic-core and civic-store: 0 lines.
- **What failed?** Two compile-time findings, both caught
  by `cargo check` before any test ran: the threaded
  server requires the store to be `Send + 'static`, so
  `Host` carries that bound (the estate's stores are plain
  data and satisfy it trivially; a store that could not
  cross threads now cannot be hosted, which is the correct
  direction for the constraint to face). One fixture
  defect, mine, caught on review before the first run: the
  ghost-tenant test initially presented a token derived
  from the ghost spec — a credential that does not exist —
  which would have produced the same denial for the wrong
  reason (unauthenticated principal instead of a valid one
  reaching stage 1); fixed to present the operator's real
  credential, so the denial on record is the kernel's
  stage-1 verdict and nothing else. All 9 tests then passed
  on their first full run; stated plainly.
- **What did the tests prove?** 9 new tests, workspace
  75/75 (66 baseline + 9), `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings`
  clean, all run by this lane; cargo test output sha256
  `12bda6f951a956e3a5d2e22e8e13ae779e4fe5441649c0366c4881741b7d3082`.
  Named: the two-tenant slice over HTTP with identical
  chains and verifying exports; unknown-tenant denial with
  byte-identical store; missing/ambiguous selectors
  constructing nothing; host-header selection; startup
  refusal without auth material (four config shapes);
  zero mutations accepted unauthenticated; cross-tenant
  forgery, receipt-gate denial, and ID substitution;
  published-content reads through the kernel question,
  three cross-tenant ways; a real-socket round-trip.
- **What remains Unknown?** (a) TLS: the host speaks plain
  HTTP. A production hosted deployment terminates TLS at a
  proxy (the estate's existing shape) or a future adapter;
  not built, not claimed. (b) Credentials are static
  deployment secrets: rotation is a config change and a
  restart, revocation likewise; there is no session
  machinery and no credential expiry at this layer (the
  capability layer below has expiry; the transport does
  not). (c) Throughput is UNKNOWN and unmeasured: the host
  serialises every request through one kernel lock — the
  Phases 2–7 single-kernel boundary with a network cable.
  Multi-kernel service is Phase 10's question. (d) The
  receipts-export gate is a host transport rule, not a
  kernel read question: if a future client needs export
  authorization inside the kernel, that question is
  undesigned — named, not smuggled in as a host precedent.
  (e) The binary wires `MemoryStore`; `Host` is generic
  over the repository and the append-log adapter satisfies
  its bounds, but host-over-append-log is untested —
  Phase 9's local deployment is where that combination
  gets its proof. (f) Host-header selection trusts the
  Host header as delivered; behind a proxy, that is the
  proxy's assertion. The path selector is the unambiguous
  one and needs no such trust.

## §16 rows — Phase 8

This phase converts no autopsy feature; it converts the
deployment FORM the source's features ran in. source_LOC is
UNKNOWN (the source repo is dark; Phase 0 census).
target_reused_LOC is the unmodified core the boundary runs
on, not honestly separable per row; target_new_LOC is the
phase total (740 src lines) shared by both rows.

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| D-A | Hosted serving, tenant A (Glåüm-shaped community, host-resolved) | `lib/community.ts`; `lib/tenant-token.ts`; migrations 074–076 | Host resolves to a community with a fallback default; scoped authority falls back to service-role when its secret is absent | Hosted deployment of the SAME core: explicit tenant selection, §5 adapter authentication, kernel verdicts rendered verbatim (fixture: Cute City tenant) | kernel pipeline + binding store + receipt export (all pre-existing) | yes — this crate IS the hosted adapter (005 §3) | no (0 core lines) | ~740 (shared with D-B) | slice_over_http_two_tenants_identical_chains, host_header_alone_selects_the_tenant, unknown_tenant_selector_is_kernel_denied_and_store_unchanged, missing_and_ambiguous_selectors_never_construct_a_command, host_without_auth_material_refuses_to_start, unauthenticated_requests_accept_zero_mutations, cross_tenant_forgery_and_id_substitution_denied_over_http, published_content_reads_through_the_kernel_question_over_http, host_serves_the_slice_entry_over_a_real_socket | F-01 + F-02 at the deployment boundary (ST-01/ST-02/ST-09 PHASE 8 EVIDENCE; states already PROVEN at kernel level, unchanged) | converted (§31 Deployment A stood up as a fixture; §33 slice over HTTP, chain identical to Phase 1) | p8-001 |
| D-B | Hosted serving, tenant B (a second community on the same deployment) | (same source surface — the source's multi-community serving) | A second tenant is a second configuration of the same app, with the same fallbacks | The same HostConfig serving a second tenant with no code difference (fixture: Neutral tenant) | (same) | no (the D-A adapter serves both) | no | 0 beyond D-A | (shared with D-A: the slice test runs both tenants through one host and asserts identical chains; isolation tests are two-tenant by construction) | F-01 + F-02 (shared with D-A) | converted (§31 Deployment B stood up as a fixture in the SAME process/build as A) | p8-001 |

reuse_percentage: UNKNOWN per row (not honestly computable;
the phase-level fact is that the boundary is 740 new lines
around an unmodified core, and the §33 proof that cost a
kernel in Phase 1 cost only a command stream here).
time_started / time_completed: 2026-11-24, this lane's
session (see ledger receipt timestamps). commit_sha:
`e65f7e3`, `e32af29`, `4a88a45`.
