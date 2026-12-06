//! Resource, ResourceNeed, ResourceOffer, ResourceCommitment,
//! InventoryObservation (mission §13, Phase 4).
//!
//! The source's resources system, with the domain removed
//! (autopsy rows 31–34): a named board of gear for one camp
//! (`resource_lists`), an item with a target quantity
//! (`resources.quantity_needed`), a member listing unlisted gear
//! (the same row with the target removed, `offered_by`), and a
//! claim against either ("I'll bring N", `resource_claims`).
//! Behind all four sits the retired kitchen board (autopsy R2,
//! security F-06): the whole board as ONE JSON value in a single
//! `page_content` row, overwritten whole on every save.
//!
//! Here there is no board and no document. A need, an offer, and
//! a commitment are separate revisioned entities, each mutated
//! only by its own typed command through the kernel. Two editors
//! cannot silently overwrite each other because there is nothing
//! shared to overwrite: the loser of a race gets a typed
//! conflict (ST-06). And totals — how much of a need is covered,
//! how much has actually arrived — are *derived* from the
//! commitment and observation records by the pure functions at
//! the bottom of this file, never stored (autopsy row 34: the
//! source itself kept totals derived; the board was the
//! exception, and the board is what died).

use crate::id::{
    InventoryObservationId, PersonId, ResourceCommitmentId, ResourceId, ResourceNeedId,
    ResourceOfferId, Revision, TenantId,
};
use serde::{Deserialize, Serialize};

/// A kind of thing a tenant tracks quantities of: gear, food,
/// supplies. `unit` is what one quantity counts ("tent",
/// "crate", "kg") — tenant vocabulary, carried as data; the
/// engine never interprets it (§4).
///
/// The source's `resource_lists` grouping (row 31: a named
/// board, stewardship display-only) is a collection of
/// resources; collections are Entity/Relationship machinery
/// (Phase 7), not a resource property, so no list id lives
/// here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    pub id: ResourceId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub name: String,
    pub unit: String,
}

/// A stated need for a quantity of one resource (autopsy
/// row 32).
///
/// A need has no stored lifecycle state. Whether it is covered
/// is a derived fact — [`committed_quantity`] over the
/// commitments answering it — and the core does not store
/// derived facts (the same rule that keeps Milestone
/// achievement underived, Phase 2). Closing or cancelling a
/// need is a command this phase does not define; named in the
/// phase journal as undesigned rather than improvised.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceNeed {
    pub id: ResourceNeedId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub resource: ResourceId,
    /// Target amount needed. Positive (schema-enforced).
    pub quantity: u64,
    /// Who states the need. Subject-checked at posting: a
    /// self-only capability posts needs only for its holder.
    pub requested_by: PersonId,
}

/// An offer of a quantity of one resource (autopsy row 33: a
/// member listing gear, the need's target removed).
///
/// `claimed` is the claim ledger, and it is deliberately a
/// field of this entity rather than a sum computed from the
/// commitment set — the same reasoning as `seats_taken`
/// (Phase 3, ST-03): the claim against it is a single
/// expected-revision commit on this entity, made inside the
/// same kernel transaction that creates the Commitment. There
/// is no store method that reports an offer's unclaimed
/// quantity as an invitation to act, and no path that writes
/// `claimed` outside the accept/cancel transactions — a client
/// cannot observe the remaining quantity and then act on the
/// observation, because the observation and the act are the
/// same command. What `claimed` is NOT is a stored total of
/// the board: need coverage is derived from commitments (see
/// [`committed_quantity`]), never read from this field by a
/// projection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceOffer {
    pub id: ResourceOfferId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub resource: ResourceId,
    /// Total amount offered. Positive (schema-enforced).
    pub quantity: u64,
    /// Amount currently committed against this offer.
    /// Incremented by `AcceptOffer`, decremented by
    /// `CancelCommitment`, each inside that command's
    /// expected-revision transaction — nowhere else.
    /// Invariant: `claimed <= quantity`, enforced at claim time
    /// inside the transaction; an accept that would break it is
    /// a typed denial, never a partial claim.
    pub claimed: u64,
    /// Who offers. The commitments created against this offer
    /// bind this person.
    pub offered_by: PersonId,
    /// The need this offer answers, when it is targeted
    /// (autopsy row 32's row). `None` is an open offer (row 33:
    /// unlisted gear, no target). When set, the need is for
    /// this same resource — the kernel refuses a mismatched
    /// target at posting.
    pub need: Option<ResourceNeedId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommitmentState {
    /// The quantity is claimed against the offer and owed.
    Active,
    /// The bound person delivered; recorded by
    /// `FulfilCommitment`. Terminal: the claim against the
    /// offer stands (the quantity was consumed by delivery).
    Fulfilled,
    /// The commitment was released by `CancelCommitment`.
    /// Terminal: the claimed quantity returns to the offer in
    /// the same transaction.
    Cancelled,
}

/// A commitment created by accepting an offer (autopsy row 34:
/// the claim — "I'll bring N"). The source treated the claim
/// itself as the confirmation; the mission's model (§14:
/// `OfferResource`, `AcceptResourceOffer`) separates the two
/// acts, so willingness (the offer) becomes obligation (this)
/// only on acceptance.
///
/// The bound person is the offer's `offered_by`: acceptance is
/// the counterparty's act, the obligation is the offerer's.
/// Fulfilment and cancellation are therefore subject-checked
/// against `person` — the bound party, or an any-subject
/// steward acting for them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceCommitment {
    pub id: ResourceCommitmentId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub offer: ResourceOfferId,
    /// The need this commitment answers: the offer's target
    /// when targeted, else the need named at acceptance, else
    /// `None` (a commitment to bring gear generally).
    pub need: Option<ResourceNeedId>,
    /// Amount claimed against the offer by this commitment.
    /// Positive (schema-enforced) and never more than the
    /// offer's unclaimed remainder at claim time.
    pub quantity: u64,
    /// The person bound to deliver: the offerer.
    pub person: PersonId,
    pub state: CommitmentState,
}

/// One observation of how much of a resource is actually on
/// hand (mission §13; autopsy row 34's derived totals are
/// computed from records like these and the commitments, never
/// stored as a board value).
///
/// An observation is evidence, not state: recording one mutates
/// no need, offer, or commitment, and an observation itself is
/// never mutated after recording (its revision stays at 1 —
/// a later count is a new observation, not an edit; the
/// history of counts is the inventory's memory). Zero is a
/// meaningful observation ("the shed is empty") and is
/// schema-valid here, unlike needs/offers/claims.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryObservation {
    pub id: InventoryObservationId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub resource: ResourceId,
    pub quantity: u64,
    /// Who counted. Subject-checked at recording.
    pub observed_by: PersonId,
    /// Caller-supplied time of the count (the core never reads
    /// a clock; this is the `now` the recording command ran
    /// under, stored so the record carries its own time).
    pub observed_at: i64,
}

/// Derived total: the quantity currently committed toward a
/// set of commitments — active plus fulfilled, cancelled
/// excluded (a cancelled commitment covers nothing). Pure
/// projection over the commitment record; this is how a need's
/// coverage is read, and it is computed at read time precisely
/// so it can never disagree with the record (autopsy row 34).
pub fn committed_quantity(commitments: &[ResourceCommitment]) -> u64 {
    commitments
        .iter()
        .filter(|c| c.state != CommitmentState::Cancelled)
        .map(|c| c.quantity)
        .sum()
}

/// Derived total: the quantity actually delivered — fulfilled
/// commitments only. Pure projection, same reasoning as
/// [`committed_quantity`].
pub fn fulfilled_quantity(commitments: &[ResourceCommitment]) -> u64 {
    commitments
        .iter()
        .filter(|c| c.state == CommitmentState::Fulfilled)
        .map(|c| c.quantity)
        .sum()
}
