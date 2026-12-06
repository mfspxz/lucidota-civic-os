//! Cross-tenant relationships (mission §28, follow-up 6).
//!
//! §28's rule stands: hosted tenants are isolated, and Tenant A
//! can never enumerate, read, modify, search, attach, message or
//! authorize Tenant B's protected entities *without an explicitly
//! modeled cross-tenant relationship/capability*. This module is
//! that explicit model — the named exception, kept as small as
//! the exception allows.
//!
//! ## The design
//!
//! A relationship is not a record one tenant writes about
//! another. It is a *pair of matching declarations*, one per
//! tenant, each executed through that tenant's own pipeline
//! under that tenant's own `relationship.declare` capability and
//! receipted on that tenant's own chain:
//!
//! - A declaration is a tenant-scoped entity owned by the
//!   declaring tenant. It names the peer tenant, the scope the
//!   declarer offers, and optionally one of the declarer's own
//!   persons as the relationship contact. Nothing in a
//!   declaration is a fact about the peer: it is a standing,
//!   receipted statement of what the *declarer* will honour.
//! - The relationship *status* is never stored. It is derived,
//!   at every read, from both sides' live (non-revoked)
//!   declarations ([`derive_view`]). There is no cached
//!   "established" flag for a revocation to miss: revoking your
//!   own declaration — a unilateral act, effective the moment
//!   its receipt lands — makes the pair one-sided again by
//!   construction.
//! - A matched pair confers **no capability**. No `Capability`
//!   is minted, widened, or implied by a declaration, on either
//!   side. What a matched pair enables is exactly one surface:
//!   the kernel's `peer_address` read question, which answers
//!   *addressing* information — the peer's display name, and
//!   (only when both sides declared the `directory` scope) the
//!   contact person the peer itself named in its own
//!   declaration. Commands between tenants do not exist: any
//!   act in a tenant still arrives as a command in that tenant,
//!   under a principal of that tenant, through the one
//!   pipeline. Addressability is the whole grant.
//! - The matched scope is the componentwise intersection of
//!   the two declarations' scopes. Each side controls exactly
//!   its own half of the disclosure: a tenant that declares
//!   `directory: false` has its contact person withheld even
//!   when the peer declared `directory: true`, and a tenant
//!   that never declares discloses nothing at all — the
//!   addressing question denies an unrelated peer and a
//!   nonexistent peer with the same typed `NotFound`, so the
//!   surface is not a tenant-existence oracle (§28's
//!   anti-enumeration rule).
//!
//! One live declaration per (tenant, peer) pair: re-declaring
//! over a live declaration is `AlreadyExists`. Changing scope
//! is revoke + declare — two receipted acts, never an edit.

use crate::id::{PersonId, RelationshipId, Revision, TenantId};
use serde::{Deserialize, Serialize};

/// What one side of a relationship offers to disclose. Values
/// are evaluated by intersection at read time, never encoded
/// into the other tenant's records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipScope {
    /// The declaring tenant may be *addressed*: its display
    /// name is resolvable by the peer through the kernel's
    /// addressing question.
    pub addressing: bool,
    /// The contact person named in the declaration (if any) may
    /// be disclosed to the peer through the addressing
    /// question.
    pub directory: bool,
}

impl RelationshipScope {
    pub fn none() -> Self {
        Self {
            addressing: false,
            directory: false,
        }
    }

    /// The scope a matched pair actually enables: what *both*
    /// sides offered. Either side can narrow the pair's surface
    /// unilaterally by declaring (or re-declaring) less.
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            addressing: self.addressing && other.addressing,
            directory: self.directory && other.directory,
        }
    }
}

/// Lifecycle of one declaration. Revocation is a state of the
/// declarer's own record, not a deletion and not an act on the
/// peer's record: the revoked declaration stays on the
/// declarer's chain as history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeclarationState {
    Declared,
    Revoked,
}

/// One tenant's declaration toward one peer. Tenant-scoped like
/// every other entity: the `tenant` field is the *declarer*,
/// and the record lives under the declarer's boundary alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipDeclaration {
    pub id: RelationshipId,
    /// The declaring tenant (owner of this record).
    pub tenant: TenantId,
    pub revision: Revision,
    /// The tenant this declaration is addressed to.
    pub peer: TenantId,
    /// What the declarer offers to disclose.
    pub scope: RelationshipScope,
    /// One of the *declarer's own* persons, named as the
    /// relationship contact. The kernel verifies the person
    /// exists in the declaring tenant at declaration time. The
    /// id is disclosed to the peer only under a matched
    /// `directory` scope.
    pub contact: Option<PersonId>,
    pub state: DeclarationState,
    /// The principal who declared, recorded at declaration
    /// time (the receipt carries the same fact on the chain).
    pub declared_by: PersonId,
}

/// Whether a pair of tenants stands in a relationship, as
/// derived from their live declarations. Never stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationshipStatus {
    /// Neither side holds a live declaration toward the other.
    None,
    /// Exactly one side holds a live declaration. A one-sided
    /// declaration establishes nothing and discloses nothing:
    /// it is a statement in the declarer's own records only.
    Declared { by: TenantId },
    /// Both sides hold live declarations toward each other.
    Established,
}

/// The derived view of a pair: status plus the scope the pair
/// actually enables (all-false unless `Established`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipView {
    pub status: RelationshipStatus,
    pub scope: RelationshipScope,
}

/// The live (non-revoked) declaration in `declarations` (one
/// tenant's records) addressed to `peer`, if one stands. At
/// most one can exist per pair — the kernel refuses a second
/// live declaration at declare time — so the first found is
/// the only candidate.
pub fn live_declaration<'a>(
    declarations: &'a [RelationshipDeclaration],
    peer: &TenantId,
) -> Option<&'a RelationshipDeclaration> {
    declarations
        .iter()
        .find(|d| d.peer == *peer && d.state == DeclarationState::Declared)
}

/// Derive the pair view from the two sides' live declarations
/// toward each other (`own` = the asking tenant's declaration
/// toward the peer, `theirs` = the peer's declaration toward
/// the asking tenant). Pure: the same records always derive
/// the same view, on any node, which is what makes revocation
/// effective immediately — there is no second copy of the
/// answer to go stale.
pub fn derive_view(
    own: Option<&RelationshipDeclaration>,
    theirs: Option<&RelationshipDeclaration>,
) -> RelationshipView {
    match (own, theirs) {
        (Some(o), Some(t)) => RelationshipView {
            status: RelationshipStatus::Established,
            scope: o.scope.intersect(&t.scope),
        },
        (Some(o), None) => RelationshipView {
            status: RelationshipStatus::Declared {
                by: o.tenant.clone(),
            },
            scope: RelationshipScope::none(),
        },
        (None, Some(t)) => RelationshipView {
            status: RelationshipStatus::Declared {
                by: t.tenant.clone(),
            },
            scope: RelationshipScope::none(),
        },
        (None, None) => RelationshipView {
            status: RelationshipStatus::None,
            scope: RelationshipScope::none(),
        },
    }
}

/// The contact a peer chose to publish, as disclosed by the
/// addressing question: exactly the person id the peer named
/// in its own declaration, plus that person's display name as
/// read from the peer's own records at answer time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerContact {
    pub person: PersonId,
    pub display_name: String,
}

/// The addressing question's answer: everything a matched
/// relationship discloses, and nothing else. There is no field
/// for the peer's entities, members, or content — the surface
/// has no shape that could carry them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerAddress {
    pub peer: TenantId,
    /// The peer tenant's display name (its own configuration's
    /// presentation name for itself).
    pub display_name: String,
    /// The peer's declared contact, present only when the
    /// matched scope carries `directory` *and* the peer named
    /// a contact in its declaration.
    pub contact: Option<PeerContact>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(
        tenant: &str,
        peer: &str,
        addressing: bool,
        directory: bool,
    ) -> RelationshipDeclaration {
        RelationshipDeclaration {
            id: RelationshipId::new(format!("{tenant}-rel")),
            tenant: TenantId::new(tenant),
            revision: Revision::initial(),
            peer: TenantId::new(peer),
            scope: RelationshipScope {
                addressing,
                directory,
            },
            contact: None,
            state: DeclarationState::Declared,
            declared_by: PersonId::new("founder"),
        }
    }

    #[test]
    fn matched_scope_is_the_intersection() {
        let a = decl("a", "b", true, false);
        let b = decl("b", "a", true, true);
        let view = derive_view(Some(&a), Some(&b));
        assert_eq!(view.status, RelationshipStatus::Established);
        assert_eq!(
            view.scope,
            RelationshipScope {
                addressing: true,
                directory: false
            }
        );
    }

    #[test]
    fn one_sided_declaration_enables_no_scope() {
        let a = decl("a", "b", true, true);
        let view = derive_view(Some(&a), None);
        assert_eq!(
            view.status,
            RelationshipStatus::Declared {
                by: TenantId::new("a")
            }
        );
        assert_eq!(view.scope, RelationshipScope::none());
    }

    #[test]
    fn revoked_declaration_is_not_live() {
        let mut a = decl("a", "b", true, true);
        a.state = DeclarationState::Revoked;
        let decls = vec![a];
        assert!(live_declaration(&decls, &TenantId::new("b")).is_none());
    }
}
