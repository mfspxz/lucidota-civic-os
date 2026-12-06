# Follow-up 16 — the two-clocks pin (grant TTL bound)

Post-Phase-12 follow-up 16, discharging the open item carried
since follow-up 3 (`followup-organelle-binding.md`, "Two
clocks") and repeated unchanged by follow-up 4
(`followup-host-organelle-wiring.md`): civic's logical clock
and the organelle host's wall clock both touch grant TTLs, and
which clock governs a hosted grant's expiry was never pinned.

## What the code actually does (investigated, not assumed)

| Moment | Governing clock | Code |
|---|---|---|
| Capability expiry at mint | civic logical (`req.now`, caller-supplied; the core never reads a clock) | `Capability::permits` + `diagnose`, crates/civic-organelle/src/lib.rs |
| TTL length | civic logical duration: `min(cap.expiry − req.now, binding.max_ttl_secs)` | lib.rs, `mint_grant` |
| Token `iat`/`exp` stamp | host wall: `iat = unix_now()`, `exp = iat + ttl` | organelle-host `GrantAuthority::mint` (authority.rs) |
| Expiry verdict at call | host wall only: `exp <= unix_now()` → Expired | organelle-host `GrantAuthority::verify` |
| `MintedGrant.expires_at` as reported | **a second, independent wall read in the binding**: `unix_now() + ttl`, taken after the host's own stamp | lib.rs, `mint_grant` (pre-fix) |

On the shipped hosted path the two clocks coincide by
construction — civic-host's serve loop derives the request
`now` from `SystemTime::now()` and the CLI does the same — so
the divergence is reachable only by a caller who supplies a
logical `now` of their own (direct binding use, simulated
timelines, tests). That is exactly the surface a pin has to
govern, because the binding is a public API and `mint_grant`
hands the caller a token and a reported expiry.

## The defects found

1. **The reported expiry was fabricated, not read.**
   `MintedGrant.expires_at` (and with it
   `ToolOutcome.grant_expires_at`, serialised into the hosted
   tool response) was recomputed from a fresh wall-clock read
   after the host had already stamped the token. It names the
   token's true `exp` only when no second boundary falls
   between the two reads; under scheduling delay it can be
   later by more. Two reads of one clock, disagreeing silently,
   with the wrong one published.
2. **The clamp guarantee was stated in a frame-relative way.**
   The follow-up 3/4 journals say a grant "could outlive the
   capability in wall time" when the logical clock runs ahead.
   Measured against the code: the TTL is a *duration*, so a
   constant clock offset cancels — the grant's death instant
   is the capability's expiry instant on a shared timeline
   whatever the offset. The guarantee degrades only when the
   offset *changes* (civic time is per-request and nothing
   enforces its monotonicity) — and in every frame the binding
   ceiling bounds the TTL. The honest statement is the pin
   below, not the journals' looser one; those entries stand as
   written (append-only), this entry supersedes their claim.

## The pin

**One clock governs the grant's life: the host wall clock.**
Civic logical time governs whether a grant may be minted and
the TTL duration it is minted with; from the instant the host
stamps the token, `exp` — stamped from the wall clock, read
only by the wall clock at verification — is the grant's
expiry, and the token itself is its only authoritative
statement. This is the smallest pin available because it is
the behaviour the host already enforced at call time; the
fix makes the civic side stop publishing a second,
competing reading of it.

## The fix (crates/civic-organelle only, commit `1f55a8c`)

- `mint_grant` now reads `expires_at` back from the issued
  token's signed payload (`grant_exp`: hex-decode the payload,
  parse, take `exp` — the payload is public to any token
  holder; the HMAC tag is what makes it trustworthy, not
  secrecy). No new dependency: a six-line hex decode and the
  `serde_json` the crate already carries.
- An unreadable payload reports `0` — already expired —
  rather than a fabricated future instant (fail-closed
  reporting; unreachable while the host's format is the one
  the crate doc quotes).
- The crate doc's *expiring* fence, the TTL comment, and the
  `expires_at` field doc now state the pin verbatim, so the
  next reader gets the governing clock from the code, not
  from a journal archaeology trip.
- No mint semantics changed: same TTL computation, same
  denials, same token. organelle-host was not touched (it is
  a sibling repo and its mint/verify were already internally
  consistent on the one clock).

## What the tests prove (crates/civic-organelle/tests/two_clocks.rs)

- `reported_expiry_is_the_tokens_signed_exp_under_clock_divergence`:
  mints in civic frames 1,000,000 s behind the wall clock,
  aligned, and 1,000,000 s ahead, plus the no-civic-expiry
  ceiling case. In every frame: the token's `iat` lands inside
  the wall interval bracketing the mint (stamped from the wall
  clock, nowhere near the civic frame), `exp − iat` equals
  the civic-computed TTL (30 / 30 / 30 / 60 ceiling), and
  `MintedGrant::expires_at` equals the token's own signed
  `exp` exactly.
- `call_time_expiry_verdict_follows_the_host_wall_clock`: a
  TTL-1 grant minted in an aligned frame is presented after
  the wall clock passes its `exp` and is denied by the host;
  at that same physical instant a fresh mint evaluated in the
  original civic frame — where the capability still permits —
  still executes. The death verdict was pronounced by the
  wall clock at call time, not by any civic re-evaluation.
  (This test waits for one wall-clock boundary, ~1.6 s.)

Package gates, run by this lane: `cargo fmt --check -p
civic-organelle` clean; `cargo clippy -p civic-organelle
--all-targets -- -D warnings` clean; `cargo test -p
civic-organelle` 13/13 (11 binding + 2 two-clocks).
Workspace gates on a clean export of HEAD `1f55a8c`
(~/workspace/civic-fu16-export): `cargo fmt --check` clean;
`cargo clippy --workspace --all-targets -- -D warnings`
exit 0 — every test target in the workspace compiles against
the pin. The export's `cargo test --workspace` execution was
still compiling under extreme box contention at this lane's
close (load average >40 from the parallel factory lanes;
output lands in ~/workspace/civic-fu16-gates.txt). The
change's behavioural surface is confined to civic-organelle
by construction: the commit touches only that crate, and no
other crate's source references `expires_at` or `MintedGrant`
(the host serialises `ToolOutcome` opaquely; no test anywhere
asserts the previously fabricated value). RAM gate held,
cargo sequential throughout; one gate run was lost to a
runtime restart and re-run, disclosed here rather than
smoothed.

## What remains open

- **Non-monotonic civic time is still possible by design**:
  each request carries its own `now`, and a caller whose
  logical clock runs backwards between authoring a capability
  and minting against it inflates the TTL up to the binding
  ceiling. The ceiling is the frame-independent bound and
  the documented answer (deployments that care set it low);
  a monotonicity fence would be a kernel-semantics change,
  not a binding fix, and is not smuggled in here.
- **Held tokens**: `mint_grant` is public, so a caller can
  hold a token and present it later through the host; its
  fate is the wall clock's alone, which is now the stated
  pin rather than an accident. The binding's own `invoke`
  always mints fresh, so the hosted path re-evaluates the
  capability on every call.

## §16 row — Follow-up 16

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| F16 | Grant expiry across two clocks (civic logical time vs organelle-host wall clock), carried open since follow-up 3 | crates/civic-organelle/src/lib.rs (mint path) | One clock, implicitly: the binding published an expiry it recomputed from its own second read of the host's clock, as if the two reads were one instant | One governing clock per artefact lifetime: the clock that stamps a signed expiry is the clock that judges it, and the artefact itself is the only authoritative statement of its expiry | organelle-host grant payload (already signed, already wall-stamped) | no | no — a read-back of the token's own `exp` in the binding; no new dependency, no host change | ~35 src (incl. docs) | two_clocks.rs: 2 tests (4-frame divergence pin; call-time verdict boundary) | A published expiry that could name an instant the grant does not have — consumers of `ToolOutcome.grant_expires_at` were told a recomputed estimate instead of the grant's signed death | converted (pin stated in code + journal; reported expiry is the token's signed `exp`, test-proven under clock divergence) | fu16-001 |

Receipts: fu16-001 (DECISION_RECORDED — the pin and the fix),
fu16-002 (TEST_PASSED), fu16-003 (COMMIT_CREATED).
Code commit: `1f55a8c`.

## Gate completion (addendum, 2026-11-24)

The clean-export workspace test run whose execution was
still pending at this journal's close has completed:
`cargo test --workspace` on the export of HEAD `1f55a8c`
finished with test_exit 0 — **167 passed, 0 failed** —
alongside the already-recorded fmt clean and clippy
--workspace --all-targets exit 0. The follow-up's gates are
therefore green on the clean export in full, not only at
package scope. Full output: ~/workspace/civic-fu16-gates.txt.
Receipt fu16-004 records this; fu16-002's "pending" wording
stands as written (append-only) and is completed by this
addendum, not edited.
