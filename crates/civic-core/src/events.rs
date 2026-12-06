//! Place, Event, Schedule, ScheduleOccurrence, Reservation
//! (mission §13, Phase 3).
//!
//! The source's program machinery, with the domain removed: a
//! camp's `schedule_events` with per-night `recurrence_days`
//! (autopsy rows 18–19) is an Event with a Schedule; an RSVP
//! (row 25), a lead-up gathering's hold (row 24), and a shift
//! signup's capacity hold (row 21) are all the same act — a
//! Reservation claiming a seat on one concrete occurrence.
//!
//! Time is unix seconds, caller-supplied like everywhere else in
//! the core (the core never reads a clock). Recurrence is in
//! whole days, matching the source's per-night model: a nightly
//! series is `interval_days = 1`, a weekly one `7`. No calendar
//! library is involved, so expansion is exact integer arithmetic
//! and perfectly reproducible.

use crate::id::{EventId, OccurrenceId, PlaceId, ReservationId, Revision, ScheduleId, TenantId};
use serde::{Deserialize, Serialize};

/// A place, minimally (mission Phase 3 brief): identity, tenant,
/// name. Location, geometry, and capacity of the place itself
/// belong to a later phase; nothing here pretends to them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: PlaceId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub name: String,
}

/// A named happening. An Event owns no time of its own: its
/// times live on its Schedules, and its concrete instances are
/// ScheduleOccurrences. (The source learned this itself — its
/// singular `communities.event_name` carries the comment
/// "Interim until Event is a first-class object", autopsy §1.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub title: String,
    /// Where it happens, when the tenant models places. `None`
    /// is a real answer (a call, a distributed action), not a
    /// missing value.
    pub place: Option<PlaceId>,
}

/// A recurrence rule over an Event: occurrence `k` starts at
/// `first_start + k * interval_days` days, lasts
/// `duration_seconds`, and admits at most `capacity`
/// reservations (`None` = uncapped).
///
/// A Schedule is a rule, not a set of rows: the occurrences it
/// denotes are produced by [`expand`], a pure function, and are
/// materialised by the kernel in the same transaction that
/// defines the schedule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: ScheduleId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub event: EventId,
    /// Unix seconds at which occurrence 0 starts.
    pub first_start: i64,
    /// Days between consecutive occurrence starts. At least 1.
    pub interval_days: u32,
    /// How many occurrences the schedule denotes. Bounded by
    /// [`MAX_OCCURRENCES`] at schema validation: a schedule is
    /// materialised eagerly, so its size is a schema fact, not a
    /// runtime surprise.
    pub occurrence_count: u32,
    /// Length of each occurrence, in seconds. Positive.
    pub duration_seconds: i64,
    /// Maximum simultaneously-held reservations per occurrence.
    /// `None` = uncapped; `Some(0)` is a configuration error and
    /// fails schema validation.
    pub capacity: Option<u32>,
}

/// Upper bound on materialised occurrences per schedule.
pub const MAX_OCCURRENCES: u32 = 1024;

pub const SECONDS_PER_DAY: i64 = 86_400;

/// One concrete instance of a Schedule: the reservable unit.
///
/// `seats_taken` is the capacity ledger, and it is deliberately
/// a field of this entity rather than a count computed from the
/// reservation set: the claim against it is a single
/// expected-revision commit on this entity, made inside the same
/// kernel transaction that creates the Reservation (ST-03).
/// There is no store method that reports remaining capacity and
/// no path that writes `seats_taken` outside the reserve/cancel
/// transactions — a client cannot observe capacity and then act
/// on the observation, because the observation and the act are
/// the same command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleOccurrence {
    pub id: OccurrenceId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub schedule: ScheduleId,
    pub event: EventId,
    /// Position within the schedule's expansion, 0-based.
    pub index: u32,
    pub starts_at: i64,
    pub ends_at: i64,
    /// Copied from the schedule at expansion.
    pub capacity: Option<u32>,
    /// Reservations currently held against this occurrence.
    /// Incremented by `ReserveOccurrence`, decremented by
    /// `CancelReservation`, each inside that command's
    /// expected-revision transaction — nowhere else.
    pub seats_taken: u32,
}

/// The deterministic id of occurrence `index` of a schedule.
/// Expansion must name its products; deriving the names from the
/// schedule id makes the derivation itself reproducible — the
/// same schedule always denotes the same occurrence ids.
pub fn occurrence_id(schedule: &ScheduleId, index: u32) -> OccurrenceId {
    OccurrenceId::new(format!("{}#occ-{}", schedule.as_str(), index))
}

/// Expand a schedule into its concrete occurrences. A pure
/// function of the Schedule value: same input, same occurrences,
/// byte for byte — ids, times, capacities. The kernel calls this
/// inside `DefineSchedule`'s transaction and receipts the result;
/// tests call it directly to prove determinism.
pub fn expand(schedule: &Schedule) -> Vec<ScheduleOccurrence> {
    (0..schedule.occurrence_count)
        .map(|index| {
            let starts_at = schedule.first_start
                + i64::from(index) * i64::from(schedule.interval_days) * SECONDS_PER_DAY;
            ScheduleOccurrence {
                id: occurrence_id(&schedule.id, index),
                tenant: schedule.tenant.clone(),
                revision: Revision::initial(),
                schedule: schedule.id.clone(),
                event: schedule.event.clone(),
                index,
                starts_at,
                ends_at: starts_at + schedule.duration_seconds,
                capacity: schedule.capacity,
                seats_taken: 0,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReservationState {
    /// The seat is held.
    Held,
    /// The hold was released by command. Terminal: the seat is
    /// free and the same person may reserve again under a new
    /// reservation id.
    Cancelled,
}

/// One person's hold on one occurrence — the generic shape of
/// an RSVP, a lead-up gathering hold, and a shift signup's
/// capacity claim (autopsy rows 21, 24, 25).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub id: ReservationId,
    pub tenant: TenantId,
    pub revision: Revision,
    pub occurrence: OccurrenceId,
    /// Whose seat this is. May differ from the acting principal
    /// when the actor holds an any-subject capability.
    pub person: crate::id::PersonId,
    pub state: ReservationState,
}
