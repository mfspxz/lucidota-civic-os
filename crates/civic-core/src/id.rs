//! Identifiers and revisions.
//!
//! Ids are caller-supplied opaque strings. The core never invents an
//! id (determinism: the same command stream reproduces the same
//! store), and ids are never Python `hash()` — see workspace
//! AGENTS.md. Receipt ids are sha256 over canonical JSON and live
//! in `receipt.rs`.

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Self {
                Self(s.into())
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(TenantId);
id_type!(PersonId);
id_type!(OrganizationId);
id_type!(MembershipId);
id_type!(ProjectId);
id_type!(WorkOrderId);
id_type!(AssignmentId);
id_type!(RoleId);
id_type!(DependencyId);
id_type!(MilestoneId);
id_type!(PlaceId);
id_type!(EventId);
id_type!(ScheduleId);
id_type!(OccurrenceId);
id_type!(ReservationId);
id_type!(ResourceId);
id_type!(ResourceNeedId);
id_type!(ResourceOfferId);
id_type!(ResourceCommitmentId);
id_type!(InventoryObservationId);
id_type!(FormDefinitionId);
id_type!(FormRevisionId);
id_type!(SubmissionId);
id_type!(FileReferenceId);
id_type!(FileGrantId);
id_type!(MessageId);
id_type!(NotificationPreferenceId);
id_type!(OutboxEntryId);
id_type!(ContentDocumentId);
id_type!(ContentRevisionId);
id_type!(RelationshipId);

/// Revision of a tenant-scoped entity. Starts at 1 on creation and
/// increments by exactly 1 per committed mutation. Every mutation
/// carries an expected revision; a stale writer gets a typed
/// conflict, never a silent overwrite (ST-06, mission §23).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Revision(pub u64);

impl Revision {
    pub fn initial() -> Self {
        Self(1)
    }
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}
