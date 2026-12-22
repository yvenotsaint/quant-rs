//! Shared pricing conventions: day-count fractions, financial calendars (MOEX,
//! USNY, GBLO, TARGET2), roll conventions, compounding, and schedules shared by
//! `pricing-engine` and `valuation-core`.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Not locked yet: arithmetic_side_effects, as_conversions, too_many_arguments, unwrap_used.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConventionError {
    #[error("unsupported day-count convention: {0}")]
    UnsupportedDayCount(String),
    #[error("unsupported calendar: {0}")]
    UnsupportedCalendar(String),
    #[error("unsupported roll convention: {0}")]
    UnsupportedRoll(String),
    #[error("unsupported compounding convention: {0}")]
    UnsupportedCompounding(String),
    #[error("invalid schedule: {0}")]
    InvalidSchedule(String),
    #[error("invalid time horizon or rate for discounting")]
    InvalidTimeOrRate,
}

pub mod bond_cashflows;
pub mod business_days;
pub mod calendars;
pub mod compounding;
pub mod day_count;
pub mod schedule;

pub use calendars::{
    adjust_date, easter_sunday, moex_t_plus_1_settlement, settlement_date, shift_business_days,
    CustomCalendar, FinancialCalendar, HolidayCalendar, RollConvention,
};
pub use compounding::Compounding;
pub use day_count::{
    accrued_fraction, accrued_interest, act_act_icma_period, act_act_isda, is_leap_year,
    thirty_360_us, thirty_e_360, year_fraction, year_fraction_act365f, DayCountConvention,
};
pub use schedule::{
    equal_payment_schedules, flat_float_fixings, fra_schedule, generate_dated_schedule,
    generate_exercise_schedule, generate_floating_schedule, generate_imm_schedule,
    next_twentieth_imm, ExerciseScheduleDate, FloatingSchedulePeriod, Frequency, SchedulePeriod,
    StubRule,
};
