# HR-2c — tenant-export truncation: fix journal (2026-11-25)

## The hole

`verify_tenant_export` (`crates/civic-core/src/receipt.rs`) checked
that every exported receipt appears in the chain at its own `seq`
with an identical content id, in chain order, belonging to the named
tenant. It never checked that the export holds **all** of the
tenant's receipts in the chain. A shortened export is made of
genuine receipts in order, so it passed: the HR-2a
consistency/completeness split, surviving on the tenant-export
path. The HR-2a fix journal (`hr2a-fix.md`) closed the whole-chain
case (`verify_chain_against_head`) and explicitly left this path
untouched.

## Before-evidence (unpatched tree, HEAD 31f3c1d)

Reproduced with a temporary witness test (single-tenant slice,
16-receipt export), run 2026-11-25:

    honest export (16 receipts):          Ok(16)
    tail-truncated export (13 of 16):     Ok(13)   <-- passes: the hole
    middle-dropped export (15 of 16):     Ok(15)   <-- passes: same hole
    empty export (0 of 16):               Ok(0)    <-- passes: limit case

## The fix (smallest targeted change)

One clause added to `verify_tenant_export`, plus its doc comment:
after the per-receipt checks, count the tenant's receipts in the
chain and fail unless the export holds exactly that many —
"export holds N of the tenant's M receipts in the chain: the
export is incomplete (truncated)". No signature changed, no
caller rewritten, no other hostile-review item touched. Every
existing caller passes a complete export (kernel exports and
reassembled page walks), so the tightened contract breaks no
legitimate use — proven by the full suite below, which includes
the archived-tenant case where the shared chain keeps growing
under another tenant while the archived tenant's export stays
complete for its owner.

## After-evidence

New permanent witness `tenant_export_rejects_truncated_exports`
(HR-2c) in `crates/civic-store/tests/hostile_review.rs`: the
honest export verifies; tail-truncated, middle-dropped, and
empty exports all fail. Hostile-review suite 6/6.

Gates, this tree: `cargo fmt --check` clean;
`cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` **198 passed / 0 failed, 54 suites**
(197 at HEAD + the 1 new witness). The four packages of the
Phase 12 / HR-2a baseline (civic-core, civic-store, civic-host,
civic-project) run **157 passed / 0 failed** — the baseline's
114 tests are all inside that count and pass; the set has grown
by later follow-ups, and this fix adds 1.

## Verification boundary

TEST-VERIFIED: the defect is reproduced on the unpatched tree,
dead after the patch, and legitimate behaviour is intact across
the full workspace suite. Not claimed: OPERATIONALLY-VERIFIED —
no deployed instance was exercised; the proof covers the
verifier and its in-tree callers.
