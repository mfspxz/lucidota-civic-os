# Headcheck — Clean-Export HEAD Verification (2026-11-24)

Lane: headcheck (DIAGNOSIS ONLY — this lane fixed no code
and committed no other lane's staged work).
Question: follow-up 13 disclosed that committed HEAD did
not compile standalone at `bb040aa` (follow-up 9's sweep
commit `b1ca199` carried follow-up 6's staged files
without its lib.rs module wiring / kernel handlers —
E0432/E0004, reproduced by follow-up 13 in a clean
worktree). Follow-up 6 later reported HEAD compiles on
the assembled tree, and follow-up 7's re-verdict code
sits staged-but-uncommitted in the shared index. What is
true of HEAD itself, now?

## Verdict

**HEAD `c769f85` is GREEN standalone.** On a pristine
export containing only committed content:

- `cargo fmt --check` — clean.
- `cargo clippy --workspace --all-targets -- -D warnings`
  — clean (exit 0).
- `cargo test --workspace` — **163 passed / 0 failed /
  0 ignored, 43 suites** (exit 0).

## Method

- `git worktree add --detach` of HEAD into
  `~/workspace/civic-headcheck-scratch/` — a fresh index
  from the commit; none of the main worktree's staged or
  unstaged content is present there. Gates ran in that
  worktree, cargo sequential, RAM gate held (≥800 MB
  free throughout; ~2.8 GB available at start).
- Evidence: test log sha256
  `9825741c67654db5292515e35dcf5d3cef64f5888a5ae65840939d77feff759b`,
  clippy log sha256
  `5af6408190686666a3b8aed48f8712d433d278e8f8124c048758e750807aea40`
  (logs were scratch evidence, removed with the worktree
  after their hashes were recorded here).

## Reconciliation with follow-up 13's disclosure

- The `bb040aa` failure was real at that commit. It is
  not true of current HEAD: `relationships.rs`,
  `verdict.rs` and `sync.rs` are all tracked at HEAD, and
  the wiring follow-up 6's files needed landed in
  `d005158` (follow-up 5's commit, which carried follow-up
  6/7 hunks, disclosed in that lane's journal) and
  `d2526c6` (follow-up 6 completion: RelationshipStore
  adapters on both stores + append-log replay).
- 163 (HEAD alone) vs 170 (follow-up 13's shared-tree
  run): the difference is uncommitted sibling suites that
  are not part of HEAD — the staged
  `crates/civic-store/tests/mesh.rs` (+611 lines,
  follow-up 7's re-verdict tests), untracked
  `crates/civic-tools/tests/repair_invite.rs`
  (follow-up 10) and `crates/civic-tools/tests/serve_skin.rs`
  (follow-up 15). HEAD depends on none of them to compile
  or pass. Those lanes' obligations to commit their own
  work stand unchanged — in particular follow-up 7's,
  whose §35 claim reconciliation (the re-verdict UNKNOWN +
  terminal-rejection DISPROVEN pair) still waits on its
  commit, exactly as follow-up 13 recorded.

## One minor incoherence (not a compile defect)

HEAD's committed `Cargo.lock` is stale by two dependency
edges: civic-host's committed `Cargo.toml` (follow-up 4's
host↔organelle wiring) depends on `civic-organelle` and
`organelle-host`, and the committed lock lists neither
under civic-host. Proof: `cargo check --locked
--workspace` at HEAD fails (exit 101, "cannot update the
lock file … because --locked was passed"). Default builds
regenerate the two entries and pass, so this bites only
`--locked`/`--frozen` consumers. The regenerated lock
currently sits uncommitted in the main worktree
(` M Cargo.lock`); committing it is the obligation of the
lane that owns that modification — this lane did not
touch it.

## §16 row

HEAD verification | the committed tree as its own
evidence | fmt clean / clippy clean / 163 passed,
0 failed (43 suites); `--locked` red on the stale lock,
disclosed | receipts hc-001, hc-002.
