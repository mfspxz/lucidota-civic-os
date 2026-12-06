//! Message, NotificationPreference, OutboxEntry (mission §13,
//! Phase 6).
//!
//! The source's communication machinery, with the domain
//! removed (autopsy rows 29, 30, 35, 36, 40, 41): direct and
//! group conversations in three tables, bell notifications
//! split into two more by audience, reminder and nudge emails
//! run by cron — and, underneath all of it, a preference read
//! whose failure was modelled as consent: "an errored select
//! fails open to all-defaults-ON", recorded verbatim twice
//! (F-05).
//!
//! Here the three things are separate revisioned entities:
//!
//! - A [`Message`] is content addressed from one person to
//!   named recipients. Its privacy is a kernel question
//!   (`Kernel::message_content`): sender, recipients, or a
//!   holder of the tenant's moderation capability — everyone
//!   else gets a typed denial, never an empty result.
//! - A [`NotificationPreference`] is an explicit entity: one
//!   person's recorded opt-in or opt-out for one channel and
//!   one category. There is no defaults table for a missing
//!   row to fall back into — absence is itself the input to
//!   the suppression decision, and the decision reads absence
//!   restrictively (see [`delivery_decision`]).
//! - An [`OutboxEntry`] is a delivery *intent* with a typed
//!   state machine. Queueing a notification and delivering it
//!   are different acts by different principals: the core owns
//!   the state machine and the suppression decision; a worker
//!   (deployment machinery) performs the send and reports the
//!   outcome back through commands, receipted like everything
//!   else. Nothing here is fire-and-forget, and nothing leaves
//!   before the kernel has answered the consent question —
//!   §23's "never send external side effects before owning an
//!   idempotent claim", with the outbox entry as the claim.

use crate::id::{MessageId, NotificationPreferenceId, OutboxEntryId, PersonId, Revision, TenantId};
use serde::{Deserialize, Serialize};

/// A message from one person to named recipients (autopsy
/// rows 35, 40; row 36's system/welcome note is this same
/// shape with an automation principal as sender — automations
/// are principals, §8, so "the system wrote this" needs no
/// special sender value).
///
/// The content is private to its participants: readable
/// through the kernel only by the sender, a recipient, or a
/// principal holding the tenant's `message.moderate`
/// capability. A capability-less read is a typed denial,
/// never an empty result — "you may not see this" and "there
/// is nothing to see" stay different facts (the Phase 5 rule).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub sender: PersonId,
    pub recipients: Vec<PersonId>,
    /// Tenant/client vocabulary, carried, never interpreted.
    /// May be empty (a chat-shaped message has no subject).
    pub subject: String,
    pub body: String,
    /// Caller-supplied time of sending (the core never reads
    /// a clock).
    pub sent_at: i64,
}

/// How a notification could reach a person. The channel is a
/// value, not a configuration string parsed at send time: a
/// queue command names exactly one, and a preference speaks
/// about exactly one. (The device-token endpoint behind
/// `Push` is an IdentityBinding concern — autopsy row 42 —
/// registered by deployment machinery, not by this kernel.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NotificationChannel {
    Email,
    Push,
    InApp,
}

/// Whether a notification category is essential or optional
/// communication. The class is a property of the *category as
/// the queueing command names it*, and it decides what
/// preference absence means (see [`delivery_decision`]):
/// optional communication requires a positively read opt-in
/// (§23 — fail closed for optional communication); essential
/// communication (the kind a member cannot be left uninformed
/// of by a missing row) sends without one. A recorded opt-out
/// is honoured for both classes: consent on record outranks
/// a default in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationClass {
    Essential,
    Optional,
}

/// One person's recorded consent for one channel and one
/// category (autopsy row 41: "per-person channel opt-outs;
/// person-level, deliberately not tenant-scoped" — here the
/// entity is tenant-*fenced* like every entity, §3, while
/// remaining a fact about the person, not about a role).
///
/// This entity is the ONLY representation of consent. There
/// is no defaults table, no tenant-level fallback row, and no
/// "if the read fails, assume yes": the suppression decision
/// takes the preference's *absence* as an input and answers
/// restrictively, and takes a read *failure* as an input and
/// answers suppressed-with-the-Unknown-recorded (F-05 /
/// ST-05). At most one preference exists per (person,
/// channel, category) in a tenant — the kernel enforces it —
/// so the decision never has to arbitrate between rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPreference {
    pub id: NotificationPreferenceId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub person: PersonId,
    pub channel: NotificationChannel,
    /// The category name ("event_reminders",
    /// "attunement_nudges" — tenant vocabulary, carried as
    /// data; the engine never interprets it, §4).
    pub category: String,
    /// The recorded consent: `true` = opt-in, `false` =
    /// opt-out. Both are positive records; neither is a
    /// default.
    pub opted_in: bool,
    /// Caller-supplied time of the last setting.
    pub updated_at: i64,
}

/// Why a queued notification will not be delivered. The
/// reason is data on the outbox entry — inspectable,
/// receipted at queue time, and stable: a later preference
/// change does not rewrite why this entry was suppressed (a
/// new queue command asks the question again and gets the
/// then-current answer).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuppressionReason {
    /// A preference entity records an opt-out for this
    /// channel and category.
    OptedOut,
    /// No preference entity exists, and the category is
    /// optional: the restrictive reading of absence. Optional
    /// communication requires a positively read opt-in; a
    /// missing row is not one (F-05).
    NoOptInRecorded,
    /// The preference record could not be read, or read back
    /// incoherent: the verdict was Unknown, and Unknown does
    /// not send (§7, §23). The detail is recorded here —
    /// the failure is evidence on the entry, not a silent
    /// fallback to defaults in either direction.
    PreferenceUnknown(String),
}

/// The suppression decision: may this notification be
/// delivered? `Send` is the only variant a delivery worker
/// may act on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuppressionDecision {
    Send,
    Suppress(SuppressionReason),
}

/// The fail-closed consent question, as a pure function of
/// the preference record (mission §23; F-05 / ST-05).
///
/// - A record that names a different person, channel,
///   category, or tenant than the question asked is
///   *incoherent* — the store returned something that is not
///   this person's preference — and incoherence is Unknown:
///   suppressed, with the fact recorded. A corrupt row can
///   no more manufacture consent than a missing one can.
/// - A coherent record answers as recorded: opt-in sends,
///   opt-out suppresses, for essential and optional alike —
///   a member's recorded "no" is not overridden by the
///   category's importance.
/// - No record: optional communication is suppressed
///   (`NoOptInRecorded`); essential communication sends —
///   essential is precisely the class whose delivery may
///   not hinge on a row existing.
///
/// What this function never does is consult a default. The
/// source's failure was a fourth input — "the read failed,
/// use defaults-ON" — and it is unrepresentable here: the
/// kernel maps a failed read to
/// `Suppress(PreferenceUnknown(..))` before this function is
/// ever called, so every path through the question ends at
/// Send only on positive evidence.
pub fn delivery_decision(
    tenant: &TenantId,
    person: &PersonId,
    channel: NotificationChannel,
    category: &str,
    class: NotificationClass,
    preference: Option<&NotificationPreference>,
) -> SuppressionDecision {
    match preference {
        Some(p) => {
            if p.tenant != *tenant
                || p.person != *person
                || p.channel != channel
                || p.category != category
            {
                return SuppressionDecision::Suppress(SuppressionReason::PreferenceUnknown(
                    format!(
                        "preference {} is incoherent for person {person} channel {channel:?} \
                         category {category}",
                        p.id
                    ),
                ));
            }
            if p.opted_in {
                SuppressionDecision::Send
            } else {
                SuppressionDecision::Suppress(SuppressionReason::OptedOut)
            }
        }
        None => match class {
            NotificationClass::Essential => SuppressionDecision::Send,
            NotificationClass::Optional => {
                SuppressionDecision::Suppress(SuppressionReason::NoOptInRecorded)
            }
        },
    }
}

/// The delivery state of an outbox entry. A state machine,
/// not a flag: `Pending` is the only state a worker may act
/// on and the only state the report commands accept;
/// `Sent`, `Failed`, and `Suppressed` are terminal — a retry
/// is a new entry asking the consent question afresh, never
/// a resurrection of a decided one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutboxState {
    /// Queued and consented: awaiting a delivery worker.
    Pending,
    /// A worker reported delivery. Terminal.
    Sent,
    /// A worker reported failure, with the reason recorded.
    /// Terminal.
    Failed(String),
    /// The kernel's suppression decision refused delivery at
    /// queue time, with the reason recorded. Terminal: the
    /// entry exists so the refusal is inspectable, and no
    /// worker will ever see it as work.
    Suppressed(SuppressionReason),
}

/// A queued delivery intent (autopsy rows 29, 30: the
/// source's cron senders, made into data). The entry is the
/// idempotent claim §23 requires before any external side
/// effect: a worker delivers *an entry*, by id, and reports
/// the outcome against its revision — two workers racing one
/// entry produce one delivery report and one typed conflict,
/// never two sends.
///
/// The content travels on the entry because the worker is
/// deployment machinery outside the kernel: it receives the
/// entry, not store access. Who may read an entry's content
/// back is therefore a store-surface question for clients,
/// not a kernel read question — the privacy-bearing read of
/// this phase is the message, and it has one (Phase 5's
/// rule: privacy rules get kernel questions; delivery
/// plumbing gets state machines).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxEntry {
    pub id: OutboxEntryId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub recipient: PersonId,
    pub channel: NotificationChannel,
    /// The category name, as queued (tenant vocabulary).
    pub category: String,
    pub class: NotificationClass,
    pub subject: String,
    pub body: String,
    /// The message this notification is about, when it is
    /// about one (a reminder about an event has none; a "new
    /// message" notice has one).
    pub related_message: Option<MessageId>,
    pub state: OutboxState,
    /// Who queued it — a person, or an automation principal
    /// (§8: automations are principals; the reminder cron of
    /// the source is this field plus a schedule, not a magic
    /// authority).
    pub queued_by: PersonId,
    /// Caller-supplied time of queueing.
    pub queued_at: i64,
}
