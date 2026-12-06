# Follow-up — the rendered Cute City skin (civic-skin)

Post-Phase-12 follow-up 11 (discharging the last §38
product item Phase 12 left open). Journal entry in the §18
shape: what was open, what was built, what the tests prove,
what remains open.

## The open item

The reporter's notebook's §38 verdict, "Supports Cute City
web", closes: "NOT PROVEN beyond that level: there is no
rendered diorama skin; nobody can *look* at Cute City yet
(Phase 11's own bad result stands)." Phase 11 built the
projection — `ReadView`, `CommunityView`, the radio stream
— and proved it cannot mutate. What nobody had built was
the presentation of that projection: a page. This
follow-up builds exactly that, at the level a fixture can
prove: a rendered skin over the projection, for the Cute
City tenant.

## What was built

**One new crate, `crates/civic-skin`** (~410 lines of
library, ~600 of tests; zero lines changed in any existing
crate beyond the workspace member list and the lockfile's
new package entry). Its whole API is one function:

```rust
pub fn render_page(view: &CommunityView, stream: &RadioStream) -> String
```

The skin is a consumer of the projection one layer further
out than `civic-project` itself, and its no-authority
shape is stricter than the projection's: where a
projection holds an immutable borrow of the kernel, the
skin holds nothing at all. Its inputs are the two snapshot
values a projection already produced, taken by reference.
It never sees a read handle, a store, or a chain; the
names it needs inside the snapshot (a place named by an
event, a project named by a work order, an author named by
a document) are resolved against the snapshot itself — the
skin keeps no second source of facts.

The page is one static, self-contained HTML document:
header with the tenant's display name and the chain
summary the projection computed (tenant receipt count,
whether the chain verifies, head, view digest); people,
organizations, projects, the work-order board, places,
and events under the tenant's own vocabulary nouns (data,
from the snapshot — the Cute City page heads its people
section "Resident" and its organizations "City Hall
Department" because the pack says so, not because the code
does); published pages with their section bodies; the
radio stream (now / recent / up next, curation kinds
named); and a conflicts section that stands even when its
answer is "No preserved conflicts" — a skin that hid the
question would be summarising state away, which is the
projection layer's named sin, inherited. Schedule starts
render as readable UTC times via a civil-from-days
conversion written for this crate (the skin takes no date
library). Every snapshot string is escaped before it
reaches the page. The footer states on the page's face
what it is: a picture of committed state that carries no
key, accepts no input, and changes nothing.

**The zero-mutation surface is by construction and then
by test.** Construction: inline style only; no scripts;
no forms; no external references; the only links are
in-page fragment anchors. The dependency fence is the
mechanical half: the crate's `[dependencies]` names
exactly one crate — `civic-project` — and `cargo tree -p
civic-skin` (normal edges) confirms the skin's sole direct
dependency is the projection crate; everything beneath it
in the tree is the projection's own. Dev-dependencies
(civic-core, civic-store, organelle-manifest, serde_json)
exist only so the tests can stand a kernel up, exactly as
Phase 11's own suite does; they are not linked by the
library.

## Tests (5 new, in crates/civic-skin/tests/render.rs)

- `slice_end_state_renders_with_its_people_assignments_and_events_by_name`
  — the §33-style slice played on the Cute City tenant
  from its World Pack (the Phase 11 fixture shape, extended
  with the scheduled event and the radio suite's two
  announcements), projected and rendered: the page carries
  alice, bob and carol; City Hall and Parks Crew under the
  pack's noun; Winter Shelter Drive, Harbour Cleanup and
  the slice's own project; the work order "Do the thing"
  in its Verified end state; Harbour Green, Market Square,
  City Hall Steps; "Market Day" at Market Square at
  2027-01-15 09:00 UTC (NOW + 3600, formatted); the welcome
  page's body; both announcement bodies; the stream's Now
  and Up next; the verifying chain summary; the empty
  conflicts answer.
- `rendering_is_a_pure_read_and_deterministic` — store
  digest and receipt count byte-identical across a
  projection + render, and two renders of one snapshot are
  the same page.
- `rendered_page_has_no_mutation_surface_and_no_command_vocabulary`
  — no `<form`, no `<script`, no `http://` / `https://`,
  no `Bearer`; every `href` in the page begins with `#`;
  and none of the kernel's command vocabulary (the Command
  variant names, the capability action strings) appears
  anywhere in the output.
- `snapshot_text_is_escaped_never_markup` — a snapshot
  built as a bare value, carrying a person named
  `<script>alert(1)</script>` and an event titled
  `A & B <Night>`: the page contains the escaped forms and
  no raw markup; the event's start still formats; an empty
  stream renders its silence as silence.
- `the_crates_only_dependency_is_the_projection_crate` —
  the fence, mechanically: the manifest's `[dependencies]`
  section parses to exactly `["civic-project"]`, and
  `src/lib.rs` contains none of `civic_core`, `civic_store`,
  `civic_host`, `Kernel`, `.execute`, `Command::`, `&mut`.

## Gates

Run by this lane on a **clean export of the committed
tree** (`git archive HEAD` to a scratch tree), because the
shared tree carries sibling lanes' uncommitted civic-core
edits (the cross-tenant relationships lane's in-flight
work, which at follow-up 4's gate run had civic-core not
compiling; tenant-lifecycle and invite-repair lanes are
also in flight). On the export, with this lane's change
set as the only delta from HEAD `6649e01`:

- `cargo fmt --check` — clean.
- `cargo clippy --workspace --all-targets -- -D warnings`
  — clean. (One in-lane correction: clippy's
  write-with-trailing-newline lint converted the renderer's
  `write!` calls to `writeln!`; output byte-identical,
  suite re-run green.)
- `cargo test --workspace` — **141 passed / 0 failed**
  (the 136 of follow-up 4's committed-tree count + these
  5).

The code commit (`bb040aa`) was made through a temporary
index holding exactly this lane's five paths (workspace
`Cargo.toml`, the crate's three files, and the single
`civic-skin` package block applied to `Cargo.lock` alone —
cargo's lock regeneration also wants to normalise two
pre-existing entries, which are not this lane's to commit
and were left out). Sibling lanes' staged and unstaged
work was verified untouched before and after.

## Honest boundaries

- **Proven at fixture level, not as a served surface.**
  The skin renders the §33 slice's end state in a test.
  No deployment serves the page: civic-host has no route
  for it, and this lane did not add one — a hosted skin is
  a route (and an authentication question: whose read is
  it rendered from?) that belongs to a hosting decision,
  not to the proof that the projection is renderable.
  §38's item is discharged at the level the phase system
  claims for fixtures: the diorama exists and can be
  looked at; nobody is yet serving it.
- **The snapshot is the whole world.** The skin renders
  what `CommunityView` + `RadioStream` carry. Anything
  the projection does not project — assignments as
  first-class rows, memberships, schedules beyond first
  starts — is not on the page, because the skin may not
  reach past its inputs to fetch it. Extending the page
  means extending the projection, in Phase 11's crate,
  under its proofs.
- **BLOG_FACTS.** A claim line for this follow-up was
  appended to `docs/conversion-journal/BLOG_FACTS.jsonl`
  in the working tree. The file also carries sibling
  lanes' uncommitted appends, so this lane did not commit
  it (follow-up 9's correction commit records what
  sweeping a shared staged file costs); the line is the
  file's last, names this follow-up's commit and receipts,
  and rides whichever owner's commit takes the file next.
- **The conversion ledger.** `conversion-ledger.jsonl`
  is committed by this lane's docs commit carrying
  sibling lanes' appended receipts (the f9 and f13
  series) verbatim ahead of this lane's own three. The
  ledger is append-only and every line is self-attributed
  by its actor field, so the lines' provenance survives
  the shared commit intact — unlike code, whose sweeping
  follow-up 9 had to correct. The alternative (leaving
  this lane's receipts in a dirty tree for an unknown
  later commit to take silently) was the worse record.

## Verdict on the open item

CLOSED at fixture level. §38's "Supports Cute City web"
item no longer ends at a projection nobody can see: the
projection renders, deterministically, into a page that
carries the slice's people, assignments and events by
name, under the tenant's own nouns, with no path back
from the page — or from the crate that drew it — to any
authority. The remaining step is a deployment's, not a
renderer's: a host route that serves the page from a
reader's projection.

Receipts: fu11-001 (ADAPTER_CREATED), fu11-002
(TEST_PASSED), fu11-003 (COMMIT_CREATED).

## Correction (same day, post-commit)

The docs commit (`0503cde`) also carried follow-up 6's
notebook entry ("cross-tenant relationships: the §28
exception"), verbatim and under its own heading. The
mechanism differed from follow-up 9's accident: the entry
was appended to the shared working-tree notebook *after*
this lane's own append and before its commit, so the
temporary index — which fenced paths, not file contents —
took the file whole. The entry is follow-up 6's own text,
attributed by its heading; nothing of theirs was altered.
Their receipts (fu6-001…fu6-003, appended to the ledger
after `0503cde`) ride this correction commit the same
way, verbatim and self-attributed, so their record and
this lane's now sit complete in one place. Receipt:
fu11-004.
