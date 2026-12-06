//! The kernel: ONE authority pipeline for every mutation
//! (mission §24).
//!
//! ```text
//! proposal (client concern — humans may enter below this layer)
//!   -> tenant resolution      (§3: missing/unknown/ambiguous = DENY)
//!   -> authentication         (§5: a principal is required)
//!   -> schema validation      (§14: typed commands only)
//!   -> capability lookup      (§6: capabilities are authority)
//!   -> tenant policy          (§7: Allow / Deny / Unknown)
//!   -> kernel authorization   (state, boundary, subject scope)
//!   -> transaction            (expected-revision commits, §9)
//!   -> receipt                (§34: hash-chained)
//! ```
//!
//! No stage may be bypassed, by any client, automation, or admin
//! (§24, §29). `Unknown` at any stage means no mutation.

use crate::capability::{
    Capability, CapabilityGrant, CapabilityRequest, MembershipState, ObjectScope, SubjectScope,
};
use crate::command::{object_type_for_action, Command, Request};
use crate::content::{content_revision_id, ContentDocument, ContentRevision, PublicationState};
use crate::domain::{
    Assignment, AssignmentState, Dependency, Milestone, MilestoneState, WorkOrder, WorkOrderState,
};
use crate::events::{
    expand, Event, Place, Reservation, ReservationState, Schedule, ScheduleOccurrence,
};
use crate::forms::{
    file_access_permitted, form_revision_id, validate_answers, AnswerValue, FileAccessGrant,
    FileAttachment, FileGrantState, FileReference, FileVisibility, FormDefinition, FormRevision,
    ReviewDecision, Submission, SubmissionState,
};
use crate::id::{
    AssignmentId, ContentDocumentId, DependencyId, EventId, FileReferenceId, FormDefinitionId,
    InventoryObservationId, MembershipId, MessageId, MilestoneId, NotificationPreferenceId,
    OccurrenceId, OrganizationId, OutboxEntryId, PersonId, PlaceId, ProjectId, ReservationId,
    ResourceCommitmentId, ResourceId, ResourceNeedId, ResourceOfferId, Revision, RoleId,
    ScheduleId, SubmissionId, TenantId, WorkOrderId,
};
use crate::identity::AuthenticatedPrincipal;
use crate::mesh::{
    command_entity, command_expected_revision, replicable_command, translate_expected_revision,
    AppliedOpRecord, ConflictId, ConflictRecord, ConflictState, ConflictWinner, EffectiveVerdict,
    ImportOutcome, MeshError, NodeId, NodeIdentity, OpEnvelope, OpRecord, PeerDeclaration,
    PeerRevocation, ReVerdict, ReVerdictError, ReVerdictRecord, RecordedVerdict, RejectionReason,
    SignedOp,
};
use crate::messaging::{
    delivery_decision, Message, NotificationPreference, OutboxEntry, OutboxState,
    SuppressionDecision, SuppressionReason,
};
use crate::policy::PolicyOutcome;
use crate::receipt::{ChainHead, Receipt, ReceiptDraft, ReceiptEvent, ReceiptPage};
use crate::resources::{
    CommitmentState, InventoryObservation, Resource, ResourceCommitment, ResourceNeed,
    ResourceOffer,
};
use crate::store::{Repository, StoreError};
use crate::sync::{SyncEntityKind, SyncRecord, SyncState};
use crate::tenant::{RoleDefinition, Tenant};
use crate::verdict::{
    BoundaryViolation, DenyReason, ExecutionOutcome, ReadOutcome, RevisionConflict, UnknownReason,
};
use organelle_manifest::MutationClass;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    /// The storage adapter cannot fence queries by tenant (ST-02).
    UnfencedStorage,
    /// The storage adapter does not enforce expected revisions.
    RevisionsNotChecked,
    /// Bootstrap grants could not be recorded.
    StoreUnavailable(String),
    /// A peer declaration at bind disagrees with the record
    /// already held for that (tenant, node) — re-keying a peer
    /// is a new trust decision, not a configuration update
    /// (Phase 10).
    PeerDisagreement(String),
}

/// A failed read precondition, before any payload exists: the
/// failure half of a [`ReadOutcome`], kept separate so it can
/// be re-typed to whatever payload the question would have
/// granted. Reads never produce a boundary violation at this
/// stage — no entity has been named yet.
enum ReadDeny {
    Denied(DenyReason),
    Unknown(UnknownReason),
}

impl ReadDeny {
    fn into_outcome<T>(self) -> ReadOutcome<T> {
        match self {
            ReadDeny::Denied(r) => ReadOutcome::Denied(r),
            ReadDeny::Unknown(r) => ReadOutcome::Unknown(r),
        }
    }
}

/// Where an entity named by (kind, id) lives, relative to a
/// tenant context — the §3 distinction the sync commands and
/// the posture question are answered from: present here,
/// present under another boundary (a violation to touch), or
/// present nowhere (an ordinary not-found).
enum EntityPresence {
    Here,
    Elsewhere(TenantId),
    Nowhere,
}

pub struct Kernel<S: Repository> {
    store: S,
    /// This node's mesh signing identity, when the deployment
    /// meshes (Phase 10). Deployment secret material: held in
    /// memory only, never stored, never serialised. A kernel
    /// without one can still *receive* operations (validation
    /// needs only the peers' public keys) but cannot originate
    /// signed ones.
    node: Option<NodeIdentity>,
    /// Provenance of the import currently being executed, if
    /// any: while `import_op` re-executes a remote command,
    /// this carries the preformatted `mesh_origin=…` string
    /// that `executed`/`deny_receipted` prefix onto receipt
    /// details, and its presence suppresses the op-log hook
    /// (an imported act is the *origin's* operation, not a
    /// new local one — transitive re-export under a second
    /// origin would mint a second identity for the same act).
    import_origin: Option<String>,
}

impl<S: Repository> Kernel<S> {
    /// Bind a store. The adapter's advertised capabilities are
    /// checked first: an adapter that cannot provide a kernel
    /// invariant cannot bind (§9, ST-02). Deployment bootstrap
    /// grants (e.g. a platform operator's `tenant.create`) are
    /// recorded here — deployment is the only source of grants
    /// outside authorised commands.
    pub fn bind(store: S, bootstrap_grants: Vec<CapabilityGrant>) -> Result<Self, BindError> {
        Self::bind_mesh(store, bootstrap_grants, None, Vec::new())
    }

    /// Bind with mesh state (Phase 10): the node's signing
    /// identity and its peer declarations. Peers are recorded
    /// like bootstrap grants — deployment is their only source
    /// — with the provisioning discipline the host taught in
    /// Phase 9: a declaration already on record must agree
    /// byte-for-byte, or the bind refuses. A node identity is
    /// NOT recorded: its public half reaches other nodes as
    /// *their* peer declarations, and its secret half never
    /// leaves this process.
    pub fn bind_mesh(
        store: S,
        bootstrap_grants: Vec<CapabilityGrant>,
        node: Option<NodeIdentity>,
        peers: Vec<PeerDeclaration>,
    ) -> Result<Self, BindError> {
        let caps = store.capabilities();
        if !caps.tenant_fenced {
            return Err(BindError::UnfencedStorage);
        }
        if !caps.revision_checked_commits {
            return Err(BindError::RevisionsNotChecked);
        }
        let mut kernel = Self {
            store,
            node,
            import_origin: None,
        };
        for grant in bootstrap_grants {
            kernel
                .store
                .add_grant(grant)
                .map_err(|e| BindError::StoreUnavailable(format!("{e:?}")))?;
        }
        for peer in peers {
            match kernel.store.get_peer(&peer.tenant, &peer.node) {
                Ok(Some(existing)) if existing == peer => {}
                Ok(Some(_)) => {
                    return Err(BindError::PeerDisagreement(format!(
                        "peer {} for tenant {} is already declared with a different key",
                        peer.node, peer.tenant
                    )))
                }
                Ok(None) => kernel
                    .store
                    .record_peer(peer)
                    .map_err(|e| BindError::StoreUnavailable(format!("{e:?}")))?,
                Err(e) => return Err(BindError::StoreUnavailable(format!("{e:?}"))),
            }
        }
        Ok(kernel)
    }

    /// Revoke one peer declaration (follow-up 17): the
    /// ceremony Phase 10 named missing — declarations were
    /// bind-time and agree-or-refuse, with no way to retire
    /// one short of removing the deployment. Revocation is
    /// a deployment act of the same class as the declaration
    /// it retires: a store record written by this method,
    /// the deployment-side counterpart of `bind_mesh`'s
    /// provisioning — NOT a tenant-chain receipt, because
    /// the receipt chain is the tenant's domain history and
    /// no deployment act is written into it (the mapping
    /// follow-up 9 established for pairing itself).
    ///
    /// The revocation names the declaration in force
    /// exactly (node, tenant, key) and ends its force: from
    /// the next read, `get_peer` answers nothing for the
    /// pair, imports from the origin refuse as
    /// `PeerRevoked`, and `peers_in_tenant` no longer lists
    /// it — which is the list every exchange surface reads,
    /// so the peer also stops being an export's addressee
    /// wherever a surface addresses exports. Nothing already
    /// decided is touched: recorded verdicts, conflicts and
    /// receipts stand exactly as recorded (idempotence is
    /// import's step 1, before the peer check, by design).
    /// The declaration itself stays in the record, retired
    /// by a later record — never edited, never deleted.
    ///
    /// Refusals are typed: a (tenant, node) with no peer
    /// record at all is `PeerNotDeclared`; one whose
    /// declaration already stands revoked is
    /// `PeerAlreadyRevoked` — the ceremony is not
    /// idempotent, because a second revocation record would
    /// claim a second act that did not happen. Re-pairing
    /// after revocation is the ordinary declaration path
    /// (`bind_mesh` / `civic mesh pair`): revoke, then pair
    /// with the new key, is key rotation.
    pub fn revoke_peer(
        &mut self,
        tenant: &TenantId,
        node: &NodeId,
    ) -> Result<PeerRevocation, MeshError> {
        let declared = self
            .store
            .get_peer(tenant, node)
            .map_err(|e| MeshError::StoreUnavailable(format!("{e:?}")))?;
        let Some(declared) = declared else {
            return match self.store.get_peer_revocation(tenant, node) {
                Ok(Some(_)) => Err(MeshError::PeerAlreadyRevoked {
                    node: node.clone(),
                    tenant: tenant.clone(),
                }),
                Ok(None) => Err(MeshError::PeerNotDeclared {
                    node: node.clone(),
                    tenant: tenant.clone(),
                }),
                Err(e) => Err(MeshError::StoreUnavailable(format!("{e:?}"))),
            };
        };
        let revocation = PeerRevocation {
            node: declared.node.clone(),
            tenant: declared.tenant.clone(),
            public_key: declared.public_key.clone(),
        };
        self.store
            .record_peer_revocation(revocation.clone())
            .map_err(|e| MeshError::StoreUnavailable(format!("{e:?}")))?;
        Ok(revocation)
    }

    /// Provision (or re-provision) a usage budget for one
    /// principal in one tenant (Phase 12, §8, ST-08).
    /// Deployment is the only source of budgets — there is no
    /// budget command and no configuration path, for the same
    /// reason there is no configuration path that mints a
    /// principal (ST-09): a cap the tenant could set on the
    /// assistant through the assistant's own surface would not
    /// be a cap. Re-provisioning must name the revision it
    /// replaces; a stale provision is a typed conflict at the
    /// store, surfaced here as a bind-class error. A zero
    /// limit or zero period is refused outright: a budget
    /// that cannot cap is the F-08 failure wearing a
    /// configuration costume.
    pub fn provision_budget(
        &mut self,
        budget: crate::budget::UsageBudget,
    ) -> Result<(), BindError> {
        if budget.limit == 0 || budget.period_seconds <= 0 {
            return Err(BindError::StoreUnavailable(format!(
                "invalid usage budget for {} in {}: limit {} / period {}s cannot cap",
                budget.principal, budget.tenant, budget.limit, budget.period_seconds
            )));
        }
        let existing = self
            .store
            .get_budget(&budget.tenant, &budget.principal)
            .map_err(|e| BindError::StoreUnavailable(format!("{e:?}")))?;
        let expected = existing.map(|b| b.revision);
        if budget.revision != crate::id::Revision(expected.map_or(1, |r| r.0 + 1)) {
            return Err(BindError::StoreUnavailable(format!(
                "usage budget for {} in {} must carry revision {}, got {}",
                budget.principal,
                budget.tenant,
                expected.map_or(1, |r| r.0 + 1),
                budget.revision.0
            )));
        }
        self.store
            .commit_budget(expected, budget)
            .map_err(|e| BindError::StoreUnavailable(format!("{e:?}")))
    }

    /// This node's mesh name, when it has a signing identity.
    pub fn node_id(&self) -> Option<crate::mesh::NodeId> {
        self.node.as_ref().map(|n| n.node.clone())
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn receipts(&self) -> Result<Vec<Receipt>, StoreError> {
        self.store.receipts()
    }

    /// The chain's current head: its length and last receipt id,
    /// as an expectation a caller can record now and later check
    /// an export against with `receipt::verify_chain_against_head`
    /// (the HR-2a fix — internal consistency alone cannot detect
    /// a tail-truncated export). The value is only as independent
    /// as where the caller keeps it: recorded in a journal, a
    /// peer's memory, or another tenant's receipt, it convicts a
    /// shortened export; recomputed from the export itself, it
    /// proves nothing. A read: appends nothing.
    pub fn chain_head(&self) -> Result<ChainHead, StoreError> {
        Ok(ChainHead::of(&self.store.receipts()?))
    }

    /// Export one tenant's receipts, in chain order. The chain is
    /// global to the store (tenants interleave by sequence); an
    /// export is the tenant's subsequence of it, verifiable
    /// against the full chain with
    /// `receipt::verify_tenant_export`. Export is a read: it
    /// appends nothing and mutates nothing.
    pub fn export_receipts(&self, tenant: &TenantId) -> Result<Vec<Receipt>, StoreError> {
        Ok(self
            .store
            .receipts()?
            .into_iter()
            .filter(|r| &r.tenant == tenant)
            .collect())
    }

    /// One bounded page of a tenant's export stream, with
    /// the stream's head as of the same read. The paginated
    /// form of `export_receipts`: the same subsequence, in
    /// the same order, at most `limit` receipts per answer —
    /// and the store read behind it clones at most `limit`
    /// receipts, so a reader of a long chain never asks the
    /// store (or a host holding this kernel's lock) to copy
    /// the whole stream for one response. `after_seq` is
    /// the cursor: the global chain position to page after,
    /// `None` for the stream's start. A cursor at or past
    /// the stream's last receipt is an empty page carrying
    /// the current head, not an error — a walker learns it
    /// is done from the head, not from a failure. Page and
    /// head come from one store call, so they describe one
    /// moment even while commands append. A read: appends
    /// nothing.
    pub fn export_receipts_page(
        &self,
        tenant: &TenantId,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ReceiptPage, StoreError> {
        self.store.receipts_page(tenant, after_seq, limit)
    }

    /// Resolve the tenant + principal preconditions shared by
    /// the read questions below. Reads receipt nothing, so a
    /// failure here is returned, not chained — but the verdicts
    /// are the same typed ones the mutation pipeline produces.
    fn read_context(
        &self,
        tenant: &TenantId,
        principal: Option<&AuthenticatedPrincipal>,
    ) -> Result<AuthenticatedPrincipal, ReadDeny> {
        match self.store.get_tenant(tenant) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(ReadDeny::Denied(DenyReason::UnknownTenant)),
            Err(e) => {
                return Err(ReadDeny::Unknown(UnknownReason::StoreUnavailable(format!(
                    "{e:?}"
                ))))
            }
        }
        let principal = match principal {
            None => return Err(ReadDeny::Denied(DenyReason::Unauthenticated)),
            Some(p) => p.clone(),
        };
        if let Some(bound) = &principal.bound_tenant {
            if bound != tenant {
                return Err(ReadDeny::Denied(DenyReason::PrincipalBoundElsewhere));
            }
        }
        Ok(principal)
    }

    /// The file-access question (Phase 5, ST-04): may this
    /// principal use this private file reference?
    ///
    /// Answered from ownership and the grant record alone —
    /// there is no URL to fetch, no public-read path, and no
    /// ambient authority in the API: a client holding only the
    /// reference's *id* holds nothing usable. Fail-closed
    /// throughout: an unreadable grant record is `Unknown`,
    /// and `Unknown` grants nothing (§23). The storage adapter
    /// serves bytes, if at all, only behind a `Granted` here.
    pub fn file_access(
        &self,
        tenant: &TenantId,
        file: &FileReferenceId,
        principal: Option<&AuthenticatedPrincipal>,
    ) -> ReadOutcome<FileReference> {
        let principal = match self.read_context(tenant, principal) {
            Ok(p) => p,
            Err(e) => return e.into_outcome(),
        };
        let reference = match self.store.get_file_reference(tenant, file) {
            Ok(Some(r)) => r,
            Ok(None) => match self.store.locate_file_reference(file) {
                Ok(Some(other)) => {
                    return ReadOutcome::BoundaryViolation(BoundaryViolation {
                        entity: format!("file {file}"),
                        entity_tenant: other,
                        context_tenant: tenant.clone(),
                    })
                }
                Ok(None) => {
                    return ReadOutcome::Denied(DenyReason::NotFound {
                        entity: format!("file {file}"),
                    })
                }
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            },
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let grants = match self.store.grants_for_file(tenant, file) {
            Ok(g) => g,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        if file_access_permitted(&reference, &grants, &principal.person_id) {
            ReadOutcome::Granted(reference)
        } else {
            ReadOutcome::Denied(DenyReason::FileAccessDenied {
                entity: format!("file {file}"),
            })
        }
    }

    /// The submission-privacy question (Phase 5): may this
    /// principal read this submission's answers?
    ///
    /// Exactly two yeses exist: the submitter, and a principal
    /// holding the tenant's `submission.review` capability (a
    /// reviewer reads what they may review). Everyone else —
    /// authenticated, capable in other respects, a fellow
    /// member of the same tenant — receives a typed
    /// `MissingCapability` denial. Not an empty result: "you
    /// may not see this" and "there is nothing to see" are
    /// different facts, and conflating them is how private
    /// answers leak through list endpoints.
    ///
    /// The capability predicate here is read-shaped, unlike
    /// `Capability::permits`: a ReadOnly review capability
    /// authorises this read while never authorising the
    /// `ReviewSubmission` mutation, which the pipeline's own
    /// `permits` check continues to refuse it.
    pub fn submission_answers(
        &self,
        tenant: &TenantId,
        submission: &SubmissionId,
        principal: Option<&AuthenticatedPrincipal>,
        now: i64,
    ) -> ReadOutcome<Submission> {
        let principal = match self.read_context(tenant, principal) {
            Ok(p) => p,
            Err(e) => return e.into_outcome(),
        };
        let entity = match self.store.get_submission(tenant, submission) {
            Ok(Some(s)) => s,
            Ok(None) => match self.store.locate_submission(submission) {
                Ok(Some(other)) => {
                    return ReadOutcome::BoundaryViolation(BoundaryViolation {
                        entity: format!("submission {submission}"),
                        entity_tenant: other,
                        context_tenant: tenant.clone(),
                    })
                }
                Ok(None) => {
                    return ReadOutcome::Denied(DenyReason::NotFound {
                        entity: format!("submission {submission}"),
                    })
                }
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            },
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        if principal.person_id == entity.submitted_by {
            return ReadOutcome::Granted(entity);
        }
        let effective = match self.effective_capabilities(tenant, &principal.person_id) {
            Ok(c) => c,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let permitted = effective.iter().any(|c| {
            c.action == "submission.review"
                && c.object_type == "Submission"
                && c.tenant_scope == *tenant
                && c.expiry.is_none_or(|e| now < e)
                && match &c.object_scope {
                    ObjectScope::Any => true,
                    ObjectScope::Specific(id) => id == submission.as_str(),
                }
                && match &c.subject_scope {
                    SubjectScope::Any => true,
                    // SelfOnly reaches only the principal's own
                    // submissions — and the submitter case
                    // returned above, so here it permits nothing.
                    SubjectScope::SelfOnly => false,
                    SubjectScope::SpecificPerson(p) => principal.person_id == *p,
                }
        });
        if permitted {
            ReadOutcome::Granted(entity)
        } else {
            ReadOutcome::Denied(DenyReason::MissingCapability {
                action: "submission.review".to_string(),
            })
        }
    }

    /// The message-privacy question (Phase 6): may this
    /// principal read this message's content?
    ///
    /// Exactly three yeses exist: the sender, a named
    /// recipient, and a principal holding the tenant's
    /// `message.moderate` capability (a moderator reads what
    /// they may moderate). Everyone else — authenticated,
    /// capable in other respects, a fellow member of the same
    /// tenant — receives a typed `MissingCapability` denial.
    /// Not an empty result: "you may not see this" and "there
    /// is nothing to see" are different facts (the Phase 5
    /// rule, applied to content people wrote to each other).
    ///
    /// The capability predicate is read-shaped, as in
    /// `submission_answers`: a ReadOnly moderation capability
    /// authorises this read; no command requires
    /// `message.moderate`, so the mutation-shaped `permits`
    /// never sees it.
    pub fn message_content(
        &self,
        tenant: &TenantId,
        message: &MessageId,
        principal: Option<&AuthenticatedPrincipal>,
        now: i64,
    ) -> ReadOutcome<Message> {
        let principal = match self.read_context(tenant, principal) {
            Ok(p) => p,
            Err(e) => return e.into_outcome(),
        };
        let entity = match self.store.get_message(tenant, message) {
            Ok(Some(m)) => m,
            Ok(None) => match self.store.locate_message(message) {
                Ok(Some(other)) => {
                    return ReadOutcome::BoundaryViolation(BoundaryViolation {
                        entity: format!("message {message}"),
                        entity_tenant: other,
                        context_tenant: tenant.clone(),
                    })
                }
                Ok(None) => {
                    return ReadOutcome::Denied(DenyReason::NotFound {
                        entity: format!("message {message}"),
                    })
                }
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            },
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        if principal.person_id == entity.sender || entity.recipients.contains(&principal.person_id)
        {
            return ReadOutcome::Granted(entity);
        }
        let effective = match self.effective_capabilities(tenant, &principal.person_id) {
            Ok(c) => c,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let permitted = effective.iter().any(|c| {
            c.action == "message.moderate"
                && c.object_type == "Message"
                && c.tenant_scope == *tenant
                && c.expiry.is_none_or(|e| now < e)
                && match &c.object_scope {
                    ObjectScope::Any => true,
                    ObjectScope::Specific(id) => id == message.as_str(),
                }
                && match &c.subject_scope {
                    SubjectScope::Any => true,
                    // SelfOnly reaches only the principal's own
                    // messages — and the participant cases
                    // returned above, so here it permits nothing.
                    SubjectScope::SelfOnly => false,
                    SubjectScope::SpecificPerson(p) => principal.person_id == *p,
                }
        });
        if permitted {
            ReadOutcome::Granted(entity)
        } else {
            ReadOutcome::Denied(DenyReason::MissingCapability {
                action: "message.moderate".to_string(),
            })
        }
    }

    /// The published-content question (Phase 7): what body do
    /// readers see for this document?
    ///
    /// Answered from the publish pointer alone. While the
    /// document stands Published, the answer is exactly the
    /// [`ContentRevision`] the pointer names — a later revision
    /// an editor has already minted is *not* the answer, and
    /// no read path reaches it through this question. While the
    /// document is a Draft or Withdrawn, the answer is a typed
    /// `InvalidState` denial: "not published" is a fact about
    /// the document, stated as one — never an empty result a
    /// client could mistake for a missing document, and never
    /// the draft body leaking through the reader's door.
    ///
    /// Any authenticated principal of the tenant may ask:
    /// publication is the act that makes content the tenant's
    /// to read. (A deployment that wants a narrower readership
    /// models it as a separate tenant or a private document
    /// read through the draft question — publication here
    /// means what it says.)
    pub fn published_content(
        &self,
        tenant: &TenantId,
        document: &ContentDocumentId,
        principal: Option<&AuthenticatedPrincipal>,
    ) -> ReadOutcome<ContentRevision> {
        if let Err(e) = self.read_context(tenant, principal) {
            return e.into_outcome();
        }
        let doc = match self.store.get_document(tenant, document) {
            Ok(Some(d)) => d,
            Ok(None) => match self.store.locate_document(document) {
                Ok(Some(other)) => {
                    return ReadOutcome::BoundaryViolation(BoundaryViolation {
                        entity: format!("document {document}"),
                        entity_tenant: other,
                        context_tenant: tenant.clone(),
                    })
                }
                Ok(None) => {
                    return ReadOutcome::Denied(DenyReason::NotFound {
                        entity: format!("document {document}"),
                    })
                }
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            },
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let published = match doc.state {
            PublicationState::Published => match doc.published_revision {
                Some(n) => n,
                // A Published document with no pointer is a
                // store inconsistency, not a client error:
                // Unknown, and Unknown grants nothing (§23).
                None => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                        "document {document} is Published with no publish pointer"
                    )))
                }
            },
            PublicationState::Draft => {
                return ReadOutcome::Denied(DenyReason::InvalidState {
                    entity: format!("document {document}"),
                    detail: "document is a draft; nothing is published".to_string(),
                })
            }
            PublicationState::Withdrawn => {
                return ReadOutcome::Denied(DenyReason::InvalidState {
                    entity: format!("document {document}"),
                    detail: "document is withdrawn; its last-published revision is \
                             history, not current content"
                        .to_string(),
                })
            }
        };
        match self
            .store
            .get_content_revision(tenant, &content_revision_id(document, published))
        {
            Ok(Some(r)) => ReadOutcome::Granted(r),
            Ok(None) => ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                "document {document} published revision {published} missing"
            ))),
            Err(e) => ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    /// The draft-content question (Phase 7): may this principal
    /// read this document's *current* body — the latest minted
    /// revision, published or not?
    ///
    /// Exactly two yeses exist: the author, and a principal
    /// holding the tenant's `content.review` capability (a
    /// reviewer reads what they may review and publish).
    /// Everyone else — authenticated, capable in other
    /// respects, a fellow member of the same tenant — receives
    /// a typed `MissingCapability` denial. Not an empty result:
    /// "you may not see this draft" and "there is nothing to
    /// see" are different facts, and conflating them is how
    /// unpublished content leaks through list endpoints (the
    /// Phase 5 rule, applied to content).
    ///
    /// The capability predicate is read-shaped, as in
    /// `message_content`: a ReadOnly review capability
    /// authorises this read; no command requires
    /// `content.review`, so the mutation-shaped `permits`
    /// never sees it.
    pub fn document_content(
        &self,
        tenant: &TenantId,
        document: &ContentDocumentId,
        principal: Option<&AuthenticatedPrincipal>,
        now: i64,
    ) -> ReadOutcome<(ContentDocument, ContentRevision)> {
        let principal = match self.read_context(tenant, principal) {
            Ok(p) => p,
            Err(e) => return e.into_outcome(),
        };
        let doc = match self.store.get_document(tenant, document) {
            Ok(Some(d)) => d,
            Ok(None) => match self.store.locate_document(document) {
                Ok(Some(other)) => {
                    return ReadOutcome::BoundaryViolation(BoundaryViolation {
                        entity: format!("document {document}"),
                        entity_tenant: other,
                        context_tenant: tenant.clone(),
                    })
                }
                Ok(None) => {
                    return ReadOutcome::Denied(DenyReason::NotFound {
                        entity: format!("document {document}"),
                    })
                }
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            },
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        if principal.person_id != doc.author {
            let effective = match self.effective_capabilities(tenant, &principal.person_id) {
                Ok(c) => c,
                Err(e) => {
                    return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
                }
            };
            let permitted = effective.iter().any(|c| {
                c.action == "content.review"
                    && c.object_type == "ContentDocument"
                    && c.tenant_scope == *tenant
                    && c.expiry.is_none_or(|e| now < e)
                    && match &c.object_scope {
                        ObjectScope::Any => true,
                        ObjectScope::Specific(id) => id == document.as_str(),
                    }
                    && match &c.subject_scope {
                        SubjectScope::Any => true,
                        // SelfOnly reaches only the principal's
                        // own documents — and the author case
                        // returned above, so here it permits
                        // nothing.
                        SubjectScope::SelfOnly => false,
                        SubjectScope::SpecificPerson(p) => principal.person_id == *p,
                    }
            });
            if !permitted {
                return ReadOutcome::Denied(DenyReason::MissingCapability {
                    action: "content.review".to_string(),
                });
            }
        }
        match self
            .store
            .get_content_revision(tenant, &content_revision_id(document, doc.current_revision))
        {
            Ok(Some(r)) => ReadOutcome::Granted((doc, r)),
            Ok(None) => ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                "document {document} current revision {} missing",
                doc.current_revision
            ))),
            Err(e) => ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    /// Where an entity named by (kind, id) lives relative to
    /// `tenant`: the fenced read first, the boundary-locating
    /// read only when the fenced read finds nothing — the
    /// same load discipline as the mutation arms (§3).
    fn entity_presence(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<EntityPresence, StoreError> {
        macro_rules! probe {
            ($id_ty:ty, $get:ident, $locate:ident) => {{
                let id = <$id_ty>::new(entity_id);
                match self.store.$get(tenant, &id)? {
                    Some(_) => EntityPresence::Here,
                    None => match self.store.$locate(&id)? {
                        Some(other) => EntityPresence::Elsewhere(other),
                        None => EntityPresence::Nowhere,
                    },
                }
            }};
        }
        Ok(match kind {
            SyncEntityKind::Person => probe!(PersonId, get_person, locate_person),
            SyncEntityKind::Organization => {
                probe!(OrganizationId, get_organization, locate_organization)
            }
            SyncEntityKind::Membership => probe!(MembershipId, get_membership, locate_membership),
            SyncEntityKind::Project => probe!(ProjectId, get_project, locate_project),
            SyncEntityKind::WorkOrder => probe!(WorkOrderId, get_work_order, locate_work_order),
            SyncEntityKind::Assignment => probe!(AssignmentId, get_assignment, locate_assignment),
            SyncEntityKind::Dependency => probe!(DependencyId, get_dependency, locate_dependency),
            SyncEntityKind::Milestone => probe!(MilestoneId, get_milestone, locate_milestone),
            SyncEntityKind::Place => probe!(PlaceId, get_place, locate_place),
            SyncEntityKind::Event => probe!(EventId, get_event, locate_event),
            SyncEntityKind::Schedule => probe!(ScheduleId, get_schedule, locate_schedule),
            SyncEntityKind::Occurrence => probe!(OccurrenceId, get_occurrence, locate_occurrence),
            SyncEntityKind::Reservation => {
                probe!(ReservationId, get_reservation, locate_reservation)
            }
            SyncEntityKind::Resource => probe!(ResourceId, get_resource, locate_resource),
            SyncEntityKind::ResourceNeed => probe!(ResourceNeedId, get_need, locate_need),
            SyncEntityKind::ResourceOffer => probe!(ResourceOfferId, get_offer, locate_offer),
            SyncEntityKind::ResourceCommitment => {
                probe!(ResourceCommitmentId, get_commitment, locate_commitment)
            }
            SyncEntityKind::InventoryObservation => {
                probe!(InventoryObservationId, get_observation, locate_observation)
            }
            SyncEntityKind::FormDefinition => probe!(FormDefinitionId, get_form, locate_form),
            SyncEntityKind::Submission => probe!(SubmissionId, get_submission, locate_submission),
            SyncEntityKind::FileReference => {
                probe!(FileReferenceId, get_file_reference, locate_file_reference)
            }
            SyncEntityKind::Message => probe!(MessageId, get_message, locate_message),
            SyncEntityKind::NotificationPreference => {
                probe!(NotificationPreferenceId, get_preference, locate_preference)
            }
            SyncEntityKind::OutboxEntry => {
                probe!(OutboxEntryId, get_outbox_entry, locate_outbox_entry)
            }
            SyncEntityKind::ContentDocument => {
                probe!(ContentDocumentId, get_document, locate_document)
            }
        })
    }

    /// The cross-tenant addressing question (follow-up 6,
    /// §28's named exception): what may this tenant know of a
    /// peer tenant for the purpose of addressing it?
    ///
    /// The answer is exactly what a matched pair of
    /// relationship declarations discloses — the peer's display
    /// name, and the contact person the peer named in its own
    /// declaration when both sides declared the `directory`
    /// scope — and nothing else. The pair's status is derived
    /// from both sides' live declarations at the moment of the
    /// question, so a revocation that has committed has already
    /// closed this surface; there is no cached grant to revoke
    /// twice.
    ///
    /// Authority and disclosure discipline, in order:
    ///
    /// 1. The principal must hold this tenant's read-shaped
    ///    `relationship.address` capability (the Phase 6
    ///    read-question pattern; a ReadOnly capability
    ///    authorises this read). This is checked *before* any
    ///    relationship state is read — a deliberate deviation
    ///    from the load-first shape of the entity questions,
    ///    because here the "entity" is another tenant's
    ///    posture, and a capability-less principal is owed no
    ///    answer about it at all, not even a denial shaped by
    ///    its truth.
    /// 2. An unestablished pair — one-sided, revoked, or the
    ///    peer tenant not existing at all — denies with the
    ///    same `NotFound` naming only the caller-supplied peer
    ///    id. "No relationship" and "no such tenant" are one
    ///    answer: the question is not a tenant-existence
    ///    oracle, and a one-sided declaration (the peer
    ///    declared; you did not — or the reverse) discloses
    ///    exactly as much as no declaration, which is nothing.
    /// 3. A relationship confers no capability: holding this
    ///    answer grants the principal nothing in the peer
    ///    tenant, whose commands still require a principal of
    ///    that tenant passing that tenant's own pipeline.
    pub fn peer_address(
        &self,
        tenant: &TenantId,
        peer: &TenantId,
        principal: Option<&AuthenticatedPrincipal>,
        now: i64,
    ) -> ReadOutcome<crate::relationships::PeerAddress> {
        let principal = match self.read_context(tenant, principal) {
            Ok(p) => p,
            Err(e) => return e.into_outcome(),
        };
        let effective = match self.effective_capabilities(tenant, &principal.person_id) {
            Ok(c) => c,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let permitted = effective.iter().any(|c| {
            c.action == "relationship.address"
                && c.object_type == "TenantRelationship"
                && c.tenant_scope == *tenant
                && c.expiry.is_none_or(|e| now < e)
                && match &c.object_scope {
                    ObjectScope::Any => true,
                    ObjectScope::Specific(id) => id == peer.as_str(),
                }
                && match &c.subject_scope {
                    SubjectScope::Any => true,
                    // SelfOnly reaches only the principal's own
                    // acts; this question is about a tenant pair,
                    // not about the principal, so it permits
                    // nothing here (the Phase 5/6 shape).
                    SubjectScope::SelfOnly => false,
                    SubjectScope::SpecificPerson(p) => principal.person_id == *p,
                }
        });
        if !permitted {
            return ReadOutcome::Denied(DenyReason::MissingCapability {
                action: "relationship.address".to_string(),
            });
        }
        let own_decls = match self.store.relationships_in_tenant(tenant) {
            Ok(d) => d,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let peer_decls = match self.store.relationships_in_tenant(peer) {
            Ok(d) => d,
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let own = crate::relationships::live_declaration(&own_decls, peer);
        let theirs = crate::relationships::live_declaration(&peer_decls, tenant);
        let view = crate::relationships::derive_view(own, theirs);
        if view.status != crate::relationships::RelationshipStatus::Established
            || !view.scope.addressing
        {
            return ReadOutcome::Denied(DenyReason::NotFound {
                entity: format!("peer tenant {peer}"),
            });
        }
        // Established implies the peer tenant exists (its
        // declaration stands in the store under its boundary).
        // A peer record that cannot be read is an Unknown, not
        // a disclosure.
        let peer_tenant = match self.store.get_tenant(peer) {
            Ok(Some(t)) => t,
            Ok(None) => {
                return ReadOutcome::Denied(DenyReason::NotFound {
                    entity: format!("peer tenant {peer}"),
                })
            }
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let mut contact = None;
        if view.scope.directory {
            if let Some(person_id) = theirs.and_then(|d| d.contact.clone()) {
                match self.store.get_person(peer, &person_id) {
                    Ok(Some(person)) => {
                        contact = Some(crate::relationships::PeerContact {
                            person: person_id,
                            display_name: person.display_name,
                        });
                    }
                    // The peer named a contact that no longer
                    // resolves in the peer's own records: the
                    // directory disclosure is empty, not an
                    // error — the declarer's record is the
                    // authority on what it offers, and it can
                    // offer only what still stands.
                    Ok(None) => {}
                    Err(e) => {
                        return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "{e:?}"
                        )))
                    }
                }
            }
        }
        ReadOutcome::Granted(crate::relationships::PeerAddress {
            peer: peer.clone(),
            display_name: peer_tenant.configuration.display_name,
            contact,
        })
    }

    /// The replication-posture question (Phase 9, §12): what
    /// is this entity's sync state?
    ///
    /// The authority rule is stated plainly because it is
    /// wider than the Phase 5–7 questions': posture is
    /// operational metadata — one of four states, no content —
    /// so any authenticated principal bound to the tenant may
    /// ask it about any entity in the tenant. What the answer
    /// never does is leak across the boundary: an entity under
    /// another tenant is a boundary violation, and one that
    /// exists nowhere is a typed not-found, exactly as the
    /// mutation arms treat them. An entity with no sync
    /// record answers `LocalOnly` — absence IS that state,
    /// not a gap the reader must default (§12).
    pub fn sync_state(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
        principal: Option<&AuthenticatedPrincipal>,
    ) -> ReadOutcome<SyncState> {
        if let Err(e) = self.read_context(tenant, principal) {
            return e.into_outcome();
        }
        let what = format!("{} {entity_id}", kind.name());
        match self.entity_presence(tenant, kind, entity_id) {
            Ok(EntityPresence::Here) => {}
            Ok(EntityPresence::Elsewhere(other)) => {
                return ReadOutcome::BoundaryViolation(BoundaryViolation {
                    entity: what,
                    entity_tenant: other,
                    context_tenant: tenant.clone(),
                })
            }
            Ok(EntityPresence::Nowhere) => {
                return ReadOutcome::Denied(DenyReason::NotFound { entity: what })
            }
            Err(e) => {
                return ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        }
        match self.store.get_sync_record(tenant, kind, entity_id) {
            Ok(Some(record)) => ReadOutcome::Granted(record.state),
            Ok(None) => ReadOutcome::Granted(SyncState::LocalOnly),
            Err(e) => ReadOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    /// Execute one typed command through the pipeline.
    ///
    /// The wrapper carries Phase 10's op-log hook: every
    /// executed, replicable command is recorded as an
    /// exportable operation at the moment it executes (§12's
    /// operation record), so a meshing node can offer its
    /// history to peers. The hook is best-effort in the
    /// `deny_receipted` sense — the act already happened and
    /// is receipted; a failed op record means the act does
    /// not replicate, which the export surface shows honestly
    /// as absence. Two suppressions, both deliberate: commands
    /// executed *under an import* are the origin's operations,
    /// not new local ones; and non-replicable commands
    /// (tenant provisioning, sync bookkeeping, conflict
    /// resolution) are local acts by definition — a
    /// resolution's inner re-execution passes through here as
    /// an ordinary command and IS recorded, which is how a
    /// resolution propagates.
    pub fn execute(&mut self, req: &Request, now: i64) -> ExecutionOutcome {
        let outcome = self.execute_pipeline(req, now);
        if self.import_origin.is_none() {
            if let ExecutionOutcome::Executed(receipt) = &outcome {
                if replicable_command(&req.command) {
                    if let Some(principal) = &req.principal {
                        let record = OpRecord {
                            tenant: receipt.tenant.clone(),
                            receipt_seq: receipt.seq,
                            receipt_id: receipt.id.clone(),
                            principal: principal.clone(),
                            command: req.command.clone(),
                        };
                        let _ = self.store.record_op(record);
                    }
                }
            }
        }
        outcome
    }

    /// The pipeline itself (stages 1–8). `execute` wraps it
    /// with the op-log hook; nothing else calls this directly.
    fn execute_pipeline(&mut self, req: &Request, now: i64) -> ExecutionOutcome {
        if let Command::CreateTenant { .. } = &req.command {
            return self.execute_create_tenant(req, now);
        }
        // Stage 1 — tenant resolution (§3). Failures here are
        // pre-chain: no tenant exists to receipt under, and the
        // store must remain byte-identical (ST-01).
        let tenant_id = match &req.tenant {
            None => return ExecutionOutcome::Denied(DenyReason::MissingTenant),
            Some(t) => t.clone(),
        };
        if &tenant_id != req.command.tenant() {
            return ExecutionOutcome::Denied(DenyReason::AmbiguousTenant);
        }
        let tenant = match self.store.get_tenant(&tenant_id) {
            Ok(Some(t)) => t,
            Ok(None) => return ExecutionOutcome::Denied(DenyReason::UnknownTenant),
            Err(e) => {
                return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        // Stage 1.5 — tenant lifecycle (follow-up 5). An
        // archived tenant is frozen: every command against it
        // is denied here, with the tenant-resolution facts,
        // before authentication — except `UnarchiveTenant`,
        // the one transition out of the state, which proceeds
        // through the full pipeline and is judged there. The
        // denial is unreceipted by design (the DenyReason's
        // doc carries the reasoning): the archive receipt
        // seals the tenant's chain position, and a receipted
        // denial would move the head the seal fixes. Reads
        // never pass through this pipeline and are unaffected:
        // an archived tenant still serves reads and exports.
        if tenant.status == crate::tenant::TenantStatus::Archived
            && !matches!(req.command, Command::UnarchiveTenant { .. })
        {
            return ExecutionOutcome::Denied(DenyReason::TenantArchived);
        }
        // Stage 2 — authentication (§5).
        let principal = match &req.principal {
            None => {
                return self.deny_receipted(
                    &tenant_id,
                    None,
                    &req.command,
                    DenyReason::Unauthenticated,
                    now,
                )
            }
            Some(p) => p.clone(),
        };
        if let Some(bound) = &principal.bound_tenant {
            if bound != &tenant_id {
                return self.deny_receipted(
                    &tenant_id,
                    Some(&principal),
                    &req.command,
                    DenyReason::PrincipalBoundElsewhere,
                    now,
                );
            }
        }
        // Stage 3 — schema validation (§14).
        if let Err(detail) = req.command.validate() {
            return self.deny_receipted(
                &tenant_id,
                Some(&principal),
                &req.command,
                DenyReason::SchemaInvalid(detail),
                now,
            );
        }
        // Stage 4 — capability lookup (§6).
        let effective = match self.effective_capabilities(&tenant_id, &principal.person_id) {
            Ok(c) => c,
            Err(e) => {
                return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let required = req.command.required_capability();
        let object_id = command_object_id(&req.command);
        let stage_a_request = CapabilityRequest {
            action: required.action,
            object_type: required.object_type,
            object_id: Some(object_id.as_str()),
            subject: command_carried_subject(&req.command),
            tenant: &tenant_id,
            principal: &principal.person_id,
            now,
        };
        let candidates: Vec<&Capability> = effective
            .iter()
            .filter(|c| c.permits(&stage_a_request))
            .collect();
        if candidates.is_empty() {
            return self.deny_receipted(
                &tenant_id,
                Some(&principal),
                &req.command,
                DenyReason::MissingCapability {
                    action: required.action.to_string(),
                },
                now,
            );
        }
        // Stage 5 — tenant policy (§7).
        let mut resolvable: BTreeSet<String> = crate::command::KNOWN_ACTIONS
            .iter()
            .map(|(a, _)| a.to_string())
            .collect();
        for def in &tenant.configuration.role_definitions {
            for a in &def.capability_actions {
                resolvable.insert(a.clone());
            }
        }
        match tenant
            .configuration
            .policy
            .evaluate(required.action, &resolvable)
        {
            PolicyOutcome::Deny(detail) => {
                return self.deny_receipted(
                    &tenant_id,
                    Some(&principal),
                    &req.command,
                    DenyReason::PolicyDenied(detail),
                    now,
                )
            }
            PolicyOutcome::Unknown(detail) => {
                return ExecutionOutcome::Unknown(UnknownReason::PolicyUnresolvable(detail))
            }
            PolicyOutcome::Pass => {}
        }
        for extra in tenant
            .configuration
            .policy
            .additional_requirements_for(required.action)
        {
            let met = effective.iter().any(|c| {
                c.action == *extra
                    && c.tenant_scope == tenant_id
                    && c.mutation_class != MutationClass::ReadOnly
                    && c.expiry.is_none_or(|e| now < e)
            });
            if !met {
                return self.deny_receipted(
                    &tenant_id,
                    Some(&principal),
                    &req.command,
                    DenyReason::PolicyRequirementUnmet {
                        action: extra.clone(),
                    },
                    now,
                );
            }
        }
        // Stage 5.5 — usage budget (§8, ST-08). Only a
        // principal with a provisioned budget record is
        // budget-subject; automations and assistants are
        // provisioned, humans ordinarily are not. The claim
        // shape is Phase 3's: read the accounting record and
        // commit the incremented counter in this stage, so
        // the count the command is judged against is the
        // count inside its own authorization, never a stale
        // read — and a state-stage denial afterwards has
        // still spent the turn it took. ANY failure reading
        // or writing the accounting records is Unknown, and
        // Unknown does not mutate: an unreadable ledger is
        // never read as zero usage (F-08). A budget read
        // failure is likewise Unknown — the kernel cannot
        // distinguish "no budget provisioned" from "budget
        // unreadable" without the read, and only the first
        // may proceed.
        match self.store.get_budget(&tenant_id, &principal.person_id) {
            Err(e) => {
                return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
            Ok(None) => {}
            Ok(Some(budget)) => {
                let usage = match self.store.get_usage(&tenant_id, &principal.person_id) {
                    Ok(u) => u,
                    Err(e) => {
                        return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "{e:?}"
                        )))
                    }
                };
                let (window_start, used, expected) = match &usage {
                    Some(u) if now < u.window_start.saturating_add(budget.period_seconds) => {
                        (u.window_start, u.used, Some(u.revision))
                    }
                    // An expired window is replaced, not
                    // created over: the commit names the old
                    // record's revision, so a rollover is a
                    // revision-checked transition like every
                    // other write in the system.
                    Some(u) => (now, 0, Some(u.revision)),
                    None => (now, 0, None),
                };
                if used >= budget.limit {
                    return self.deny_receipted(
                        &tenant_id,
                        Some(&principal),
                        &req.command,
                        DenyReason::BudgetExhausted {
                            limit: budget.limit,
                        },
                        now,
                    );
                }
                let record = crate::budget::UsageRecord {
                    tenant: tenant_id.clone(),
                    principal: principal.person_id.clone(),
                    revision: crate::id::Revision(expected.map_or(1, |r| r.0 + 1)),
                    window_start,
                    used: used + 1,
                };
                if let Err(e) = self.store.commit_usage(expected, record) {
                    return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                        "{e:?}"
                    )));
                }
            }
        }
        // Stages 6–8 — kernel authorization over state, transaction,
        // receipt. Per command.
        self.execute_authorized(req, &principal, &tenant_id, &candidates, now)
    }

    /// `CreateTenant` has its own resolution path: the tenant does
    /// not exist yet, so resolution checks the *request* context
    /// against the command, and capability is checked against
    /// deployment bootstrap grants keyed by the new tenant id.
    fn execute_create_tenant(&mut self, req: &Request, now: i64) -> ExecutionOutcome {
        let (tenant_id, configuration, founder) = match &req.command {
            Command::CreateTenant {
                tenant,
                configuration,
                founder,
            } => (tenant.clone(), configuration.clone(), founder.clone()),
            _ => unreachable!("guarded by caller"),
        };
        match &req.tenant {
            None => return ExecutionOutcome::Denied(DenyReason::MissingTenant),
            Some(t) if *t != tenant_id => {
                return ExecutionOutcome::Denied(DenyReason::AmbiguousTenant)
            }
            _ => {}
        }
        let principal = match &req.principal {
            None => return ExecutionOutcome::Denied(DenyReason::Unauthenticated),
            Some(p) => p.clone(),
        };
        if let Some(bound) = &principal.bound_tenant {
            if bound != &tenant_id {
                return ExecutionOutcome::Denied(DenyReason::PrincipalBoundElsewhere);
            }
        }
        if let Err(detail) = req.command.validate() {
            return ExecutionOutcome::Denied(DenyReason::SchemaInvalid(detail));
        }
        let grants = match self.store.grants_for(&tenant_id, &principal.person_id) {
            Ok(g) => g,
            Err(e) => {
                return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        let cap_req = CapabilityRequest {
            action: "tenant.create",
            object_type: "Tenant",
            object_id: Some(tenant_id.as_str()),
            subject: None,
            tenant: &tenant_id,
            principal: &principal.person_id,
            now,
        };
        if !grants.iter().any(|g| g.capability.permits(&cap_req)) {
            return ExecutionOutcome::Denied(DenyReason::MissingCapability {
                action: "tenant.create".to_string(),
            });
        }
        match self.store.get_tenant(&tenant_id) {
            Ok(Some(_)) => {
                return ExecutionOutcome::Denied(DenyReason::AlreadyExists {
                    entity: format!("tenant {tenant_id}"),
                })
            }
            Ok(None) => {}
            Err(e) => {
                return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        }
        let admin_def = match configuration.role_definition(&configuration.admin_role) {
            Some(d) => d.clone(),
            None => {
                return ExecutionOutcome::Denied(DenyReason::Configuration(format!(
                    "admin_role {} not defined",
                    configuration.admin_role
                )))
            }
        };
        // Transaction: tenant, materialised roles, founder grant.
        let tenant = Tenant {
            id: tenant_id.clone(),
            revision: Revision::initial(),
            configuration: (*configuration).clone(),
            // Follow-up 5's field: a tenant is created Active,
            // per TenantStatus's own doc. (Completion of the
            // sibling lane's struct change so the tree builds;
            // the lifecycle arms are that lane's.)
            status: crate::tenant::TenantStatus::Active,
        };
        if let Err(e) = self.store.commit_tenant(None, tenant) {
            return self.map_store_error(e, "tenant");
        }
        for def in &configuration.role_definitions {
            let role = materialise_role(&tenant_id, def);
            if let Err(e) = self.store.commit_role(None, role) {
                return self.map_store_error(e, "role");
            }
        }
        let admin_role = materialise_role(&tenant_id, &admin_def);
        for capability in admin_role.capabilities {
            let grant = CapabilityGrant {
                tenant: tenant_id.clone(),
                person: founder.clone(),
                capability,
                granted_by: "tenant-bootstrap".to_string(),
            };
            if let Err(e) = self.store.add_grant(grant) {
                return self.map_store_error(e, "grant");
            }
        }
        match self.append_receipt(ReceiptDraft {
            event: ReceiptEvent::TenantCreated,
            tenant: tenant_id.clone(),
            actor: principal.person_id.clone(),
            action: "tenant.create".to_string(),
            entity: tenant_id.to_string(),
            revision: 1,
            timestamp: now,
            detail: format!("founder={} name={}", founder, configuration.display_name),
        }) {
            Ok(r) => ExecutionOutcome::Executed(r),
            Err(e) => ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    /// Stages 6–8 for commands against an existing tenant.
    fn execute_authorized(
        &mut self,
        req: &Request,
        principal: &AuthenticatedPrincipal,
        tenant_id: &TenantId,
        candidates: &[&Capability],
        now: i64,
    ) -> ExecutionOutcome {
        let cmd = &req.command;
        macro_rules! load {
            ($get:expr, $locate:expr, $what:expr) => {
                match $get {
                    Ok(Some(e)) => e,
                    Ok(None) => match $locate {
                        Ok(Some(other)) => {
                            return ExecutionOutcome::BoundaryViolation(BoundaryViolation {
                                entity: $what.to_string(),
                                entity_tenant: other,
                                context_tenant: tenant_id.clone(),
                            })
                        }
                        Ok(None) => {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::NotFound {
                                    entity: $what.to_string(),
                                },
                                now,
                            )
                        }
                        Err(e) => return self.unknown_store(e),
                    },
                    Err(e) => return self.unknown_store(e),
                }
            };
        }
        macro_rules! subject_check {
            ($subject:expr) => {
                if !subject_permitted(candidates, cmd, tenant_id, principal, $subject, now) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::MissingCapability {
                            action: cmd.required_capability().action.to_string(),
                        },
                        now,
                    );
                }
            };
        }

        match cmd {
            Command::CreatePerson {
                person,
                display_name,
                ..
            } => {
                if let Ok(Some(_)) = self.store.get_person(tenant_id, person) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("person {person}"),
                        },
                        now,
                    );
                }
                let entity = crate::identity::Person {
                    id: person.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    display_name: display_name.clone(),
                };
                if let Err(e) = self.store.commit_person(None, entity) {
                    return self.map_store_error(e, "person");
                }
                self.executed(
                    ReceiptEvent::PersonCreated,
                    tenant_id,
                    principal,
                    cmd,
                    person.as_str(),
                    1,
                    now,
                    "",
                )
            }
            Command::CreateOrganization {
                organization, name, ..
            } => {
                if let Ok(Some(_)) = self.store.get_organization(tenant_id, organization) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("organization {organization}"),
                        },
                        now,
                    );
                }
                let entity = crate::domain::Organization {
                    id: organization.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    name: name.clone(),
                };
                if let Err(e) = self.store.commit_organization(None, entity) {
                    return self.map_store_error(e, "organization");
                }
                self.executed(
                    ReceiptEvent::OrganizationCreated,
                    tenant_id,
                    principal,
                    cmd,
                    organization.as_str(),
                    1,
                    now,
                    "",
                )
            }
            Command::GrantMembership {
                membership,
                person,
                organization,
                ..
            } => {
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                let _o: crate::domain::Organization = load!(
                    self.store.get_organization(tenant_id, organization),
                    self.store.locate_organization(organization),
                    format!("organization {organization}")
                );
                if let Ok(Some(_)) = self.store.get_membership(tenant_id, membership) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("membership {membership}"),
                        },
                        now,
                    );
                }
                let entity = crate::capability::Membership {
                    id: membership.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    person: person.clone(),
                    organization: organization.clone(),
                    roles: Vec::new(),
                    state: MembershipState::Active,
                };
                if let Err(e) = self.store.commit_membership(None, entity) {
                    return self.map_store_error(e, "membership");
                }
                self.executed(
                    ReceiptEvent::MembershipGranted,
                    tenant_id,
                    principal,
                    cmd,
                    membership.as_str(),
                    1,
                    now,
                    &format!("person={person} organization={organization}"),
                )
            }
            Command::AssignRole {
                membership,
                role,
                expected_revision,
                ..
            } => {
                let mut m: crate::capability::Membership = load!(
                    self.store.get_membership(tenant_id, membership),
                    self.store.locate_membership(membership),
                    format!("membership {membership}")
                );
                subject_check!(Some(&m.person));
                match self.store.get_role_by_name(tenant_id, role) {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::NotFound {
                                entity: format!("role {role}"),
                            },
                            now,
                        )
                    }
                    Err(e) => return self.unknown_store(e),
                }
                if m.roles.contains(role) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("membership {membership}"),
                            detail: format!("role {role} already assigned"),
                        },
                        now,
                    );
                }
                if m.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("membership {membership}"),
                        expected: expected_revision.0,
                        actual: m.revision.0,
                    });
                }
                m.roles.push(role.clone());
                m.revision = m.revision.next();
                let new_rev = m.revision.0;
                if let Err(e) = self.store.commit_membership(Some(*expected_revision), m) {
                    return self.map_store_error(e, "membership");
                }
                self.executed(
                    ReceiptEvent::RoleGranted,
                    tenant_id,
                    principal,
                    cmd,
                    membership.as_str(),
                    new_rev,
                    now,
                    &format!("role={role}"),
                )
            }
            Command::CreateProject {
                project,
                organization,
                name,
                ..
            } => {
                let _o: crate::domain::Organization = load!(
                    self.store.get_organization(tenant_id, organization),
                    self.store.locate_organization(organization),
                    format!("organization {organization}")
                );
                if let Ok(Some(_)) = self.store.get_project(tenant_id, project) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("project {project}"),
                        },
                        now,
                    );
                }
                let entity = crate::domain::Project {
                    id: project.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    organization: organization.clone(),
                    name: name.clone(),
                };
                if let Err(e) = self.store.commit_project(None, entity) {
                    return self.map_store_error(e, "project");
                }
                self.executed(
                    ReceiptEvent::ProjectCreated,
                    tenant_id,
                    principal,
                    cmd,
                    project.as_str(),
                    1,
                    now,
                    "",
                )
            }
            Command::CreateWorkOrder {
                work_order,
                project,
                title,
                ..
            } => {
                let _p: crate::domain::Project = load!(
                    self.store.get_project(tenant_id, project),
                    self.store.locate_project(project),
                    format!("project {project}")
                );
                if let Ok(Some(_)) = self.store.get_work_order(tenant_id, work_order) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("work order {work_order}"),
                        },
                        now,
                    );
                }
                let entity = WorkOrder {
                    id: work_order.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    project: project.clone(),
                    title: title.clone(),
                    state: WorkOrderState::Open,
                };
                if let Err(e) = self.store.commit_work_order(None, entity) {
                    return self.map_store_error(e, "work order");
                }
                self.executed(
                    ReceiptEvent::WorkOrderCreated,
                    tenant_id,
                    principal,
                    cmd,
                    work_order.as_str(),
                    1,
                    now,
                    "",
                )
            }
            Command::AssignWorkOrder {
                assignment,
                work_order,
                assignee,
                ..
            } => {
                let mut wo: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, work_order),
                    self.store.locate_work_order(work_order),
                    format!("work order {work_order}")
                );
                let _a: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, assignee),
                    self.store.locate_person(assignee),
                    format!("person {assignee}")
                );
                if wo.state != WorkOrderState::Open {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("work order {work_order}"),
                            detail: format!("state {:?} is not Open", wo.state),
                        },
                        now,
                    );
                }
                if let Ok(Some(_)) = self.store.get_assignment(tenant_id, assignment) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("assignment {assignment}"),
                        },
                        now,
                    );
                }
                let entity = Assignment {
                    id: assignment.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    work_order: work_order.clone(),
                    assignee: assignee.clone(),
                    state: AssignmentState::Offered,
                    resolution_note: None,
                };
                if let Err(e) = self.store.commit_assignment(None, entity) {
                    return self.map_store_error(e, "assignment");
                }
                let wo_rev = wo.revision;
                wo.state = WorkOrderState::Assigned;
                wo.revision = wo.revision.next();
                if let Err(e) = self.store.commit_work_order(Some(wo_rev), wo) {
                    return self.map_store_error(e, "work order");
                }
                self.executed(
                    ReceiptEvent::AssignmentCreated,
                    tenant_id,
                    principal,
                    cmd,
                    assignment.as_str(),
                    1,
                    now,
                    &format!("work_order={work_order} assignee={assignee}"),
                )
            }
            Command::AcceptAssignment {
                assignment,
                expected_revision,
                ..
            } => {
                let mut a: Assignment = load!(
                    self.store.get_assignment(tenant_id, assignment),
                    self.store.locate_assignment(assignment),
                    format!("assignment {assignment}")
                );
                subject_check!(Some(&a.assignee));
                if a.state != AssignmentState::Offered {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("assignment {assignment}"),
                            detail: format!("state {:?} is not Offered", a.state),
                        },
                        now,
                    );
                }
                if a.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("assignment {assignment}"),
                        expected: expected_revision.0,
                        actual: a.revision.0,
                    });
                }
                a.state = AssignmentState::Accepted;
                a.revision = a.revision.next();
                let new_rev = a.revision.0;
                if let Err(e) = self.store.commit_assignment(Some(*expected_revision), a) {
                    return self.map_store_error(e, "assignment");
                }
                self.executed(
                    ReceiptEvent::AssignmentAccepted,
                    tenant_id,
                    principal,
                    cmd,
                    assignment.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::DeclineAssignment {
                assignment,
                expected_revision,
                reason,
                ..
            } => {
                let mut a: Assignment = load!(
                    self.store.get_assignment(tenant_id, assignment),
                    self.store.locate_assignment(assignment),
                    format!("assignment {assignment}")
                );
                subject_check!(Some(&a.assignee));
                if a.state != AssignmentState::Offered {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("assignment {assignment}"),
                            detail: format!("state {:?} is not Offered", a.state),
                        },
                        now,
                    );
                }
                if a.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("assignment {assignment}"),
                        expected: expected_revision.0,
                        actual: a.revision.0,
                    });
                }
                // Declining releases the work (the source's
                // suspension semantics, autopsy row 8, applied to
                // the assignment itself): the work order returns
                // to Open and may be offered to someone else.
                let mut wo: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, &a.work_order),
                    self.store.locate_work_order(&a.work_order),
                    format!("work order {}", a.work_order)
                );
                let a_rev = a.revision;
                a.state = AssignmentState::Declined;
                a.resolution_note = Some(reason.clone());
                a.revision = a.revision.next();
                let new_rev = a.revision.0;
                if let Err(e) = self.store.commit_assignment(Some(a_rev), a) {
                    return self.map_store_error(e, "assignment");
                }
                if wo.state == WorkOrderState::Assigned {
                    let wo_rev = wo.revision;
                    wo.state = WorkOrderState::Open;
                    wo.revision = wo.revision.next();
                    if let Err(e) = self.store.commit_work_order(Some(wo_rev), wo) {
                        return self.map_store_error(e, "work order");
                    }
                }
                self.executed(
                    ReceiptEvent::AssignmentDeclined,
                    tenant_id,
                    principal,
                    cmd,
                    assignment.as_str(),
                    new_rev,
                    now,
                    &format!("reason={reason}"),
                )
            }
            Command::CompleteWorkOrder {
                work_order,
                assignment,
                expected_revision,
                ..
            } => {
                let mut wo: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, work_order),
                    self.store.locate_work_order(work_order),
                    format!("work order {work_order}")
                );
                let mut a: Assignment = load!(
                    self.store.get_assignment(tenant_id, assignment),
                    self.store.locate_assignment(assignment),
                    format!("assignment {assignment}")
                );
                subject_check!(Some(&a.assignee));
                if a.work_order != *work_order {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("assignment {assignment}"),
                            detail: "assignment is for a different work order".to_string(),
                        },
                        now,
                    );
                }
                if a.state != AssignmentState::Accepted {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("assignment {assignment}"),
                            detail: format!("state {:?} is not Accepted", a.state),
                        },
                        now,
                    );
                }
                if wo.state != WorkOrderState::Assigned {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("work order {work_order}"),
                            detail: format!("state {:?} is not Assigned", wo.state),
                        },
                        now,
                    );
                }
                if wo.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("work order {work_order}"),
                        expected: expected_revision.0,
                        actual: wo.revision.0,
                    });
                }
                // Dependency gate: work with an incomplete blocker
                // cannot complete. The gate reads the tenant's
                // whole edge set; a blocker counts as complete
                // when it is Completed or Verified.
                let edges = match self.store.dependencies_in_tenant(tenant_id) {
                    Ok(d) => d,
                    Err(e) => return self.unknown_store(e),
                };
                for edge in edges.iter().filter(|d| &d.blocked == work_order) {
                    let blocker: WorkOrder = load!(
                        self.store.get_work_order(tenant_id, &edge.blocker),
                        self.store.locate_work_order(&edge.blocker),
                        format!("work order {}", edge.blocker)
                    );
                    if !matches!(
                        blocker.state,
                        WorkOrderState::Completed | WorkOrderState::Verified
                    ) {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::InvalidState {
                                entity: format!("work order {work_order}"),
                                detail: format!(
                                    "blocked by work order {} in state {:?}",
                                    edge.blocker, blocker.state
                                ),
                            },
                            now,
                        );
                    }
                }
                let a_rev = a.revision;
                a.state = AssignmentState::Completed;
                a.revision = a.revision.next();
                if let Err(e) = self.store.commit_assignment(Some(a_rev), a) {
                    return self.map_store_error(e, "assignment");
                }
                wo.state = WorkOrderState::Completed;
                wo.revision = wo.revision.next();
                let new_rev = wo.revision.0;
                if let Err(e) = self.store.commit_work_order(Some(*expected_revision), wo) {
                    return self.map_store_error(e, "work order");
                }
                self.executed(
                    ReceiptEvent::WorkOrderCompleted,
                    tenant_id,
                    principal,
                    cmd,
                    work_order.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::VerifyWorkOrder {
                work_order,
                expected_revision,
                ..
            } => {
                let mut wo: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, work_order),
                    self.store.locate_work_order(work_order),
                    format!("work order {work_order}")
                );
                if wo.state != WorkOrderState::Completed {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("work order {work_order}"),
                            detail: format!("state {:?} is not Completed", wo.state),
                        },
                        now,
                    );
                }
                if wo.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("work order {work_order}"),
                        expected: expected_revision.0,
                        actual: wo.revision.0,
                    });
                }
                // Verifying the work verifies the assignment that
                // did it: the completed assignment transitions to
                // Verified in the same act, under the same receipt
                // (§34 has one verification event, not two).
                let history = match self.store.assignments_for_work_order(tenant_id, work_order) {
                    Ok(h) => h,
                    Err(e) => return self.unknown_store(e),
                };
                if let Some(mut done) = history
                    .into_iter()
                    .find(|x| x.state == AssignmentState::Completed)
                {
                    let done_rev = done.revision;
                    done.state = AssignmentState::Verified;
                    done.revision = done.revision.next();
                    if let Err(e) = self.store.commit_assignment(Some(done_rev), done) {
                        return self.map_store_error(e, "assignment");
                    }
                }
                wo.state = WorkOrderState::Verified;
                wo.revision = wo.revision.next();
                let new_rev = wo.revision.0;
                if let Err(e) = self.store.commit_work_order(Some(*expected_revision), wo) {
                    return self.map_store_error(e, "work order");
                }
                self.executed(
                    ReceiptEvent::WorkOrderVerified,
                    tenant_id,
                    principal,
                    cmd,
                    work_order.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::RejectAssignment {
                assignment,
                expected_revision,
                reason,
                ..
            } => {
                let mut a: Assignment = load!(
                    self.store.get_assignment(tenant_id, assignment),
                    self.store.locate_assignment(assignment),
                    format!("assignment {assignment}")
                );
                if a.state != AssignmentState::Completed {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("assignment {assignment}"),
                            detail: format!("state {:?} is not Completed", a.state),
                        },
                        now,
                    );
                }
                if a.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("assignment {assignment}"),
                        expected: expected_revision.0,
                        actual: a.revision.0,
                    });
                }
                let mut wo: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, &a.work_order),
                    self.store.locate_work_order(&a.work_order),
                    format!("work order {}", a.work_order)
                );
                if wo.state != WorkOrderState::Completed {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("work order {}", a.work_order),
                            detail: format!("state {:?} is not Completed", wo.state),
                        },
                        now,
                    );
                }
                // Rejection sends the work back: the assignment is
                // terminally Rejected with its reason, and the
                // work order returns to Open to be re-offered —
                // never silently re-completable by the rejected
                // assignment.
                let a_rev = a.revision;
                a.state = AssignmentState::Rejected;
                a.resolution_note = Some(reason.clone());
                a.revision = a.revision.next();
                let new_rev = a.revision.0;
                if let Err(e) = self.store.commit_assignment(Some(a_rev), a) {
                    return self.map_store_error(e, "assignment");
                }
                let wo_rev = wo.revision;
                wo.state = WorkOrderState::Open;
                wo.revision = wo.revision.next();
                if let Err(e) = self.store.commit_work_order(Some(wo_rev), wo) {
                    return self.map_store_error(e, "work order");
                }
                self.executed(
                    ReceiptEvent::AssignmentRejected,
                    tenant_id,
                    principal,
                    cmd,
                    assignment.as_str(),
                    new_rev,
                    now,
                    &format!("reason={reason}"),
                )
            }
            Command::AddDependency {
                dependency,
                from,
                to,
                kind,
                ..
            } => {
                let _f: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, from),
                    self.store.locate_work_order(from),
                    format!("work order {from}")
                );
                let _t: WorkOrder = load!(
                    self.store.get_work_order(tenant_id, to),
                    self.store.locate_work_order(to),
                    format!("work order {to}")
                );
                let (blocker, blocked) = kind.normalise(from, to);
                if blocker == blocked {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("work order {blocker}"),
                            detail: "a work order cannot depend on itself".to_string(),
                        },
                        now,
                    );
                }
                if let Ok(Some(_)) = self.store.get_dependency(tenant_id, dependency) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("dependency {dependency}"),
                        },
                        now,
                    );
                }
                let edges = match self.store.dependencies_in_tenant(tenant_id) {
                    Ok(d) => d,
                    Err(e) => return self.unknown_store(e),
                };
                if let Some(existing) = edges
                    .iter()
                    .find(|d| d.blocker == blocker && d.blocked == blocked)
                {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("dependency {}", existing.id),
                            detail: format!(
                                "work order {blocker} already blocks work order {blocked}"
                            ),
                        },
                        now,
                    );
                }
                // A cycle is a set of work orders none of which can
                // ever complete; refuse to construct one. The new
                // edge blocker -> blocked closes a cycle iff
                // `blocked` already reaches `blocker` along
                // blocks-edges.
                if dependency_reaches(&edges, &blocked, &blocker) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("dependency {dependency}"),
                            detail: format!(
                                "edge {blocker} blocks {blocked} would close a dependency cycle"
                            ),
                        },
                        now,
                    );
                }
                let entity = Dependency {
                    id: dependency.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    blocker: blocker.clone(),
                    blocked: blocked.clone(),
                    declared_kind: *kind,
                };
                if let Err(e) = self.store.commit_dependency(None, entity) {
                    return self.map_store_error(e, "dependency");
                }
                self.executed(
                    ReceiptEvent::DependencyAdded,
                    tenant_id,
                    principal,
                    cmd,
                    dependency.as_str(),
                    1,
                    now,
                    &format!("blocker={blocker} blocked={blocked}"),
                )
            }
            Command::RemoveDependency {
                dependency,
                expected_revision,
                ..
            } => {
                let d: Dependency = load!(
                    self.store.get_dependency(tenant_id, dependency),
                    self.store.locate_dependency(dependency),
                    format!("dependency {dependency}")
                );
                let removed_rev = d.revision.0;
                let detail = format!("blocker={} blocked={}", d.blocker, d.blocked);
                if let Err(e) =
                    self.store
                        .remove_dependency(tenant_id, dependency, *expected_revision)
                {
                    return self.map_store_error(e, "dependency");
                }
                self.executed(
                    ReceiptEvent::DependencyRemoved,
                    tenant_id,
                    principal,
                    cmd,
                    dependency.as_str(),
                    removed_rev,
                    now,
                    &detail,
                )
            }
            Command::CreateMilestone {
                milestone,
                project,
                name,
                ..
            } => {
                let _p: crate::domain::Project = load!(
                    self.store.get_project(tenant_id, project),
                    self.store.locate_project(project),
                    format!("project {project}")
                );
                if let Ok(Some(_)) = self.store.get_milestone(tenant_id, milestone) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("milestone {milestone}"),
                        },
                        now,
                    );
                }
                let entity = Milestone {
                    id: milestone.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    project: project.clone(),
                    name: name.clone(),
                    state: MilestoneState::Open,
                };
                if let Err(e) = self.store.commit_milestone(None, entity) {
                    return self.map_store_error(e, "milestone");
                }
                self.executed(
                    ReceiptEvent::MilestoneCreated,
                    tenant_id,
                    principal,
                    cmd,
                    milestone.as_str(),
                    1,
                    now,
                    &format!("project={project}"),
                )
            }
            Command::AchieveMilestone {
                milestone,
                expected_revision,
                ..
            } => {
                let mut m: Milestone = load!(
                    self.store.get_milestone(tenant_id, milestone),
                    self.store.locate_milestone(milestone),
                    format!("milestone {milestone}")
                );
                if m.state != MilestoneState::Open {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("milestone {milestone}"),
                            detail: format!("state {:?} is not Open", m.state),
                        },
                        now,
                    );
                }
                if m.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("milestone {milestone}"),
                        expected: expected_revision.0,
                        actual: m.revision.0,
                    });
                }
                m.state = MilestoneState::Achieved;
                m.revision = m.revision.next();
                let new_rev = m.revision.0;
                if let Err(e) = self.store.commit_milestone(Some(*expected_revision), m) {
                    return self.map_store_error(e, "milestone");
                }
                self.executed(
                    ReceiptEvent::MilestoneAchieved,
                    tenant_id,
                    principal,
                    cmd,
                    milestone.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::CreatePlace { place, name, .. } => {
                if let Ok(Some(_)) = self.store.get_place(tenant_id, place) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("place {place}"),
                        },
                        now,
                    );
                }
                let entity = Place {
                    id: place.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    name: name.clone(),
                };
                if let Err(e) = self.store.commit_place(None, entity) {
                    return self.map_store_error(e, "place");
                }
                self.executed(
                    ReceiptEvent::PlaceCreated,
                    tenant_id,
                    principal,
                    cmd,
                    place.as_str(),
                    1,
                    now,
                    "",
                )
            }
            Command::CreateEvent {
                event,
                title,
                place,
                ..
            } => {
                if let Some(p) = place {
                    let _pl: Place = load!(
                        self.store.get_place(tenant_id, p),
                        self.store.locate_place(p),
                        format!("place {p}")
                    );
                }
                if let Ok(Some(_)) = self.store.get_event(tenant_id, event) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("event {event}"),
                        },
                        now,
                    );
                }
                let entity = Event {
                    id: event.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    title: title.clone(),
                    place: place.clone(),
                };
                if let Err(e) = self.store.commit_event(None, entity) {
                    return self.map_store_error(e, "event");
                }
                self.executed(
                    ReceiptEvent::EventCreated,
                    tenant_id,
                    principal,
                    cmd,
                    event.as_str(),
                    1,
                    now,
                    &match place {
                        Some(p) => format!("place={p}"),
                        None => String::new(),
                    },
                )
            }
            Command::DefineSchedule {
                schedule,
                event,
                first_start,
                interval_days,
                occurrence_count,
                duration_seconds,
                capacity,
                ..
            } => {
                let _e: Event = load!(
                    self.store.get_event(tenant_id, event),
                    self.store.locate_event(event),
                    format!("event {event}")
                );
                if let Ok(Some(_)) = self.store.get_schedule(tenant_id, schedule) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("schedule {schedule}"),
                        },
                        now,
                    );
                }
                let entity = Schedule {
                    id: schedule.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    event: event.clone(),
                    first_start: *first_start,
                    interval_days: *interval_days,
                    occurrence_count: *occurrence_count,
                    duration_seconds: *duration_seconds,
                    capacity: *capacity,
                };
                // Expansion happens here, inside the transaction:
                // the occurrences are materialised as part of the
                // same act that defines the schedule, so a defined
                // schedule never exists without its occurrences.
                let occurrences = expand(&entity);
                if let Err(e) = self.store.commit_schedule(None, entity) {
                    return self.map_store_error(e, "schedule");
                }
                for occ in occurrences {
                    if let Err(e) = self.store.commit_occurrence(None, occ) {
                        return self.map_store_error(e, "occurrence");
                    }
                }
                self.executed(
                    ReceiptEvent::ScheduleDefined,
                    tenant_id,
                    principal,
                    cmd,
                    schedule.as_str(),
                    1,
                    now,
                    &format!(
                        "event={event} occurrences={occurrence_count} first_start={first_start} capacity={}",
                        match capacity {
                            Some(c) => c.to_string(),
                            None => "uncapped".to_string(),
                        }
                    ),
                )
            }
            Command::ReserveOccurrence {
                reservation,
                occurrence,
                person,
                ..
            } => {
                let mut occ: ScheduleOccurrence = load!(
                    self.store.get_occurrence(tenant_id, occurrence),
                    self.store.locate_occurrence(occurrence),
                    format!("occurrence {occurrence}")
                );
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                // One live hold per person per occurrence: a
                // second hold is not a second seat.
                let held = match self
                    .store
                    .reservations_for_occurrence(tenant_id, occurrence)
                {
                    Ok(rs) => rs,
                    Err(e) => return self.unknown_store(e),
                };
                if let Some(existing) = held
                    .iter()
                    .find(|r| &r.person == person && r.state == ReservationState::Held)
                {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("reservation {}", existing.id),
                            detail: format!(
                                "person {person} already holds a reservation on occurrence {occurrence}"
                            ),
                        },
                        now,
                    );
                }
                if let Ok(Some(_)) = self.store.get_reservation(tenant_id, reservation) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("reservation {reservation}"),
                        },
                        now,
                    );
                }
                // THE CAPACITY CLAIM (ST-03). The check reads the
                // occurrence as loaded *inside this transaction*
                // and the increment commits against the revision
                // just read — `execute` is the transaction boundary
                // (§9), so no other claim can interleave between
                // the check and the commit. There is no earlier
                // read to race: the command carried no capacity
                // observation, and the store surface offers none.
                if let Some(cap) = occ.capacity {
                    if occ.seats_taken >= cap {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::CapacityExhausted {
                                entity: format!("occurrence {occurrence}"),
                                capacity: cap,
                            },
                            now,
                        );
                    }
                }
                // Claim the seat BEFORE recording the holder: if
                // the second commit fails, a seat leaks (fail
                // closed — a lost seat, never an oversell).
                let occ_rev = occ.revision;
                occ.seats_taken += 1;
                occ.revision = occ.revision.next();
                let seat = occ.seats_taken;
                if let Err(e) = self.store.commit_occurrence(Some(occ_rev), occ) {
                    return self.map_store_error(e, "occurrence");
                }
                let entity = Reservation {
                    id: reservation.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    occurrence: occurrence.clone(),
                    person: person.clone(),
                    state: ReservationState::Held,
                };
                if let Err(e) = self.store.commit_reservation(None, entity) {
                    return self.map_store_error(e, "reservation");
                }
                self.executed(
                    ReceiptEvent::OccurrenceReserved,
                    tenant_id,
                    principal,
                    cmd,
                    reservation.as_str(),
                    1,
                    now,
                    &format!("occurrence={occurrence} person={person} seat={seat}"),
                )
            }
            Command::CancelReservation {
                reservation,
                expected_revision,
                ..
            } => {
                let mut r: Reservation = load!(
                    self.store.get_reservation(tenant_id, reservation),
                    self.store.locate_reservation(reservation),
                    format!("reservation {reservation}")
                );
                subject_check!(Some(&r.person));
                if r.state != ReservationState::Held {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("reservation {reservation}"),
                            detail: format!("state {:?} is not Held", r.state),
                        },
                        now,
                    );
                }
                if r.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("reservation {reservation}"),
                        expected: expected_revision.0,
                        actual: r.revision.0,
                    });
                }
                let mut occ: ScheduleOccurrence = load!(
                    self.store.get_occurrence(tenant_id, &r.occurrence),
                    self.store.locate_occurrence(&r.occurrence),
                    format!("occurrence {}", r.occurrence)
                );
                // Release in the fail-closed order: cancel the
                // hold first, then free the seat. A failure
                // between the two leaks a seat; the reverse order
                // could free a seat whose hold still stands.
                // Invariant: a Held reservation implies
                // seats_taken >= 1 — every Held hold incremented
                // exactly once, inside its own claim transaction.
                debug_assert!(occ.seats_taken >= 1);
                let r_rev = r.revision;
                r.state = ReservationState::Cancelled;
                r.revision = r.revision.next();
                let new_rev = r.revision.0;
                if let Err(e) = self.store.commit_reservation(Some(r_rev), r) {
                    return self.map_store_error(e, "reservation");
                }
                let occ_rev = occ.revision;
                occ.seats_taken = occ.seats_taken.saturating_sub(1);
                occ.revision = occ.revision.next();
                if let Err(e) = self.store.commit_occurrence(Some(occ_rev), occ) {
                    return self.map_store_error(e, "occurrence");
                }
                self.executed(
                    ReceiptEvent::ReservationCancelled,
                    tenant_id,
                    principal,
                    cmd,
                    reservation.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::RegisterResource {
                resource,
                name,
                unit,
                ..
            } => {
                if let Ok(Some(_)) = self.store.get_resource(tenant_id, resource) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("resource {resource}"),
                        },
                        now,
                    );
                }
                let entity = Resource {
                    id: resource.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    name: name.clone(),
                    unit: unit.clone(),
                };
                if let Err(e) = self.store.commit_resource(None, entity) {
                    return self.map_store_error(e, "resource");
                }
                self.executed(
                    ReceiptEvent::ResourceRegistered,
                    tenant_id,
                    principal,
                    cmd,
                    resource.as_str(),
                    1,
                    now,
                    &format!("unit={unit}"),
                )
            }
            Command::PostNeed {
                need,
                resource,
                quantity,
                person,
                ..
            } => {
                let _r: Resource = load!(
                    self.store.get_resource(tenant_id, resource),
                    self.store.locate_resource(resource),
                    format!("resource {resource}")
                );
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                if let Ok(Some(_)) = self.store.get_need(tenant_id, need) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("need {need}"),
                        },
                        now,
                    );
                }
                let entity = ResourceNeed {
                    id: need.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    resource: resource.clone(),
                    quantity: *quantity,
                    requested_by: person.clone(),
                };
                if let Err(e) = self.store.commit_need(None, entity) {
                    return self.map_store_error(e, "need");
                }
                self.executed(
                    ReceiptEvent::NeedPosted,
                    tenant_id,
                    principal,
                    cmd,
                    need.as_str(),
                    1,
                    now,
                    &format!("resource={resource} quantity={quantity} by={person}"),
                )
            }
            Command::PostOffer {
                offer,
                resource,
                quantity,
                person,
                need,
                ..
            } => {
                let _r: Resource = load!(
                    self.store.get_resource(tenant_id, resource),
                    self.store.locate_resource(resource),
                    format!("resource {resource}")
                );
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                if let Some(n) = need {
                    let target: ResourceNeed = load!(
                        self.store.get_need(tenant_id, n),
                        self.store.locate_need(n),
                        format!("need {n}")
                    );
                    if target.resource != *resource {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::InvalidState {
                                entity: format!("need {n}"),
                                detail: format!(
                                    "offer is for resource {resource} but need {n} is for resource {}",
                                    target.resource
                                ),
                            },
                            now,
                        );
                    }
                }
                if let Ok(Some(_)) = self.store.get_offer(tenant_id, offer) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("offer {offer}"),
                        },
                        now,
                    );
                }
                let entity = ResourceOffer {
                    id: offer.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    resource: resource.clone(),
                    quantity: *quantity,
                    claimed: 0,
                    offered_by: person.clone(),
                    need: need.clone(),
                };
                if let Err(e) = self.store.commit_offer(None, entity) {
                    return self.map_store_error(e, "offer");
                }
                self.executed(
                    ReceiptEvent::OfferPosted,
                    tenant_id,
                    principal,
                    cmd,
                    offer.as_str(),
                    1,
                    now,
                    &format!(
                        "resource={resource} quantity={quantity} by={person}{}",
                        match need {
                            Some(n) => format!(" need={n}"),
                            None => String::new(),
                        }
                    ),
                )
            }
            Command::AcceptOffer {
                commitment,
                offer,
                need,
                quantity,
                ..
            } => {
                let mut off: ResourceOffer = load!(
                    self.store.get_offer(tenant_id, offer),
                    self.store.locate_offer(offer),
                    format!("offer {offer}")
                );
                // Resolve which need this commitment answers.
                // A targeted offer's target governs — naming a
                // different need is a redirect, and a redirect
                // would let an accepter move a claim off the
                // need it was offered to.
                let effective_need = match (&off.need, need) {
                    (Some(target), Some(named)) if target != named => {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::InvalidState {
                                entity: format!("offer {offer}"),
                                detail: format!(
                                    "offer is targeted at need {target}; it cannot be accepted against need {named}"
                                ),
                            },
                            now,
                        );
                    }
                    (Some(target), _) => Some(target.clone()),
                    (None, named) => named.clone(),
                };
                if let Some(n) = &effective_need {
                    let target: ResourceNeed = load!(
                        self.store.get_need(tenant_id, n),
                        self.store.locate_need(n),
                        format!("need {n}")
                    );
                    if target.resource != off.resource {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::InvalidState {
                                entity: format!("need {n}"),
                                detail: format!(
                                    "offer is for resource {} but need {n} is for resource {}",
                                    off.resource, target.resource
                                ),
                            },
                            now,
                        );
                    }
                }
                if let Ok(Some(_)) = self.store.get_commitment(tenant_id, commitment) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("commitment {commitment}"),
                        },
                        now,
                    );
                }
                // THE QUANTITY CLAIM. The check reads the offer
                // as loaded *inside this transaction* and the
                // increment commits against the revision just
                // read — `execute` is the transaction boundary
                // (§9), so no other claim can interleave between
                // the check and the commit. There is no earlier
                // read to race: the command carried no remainder
                // observation, and the store surface offers
                // none. The claim is all-or-nothing — a partial
                // claim would silently rewrite what the accepter
                // agreed to.
                let remaining = off.quantity - off.claimed;
                if *quantity > remaining {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::QuantityExhausted {
                            entity: format!("offer {offer}"),
                            remaining,
                        },
                        now,
                    );
                }
                // Claim the quantity BEFORE recording the
                // commitment: if the second commit fails, claim
                // leaks (fail closed — quantity stays claimed
                // with no commitment, never over-committed).
                let off_rev = off.revision;
                off.claimed += quantity;
                off.revision = off.revision.next();
                if let Err(e) = self.store.commit_offer(Some(off_rev), off.clone()) {
                    return self.map_store_error(e, "offer");
                }
                let entity = ResourceCommitment {
                    id: commitment.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    offer: offer.clone(),
                    need: effective_need.clone(),
                    quantity: *quantity,
                    person: off.offered_by.clone(),
                    state: CommitmentState::Active,
                };
                if let Err(e) = self.store.commit_commitment(None, entity) {
                    return self.map_store_error(e, "commitment");
                }
                self.executed(
                    ReceiptEvent::OfferAccepted,
                    tenant_id,
                    principal,
                    cmd,
                    commitment.as_str(),
                    1,
                    now,
                    &format!(
                        "offer={offer} quantity={quantity} bound={}{}",
                        off.offered_by,
                        match &effective_need {
                            Some(n) => format!(" need={n}"),
                            None => String::new(),
                        }
                    ),
                )
            }
            Command::FulfilCommitment {
                commitment,
                expected_revision,
                ..
            } => {
                let mut c: ResourceCommitment = load!(
                    self.store.get_commitment(tenant_id, commitment),
                    self.store.locate_commitment(commitment),
                    format!("commitment {commitment}")
                );
                subject_check!(Some(&c.person));
                if c.state != CommitmentState::Active {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("commitment {commitment}"),
                            detail: format!("state {:?} is not Active", c.state),
                        },
                        now,
                    );
                }
                if c.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("commitment {commitment}"),
                        expected: expected_revision.0,
                        actual: c.revision.0,
                    });
                }
                c.state = CommitmentState::Fulfilled;
                c.revision = c.revision.next();
                let new_rev = c.revision.0;
                if let Err(e) = self.store.commit_commitment(Some(*expected_revision), c) {
                    return self.map_store_error(e, "commitment");
                }
                self.executed(
                    ReceiptEvent::CommitmentFulfilled,
                    tenant_id,
                    principal,
                    cmd,
                    commitment.as_str(),
                    new_rev,
                    now,
                    "",
                )
            }
            Command::CancelCommitment {
                commitment,
                expected_revision,
                ..
            } => {
                let mut c: ResourceCommitment = load!(
                    self.store.get_commitment(tenant_id, commitment),
                    self.store.locate_commitment(commitment),
                    format!("commitment {commitment}")
                );
                subject_check!(Some(&c.person));
                if c.state != CommitmentState::Active {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("commitment {commitment}"),
                            detail: format!("state {:?} is not Active", c.state),
                        },
                        now,
                    );
                }
                if c.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("commitment {commitment}"),
                        expected: expected_revision.0,
                        actual: c.revision.0,
                    });
                }
                let mut off: ResourceOffer = load!(
                    self.store.get_offer(tenant_id, &c.offer),
                    self.store.locate_offer(&c.offer),
                    format!("offer {}", c.offer)
                );
                // Release in the fail-closed order: cancel the
                // commitment first, then return its quantity to
                // the offer. A failure between the two leaks the
                // claim (quantity stays claimed, commitment
                // gone); the reverse order could free quantity
                // whose commitment still stands, and a second
                // cancel is a state denial — so the quantity can
                // never be released twice. Invariant: an Active
                // commitment implies the offer's `claimed`
                // includes its quantity exactly once.
                debug_assert!(off.claimed >= c.quantity);
                let c_rev = c.revision;
                let quantity = c.quantity;
                c.state = CommitmentState::Cancelled;
                c.revision = c.revision.next();
                let new_rev = c.revision.0;
                if let Err(e) = self.store.commit_commitment(Some(c_rev), c) {
                    return self.map_store_error(e, "commitment");
                }
                let off_rev = off.revision;
                off.claimed = off.claimed.saturating_sub(quantity);
                off.revision = off.revision.next();
                if let Err(e) = self.store.commit_offer(Some(off_rev), off) {
                    return self.map_store_error(e, "offer");
                }
                self.executed(
                    ReceiptEvent::CommitmentCancelled,
                    tenant_id,
                    principal,
                    cmd,
                    commitment.as_str(),
                    new_rev,
                    now,
                    &format!("released={quantity}"),
                )
            }
            Command::RecordObservation {
                observation,
                resource,
                quantity,
                person,
                ..
            } => {
                let _r: Resource = load!(
                    self.store.get_resource(tenant_id, resource),
                    self.store.locate_resource(resource),
                    format!("resource {resource}")
                );
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                if let Ok(Some(_)) = self.store.get_observation(tenant_id, observation) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("observation {observation}"),
                        },
                        now,
                    );
                }
                // An observation is evidence, not state: this
                // arm writes exactly one new record and touches
                // no need, offer, or commitment — there is no
                // total here to update, because totals are
                // derived (autopsy row 34).
                let entity = InventoryObservation {
                    id: observation.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    resource: resource.clone(),
                    quantity: *quantity,
                    observed_by: person.clone(),
                    observed_at: now,
                };
                if let Err(e) = self.store.commit_observation(None, entity) {
                    return self.map_store_error(e, "observation");
                }
                self.executed(
                    ReceiptEvent::ObservationRecorded,
                    tenant_id,
                    principal,
                    cmd,
                    observation.as_str(),
                    1,
                    now,
                    &format!("resource={resource} quantity={quantity} by={person}"),
                )
            }
            Command::DefineForm {
                form,
                name,
                fields,
                expected_revision,
                ..
            } => {
                match expected_revision {
                    None => {
                        if let Ok(Some(_)) = self.store.get_form(tenant_id, form) {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::AlreadyExists {
                                    entity: format!("form {form}"),
                                },
                                now,
                            );
                        }
                        // Mint the schema before the definition
                        // points at it: a definition whose
                        // current revision is missing would be a
                        // form nothing can answer, while an
                        // orphaned FormRevision is inert data no
                        // read path reaches (every read goes
                        // through the definition).
                        let revision = FormRevision {
                            id: form_revision_id(form, 1),
                            tenant: tenant_id.clone(),
                            revision: Revision::initial(),
                            form: form.clone(),
                            form_revision: 1,
                            fields: fields.clone(),
                        };
                        if let Err(e) = self.store.commit_form_revision(None, revision) {
                            return self.map_store_error(e, "form revision");
                        }
                        let entity = FormDefinition {
                            id: form.clone(),
                            tenant: tenant_id.clone(),
                            revision: Revision::initial(),
                            name: name.clone(),
                            current_revision: 1,
                        };
                        if let Err(e) = self.store.commit_form(None, entity) {
                            return self.map_store_error(e, "form");
                        }
                        self.executed(
                            ReceiptEvent::FormDefined,
                            tenant_id,
                            principal,
                            cmd,
                            form.as_str(),
                            1,
                            now,
                            &format!("form_revision=1 fields={}", fields.len()),
                        )
                    }
                    Some(expected) => {
                        let mut def: FormDefinition = load!(
                            self.store.get_form(tenant_id, form),
                            self.store.locate_form(form),
                            format!("form {form}")
                        );
                        if def.revision != *expected {
                            return ExecutionOutcome::Conflict(RevisionConflict {
                                entity: format!("form {form}"),
                                expected: expected.0,
                                actual: def.revision.0,
                            });
                        }
                        let n = def.current_revision + 1;
                        let revision = FormRevision {
                            id: form_revision_id(form, n),
                            tenant: tenant_id.clone(),
                            revision: Revision::initial(),
                            form: form.clone(),
                            form_revision: n,
                            fields: fields.clone(),
                        };
                        if let Err(e) = self.store.commit_form_revision(None, revision) {
                            return self.map_store_error(e, "form revision");
                        }
                        def.name = name.clone();
                        def.current_revision = n;
                        def.revision = def.revision.next();
                        let new_rev = def.revision.0;
                        if let Err(e) = self.store.commit_form(Some(*expected), def) {
                            return self.map_store_error(e, "form");
                        }
                        self.executed(
                            ReceiptEvent::FormDefined,
                            tenant_id,
                            principal,
                            cmd,
                            form.as_str(),
                            new_rev,
                            now,
                            &format!("form_revision={n} fields={}", fields.len()),
                        )
                    }
                }
            }
            Command::SubmitForm {
                submission,
                form,
                answers,
                person,
                ..
            } => {
                let def: FormDefinition = load!(
                    self.store.get_form(tenant_id, form),
                    self.store.locate_form(form),
                    format!("form {form}")
                );
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                if let Ok(Some(_)) = self.store.get_submission(tenant_id, submission) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("submission {submission}"),
                        },
                        now,
                    );
                }
                // The submission pins the form's CURRENT
                // definition revision, and the answers are
                // validated against exactly that revision's
                // fields. A missing revision record is a store
                // inconsistency, not a client error: Unknown,
                // and Unknown does not mutate.
                let pinned = def.current_revision;
                let revision = match self
                    .store
                    .get_form_revision(tenant_id, &form_revision_id(form, pinned))
                {
                    Ok(Some(r)) => r,
                    Ok(None) => {
                        return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "form {form} revision {pinned} missing"
                        )))
                    }
                    Err(e) => return self.unknown_store(e),
                };
                if let Err(detail) = validate_answers(&revision, answers) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::SchemaInvalid(detail),
                        now,
                    );
                }
                // A file answer files a document under the
                // submitter's name, so the referenced file must
                // be the submitter's own, bound to this
                // submission or to the submitter. A grant to
                // *read* someone else's file is not a basis to
                // file it as your answer.
                for answer in answers {
                    if let AnswerValue::File(fid) = &answer.value {
                        let reference: FileReference = load!(
                            self.store.get_file_reference(tenant_id, fid),
                            self.store.locate_file_reference(fid),
                            format!("file {fid}")
                        );
                        if reference.owner != *person {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::FileAccessDenied {
                                    entity: format!("file {fid}"),
                                },
                                now,
                            );
                        }
                        let bound_ok = match &reference.attached_to {
                            FileAttachment::Submission(s) => s == submission,
                            FileAttachment::Person(p) => p == person,
                        };
                        if !bound_ok {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::InvalidState {
                                    entity: format!("file {fid}"),
                                    detail: "file is bound elsewhere; it cannot answer \
                                             this submission"
                                        .to_string(),
                                },
                                now,
                            );
                        }
                    }
                }
                let entity = Submission {
                    id: submission.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    form: form.clone(),
                    form_revision: pinned,
                    submitted_by: person.clone(),
                    answers: answers.clone(),
                    state: SubmissionState::Submitted,
                    review_note: None,
                    reviewed_by: None,
                    submitted_at: now,
                };
                if let Err(e) = self.store.commit_submission(None, entity) {
                    return self.map_store_error(e, "submission");
                }
                self.executed(
                    ReceiptEvent::FormSubmitted,
                    tenant_id,
                    principal,
                    cmd,
                    submission.as_str(),
                    1,
                    now,
                    &format!("form={form} form_revision={pinned} by={person}"),
                )
            }
            Command::ReviewSubmission {
                submission,
                decision,
                reason,
                expected_revision,
                ..
            } => {
                let mut s: Submission = load!(
                    self.store.get_submission(tenant_id, submission),
                    self.store.locate_submission(submission),
                    format!("submission {submission}")
                );
                subject_check!(Some(&s.submitted_by));
                if s.state != SubmissionState::Submitted {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("submission {submission}"),
                            detail: format!("state {:?} is not Submitted", s.state),
                        },
                        now,
                    );
                }
                if s.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("submission {submission}"),
                        expected: expected_revision.0,
                        actual: s.revision.0,
                    });
                }
                s.state = match decision {
                    ReviewDecision::Accept => SubmissionState::Accepted,
                    ReviewDecision::Decline => SubmissionState::Declined,
                };
                s.review_note = reason.clone();
                s.reviewed_by = Some(principal.person_id.clone());
                s.revision = s.revision.next();
                let new_rev = s.revision.0;
                if let Err(e) = self.store.commit_submission(Some(*expected_revision), s) {
                    return self.map_store_error(e, "submission");
                }
                self.executed(
                    ReceiptEvent::SubmissionReviewed,
                    tenant_id,
                    principal,
                    cmd,
                    submission.as_str(),
                    new_rev,
                    now,
                    &format!(
                        "decision={decision:?}{}",
                        match reason {
                            Some(r) => format!(" reason={r}"),
                            None => String::new(),
                        }
                    ),
                )
            }
            Command::AttachFile {
                file,
                owner,
                content_digest,
                media_type,
                size_bytes,
                attached_to,
                ..
            } => {
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, owner),
                    self.store.locate_person(owner),
                    format!("person {owner}")
                );
                match attached_to {
                    FileAttachment::Submission(s) => {
                        let _s: Submission = load!(
                            self.store.get_submission(tenant_id, s),
                            self.store.locate_submission(s),
                            format!("submission {s}")
                        );
                    }
                    FileAttachment::Person(p) => {
                        let _bp: crate::identity::Person = load!(
                            self.store.get_person(tenant_id, p),
                            self.store.locate_person(p),
                            format!("person {p}")
                        );
                    }
                }
                if let Ok(Some(_)) = self.store.get_file_reference(tenant_id, file) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("file {file}"),
                        },
                        now,
                    );
                }
                // The reference is all the core ever holds:
                // owner, tenant, digest, binding. Visibility is
                // not taken from the command — the type has one
                // value, and this is it (ST-04).
                let entity = FileReference {
                    id: file.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    owner: owner.clone(),
                    content_digest: content_digest.clone(),
                    media_type: media_type.clone(),
                    size_bytes: *size_bytes,
                    visibility: FileVisibility::Private,
                    attached_to: attached_to.clone(),
                    attached_at: now,
                };
                if let Err(e) = self.store.commit_file_reference(None, entity) {
                    return self.map_store_error(e, "file reference");
                }
                self.executed(
                    ReceiptEvent::FileAttached,
                    tenant_id,
                    principal,
                    cmd,
                    file.as_str(),
                    1,
                    now,
                    &format!("owner={owner} digest={content_digest}"),
                )
            }
            Command::GrantFileAccess {
                grant,
                file,
                grantee,
                ..
            } => {
                let reference: FileReference = load!(
                    self.store.get_file_reference(tenant_id, file),
                    self.store.locate_file_reference(file),
                    format!("file {file}")
                );
                // Only the owner, or an any-subject holder of
                // the grant capability, may give a file away:
                // the subject of this command is the owner, and
                // the check runs against them (the
                // FulfilCommitment shape).
                subject_check!(Some(&reference.owner));
                let _g: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, grantee),
                    self.store.locate_person(grantee),
                    format!("person {grantee}")
                );
                if let Ok(Some(_)) = self.store.get_file_grant(tenant_id, grant) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("file grant {grant}"),
                        },
                        now,
                    );
                }
                let existing = match self.store.grants_for_file(tenant_id, file) {
                    Ok(g) => g,
                    Err(e) => return self.unknown_store(e),
                };
                if existing
                    .iter()
                    .any(|g| g.grantee == *grantee && g.state == FileGrantState::Active)
                {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("active file grant for {grantee} on file {file}"),
                        },
                        now,
                    );
                }
                let entity = FileAccessGrant {
                    id: grant.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    file: file.clone(),
                    grantee: grantee.clone(),
                    granted_by: principal.person_id.clone(),
                    state: FileGrantState::Active,
                };
                if let Err(e) = self.store.commit_file_grant(None, entity) {
                    return self.map_store_error(e, "file grant");
                }
                self.executed(
                    ReceiptEvent::FileAccessGranted,
                    tenant_id,
                    principal,
                    cmd,
                    grant.as_str(),
                    1,
                    now,
                    &format!("file={file} grantee={grantee}"),
                )
            }
            Command::RevokeFileAccess {
                grant,
                expected_revision,
                ..
            } => {
                let mut g: FileAccessGrant = load!(
                    self.store.get_file_grant(tenant_id, grant),
                    self.store.locate_file_grant(grant),
                    format!("file grant {grant}")
                );
                let reference: FileReference = load!(
                    self.store.get_file_reference(tenant_id, &g.file),
                    self.store.locate_file_reference(&g.file),
                    format!("file {}", g.file)
                );
                subject_check!(Some(&reference.owner));
                if g.state != FileGrantState::Active {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("file grant {grant}"),
                            detail: format!("state {:?} is not Active", g.state),
                        },
                        now,
                    );
                }
                if g.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("file grant {grant}"),
                        expected: expected_revision.0,
                        actual: g.revision.0,
                    });
                }
                g.state = FileGrantState::Revoked;
                g.revision = g.revision.next();
                let new_rev = g.revision.0;
                let detail = format!("file={} grantee={}", g.file, g.grantee);
                if let Err(e) = self.store.commit_file_grant(Some(*expected_revision), g) {
                    return self.map_store_error(e, "file grant");
                }
                self.executed(
                    ReceiptEvent::FileAccessRevoked,
                    tenant_id,
                    principal,
                    cmd,
                    grant.as_str(),
                    new_rev,
                    now,
                    &detail,
                )
            }
            Command::SendMessage {
                message,
                sender,
                recipients,
                subject,
                body,
                ..
            } => {
                let _s: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, sender),
                    self.store.locate_person(sender),
                    format!("person {sender}")
                );
                for recipient in recipients {
                    let _r: crate::identity::Person = load!(
                        self.store.get_person(tenant_id, recipient),
                        self.store.locate_person(recipient),
                        format!("person {recipient}")
                    );
                }
                if let Ok(Some(_)) = self.store.get_message(tenant_id, message) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("message {message}"),
                        },
                        now,
                    );
                }
                let entity = Message {
                    id: message.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    sender: sender.clone(),
                    recipients: recipients.clone(),
                    subject: subject.clone(),
                    body: body.clone(),
                    sent_at: now,
                };
                if let Err(e) = self.store.commit_message(None, entity) {
                    return self.map_store_error(e, "message");
                }
                let to = recipients
                    .iter()
                    .map(|r| r.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                self.executed(
                    ReceiptEvent::MessageSent,
                    tenant_id,
                    principal,
                    cmd,
                    message.as_str(),
                    1,
                    now,
                    &format!("from={sender} to={to}"),
                )
            }
            Command::SetNotificationPreference {
                preference,
                person,
                channel,
                category,
                opted_in,
                expected_revision,
                ..
            } => {
                let _p: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, person),
                    self.store.locate_person(person),
                    format!("person {person}")
                );
                match expected_revision {
                    None => {
                        // First record for this triple: no
                        // preference may already exist under
                        // any id, and the named id must be
                        // unused. Consent has exactly one
                        // current record per triple.
                        match self
                            .store
                            .preference_for(tenant_id, person, *channel, category)
                        {
                            Ok(Some(existing)) => {
                                return self.deny_receipted(
                                    tenant_id,
                                    Some(principal),
                                    cmd,
                                    DenyReason::AlreadyExists {
                                        entity: format!(
                                            "notification preference {} for person {person} \
                                             channel {channel:?} category {category}",
                                            existing.id
                                        ),
                                    },
                                    now,
                                )
                            }
                            Ok(None) => {}
                            Err(e) => return self.unknown_store(e),
                        }
                        if let Ok(Some(_)) = self.store.get_preference(tenant_id, preference) {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::AlreadyExists {
                                    entity: format!("notification preference {preference}"),
                                },
                                now,
                            );
                        }
                        let entity = NotificationPreference {
                            id: preference.clone(),
                            tenant: tenant_id.clone(),
                            revision: Revision::initial(),
                            person: person.clone(),
                            channel: *channel,
                            category: category.clone(),
                            opted_in: *opted_in,
                            updated_at: now,
                        };
                        if let Err(e) = self.store.commit_preference(None, entity) {
                            return self.map_store_error(e, "notification preference");
                        }
                        self.executed(
                            ReceiptEvent::NotificationPreferenceSet,
                            tenant_id,
                            principal,
                            cmd,
                            preference.as_str(),
                            1,
                            now,
                            &format!(
                                "person={person} channel={channel:?} category={category} \
                                 opted_in={opted_in}"
                            ),
                        )
                    }
                    Some(expected) => {
                        let mut p: NotificationPreference = load!(
                            self.store.get_preference(tenant_id, preference),
                            self.store.locate_preference(preference),
                            format!("notification preference {preference}")
                        );
                        // The id names the record; the command
                        // restates its triple. A disagreement
                        // means the command is about a different
                        // preference than the one it names —
                        // refuse it as malformed, do not guess
                        // which half to believe.
                        if p.person != *person || p.channel != *channel || p.category != *category {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::SchemaInvalid(format!(
                                    "preference {preference} records person {} channel {:?} \
                                     category {}, not person {person} channel {channel:?} \
                                     category {category}",
                                    p.person, p.channel, p.category
                                )),
                                now,
                            );
                        }
                        if p.revision != *expected {
                            return ExecutionOutcome::Conflict(RevisionConflict {
                                entity: format!("notification preference {preference}"),
                                expected: expected.0,
                                actual: p.revision.0,
                            });
                        }
                        p.opted_in = *opted_in;
                        p.updated_at = now;
                        p.revision = p.revision.next();
                        let new_rev = p.revision.0;
                        if let Err(e) = self.store.commit_preference(Some(*expected), p) {
                            return self.map_store_error(e, "notification preference");
                        }
                        self.executed(
                            ReceiptEvent::NotificationPreferenceSet,
                            tenant_id,
                            principal,
                            cmd,
                            preference.as_str(),
                            new_rev,
                            now,
                            &format!(
                                "person={person} channel={channel:?} category={category} \
                                 opted_in={opted_in}"
                            ),
                        )
                    }
                }
            }
            Command::QueueNotification {
                entry,
                recipient,
                channel,
                category,
                class,
                subject,
                body,
                related_message,
                ..
            } => {
                let _r: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, recipient),
                    self.store.locate_person(recipient),
                    format!("person {recipient}")
                );
                if let Some(m) = related_message {
                    let _m: Message = load!(
                        self.store.get_message(tenant_id, m),
                        self.store.locate_message(m),
                        format!("message {m}")
                    );
                }
                if let Ok(Some(_)) = self.store.get_outbox_entry(tenant_id, entry) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("outbox entry {entry}"),
                        },
                        now,
                    );
                }
                // THE consent question (ST-05). The kernel
                // reads the preference from committed state,
                // inside this transaction — the command carries
                // no observation of it. A read failure is not
                // an error of this command and not a default:
                // it is an input to the decision, and the
                // decision it produces is Suppress, with the
                // Unknown recorded on the entry and on the
                // receipt. The entry is created either way —
                // suppressed entries are the inspectable
                // record that the question was asked and
                // answered closed.
                let decision = match self
                    .store
                    .preference_for(tenant_id, recipient, *channel, category)
                {
                    Ok(pref) => delivery_decision(
                        tenant_id,
                        recipient,
                        *channel,
                        category,
                        *class,
                        pref.as_ref(),
                    ),
                    Err(e) => SuppressionDecision::Suppress(SuppressionReason::PreferenceUnknown(
                        format!("preference read failed: {e:?}"),
                    )),
                };
                let (state, decision_detail) = match &decision {
                    SuppressionDecision::Send => (OutboxState::Pending, "pending".to_string()),
                    SuppressionDecision::Suppress(reason) => (
                        OutboxState::Suppressed(reason.clone()),
                        format!("suppressed:{reason:?}"),
                    ),
                };
                let entity = OutboxEntry {
                    id: entry.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    recipient: recipient.clone(),
                    channel: *channel,
                    category: category.clone(),
                    class: *class,
                    subject: subject.clone(),
                    body: body.clone(),
                    related_message: related_message.clone(),
                    state,
                    queued_by: principal.person_id.clone(),
                    queued_at: now,
                };
                if let Err(e) = self.store.commit_outbox_entry(None, entity) {
                    return self.map_store_error(e, "outbox entry");
                }
                self.executed(
                    ReceiptEvent::NotificationQueued,
                    tenant_id,
                    principal,
                    cmd,
                    entry.as_str(),
                    1,
                    now,
                    &format!(
                        "to={recipient} channel={channel:?} category={category} \
                         class={class:?} decision={decision_detail}"
                    ),
                )
            }
            Command::MarkDelivered {
                entry,
                expected_revision,
                ..
            } => {
                let mut e: OutboxEntry = load!(
                    self.store.get_outbox_entry(tenant_id, entry),
                    self.store.locate_outbox_entry(entry),
                    format!("outbox entry {entry}")
                );
                subject_check!(Some(&e.recipient));
                if e.state != OutboxState::Pending {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("outbox entry {entry}"),
                            detail: format!(
                                "state {:?} is not Pending; only a pending entry can be \
                                 reported delivered",
                                e.state
                            ),
                        },
                        now,
                    );
                }
                if e.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("outbox entry {entry}"),
                        expected: expected_revision.0,
                        actual: e.revision.0,
                    });
                }
                e.state = OutboxState::Sent;
                e.revision = e.revision.next();
                let new_rev = e.revision.0;
                let detail = format!(
                    "to={} channel={:?} category={}",
                    e.recipient, e.channel, e.category
                );
                if let Err(e2) = self.store.commit_outbox_entry(Some(*expected_revision), e) {
                    return self.map_store_error(e2, "outbox entry");
                }
                self.executed(
                    ReceiptEvent::NotificationDelivered,
                    tenant_id,
                    principal,
                    cmd,
                    entry.as_str(),
                    new_rev,
                    now,
                    &detail,
                )
            }
            Command::MarkFailed {
                entry,
                reason,
                expected_revision,
                ..
            } => {
                let mut e: OutboxEntry = load!(
                    self.store.get_outbox_entry(tenant_id, entry),
                    self.store.locate_outbox_entry(entry),
                    format!("outbox entry {entry}")
                );
                subject_check!(Some(&e.recipient));
                if e.state != OutboxState::Pending {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("outbox entry {entry}"),
                            detail: format!(
                                "state {:?} is not Pending; only a pending entry can be \
                                 reported failed",
                                e.state
                            ),
                        },
                        now,
                    );
                }
                if e.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("outbox entry {entry}"),
                        expected: expected_revision.0,
                        actual: e.revision.0,
                    });
                }
                e.state = OutboxState::Failed(reason.clone());
                e.revision = e.revision.next();
                let new_rev = e.revision.0;
                let detail = format!(
                    "to={} channel={:?} category={} reason={reason}",
                    e.recipient, e.channel, e.category
                );
                if let Err(e2) = self.store.commit_outbox_entry(Some(*expected_revision), e) {
                    return self.map_store_error(e2, "outbox entry");
                }
                self.executed(
                    ReceiptEvent::NotificationFailed,
                    tenant_id,
                    principal,
                    cmd,
                    entry.as_str(),
                    new_rev,
                    now,
                    &detail,
                )
            }
            Command::CreateDocument {
                document,
                kind,
                title,
                author,
                sections,
                ..
            } => {
                let _a: crate::identity::Person = load!(
                    self.store.get_person(tenant_id, author),
                    self.store.locate_person(author),
                    format!("person {author}")
                );
                if let Ok(Some(_)) = self.store.get_document(tenant_id, document) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("document {document}"),
                        },
                        now,
                    );
                }
                // Mint the body before the document points at
                // it: a document whose first revision is missing
                // would be a draft nothing can read, while an
                // orphaned ContentRevision is inert data no read
                // path reaches (every read goes through the
                // document). The DefineForm order, Phase 5.
                let revision = ContentRevision {
                    id: content_revision_id(document, 1),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    document: document.clone(),
                    content_revision: 1,
                    sections: sections.clone(),
                    revised_by: principal.person_id.clone(),
                    revised_at: now,
                };
                if let Err(e) = self.store.commit_content_revision(None, revision) {
                    return self.map_store_error(e, "content revision");
                }
                let entity = ContentDocument {
                    id: document.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    kind: kind.clone(),
                    title: title.clone(),
                    author: author.clone(),
                    current_revision: 1,
                    published_revision: None,
                    state: PublicationState::Draft,
                    created_at: now,
                    updated_at: now,
                };
                if let Err(e) = self.store.commit_document(None, entity) {
                    return self.map_store_error(e, "document");
                }
                self.executed(
                    ReceiptEvent::DocumentCreated,
                    tenant_id,
                    principal,
                    cmd,
                    document.as_str(),
                    1,
                    now,
                    &format!("kind={kind} author={author} sections={}", sections.len()),
                )
            }
            Command::ReviseDocument {
                document,
                sections,
                expected_revision,
                ..
            } => {
                let mut doc: ContentDocument = load!(
                    self.store.get_document(tenant_id, document),
                    self.store.locate_document(document),
                    format!("document {document}")
                );
                subject_check!(Some(&doc.author));
                // The revision check comes BEFORE anything is
                // minted: a stale editor's attempt leaves no
                // orphan revision behind, and the conflict names
                // the revision the winning editor created.
                if doc.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("document {document}"),
                        expected: expected_revision.0,
                        actual: doc.revision.0,
                    });
                }
                let n = doc.current_revision + 1;
                let revision = ContentRevision {
                    id: content_revision_id(document, n),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    document: document.clone(),
                    content_revision: n,
                    sections: sections.clone(),
                    revised_by: principal.person_id.clone(),
                    revised_at: now,
                };
                if let Err(e) = self.store.commit_content_revision(None, revision) {
                    return self.map_store_error(e, "content revision");
                }
                doc.current_revision = n;
                doc.revision = doc.revision.next();
                doc.updated_at = now;
                let new_rev = doc.revision.0;
                if let Err(e) = self.store.commit_document(Some(*expected_revision), doc) {
                    return self.map_store_error(e, "document");
                }
                self.executed(
                    ReceiptEvent::DocumentRevised,
                    tenant_id,
                    principal,
                    cmd,
                    document.as_str(),
                    new_rev,
                    now,
                    &format!("content_revision={n} sections={}", sections.len()),
                )
            }
            Command::PublishDocument {
                document,
                content_revision,
                expected_revision,
                ..
            } => {
                let mut doc: ContentDocument = load!(
                    self.store.get_document(tenant_id, document),
                    self.store.locate_document(document),
                    format!("document {document}")
                );
                subject_check!(Some(&doc.author));
                if doc.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("document {document}"),
                        expected: expected_revision.0,
                        actual: doc.revision.0,
                    });
                }
                if *content_revision > doc.current_revision {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("document {document}"),
                            detail: format!(
                                "content revision {content_revision} does not exist; \
                                 the latest minted revision is {}",
                                doc.current_revision
                            ),
                        },
                        now,
                    );
                }
                // The named revision must be on record, not
                // merely in range: a gap in the revision record
                // is a store inconsistency, and publishing a
                // pointer at a missing body would hand readers
                // an Unknown — refuse it here instead (the
                // SubmitForm pinned-revision discipline).
                match self.store.get_content_revision(
                    tenant_id,
                    &content_revision_id(document, *content_revision),
                ) {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        return ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "document {document} content revision {content_revision} missing"
                        )))
                    }
                    Err(e) => return self.unknown_store(e),
                }
                doc.published_revision = Some(*content_revision);
                doc.state = PublicationState::Published;
                doc.revision = doc.revision.next();
                doc.updated_at = now;
                let new_rev = doc.revision.0;
                if let Err(e) = self.store.commit_document(Some(*expected_revision), doc) {
                    return self.map_store_error(e, "document");
                }
                self.executed(
                    ReceiptEvent::DocumentPublished,
                    tenant_id,
                    principal,
                    cmd,
                    document.as_str(),
                    new_rev,
                    now,
                    &format!("content_revision={content_revision}"),
                )
            }
            Command::WithdrawDocument {
                document,
                expected_revision,
                ..
            } => {
                let mut doc: ContentDocument = load!(
                    self.store.get_document(tenant_id, document),
                    self.store.locate_document(document),
                    format!("document {document}")
                );
                subject_check!(Some(&doc.author));
                if doc.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("document {document}"),
                        expected: expected_revision.0,
                        actual: doc.revision.0,
                    });
                }
                if doc.state != PublicationState::Published {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("document {document}"),
                            detail: format!(
                                "state {:?} is not Published; only a published document \
                                 can be withdrawn",
                                doc.state
                            ),
                        },
                        now,
                    );
                }
                // The last-published revision stays on the
                // record: withdrawal changes what readers see
                // now, not what was public then.
                let last = doc.published_revision;
                doc.state = PublicationState::Withdrawn;
                doc.revision = doc.revision.next();
                doc.updated_at = now;
                let new_rev = doc.revision.0;
                if let Err(e) = self.store.commit_document(Some(*expected_revision), doc) {
                    return self.map_store_error(e, "document");
                }
                self.executed(
                    ReceiptEvent::DocumentWithdrawn,
                    tenant_id,
                    principal,
                    cmd,
                    document.as_str(),
                    new_rev,
                    now,
                    &format!(
                        "last_published_revision={}",
                        last.map(|n| n.to_string())
                            .unwrap_or_else(|| "none".to_string())
                    ),
                )
            }
            Command::QueueForSync {
                entity_kind,
                entity_id,
                ..
            } => self.execute_sync_transition(
                principal,
                tenant_id,
                cmd,
                *entity_kind,
                entity_id,
                SyncState::PendingSync,
                ReceiptEvent::SyncQueued,
                now,
            ),
            Command::WithdrawFromSync {
                entity_kind,
                entity_id,
                ..
            } => self.execute_sync_transition(
                principal,
                tenant_id,
                cmd,
                *entity_kind,
                entity_id,
                SyncState::LocalOnly,
                ReceiptEvent::SyncWithdrawn,
                now,
            ),
            Command::ResolveConflict {
                conflict,
                winner,
                expected_revision,
                ..
            } => {
                let record: ConflictRecord = load!(
                    self.store.get_conflict(tenant_id, conflict),
                    self.store.locate_conflict(conflict),
                    format!("conflict {conflict}")
                );
                if record.state != ConflictState::Open {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("conflict {conflict}"),
                            detail: "conflict is already resolved".to_string(),
                        },
                        now,
                    );
                }
                if record.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("conflict {conflict}"),
                        expected: expected_revision.0,
                        actual: record.revision.0,
                    });
                }
                if *winner == ConflictWinner::Remote {
                    // The remote side wins by RE-EXECUTION, not
                    // by transplant: the preserved command runs
                    // the full pipeline again, as its origin
                    // principal, with its expected revision
                    // translated to the entity's current local
                    // revision. Authority is re-checked at
                    // resolution time; if the command no longer
                    // executes (the seat was not freed, the
                    // state moved on), the resolution is denied
                    // with that outcome and the conflict stays
                    // open — a resolver composes ordinary
                    // commands first (cancel the local hold,
                    // then resolve), which is the machinery
                    // working as designed, not a special case.
                    let mut inner = record.command.clone();
                    match self.entity_revision(tenant_id, record.entity_kind, &record.entity_id) {
                        Ok(Some(current)) => translate_expected_revision(&mut inner, current),
                        Ok(None) => {}
                        Err(e) => return self.unknown_store(e),
                    }
                    let inner_req = Request {
                        tenant: Some(tenant_id.clone()),
                        principal: Some(record.principal.clone()),
                        command: inner,
                    };
                    match self.execute(&inner_req, now) {
                        ExecutionOutcome::Executed(_) => {}
                        other => return other,
                    }
                }
                let mut resolved = record.clone();
                resolved.state = ConflictState::Resolved {
                    winner: *winner,
                    resolved_by: principal.person_id.clone(),
                    resolved_at: now,
                };
                resolved.revision = record.revision.next();
                let new_rev = resolved.revision.0;
                if let Err(e) = self
                    .store
                    .commit_conflict(Some(*expected_revision), resolved)
                {
                    return self.map_store_error(e, "conflict");
                }
                // The entity's posture leaves Conflicted along
                // the table's edge: the resolution is offered
                // (PendingSync) — what the peer does with it is
                // the next sync's business.
                if let Ok(Some(sync)) =
                    self.store
                        .get_sync_record(tenant_id, record.entity_kind, &record.entity_id)
                {
                    if sync.state == SyncState::Conflicted {
                        let moved = SyncRecord {
                            state: SyncState::PendingSync,
                            revision: sync.revision.next(),
                            ..sync.clone()
                        };
                        let _ = self.store.commit_sync_record(Some(sync.revision), moved);
                    }
                }
                self.executed(
                    ReceiptEvent::ConflictResolved,
                    tenant_id,
                    principal,
                    cmd,
                    conflict.as_str(),
                    new_rev,
                    now,
                    &format!(
                        "kind={} entity={} winner={winner:?} origin={} origin_seq={}",
                        record.entity_kind.name(),
                        record.entity_id,
                        record.origin,
                        record.origin_seq
                    ),
                )
            }
            Command::DeclareRelationship {
                relationship,
                peer,
                scope,
                contact,
                ..
            } => {
                if let Ok(Some(_)) = self.store.get_relationship(tenant_id, relationship) {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::AlreadyExists {
                            entity: format!("relationship {relationship}"),
                        },
                        now,
                    );
                }
                // The named contact must be one of *this*
                // tenant's own persons: a declaration may only
                // offer what the declarer holds. A contact id
                // that lives under another tenant is a boundary
                // violation, exactly as for any other entity
                // reference (§3) — a declaration is not a way to
                // point at the peer's people.
                if let Some(contact) = contact {
                    let _c: crate::identity::Person = load!(
                        self.store.get_person(tenant_id, contact),
                        self.store.locate_person(contact),
                        format!("person {contact}")
                    );
                }
                // One live declaration per pair. A second live
                // declaration toward the same peer would make
                // the pair's offered scope ambiguous; changing
                // scope is revoke + declare, two receipted acts.
                match self.store.relationships_in_tenant(tenant_id) {
                    Ok(decls) => {
                        if decls.iter().any(|d| {
                            d.peer == *peer
                                && d.state == crate::relationships::DeclarationState::Declared
                        }) {
                            return self.deny_receipted(
                                tenant_id,
                                Some(principal),
                                cmd,
                                DenyReason::AlreadyExists {
                                    entity: format!("relationship with tenant {peer}"),
                                },
                                now,
                            );
                        }
                    }
                    Err(e) => return self.unknown_store(e),
                }
                let entity = crate::relationships::RelationshipDeclaration {
                    id: relationship.clone(),
                    tenant: tenant_id.clone(),
                    revision: Revision::initial(),
                    peer: peer.clone(),
                    scope: *scope,
                    contact: contact.clone(),
                    state: crate::relationships::DeclarationState::Declared,
                    declared_by: principal.person_id.clone(),
                };
                if let Err(e) = self.store.commit_relationship(None, entity) {
                    return self.map_store_error(e, "relationship");
                }
                self.executed(
                    ReceiptEvent::RelationshipDeclared,
                    tenant_id,
                    principal,
                    cmd,
                    relationship.as_str(),
                    1,
                    now,
                    &format!(
                        "peer={peer} addressing={} directory={}",
                        scope.addressing, scope.directory
                    ),
                )
            }
            Command::RevokeRelationship {
                relationship,
                expected_revision,
                ..
            } => {
                let mut d: crate::relationships::RelationshipDeclaration = load!(
                    self.store.get_relationship(tenant_id, relationship),
                    self.store.locate_relationship(relationship),
                    format!("relationship {relationship}")
                );
                if d.state != crate::relationships::DeclarationState::Declared {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("relationship {relationship}"),
                            detail: "declaration is already revoked".to_string(),
                        },
                        now,
                    );
                }
                if d.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("relationship {relationship}"),
                        expected: expected_revision.0,
                        actual: d.revision.0,
                    });
                }
                let peer = d.peer.clone();
                d.state = crate::relationships::DeclarationState::Revoked;
                d.revision = d.revision.next();
                let new_rev = d.revision.0;
                if let Err(e) = self.store.commit_relationship(Some(*expected_revision), d) {
                    return self.map_store_error(e, "relationship");
                }
                self.executed(
                    ReceiptEvent::RelationshipRevoked,
                    tenant_id,
                    principal,
                    cmd,
                    relationship.as_str(),
                    new_rev,
                    now,
                    &format!("peer={peer}"),
                )
            }
            // Follow-up 5: tenant lifecycle transitions. The
            // tenant record itself is the state; both arms load
            // it fresh, judge the transition against committed
            // state, and commit against the expected revision.
            // The stage-1.5 gate has already fixed the pre-state
            // each arm can meet — ArchiveTenant reaches here
            // only against an Active tenant (an archived one was
            // denied at the gate), UnarchiveTenant against
            // either — so the unarchive arm's state check is the
            // live one and the archive arm's is defence in depth,
            // kept so each arm is correct read on its own.
            Command::ArchiveTenant {
                expected_revision, ..
            } => {
                let mut t = match self.store.get_tenant(tenant_id) {
                    Ok(Some(t)) => t,
                    Ok(None) => {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::NotFound {
                                entity: format!("tenant {tenant_id}"),
                            },
                            now,
                        )
                    }
                    Err(e) => return self.unknown_store(e),
                };
                if t.status == crate::tenant::TenantStatus::Archived {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("tenant {tenant_id}"),
                            detail: "tenant is already archived".to_string(),
                        },
                        now,
                    );
                }
                if t.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("tenant {tenant_id}"),
                        expected: expected_revision.0,
                        actual: t.revision.0,
                    });
                }
                t.status = crate::tenant::TenantStatus::Archived;
                t.revision = t.revision.next();
                let new_rev = t.revision.0;
                if let Err(e) = self.store.commit_tenant(Some(*expected_revision), t) {
                    return self.map_store_error(e, "tenant");
                }
                self.executed(
                    ReceiptEvent::TenantArchived,
                    tenant_id,
                    principal,
                    cmd,
                    tenant_id.as_str(),
                    new_rev,
                    now,
                    "status=archived",
                )
            }
            Command::UnarchiveTenant {
                expected_revision, ..
            } => {
                let mut t = match self.store.get_tenant(tenant_id) {
                    Ok(Some(t)) => t,
                    Ok(None) => {
                        return self.deny_receipted(
                            tenant_id,
                            Some(principal),
                            cmd,
                            DenyReason::NotFound {
                                entity: format!("tenant {tenant_id}"),
                            },
                            now,
                        )
                    }
                    Err(e) => return self.unknown_store(e),
                };
                if t.status == crate::tenant::TenantStatus::Active {
                    return self.deny_receipted(
                        tenant_id,
                        Some(principal),
                        cmd,
                        DenyReason::InvalidState {
                            entity: format!("tenant {tenant_id}"),
                            detail: "tenant is not archived".to_string(),
                        },
                        now,
                    );
                }
                if t.revision != *expected_revision {
                    return ExecutionOutcome::Conflict(RevisionConflict {
                        entity: format!("tenant {tenant_id}"),
                        expected: expected_revision.0,
                        actual: t.revision.0,
                    });
                }
                t.status = crate::tenant::TenantStatus::Active;
                t.revision = t.revision.next();
                let new_rev = t.revision.0;
                if let Err(e) = self.store.commit_tenant(Some(*expected_revision), t) {
                    return self.map_store_error(e, "tenant");
                }
                self.executed(
                    ReceiptEvent::TenantUnarchived,
                    tenant_id,
                    principal,
                    cmd,
                    tenant_id.as_str(),
                    new_rev,
                    now,
                    "status=active",
                )
            }
            Command::CreateTenant { .. } => {
                unreachable!("CreateTenant handled by its own path")
            }
        }
    }

    /// One posture transition, shared by the two sync commands:
    /// the target entity must exist under this tenant's
    /// boundary (elsewhere is a violation, nowhere is a
    /// not-found — posture for a phantom is refused), the
    /// transition must be an edge of the one table
    /// ([`SyncState::can_transition_to`]), and the record —
    /// created on first use, since absence is `LocalOnly` —
    /// commits against its own expected revision. The
    /// entity's own revision is never touched: posture is
    /// bookkeeping about the entity, not a mutation of it.
    #[allow(clippy::too_many_arguments)]
    fn execute_sync_transition(
        &mut self,
        principal: &AuthenticatedPrincipal,
        tenant_id: &TenantId,
        cmd: &Command,
        kind: SyncEntityKind,
        entity_id: &str,
        target: SyncState,
        event: ReceiptEvent,
        now: i64,
    ) -> ExecutionOutcome {
        let what = format!("{} {entity_id}", kind.name());
        match self.entity_presence(tenant_id, kind, entity_id) {
            Ok(EntityPresence::Here) => {}
            Ok(EntityPresence::Elsewhere(other)) => {
                return ExecutionOutcome::BoundaryViolation(BoundaryViolation {
                    entity: what,
                    entity_tenant: other,
                    context_tenant: tenant_id.clone(),
                })
            }
            Ok(EntityPresence::Nowhere) => {
                return self.deny_receipted(
                    tenant_id,
                    Some(principal),
                    cmd,
                    DenyReason::NotFound { entity: what },
                    now,
                )
            }
            Err(e) => return self.unknown_store(e),
        }
        let existing = match self.store.get_sync_record(tenant_id, kind, entity_id) {
            Ok(r) => r,
            Err(e) => return self.unknown_store(e),
        };
        let current = existing
            .as_ref()
            .map(|r| r.state)
            .unwrap_or(SyncState::LocalOnly);
        if !current.can_transition_to(target) {
            return self.deny_receipted(
                tenant_id,
                Some(principal),
                cmd,
                DenyReason::InvalidState {
                    entity: what,
                    detail: format!("sync state {current:?} cannot become {target:?}"),
                },
                now,
            );
        }
        let (expected, revision) = match &existing {
            Some(r) => (Some(r.revision), r.revision.next()),
            None => (None, Revision::initial()),
        };
        let record = SyncRecord {
            tenant: tenant_id.clone(),
            revision,
            entity_kind: kind,
            entity_id: entity_id.to_string(),
            state: target,
        };
        if let Err(e) = self.store.commit_sync_record(expected, record) {
            return self.map_store_error(e, "sync record");
        }
        self.executed(
            event,
            tenant_id,
            principal,
            cmd,
            entity_id,
            revision.0,
            now,
            &format!("kind={} from={current:?} to={target:?}", kind.name()),
        )
    }

    // ------------------------------------------------------------
    // Mesh replication (Phase 10, mission §§11–12).
    //
    // Export reads the op log the `execute` wrapper maintains;
    // import validates a signed operation independently and
    // re-executes its command through the ONE pipeline. There
    // is no mesh mutation path: an applied op is an ordinary
    // execution whose receipts name their origin, a rejected
    // op is a recorded verdict, and a divergent op is a
    // preserved conflict. See `mesh.rs` for the model.
    // ------------------------------------------------------------

    /// Export this node's signed operations for one tenant
    /// after the given origin chain position, in chain order —
    /// the offer a peer sync transmits. Signing happens here,
    /// at read time, over envelopes assembled from committed
    /// records (op log + receipt chain); the records are the
    /// history, the signature is recomputed from them, so an
    /// export can be re-derived by anyone holding the log and
    /// verified by anyone holding the public key.
    pub fn export_ops(
        &self,
        tenant: &TenantId,
        after_seq: u64,
    ) -> Result<Vec<SignedOp>, MeshError> {
        let identity = self.node.as_ref().ok_or(MeshError::NoNodeIdentity)?;
        let records = self
            .store
            .ops_after(tenant, after_seq)
            .map_err(|e| MeshError::StoreUnavailable(format!("{e:?}")))?;
        let receipts = self
            .store
            .receipts()
            .map_err(|e| MeshError::StoreUnavailable(format!("{e:?}")))?;
        let mut ops = Vec::new();
        for record in records {
            let receipt = receipts
                .iter()
                .find(|r| r.seq == record.receipt_seq && r.id == record.receipt_id)
                .ok_or_else(|| {
                    MeshError::StoreUnavailable(format!(
                        "op record at origin seq {} names receipt {}, which is not on the chain",
                        record.receipt_seq, record.receipt_id
                    ))
                })?;
            let envelope = OpEnvelope {
                origin: identity.node.clone(),
                tenant: tenant.clone(),
                origin_seq: record.receipt_seq,
                principal: record.principal.clone(),
                command: record.command.clone(),
                receipt: receipt.clone(),
            };
            ops.push(SignedOp::sign(identity, envelope));
        }
        Ok(ops)
    }

    /// Import one signed remote operation. Validation order is
    /// §11's list, cheapest and most damning first:
    ///
    /// 1. idempotence — a recorded verdict stands; the same
    ///    op id with a different digest is an equivocation
    ///    and is rejected without touching the first record;
    /// 2. tenant boundary — the receiver must host the tenant
    ///    (no chain exists to receipt under otherwise, the
    ///    ST-01 construction from 008);
    /// 3. origin authority — the origin must be a declared
    ///    peer *for this tenant*;
    /// 4. signature — Ed25519 against the declared key;
    /// 5. envelope coherence — the parts must agree, and the
    ///    command must be one replication carries;
    /// 6. re-execution — the command runs the ordinary
    ///    pipeline as the origin principal, against THIS
    ///    node's state: schema, capability, policy, revision
    ///    ancestry, state transition are all re-decided here.
    ///
    /// Step 6's outcome classifies the verdict: executed →
    /// Applied; authorization-class denial or boundary
    /// violation → RejectedRemote; revision conflict or a
    /// state-class denial (capacity, lifecycle, quantity,
    /// already-exists) → the divergence is preserved as a
    /// Conflicted record, never silently honoured and never
    /// silently dropped.
    pub fn import_op(&mut self, op: &SignedOp, now: i64) -> ImportOutcome {
        let env = &op.envelope;
        let tenant = env.tenant.clone();
        // 1. Idempotence / equivocation.
        match self.store.get_applied(&op.op_id()) {
            Ok(Some(record)) => {
                if record.digest == op.digest() {
                    return ImportOutcome::AlreadyRecorded(record.verdict);
                }
                return self.record_rejection(op, RejectionReason::OpIdCollision, now, false);
            }
            Ok(None) => {}
            Err(e) => {
                return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        }
        // 2. Tenant boundary.
        match self.store.get_tenant(&tenant) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return ImportOutcome::RejectedRemote {
                    reason: RejectionReason::UnknownTenant,
                    receipt: None,
                }
            }
            Err(e) => {
                return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        }
        // 3. Origin authority. No declaration in force ends
        // the question, but the reason names which absence it
        // is: never declared (`UndeclaredPeer`) or declared
        // and revoked (`PeerRevoked`, follow-up 17) — the
        // verdict registry records that trust was withdrawn,
        // not that it never existed.
        let peer = match self.store.get_peer(&tenant, &env.origin) {
            Ok(Some(p)) => p,
            Ok(None) => {
                let reason = match self.store.get_peer_revocation(&tenant, &env.origin) {
                    Ok(Some(_)) => RejectionReason::PeerRevoked,
                    Ok(None) => RejectionReason::UndeclaredPeer,
                    Err(e) => {
                        return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "{e:?}"
                        )))
                    }
                };
                return self.record_rejection(op, reason, now, true);
            }
            Err(e) => {
                return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
            }
        };
        // 4. Signature.
        if !op.verify(&peer.public_key) {
            return self.record_rejection(op, RejectionReason::BadSignature, now, true);
        }
        // 5. Envelope coherence + replicability.
        if let Err(detail) = envelope_coherence(op) {
            return self.record_rejection(
                op,
                RejectionReason::IncoherentEnvelope(detail),
                now,
                true,
            );
        }
        if !replicable_command(&env.command) {
            return self.record_rejection(op, RejectionReason::NonReplicableCommand, now, true);
        }
        let entity = command_entity(&env.command);
        // An entity with an unresolved conflict holds further
        // operations about it as conflicts too: nothing applies
        // on top of a divergence a human has not decided.
        if let Some((kind, entity_id)) = &entity {
            match self.store.get_sync_record(&tenant, *kind, entity_id) {
                Ok(Some(record)) if record.state == SyncState::Conflicted => {
                    return self.record_conflict(op, *kind, entity_id, None, now);
                }
                Ok(_) => {}
                Err(e) => {
                    return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                        "{e:?}"
                    )))
                }
            }
        }
        // 6. Re-execution through the ONE pipeline.
        self.import_origin = Some(format!(
            "mesh_origin={} mesh_origin_seq={} mesh_origin_receipt={}",
            env.origin, env.origin_seq, env.receipt.id
        ));
        let receipts_before = self.store.receipts().map(|r| r.len()).unwrap_or(0);
        let request = Request {
            tenant: Some(tenant.clone()),
            principal: Some(env.principal.clone()),
            command: env.command.clone(),
        };
        let outcome = self.execute(&request, now);
        self.import_origin = None;
        match outcome {
            ExecutionOutcome::Executed(receipt) => {
                if let Err(e) = self.record_applied_verdict(op, RecordedVerdict::Applied) {
                    return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                        "{e:?}"
                    )));
                }
                if let Some((kind, entity_id)) = &entity {
                    self.posture_after_applied(&tenant, *kind, entity_id);
                }
                ImportOutcome::Applied(receipt)
            }
            ExecutionOutcome::Denied(reason) => {
                if denial_is_state_divergence(&reason) {
                    match &entity {
                        Some((kind, entity_id)) => {
                            self.record_conflict(op, *kind, entity_id, None, now)
                        }
                        None => self.record_rejection(
                            op,
                            RejectionReason::AuthorizationDenied(reason),
                            now,
                            true,
                        ),
                    }
                } else {
                    if let Err(e) = self.record_applied_verdict(
                        op,
                        RecordedVerdict::RejectedRemote(format!(
                            "{:?}",
                            RejectionReason::AuthorizationDenied(reason.clone())
                        )),
                    ) {
                        return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                            "{e:?}"
                        )));
                    }
                    // The pipeline's own AuthorizationDenied
                    // receipt (provenance-prefixed) is the
                    // chain evidence for this rejection.
                    let receipt = self
                        .store
                        .receipts()
                        .ok()
                        .filter(|rs| rs.len() > receipts_before)
                        .and_then(|rs| rs.last().cloned());
                    ImportOutcome::RejectedRemote {
                        reason: RejectionReason::AuthorizationDenied(reason),
                        receipt,
                    }
                }
            }
            ExecutionOutcome::Conflict(conflict) => match &entity {
                Some((kind, entity_id)) => {
                    self.record_conflict(op, *kind, entity_id, Some(conflict.actual), now)
                }
                None => ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                    "revision conflict on a command with no primary entity: {conflict:?}"
                ))),
            },
            ExecutionOutcome::BoundaryViolation(bv) => {
                self.record_rejection(op, RejectionReason::BoundaryViolation(bv), now, true)
            }
            ExecutionOutcome::Unknown(u) => ImportOutcome::Unknown(u),
        }
    }

    /// Record a rejection in the applied-op registry and (when
    /// `receipt` is set and the tenant chain exists) as a
    /// `RemoteOperationRejected` receipt. The registry write is
    /// what makes the verdict idempotent; the receipt is the
    /// chain-visible evidence. `write_registry` is false only
    /// for op-id collisions, where the first verdict stands
    /// and the registry must not be rewritten.
    fn record_rejection(
        &mut self,
        op: &SignedOp,
        reason: RejectionReason,
        now: i64,
        write_registry: bool,
    ) -> ImportOutcome {
        if write_registry {
            if let Err(e) = self
                .record_applied_verdict(op, RecordedVerdict::RejectedRemote(format!("{reason:?}")))
            {
                return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")));
            }
        }
        let env = &op.envelope;
        let receipt = self.append_receipt(ReceiptDraft {
            event: ReceiptEvent::RemoteOperationRejected,
            tenant: env.tenant.clone(),
            actor: env.principal.person_id.clone(),
            action: env.command.required_capability().action.to_string(),
            entity: String::new(),
            revision: 0,
            timestamp: now,
            detail: format!(
                "origin={} origin_seq={} reason={reason:?}",
                env.origin, env.origin_seq
            ),
        });
        ImportOutcome::RejectedRemote {
            reason,
            receipt: receipt.ok(),
        }
    }

    /// Preserve a divergent remote operation as a conflict:
    /// the conflict record (the remote version, inspectable),
    /// the registry verdict, the entity's posture, and the
    /// chain receipt — in that order, so the record exists
    /// before anything claims it does.
    fn record_conflict(
        &mut self,
        op: &SignedOp,
        kind: SyncEntityKind,
        entity_id: &str,
        local_revision: Option<u64>,
        now: i64,
    ) -> ImportOutcome {
        let env = &op.envelope;
        let tenant = &env.tenant;
        let local_revision = match local_revision {
            Some(r) => r,
            None => self
                .entity_revision(tenant, kind, entity_id)
                .ok()
                .flatten()
                .map(|r| r.0)
                .unwrap_or(0),
        };
        let conflict_id = ConflictRecord::derive_id(&op.op_id(), tenant, kind, entity_id);
        let record = ConflictRecord {
            id: conflict_id.clone(),
            tenant: tenant.clone(),
            revision: Revision::initial(),
            entity_kind: kind,
            entity_id: entity_id.to_string(),
            origin: env.origin.clone(),
            origin_seq: env.origin_seq,
            origin_receipt: env.receipt.clone(),
            principal: env.principal.clone(),
            command: env.command.clone(),
            remote_expected_revision: command_expected_revision(&env.command),
            local_revision,
            state: ConflictState::Open,
            detected_at: now,
        };
        if let Err(e) = self.store.commit_conflict(None, record) {
            return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")));
        }
        if let Err(e) =
            self.record_applied_verdict(op, RecordedVerdict::Conflicted(conflict_id.clone()))
        {
            return ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")));
        }
        self.posture_after_conflict(tenant, kind, entity_id);
        match self.append_receipt(ReceiptDraft {
            event: ReceiptEvent::RemoteConflictDetected,
            tenant: tenant.clone(),
            actor: env.principal.person_id.clone(),
            action: env.command.required_capability().action.to_string(),
            entity: entity_id.to_string(),
            revision: local_revision,
            timestamp: now,
            detail: format!(
                "conflict={conflict_id} kind={} origin={} origin_seq={} origin_receipt={}",
                kind.name(),
                env.origin,
                env.origin_seq,
                env.receipt.id
            ),
        }) {
            Ok(receipt) => ImportOutcome::Conflicted {
                conflict: conflict_id,
                receipt,
            },
            Err(e) => ImportOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    fn record_applied_verdict(
        &mut self,
        op: &SignedOp,
        verdict: RecordedVerdict,
    ) -> Result<(), StoreError> {
        self.store.record_applied(AppliedOpRecord {
            op_id: op.op_id(),
            tenant: op.envelope.tenant.clone(),
            origin: op.envelope.origin.clone(),
            origin_seq: op.envelope.origin_seq,
            digest: op.digest(),
            verdict,
        })
    }

    /// Record a re-verdict: the post-merge disposition of
    /// one executed command, on the basis of one resolved
    /// conflict (the re-verdict model — see `mesh.rs`).
    ///
    /// Validation is the model's honesty rule: a re-verdict
    /// records a settlement that *happened*, so —
    ///
    /// - the basis conflict must exist in this tenant and be
    ///   **Resolved** (an open conflict has no settled
    ///   disposition to record);
    /// - the subject must be a **party** to that conflict:
    ///   its preserved remote operation, or a local operation
    ///   in this node's op log whose command disputes the
    ///   conflict's entity;
    /// - a `CompensatedBy` disposition is only meaningful
    ///   for a claim that executed *here* (the local party),
    ///   and must name a compensating command that actually
    ///   executed here: its op id must resolve in this
    ///   node's op log, to the very command named.
    ///
    /// The record commits against the subject's current
    /// re-verdict revision (a subject may be re-verdicted
    /// again by a later settlement), and a
    /// `ReVerdictRecorded` receipt is appended to the chain.
    /// The applied-op registry is never written: the first
    /// verdict stands as history, and this record is the
    /// later word about it — appended, never an edit.
    pub fn record_reverdict(
        &mut self,
        tenant: &TenantId,
        conflict_id: &ConflictId,
        subject_op_id: &str,
        verdict: ReVerdict,
        decided_by: PersonId,
        now: i64,
    ) -> Result<ReVerdictRecord, ReVerdictError> {
        let store_err = |e: StoreError| ReVerdictError::StoreUnavailable(format!("{e:?}"));
        let conflict = self
            .store
            .get_conflict(tenant, conflict_id)
            .map_err(store_err)?
            .ok_or(ReVerdictError::UnknownConflict)?;
        if matches!(conflict.state, ConflictState::Open) {
            return Err(ReVerdictError::ConflictStillOpen);
        }
        // Party check: the conflict's preserved remote op, or
        // a local op disputing the conflict's entity.
        let remote_op_id = format!("{}#{}", conflict.origin, conflict.origin_seq);
        let subject_is_remote = subject_op_id == remote_op_id;
        if !subject_is_remote {
            let local = self.local_op(tenant, subject_op_id)?;
            match local {
                Some(op)
                    if command_entity(&op.command)
                        == Some((conflict.entity_kind, conflict.entity_id.clone())) => {}
                _ => return Err(ReVerdictError::SubjectNotParty),
            }
        }
        if matches!(verdict, ReVerdict::Superseded) && !subject_is_remote {
            // Superseded is the remote party's disposition:
            // the local version stands in its place. A local
            // claim is never "superseded" — it stands, or it
            // was compensated.
            return Err(ReVerdictError::SubjectNotParty);
        }
        if let ReVerdict::CompensatedBy { command, by_op_id } = &verdict {
            // Compensation undoes an execution at THIS node:
            // the subject must be the local party, and the
            // compensating command must be one this node
            // actually executed, named verbatim.
            if subject_is_remote {
                return Err(ReVerdictError::SubjectNotParty);
            }
            match self.local_op(tenant, by_op_id)? {
                None => return Err(ReVerdictError::UnknownCompensatingOp),
                Some(op) if op.command != *command => {
                    return Err(ReVerdictError::CompensatorMismatch);
                }
                Some(_) => {}
            }
        }
        let existing = self.store.get_reverdict(subject_op_id).map_err(store_err)?;
        let revision = match &existing {
            Some(r) => r.revision.next(),
            None => Revision::initial(),
        };
        let record = ReVerdictRecord {
            id: ReVerdictRecord::derive_id(subject_op_id, conflict_id),
            tenant: tenant.clone(),
            revision,
            subject_op_id: subject_op_id.to_string(),
            conflict: conflict_id.clone(),
            verdict: verdict.clone(),
            decided_by: decided_by.clone(),
            decided_at: now,
        };
        self.store
            .commit_reverdict(existing.map(|r| r.revision), record.clone())
            .map_err(store_err)?;
        let disposition = match &verdict {
            ReVerdict::Stands => "stands".to_string(),
            ReVerdict::CompensatedBy { by_op_id, .. } => {
                format!("compensated_by={by_op_id}")
            }
            ReVerdict::Superseded => "superseded".to_string(),
        };
        self.append_receipt(ReceiptDraft {
            event: ReceiptEvent::ReVerdictRecorded,
            tenant: tenant.clone(),
            actor: decided_by,
            action: "sync.reverdict".to_string(),
            entity: subject_op_id.to_string(),
            revision: revision.0,
            timestamp: now,
            detail: format!("conflict={conflict_id} subject={subject_op_id} {disposition}"),
        })
        .map_err(store_err)?;
        Ok(record)
    }

    /// Look up one of this node's own recorded operations by
    /// its op id (`{this node}#{receipt_seq}`). `None` — the
    /// id is malformed, names another node, or names a chain
    /// position this node never recorded an operation at.
    fn local_op(&self, tenant: &TenantId, op_id: &str) -> Result<Option<OpRecord>, ReVerdictError> {
        let store_err = |e: StoreError| ReVerdictError::StoreUnavailable(format!("{e:?}"));
        let node = self.node.as_ref().ok_or(ReVerdictError::NoNodeIdentity)?;
        let Some((origin, seq)) = op_id.rsplit_once('#') else {
            return Ok(None);
        };
        if origin != node.node.as_str() {
            return Ok(None);
        }
        let Ok(seq) = seq.parse::<u64>() else {
            return Ok(None);
        };
        let ops = self
            .store
            .ops_after(tenant, seq.saturating_sub(1))
            .map_err(store_err)?;
        Ok(ops.into_iter().find(|o| o.receipt_seq == seq))
    }

    /// The current re-verdict for one subject operation, if
    /// one has been recorded at this node.
    pub fn reverdict_for(
        &self,
        subject_op_id: &str,
    ) -> Result<Option<ReVerdictRecord>, StoreError> {
        self.store.get_reverdict(subject_op_id)
    }

    /// The effective verdict on one operation: the latest
    /// re-verdict where one exists, the applied-op registry's
    /// first verdict where none does, `None` where this node
    /// has never decided anything about the operation.
    pub fn effective_verdict(&self, op_id: &str) -> Result<Option<EffectiveVerdict>, StoreError> {
        if let Some(record) = self.store.get_reverdict(op_id)? {
            return Ok(Some(match record.verdict {
                ReVerdict::Stands => EffectiveVerdict::Stands,
                ReVerdict::CompensatedBy { command, by_op_id } => {
                    EffectiveVerdict::CompensatedBy { command, by_op_id }
                }
                ReVerdict::Superseded => EffectiveVerdict::Superseded,
            }));
        }
        Ok(match self.store.get_applied(op_id)? {
            Some(record) => Some(match record.verdict {
                RecordedVerdict::Applied => EffectiveVerdict::Applied,
                RecordedVerdict::RejectedRemote(reason) => EffectiveVerdict::RejectedRemote(reason),
                RecordedVerdict::Conflicted(id) => EffectiveVerdict::Conflicted(id),
            }),
            None => None,
        })
    }

    /// Posture after a clean import: the entity now stands at
    /// the origin's validated revision. `PendingSync` advances
    /// along the table's edge to `Synced`; an entity with no
    /// record is *born* into the sync bookkeeping at `Synced`
    /// (a record's creation is not a transition — the table
    /// governs transitions of existing records, and §12's
    /// no-lying rule binds claims a node makes about itself,
    /// not facts a validated peer operation established). A
    /// record standing at `LocalOnly` — an operator withdrew
    /// this entity from replication — is left exactly there:
    /// an import does not override the operator.
    fn posture_after_applied(&mut self, tenant: &TenantId, kind: SyncEntityKind, entity_id: &str) {
        match self.store.get_sync_record(tenant, kind, entity_id) {
            Ok(Some(record)) => {
                if record.state == SyncState::PendingSync {
                    let moved = SyncRecord {
                        state: SyncState::Synced,
                        revision: record.revision.next(),
                        ..record.clone()
                    };
                    let _ = self.store.commit_sync_record(Some(record.revision), moved);
                }
            }
            Ok(None) => {
                let record = SyncRecord {
                    tenant: tenant.clone(),
                    revision: Revision::initial(),
                    entity_kind: kind,
                    entity_id: entity_id.to_string(),
                    state: SyncState::Synced,
                };
                let _ = self.store.commit_sync_record(None, record);
            }
            Err(_) => {}
        }
    }

    /// Posture after a conflict is recorded: `PendingSync` and
    /// `Synced` move to `Conflicted` along the table's edges; a
    /// record at `LocalOnly` (withdrawn by the operator) stays
    /// — the conflict record is the preservation, the posture
    /// keeps the operator's decision; no record → the entity
    /// enters the bookkeeping at `Conflicted`, the fact the
    /// peer's operation established.
    fn posture_after_conflict(&mut self, tenant: &TenantId, kind: SyncEntityKind, entity_id: &str) {
        match self.store.get_sync_record(tenant, kind, entity_id) {
            Ok(Some(record)) => {
                if matches!(record.state, SyncState::PendingSync | SyncState::Synced) {
                    let moved = SyncRecord {
                        state: SyncState::Conflicted,
                        revision: record.revision.next(),
                        ..record.clone()
                    };
                    let _ = self.store.commit_sync_record(Some(record.revision), moved);
                }
            }
            Ok(None) => {
                let record = SyncRecord {
                    tenant: tenant.clone(),
                    revision: Revision::initial(),
                    entity_kind: kind,
                    entity_id: entity_id.to_string(),
                    state: SyncState::Conflicted,
                };
                let _ = self.store.commit_sync_record(None, record);
            }
            Err(_) => {}
        }
    }

    /// The current revision of one entity, by kind — the
    /// sibling of `entity_presence` (Phase 9's bulk, paid a
    /// second time for the same reason: the store surface is
    /// per-entity, and a generic read would be a tenant-less
    /// one). `None` = no such entity here.
    fn entity_revision(
        &self,
        tenant: &TenantId,
        kind: SyncEntityKind,
        entity_id: &str,
    ) -> Result<Option<Revision>, StoreError> {
        macro_rules! probe {
            ($id_ty:ty, $get:ident) => {{
                let id = <$id_ty>::new(entity_id);
                match self.store.$get(tenant, &id)? {
                    Some(e) => Some(e.revision),
                    None => None,
                }
            }};
        }
        Ok(match kind {
            SyncEntityKind::Person => probe!(PersonId, get_person),
            SyncEntityKind::Organization => probe!(OrganizationId, get_organization),
            SyncEntityKind::Membership => probe!(MembershipId, get_membership),
            SyncEntityKind::Project => probe!(ProjectId, get_project),
            SyncEntityKind::WorkOrder => probe!(WorkOrderId, get_work_order),
            SyncEntityKind::Assignment => probe!(AssignmentId, get_assignment),
            SyncEntityKind::Dependency => probe!(DependencyId, get_dependency),
            SyncEntityKind::Milestone => probe!(MilestoneId, get_milestone),
            SyncEntityKind::Place => probe!(PlaceId, get_place),
            SyncEntityKind::Event => probe!(EventId, get_event),
            SyncEntityKind::Schedule => probe!(ScheduleId, get_schedule),
            SyncEntityKind::Occurrence => probe!(OccurrenceId, get_occurrence),
            SyncEntityKind::Reservation => probe!(ReservationId, get_reservation),
            SyncEntityKind::Resource => probe!(ResourceId, get_resource),
            SyncEntityKind::ResourceNeed => probe!(ResourceNeedId, get_need),
            SyncEntityKind::ResourceOffer => probe!(ResourceOfferId, get_offer),
            SyncEntityKind::ResourceCommitment => {
                probe!(ResourceCommitmentId, get_commitment)
            }
            SyncEntityKind::InventoryObservation => {
                probe!(InventoryObservationId, get_observation)
            }
            SyncEntityKind::FormDefinition => probe!(FormDefinitionId, get_form),
            SyncEntityKind::Submission => probe!(SubmissionId, get_submission),
            SyncEntityKind::FileReference => probe!(FileReferenceId, get_file_reference),
            SyncEntityKind::Message => probe!(MessageId, get_message),
            SyncEntityKind::NotificationPreference => {
                probe!(NotificationPreferenceId, get_preference)
            }
            SyncEntityKind::OutboxEntry => probe!(OutboxEntryId, get_outbox_entry),
            SyncEntityKind::ContentDocument => probe!(ContentDocumentId, get_document),
        })
    }

    /// The principal's effective capabilities in a tenant: direct
    /// grants plus the capabilities of every role on every *active*
    /// membership they hold in the tenant. A suspended membership
    /// contributes nothing (autopsy row 8: suspension releases the
    /// member's commitments; authority pauses with it).
    ///
    /// This is the pipeline's own computation, exposed as a read
    /// (the followup-4 composition point): the hosted tool binding
    /// gathers a caller's set here and evaluates it with
    /// `Capability::permits` at minting time. The accessor confers
    /// no authority — it creates nothing, receipts nothing, and
    /// widens nothing: the values it returns are exactly the ones
    /// stage 4 of `execute` would test, and any use of them still
    /// has to pass the predicate at the use site. A read: appends
    /// nothing.
    pub fn effective_capabilities(
        &self,
        tenant: &TenantId,
        person: &PersonId,
    ) -> Result<Vec<Capability>, StoreError> {
        let mut caps = Vec::new();
        for grant in self.store.grants_for(tenant, person)? {
            caps.push(grant.capability);
        }
        for membership in self.store.memberships_of_person(tenant, person)? {
            if membership.state != MembershipState::Active {
                continue;
            }
            for role_name in &membership.roles {
                if let Some(role) = self.store.get_role_by_name(tenant, role_name)? {
                    caps.extend(role.capabilities.iter().cloned());
                }
            }
        }
        Ok(caps)
    }

    /// Prefix a receipt detail with the import provenance
    /// while a remote operation is being re-executed, so the
    /// receiver's chain names the origin of every act an
    /// import causes (Phase 10). Outside an import the detail
    /// is unchanged.
    fn detail_with_origin(&self, detail: &str) -> String {
        match &self.import_origin {
            Some(origin) if detail.is_empty() => origin.clone(),
            Some(origin) => format!("{origin} {detail}"),
            None => detail.to_string(),
        }
    }

    fn append_receipt(&mut self, draft: ReceiptDraft) -> Result<Receipt, StoreError> {
        let existing = self.store.receipts()?;
        let (seq, prev) = match existing.last() {
            Some(r) => (r.seq + 1, r.id.clone()),
            None => (0, "GENESIS".to_string()),
        };
        let receipt = Receipt::seal(draft, seq, prev);
        self.store.append_receipt(receipt.clone())?;
        Ok(receipt)
    }

    #[allow(clippy::too_many_arguments)]
    fn executed(
        &mut self,
        event: ReceiptEvent,
        tenant: &TenantId,
        principal: &AuthenticatedPrincipal,
        cmd: &Command,
        entity: &str,
        revision: u64,
        now: i64,
        detail: &str,
    ) -> ExecutionOutcome {
        match self.append_receipt(ReceiptDraft {
            event,
            tenant: tenant.clone(),
            actor: principal.person_id.clone(),
            action: cmd.required_capability().action.to_string(),
            entity: entity.to_string(),
            revision,
            timestamp: now,
            detail: self.detail_with_origin(detail),
        }) {
            Ok(r) => ExecutionOutcome::Executed(r),
            Err(e) => ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}"))),
        }
    }

    /// Record a denial on the tenant's chain (best effort: if the
    /// log itself is failing, the denial still stands) and return it.
    fn deny_receipted(
        &mut self,
        tenant: &TenantId,
        principal: Option<&AuthenticatedPrincipal>,
        cmd: &Command,
        reason: DenyReason,
        now: i64,
    ) -> ExecutionOutcome {
        let actor = principal
            .map(|p| p.person_id.clone())
            .unwrap_or_else(|| PersonId::new("unauthenticated"));
        let detail = self.detail_with_origin(&format!("{reason:?}"));
        let _ = self.append_receipt(ReceiptDraft {
            event: ReceiptEvent::AuthorizationDenied,
            tenant: tenant.clone(),
            actor,
            action: cmd.required_capability().action.to_string(),
            entity: String::new(),
            revision: 0,
            timestamp: now,
            detail,
        });
        ExecutionOutcome::Denied(reason)
    }

    fn unknown_store(&self, e: StoreError) -> ExecutionOutcome {
        ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!("{e:?}")))
    }

    fn map_store_error(&self, e: StoreError, what: &str) -> ExecutionOutcome {
        match e {
            StoreError::RevisionConflict {
                expected, actual, ..
            } => ExecutionOutcome::Conflict(RevisionConflict {
                entity: what.to_string(),
                expected,
                actual,
            }),
            StoreError::AlreadyExists { entity } => {
                ExecutionOutcome::Denied(DenyReason::AlreadyExists { entity })
            }
            StoreError::Unavailable(detail) => {
                ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(detail))
            }
            StoreError::CorruptLog { line, detail } => {
                ExecutionOutcome::Unknown(UnknownReason::StoreUnavailable(format!(
                    "corrupt append log at line {line}: {detail}"
                )))
            }
        }
    }
}

/// Whether a pipeline denial during mesh import classifies as
/// state divergence (the op was legitimate and authorized, but
/// the two nodes' states have moved apart → preserve as a
/// conflict) rather than an authorization failure (the
/// receiver's kernel would deny this op → RejectedRemote).
/// The line is §11's validation list read as two questions:
/// *authority* questions (capability, policy, schema,
/// authentication, existence) reject; *ancestry/state*
/// questions (revision — which arrives as its own outcome —
/// capacity, lifecycle state, quantity, already-exists)
/// conflict. `NotFound` rejects: in chain-order delivery it
/// means the op's world genuinely is not the receiver's, and
/// inventing a conflict over an absent entity would preserve
/// a divergence that may only be an ordering artefact.
fn denial_is_state_divergence(reason: &DenyReason) -> bool {
    matches!(
        reason,
        DenyReason::CapacityExhausted { .. }
            | DenyReason::QuantityExhausted { .. }
            | DenyReason::InvalidState { .. }
            | DenyReason::AlreadyExists { .. }
            // Follow-up 5: archival is lifecycle state — the
            // op was legitimate at its origin; this node's
            // tenant has since been frozen. Preserve, don't
            // reject: unarchiving makes the op executable.
            | DenyReason::TenantArchived
    )
}

/// The mesh envelope's internal agreement (Phase 10): the
/// command's tenant, the receipt's tenant, the chain position
/// and the actor must all be the envelope's, and the origin
/// receipt's content id must recompute — a receipt that does
/// not verify against itself is not evidence of anything.
fn envelope_coherence(op: &SignedOp) -> Result<(), String> {
    let env = &op.envelope;
    if env.command.tenant() != &env.tenant {
        return Err("command tenant disagrees with envelope tenant".to_string());
    }
    if env.receipt.tenant != env.tenant {
        return Err("receipt tenant disagrees with envelope tenant".to_string());
    }
    if env.receipt.seq != env.origin_seq {
        return Err("receipt seq disagrees with origin_seq".to_string());
    }
    if env.receipt.actor != env.principal.person_id {
        return Err("receipt actor disagrees with envelope principal".to_string());
    }
    if env.receipt.id != env.receipt.recompute_id() {
        return Err("origin receipt content id does not recompute".to_string());
    }
    Ok(())
}

/// Materialise a `Role` entity from a tenant configuration
/// definition. Subject scope comes from the definition: roles that
/// may act on any subject get `Any`; the rest get `SelfOnly`
/// (which constrains only subject-bearing commands).
fn materialise_role(tenant: &TenantId, def: &RoleDefinition) -> crate::capability::Role {
    let subject_scope = if def.any_subject {
        crate::capability::SubjectScope::Any
    } else {
        crate::capability::SubjectScope::SelfOnly
    };
    let capabilities = def
        .capability_actions
        .iter()
        .map(|action| Capability {
            action: action.clone(),
            object_type: object_type_for_action(action)
                .unwrap_or("Unknown")
                .to_string(),
            object_scope: crate::capability::ObjectScope::Any,
            subject_scope: subject_scope.clone(),
            tenant_scope: tenant.clone(),
            mutation_class: MutationClass::Write,
            constraints: Default::default(),
            expiry: None,
        })
        .collect();
    crate::capability::Role {
        id: RoleId::new(format!("{}/{}", tenant.as_str(), def.name)),
        tenant: tenant.clone(),
        revision: Revision::initial(),
        name: def.name.clone(),
        capabilities,
    }
}

/// The id of the entity a command primarily acts on (for object
/// scope checks).
fn command_object_id(cmd: &Command) -> String {
    match cmd {
        Command::CreateTenant { tenant, .. } => tenant.to_string(),
        Command::ArchiveTenant { tenant, .. } => tenant.to_string(),
        Command::UnarchiveTenant { tenant, .. } => tenant.to_string(),
        Command::CreatePerson { person, .. } => person.to_string(),
        Command::CreateOrganization { organization, .. } => organization.to_string(),
        Command::GrantMembership { membership, .. } => membership.to_string(),
        Command::AssignRole { membership, .. } => membership.to_string(),
        Command::CreateProject { project, .. } => project.to_string(),
        Command::CreateWorkOrder { work_order, .. } => work_order.to_string(),
        Command::AssignWorkOrder { work_order, .. } => work_order.to_string(),
        Command::AcceptAssignment { assignment, .. } => assignment.to_string(),
        Command::DeclineAssignment { assignment, .. } => assignment.to_string(),
        Command::CompleteWorkOrder { work_order, .. } => work_order.to_string(),
        Command::VerifyWorkOrder { work_order, .. } => work_order.to_string(),
        Command::RejectAssignment { assignment, .. } => assignment.to_string(),
        Command::AddDependency { dependency, .. } => dependency.to_string(),
        Command::RemoveDependency { dependency, .. } => dependency.to_string(),
        Command::CreateMilestone { milestone, .. } => milestone.to_string(),
        Command::AchieveMilestone { milestone, .. } => milestone.to_string(),
        Command::CreatePlace { place, .. } => place.to_string(),
        Command::CreateEvent { event, .. } => event.to_string(),
        Command::DefineSchedule { schedule, .. } => schedule.to_string(),
        Command::ReserveOccurrence { occurrence, .. } => occurrence.to_string(),
        Command::CancelReservation { reservation, .. } => reservation.to_string(),
        Command::RegisterResource { resource, .. } => resource.to_string(),
        Command::PostNeed { need, .. } => need.to_string(),
        Command::PostOffer { offer, .. } => offer.to_string(),
        Command::AcceptOffer { offer, .. } => offer.to_string(),
        Command::FulfilCommitment { commitment, .. } => commitment.to_string(),
        Command::CancelCommitment { commitment, .. } => commitment.to_string(),
        Command::RecordObservation { observation, .. } => observation.to_string(),
        Command::DefineForm { form, .. } => form.to_string(),
        Command::SubmitForm { submission, .. } => submission.to_string(),
        Command::ReviewSubmission { submission, .. } => submission.to_string(),
        Command::AttachFile { file, .. } => file.to_string(),
        Command::GrantFileAccess { file, .. } => file.to_string(),
        Command::RevokeFileAccess { grant, .. } => grant.to_string(),
        Command::SendMessage { message, .. } => message.to_string(),
        Command::SetNotificationPreference { preference, .. } => preference.to_string(),
        Command::QueueNotification { entry, .. } => entry.to_string(),
        Command::MarkDelivered { entry, .. } => entry.to_string(),
        Command::MarkFailed { entry, .. } => entry.to_string(),
        Command::CreateDocument { document, .. } => document.to_string(),
        Command::ReviseDocument { document, .. } => document.to_string(),
        Command::PublishDocument { document, .. } => document.to_string(),
        Command::WithdrawDocument { document, .. } => document.to_string(),
        Command::QueueForSync { entity_id, .. } => entity_id.clone(),
        Command::WithdrawFromSync { entity_id, .. } => entity_id.clone(),
        Command::ResolveConflict { conflict, .. } => conflict.to_string(),
        Command::DeclareRelationship { relationship, .. } => relationship.to_string(),
        Command::RevokeRelationship { relationship, .. } => relationship.to_string(),
    }
}

/// Reachability along blocks-edges: does `from` reach `target`
/// by following "X blocks Y" edges? Used to refuse cycles when
/// adding a dependency: the graph stays acyclic by construction,
/// so this walk always terminates.
fn dependency_reaches(
    edges: &[Dependency],
    from: &crate::id::WorkOrderId,
    target: &crate::id::WorkOrderId,
) -> bool {
    let mut seen: BTreeSet<&crate::id::WorkOrderId> = BTreeSet::new();
    let mut frontier: Vec<&crate::id::WorkOrderId> = vec![from];
    while let Some(node) = frontier.pop() {
        if node == target {
            return true;
        }
        if !seen.insert(node) {
            continue;
        }
        for edge in edges.iter().filter(|d| &d.blocker == node) {
            frontier.push(&edge.blocked);
        }
    }
    false
}

/// The subject a command carries on its face, when it has one
/// (no state load needed). Subject-bearing commands whose subject
/// lives in state (accept / complete / assign-role) are checked
/// again in the kernel-authorization stage.
fn command_carried_subject(cmd: &Command) -> Option<&PersonId> {
    match cmd {
        Command::GrantMembership { person, .. } => Some(person),
        Command::ReserveOccurrence { person, .. } => Some(person),
        Command::PostNeed { person, .. } => Some(person),
        Command::PostOffer { person, .. } => Some(person),
        Command::RecordObservation { person, .. } => Some(person),
        Command::SubmitForm { person, .. } => Some(person),
        Command::AttachFile { owner, .. } => Some(owner),
        Command::SendMessage { sender, .. } => Some(sender),
        Command::SetNotificationPreference { person, .. } => Some(person),
        Command::QueueNotification { recipient, .. } => Some(recipient),
        Command::CreateDocument { author, .. } => Some(author),
        // MarkDelivered / MarkFailed carry no subject on their
        // face: their subject (the entry's recipient) lives in
        // state and is checked in the kernel-authorization
        // stage.
        // ReviewSubmission and GrantFileAccess/RevokeFileAccess
        // carry no subject on their face: their subjects (the
        // submitter, the file's owner) live in state and are
        // checked in the kernel-authorization stage.
        // ReviseDocument / PublishDocument / WithdrawDocument
        // carry no subject on their face: their subject (the
        // document's author) lives in state and is checked in
        // the kernel-authorization stage.
        _ => None,
    }
}

/// Full capability check with the state-loaded subject, for the
/// kernel-authorization stage.
fn subject_permitted(
    candidates: &[&Capability],
    cmd: &Command,
    tenant: &TenantId,
    principal: &AuthenticatedPrincipal,
    subject: Option<&PersonId>,
    now: i64,
) -> bool {
    let required = cmd.required_capability();
    let req = CapabilityRequest {
        action: required.action,
        object_type: required.object_type,
        object_id: Some(&command_object_id(cmd)),
        subject,
        tenant,
        principal: &principal.person_id,
        now,
    };
    candidates.iter().any(|c| c.permits(&req))
}
