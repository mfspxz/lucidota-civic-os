# Follow-up — the hosted skin route (2026-11-24)

Lane: follow-up 15 (**record-completion lane** — the
code was committed by the original follow-up 15 lane
as `9344588` and this lane touched no code; it
reconstructed the missing journal and receipts from
the original lane's durable evidence only).
Spec: `../../MISSION.md` §38 (the item discharged);
`followup-skin.md` (follow-up 11's verdict and its
named remaining step); `phase-8-hosted.md` (the host
and the receipts export whose gates this route
inherits); `followup-lock-time.md` (follow-up 12's
startup principal resolution, answered before the
lock). Code: commit `9344588` — `crates/civic-host/
src/lib.rs` (+120, the route), `crates/civic-host/
src/http.rs` (+8), `crates/civic-host/Cargo.toml`
(+2), `crates/civic-tools/src/bin/civic.rs` (+1),
`crates/civic-host/tests/{hosted,local,tools}.rs`
(+1 each, the `stream_kinds` field on existing
`HostConfig` literals), `crates/civic-tools/tests/
serve_skin.rs` (+470, new). Conversion receipts:
`f15-001`…`f15-003` in `../../conversion-ledger.jsonl`.

## The remainder this discharges

Follow-up 11 closed §38's "Supports Cute City web"
item at fixture level — `civic-skin` renders the
projection into a page — and named what was left, in
its own words: "The remaining step is a deployment's,
not a renderer's: a host route that serves the page
from a reader's projection." Follow-up 15 is that
route. Consolidation 60's inventory (`consolidation-
60.md` §4) found the code committed and the record
absent — "journal + receipts owed, handoff
outstanding" — the follow-up 10 / follow-up 18
lane-death shape again: the work landed, the lane
ended before the record existed. This lane is the
record.

## What was built (the original lane's record)

Commit `9344588`'s message is the original lane's own
account, and this journal adopts it as the build
record rather than paraphrasing it into new claims:

- `GET /t/{tenant}/skin` serves follow-up 11's
  rendered page from the live host.
- **The gates are the receipts export's gates**: a
  principal bound to the route's tenant, answered
  from follow-up 12's startup resolution before the
  kernel lock — the skin route introduces no
  credential path of its own.
- **The projection is computed as that reader**
  through civic-project's `ReadView`; the two
  snapshots (community view, radio stream) are taken
  under the kernel lock, and civic-skin renders
  **outside** the lock from the snapshots alone — the
  skin's no-authority fence (a crate whose only
  dependency is the projection crate, with no mutation
  surface) survives being served.
- **Stream curation is deployment configuration**:
  `HostConfig::stream_kinds`, serde-defaulted; a
  tenant the configuration does not name curates
  nothing.
- An unknown tenant renders the kernel's own verdict
  (`UnknownTenant`); the route is GET-only and
  **appends nothing** — serving the page writes no
  receipt.

## Proof — exactly as logged, nothing re-run into more

This lane's evidence is the original lane's durable
logs, cited by hash, plus one scoped re-run of this
lane's own, labelled as such. Gate evidence left in
place: `~/workspace/civic-fu15-export` (the clean
export), `~/workspace/civic-fu15-scoped.txt`,
`~/workspace/civic-fu15-gates.txt`,
`~/workspace/civic-fu15-export-gates.txt`, and this
lane's scratch (`~/workspace/civic-f15-record-
scratch/`).

- **Scoped sequence on the shared tree**
  (`civic-fu15-scoped.txt`, sha256
  `0f97aa465929cf0f…`): `test_core_exit=0`,
  `test_host_exit=0`, `test_tools_exit=0` — every
  scoped group green, with `serve_skin.rs` **2/2**
  inside the tools group (`served_skin_renders_the_
  tenants_page`, `skin_surface_gates_narrow_and_
  never_widen`). The one red in the file is
  `clippy_scoped_exit=101`, and its sole finding is
  not on this follow-up's surface:
  `clippy::unnecessary_map_or` at
  `crates/civic-store/src/lib.rs:1796`, follow-up
  18's in-flight pagination read (the same line
  follow-up 19's journal records blocking its own
  workspace clippy; fixed by follow-up 18's
  completion lane in `707411e`).
- **An earlier shared-tree attempt**
  (`civic-fu15-gates.txt`, sha256
  `04f437af8db49c68…`): `clippy_exit=101` convicted
  on `clippy::type_complexity` in follow-up 19's
  `combined.rs`, and the combined suite ran 3/4 —
  the one failure an assertion follow-up 19's own
  journal records as its own error (a `Rejected
  Remote` verdict *is* receipted, Phase 10's design),
  corrected by that lane. Both findings are
  sibling-attributed; neither touches the skin route.
- **Clean-export gates** (`civic-fu15-export-
  gates.txt`, sha256 `1e462e41c8680370…`): on the
  export at `~/workspace/civic-fu15-export`,
  `fmt_exit=0` and `clippy_exit=0`. The log then
  shows the test profile compiling and **records no
  test exit** — the export's workspace test verdict
  is not in this log, and this journal does not
  claim one from it.
- **Corroboration, another lane's record**:
  consolidation 60 verified a clean export of HEAD
  `f589265` — `cargo test --workspace` 174/174,
  46 suites, fmt and clippy clean (`589bf28`).
  `9344588` is an ancestor of `f589265`, and
  follow-up 15's three route files (`civic-host`
  lib.rs and http.rs, `serve_skin.rs`) are
  byte-identical between the two commits (this
  lane verified the empty diff), so the committed
  skin route and its two E2E tests stood inside
  that verdict as committed.
- **This lane's scoped re-run, labelled**: on
  2026-11-24 this lane ran `cargo test -p
  civic-tools --test serve_skin` twice (14:26Z and
  a retry minutes later; RAM gate held, ≥800 MB
  free; logs in this lane's scratch). Both attempts
  stopped at compilation — `error[E0004]:
  non-exhaustive patterns: Op::ReceiptsPage not
  covered` in `crates/civic-tools/src/bin/
  civic-load.rs`, follow-up 20's in-flight harness
  edit in the shared tree. **No serve_skin verdict
  is claimed from these runs**; the proof above
  rests on the original lane's scoped sequence and
  the consolidation's clean-export verdict, as
  cited.

What the two E2E tests assert (from the committed
`serve_skin.rs`, against the compiled `civic`
binary over real HTTP): the served page renders
the tenant's display name and its people,
organizations and places by name, and the stream
("Now:"); the page carries no credential, no
`<form>`, no `<script>`; a second render is
byte-identical and the tenant's receipt count is
unchanged (rendering appended nothing); POST is
405 with the count still unchanged. The gates
test: no credential and an unknown token refuse
403 `Unauthenticated`; a foreign tenant's
credential refuses 403; an unknown tenant refuses
403 `UnknownTenant` — the receipts export's gates,
narrowing and never widening.

## §18 questions

- **What did we encounter?** A committed, gated
  follow-up with no journal and no receipts — the
  estate's recurring lane-death shape (follow-ups
  10 and 18 died at the same step). The code and
  its gates were all in the durable record; only
  the journal was missing.
- **What assumption did the source make?** That a
  community's page is something the platform
  renders *for* it, from the platform's own
  authority. Here the page is a projection computed
  as the requesting reader, rendered by a crate
  with no authority to fence in — the fence is
  structural (dependency and snapshot), not a
  permission check on a renderer.
- **Why is it domain-specific?** It isn't. The
  route names a tenant and a reader; the nouns on
  the page are the tenant's own pack data, carried
  in the snapshot, never in the route.
- **What is the generic primitive?** A hosted read
  surface over a pure projection: snapshots under
  the lock, rendering outside it, the export
  surface's gates inherited whole, and a read that
  provably appends nothing.
- **Did an organelle already exist?** The pieces
  did: civic-skin's renderer (follow-up 11),
  civic-project's `ReadView`, the receipts export's
  gate and startup-resolution discipline (Phases
  2/8, follow-up 12). The follow-up is their
  composition onto one route; the only new
  mechanism is the route itself and the
  `stream_kinds` curation configuration.
- **What code was actually necessary?** 604
  inserted lines across 8 files (commit
  `9344588`'s stat): ≈130 of host route and
  configuration, 470 of E2E proof, 3 one-line
  configuration-field updates in existing host
  suites. This lane's code changes: none.
- **What failed?** (1) The original lane's
  reporting step — the failure this lane exists to
  close. (2) The original lane's scoped clippy,
  blocked by a sibling lint (follow-up 18's, since
  fixed), and its earlier attempt's clippy and one
  combined test, both follow-up 19's and both
  corrected by that lane — recorded above with
  attribution, not smoothed into a green claim.
  (3) The export gates log stops before a test
  verdict; the export's test result is therefore
  unproven by that log. (4) This lane's two scoped
  re-run attempts, blocked at compilation by
  follow-up 20's in-flight harness — no verdict
  claimed from them.
- **What did the tests prove?** That the page a
  deployment serves is the page follow-up 11's
  fixture renders — the tenant's own nouns, its
  people and places by name, its stream — reached
  only through the receipts export's gates, and
  that serving it is a pure read: identical bytes
  on re-render, a receipt count that does not
  move, and a 405 for any other method.
- **What remains Unknown / unbuilt?** (a) The skin
  route's hosted cost — follow-up 8's harness
  priced the receipts export; nobody has priced a
  render under concurrency. The lock bound is
  structural (two snapshots), the number is
  UNKNOWN. (b) A `BLOG_FACTS` claim for this
  capability is owed to the next §35 refresh (the
  follow-up 18 pattern), not added here. (c) The
  candidate `Cargo.lock` commit consolidation 60
  §2 resolved as ready — follow-up 15's commit
  deliberately did not carry the lock (the
  lockfile-repair lane's recorded stop, `0413a04`,
  named this lane's two lines in it); that
  one-file commit is another lane's, still owed at
  this writing.

## §16 row — follow-up 15

| # | source_feature | source_files | source_domain_assumption | generic_semantic_primitive | existing_organelle | adapter_required | new_core_code_required | target_new_LOC | tests_added | security_faults_removed | result | receipt_id |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| §38 | The rendered page exists only inside the process that projects it — follow-up 11 closed §38's "Supports Cute City web" at fixture level and named the remaining step: "a host route that serves the page from a reader's projection" | (source: the platform renders the community's page for it; the local facts are civic-skin's renderer + civic-host's export surface) | The platform renders from its own authority, so a served page needs a new credential path and a renderer trusted with more than the reader holds | Hosted read over a pure projection: snapshots under the kernel lock, rendering outside it from the snapshots alone, the receipts export's gates inherited whole (principal bound to the route's tenant, startup resolution before the lock), stream curation as deployment configuration, a read that appends nothing | civic-skin `render_page` (follow-up 11), civic-project `ReadView`, the receipts export's gate + follow-up 12's startup resolution — all pre-existing | no new adapter — the §5 host gains one GET route on its existing surface | no — route + `HostConfig::stream_kinds` configuration in civic-host only; zero lines in civic-core, civic-store, civic-project, civic-skin | ≈130 (host) | 2 (serve_skin.rs E2E against the compiled binary: render — tenant nouns, people/orgs/places by name, stream, no credential/form/script on the page, byte-identical re-render, receipt count unmoved, POST 405; gates — unauthenticated/unknown token 403 Unauthenticated, cross-tenant 403, unknown tenant 403 UnknownTenant) | none of F-01…F-10; one surface kept honest: the served page's authority is exactly the requesting reader's projection — the skin's no-authority fence (projection-crate-only dependency, no mutation surface) survives being served, and no new credential path was minted for a read | built by the original lane (commit `9344588`) + proven as logged (scoped sequence: serve_skin 2/2, all scoped groups exit 0; clean export fmt/clippy exit 0, its test verdict not recorded in that log; consolidation 60's clean-export 174/174 over byte-identical route files); record completed by this lane | f15-001 |

reuse_percentage: UNKNOWN (not honestly computable;
the lane's fact is that the route composed three
existing pieces — renderer, projection, export
gates — and added no mechanism but itself).
time_started / time_completed: the build, the
original lane's session ending in commit `9344588`
(2026-11-24 12:49Z); the record, 2026-11-24, this
lane's session (see ledger receipt timestamps).
commit_sha: `9344588` (code, the original lane's
commit), this journal's commit (the record).

## Process note — a completion lane, and the index

This lane wrote no code and re-ran nothing into a
bigger claim: the journal is built from the commit
that landed the work, the original lane's three
gate logs cited by sha256, the consolidation's
clean-export verdict over byte-identical files, and
two labelled re-run attempts that produced no
verdict and are recorded as such. Where the logs
stop — the export's missing test exit — the
journal stops.

This docs commit was made through a **temporary
index** holding only this lane's paths — the
shared tree's real index carries sibling residue
(consolidation 60 §5) and was neither used nor
cleaned; follow-ups 17, 20 and 21 are in flight and
none of their files are touched. The append-only
shared files in this commit (conversion ledger,
notebook) are staged whole, as every lane before
this one has done; any sibling lines inside them
are theirs, byte-identical. Appending f15-001…
f15-003 also discharges the ledger's stale-sidecar
debt consolidation 60 §3 flagged (the sidecar had
covered the ledger only through f10-003): the
ledger is re-signed at this commit's bytes.

---

## Addendum — the export's test verdict, supplied (2026-11-24, §35 refresh #2)

The Proof section above stops at the export log's
missing test exit, and §18's failure (3) records the
export's test result as unproven by that log. That
was true of the log as it then stood (cited above as
sha256 `1e462e41c8680370…`). The relaunched
clean-export run completed the log:
`~/workspace/civic-fu15-export-gates.txt` as it now
stands (sha256 `22166aafc5f44c9f8…`) records
`fmt_exit=0`, `clippy_exit=0` and `test_exit=0` —
**174 passed / 0 failed** across the workspace
suites, `serve_skin`'s two E2E tests among them.
The verdict this journal left unclaimed is claimed
now, on that evidence: follow-up 15's route stood
inside a full clean-export gate. Nothing above is
rewritten; this addendum supersedes only the two
passages that left the verdict unclaimed, and the
§18(b) `BLOG_FACTS` claim it owed is added by the
§35 refresh that writes this addendum (follow-up
24, `followup-report-refresh-2.md`).
