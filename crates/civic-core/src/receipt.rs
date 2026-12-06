//! The receipt chain (mission §34).
//!
//! One receipt per executed command, content-addressed and
//! hash-chained, in the shape the organelle fabric's host receipts
//! already prove (005 §11): `id` = sha256 over the canonical JSON
//! of every other field; `prev` links to the previous receipt id,
//! `"GENESIS"` at the head. `verify_chain` recomputes the whole
//! chain; tampering fails. Internal consistency alone cannot
//! detect a *tail truncation* — a shortened chain is consistent
//! — so completeness is verified separately, against an
//! independently supplied `ChainHead` (`verify_chain_against_head`):
//! the count and last content id a caller recorded from a source
//! other than the export being checked. Receipts that cross a trust boundary
//! (mesh, Phase 10) get wrapped in the `lucidota-receipt/1`
//! envelope at the boundary — this chain is the one receipt model,
//! not a second one.
//!
//! Denials after tenant resolution are also receipted
//! (`AuthorizationDenied`), following the host's doctrine that
//! denials and failures are receipted too. Denials *before* tenant
//! resolution (missing / unknown / ambiguous tenant) cannot join a
//! tenant's chain and are not receipted — see ST-01's test, which
//! requires those paths to leave the store byte-identical.

use crate::id::{PersonId, TenantId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Domain receipt events. The first eleven are mission §34's
/// chain, verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReceiptEvent {
    TenantCreated,
    PersonCreated,
    OrganizationCreated,
    MembershipGranted,
    RoleGranted,
    ProjectCreated,
    WorkOrderCreated,
    AssignmentCreated,
    AssignmentAccepted,
    WorkOrderCompleted,
    WorkOrderVerified,
    /// Phase 2: the assignee declined an offered assignment.
    AssignmentDeclined,
    /// Phase 2: a verifier rejected a completed assignment.
    AssignmentRejected,
    /// Phase 2: a dependency edge was added between work orders.
    DependencyAdded,
    /// Phase 2: a dependency edge was removed.
    DependencyRemoved,
    /// Phase 2: a milestone was created on a project.
    MilestoneCreated,
    /// Phase 2: a milestone was achieved.
    MilestoneAchieved,
    /// Phase 3: a place was created.
    PlaceCreated,
    /// Phase 3: an event was created.
    EventCreated,
    /// Phase 3: a schedule was defined and its occurrences
    /// materialised (the expansion is part of the same act; the
    /// receipt detail records the occurrence count).
    ScheduleDefined,
    /// Phase 3: a seat on an occurrence was claimed — the
    /// capacity claim and the reservation are one act, one
    /// receipt (ST-03).
    OccurrenceReserved,
    /// Phase 3: a held reservation was cancelled, releasing its
    /// seat.
    ReservationCancelled,
    /// Phase 4: a resource kind was registered.
    ResourceRegistered,
    /// Phase 4: a need for a quantity of a resource was posted.
    NeedPosted,
    /// Phase 4: an offer of a quantity of a resource was posted.
    OfferPosted,
    /// Phase 4: an offer was accepted — the commitment and the
    /// quantity claim against the offer are one act, one
    /// receipt (the claim is inside the transaction, ST-03's
    /// discipline applied to quantities).
    OfferAccepted,
    /// Phase 4: a commitment was fulfilled (delivered).
    CommitmentFulfilled,
    /// Phase 4: a commitment was cancelled, releasing its
    /// claimed quantity back to the offer in the same
    /// transaction.
    CommitmentCancelled,
    /// Phase 4: an inventory observation was recorded. Evidence
    /// only: the act mutates no need, offer, or commitment.
    ObservationRecorded,
    /// Phase 5: a form was defined or redefined. The detail
    /// records the definition revision minted — one act may
    /// create the form (revision 1) or extend its history.
    FormDefined,
    /// Phase 5: a submission was filed against a form's pinned
    /// definition revision.
    FormSubmitted,
    /// Phase 5: a submission was reviewed. The detail records
    /// the decision and, for a decline, the reason.
    SubmissionReviewed,
    /// Phase 5: a private file reference was attached. The
    /// receipt records the reference and its content digest —
    /// never a URL, because none exists.
    FileAttached,
    /// Phase 5: access to a private file was granted to one
    /// person.
    FileAccessGranted,
    /// Phase 5: a file access grant was revoked.
    FileAccessRevoked,
    /// Phase 6: a message was sent. The detail records the
    /// sender and the recipient set.
    MessageSent,
    /// Phase 6: a notification preference was recorded (an
    /// opt-in or an opt-out — both are positive records; the
    /// detail says which).
    NotificationPreferenceSet,
    /// Phase 6: a notification was queued. The detail records
    /// the suppression decision: `decision=pending` means the
    /// consent question answered Send; `decision=suppressed`
    /// records the reason — including a preference-read
    /// Unknown, which is evidence on the receipt as well as
    /// on the entry (ST-05).
    NotificationQueued,
    /// Phase 6: a delivery worker reported an outbox entry
    /// delivered.
    NotificationDelivered,
    /// Phase 6: a delivery worker reported an outbox entry
    /// failed, with the reason in the detail.
    NotificationFailed,
    /// Phase 7: a content document was created, born a Draft,
    /// with content revision 1 minted in the same act. The
    /// detail records the kind and the author.
    DocumentCreated,
    /// Phase 7: a document was revised — a new immutable
    /// content revision was minted. The detail records the
    /// content revision number and the section count. The
    /// publish pointer did not move: what readers see is
    /// unchanged by this act.
    DocumentRevised,
    /// Phase 7: a document's publish pointer was moved to the
    /// named content revision (in the detail). This is the
    /// only act that changes what readers see.
    DocumentPublished,
    /// Phase 7: a published document was withdrawn. The detail
    /// records the last-published revision, which stays on the
    /// record as history.
    DocumentWithdrawn,
    /// Phase 9: an entity was declared for replication — its
    /// sync posture moved LocalOnly -> PendingSync. The detail
    /// records the entity kind and the transition. Nothing has
    /// been sent anywhere; this is a declaration of intent,
    /// receipted like any other act (§12).
    SyncQueued,
    /// Phase 9: an entity's replication declaration was
    /// withdrawn — PendingSync (or Conflicted) -> LocalOnly.
    /// The detail records the entity kind and the transition.
    SyncWithdrawn,
    /// Phase 10: a remote operation was rejected at the mesh
    /// boundary — bad signature, undeclared peer, incoherent
    /// envelope, op-id collision, or a non-replicable command.
    /// (Authorization re-check failures during re-execution
    /// are receipted by the pipeline itself as
    /// `AuthorizationDenied`, with the origin named in the
    /// detail.) The detail records the origin, the op's chain
    /// position, and the reason. Nothing was applied.
    RemoteOperationRejected,
    /// Phase 10: a remote operation was valid and authorized
    /// but diverged from local state; the divergence was
    /// preserved as a conflict record instead of applied.
    /// The detail records the conflict id, the entity, and
    /// the origin. Both versions survive.
    RemoteConflictDetected,
    /// Phase 10: a preserved conflict was resolved by an
    /// explicit command. The detail records the conflict id,
    /// the entity, and which version won. The conflict record
    /// itself is retained, resolved — resolution is a state
    /// of the record, not its deletion.
    ConflictResolved,
    /// Post-Phase 12 (re-verdict model): a re-verdict was
    /// recorded — the post-merge disposition of one executed
    /// command (stands / compensated-by / superseded) on the
    /// basis of a resolved conflict. The detail records the
    /// conflict id, the subject op id, and the disposition.
    /// The registry's original verdict is untouched; this
    /// receipt is appended, never an edit to history.
    ReVerdictRecorded,
    /// Follow-up 6: a tenant declared a cross-tenant
    /// relationship toward a peer (§28's named exception). The
    /// receipt stands on the *declaring* tenant's chain — the
    /// peer's chain records nothing until the peer's own
    /// declaration stands there. The detail records the peer
    /// and the offered scope. A declaration alone establishes
    /// nothing.
    RelationshipDeclared,
    /// Follow-up 6: a tenant revoked its own relationship
    /// declaration. Unilateral and immediate: the pair's status
    /// is derived from live declarations at every read, so the
    /// relationship surface closes with this receipt. The
    /// detail records the peer.
    RelationshipRevoked,
    /// Follow-up 5: the tenant was archived — retired and
    /// frozen by an authorized lifecycle command. This receipt
    /// seals the tenant's position in the chain: post-archival
    /// mutation denials are unreceipted by design, so the head
    /// this receipt names is the head an auditor can hold and
    /// verify the tenant's export against at any later time
    /// (until an unarchival appends again).
    TenantArchived,
    /// Follow-up 5: an archived tenant was returned to active
    /// service by an authorized lifecycle command. The chain
    /// resumes from the archive seal; the archived interval is
    /// the span between this receipt and the preceding
    /// `TenantArchived`, and nothing in that interval is
    /// missing — the seal is the record of it.
    TenantUnarchived,
    /// An authorized-context command was denied. Carries the reason
    /// in the receipt's `detail`.
    AuthorizationDenied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// Position in the chain, starting at 0.
    pub seq: u64,
    /// sha256 over the canonical JSON of all fields except `id`.
    pub id: String,
    /// Previous receipt id, or "GENESIS".
    pub prev: String,
    pub event: ReceiptEvent,
    pub tenant: TenantId,
    /// The principal who acted.
    pub actor: PersonId,
    /// The command action, e.g. "workorder.complete".
    pub action: String,
    /// The entity the command acted on (id string).
    pub entity: String,
    /// The entity's revision after the mutation (0 for denials).
    pub revision: u64,
    /// Caller-supplied time (unix seconds). The core never reads
    /// a clock.
    pub timestamp: i64,
    /// Free-form detail: deny reasons, role names, vocabulary —
    /// evidence, never authority.
    pub detail: String,
}

/// A receipt before it is sealed into the chain: everything
/// except `seq`, `prev`, and the content `id`, which the chain
/// position determines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptDraft {
    pub event: ReceiptEvent,
    pub tenant: TenantId,
    pub actor: PersonId,
    pub action: String,
    pub entity: String,
    pub revision: u64,
    pub timestamp: i64,
    pub detail: String,
}

impl Receipt {
    /// Seal a draft at a chain position: compute the content id
    /// and produce the receipt.
    pub fn seal(draft: ReceiptDraft, seq: u64, prev: String) -> Receipt {
        let id = Self::compute_id(
            seq,
            &prev,
            draft.event,
            &draft.tenant,
            &draft.actor,
            &draft.action,
            &draft.entity,
            draft.revision,
            draft.timestamp,
            &draft.detail,
        );
        Receipt {
            seq,
            id,
            prev,
            event: draft.event,
            tenant: draft.tenant,
            actor: draft.actor,
            action: draft.action,
            entity: draft.entity,
            revision: draft.revision,
            timestamp: draft.timestamp,
            detail: draft.detail,
        }
    }

    /// Compute the content id for a receipt body.
    #[allow(clippy::too_many_arguments)]
    fn compute_id(
        seq: u64,
        prev: &str,
        event: ReceiptEvent,
        tenant: &TenantId,
        actor: &PersonId,
        action: &str,
        entity: &str,
        revision: u64,
        timestamp: i64,
        detail: &str,
    ) -> String {
        // serde_json without preserve_order serialises maps with
        // sorted keys; a struct serialises in field order. Either
        // way the encoding is deterministic for a fixed shape.
        let body = serde_json::json!({
            "seq": seq,
            "prev": prev,
            "event": event,
            "tenant": tenant,
            "actor": actor,
            "action": action,
            "entity": entity,
            "revision": revision,
            "timestamp": timestamp,
            "detail": detail,
        });
        let canonical = serde_json::to_string(&body).expect("receipt body serialises");
        hex::encode(Sha256::digest(canonical.as_bytes()))
    }

    pub fn recompute_id(&self) -> String {
        Self::compute_id(
            self.seq,
            &self.prev,
            self.event,
            &self.tenant,
            &self.actor,
            &self.action,
            &self.entity,
            self.revision,
            self.timestamp,
            &self.detail,
        )
    }
}

/// Verify an entire chain: sequence numbers, prev links, and every
/// content id recomputed. Returns the number of receipts verified.
pub fn verify_chain(receipts: &[Receipt]) -> Result<u64, String> {
    let mut prev = "GENESIS".to_string();
    for (i, r) in receipts.iter().enumerate() {
        if r.seq != i as u64 {
            return Err(format!("receipt {i}: seq {} out of order", r.seq));
        }
        if r.prev != prev {
            return Err(format!("receipt {i}: prev link broken"));
        }
        if r.id != r.recompute_id() {
            return Err(format!("receipt {i}: content id mismatch (tampered)"));
        }
        prev = r.id.clone();
    }
    Ok(receipts.len() as u64)
}

/// Standalone chain verification over serialised receipts: one
/// receipt as JSON per line, as an export file or an append-log
/// receipt stream would carry them. Needs no store and no kernel —
/// this is the verifier an auditor runs against an exported chain
/// (Phase 2 receipt hardening). Any parse failure, sequence break,
/// prev break, or content-id mismatch fails the whole input:
/// integrity is a property of the chain, not of a sample.
pub fn verify_chain_jsonl(input: &str) -> Result<u64, String> {
    verify_chain(&parse_chain_jsonl(input)?)
}

fn parse_chain_jsonl(input: &str) -> Result<Vec<Receipt>, String> {
    let mut receipts = Vec::new();
    for (n, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let receipt: Receipt = serde_json::from_str(line)
            .map_err(|e| format!("line {}: not a receipt: {e}", n + 1))?;
        receipts.push(receipt);
    }
    Ok(receipts)
}

/// An independently supplied expectation of where a chain ends:
/// how many receipts it holds, and the content id of its last
/// receipt. This is the HR-2a fix. `verify_chain` proves a chain
/// is internally consistent from GENESIS; it cannot prove the
/// chain is *complete*, because a tail-truncated chain is
/// consistent too. Completeness is a comparison, so the expected
/// end must come from a source independent of the artefact being
/// verified — the kernel's own chain (`Kernel::chain_head`), a
/// mesh peer's recorded head, a digest written down earlier.
/// An expectation derived from the export itself proves nothing
/// and is a caller error this type cannot detect; the discipline
/// is in where the value comes from, and the doc-comments at the
/// call sites are the contract.
///
/// `head` is `None` iff `count == 0`: the empty chain's head is
/// the `"GENESIS"` link itself, which has no content id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainHead {
    /// Number of receipts the chain must hold.
    pub count: u64,
    /// Content id of the receipt at position `count - 1`.
    pub head: Option<String>,
}

impl ChainHead {
    /// The expectation for a chain known in full: its length and
    /// its last receipt's content id.
    pub fn of(chain: &[Receipt]) -> ChainHead {
        ChainHead {
            count: chain.len() as u64,
            head: chain.last().map(|r| r.id.clone()),
        }
    }

    /// The expectation for an empty chain.
    pub fn empty() -> ChainHead {
        ChainHead {
            count: 0,
            head: None,
        }
    }
}

/// The head of one tenant's export stream: the tenant's
/// subsequence of the chain, as an expectation a page walk
/// can be checked against. `count` is how many receipts the
/// subsequence holds; `seq` and `head` are the global chain
/// position and the content id of its last receipt (both
/// `None` iff `count == 0` — the `ChainHead` coherence rule
/// in stream dress). The HR-2a discipline applies unchanged:
/// the value convicts a shortened walk only if the caller
/// keeps it independently of the walk itself. A page
/// response carries the head of the snapshot it was cut
/// from; a client that records a head from one moment and
/// checks a later walk against it holds exactly that
/// independence.
///
/// For a single-tenant store the export stream IS the
/// chain, and `ExportHead::chain_head` gives the `ChainHead`
/// the whole-chain verifier expects. For a multi-tenant
/// store the subsequence itself is bound to the chain by
/// `verify_tenant_export`, and this head is the walk's own
/// completeness expectation: the reassembled pages must
/// hold `count` receipts and end at `head`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportHead {
    /// Number of receipts in the export stream.
    pub count: u64,
    /// Global chain position of the stream's last receipt.
    pub seq: Option<u64>,
    /// Content id of the stream's last receipt.
    pub head: Option<String>,
}

impl ExportHead {
    /// The expectation for an empty export stream.
    pub fn empty() -> ExportHead {
        ExportHead {
            count: 0,
            seq: None,
            head: None,
        }
    }

    /// The whole-chain expectation this head carries when
    /// the stream is a whole chain (a single-tenant store):
    /// the same count and last content id in `ChainHead`'s
    /// shape, for `verify_chain_against_head`.
    pub fn chain_head(&self) -> ChainHead {
        ChainHead {
            count: self.count,
            head: self.head.clone(),
        }
    }
}

/// One bounded page of an export stream, with the stream's
/// head as of the same snapshot. The page and the head are
/// produced by one store read, so they describe one moment:
/// a walk that reassembles pages until it holds
/// `head.count` receipts ending at `head.head` has the
/// whole stream as of its last page's snapshot, and a walk
/// that stops short — or is handed pages out of order —
/// fails that check. `receipts` never holds more than the
/// `limit` the caller asked the store for: the bound is in
/// the read, not in a later truncation of a whole-stream
/// snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptPage {
    /// The page's receipts, in chain order.
    pub receipts: Vec<Receipt>,
    /// The export stream's head as of this page's snapshot.
    pub head: ExportHead,
}

/// Verify a chain's integrity *and* its completeness against an
/// independently supplied expected head. Internal verification
/// runs first (`verify_chain`); then the chain's length must
/// equal `expected.count` and its last receipt's content id must
/// equal `expected.head`. A tail-truncated chain — the HR-2a
/// finding — fails here even though it passes `verify_chain`:
/// its count and head name an earlier position than the
/// expectation. An extended chain fails the same way. An
/// incoherent expectation (a head id with count 0, or a count
/// with no head id) is itself an error, never a pass.
pub fn verify_chain_against_head(
    receipts: &[Receipt],
    expected: &ChainHead,
) -> Result<u64, String> {
    if (expected.count == 0) != expected.head.is_none() {
        return Err(format!(
            "expected head is incoherent: count {} with head {:?}",
            expected.count, expected.head
        ));
    }
    let n = verify_chain(receipts)?;
    if n != expected.count {
        return Err(format!(
            "chain holds {n} receipts but the expected head names {}: \
             the chain is truncated or extended",
            expected.count
        ));
    }
    match (&expected.head, receipts.last()) {
        (None, None) => Ok(n),
        (Some(want), Some(last)) if last.id == *want => Ok(n),
        (Some(want), Some(last)) => Err(format!(
            "chain head {} does not match the expected head {want}",
            last.id
        )),
        // The count check above already excludes these; the arms
        // exist so the match is exhaustive without a wildcard.
        (Some(_), None) => Err("chain is empty but the expected head names a receipt".to_string()),
        (None, Some(_)) => {
            Err("chain is non-empty but the expected head is the empty chain".to_string())
        }
    }
}

/// The expected-head verification over serialised receipts —
/// the form an auditor runs against an exported chain file,
/// with the expected head obtained out of band.
pub fn verify_chain_jsonl_against_head(input: &str, expected: &ChainHead) -> Result<u64, String> {
    verify_chain_against_head(&parse_chain_jsonl(input)?, expected)
}

/// Verify a per-tenant export against the full chain it was drawn
/// from. An export is honest iff: every exported receipt appears
/// in the chain at its own `seq` with an identical content id, the
/// export preserves chain order, every receipt in the export
/// belongs to the named tenant, and the export is *complete* — it
/// holds every receipt the chain holds for that tenant. The
/// completeness clause is the HR-2a split on this path: a
/// tail-truncated (or middle-dropped, or empty) export is made of
/// genuine receipts in order, so the first three clauses alone
/// pass it; only the count against the chain convicts it. The
/// full chain itself is verified first — an export from a broken
/// chain proves nothing.
pub fn verify_tenant_export(
    chain: &[Receipt],
    export: &[Receipt],
    tenant: &TenantId,
) -> Result<u64, String> {
    verify_chain(chain)?;
    let mut last_seq: Option<u64> = None;
    for r in export {
        if &r.tenant != tenant {
            return Err(format!(
                "export receipt {}: tenant {} is not the export tenant {tenant}",
                r.seq, r.tenant
            ));
        }
        if let Some(prev_seq) = last_seq {
            if r.seq <= prev_seq {
                return Err(format!("export receipt {}: out of chain order", r.seq));
            }
        }
        last_seq = Some(r.seq);
        match chain.get(r.seq as usize) {
            Some(c) if c.id == r.id && c == r => {}
            Some(_) => {
                return Err(format!(
                    "export receipt {}: does not match the chain at its seq",
                    r.seq
                ))
            }
            None => {
                return Err(format!(
                    "export receipt {}: beyond the end of the chain",
                    r.seq
                ))
            }
        }
    }
    let in_chain = chain.iter().filter(|r| &r.tenant == tenant).count() as u64;
    if export.len() as u64 != in_chain {
        return Err(format!(
            "export holds {} of the tenant's {in_chain} receipts in the chain: \
             the export is incomplete (truncated)",
            export.len()
        ));
    }
    Ok(export.len() as u64)
}
