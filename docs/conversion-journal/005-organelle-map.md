# 005 — Organelle Map (Phase 0, lane 4)

Date: 2026-11-24 (UTC). Actor: Phase 0 lane 4 (organelle inventory).
Mission refs: §15 (mapping before new code), §16 (mapping rows),
§17 (receipts: `conversion-ledger.jsonl`, events `orgmap-*`),
§24 (authority pipeline), §36 (claim discipline).

Method: read the code and manifests, not the summaries. Primary
sources: `~/workspace/organelles` (the organelle fabric workspace),
`~/workspace/proof-ledger` (receipt envelope + wsign),
`~/workspace/capability-registry/registry.jsonl` (capability states),
`~/workspace/longtail` (harvest sources), `~/ledger` (estate ledger),
`~/workspace/eventd`, `~/workspace/adhkey`. Named-type checks for
`CodonRegistry` and `AuthenticatedPrincipal` used `rg` fallback
(trufflepig indexing of the fabric workspace did not complete inside
this lane's window; the fallback is recorded here per the skill rule).

Capability states are kept distinct throughout: **advertised** (a doc
or catalog claims it) / **installed** (source present on disk) /
**reachable** (an interface answers) / **proven** (a recorded test or
live verification exists). This lane ran no builds (read-only brief);
"proven" below cites the estate's own recorded evidence, never a
fresh run by this lane.

## The headline

The estate already has a canonical organelle fabric, and it is the
one Civic OS must build on: **organelle-manifest + organelle-host**
in `~/workspace/organelles`. The host's call path *is* the §24
authority pipeline minus the LLM proposal layer (a client concern):
profile → codon → op → capability → schema → `handle()`, fail-closed,
with a content-addressed hash-chained receipt per action. Building a
second dispatcher, registry, receipt system, or authorization gate
for Civic OS would violate §15 outright. Of the 18 capability classes
in §15: **11 FITS, 7 ADAPTER** (in every ADAPTER case the substrate
exists and the gap is a Civic-side binding layer), **plus 3 genuinely
MISSING sub-pieces** (canonical
`AuthenticatedPrincipal`, mesh replication, conversation/messaging
beyond an outbox). Details per class below.

## Per-class map

### 1. ToolOrganelle — FITS

- **Owner:** `organelle-host` + `organelle-manifest`
  (`~/workspace/organelles/crates/`, 4,979 + 918 LOC).
- **Contract:** the surviving original is Zackary's `ToolOrganelle`
  trait (pt-organelle-core, from the repomix pack) — cited as ground
  truth in `~/workspace/organelles/README.md`. Its live canonical
  form is the host's `Organelle` trait (`Send + Sync`,
  `manifest()` + `handle(ctx, input)`), driven by
  `OrganelleManifest` schema v1: `name`, 2-char `codon`, `version`,
  `contracts[]` (op, description, JSON-Schema `input_schema`,
  per-op `mutation_class`, `required_capability`), `authority`,
  `transports[]` (native / unix_socket / mcp / rest),
  `receipt_policy` (content-addressed, sha256, chained — all three
  mandatory `const` in the JSON Schema).
- **Manifest validation is a security invariant, not a lint:** a
  manifest declaring Write/ExternalEffect without a capability is
  invalid (`validate_manifest_json`, org-001; 17 recorded tests).
- **State:** installed + reachable (four surfaces exist:
  `Host::call` native, `surface-unix`, `surface-mcp`,
  `surface-rest`); proven per the workspace's own record — 112
  tests, 0 failures, and the org-007 equivalence suite (19 scenarios
  × 4 transports, 76 assertions, zero cross-transport diffs). Not
  re-run by this lane.
- **Civic OS use:** every Civic capability is an organelle on this
  fabric. No new trait.

### 2. CodonRegistry — FITS (function), name absent

- **Owner:** `organelle-host`'s registry (`Host::register`,
  routes keyed by codon).
- **Contract:** codons are 2-char lowercase alphanumerics
  (`^[a-z0-9]{2}$` in the manifest schema). Resolution is captured
  once per invocation (`InvocationBinding`: manifest, version,
  granted capabilities, transport). Routing per codon is governed
  by `RoutePolicy::{Pinned, Latest, Split{v2_percent}}` with route
  history and rollback receipts.
- **Honesty note:** no type literally named `CodonRegistry` exists
  in the fabric or `longtail/rust` (rg, no hits). The function —
  a codon-keyed registry with version routing — is fully
  implemented in the host. Civic OS uses the host registry; it does
  not get to rename it into existence as a second registry.

### 3. identity — ADAPTER (substrate fits; canonical principal MISSING, see §3a)

- **Owners:** `ref-keystore` (codon `ks`, 856 LOC) and AdhKey
  (`~/workspace/adhkey`, separate repo, not a fabric crate).
- **Contracts:** `ref-keystore` is pt-keystore harvested by copy:
  an operator key hierarchy (MASTER / PERSONAL / VOID, Ed25519)
  encrypted at rest (XChaCha20-Poly1305, Argon2id KDF, entries
  AEAD-bound to role+pubkey, secrets zeroized on drop), API
  `Keystore::{create, from_json, sign, pubkey}`, plus Willow
  provenance tokens. AdhKey is a key-lifecycle protocol above any
  vault: `trait KeyStore { public_key, sign }`, with identity
  persistence across key loss/rotation as a normal state transition
  (`KEY-01 ACTIVE → LOST → recovery → KEY-02 ACTIVE`, identity
  unchanged).
- **Fit:** device/operator keys and key lifecycle are solved. What
  they model is *keys*, not *people*: neither yields Civic OS's
  `Person` + `IdentityBinding` + `AuthenticatedPrincipal` (§5).
  Adapter: Civic's identity layer binds Person ↔ keystore/AdhKey
  keys; the binding type is new Civic code, the key machinery is
  not.

### 3a. MISSING — canonical `AuthenticatedPrincipal`

`AuthenticatedPrincipal` occurs nowhere in the estate except
`civic-os/MISSION.md` itself (rg over organelles, longtail/rust,
civic-os). The host's `CallContext { caller: String,
capabilities: Vec<String> }` is the closest existing shape — an
authenticated caller name plus capability strings, established by
the host as sole grant issuer/verifier. Civic OS Phase 1 defines
`AuthenticatedPrincipal` (person_id, identity_assurance,
bound_tenant) as the adapter output every authn source (§5) must
produce, landing in `CallContext`. This is a new *type*, not a new
framework. Receipt `orgmap-missing-01`.

### 4. auth — ADAPTER

- **Owners:** `organelle-host` (grant authority), `surface-mcp`
  (transport-boundary authentication), `ref-credential-broker`
  (codon `cb`, 1,780 LOC).
- **Contracts:** the host is the *sole issuer/verifier of
  capability grants*; grants are unforgeable, bound to
  (caller, codon, op, version), and grant-confined — a nested
  organelle→organelle call intersects the caller's grants with the
  manifest's `granted_capabilities`, so a grant for X cannot be
  escalated to Y (`BoundaryDenial` is a typed outcome, covered by
  the receipt hash). `surface-mcp` authenticates at the transport
  boundary: a call carries ONLY a host-issued `grant` (plus an
  optional caller claim bound to the grant's subject); there is no
  unauthenticated path. `ref-credential-broker` enforces "secret
  values never cross the API boundary": callers name a
  `CredentialRef` (name + scope); `Broker::{execute_http, grant,
  redeem_http, revoke_grant, verify_presentation}`; every operation
  appends a `BrokerReceipt` that never carries the value.
- **Fit:** authorization-side auth (grants, scoped handles,
  presentation checks) FITS. Authentication *sources* (§5: local
  account, passkey/WebAuthn, OIDC, Clerk, GitHub, magic link, LAN,
  mesh) have **no implementations in the fabric** — they are
  adapters Civic OS writes against §3a's principal type. No second
  authorization system is needed or permitted (§15; the mission's
  own "NOT" list).

### 5. MutationClass — FITS

- **Owner:** `organelle-manifest`.
- **Contract:** `enum MutationClass { ReadOnly, Write,
  ExternalEffect }`, declared per-manifest (`Authority`) and
  overridable per-contract op. The host enforces it in the call
  path; manifest validation rejects Write/ExternalEffect without a
  required capability. `ref-kv-store` demonstrates the intended
  granularity: organelle-level default ReadOnly, `put`/`delete`
  escalated to Write with `kv.write` per-op.
- **Civic OS use:** §6's `Capability.mutation_class` maps onto this
  enum unchanged. (Civic capabilities are richer — scopes, expiry,
  constraints — but the mutation-class axis is this enum.)

### 6. Valence — FITS (two types; do not conflate)

- **Owners:** `organelle-manifest` (`Valence`) and
  `ref-ontology-terms` (codon `ot`, 854 LOC, `TernaryValence`).
- **Contracts:** manifest `Valence { Disproven, Candidate, Proven }`
  is a *declared* valence on an organelle's authority — what the
  organelle claims about itself (pure organelles declare Proven,
  `time-oracle` honestly declares Candidate). `TernaryValence`
  (−1/0/+1) is the canonical GO-50 ternary type the family's
  scattered valence enums converge on (pt-oracle's gate already
  re-exports it as its `Valence`). `organelle-typed` adds the third
  distinction the fabric insists on: `TypedOutcome` carries
  `ClaimTruth` and `PayloadProvenance` as *separate* fields —
  truth and provenance are never collapsed into one valence.
- **Civic OS use:** claim state on assertions uses `TernaryValence`
  / the typed-outcome split; declared organelle trust uses manifest
  `Valence`. Recording both under one name would repeat the exact
  confusion the fabric already paid to separate.

### 7. GO-50 — FITS

- **Owner:** `ref-ontology-terms` + `organelle-typed` (codon `ot`;
  GO-50 Phase 1 families F3/F5).
- **Contract:** the GO-50 core vocabulary — 50 terms (RECEIPT,
  LEDGER, CAS, ORACLE, …), each with definition, one of 8
  `TermType`s, parent hierarchy, default ternary valence — behind
  `trait OntologyStore { resolve, by_type, children, is_a,
  all_terms }`, with `InMemoryOntology::{bootstrap_core,
  load_from_json}`. `organelle-typed` embeds the board lock:
  `OntologyLock` / `LockRegistry` with `GO50_LOCK_SHA256` recorded
  in code. Fail-closed detail worth copying into Civic doctrine:
  DO-25/CO-25 have **no lock on record**, so the dispatcher
  *refuses* bindings for those ontologies rather than validating
  against an invented list.
- **Civic OS use:** §13's primitive vocabulary and §26's content
  types are declared against GO-50 locks, not invented per tenant.

### 8. kernel authorization — FITS

- **Owner:** `organelle-host` (the kernel), with `ref-policy-gate`
  (codon `pg`, 929 LOC) as the policy evaluator.
- **Contracts:** `Host::call` runs the fixed pipeline — caller/
  profile → codon resolution → op → capability check against the
  invocation binding → input-schema validation → `handle()` — and
  every outcome (allow, deny, reject, fail) is receipted with the
  granted capabilities and transport bound into the receipt hash.
  The host never holds its lock across `handle()`, so
  organelle→host callbacks cannot deadlock. `ref-policy-gate`
  evaluates ordered hard gates over caller-supplied policy *data*:
  `Policy` = ordered `Gate`s of `Predicate`s over named `Inputs`;
  output is an `Evaluation` with the complete trace (every gate,
  every predicate, actual vs threshold, outcome — including
  `NotEvaluated` entries for gates after the first failure) plus a
  sha256 over the canonical trace. It ships **no presets, no named
  groupings, no defaults** — the evaluator contributes comparison
  and conjunction semantics only (Zack's 2026-11-21 policy
  doctrine, which is also §7/§29's shape: tenants supply business
  policy; the kernel's existence is not configurable).
- **Fit:** §24's pipeline (schema → capability → policy → kernel →
  transaction → receipt) is this pair, composed. §7's typed
  `Allow / Deny(reason) / Unknown(reason)` verdict is an ADAPTER-
  thin composition: host `CallVerdict` + policy-gate `Evaluation`
  already carry the information; Civic Phase 1 defines the single
  verdict type over them rather than a new gate.

### 9. worker contracts — FITS

- **Owners:** `organelle-typed` (2,873 LOC) for typed contracts;
  `ref-contracts-vm` (codon `cv`, 1,293 LOC) + `ref-verified-context`
  (codon `vc`, 253 LOC) for predicate-gated execution.
- **Contracts:** `TypedOrganelle` = typed Input/Output per
  organelle, `TypedError`, `TypedOutcome`; `TypedAdapter` bridges
  typed organelles into the host's `Value`-based trait — erasure at
  the boundary, types inside — and every typed call funnels into
  the host membrane (no second dispatcher; the crate says so in its
  own docs). `ref-contracts-vm` is pt-contracts harvested by copy:
  a stack VM (~35 opcodes, no loops, fixed gas) whose
  `ExecutionContext.kernel_signature_valid` must be *earned* —
  `ref-verified-context::verified_context` sets it from a real
  Ed25519 verification against a keystore-held pubkey, and
  `sign_verdict`/`verify_signed_verdict` give gate verdicts signed,
  tamper-evident provenance.
- **Civic OS use:** §14's typed commands are typed contracts on
  this fabric. Automation principals (§8 of the mission) execute
  through the same contracts with declared capabilities — no magic
  cron authority exists in the fabric to accidentally inherit.

### 10. ledger — FITS

- **Owners:** `ref-ledger-append` (codon `la`, 277 LOC) on the
  fabric; `~/workspace/proof-ledger` (Rust `pl`) as the estate's
  hash-chained ledger implementation; `~/ledger/ledger.py` is the
  estate's operational log (Python glue — *not* a Civic component).
- **Contracts:** `ledger-append` appends one canonical-JSON line
  per entry to a JSONL file; op `append` is Write-class, requires
  `ledger.write`, and the write path is host-approved against
  declared write roots (no roots = deny; `..` and symlink escapes
  denied; the organelle writes only to the canonical path the host
  returns). The estate ledger's own rules (append-only, content-
  derived sha256 ids, 10 GB rotation refusal) are documented in
  `~/ledger/LEDGER-RULES.md`.
- **Civic OS use:** the conversion ledger (this project's own
  `conversion-ledger.jsonl`) and later the domain event log ride
  this pattern. A pure-Rust Civic OS does not depend on the Python
  estate ledger.

### 11. receipts — FITS (one documented seam)

- **Owners:** `organelle-host` (invocation receipts) and
  `~/workspace/proof-ledger` (`lucidota-receipt/1` envelope +
  `pl wsign`).
- **Contracts:** host `Receipt` — one per host action, content-
  addressed (`id` = sha256 over canonical JSON of all other
  fields), hash-chained (`prev`, `"GENESIS"` at the head),
  fsync'd durable log, `Host::verify_chain` re-verifies; kinds
  include Invocation, ProfileActivate/Rollback, RouteChange,
  Registration, Suspend, Checkpoint, Kill. Denials and failures
  are receipted too (`output_hash` carries `denied:<reason>` /
  `rejected:<reason>` / `failed:<code>`). The cross-boundary
  format is the envelope: fixed fields (`env: "lucidota-receipt/1"`,
  ts, actor, claim_id, status ∈ claimed/established/authorized,
  payload, payload_hash, prev_hash, seal) + required HS256 `sig`
  (fail-closed verify; canonical-JSON contract pinned, cross-impl
  vectors in `fixtures/envelope-vectors.json`). `pl wsign`
  (Ed25519 detached `.sig` + manifest) is capability-registry
  state **proven** (verified 2026-10-26).
- **Documented seam (not fudged):** host receipts are *not* yet
  `lucidota-receipt/1` envelopes — `ref-typed-commit`'s own docs
  name this as open gap EB-1.2 / GAP F3-G2. Inside one host, host
  receipts suffice (§34's chain is exactly this shape). Receipts
  crossing a trust boundary (mesh, §11) must be wrapped in the
  envelope — an adapter at the boundary, not a second receipt
  model. "New code MUST NOT invent a second envelope"
  (RECEIPT-ENVELOPE.md) is binding on Civic OS.

### 12. attestation — FITS

- **Owners:** `pl wsign` (Ed25519), `ref-typed-commit` (codon
  `tc`, 824 LOC), `ref-hash-seal` (codon `hs`, 164 LOC),
  `ref-verified-context` (signed verdicts, §9 above).
- **Contracts:** `ref-typed-commit` commits a JSON value under a
  key into an append-only, content-addressed, parent-linked log —
  commit record `{key, value_hash, parent, seq}`, `commit_id` =
  sha256 of canonical `{key, value_hash, parent}` (idempotent:
  same triple, same id, git-object semantics) — and attests it
  twofold: the host invocation receipt (durable) and the record's
  own recomputable id + parent linkage (`verify` recomputes;
  tampering fails). `hash-seal` seals/verifies any JSON value by
  sha256 over canonical JSON (ReadOnly, Proven — verification is
  recomputation).
- **Civic OS use:** §34's receipt-chain integrity proof and §17's
  conversion receipts use these primitives; nothing new required.

### 13. storage — ADAPTER

- **Owners:** `ref-kv-store` (codon `kv`, 217 LOC), `ref-graph-store`
  (codon `gs`, 1,634 LOC, SQLite backend), `ref-lease-queue`
  (codon `lq`, 2,442 LOC, SQLite backend), `ref-cf-storage`
  (codon `cs`, 2,132 LOC).
- **Contracts:** narrow stores, each behind its own trait surface —
  exactly §9's shape. `kv-store`: in-memory `get/list` ReadOnly,
  `put/delete` Write + `kv.write` (honest limitation, stated in its
  docs: values are lost on restart). `graph-store` and
  `lease-queue` each carry an in-memory backend and a SQLite
  backend behind a `Store` trait; lease-queue's SQLite CAS is a
  conditional UPDATE, atomic across processes sharing one file.
  `cf-storage` puts Cloudflare KV/D1/R2/Queues behind the same
  store shapes (`KvStore`, `D1Store`, `R2Store`, `QueueStore`) via
  REST or Workers bindings, credentials injected, never read from
  disk/env by the crate.
- **Fit:** backends exist for every §9 deployment (embedded local,
  SQLite LAN box, D1/R2 hosted). What does not exist: Civic's
  per-entity repository traits (`WorkOrderStore` with
  `commit(expected_revision, …)`) — those are Phase 1–4 Civic code
  written *over* these stores, with tenant context as a required
  parameter (§3: missing tenant = DENY is a Civic trait-level rule,
  enforced by there being no tenant-less constructor). Adapter,
  not new storage.

### 14. temporal graph — FITS

- **Owner:** `ref-graph-store` (codon `gs`).
- **Contract:** typed triple storage with traversal and temporal
  query. Every assertion carries ternary `State`
  (Proven/Claimed/Unknown), a provenance reference, and a validity
  interval (`valid_from_ms` inclusive, `valid_to_ms` exclusive,
  either side unbounded); temporal filtering takes query time `T`
  as an *input* (the store never reads a clock). No query shape
  returns a bare fact; Unknown is returned as Unknown, never
  dropped or promoted. Ids are sha256 of canonical content.
  Vocabulary aligned with typed-traits-v1
  (`~/workspace/coal-harbour-cute-city/typed-traits.json`); the
  store accepts any non-empty predicate, with closed-vocabulary
  enforcement composable via `ref-policy-gate`.
- **Civic OS use:** §13's Relationship, entity history, and the
  hypertimeline-facing projections ride this store unchanged.

### 15. synchronization — ADAPTER (local pieces fit; mesh replication MISSING)

- **Owners (pieces):** `eventd` (`~/workspace/eventd`),
  `ref-replay-registry` (codon `rr`, 1,283 LOC),
  `claim-reconciler` (codon `cr`, 1,685 LOC).
- **Contracts:** eventd is the estate's change-detection bus —
  newline-JSON stdio (`status/emit/reload/stop`), inotify file /
  ledger-tail / interval-change watches, outbox at
  `state/events.jsonl`; capability-registry state **proven**
  (restarted 2026-10-26, heartbeat advancing; watchdog-supervised).
  `ref-replay-registry` is a seen-seal registry: a seal is
  presented once and only once; replay is detected and reported
  with the original registration attached; retention is caller
  data with no baked defaults; eviction is an explicit `sweep`
  that reports what it evicted (generalized from the Exchange's
  production seal registry). `claim-reconciler` does deterministic
  claim/defeat reconciliation over an append-only event store
  (no delete, no overwrite; supersede-by-bypass preserves the
  original receipt).
- **⚠️ Security caveat, recorded not smoothed:** `claim-reconciler`
  carries an OPEN estate security warning (R3-V4;
  `~/workspace/organelles/MIGRATION-STATUS.md`): CR-1..CR-4 —
  grant-bound store handles raised the attack cost but the
  poisoning chain (self-service grants, self-asserted defeating
  probes, per-grant self-attestation refusal) was still live at
  last retest. Civic OS must not adopt claim-reconciler for §11/§12
  conflict handling until CR-1..CR-4 close; the *pattern*
  (append-only, supersede-don't-delete) is sound, this
  implementation's authority binding is not yet.
- **MISSING:** mesh replication itself — signed operation/event
  transmission with receiving-node validation (signature, tenant
  boundary, origin authority, revision ancestry, §11) — has no
  implementation in the estate. `~/workspace/reticulum-research` is
  research notes for the Reticulum-derived Rust protocol, not a
  crate. Phase 10 builds it on: host receipts (payload) +
  envelope (transport) + replay-registry (idempotence) +
  graph-store (ancestry). Receipt `orgmap-missing-02`.

### 16. messaging — ADAPTER (outbox fits; conversation MISSING)

- **Owner (piece):** `ref-notify` (codon `nt`, 207 LOC).
- **Contract:** queues a notification into a local outbox
  directory (one content-addressed JSON file per notification);
  ExternalEffect, requires `notify.send`. Honest contract: output
  says `queued`, never `sent` — delivery is a separate system the
  reference build does not claim. This is precisely §23's
  outbox/lease seam (no side effect before an idempotent claim).
- **MISSING:** Conversation / Message / Announcement /
  NotificationPreference (§13) have no organelle. The estate's
  Messenger/Instagram connectors are platform adapters, not a
  canonical messaging organelle, and §15 forbids promoting one
  into the role. Phase 6 builds messaging as Civic domain
  primitives over notify's outbox + lease-queue delivery claims.
  Receipt `orgmap-missing-03`.

### 17. object storage — ADAPTER

- **Owners:** `ref-file-cas` (codon `fc`, 248 LOC) locally;
  `ref-cf-storage` R2 face for hosted.
- **Contracts:** file-cas stores bytes under their sha256 id
  (`put` Write + `cas.write`; `get` ReadOnly); ids containing
  `..` or `/` refused; the store directory is host-approved
  against write roots, `put` fails closed outside them.
- **Fit gap:** CAS is content-addressed and tenant-blind. §23's
  "never put private uploads in public storage" and §3's tenant
  boundary require a Civic adapter layer: tenant-scoped object
  records (owner tenant, visibility, provenance) in a store,
  bytes in CAS/R2, access only through capability-checked
  commands. The bytes layer FITS; the tenancy/privacy layer is
  Civic Phase 5 code, not a new object store.

### 18. service health — ADAPTER

- **Owners:** `eventd` (heartbeat + status) and the capability
  registry (`~/workspace/capability-registry`, Rust, hash-chained
  JSONL store, CLI register/list/query/audit).
- **Contracts:** eventd answers `{"cmd":"status"}` with watches
  and uptime over stdio and writes a heartbeat file on a
  configurable interval; a watchdog hook restarts it after crashes
  (with a crash-loop guard that ledgers an incident instead of
  looping). The capability registry keeps
  advertised/installed/reachable/proven distinct per capability —
  a deployment backend that cannot provide an invariant cannot
  advertise the capability (§9) is a registry-level statement.
- **Fit:** no dedicated health *organelle* exists, and none is
  needed for the proving slice: Civic services report health the
  eventd way (heartbeat + status contract) and register capability
  state in the registry. Adapter = Civic's health endpoint speaks
  the existing status shape; inventing a health framework is
  exactly what §15 prohibits.

## What remains Unknown ( §36 discipline)

- Whether the fabric's recorded test state (112 tests, equivalence
  GREEN) still holds on today's tree — recorded, not re-run by this
  read-only lane. UNKNOWN until a build lane re-runs
  `cargo test --offline --workspace` in `~/workspace/organelles`.
- Whether `Host::call`'s capability strings can carry §6's full
  Capability shape (scopes, constraints, expiry) without a manifest
  v2 — the binding carries `Vec<String>` today; expiry/constraints
  may need to ride inside grant payloads. UNKNOWN until Phase 1
  attempts the mapping; it is the first real test of the
  conversion thesis.
- claim-reconciler CR-1..CR-4 closure state beyond the last
  recorded retest in MIGRATION-STATUS.md. UNKNOWN (treated as open;
  fail-closed posture).

## Reporter's notebook additions

- Interesting: the §24 authority pipeline is not a design Civic OS
  must invent — it is a description of `organelle-host`'s existing
  call path, stage for stage. The conversion's first phase is
  mostly *recognition*, not construction.
- Interesting: the fabric's honesty conventions (notify says
  `queued` never `sent`; time-oracle declares Candidate; kv-store
  states its volatility in its own docs) are the same discipline
  §20/§36 demand of the article. The culture predates the mission.
- Bad result: `AuthenticatedPrincipal` — the one type §5 makes
  canonical — exists nowhere. Three generations of key machinery
  (keystore, AdhKey, host grants) all stop one step short of
  *person*.
- Security: claim-reconciler's open R3-V4 findings are the map's
  most important entry. A mapping exercise that only reports fits
  would have handed Phase 10 a poisoned foundation.

## Receipts

21 events appended to `conversion-ledger.jsonl`: 18
`ORGANELLE_MATCHED` (one per §15 class; identity, auth, storage,
synchronization, messaging, object storage and service health
matched with `adapter_required: true`) and 3 `ORGANELLE_MISSING`
(`orgmap-missing-01` AuthenticatedPrincipal, `orgmap-missing-02`
mesh replication, `orgmap-missing-03` conversation/messaging).
