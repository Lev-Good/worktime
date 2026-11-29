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
}
