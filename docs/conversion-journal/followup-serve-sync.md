# Follow-up 23 — The serve mesh sync loop: paired deployments keep each other current

*Mission §18 — the questions are the mission's. The answers
are this build's, over follow-up 9's import path, follow-up
14's hosted mesh surface, follow-up 17's revocation
semantics and follow-up 22's hosted unpair. Follow-up 14
named the item exactly — "(a) No sync loop, no dialing, no
discovery: two deployments exchange when an operator (or a
future loop) carries exports between them" — and follow-up
21 re-named it. It is built.*

**Q55. Follow-up 14's surface waits for an operator to carry
exports between deployments. What carries them now?**

The deployment itself, on a timer it owns. `civic serve`
gains a loop: when the deployment's configuration declares
mesh sync — an interval and a set of peer endpoints — a
background thread wakes every interval and runs one
exchange cycle per configured peer. A cycle is follow-up
14's two routes, driven from the other side: pull the
peer's `GET …/mesh/export?after=…`, feed every operation
to the same `Kernel::import_op` the hosted import route
feeds, then push this deployment's own export to the
peer's `POST …/mesh/import` and read the per-operation
verdicts back. The verdicts are the one-shot import's,
because the path is the one-shot import's — `Applied`,
already-recorded, `RejectedRemote` with follow-up 7's
re-verdict semantics and follow-up 17's `PeerRevoked`
distinction exactly as the kernel produces them. The loop
adds transport and timing; it adds no semantics. Absent
the configuration there is no loop and no thread, and
follow-up 14's behaviour is byte-identical — the field is
serde-defaulted, so every configuration file written
before this follow-up parses to no sync.

**Q56. Where do the peer's address and credential come
from? Follow-up 9's declaration carries neither.**

From configuration, which is where follow-up 9 left them:
the declaration on record is a *node, tenant, public key*
triple — deliberately address-free — so the endpoint is
deployment configuration in the serve config idiom, the
same file that already holds this deployment's bind
address and its bearer tokens. `HostConfig` gains
`mesh_sync`: an `interval_secs` and a list of peers, each
naming the peer's node and tenant, its `http://` base URL,
and a bearer token. The token answers the credential
question the declaration cannot: the export and import
routes are gated on a tenant-bound principal, so the loop
presents a token the *peer* deployment issued for that
tenant — the peer's own `config.json` already holds
credentials of exactly that class, and an operator copies
one across when they configure the pairing, the same
ceremony that copies public keys into `mesh.json`. Sync
configured for a deployment with no mesh identity refuses
at startup (`MeshSyncWithoutIdentity` — the F-02 shape,
checked before the kernel binds), and a malformed
configuration refuses with it (`MeshSyncInvalid`: a zero
interval, a non-`http://` or pathed endpoint, an empty
token, a duplicate peer). A refused configuration starts
nothing.

**Q57. A cycle can fail halfway — the peer is down, the
response is torn. What has changed when it does?**

Nothing the next cycle cannot retry. The pull reads the
peer's whole response and parses it as a vector of signed
operations *before* the first import: a body that does not
parse whole applies nothing at all. Imports then proceed
one by one through the kernel, and the pull cursor
advances only over operations whose origin is the peer's
own node — the one thing the export route can lawfully
carry, re-checked on this side — and only over decided
outcomes; an `Unknown` import (the store faltered
mid-cycle) stops the cycle as a failure with the cursor
saved over the decided prefix, so the undecided operation
is re-offered next cycle and answered from the verdict
registry, not re-applied. The push mirrors it: the
response is parsed whole and walked operation by
operation against what was offered, and a count or
identity mismatch is a torn response — the cursor advances
only over the matched, decided prefix, never over an
operation the peer has not provably answered for. Exchange
cursors live in memory, per peer, both directions: a
restart re-offers history the registry already decided,
which the idempotence verdict makes free. Cursors are an
optimisation, never correctness — follow-up 9's note (d)
said the cursors were the presenter's bookkeeping; the
loop is a presenter, and keeps them the same way. No
network I/O happens under the kernel lock (follow-up 12's
shape): state is read, the lock is dropped, the wire is
worked, the lock is re-taken to apply.

**Q58. What happens when a peer is revoked mid-loop?**

Exchange with that peer stops, typed, three ways — never
silently, and the loop keeps serving every other peer.
Each cycle opens by reading the peer's state in the local
store: a declaration in force proceeds; no declaration
with a revocation on record stops the peer with
`PeerRevoked`; no declaration and no revocation stops it
with `PeerNotDeclared`. That covers the deployment whose
own operator revoked (follow-up 22's hosted verb writes
exactly that record). The mirror case — *this* node
revoked by the peer — arrives as a verdict: any pushed
operation answered `RejectedRemote(PeerRevoked)` stops
the peer after the decided prefix is accounted, and the
detection accepts the verdict in its `AlreadyRecorded`
wrapping too, because the peer's own loop may have pulled
the operation first and recorded the refusal before this
side pushed it. A stopped peer leaves the loop's active
set and the serve process prints the stop with its reason
and its final accounting — `mesh sync: peer node-a
(tenant pals) — exchange stopped: PeerRevoked (3 op(s)
pushed, 2 op(s) pulled before the stop)` — and when no
configured peers remain, the loop thread ends and says
so. A failed cycle, by contrast, prints its stage and
error and retries next cycle; failure and revocation are
different sentences in the output because they are
different facts.

**Q59. What does the end-to-end proof run, and what
exactly does it count?**

`crates/civic-tools/tests/serve_sync.rs`, two tests over
real `civic serve` processes. The first pairs two
deployments through the CLI ceremony, writes sync
configuration both ways at a one-second interval with each
side's peer token being the other deployment's founder
token, and starts both serves capturing their output: the
loop's start line is asserted in the output. Baselines are
taken only after both chains are quiet across four polls.
An operation authored at A arrives at B within the poll
bound — B's chain grows by exactly one, and the receipt
names `mesh_origin=node-a`; the mirror operation authored
at B lands at A the same way, both chains accounted to the
receipt throughout. Then follow-up 22's hosted unpair: B
revokes node-a over HTTP, A authors again, and across six
seconds — six cycles — the operation never applies at B:
B's count of `mesh_origin=node-a` receipts is unchanged,
and B's chain grows by exactly one entry, the
`RemoteOperationRejected` receipt naming `PeerRevoked`.
That last count is the build's one honest surprise, worth
telling in sequence: the first run of this test asserted
the chain would not grow at all, and it grew by one —
because a receipted rejection is what the one-shot import
*does* with a refused operation, Phase 10's standing
design, and a loop faithful to the import path inherits
it. The assertion was wrong, not the loop; the test now
asserts the true accounting (exactly one new entry, and
it is the rejection), and the loop's verdict-side
revocation detection was widened to the `AlreadyRecorded`
wrapping in the same pass, an edge the two loops racing
could genuinely produce. Both processes' captured output
is asserted to carry the typed stop — B's loop on its
peer-state read, A's on the peer's verdict. The second
test holds the boundaries: a paired deployment with no
sync configuration serves follow-up 14's surface with no
loop line in its output, and three misconfigurations
refuse at startup with their typed names — sync without a
mesh identity, a zero interval, an `https://` endpoint.

**Q60. What did the gate cost this time, and what remains
unbuilt?**

The gate ran on a clean export of HEAD (`ea8c05c`, plus
these paths) in sequence: `cargo fmt --check` clean,
`cargo clippy --workspace --all-targets -- -D warnings`
clean, `cargo test --workspace` **197 passed / 0 failed**
(the run's own tally, `TEST_EXIT=0`; follow-up 22's gate
recorded 193). Two environmental facts belong in the
record. The first scoped test build died inside `rustc`
with an I/O `Operation not permitted` on an untouched
crate — the VM's write-layer EPERM episode again — and
the layer was waited out the sanctioned way: content-
verified probes on the work's own filesystem failed
seventeen times across twenty minutes, then passed three
consecutive times, and the re-run was green; no conclusion
was drawn from any single failed write. And the first
combined clippy-and-test gate process was killed by a
SIGTERM twenty-three minutes in, after clippy had already
finished clean; the test phase was re-run alone, to a log
file, and completed — the 197 is that run's, complete,
not a partial tally. Named unbuilt, still: dialing beyond
configured endpoints and any form of discovery (follow-up
14's item (b), untouched — the loop goes exactly where
configuration points it and nowhere else); persistence of
the loop's cursors and per-peer state across restarts
(deliberately not built — in-memory cursors are safe
under the idempotence verdict, and a durable cursor store
is a claim about restart semantics nobody has needed
yet); and revocation *propagation* between deployments
(follow-up 17's standing item — this loop *detects* a
revocation at the next cycle or the next verdict; nothing
pushes the news).

## §16 — the delta, as the ledger records it

| Follow-up | Claim | Δ |
|---|---|---|
| 23 | A `civic serve` deployment configured with mesh sync (`HostConfig.mesh_sync`: interval + peer endpoints with per-peer bearer tokens, serde-defaulted — absent is follow-up 14 byte-identical) runs a background loop whose cycles pull the peer's export — parsed whole before any import, so a torn body applies nothing — into follow-up 9's `Kernel::import_op` and push its own export for the peer's one-shot verdicts, cursors advancing only over decided operations (and, on the pull side, only over the peer's own ops), so a failed cycle changes nothing the next cycle cannot retry; revocation stops exchange with that peer typed three ways (`PeerRevoked` / `PeerNotDeclared` on the local peer-state read, `RejectedRemote(PeerRevoked)` — `AlreadyRecorded` wrapping included — from the peer's verdicts), printed with its final accounting while other peers continue. Two real serve processes prove it end to end: bidirectional exchange with exact chain accounting, hosted unpair ending it with exactly one rejection receipt at the revoking peer (the one-shot path's standing design, discovered by the test's first run and asserted as the true accounting) and typed stops in both processes' output; absent sync is follow-up 14 and three misconfigurations refuse at startup (`MeshSyncWithoutIdentity`, `MeshSyncInvalid`). The client half of civic-http (`parse_response` with torn-body refusal, `exchange`) is the loop's transport. Gates on a clean export: fmt clean, clippy clean, `cargo test --workspace` 197/197; the write-layer EPERM episode (17 failed content-verified probes, then 3 consecutive passes) and a SIGTERM-killed first gate run are both in the record, the gate discharged in full by the re-run. Still unbuilt, named: dialing beyond configured endpoints, discovery, durable sync cursors, revocation propagation. | +1 PROVEN candidate for §35 (the loop's verdicts are the one-shot import's because the path is; the E2E's revocation accounting is stated exactly, rejection receipt included) |

Receipts: f23-001 (code, commit e943b21) · f23-002 (gates:
fmt clean, clippy clean, test 197/197 on the clean export)
· f23-003 (this journal). The reporter's notebook carries
the narrative version.
