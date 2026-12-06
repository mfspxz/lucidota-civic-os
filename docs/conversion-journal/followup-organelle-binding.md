# Follow-up — organelle-host typed-capability binding

Post-Phase-12 follow-up 3 of 3 (the Phase 12 open-items list:
"organelle-host typed-capability binding"). Journal entry in the
§18 shape: what was attempted, what the contracts actually say,
what was built, what the tests prove, what remains open.

## The question

REPORTERS_NOTEBOOK, Phase 1, recorded the conversion's worst
reuse result: organelle-host could not absorb the §24 pipeline
because its grants are capability *strings* (`Vec<String>` in the
invocation binding), §6 capabilities are scoped, expiring,
constraint-carrying values, and encoding them as strings would
repeat the stringly-typed move §14 forbids. The pipeline stayed
~1,400 native kernel lines. The notebook's open question, verbatim:
"Whether the host's grant payload can grow typed capabilities
without a manifest v2 (005's open question). Phase 1 routed around
it."

## What the host contract actually says (evidence)

Read in full this session: `organelles/crates/organelle-host/src/
authority.rs` (408 lines) and the grant/call surface of `src/lib.rs`.

- The grant is NOT a bare string at the boundary that matters. It
  is an HMAC-SHA256-signed structured payload (authority.rs,
  `GrantPayload`): `{v, sub, caps, iat, exp, jti, single_use, aud}`
  — caller identity, capability names, issued/expiry, a replay id,
  single-use semantics, and an audience binding to ONE codon.
- `Host::call_with_grant` derives the `CallContext` ONLY from a
  verified grant; caller-supplied capability claims are never read.
  Grant failures are Denied verdicts WITH receipts.
- `Host::issue_single_use_scoped_grant` mints the maximally
  confined form: one presentation, to one organelle.
- Manifests declare authority per op: `authority_for(op)` returns
  `(MutationClass, Option<&str> required_capability)` — the
  required capability is a NAME the organelle asks for.
- Every call, including denials, lands on the host's hash-chained
  receipt log (org-010); `Host::verify_chain` checks it.

So the Phase 1 framing was half right and half stale. Right: the
pipeline cannot move into the host — nothing in this follow-up
changes that verdict, and nothing here tries to. Stale: "grants are
strings" describes the payload's `caps` field in isolation. The
payload as a whole is a signed, expiring, audience-bound record —
the typed carrier Phase 1 wished for already exists; what was
missing is the layer that decides, from civic values, what may be
minted into it.

## The design rule

**Names are identifiers; values are evaluated, never encoded.**

A §6 `Capability` decomposes into (a) a name-shaped part — the
action, matched against the name the manifest requires — and
(b) value-shaped parts: object scope, subject scope, tenant scope,
expiry, mutation class, constraints. Part (b) is never serialised
into the grant. It is evaluated by the kernel's own predicate,
`Capability::permits`, against the concrete invocation
(`CapabilityRequest`), at minting time, in this crate. Only a
permitting capability mints, and what crosses is the residual,
confined by the grant's native fences:

- tenant-bound — grant subject is `civic/{tenant}/{person}`,
  composed from the typed ids; a capability scoped to another
  tenant never permits, so it never mints (ST-07's shape).
- scoped — audience-bound to the one codon; presentation to any
  other organelle is a receipted host denial.
- expiring — grant TTL = min(capability's remaining lifetime,
  binding ceiling), so host authority never outlives the civic
  capability that justified it.
- single-use — replay is a receipted host denial.
- receipted — the outcome carries the host receipt id bound to
  exactly this invocation; the host chain verifies.

Construction is fail-closed (the ST-02 shape): `TypedBinding::new`
validates every declared binding against the host's live manifests
— codon registered, op exists, manifest's required capability
equals the binding's declared name, TTL ceiling non-zero — and
refuses to exist on any mismatch.

## What was built

New crate `crates/civic-organelle` (471 src + 368 test lines):
`ToolBinding` (declared binding data, World-Pack species),
`ToolRequest`, `TypedBinding::{mint_grant, invoke}`, typed
`BindingDenial` (11 kinds; minting-stage refusals carry no host
receipt id because no host call was made — the civic caller's chain
owns those, as with stage-1 kernel denials), and a `diagnose`
walker that mirrors `permits`' check order to name the refusal.
Zero lines changed in civic-core, civic-store, civic-host,
civic-project, or the organelles tree. The one workspace edit is
the member list + a path dependency on organelle-host (the same
shape as the existing organelle-manifest dependency).

## Tests (11, all passing; names are the claims)

- `invoke_executes_and_the_host_chain_verifies` — happy path; the
  organelle sees caller `civic/cute-city/person-1`; the outcome's
  receipt id is on the host chain; the chain verifies.
- `expired_capability_never_mints_and_never_calls` — host receipt
  count byte-identical after refusal.
- `wrong_tenant_capability_is_tenant_mismatch`,
  `principal_bound_elsewhere_is_denied`.
- `specific_object_scope_is_enforced_both_ways`,
  `self_only_subject_scope_is_enforced`.
- `readonly_capability_cannot_back_a_mutation`.
- `no_capability_for_the_action_is_a_typed_denial` (+ UnknownTool).
- `minted_grant_is_single_use_and_audience_confined` — first
  presentation executes; replay denied; a grant minted for codon
  `la` presented to `kv` denied on audience; chain still verifies
  (denials are receipted).
- `grant_ttl_is_clamped_to_the_capability_lifetime` — the token's
  own decoded payload proves exp−iat ≤ 30 under a 30s capability,
  ≤ 60 (binding ceiling) under an unexpiring one; payload carries
  `aud`, `single_use: true`, and exactly the one required cap name.
- `construction_rejects_a_misdeclared_binding` — wrong capability
  name and unregistered codon both refuse at bind time.

## Gates, with the boundary stated plainly

- `cargo test -p civic-organelle`: 11/11.
- `cargo test` over civic-core + civic-store + civic-host +
  civic-project + civic-organelle: **125 passed / 0 failed** (the
  114 Phase-12 baseline + these 11).
- `cargo clippy -p civic-organelle --all-targets -- -D warnings`:
  clean. Same for the other four packages above.
- `cargo fmt --check -p civic-organelle`: clean.
- NOT clean, and not this lane's: workspace-wide fmt/clippy/test
  currently trip on the sibling CLI lane's in-flight files
  (`crates/civic-tools/src/bin/civic.rs`, `tests/cli.rs` —
  unformatted; one clippy `clone_on_copy`; one failing test,
  `init_produces_a_deployment_that_serves_the_slice`, panicking
  "credential exists" at cli.rs:84). Those files belong to
  follow-up 2, still in flight; this lane did not touch them, and
  civic-tools does not depend on civic-organelle. The workspace
  gates return to green when that lane runs its own fmt/test pass,
  as every phase lane did.

## Honest boundaries

- **Composition point.** `Kernel::effective_capabilities` is
  private, so the binding takes the principal's effective set as an
  input. Today the callers who can supply it are those already
  holding the set (role definitions, deployment bootstrap grants).
  Wiring civic-host to gather the set per request wants either a
  kernel accessor or a store-level composition — a small, named,
  future change, deliberately not smuggled into civic-core here
  (two sibling lanes have uncommitted edits in kernel.rs).
- **Two clocks.** Capability evaluation uses civic logical time
  (caller-supplied `now`, the core never reads a clock); the host
  grant lives on the host's wall clock. The TTL clamp is computed
  in civic time; if a deployment's logical clock runs ahead of the
  wall clock, a grant could outlive the capability in wall time —
  bounded by the binding ceiling, single-use, and audience. Named,
  not hidden; deployments that care set the ceiling low.
- **ReadOnly tool ops.** `Capability::permits` is the mutation
  predicate (Phase 5's notebook entry: one capability, two
  questions). This binding therefore backs mutating ops; a ReadOnly
  op would need the read-side predicate composed the way Phase 5's
  read questions compose it. Unbuilt, by the same reasoning as
  Phase 5's: don't force one predicate to answer both questions.
- **Nested calls.** Organelle→organelle calls under a binding
  invocation inherit the host's own grant-domain confinement
  (intersection of manifest grants and grant caps) — the host's
  mechanism, exercised by its own test suite, not re-proven here.

## Verdict on the Phase 1 bad result

REVISED, in part. "The host cannot absorb the pipeline" stands —
the pipeline is native and stays native. "Host grants are strings,
so typed capabilities cannot cross" falls: the signed payload was
already a typed carrier for identity, expiry, audience and replay,
and with the evaluation kept on the civic side, scoped, expiring,
tenant-bound civic capabilities now cross it without a single
scope or constraint being encoded into a string, and without a
manifest v2. The remaining gap is the composition point above —
an integration errand, not a contract blocker.

Receipts: fu3-001 (ADAPTER_CREATED), fu3-002 (TEST_PASSED).
Code commit: 5ba28dc.
