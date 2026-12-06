//! Usage budgets for automation / assistant principals
//! (mission §8, ST-08).
//!
//! The source's AI helper kept its turn caps in a table whose
//! absence it treated as "no usage yet": a missing
//! `assistant_usage` table made the helper "warn once and run
//! uncapped" (autopsy F-08) — infrastructure failure converted
//! into authorization to spend.
//!
//! The civic form has three parts, and the invariant lives in
//! how they compose:
//!
//! * A [`UsageBudget`] is a *deployment-provisioned* record —
//!   like bootstrap grants and peer declarations, it enters the
//!   store only from deployment code holding the kernel at
//!   provision time, never from tenant configuration and never
//!   from a command. A principal with no budget record is not
//!   budget-subject; a principal with one is capped.
//! * The kernel checks the budget inside the ONE pipeline,
//!   after capability and policy have passed and before any
//!   state-stage work: it reads the budget and the current
//!   window's [`UsageRecord`], and *claims* one unit by
//!   committing the incremented counter — the Phase 3 claim
//!   shape (check-and-claim in one step against an expected
//!   revision), so the count a command is judged against is
//!   the count inside its own transaction, never a stale read.
//! * Any failure reading or writing the accounting records is
//!   `Unknown`, and Unknown does not mutate. There is no code
//!   path on which an unreadable ledger reads as zero usage:
//!   absence of a *record* (no budget provisioned) is a
//!   different fact from failure to *read*, and only the
//!   first is uncapped — deliberately, visibly, by provision.
//!
//! What a unit buys: one command that passed authorization
//! (stages 1–5). A command later denied on state (not found,
//! invalid state, conflict) has still consumed its unit —
//! the assistant took a turn at the kernel, which is what
//! the source's caps counted. Denied-at-authorization
//! commands (missing capability, policy) consume nothing:
//! they never reach the claim.

use crate::id::{PersonId, Revision, TenantId};
use serde::{Deserialize, Serialize};

/// A cap on how many authorized commands one principal may
/// run in one window, in one tenant. Provisioned by the
/// deployment; `limit == 0` or `period_seconds == 0` is
/// invalid and refused at provision time (a zero-period
/// window would silently never cap — the F-08 shape wearing
/// a configuration costume).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBudget {
    pub tenant: TenantId,
    pub principal: PersonId,
    pub revision: Revision,
    /// Maximum authorized commands per window.
    pub limit: u64,
    /// Window length in seconds (86400 = the source's daily
    /// cap; 2592000 ≈ its monthly cap).
    pub period_seconds: i64,
}

/// The accounting record: how many units one principal has
/// claimed in the window starting at `window_start` (unix
/// seconds, kernel-supplied `now` at the window's first
/// claim). One record per (tenant, principal); a claim whose
/// `now` falls outside the recorded window opens a new
/// window instead of accumulating forever.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub tenant: TenantId,
    pub principal: PersonId,
    pub revision: Revision,
    pub window_start: i64,
    pub used: u64,
}
