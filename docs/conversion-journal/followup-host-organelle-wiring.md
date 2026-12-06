# Follow-up — host ↔ organelle binding wiring

Post-Phase-12 follow-up 4 (closing the composition point named
by follow-up 3, `followup-organelle-binding.md`). Journal entry
in the §18 shape: what was open, what was built, what the tests
prove, what remains open.

## The open point

Follow-up 3 built `crates/civic-organelle` — the typed binding
between §6 `Capability` values and organelle-host grants — but
left the composition point open, in its own words:
"`Kernel::effective_capabilities` is private, so the binding
takes the principal's effective set as an input. Today the
callers who can supply it are those already holding the set."
Nobody in the running system gathered the set per request, so
no hosted request could actually invoke an organelle tool.
This follow-up closes that: the kernel read accessor, and the
civic-host wiring behind it.

## What was built

**1. The kernel accessor (civic-core, one visibility change).**
`Kernel::effective_capabilities` is now `pub`, with its doc
recording the discipline: it is the pipeline's own computation
exposed as a read — direct grants plus the capabilities of
every role on every active membership, suspended memberships
contributing nothing. It confers no authority: it creates
nothing, receipts nothing, widens nothing. The values it
returns are exactly the ones stage 4 of `execute` would test,
and any use of them still has to pass `Capability::permits` at
the use site — which is where the binding evaluates them.
No new logic exists in the kernel for this; the change is the
visibility of an existing, already-tested computation, plus
the doc that fences it.

**2. The host wiring (civic-host).** `Host::start_with_organelles`
links an organelle host and the deployment's declared tool
bindings at startup. The bindings are validated before the
deployment exists — `TypedBinding::new` checks every one
against the organelle host's live manifests (codon registered,
op exists, the manifest's required capability equals the
declared name, TTL ceiling non-zero) — and a misdeclaration
refuses startup as the new typed `HostError::ToolBinding`,
F-02's shape at the tools boundary. `Host::start` is
unchanged and delegates to the same body with no organelle
host linked; `HostConfig` is deliberately untouched, so the
sibling CLI lane's in-flight construction of it is unaffected
by this lane.

The route is `POST /t/{tenant}/tools/{codon}/{op}`, body
`{input, object_id?, subject?}`. The handler's order is the
boundary's usual fail-closed order: no linked bindings → 404
(no tools surface, as any undeclared route); tenant selection
exactly as the command route's (missing/ambiguous rendered as
the kernel's typed denials before anything is constructed);
body that is not a typed tool-call projection →
`Deny(SchemaInvalid)`; no resolvable principal →
`Deny(Unauthenticated)`. Then, under the kernel lock, the
handler gathers the caller's effective set through the new
accessor — a store failure there is a 503, never a guess —
releases the lock, and mints through `TypedBinding::invoke`.
Organelle execution never holds the kernel lock, and no
capability value crosses into the organelle host: only the
confined, single-use, audience-bound grant does, exactly as
follow-up 3 designed it.

The response convention is the crate's own: the verdict IS
the body. Success renders the binding's `ToolOutcome`
verbatim — output, caller, grant expiry, and the organelle
host's receipt id for exactly this call. Refusal renders the
`BindingDenial` verbatim — the typed `DenyKind`, the detail,
and the host receipt id when the refusal happened at the
organelle host (null for minting-stage refusals, where no
host call was made; the civic side owns those, as with
stage-1 kernel denials). Statuses are transport summaries:
200 executed; 403 minting-stage and host denials; 404
unknown tool; 502 host failure.

To carry this, `ToolBinding`, `DenyKind`, `BindingDenial`,
and `ToolOutcome` in civic-organelle gained serde derives —
the binding is declared-as-data by its own doc, and the
denial/outcome are now wire verdicts. The civic-organelle
crate doc's composition-point paragraph is updated to record
the closure.

## Tests (7 new, in crates/civic-host/tests/tools.rs)

Through the real host path — `Host::handle`, real bearer
credentials resolved through identity bindings, the tenant
created through the real command pipeline, the tool
capabilities provisioned as bootstrap grants (the deployment
standing every fixture's operator grant already has):

- `hosted_tool_call_executes_and_is_receipted_end_to_end` —
  alice's permitting capability executes; the organelle sees
  the input and the composed caller `civic/cute-city/alice`;
  the response's `host_receipt_id` names a receipt that is on
  the organelle host's chain, and the chain verifies.
- `expired_capability_is_a_typed_denial_and_never_calls` —
  dave's capability, expired before the request clock, is
  refused as `CapabilityExpired` with no host receipt id, and
  the organelle host's receipt count is byte-identical: a
  minting-stage refusal makes no organelle call.
- `mismatched_object_scope_is_a_typed_denial_and_matching_scope_executes` —
  erin's capability scoped to `doc-1` is refused
  `ObjectScopeMismatch` on `doc-2` (no host call) and executes
  on `doc-1`: the fence is the scope, not the person.
- `unauthenticated_tool_call_is_denied_by_the_kernel_verdict` —
  no credential renders `ExecutionOutcome::Denied(Unauthenticated)`,
  the kernel's own verdict type, and makes no organelle call.
- `unknown_tool_is_a_typed_404` — a permitted caller naming
  an undeclared op gets `UnknownTool`.
- `deployment_without_bindings_has_no_tools_surface` — the
  plain `Host::start` deployment answers the tools route 404.
- `misdeclared_binding_refuses_startup` — a binding naming a
  capability the manifest does not require refuses startup as
  `HostError::ToolBinding`.

## Gates

- `cargo test -p civic-host` on the shared tree, before the
  interference below landed: **19/19** — the 7 new tools tests
  plus the 9 hosted and 3 local tests, all passing with this
  lane's full change set compiled in.
- Full gates on the committed tree (commits `c02bf95` +
  `0a019a8`), exported clean to a scratch tree so no lane's
  uncommitted work is in the build: `cargo fmt --check`
  clean; `cargo clippy --workspace --all-targets -- -D
  warnings` clean; **`cargo test --workspace` 136 passed /
  0 failed** (35 test binaries; the 125 of follow-up 3's
  five-package count + these 7 + the tools/report binaries).
- NOT green, and not this lane's: during this lane's gate
  run, a further sibling lane (cross-tenant relationships)
  landed uncommitted edits across civic-core — `command.rs`,
  `id.rs`, `kernel.rs`, `lib.rs`, `mesh.rs`, `receipt.rs`,
  `store.rs`, `tenant.rs`, `verdict.rs` modified, new
  `relationships.rs` — and the shared tree's civic-core
  stopped compiling mid-edit (E0063: `Tenant` initializer at
  kernel.rs:1324 missing the lane's new `status` field;
  E0004: `required_capability` match at command.rs:637 not
  yet covering the lane's `DeclareRelationship` /
  `RevokeRelationship` variants). This lane did not touch
  those files or hunks, and did not fix them. Its one
  civic-core hunk — the accessor — was staged alone out of
  the shared file (`git apply --cached` on the single
  accessor hunk; the relationships lane's six other kernel.rs
  hunks remain uncommitted in the working tree, theirs to
  commit). The CLI lane's in-flight civic-tools state
  recorded by follow-ups 2/3 is likewise untouched:
  `HostConfig` was deliberately not extended, so their
  literal construction of it still compiles — on the
  committed tree above, civic-tools builds and its tests
  pass.

## Honest boundaries

- **Civic-side receipting of tool calls.** The end-to-end
  receipt link is the organelle host's chain: the response
  carries its receipt id, and minting-stage denials are typed
  in the response. Tool invocations do not append to the
  civic receipt chain — there is no tool-invocation command
  in the kernel's one pipeline, and this lane did not invent
  one. Whether tool calls should also land on the civic
  chain (a new command + receipt event, a §24 change) is a
  design question for a later pass, named here rather than
  smuggled in as a side effect of a wiring errand.
- **The two clocks** (carried from follow-up 3, unchanged):
  capability evaluation reads the request's civic `now`;
  the minted grant lives on the organelle host's wall clock,
  TTL-clamped in civic time. A deployment whose logical clock
  runs ahead of the wall clock can mint a grant that outlives
  its capability in wall time — bounded by the binding
  ceiling, single-use, and audience confinement.
- **Transport is Native.** The wiring constructs the binding
  with `Transport::Native` — organelles linked into the host
  process. A remote-transport deployment surface (which
  transport, configured where) is undesigned, not hidden.
- **ReadOnly tool ops** remain unbacked, as follow-up 3 left
  them: `permits` is the mutation predicate, and this wiring
  inherits the binding's boundary unchanged.

## Verdict on the open point

CLOSED. The composition point follow-up 3 named — "an
integration errand, not a contract blocker" — is done: the
kernel's effective-set computation is a read any composition
may use without gaining authority, and the hosted deployment
now gathers it per request and mints through the typed
binding, receipted end to end. Follow-up 3's revised verdict
stands and is now exercised by a running surface, not only
by the binding's own test harness.

Receipts: fu4-001 (ADAPTER_CREATED), fu4-002 (TEST_PASSED).
