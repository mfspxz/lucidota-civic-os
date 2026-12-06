//! Mesh replication (mission §§11, 12, 26, 27; Phase 10).
//!
//! Mesh uses the SAME entities and commands as every other
//! deployment form (§11: "Do not build mesh-specific CRUD").
//! What crosses the wire is a **signed operation**: the
//! receipted outcome of one command at its origin node — the
//! command itself, the principal who ran it, and the origin's
//! receipt for it, carrying the origin's chain position.
//!
//! A receiving node is never obliged by a signature. It
//! validates independently (§11): signature, tenant boundary,
//! origin authority (is this origin a declared peer *for this
//! tenant*?), then — by re-executing the command through the
//! ordinary kernel pipeline against the receiver's own state —
//! schema, capability, policy, revision ancestry and state
//! transition. Three verdicts are possible, and they are the
//! verdicts §12 named:
//!
//! - **Applied** — the receiver's kernel executed the command;
//!   the import is the receiver's own receipted act, its
//!   receipt naming the origin.
//! - **RejectedRemote** — the receiver's kernel would deny
//!   this operation (bad signature, undeclared peer, failed
//!   authorization re-check, incoherent envelope). It is not
//!   applied, ever, and the rejection is recorded.
//! - **Conflicted** — the operation was legitimate at its
//!   origin and is authorized here, but the two nodes' states
//!   have diverged (revision ancestry, capacity, lifecycle
//!   state). Both versions survive: the local entity stands,
//!   the remote operation is preserved whole in a
//!   [`ConflictRecord`], and the entity's posture becomes
//!   `Conflicted` (Phase 9's vocabulary). Resolution is a
//!   later explicit command — never an automatic
//!   last-write-wins (§11).
//!
//! Signatures are Ed25519 via `ed25519-dalek` — the estate's
//! signature primitive (ref-keystore, ref-verified-context,
//! the proof-ledger's WSIG). Hand-rolled crypto is forbidden;
//! this module is the thin typed wrapper, nothing more.
//!
//! **The re-verdict model** (post-Phase 12 follow-up; the
//! Phase 10 journal's named gap, Phase 12's open item 2).
//! The applied-op registry records the *first* verdict on a
//! remote operation and never revises it — that record is
//! history, and `record_applied` refuses a second entry. But
//! a first verdict is not the last word about an operation:
//! a `Conflicted` verdict is a question, and
//! `ResolveConflict` answers it — after which the registry
//! still says `Conflicted` about an operation that has since
//! landed or been superseded, and a local claim displaced by
//! a resolution has no verdict record anywhere (its
//! compensation is an ordinary command on the chain, but
//! nothing names it *as* the compensation). A **re-verdict**
//! ([`ReVerdictRecord`]) closes that gap without rewriting
//! anything: an append-only, revisioned record stating the
//! post-merge disposition of one executed command —
//! [`ReVerdict::Stands`], [`ReVerdict::CompensatedBy`] (the
//! compensating command named verbatim, with its op id), or
//! [`ReVerdict::Superseded`] (§12's name for the remote op
//! that lost to the local version). The *effective* verdict
//! on an operation ([`EffectiveVerdict`]) is a fold: the
//! latest re-verdict where one exists, the registry verdict
//! where none does. Re-verdicts are recorded only against a
//! *resolved* conflict, only for a party to it, and a
//! `CompensatedBy` must name a compensating command that
//! actually executed at this node — the model records
//! settlements, it does not invent them. Like conflict
//! resolution, a re-verdict is a node-local act: it is
//! receipted on this node's chain and does not replicate;
//! each node records the dispositions of the claims as
//! settled at that node.

use crate::command::Command;
use crate::id::{PersonId, Revision, TenantId};
use crate::identity::AuthenticatedPrincipal;
use crate::receipt::Receipt;
use crate::sync::SyncEntityKind;
use crate::verdict::{BoundaryViolation, DenyReason, UnknownReason};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// A mesh node's identity name. Node identity is deployment
/// state (§11: NodeId, NodeIdentity, KnownPeers,
/// ReplicationPolicy, TrustState) — it names the *node*, never
/// a person, and holding one confers no authority by itself
/// (§10: network position is not authority).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub String);

impl NodeId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A conflict record's id: sha256 over the canonical JSON of
/// (op id, tenant, entity kind, entity id) — derived, never
/// invented (the occurrence-id rule: an id that is a pure
/// function of its inputs is computed, not minted).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ConflictId(pub String);

impl ConflictId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConflictId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One node's signing identity: an Ed25519 keypair and its
/// node name. The secret half is deployment secret material —
/// it lives in the kernel's memory only, is never serialised,
/// never enters the store or the append log, and never crosses
/// the wire. What crosses the wire is the public half, inside
/// [`PeerDeclaration`]s other nodes hold.
pub struct NodeIdentity {
    pub node: NodeId,
    signing_key: SigningKey,
}

impl NodeIdentity {
    /// Provision an identity from a 32-byte seed held by the
    /// deployment's keystore (the estate's key machinery —
    /// ref-keystore — is where seeds live; the core accepts
    /// the seed, it does not manage key storage).
    pub fn from_seed_bytes(node: NodeId, seed: &[u8; 32]) -> Self {
        Self {
            node,
            signing_key: SigningKey::from_bytes(seed),
        }
    }

    /// Generate a fresh identity (deployment provisioning).
    pub fn generate(node: NodeId) -> Self {
        Self {
            node,
            signing_key: SigningKey::generate(&mut rand_core::OsRng),
        }
    }

    /// The public half, hex — the value a [`PeerDeclaration`]
    /// carries.
    pub fn public_key_hex(&self) -> String {
        hex::encode(self.signing_key.verifying_key().to_bytes())
    }

    fn sign(&self, bytes: &[u8]) -> String {
        hex::encode(self.signing_key.sign(bytes).to_bytes())
    }
}

/// A declaration, held by a receiving node, that one origin
/// node is a peer *for one tenant*, together with the public
/// key its operations must verify against. Peer declarations
/// are deployment records (§11's KnownPeers): they are
/// recorded at kernel bind, like bootstrap grants, and a
/// rebind that disagrees with the record refuses to start —
/// silently re-keying a peer is not a configuration change,
/// it is a different trust decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerDeclaration {
    pub node: NodeId,
    pub tenant: TenantId,
    /// Ed25519 public key, hex (32 bytes).
    pub public_key: String,
}

/// The revocation of one [`PeerDeclaration`] (follow-up 17):
/// the ceremony Phase 10 named missing ("revocation and key
/// rotation have no ceremony"). A revocation is a deployment
/// record of the same class as the declaration it retires —
/// written to the store by the kernel at an operator's act,
/// never a tenant-chain receipt — and it is append-only in
/// the same way: the declaration stays in the log's history,
/// the revocation is a *later* record that ends its force.
/// The record names the exact declaration it retires (node,
/// tenant, key): a revocation cannot retire a declaration
/// it does not name, and a declaration recorded after a
/// revocation (a re-pairing — with a rotated key, or
/// deliberately with the same key) stands on its own order
/// in the log. Key rotation is therefore not a primitive:
/// it is revoke, then pair with the new key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRevocation {
    pub node: NodeId,
    pub tenant: TenantId,
    /// The public key of the declaration retired, hex.
    pub public_key: String,
}

/// The signed operation's payload: everything a receiver
/// needs to validate and re-execute, and nothing it must
/// trust. The canonical serialisation of this struct is the
/// signed byte string (struct field order is deterministic —
/// the same discipline as `Receipt::compute_id`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpEnvelope {
    /// The node that executed the command.
    pub origin: NodeId,
    /// The tenant the command belongs to. Must agree with the
    /// command's own tenant, the receipt's tenant, and the
    /// peer declaration the receiver checks — disagreement is
    /// incoherence, and incoherence is rejected.
    pub tenant: TenantId,
    /// The origin receipt's position in the origin's chain.
    /// Op identity is (origin, origin_seq, digest): a chain
    /// position names exactly one honest operation, so a
    /// second, different operation claiming it is an
    /// equivocation, not a duplicate.
    pub origin_seq: u64,
    /// The principal who ran the command at the origin. The
    /// receiver re-checks this principal's authority against
    /// its own state; the envelope's say-so is not authority.
    pub principal: AuthenticatedPrincipal,
    /// The command, verbatim. Re-executed by the receiver.
    pub command: Command,
    /// The origin's receipt for the command — the origin's
    /// evidence that the act happened there, with its chain
    /// position and content id. The receiver verifies the
    /// receipt's internal integrity (its id recomputes) but
    /// treats its *claims* the way it treats the command's:
    /// as input to its own validation, not as fact.
    pub receipt: Receipt,
}

impl OpEnvelope {
    /// The canonical bytes the signature covers.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self)
            .expect("op envelope serialises")
            .into_bytes()
    }

    /// sha256 over the canonical bytes — the digest half of
    /// the op identity.
    pub fn digest(&self) -> String {
        hex::encode(Sha256::digest(self.canonical_bytes()))
    }

    /// The op identity: origin + chain position (+ digest,
    /// checked wherever identity is asserted).
    pub fn op_id(&self) -> String {
        format!("{}#{}", self.origin, self.origin_seq)
    }
}

/// An operation in transit: the envelope plus its origin's
/// Ed25519 signature over the envelope's canonical bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOp {
    pub envelope: OpEnvelope,
    /// Ed25519 signature, hex (64 bytes).
    pub signature: String,
}

impl SignedOp {
    /// Sign an envelope with the origin node's identity.
    pub fn sign(identity: &NodeIdentity, envelope: OpEnvelope) -> SignedOp {
        let signature = identity.sign(&envelope.canonical_bytes());
        SignedOp {
            envelope,
            signature,
        }
    }

    pub fn op_id(&self) -> String {
        self.envelope.op_id()
    }

    pub fn digest(&self) -> String {
        self.envelope.digest()
    }

    /// Verify the signature against a peer declaration's
    /// public key. Strict verification: the receiving
    /// boundary rejects weak/non-canonical key material
    /// rather than reasoning about it.
    pub fn verify(&self, public_key_hex: &str) -> bool {
        let Ok(key_bytes) = hex::decode(public_key_hex) else {
            return false;
        };
        let Ok(key_array): Result<[u8; 32], _> = key_bytes.try_into() else {
            return false;
        };
        let Ok(verifying_key) = VerifyingKey::from_bytes(&key_array) else {
            return false;
        };
        let Ok(sig_bytes) = hex::decode(&self.signature) else {
            return false;
        };
        let Ok(sig_array): Result<[u8; 64], _> = sig_bytes.try_into() else {
            return false;
        };
        let signature = Signature::from_bytes(&sig_array);
        verifying_key
            .verify_strict(&self.envelope.canonical_bytes(), &signature)
            .is_ok()
    }
}

/// The origin node's outbox record (§12: a local node records
/// "operation, local receipt, causal parent, sync state" —
/// this is the operation half of that record). Written by the
/// kernel for every executed command that may replicate, at
/// the moment its receipt is appended, so export is a read of
/// committed history, never a reconstruction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpRecord {
    pub tenant: TenantId,
    /// The receipt's chain position on the origin — the
    /// op's `origin_seq`.
    pub receipt_seq: u64,
    pub receipt_id: String,
    /// Who ran the command (the receipt's actor, with the
    /// session's assurance and tenant binding).
    pub principal: AuthenticatedPrincipal,
    pub command: Command,
}

/// The verdict a receiver reached about a remote operation,
/// as recorded in its applied-op registry — the registry is
/// what makes import idempotent: replaying an op returns its
/// recorded verdict instead of re-deciding it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordedVerdict {
    Applied,
    /// §12's `RejectedRemote`, earning its definition: the
    /// string is the rejection reason's debug form (the full
    /// typed reason is on the receiver's chain, in the
    /// rejection receipt's detail).
    RejectedRemote(String),
    Conflicted(ConflictId),
}

/// One entry of a receiver's applied-op registry: the op
/// identity, its digest, and the verdict reached. Keyed by
/// op id; the digest is what separates a replay (same op —
/// return the verdict) from an equivocation (same id,
/// different content — reject the newcomer).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedOpRecord {
    pub op_id: String,
    pub tenant: TenantId,
    pub origin: NodeId,
    pub origin_seq: u64,
    pub digest: String,
    pub verdict: RecordedVerdict,
}

/// Why a remote operation was rejected. Every variant is a
/// validation failure *before or at* re-execution's
/// authorization stages — state divergence is not here,
/// because divergence is a conflict, not a rejection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RejectionReason {
    /// The signature does not verify against the declared
    /// peer's public key.
    BadSignature,
    /// The origin is not a declared peer for this tenant.
    UndeclaredPeer,
    /// The origin was a declared peer for this tenant and
    /// the declaration was revoked (follow-up 17): the peer
    /// is known, named, and no longer trusted. Distinct
    /// from `UndeclaredPeer` so the verdict registry records
    /// *that trust was withdrawn*, not that it never was.
    PeerRevoked,
    /// The receiver does not host the op's tenant.
    UnknownTenant,
    /// The op id (origin + chain position) is already
    /// recorded with a different digest: the origin has
    /// equivocated, or the op was forged with a real
    /// position. The first record stands.
    OpIdCollision,
    /// The command is one replication never carries (tenant
    /// provisioning and node-local sync bookkeeping are
    /// deployment/local acts, not shared state).
    NonReplicableCommand,
    /// The envelope's parts disagree with each other
    /// (tenant, actor, chain position, receipt integrity).
    IncoherentEnvelope(String),
    /// Re-execution reached the pipeline and was denied on
    /// authorization grounds: capability, policy, schema,
    /// authentication, not-found. The receiver's kernel would
    /// deny this operation, so it does not apply — however
    /// valid the signature is.
    AuthorizationDenied(DenyReason),
    /// Re-execution found the named entity under a different
    /// tenant boundary at the receiver.
    BoundaryViolation(BoundaryViolation),
}

/// The full outcome of `Kernel::import_op`. Only `Applied`
/// applied the remote operation (through the ordinary
/// pipeline — the receipt is the receiver's own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Applied(Receipt),
    RejectedRemote {
        reason: RejectionReason,
        /// The receiver-chain receipt recording the rejection,
        /// when the op's tenant exists here to carry one.
        receipt: Option<Receipt>,
    },
    Conflicted {
        conflict: ConflictId,
        /// The receiver-chain receipt recording the detection.
        receipt: Receipt,
    },
    /// This op was already imported and its verdict stands;
    /// nothing was re-decided and nothing was appended.
    AlreadyRecorded(RecordedVerdict),
    /// Infrastructure failure mid-validation. Nothing about
    /// the op was decided; a later replay may succeed.
    Unknown(UnknownReason),
}

impl ImportOutcome {
    pub fn is_applied(&self) -> bool {
        matches!(self, ImportOutcome::Applied(_))
    }
}

/// Which side of a conflict a resolution kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictWinner {
    /// The local version stands; the remote operation is
    /// superseded (§12's `Superseded` — a verdict about the
    /// remote op, recorded here and in the registry).
    Local,
    /// The remote operation was re-executed against current
    /// local state (its expected revision translated) and
    /// won; the local version it displaced stays inspectable
    /// in this record and on the local chain.
    Remote,
}

/// A preserved divergence (§11: "Conflict is preserved
/// explicitly"). The local version is the live entity; the
/// remote version is this record — the full signed operation
/// that produced it (command + origin receipt + principal),
/// inspectable by anyone who can read the record. Resolution
/// changes `state`, never the preserved operation: a resolved
/// conflict keeps its evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub id: ConflictId,
    pub tenant: TenantId,
    pub revision: Revision,
    /// The entity the two versions dispute.
    pub entity_kind: SyncEntityKind,
    pub entity_id: String,
    /// The remote operation, preserved whole.
    pub origin: NodeId,
    pub origin_seq: u64,
    pub origin_receipt: Receipt,
    pub principal: AuthenticatedPrincipal,
    pub command: Command,
    /// The expected revision the remote command carried, if
    /// it carried one — the base both versions diverged from.
    pub remote_expected_revision: Option<Revision>,
    /// The disputed entity's revision at the receiver when
    /// the divergence was detected.
    pub local_revision: u64,
    pub state: ConflictState,
    pub detected_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictState {
    Open,
    Resolved {
        winner: ConflictWinner,
        resolved_by: PersonId,
        resolved_at: i64,
    },
}

impl ConflictRecord {
    /// Derive the record's id from the op identity and the
    /// disputed entity — the same (op, entity) pair detected
    /// twice is the same conflict.
    pub fn derive_id(
        op_id: &str,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> ConflictId {
        let body = serde_json::json!({
            "op": op_id,
            "tenant": tenant,
            "kind": kind.name(),
            "entity": entity_id,
        });
        let canonical = serde_json::to_string(&body).expect("conflict id body serialises");
        ConflictId(hex::encode(Sha256::digest(canonical.as_bytes())))
    }
}

/// A re-verdict record's id: sha256 over the canonical JSON
/// of (subject op id, basis conflict id) — derived, never
/// invented, and stable across the record's revisions (the
/// ConflictId discipline: a record's identity is a pure
/// function of what it is about).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReVerdictId(pub String);

impl ReVerdictId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ReVerdictId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The post-merge disposition of one executed command — the
/// re-verdict model's whole vocabulary. Every conflicted
/// command earns exactly one of these per settlement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReVerdict {
    /// The command's effect is part of this node's merged
    /// state: the claim stands.
    Stands,
    /// The command's effect was deliberately undone by the
    /// named compensating command — an ordinary command,
    /// executed at this node, identified by its op id and
    /// carried verbatim. Compensation is a fact about two
    /// executions, so the record names both.
    CompensatedBy {
        command: Command,
        /// The compensating command's op identity at this
        /// node (`{node}#{receipt_seq}` in this node's op
        /// log).
        by_op_id: String,
    },
    /// §12's `Superseded`: the remote operation lost to the
    /// local version at resolution. It never executed here,
    /// so there is nothing to compensate — its disposition
    /// is that the local version stands in its place.
    Superseded,
}

/// One re-verdict: the post-merge disposition of one
/// executed command, recorded against the resolved conflict
/// that settled it. Append-only and revisioned like every
/// mesh record: a later settlement may re-verdict the same
/// command (the record commits a new revision), the
/// original registry verdict is never touched, and the
/// append log preserves every revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReVerdictRecord {
    pub id: ReVerdictId,
    pub tenant: TenantId,
    pub revision: Revision,
    /// The executed command's op identity (`{origin}#{seq}`)
    /// — a remote operation's envelope id, or a local
    /// operation's id in this node's own op log.
    pub subject_op_id: String,
    /// The resolved conflict this settlement is based on.
    pub conflict: ConflictId,
    pub verdict: ReVerdict,
    /// Who recorded the re-verdict (the resolver).
    pub decided_by: PersonId,
    pub decided_at: i64,
}

impl ReVerdictRecord {
    /// Derive the record's id from its subject and its basis
    /// conflict — the same (subject, conflict) pair
    /// re-verdicted twice is the same record, revised.
    pub fn derive_id(subject_op_id: &str, conflict: &ConflictId) -> ReVerdictId {
        let body = serde_json::json!({
            "subject": subject_op_id,
            "conflict": conflict,
        });
        let canonical = serde_json::to_string(&body).expect("re-verdict id body serialises");
        ReVerdictId(hex::encode(Sha256::digest(canonical.as_bytes())))
    }
}

/// The effective verdict on one operation: what a reader
/// should believe about it *now*. The registry's first
/// verdict stands as history; a re-verdict, where one
/// exists, is the later word about the same operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectiveVerdict {
    /// Registry verdict, unrevised: the operation applied.
    Applied,
    /// Registry verdict, unrevised: the operation was
    /// rejected at import (reason is the registry's recorded
    /// debug form, as in [`RecordedVerdict::RejectedRemote`]).
    RejectedRemote(String),
    /// Registry verdict, unrevised: the operation is under
    /// an open (or resolved-but-not-yet-re-verdicted)
    /// conflict.
    Conflicted(ConflictId),
    /// Re-verdicted: the claim stands in the merged state.
    Stands,
    /// Re-verdicted: the claim was undone by the named
    /// compensating command.
    CompensatedBy { command: Command, by_op_id: String },
    /// Re-verdicted: the remote operation was superseded by
    /// the local version at resolution.
    Superseded,
}

/// Why a re-verdict could not be recorded. Every variant is
/// a validation failure *before* any write: the model
/// records settlements that happened, so a re-verdict
/// naming a settlement that did not happen is refused, not
/// stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReVerdictError {
    /// No conflict with this id exists in the tenant.
    UnknownConflict,
    /// The basis conflict is still open: a re-verdict states
    /// a settled disposition, and an open conflict has none.
    ConflictStillOpen,
    /// The subject operation is not a party to the basis
    /// conflict — neither its preserved remote operation nor
    /// a local operation disputing the conflict's entity.
    SubjectNotParty,
    /// A `CompensatedBy` names a compensating operation that
    /// is not in this node's op log (or names one from
    /// another node): compensation is a local execution, and
    /// an execution this node never performed cannot
    /// compensate anything here.
    UnknownCompensatingOp,
    /// The compensating op id resolves, but the command it
    /// executed is not the command the re-verdict names.
    CompensatorMismatch,
    /// This kernel has no node identity, so it holds no op
    /// log to validate local parties or compensations
    /// against.
    NoNodeIdentity,
    StoreUnavailable(String),
}

/// Mesh-level failures of the export/bind surface (import has
/// its own outcome type — a bad op is data, not an error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// Export was asked of a kernel with no node identity: a
    /// node that cannot sign cannot originate operations.
    NoNodeIdentity,
    /// A peer declaration at bind disagrees with the record
    /// already held (same node + tenant, different key).
    PeerDisagreement {
        node: NodeId,
        tenant: TenantId,
    },
    /// A revocation was asked for a (tenant, node) that has
    /// no peer record at all — no declaration stands and no
    /// revocation stands. There is nothing to revoke, and
    /// the refusal is typed so the operator can tell "never
    /// paired" from "already revoked" (follow-up 17).
    PeerNotDeclared {
        node: NodeId,
        tenant: TenantId,
    },
    /// A revocation was asked for a (tenant, node) whose
    /// declaration already stands revoked: the ceremony is
    /// not idempotent, because a second revocation record
    /// would claim a second act that did not happen
    /// (follow-up 17).
    PeerAlreadyRevoked {
        node: NodeId,
        tenant: TenantId,
    },
    StoreUnavailable(String),
}

/// Whether a command may cross the mesh at all. Tenant
/// provisioning is a deployment act (peers provision the same
/// tenant from the same configuration; the tenant's *state*
/// is what replicates), sync posture commands are node-local
/// bookkeeping (posture is each node's own claim about
/// itself), and conflict resolution is a local act whose
/// *effect* — the re-executed command, when the remote side
/// wins — is recorded as a fresh local operation by the
/// ordinary op-log hook.
pub fn replicable_command(cmd: &Command) -> bool {
    !matches!(
        cmd,
        Command::CreateTenant { .. }
            | Command::QueueForSync { .. }
            | Command::WithdrawFromSync { .. }
            | Command::ResolveConflict { .. }
            // Relationship declarations (follow-up 6) are
            // node-local trust acts between co-hosted tenants:
            // a declaration's meaning depends on the *other*
            // tenant's records on this node, so exporting one
            // side alone would ship a half-fact a peer could
            // mistake for a relationship.
            | Command::DeclareRelationship { .. }
            | Command::RevokeRelationship { .. }
            // Tenant lifecycle administration (follow-up 5) is
            // a local deployment act for the same reason
            // provisioning is: peers retire their own copy of a
            // tenant by their own decision, and a remote op
            // arriving against a locally archived tenant is
            // preserved as a conflict (the kernel classifies
            // `TenantArchived` as state divergence), not lost.
            | Command::ArchiveTenant { .. }
            | Command::UnarchiveTenant { .. }
    )
}

/// The entity a command primarily acts on, as a sync kind +
/// id — the mesh counterpart of the kernel's
/// `command_object_id`, with the kind taken from the command
/// (not the capability's object type): `ReserveOccurrence`
/// disputes the *occurrence* (its capacity counter is the
/// contended state), `AcceptOffer` disputes the *offer* (its
/// claimed counter), whatever entity each creates is named by
/// its own creation op.
pub fn command_entity(cmd: &Command) -> Option<(SyncEntityKind, String)> {
    use SyncEntityKind as K;
    let pair = match cmd {
        Command::CreateTenant { .. } => return None,
        // Follow-up 5: lifecycle commands act on the tenant
        // itself, which has no sync entity kind — and they are
        // non-replicable, so no op ever asks.
        Command::ArchiveTenant { .. } => return None,
        Command::UnarchiveTenant { .. } => return None,
        Command::CreatePerson { person, .. } => (K::Person, person.to_string()),
        Command::CreateOrganization { organization, .. } => {
            (K::Organization, organization.to_string())
        }
        Command::GrantMembership { membership, .. } => (K::Membership, membership.to_string()),
        Command::AssignRole { membership, .. } => (K::Membership, membership.to_string()),
        Command::CreateProject { project, .. } => (K::Project, project.to_string()),
        Command::CreateWorkOrder { work_order, .. } => (K::WorkOrder, work_order.to_string()),
        Command::AssignWorkOrder { assignment, .. } => (K::Assignment, assignment.to_string()),
        Command::AcceptAssignment { assignment, .. } => (K::Assignment, assignment.to_string()),
        Command::DeclineAssignment { assignment, .. } => (K::Assignment, assignment.to_string()),
        Command::CompleteWorkOrder { work_order, .. } => (K::WorkOrder, work_order.to_string()),
        Command::VerifyWorkOrder { work_order, .. } => (K::WorkOrder, work_order.to_string()),
        Command::RejectAssignment { assignment, .. } => (K::Assignment, assignment.to_string()),
        Command::AddDependency { dependency, .. } => (K::Dependency, dependency.to_string()),
        Command::RemoveDependency { dependency, .. } => (K::Dependency, dependency.to_string()),
        Command::CreateMilestone { milestone, .. } => (K::Milestone, milestone.to_string()),
        Command::AchieveMilestone { milestone, .. } => (K::Milestone, milestone.to_string()),
        Command::CreatePlace { place, .. } => (K::Place, place.to_string()),
        Command::CreateEvent { event, .. } => (K::Event, event.to_string()),
        Command::DefineSchedule { schedule, .. } => (K::Schedule, schedule.to_string()),
        Command::ReserveOccurrence { occurrence, .. } => (K::Occurrence, occurrence.to_string()),
        Command::CancelReservation { reservation, .. } => (K::Reservation, reservation.to_string()),
        Command::RegisterResource { resource, .. } => (K::Resource, resource.to_string()),
        Command::PostNeed { need, .. } => (K::ResourceNeed, need.to_string()),
        Command::PostOffer { offer, .. } => (K::ResourceOffer, offer.to_string()),
        Command::AcceptOffer { offer, .. } => (K::ResourceOffer, offer.to_string()),
        Command::FulfilCommitment { commitment, .. } => {
            (K::ResourceCommitment, commitment.to_string())
        }
        Command::CancelCommitment { commitment, .. } => {
            (K::ResourceCommitment, commitment.to_string())
        }
        Command::RecordObservation { observation, .. } => {
            (K::InventoryObservation, observation.to_string())
        }
        Command::DefineForm { form, .. } => (K::FormDefinition, form.to_string()),
        Command::SubmitForm { submission, .. } => (K::Submission, submission.to_string()),
        Command::ReviewSubmission { submission, .. } => (K::Submission, submission.to_string()),
        Command::AttachFile { file, .. } => (K::FileReference, file.to_string()),
        Command::GrantFileAccess { file, .. } => (K::FileReference, file.to_string()),
        // The grant's own posture is its file's (Phase 9's
        // exclusion); a revocation dispute is recorded against
        // the grant id under the file kind — the record is
        // inspectable, and no posture record is keyed by it.
        Command::RevokeFileAccess { grant, .. } => (K::FileReference, grant.to_string()),
        Command::SendMessage { message, .. } => (K::Message, message.to_string()),
        Command::SetNotificationPreference { preference, .. } => {
            (K::NotificationPreference, preference.to_string())
        }
        Command::QueueNotification { entry, .. } => (K::OutboxEntry, entry.to_string()),
        Command::MarkDelivered { entry, .. } => (K::OutboxEntry, entry.to_string()),
        Command::MarkFailed { entry, .. } => (K::OutboxEntry, entry.to_string()),
        Command::CreateDocument { document, .. } => (K::ContentDocument, document.to_string()),
        Command::ReviseDocument { document, .. } => (K::ContentDocument, document.to_string()),
        Command::PublishDocument { document, .. } => (K::ContentDocument, document.to_string()),
        Command::WithdrawDocument { document, .. } => (K::ContentDocument, document.to_string()),
        Command::QueueForSync { .. }
        | Command::WithdrawFromSync { .. }
        | Command::ResolveConflict { .. }
        | Command::DeclareRelationship { .. }
        | Command::RevokeRelationship { .. } => return None,
    };
    Some(pair)
}

/// The expected revision a command carries, if any. Every
/// revisioned command carries exactly one, and it names the
/// command's primary entity (verified arm by arm against the
/// kernel) — that uniformity is what makes translation
/// (below) a mechanical rewrite rather than a negotiation.
pub fn command_expected_revision(cmd: &Command) -> Option<Revision> {
    match cmd {
        Command::AssignRole {
            expected_revision, ..
        }
        | Command::AcceptAssignment {
            expected_revision, ..
        }
        | Command::DeclineAssignment {
            expected_revision, ..
        }
        | Command::CompleteWorkOrder {
            expected_revision, ..
        }
        | Command::VerifyWorkOrder {
            expected_revision, ..
        }
        | Command::RejectAssignment {
            expected_revision, ..
        }
        | Command::RemoveDependency {
            expected_revision, ..
        }
        | Command::AchieveMilestone {
            expected_revision, ..
        }
        | Command::CancelReservation {
            expected_revision, ..
        }
        | Command::FulfilCommitment {
            expected_revision, ..
        }
        | Command::CancelCommitment {
            expected_revision, ..
        }
        | Command::ReviewSubmission {
            expected_revision, ..
        }
        | Command::RevokeFileAccess {
            expected_revision, ..
        }
        | Command::MarkDelivered {
            expected_revision, ..
        }
        | Command::MarkFailed {
            expected_revision, ..
        }
        | Command::ReviseDocument {
            expected_revision, ..
        }
        | Command::PublishDocument {
            expected_revision, ..
        }
        | Command::WithdrawDocument {
            expected_revision, ..
        }
        | Command::ResolveConflict {
            expected_revision, ..
        }
        | Command::RevokeRelationship {
            expected_revision, ..
        }
        | Command::ArchiveTenant {
            expected_revision, ..
        }
        | Command::UnarchiveTenant {
            expected_revision, ..
        } => Some(*expected_revision),
        Command::DefineForm {
            expected_revision, ..
        }
        | Command::SetNotificationPreference {
            expected_revision, ..
        } => *expected_revision,
        _ => None,
    }
}

/// Rewrite a command's expected revision to `current` — the
/// translation a conflict resolution performs when the remote
/// side wins: the remote command was written against the base
/// both nodes shared; the resolution replays it against the
/// local entity as it now stands. Only the revision moves;
/// every other field is the remote author's, verbatim. A
/// command whose revision slot is empty (a create-form /
/// first-preference `None`) keeps it empty — translation does
/// not invent a base the author never claimed.
pub fn translate_expected_revision(cmd: &mut Command, current: Revision) {
    match cmd {
        Command::AssignRole {
            expected_revision, ..
        }
        | Command::AcceptAssignment {
            expected_revision, ..
        }
        | Command::DeclineAssignment {
            expected_revision, ..
        }
        | Command::CompleteWorkOrder {
            expected_revision, ..
        }
        | Command::VerifyWorkOrder {
            expected_revision, ..
        }
        | Command::RejectAssignment {
            expected_revision, ..
        }
        | Command::RemoveDependency {
            expected_revision, ..
        }
        | Command::AchieveMilestone {
            expected_revision, ..
        }
        | Command::CancelReservation {
            expected_revision, ..
        }
        | Command::FulfilCommitment {
            expected_revision, ..
        }
        | Command::CancelCommitment {
            expected_revision, ..
        }
        | Command::ReviewSubmission {
            expected_revision, ..
        }
        | Command::RevokeFileAccess {
            expected_revision, ..
        }
        | Command::MarkDelivered {
            expected_revision, ..
        }
        | Command::MarkFailed {
            expected_revision, ..
        }
        | Command::ReviseDocument {
            expected_revision, ..
        }
        | Command::PublishDocument {
            expected_revision, ..
        }
        | Command::WithdrawDocument {
            expected_revision, ..
        }
        | Command::ResolveConflict {
            expected_revision, ..
        } => *expected_revision = current,
        Command::DefineForm {
            expected_revision, ..
        }
        | Command::SetNotificationPreference {
            expected_revision, ..
        } => {
            if let Some(slot) = expected_revision {
                *slot = current;
            }
        }
        _ => {}
    }
}
