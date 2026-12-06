//! Phase 6: Messaging / Notification preferences / Outbox.
//!
//! The centre of the phase is F-05 (ST-05): the source's
//! `getNotificationPreferences` "fails open to all-defaults-ON"
//! — recorded verbatim for both the attunement-nudge emails
//! (migration 056) and the event-reminder emails (migration
//! 066). A member whose preference row errored was emailed as
//! if they had opted in to everything.
//!
//! Here consent has exactly one representation — a
//! NotificationPreference entity — and the suppression
//! decision is a kernel question with a defined answer for
//! every input: a positively read opt-in sends; an opt-out
//! suppresses; absence suppresses optional communication;
//! a failed or incoherent read suppresses with the Unknown
//! recorded on the outbox entry. `preference_lookup_failure_never_sends`
//! is ST-05's named test. Around it: message privacy as a
//! typed kernel read question (the Phase 5 pattern), the
//! outbox state machine, and preference-setting discipline.

mod common;

use civic_core::store::{NotificationPreferenceStore, OutboxStore};
use civic_core::{
    verify_chain, AuthenticatedPrincipal, Command, DenyReason, ExecutionOutcome, Kernel,
    MembershipId, MessageId, NotificationChannel, NotificationClass, NotificationPreferenceId,
    OrganizationId, OutboxEntryId, OutboxState, PersonId, ReadOutcome, ReceiptEvent, Repository,
    Revision, RoleDefinition, SuppressionReason, TenantConfiguration, TenantId,
};
use civic_store::{AppendLogStore, MemoryStore};
use common::{
    config_for, cute_city, exec_ok, neutral, operator_grant, principal, request, TenantSpec,
    FOUNDER, NOW, OPERATOR,
};

const MODERATOR: &str = "Moderator";
const NOTIFIER: &str = "Notifier";
const BOB: &str = "bob";
const CAROL: &str = "carol";
const DAVE: &str = "dave";
const MIA: &str = "mia";
const BOT: &str = "reminder-bot";
const REMINDERS: &str = "event_reminders";
const NUDGES: &str = "attunement_nudges";

/// The shared fixture config, extended for Phase 6: the admin
/// role gains the messaging actions; the fixture's worker
/// role (self-only) gains them too — send own messages, set
/// own preferences, queue and report own notifications; a
/// Moderator role (the read-side `message.moderate`
/// authority), and a Notifier role (any-subject queue +
/// delivery reports — the shape of the source's reminder
/// cron, as a principal with declared capabilities, §8) are
/// added. (The worker role is extended rather than a "Member"
/// role added: the neutral fixture's worker role is already
/// named Member, and a duplicate role name is refused at
/// tenant creation — Phase 5's fixture lesson, relearned.)
/// Configuration differs; the kernel does not.
fn messaging_config(spec: &TenantSpec) -> TenantConfiguration {
    let mut cfg = config_for(spec);
    for def in cfg.role_definitions.iter_mut() {
        if def.name == spec.admin_role {
            def.capability_actions.extend(
                [
                    "message.send",
                    "preference.set",
                    "notification.queue",
                    "notification.deliver",
                    "notification.fail",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
        if def.name == spec.worker_role {
            def.capability_actions.extend(
                [
                    "message.send",
                    "preference.set",
                    "notification.queue",
                    "notification.deliver",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    cfg.role_definitions.push(RoleDefinition {
        name: MODERATOR.to_string(),
        capability_actions: vec!["message.moderate".to_string()],
        any_subject: true,
    });
    cfg.role_definitions.push(RoleDefinition {
        name: NOTIFIER.to_string(),
        capability_actions: vec![
            "notification.queue".to_string(),
            "notification.deliver".to_string(),
            "notification.fail".to_string(),
        ],
        any_subject: true,
    });
    cfg
}

/// A booted tenant with founder + organization, on the
/// messaging configuration.
fn boot_messaging<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    exec_ok(
        kernel,
        t,
        Some(principal(OPERATOR, None)),
        Command::CreateTenant {
            tenant: tid.clone(),
            configuration: Box::new(messaging_config(spec)),
            founder: PersonId::new(FOUNDER),
        },
        "create tenant",
    );
    let alice = Some(principal(FOUNDER, Some(t)));
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::CreatePerson {
            tenant: tid.clone(),
            person: PersonId::new(FOUNDER),
            display_name: "Alice".to_string(),
        },
        "create founder",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::CreateOrganization {
            tenant: tid,
            organization: OrganizationId::new("org-1"),
            name: "Org One".to_string(),
        },
        "create organization",
    );
}

/// Add a person with a membership and one role.
fn add_member<S: Repository>(kernel: &mut Kernel<S>, spec: &TenantSpec, person: &str, role: &str) {
    let t = spec.tenant_id;
    let tid = TenantId::new(t);
    let alice = Some(principal(FOUNDER, Some(t)));
    let _ = kernel.execute(
        &request(
            t,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new(person),
                display_name: person.to_string(),
            },
        ),
        NOW,
    );
    exec_ok(
        kernel,
        t,
        alice.clone(),
        Command::GrantMembership {
            tenant: tid.clone(),
            membership: MembershipId::new(format!("m-{person}")),
            person: PersonId::new(person),
            organization: OrganizationId::new("org-1"),
        },
        "grant membership",
    );
    exec_ok(
        kernel,
        t,
        alice,
        Command::AssignRole {
            tenant: tid,
            membership: MembershipId::new(format!("m-{person}")),
            role: role.to_string(),
            expected_revision: Revision(1),
        },
        "assign role",
    );
}

/// A cast: bob, carol, dave as members; mia as moderator; the
/// reminder bot as notifier.
fn boot_cast<S: Repository>(spec: &TenantSpec, kernel: &mut Kernel<S>) {
    boot_messaging(spec, kernel);
    let member = spec.worker_role;
    add_member(kernel, spec, BOB, member);
    add_member(kernel, spec, CAROL, member);
    add_member(kernel, spec, DAVE, member);
    add_member(kernel, spec, MIA, MODERATOR);
    add_member(kernel, spec, BOT, NOTIFIER);
}

fn send<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    message: &str,
    sender: &str,
    recipients: &[&str],
    body: &str,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::SendMessage {
                tenant: TenantId::new(spec.tenant_id),
                message: MessageId::new(message),
                sender: PersonId::new(sender),
                recipients: recipients.iter().map(|r| PersonId::new(*r)).collect(),
                subject: String::new(),
                body: body.to_string(),
            },
        ),
        NOW,
    )
}

#[allow(clippy::too_many_arguments)]
fn set_pref<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    preference: &str,
    person: &str,
    channel: NotificationChannel,
    category: &str,
    opted_in: bool,
    expected_revision: Option<Revision>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::SetNotificationPreference {
                tenant: TenantId::new(spec.tenant_id),
                preference: NotificationPreferenceId::new(preference),
                person: PersonId::new(person),
                channel,
                category: category.to_string(),
                opted_in,
                expected_revision,
            },
        ),
        NOW,
    )
}

#[allow(clippy::too_many_arguments)]
fn queue<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    entry: &str,
    recipient: &str,
    channel: NotificationChannel,
    category: &str,
    class: NotificationClass,
    related_message: Option<&str>,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::QueueNotification {
                tenant: TenantId::new(spec.tenant_id),
                entry: OutboxEntryId::new(entry),
                recipient: PersonId::new(recipient),
                channel,
                category: category.to_string(),
                class,
                subject: "Reminder".to_string(),
                body: "Your event is tomorrow.".to_string(),
                related_message: related_message.map(MessageId::new),
            },
        ),
        NOW,
    )
}

fn entry_state<S: Repository>(kernel: &Kernel<S>, spec: &TenantSpec, entry: &str) -> OutboxState {
    kernel
        .store()
        .get_outbox_entry(&TenantId::new(spec.tenant_id), &OutboxEntryId::new(entry))
        .expect("store read")
        .unwrap_or_else(|| panic!("entry {entry} exists"))
        .state
}

fn mark_delivered<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    entry: &str,
    expected_revision: Revision,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::MarkDelivered {
                tenant: TenantId::new(spec.tenant_id),
                entry: OutboxEntryId::new(entry),
                expected_revision,
            },
        ),
        NOW,
    )
}

fn mark_failed<S: Repository>(
    kernel: &mut Kernel<S>,
    spec: &TenantSpec,
    who: &str,
    entry: &str,
    reason: &str,
    expected_revision: Revision,
) -> ExecutionOutcome {
    kernel.execute(
        &request(
            spec.tenant_id,
            Some(principal(who, Some(spec.tenant_id))),
            Command::MarkFailed {
                tenant: TenantId::new(spec.tenant_id),
                entry: OutboxEntryId::new(entry),
                reason: reason.to_string(),
                expected_revision,
            },
        ),
        NOW,
    )
}

#[test]
fn messaging_workflow_end_to_end() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);

    // A message: bob writes to carol.
    let out = send(
        &mut kernel,
        &spec,
        BOB,
        "msg-1",
        BOB,
        &[CAROL],
        "See you at the gate.",
    );
    assert!(out.is_executed(), "send: {out:?}");

    // Bob opts in to event reminders on email.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-reminders",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        true,
        None,
    );
    assert!(out.is_executed(), "set pref: {out:?}");

    // The reminder automation queues tomorrow's reminder,
    // linked to the message. Consent is on record: Pending.
    let out = queue(
        &mut kernel,
        &spec,
        BOT,
        "entry-1",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        Some("msg-1"),
    );
    assert!(out.is_executed(), "queue: {out:?}");
    assert_eq!(entry_state(&kernel, &spec, "entry-1"), OutboxState::Pending);

    // The delivery worker reports success against revision 1.
    let out = mark_delivered(&mut kernel, &spec, BOT, "entry-1", Revision(1));
    assert!(out.is_executed(), "deliver: {out:?}");
    assert_eq!(entry_state(&kernel, &spec, "entry-1"), OutboxState::Sent);

    // A second entry fails delivery, with the reason recorded.
    let out = queue(
        &mut kernel,
        &spec,
        BOT,
        "entry-2",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    );
    assert!(out.is_executed(), "queue 2: {out:?}");
    let out = mark_failed(
        &mut kernel,
        &spec,
        BOT,
        "entry-2",
        "smtp 550 mailbox full",
        Revision(1),
    );
    assert!(out.is_executed(), "fail: {out:?}");
    assert_eq!(
        entry_state(&kernel, &spec, "entry-2"),
        OutboxState::Failed("smtp 550 mailbox full".to_string())
    );

    // The messaging receipts are on the chain, in order, and
    // the whole chain verifies.
    let receipts = kernel.receipts().expect("receipts");
    let events: Vec<ReceiptEvent> = receipts.iter().map(|r| r.event).collect();
    let pos = |e: ReceiptEvent| events.iter().position(|x| *x == e).unwrap();
    assert!(pos(ReceiptEvent::MessageSent) < pos(ReceiptEvent::NotificationPreferenceSet));
    assert!(pos(ReceiptEvent::NotificationPreferenceSet) < pos(ReceiptEvent::NotificationQueued));
    assert!(pos(ReceiptEvent::NotificationQueued) < pos(ReceiptEvent::NotificationDelivered));
    assert!(pos(ReceiptEvent::NotificationDelivered) < pos(ReceiptEvent::NotificationFailed));
    verify_chain(&receipts).expect("chain verifies");
}

/// ST-05's named test: inject a failing preference store; run
/// the reminder automation; zero notifications become
/// deliverable, and the Unknown is on the record.
///
/// In the source, this exact failure — the preference select
/// errors — resolved to all-defaults-ON and the mail went
/// out. Here the queue command itself executes (the intent
/// is recorded), the entry is born Suppressed carrying the
/// Unknown, the receipt says so, and the delivery report
/// against it is refused: there is no path from a failed
/// preference read to a send.
#[test]
fn preference_lookup_failure_never_sends() {
    let spec = cute_city();
    let store = MemoryStore::failing_preference_reads("preference store unavailable");
    let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
    boot_cast(&spec, &mut kernel);
    let t = TenantId::new(spec.tenant_id);

    // Bob cannot even record an opt-in while the preference
    // store is down: the set command answers Unknown and
    // mutates nothing — the failure is not papered over in
    // either direction.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-reminders",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        true,
        None,
    );
    assert!(
        matches!(out, ExecutionOutcome::Unknown(_)),
        "set pref under failure: {out:?}"
    );

    // The reminder automation runs its round anyway.
    let out = queue(
        &mut kernel,
        &spec,
        BOT,
        "entry-1",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    );
    assert!(out.is_executed(), "queue under failure: {out:?}");
    match entry_state(&kernel, &spec, "entry-1") {
        OutboxState::Suppressed(SuppressionReason::PreferenceUnknown(detail)) => {
            assert!(
                detail.contains("preference store unavailable"),
                "the Unknown is recorded on the entry: {detail}"
            );
        }
        other => panic!("expected Suppressed(PreferenceUnknown), got {other:?}"),
    }

    // Essential class forgives *absence*, never *failure*: a
    // failed read suppresses essential mail too.
    let out = queue(
        &mut kernel,
        &spec,
        BOT,
        "entry-2",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    );
    assert!(out.is_executed(), "queue essential under failure: {out:?}");
    assert!(matches!(
        entry_state(&kernel, &spec, "entry-2"),
        OutboxState::Suppressed(SuppressionReason::PreferenceUnknown(_))
    ));

    // Zero deliverable entries exist for bob, and the
    // suppressed entries refuse delivery reports.
    let entries = kernel
        .store()
        .outbox_entries_for_recipient(&t, &PersonId::new(BOB))
        .expect("entries");
    assert_eq!(entries.len(), 2);
    assert!(
        entries.iter().all(|e| e.state != OutboxState::Pending),
        "zero messages enter the deliverable outbox: {entries:?}"
    );
    let out = mark_delivered(&mut kernel, &spec, BOT, "entry-1", Revision(1));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "delivering a suppressed entry: {out:?}"
    );

    // The run's receipts record the Unknown verdicts.
    let receipts = kernel.receipts().expect("receipts");
    let queued: Vec<_> = receipts
        .iter()
        .filter(|r| r.event == ReceiptEvent::NotificationQueued)
        .collect();
    assert_eq!(queued.len(), 2);
    assert!(
        queued
            .iter()
            .all(|r| r.detail.contains("PreferenceUnknown")),
        "run receipts record the Unknown: {queued:?}"
    );
    verify_chain(&receipts).expect("chain verifies");
}

/// The full suppression matrix, plus the corrupt-record case:
/// a preference read that returns someone else's row is
/// Unknown, and Unknown does not send — even though the
/// corrupt row claims opt-in.
#[test]
fn suppression_decision_matrix() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);

    // No preference, optional category: suppressed — absence
    // is read restrictively, not as defaults-ON.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-nopref-opt",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-nopref-opt"),
        OutboxState::Suppressed(SuppressionReason::NoOptInRecorded)
    );

    // No preference, essential category: queued — essential
    // delivery does not hinge on a row existing.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-nopref-ess",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-nopref-ess"),
        OutboxState::Pending
    );

    // Explicit opt-out: suppressed, for optional AND
    // essential — a recorded "no" outranks both defaults.
    assert!(set_pref(
        &mut kernel,
        &spec,
        CAROL,
        "pref-carol-reminders",
        CAROL,
        NotificationChannel::Email,
        REMINDERS,
        false,
        None,
    )
    .is_executed());
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-optout-opt",
        CAROL,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-optout-opt"),
        OutboxState::Suppressed(SuppressionReason::OptedOut)
    );
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-optout-ess",
        CAROL,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-optout-ess"),
        OutboxState::Suppressed(SuppressionReason::OptedOut)
    );

    // Explicit opt-in: queued, both classes.
    assert!(set_pref(
        &mut kernel,
        &spec,
        DAVE,
        "pref-dave-reminders",
        DAVE,
        NotificationChannel::Email,
        REMINDERS,
        true,
        None,
    )
    .is_executed());
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-optin-opt",
        DAVE,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-optin-opt"),
        OutboxState::Pending
    );

    // Consent is per (channel, category): dave's email
    // opt-in says nothing about push, and nothing about
    // nudges. Both suppress as unrecorded.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-optin-push",
        DAVE,
        NotificationChannel::Push,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-optin-push"),
        OutboxState::Suppressed(SuppressionReason::NoOptInRecorded)
    );
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-optin-nudges",
        DAVE,
        NotificationChannel::Email,
        NUDGES,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-optin-nudges"),
        OutboxState::Suppressed(SuppressionReason::NoOptInRecorded)
    );

    // Corrupt record: the store returns a row naming someone
    // else, claiming opt-in. The kernel treats incoherence
    // as Unknown — suppressed, with the Unknown recorded.
    let corrupt_store = MemoryStore::corrupt_preference_reads();
    let mut corrupt_kernel =
        Kernel::bind(corrupt_store, vec![operator_grant(&spec)]).expect("bind corrupt");
    boot_cast(&spec, &mut corrupt_kernel);
    assert!(queue(
        &mut corrupt_kernel,
        &spec,
        BOT,
        "e-corrupt",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    match entry_state(&corrupt_kernel, &spec, "e-corrupt") {
        OutboxState::Suppressed(SuppressionReason::PreferenceUnknown(detail)) => {
            assert!(
                detail.contains("incoherent"),
                "incoherence recorded: {detail}"
            );
        }
        other => panic!("expected Suppressed(PreferenceUnknown), got {other:?}"),
    }
}

/// Message privacy: sender, recipients, and moderators read;
/// everyone else gets a typed denial — never an empty result.
#[test]
fn message_privacy_is_typed() {
    let cute = cute_city();
    let neutral_spec = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neutral_spec)],
    )
    .expect("bind");
    boot_cast(&cute, &mut kernel);
    boot_messaging(&neutral_spec, &mut kernel);
    let t = TenantId::new(cute.tenant_id);

    assert!(send(
        &mut kernel,
        &cute,
        BOB,
        "msg-1",
        BOB,
        &[CAROL],
        "Gate at six."
    )
    .is_executed());

    let read =
        |kernel: &Kernel<MemoryStore>, tenant: &TenantId, who: Option<AuthenticatedPrincipal>| {
            kernel.message_content(tenant, &MessageId::new("msg-1"), who.as_ref(), NOW)
        };

    // Sender and recipient read the content.
    match read(&kernel, &t, Some(principal(BOB, Some(cute.tenant_id)))) {
        ReadOutcome::Granted(m) => assert_eq!(m.body, "Gate at six."),
        other => panic!("sender read: {other:?}"),
    }
    assert!(matches!(
        read(&kernel, &t, Some(principal(CAROL, Some(cute.tenant_id)))),
        ReadOutcome::Granted(_)
    ));
    // A moderator (no part in the conversation) reads it too.
    assert!(matches!(
        read(&kernel, &t, Some(principal(MIA, Some(cute.tenant_id)))),
        ReadOutcome::Granted(_)
    ));
    // A fellow member with no moderation capability: typed
    // denial, naming the missing authority.
    match read(&kernel, &t, Some(principal(DAVE, Some(cute.tenant_id)))) {
        ReadOutcome::Denied(DenyReason::MissingCapability { action }) => {
            assert_eq!(action, "message.moderate")
        }
        other => panic!("member read: {other:?}"),
    }
    // Unauthenticated: denied, distinctly.
    assert!(matches!(
        read(&kernel, &t, None),
        ReadOutcome::Denied(DenyReason::Unauthenticated)
    ));
    // A message that does not exist: NotFound — a different
    // fact from the denial above, kept different.
    match kernel.message_content(
        &t,
        &MessageId::new("msg-ghost"),
        Some(&principal(BOB, Some(cute.tenant_id))),
        NOW,
    ) {
        ReadOutcome::Denied(DenyReason::NotFound { .. }) => {}
        other => panic!("ghost read: {other:?}"),
    }
    // The same id asked under the other tenant: a boundary
    // violation, not a not-found.
    match kernel.message_content(
        &TenantId::new(neutral_spec.tenant_id),
        &MessageId::new("msg-1"),
        Some(&principal(BOB, Some(neutral_spec.tenant_id))),
        NOW,
    ) {
        ReadOutcome::BoundaryViolation(bv) => {
            assert_eq!(bv.entity_tenant, TenantId::new(cute.tenant_id))
        }
        other => panic!("cross-tenant read: {other:?}"),
    }
}

/// The outbox is a state machine: only Pending accepts a
/// delivery report, terminal states refuse, stale reporters
/// conflict, and reporting authority is capability- and
/// subject-scoped.
#[test]
fn outbox_state_machine_discipline() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);

    // A suppressed entry (bob never opted in) refuses both
    // reports: it was never a worker's to deliver.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-suppressed",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    let out = mark_delivered(&mut kernel, &spec, BOT, "e-suppressed", Revision(1));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "deliver suppressed: {out:?}"
    );
    let out = mark_failed(&mut kernel, &spec, BOT, "e-suppressed", "boom", Revision(1));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "fail suppressed: {out:?}"
    );

    // Essential entries for carol and bob (no preference
    // needed) start Pending.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-carol",
        CAROL,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    )
    .is_executed());
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-bob",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    )
    .is_executed());

    // A stale reporter conflicts; the entry does not move.
    let out = mark_failed(&mut kernel, &spec, BOT, "e-carol", "boom", Revision(9));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Conflict(ref c) if c.expected == 9 && c.actual == 1
        ),
        "stale fail: {out:?}"
    );
    assert_eq!(entry_state(&kernel, &spec, "e-carol"), OutboxState::Pending);

    // A failure report without a reason is a schema denial.
    let out = mark_failed(&mut kernel, &spec, BOT, "e-carol", "", Revision(1));
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))),
        "reasonless fail: {out:?}"
    );

    // Subject scope: bob holds notification.deliver self-only
    // (the fixture's worker role). Reporting carol's entry is
    // beyond it; his own entry is within it.
    let out = mark_delivered(&mut kernel, &spec, BOB, "e-carol", Revision(1));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "bob delivers carol's: {out:?}"
    );
    let out = mark_delivered(&mut kernel, &spec, BOB, "e-bob", Revision(1));
    assert!(out.is_executed(), "bob delivers his own: {out:?}");
    assert_eq!(entry_state(&kernel, &spec, "e-bob"), OutboxState::Sent);

    // Sent is terminal: neither report applies again.
    let out = mark_delivered(&mut kernel, &spec, BOT, "e-bob", Revision(2));
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "deliver sent: {out:?}"
    );
    let out = mark_failed(
        &mut kernel,
        &spec,
        BOT,
        "e-bob",
        "late failure",
        Revision(2),
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::InvalidState { .. })
        ),
        "fail sent: {out:?}"
    );

    // The notifier finishes carol's entry properly.
    let out = mark_delivered(&mut kernel, &spec, BOT, "e-carol", Revision(1));
    assert!(out.is_executed(), "notifier delivers: {out:?}");
    assert_eq!(entry_state(&kernel, &spec, "e-carol"), OutboxState::Sent);
}

/// Preference setting: one record per triple, revisions
/// enforced, consent is personal (self-only holders set only
/// their own), and a changed record changes the decision.
#[test]
fn preference_set_discipline() {
    let spec = cute_city();
    let mut kernel = common::memory_kernel(&spec);
    boot_cast(&spec, &mut kernel);
    let t = TenantId::new(spec.tenant_id);

    // Bob opts out of nudges on push.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-nudges",
        BOB,
        NotificationChannel::Push,
        NUDGES,
        false,
        None,
    );
    assert!(out.is_executed(), "create pref: {out:?}");

    // A second record for the same triple, under a fresh id:
    // refused. Consent has one current value per triple.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-nudges-2",
        BOB,
        NotificationChannel::Push,
        NUDGES,
        true,
        None,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. })
        ),
        "duplicate triple: {out:?}"
    );

    // Bob changes his mind, against the revision he read.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-nudges",
        BOB,
        NotificationChannel::Push,
        NUDGES,
        true,
        Some(Revision(1)),
    );
    assert!(out.is_executed(), "revise pref: {out:?}");
    let stored = kernel
        .store()
        .preference_for(&t, &PersonId::new(BOB), NotificationChannel::Push, NUDGES)
        .expect("read pref")
        .expect("pref exists");
    assert!(stored.opted_in && stored.revision == Revision(2));

    // The decision follows the current record: the nudge now
    // queues Pending.
    assert!(queue(
        &mut kernel,
        &spec,
        BOT,
        "e-nudge-after-optin",
        BOB,
        NotificationChannel::Push,
        NUDGES,
        NotificationClass::Optional,
        None,
    )
    .is_executed());
    assert_eq!(
        entry_state(&kernel, &spec, "e-nudge-after-optin"),
        OutboxState::Pending
    );

    // A stale revision conflicts.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-nudges",
        BOB,
        NotificationChannel::Push,
        NUDGES,
        false,
        Some(Revision(1)),
    );
    assert!(
        matches!(out, ExecutionOutcome::Conflict(ref c) if c.expected == 1 && c.actual == 2),
        "stale revise: {out:?}"
    );

    // Restating a different triple under the record's id:
    // malformed, refused — the kernel does not guess which
    // half of the command to believe.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-bob-nudges",
        BOB,
        NotificationChannel::Email,
        NUDGES,
        false,
        Some(Revision(2)),
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))),
        "triple mismatch: {out:?}"
    );

    // Consent is personal: bob (self-only) cannot set carol's
    // preference; the admin (any-subject) can, and the
    // receipt names her as the actor.
    let out = set_pref(
        &mut kernel,
        &spec,
        BOB,
        "pref-carol-nudges",
        CAROL,
        NotificationChannel::Push,
        NUDGES,
        true,
        None,
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { .. })
        ),
        "bob sets carol's: {out:?}"
    );
    let out = set_pref(
        &mut kernel,
        &spec,
        FOUNDER,
        "pref-carol-nudges",
        CAROL,
        NotificationChannel::Push,
        NUDGES,
        true,
        None,
    );
    assert!(out.is_executed(), "admin sets carol's: {out:?}");

    // A preference for a person who does not exist: NotFound.
    let out = set_pref(
        &mut kernel,
        &spec,
        FOUNDER,
        "pref-ghost",
        "ghost",
        NotificationChannel::Push,
        NUDGES,
        true,
        None,
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::NotFound { .. })),
        "ghost pref: {out:?}"
    );
}

/// Boundary and capability across the messaging surface:
/// ghosts are NotFound, cross-tenant references are boundary
/// violations, the capability-less are denied by name.
#[test]
fn messaging_respects_boundary_and_capability() {
    let cute = cute_city();
    let neutral_spec = neutral();
    let mut kernel = Kernel::bind(
        MemoryStore::new(),
        vec![operator_grant(&cute), operator_grant(&neutral_spec)],
    )
    .expect("bind");
    boot_cast(&cute, &mut kernel);
    boot_messaging(&neutral_spec, &mut kernel);
    // A person in the neutral tenant only.
    {
        let t = neutral_spec.tenant_id;
        let tid = TenantId::new(t);
        exec_ok(
            &mut kernel,
            t,
            Some(principal(FOUNDER, Some(t))),
            Command::CreatePerson {
                tenant: tid,
                person: PersonId::new("nadia"),
                display_name: "Nadia".to_string(),
            },
            "create nadia",
        );
    }

    // Send to a ghost: NotFound.
    let out = send(
        &mut kernel,
        &cute,
        BOB,
        "msg-ghost",
        BOB,
        &["ghost"],
        "Hello?",
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::NotFound { .. })),
        "ghost recipient: {out:?}"
    );

    // Send to a person who exists — under the other tenant:
    // boundary violation, not not-found.
    let out = send(&mut kernel, &cute, BOB, "msg-x", BOB, &["nadia"], "Hello?");
    assert!(
        matches!(out, ExecutionOutcome::BoundaryViolation(_)),
        "cross-tenant recipient: {out:?}"
    );

    // Duplicate message id: AlreadyExists.
    assert!(send(&mut kernel, &cute, BOB, "msg-1", BOB, &[CAROL], "One.").is_executed());
    let out = send(&mut kernel, &cute, BOB, "msg-1", BOB, &[CAROL], "Two.");
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::AlreadyExists { .. })
        ),
        "duplicate message: {out:?}"
    );

    // Schema: duplicate recipient, no recipients, empty body.
    let out = send(
        &mut kernel,
        &cute,
        BOB,
        "msg-dup",
        BOB,
        &[CAROL, CAROL],
        "Hi.",
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))),
        "duplicate recipient: {out:?}"
    );
    let out = send(&mut kernel, &cute, BOB, "msg-none", BOB, &[], "Hi.");
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))),
        "no recipients: {out:?}"
    );
    let out = send(&mut kernel, &cute, BOB, "msg-empty", BOB, &[CAROL], "");
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::SchemaInvalid(_))),
        "empty body: {out:?}"
    );

    // A member with no role at all cannot send: the missing
    // authority is named.
    {
        let t = cute.tenant_id;
        let tid = TenantId::new(t);
        let alice = Some(principal(FOUNDER, Some(t)));
        exec_ok(
            &mut kernel,
            t,
            alice.clone(),
            Command::CreatePerson {
                tenant: tid.clone(),
                person: PersonId::new("erin"),
                display_name: "Erin".to_string(),
            },
            "create erin",
        );
        exec_ok(
            &mut kernel,
            t,
            alice,
            Command::GrantMembership {
                tenant: tid,
                membership: MembershipId::new("m-erin"),
                person: PersonId::new("erin"),
                organization: OrganizationId::new("org-1"),
            },
            "erin membership",
        );
    }
    let out = send(
        &mut kernel,
        &cute,
        "erin",
        "msg-erin",
        "erin",
        &[BOB],
        "Hi.",
    );
    assert!(
        matches!(
            out,
            ExecutionOutcome::Denied(DenyReason::MissingCapability { ref action })
            if action == "message.send"
        ),
        "role-less send: {out:?}"
    );

    // Queue against a ghost recipient: NotFound. Queue
    // naming a ghost related message: NotFound. Queue naming
    // a real message: fine.
    let out = queue(
        &mut kernel,
        &cute,
        BOT,
        "e-ghost",
        "ghost",
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        None,
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::NotFound { .. })),
        "ghost queue recipient: {out:?}"
    );
    let out = queue(
        &mut kernel,
        &cute,
        BOT,
        "e-ghostmsg",
        BOB,
        NotificationChannel::Email,
        REMINDERS,
        NotificationClass::Essential,
        Some("msg-ghost"),
    );
    assert!(
        matches!(out, ExecutionOutcome::Denied(DenyReason::NotFound { .. })),
        "ghost related message: {out:?}"
    );
}

/// The whole phase replays: messages, preferences, pending
/// and suppressed entries, and a delivery report survive an
/// append-log reopen with the store digest identical — a
/// suppression decided before the restart is still the
/// decision after it.
#[test]
fn messaging_survives_append_log_replay() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/p6-messaging-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let spec = cute_city();
    let (digest_before, receipts_before) = {
        let store = AppendLogStore::open(path.clone()).expect("open log");
        let mut kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("bind");
        boot_cast(&spec, &mut kernel);
        assert!(send(
            &mut kernel,
            &spec,
            BOB,
            "msg-1",
            BOB,
            &[CAROL],
            "Gate at six."
        )
        .is_executed());
        assert!(set_pref(
            &mut kernel,
            &spec,
            BOB,
            "pref-bob-reminders",
            BOB,
            NotificationChannel::Email,
            REMINDERS,
            true,
            None,
        )
        .is_executed());
        assert!(queue(
            &mut kernel,
            &spec,
            BOT,
            "entry-1",
            BOB,
            NotificationChannel::Email,
            REMINDERS,
            NotificationClass::Optional,
            Some("msg-1"),
        )
        .is_executed());
        assert!(queue(
            &mut kernel,
            &spec,
            BOT,
            "entry-2",
            CAROL,
            NotificationChannel::Email,
            REMINDERS,
            NotificationClass::Optional,
            None,
        )
        .is_executed());
        assert!(mark_delivered(&mut kernel, &spec, BOT, "entry-1", Revision(1)).is_executed());
        let digest = kernel.store().digest();
        let receipts = kernel.receipts().expect("receipts").len();
        (digest, receipts)
    };
    // The digest is compared on the reopened store BEFORE
    // rebinding: bootstrap grants are additive at bind
    // (Phase 3's recorded lesson), so a post-bind digest
    // would count the operator grant twice.
    let store = AppendLogStore::open(path.clone()).expect("reopen log");
    assert_eq!(store.digest(), digest_before);
    let kernel = Kernel::bind(store, vec![operator_grant(&spec)]).expect("rebind");
    assert_eq!(kernel.receipts().expect("receipts").len(), receipts_before);
    assert_eq!(entry_state(&kernel, &spec, "entry-1"), OutboxState::Sent);
    assert_eq!(
        entry_state(&kernel, &spec, "entry-2"),
        OutboxState::Suppressed(SuppressionReason::NoOptInRecorded)
    );
    // The replayed message still answers its privacy
    // question: carol reads, dave is denied.
    let t = TenantId::new(spec.tenant_id);
    assert!(matches!(
        kernel.message_content(
            &t,
            &MessageId::new("msg-1"),
            Some(&principal(CAROL, Some(spec.tenant_id))),
            NOW
        ),
        ReadOutcome::Granted(_)
    ));
    assert!(matches!(
        kernel.message_content(
            &t,
            &MessageId::new("msg-1"),
            Some(&principal(DAVE, Some(spec.tenant_id))),
            NOW
        ),
        ReadOutcome::Denied(DenyReason::MissingCapability { .. })
    ));
    verify_chain(&kernel.receipts().expect("receipts")).expect("chain verifies");
    let _ = std::fs::remove_file(&path);
}
