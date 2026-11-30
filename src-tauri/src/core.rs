//! Pure calculations behind the screens: no database, no Tauri, no clock of its own.
//!
//! Everything here is a plain function of its arguments, so it can be unit tested on any OS
//! and reused by the command layer that does have all three of the things above.

/// Converts an amount in a foreign currency to the profile's base currency.
///
/// `rate_to_base` is how many base units one foreign unit is worth (1.05 for a dollar when
/// the base is a shekel). A missing or nonsense rate means "same currency", which is what
/// every payment recorded before currencies existed was.
pub fn converted_agorot(amount_agorot: i64, rate_to_base: f64) -> i64 {
    if !rate_to_base.is_finite() || rate_to_base <= 0.0 {
        return amount_agorot;
    }
    (amount_agorot as f64 * rate_to_base).round() as i64
}

/// How much money is actually left after what was spent to earn it.
pub fn profit_agorot(income_agorot: i64, expenses_agorot: i64) -> i64 {
    income_agorot - expenses_agorot
}

/// Where a project stands relative to its budget, once the current pace is projected to the
/// end of the period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetState {
    /// No budget was set, so there is nothing to forecast.
    Unset,
    /// The projection stays inside the budget.
    Safe,
    /// Still inside the budget, but the current pace will cross it before the period ends.
    Watch,
    /// Already over the budget.
    Over,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetForecast {
    pub projected_agorot: i64,
    /// Average spend per elapsed day, in agorot.
    pub daily_agorot: i64,
    pub state: BudgetState,
    /// Days left until the budget is used up at the current pace. `None` when nothing has
    /// been spent yet (no pace to project) or when the budget is already gone.
    pub days_until_over: Option<i64>,
}

/// Projects the spend of the current period onto the whole period.
///
/// The clock is the calendar, not the work: three days into a thirty-day month means a third
/// of the budget is "on schedule". `day_of_period` counts from 1, so a budget that is already
/// half spent on day two reads as a warning rather than as an average.
pub fn budget_forecast(
    budget_agorot: i64,
    spent_agorot: i64,
    day_of_period: u32,
    days_in_period: u32,
) -> BudgetForecast {
    if budget_agorot <= 0 {
        return BudgetForecast {
            projected_agorot: spent_agorot,
            daily_agorot: 0,
            state: BudgetState::Unset,
            days_until_over: None,
        };
    }

    let elapsed_days = day_of_period.max(1) as f64;
    let total_days = days_in_period.max(1) as f64;
    let daily = (spent_agorot as f64 / elapsed_days).max(0.0);
    let projected = (daily * total_days).round() as i64;
    let daily_agorot = daily.round() as i64;

    let state = if spent_agorot > budget_agorot {
        BudgetState::Over
    } else if projected > budget_agorot {
        BudgetState::Watch
    } else {
        BudgetState::Safe
    };

    let days_until_over = if daily > 0.0 && spent_agorot <= budget_agorot {
        let remaining = (budget_agorot - spent_agorot) as f64;
        Some((remaining / daily).ceil() as i64)
    } else {
        None
    };

    BudgetForecast {
        projected_agorot: projected,
        daily_agorot,
        state,
        days_until_over,
    }
}

/// How an hour turns into money: rounding, a minimum, and the extra a night or weekend hour
/// is worth. All of it is plain arithmetic so the screens, the timer and the CSV import
/// charge an entry the same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BillingRules {
    /// Billable time is rounded up to this many minutes. `0` leaves it exact.
    pub rounding_minutes: i64,
    /// The least billable time a single entry can have. `0` turns the minimum off.
    pub minimum_minutes: i64,
    /// Minutes from local midnight when the night premium starts.
    pub night_from: u32,
    /// Minutes from local midnight when the night premium ends (wrapping past midnight).
    pub night_to: u32,
    /// Multiplier for hours inside the night window. `1.0` means no premium.
    pub night_multiplier: f64,
    /// Multiplier for Friday and Saturday hours. `1.0` means no premium.
    pub weekend_multiplier: f64,
}

impl Default for BillingRules {
    fn default() -> Self {
        BillingRules {
            rounding_minutes: 0,
            minimum_minutes: 0,
            night_from: 22 * 60,
            night_to: 6 * 60,
            night_multiplier: 1.0,
            weekend_multiplier: 1.0,
        }
    }
}

impl BillingRules {
    /// True when nothing in the policy changes what an entry costs, so the fast path can be
    /// taken and the amount is exactly `seconds * rate`.
    pub fn is_plain(&self) -> bool {
        self.night_multiplier == 1.0 && self.weekend_multiplier == 1.0 && self.minimum_minutes == 0
    }
}

/// Rounds a duration up to the nearest whole step. `0` leaves it unchanged.
pub fn round_up_seconds(seconds: i64, minutes: i64) -> i64 {
    let step = minutes.max(0) * 60;
    if step <= 0 || seconds <= 0 {
        return seconds.max(0);
    }
    ((seconds + step - 1) / step) * step
}

fn night_minutes(clock: chrono::NaiveTime) -> u32 {
    use chrono::Timelike;
    clock.hour() * 60 + clock.minute()
}

fn in_night_window(minutes: u32, from: u32, to: u32) -> bool {
    if from == to {
        return false;
    }
    if from < to {
        minutes >= from && minutes < to
    } else {
        minutes >= from || minutes < to
    }
}

fn premium_at(at: chrono::NaiveDateTime, rules: &BillingRules) -> f64 {
    use chrono::Datelike;
    let mut multiplier = 1.0;
    // The Israeli weekend is Friday and Saturday, which is what a freelancer means by
    // "weekend rates" here.
    let weekday = at.weekday().num_days_from_monday();
    if weekday == 4 || weekday == 5 {
        multiplier *= rules.weekend_multiplier.max(0.0);
    }
    if in_night_window(night_minutes(at.time()), rules.night_from, rules.night_to) {
        multiplier *= rules.night_multiplier.max(0.0);
    }
    multiplier
}

/// Billable seconds of an entry once the policy's premiums are applied.
///
/// The worked time is spread over the entry's real interval minute by minute, so a night shift
/// that ends at 06:30 pays the night rate only up to 06:00. Paused and idle time were already
/// taken out of `worked`, and the rest is scaled by `worked / elapsed` so it is removed
/// proportionally instead of from the cheap hours.
pub fn weighted_seconds(
    worked: i64,
    started: chrono::NaiveDateTime,
    ended: chrono::NaiveDateTime,
    rules: &BillingRules,
) -> f64 {
    let billed = round_up_seconds(worked, rules.rounding_minutes) as f64;
    if billed <= 0.0 || rules.is_plain() {
        return billed;
    }
    let elapsed = (ended - started).num_seconds();
    if elapsed <= 0 {
        return billed;
    }
    let mut weighted = 0.0;
    let mut cursor = started;
    while cursor < ended {
        // A minute at a time keeps the boundary exact to the minute, which is finer than any
        // tariff anyone writes down, and a 12-hour entry is only 720 steps.
        let next = (cursor + chrono::Duration::minutes(1)).min(ended);
        weighted += (next - cursor).num_seconds() as f64 * premium_at(cursor, rules);
        cursor = next;
    }
    weighted * (billed / elapsed as f64)
}

/// The amount an entry is worth in agorot under the policy: rounded, premium-weighted, and
/// never below the minimum.
pub fn billable_amount(
    worked: i64,
    started: chrono::NaiveDateTime,
    ended: chrono::NaiveDateTime,
    rate_agorot: i64,
    rules: &BillingRules,
) -> i64 {
    if worked <= 0 || rate_agorot <= 0 {
        return 0;
    }
    let mut seconds = weighted_seconds(worked, started, ended, rules);
    let minimum = (rules.minimum_minutes.max(0) * 60) as f64;
    if minimum > seconds {
        seconds = minimum;
    }
    (seconds * rate_agorot as f64 / 3600.0).round() as i64
}

/// The window a report covers, expressed as UTC instants for the SQL layer.
///
/// A day is a local day: from midnight to the last second, in the user's timezone, whatever
/// UTC happens to be at that moment.
pub fn day_window(date: chrono::NaiveDate) -> (String, String) {
    let start = date.and_hms_opt(0, 0, 0).unwrap();
    let end = date.and_hms_opt(23, 59, 59).unwrap();
    let to_utc = |time: chrono::NaiveDateTime| {
        use chrono::TimeZone;
        chrono::Local
            .from_local_datetime(&time)
            .single()
            .map(|dt| dt.naive_utc())
            .unwrap_or(time)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    };
    (to_utc(start), to_utc(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_broken_rate_means_the_same_currency() {
        assert_eq!(converted_agorot(10_000, 0.0), 10_000);
        assert_eq!(converted_agorot(10_000, f64::NAN), 10_000);
        assert_eq!(converted_agorot(10_000, 1.0), 10_000);
    }

    #[test]
    fn converting_a_foreign_amount_rounds_to_the_agora() {
        assert_eq!(converted_agorot(10_000, 3.65), 36_500);
        assert_eq!(converted_agorot(1, 1.5), 2);
    }

    #[test]
    fn profit_can_be_negative() {
        assert_eq!(profit_agorot(5_000, 8_000), -3_000);
    }

    #[test]
    fn a_project_without_a_budget_has_nothing_to_forecast() {
        let forecast = budget_forecast(0, 5_000, 10, 30);
        assert_eq!(forecast.state, BudgetState::Unset);
        assert_eq!(forecast.projected_agorot, 5_000);
    }

    #[test]
    fn spending_at_the_same_pace_as_the_calendar_is_safe() {
        // 1/3 of the month gone, 1/3 of the budget spent: the projection lands on the line,
        // and landing exactly on budget is not an overrun.
        let forecast = budget_forecast(30_000, 10_000, 10, 30);
        assert_eq!(forecast.state, BudgetState::Safe);
        assert_eq!(forecast.projected_agorot, 30_000);
    }

    #[test]
    fn a_fast_start_is_projected_into_a_warning() {
        // Day two of thirty and half the budget is already gone: at this pace the budget
        // runs out long before the month does.
        let forecast = budget_forecast(100_000, 50_000, 2, 30);
        assert_eq!(forecast.state, BudgetState::Watch);
        assert_eq!(forecast.days_until_over, Some(2));
        assert!(forecast.projected_agorot > 100_000);
    }

    #[test]
    fn spending_more_than_the_budget_is_an_overrun() {
        let forecast = budget_forecast(100_000, 120_000, 20, 30);
        assert_eq!(forecast.state, BudgetState::Over);
        assert_eq!(forecast.days_until_over, None);
    }

    #[test]
    fn a_day_window_is_a_whole_local_day() {
        let (start, end) = day_window(chrono::NaiveDate::from_ymd_opt(2026, 11, 29).unwrap());
        assert!(start.ends_with('Z') && end.ends_with('Z'));
        // Winter in Israel is UTC+2, so local midnight is 22:00 UTC the day before and the
        // last second of the day is 21:59:59 UTC.
        assert_eq!(&start[..13], "2026-11-28T22");
        assert_eq!(&end[..13], "2026-11-29T21");
    }

    fn at(day: u32, hour: u32) -> chrono::NaiveDateTime {
        // 2026-11-01 is a Sunday, so day + 5 is Friday and day + 6 is Saturday.
        (chrono::NaiveDate::from_ymd_opt(2026, 11, day).unwrap())
            .and_hms_opt(hour, 0, 0)
            .unwrap()
    }

    #[test]
    fn the_default_policy_charges_exactly_the_rate_times_the_hours() {
        let rules = BillingRules::default();
        let amount = billable_amount(7_500, at(1, 9), at(1, 11), 10_000, &rules);
        assert_eq!(amount, 20_833, "45 minutes at 100 NIS an hour");
        assert_eq!(weighted_seconds(7_500, at(1, 9), at(1, 11), &rules), 7_500.0);
    }

    #[test]
    fn rounding_charges_the_step_but_not_more() {
        let rules = BillingRules {
            rounding_minutes: 15,
            ..BillingRules::default()
        };
        // 1h07 becomes 1h15.
        let amount = billable_amount(4_020, at(1, 9), at(1, 10), 20_000, &rules);
        assert_eq!(amount, 25_000);
    }

    #[test]
    fn a_minimum_prices_a_short_call_as_a_whole_half_hour() {
        let rules = BillingRules {
            minimum_minutes: 30,
            ..BillingRules::default()
        };
        let amount = billable_amount(300, at(1, 9), at(1, 9), 20_000, &rules);
        assert_eq!(amount, 10_000, "five minutes still costs half an hour");
    }

    #[test]
    fn the_night_premium_applies_only_to_the_night_hours() {
        let rules = BillingRules {
            night_multiplier: 1.5,
            ..BillingRules::default()
        };
        // 21:00-23:00: one plain hour and one hour at 1.5.
        let worked = 7_200;
        let weighted = weighted_seconds(worked, at(1, 21), at(1, 23), &rules);
        assert_eq!(weighted, 9_000.0);
        let amount = billable_amount(worked, at(1, 21), at(1, 23), 20_000, &rules);
        assert_eq!(amount, 50_000);
    }

    #[test]
    fn a_weekend_hour_is_worth_its_own_multiplier() {
        let rules = BillingRules {
            weekend_multiplier: 1.25,
            ..BillingRules::default()
        };
        // Friday 10:00-12:00, away from the night window.
        let amount = billable_amount(7_200, at(6, 10), at(6, 12), 20_000, &rules);
        assert_eq!(amount, 50_000, "two weekend hours at 125%");
    }

    #[test]
    fn paused_time_is_taken_out_in_proportion_to_the_premium() {
        let rules = BillingRules {
            night_multiplier: 2.0,
            ..BillingRules::default()
        };
        // Two wall-clock night hours, of which only one was actually worked.
        let weighted = weighted_seconds(3_600, at(1, 22), at(2, 0), &rules);
        // Half the wall clock was worked, and all of it was night: one hour at double.
        assert_eq!(weighted, 7_200.0);
    }

    #[test]
    fn a_clock_that_does_not_move_costs_nothing() {
        let rules = BillingRules::default();
        assert_eq!(billable_amount(0, at(1, 9), at(1, 9), 20_000, &rules), 0);
    }
}
