//! Edge-case verification over the real `db.rs` / `backup.rs` code.
//!
//! Every test here drives the same functions the app calls, not a copy of their rules.

use crate::backup;
use crate::db::{self, PaymentDraft};
use chrono::{Duration, Local};
use rusqlite::{params, Connection};

fn stamp(minutes_from_now: i64) -> String {
    (Local::now().naive_local() + Duration::minutes(minutes_from_now))
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

fn insert_profile(conn: &Connection, id: &str, rate: i64, currency: &str) {
    conn.execute(
        "INSERT INTO profiles (id, name, hourly_rate_agorot, currency, color, is_active, created_at)
         VALUES (?1, ?2, ?3, ?4, '#7c9cff', 0, '2026-01-01T00:00:00')",
        params![id, format!("p-{id}"), rate, currency],
    )
    .expect("profile");
}

fn client(conn: &Connection, id: &str, profile_id: &str) {
    conn.execute(
        "INSERT INTO clients (id, profile_id, name, created_at)
         VALUES (?1, ?2, ?3, '2026-01-01T00:00:00')",
        params![id, profile_id, format!("c-{id}")],
    )
    .expect("client");
}

#[allow(clippy::too_many_arguments)]
fn entry(
    conn: &Connection,
    id: &str,
    profile_id: &str,
    client_id: Option<&str>,
    project_id: Option<&str>,
    start: &str,
    end: Option<&str>,
    seconds: i64,
    rate: i64,
    billable: i64,
) {
    let amount = db::amount_agorot(seconds, rate);
    // Fixtures are stored the way the app stores them: UTC with a trailing Z.
    let start = db::parse_local(start).map(db::format_stamp).unwrap_or_else(|| start.to_string());
    let end = end.map(|value| {
        db::parse_local(value)
            .map(db::format_stamp)
            .unwrap_or_else(|| value.to_string())
    });
    conn.execute(
        "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
            ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, '2026-01-01T00:00:00')",
        params![
            id,
            profile_id,
            project_id,
            client_id,
            id,
            start,
            end,
            seconds,
            rate,
            amount,
            billable
        ],
    )
    .expect("entry");
}

fn paid_map(conn: &Connection) -> Vec<(String, i64, Option<String>)> {
    let mut stmt = conn
        .prepare("SELECT id, paid, payment_id FROM entries ORDER BY started_at")
        .expect("prepare");
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .expect("query");
    rows.flatten().collect()
}

// ---------------------------------------------------------------- money

#[test]
fn rounding_is_half_away_from_zero_on_both_sides() {
    assert_eq!(db::to_agorot(0.005), 1);
    assert_eq!(db::to_agorot(0.0049), 0);
    assert_eq!(db::to_agorot(12.345), 1_235);
    assert_eq!(db::to_agorot(-12.345), -1_235);
    assert_eq!(db::to_agorot(-0.004), 0);
    assert_eq!(db::to_agorot(f64::INFINITY), 0);
    assert_eq!(db::to_agorot(f64::NEG_INFINITY), 0);
    assert_eq!(db::to_agorot(f64::NAN), 0);
}

#[test]
fn an_absurd_duration_cannot_overflow_the_billable_amount() {
    // A 52-bit second count times a 100k agorot rate overflows i64; i128 must absorb it.
    // (The final `as i64` can still wrap for a duration no clock can reach, so this only
    // asserts that nothing panics — see the 100-year case below for a realistic extreme.)
    let _ = db::amount_agorot(i64::MAX / 2, 100_000);
    let century = 100 * 365 * 24 * 3600;
    assert_eq!(db::amount_agorot(century, 1_000_000), century * 1_000_000 / 3600);
    assert_eq!(db::amount_agorot(0, 10_000), 0);
    assert_eq!(db::amount_agorot(-60, 10_000), 0);
    assert_eq!(db::amount_agorot(3600, -1), 0);
    // One second at 18.00/h is exactly half an agora and rounds up.
    assert_eq!(db::amount_agorot(1, 1_800), 1);
    assert_eq!(db::amount_agorot(1, 1_799), 0);
}

#[test]
fn worked_seconds_cannot_go_negative_even_when_paused_exceeds_elapsed() {
    assert_eq!(db::worked_seconds(100, 300), 0);
    assert_eq!(db::worked_seconds(0, 0), 0);
    assert_eq!(db::worked_seconds(-50, -50), 0);
    assert_eq!(db::worked_seconds(100, -5), 100);
    assert_eq!(db::worked_seconds(7_200, 3_600), 3_600);
}

#[test]
fn rounding_steps_handle_boundaries_and_odd_limits() {
    assert_eq!(db::round_seconds(60, 1), 60);
    assert_eq!(db::round_seconds(61, 1), 120);
    assert_eq!(db::round_seconds(0, 1), 0);
    assert_eq!(db::round_seconds(3_599, 60), 3_600);
    assert_eq!(db::round_seconds(3_600, 60), 3_600);
    assert_eq!(db::round_seconds(-10, 15), 0, "a negative clock rounds to nothing");
}

#[test]
fn timestamps_reject_garbage_and_month_math_crosses_boundaries() {
    assert!(db::parse_local("").is_none());
    assert!(db::parse_local("2026-01-01").is_none());
    assert!(db::parse_local("not a date").is_none());
    assert!(db::parse_local("2026-01-01T09:30:00").is_some());

    assert_eq!(db::add_days("2026-12-31", 1), "2027-01-01");
    assert_eq!(db::add_days("2026-03-01", -1), "2026-02-28");
    assert_eq!(db::add_days("2028-02-28", 1), "2028-02-29", "leap year");
    assert_eq!(db::add_days("2026-01-01", 0), "2026-01-01");
}

// ---------------------------------------------------------------- timer

#[test]
fn a_manual_pause_freezes_both_the_clock_and_the_amount() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::insert_test_running_entry(&conn, "run", &profile, 600, 36_000);

    let worked = db::manual_pause(&conn, None).expect("paused");
    assert!((600..=601).contains(&worked), "frozen at {worked}s");
    assert!(db::is_paused(&conn));

    let (duration, amount): (i64, i64) = conn
        .query_row(
            "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'run'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("entry");
    db::sync_active_entry(&conn);
    let (duration_after, amount_after): (i64, i64) = conn
        .query_row(
            "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'run'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("entry");
    assert_eq!((duration, amount), (duration_after, amount_after));
    assert_eq!(db::manual_pause(&conn, None), None, "a second pause is a no-op");
}

#[test]
fn resume_without_a_pause_and_pause_without_a_timer_are_harmless() {
    let conn = db::test_connection();
    assert_eq!(db::manual_resume(&conn, None), None);
    assert_eq!(db::manual_pause(&conn, None), None);
    assert!(!db::is_paused(&conn));
    assert_eq!(db::pause_active_entry(&conn, None, 60), None);
}

#[test]
fn idle_pausing_rejects_non_positive_gaps_and_an_already_paused_timer() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::insert_test_running_entry(&conn, "run", &profile, 300, 10_000);

    assert_eq!(db::pause_active_entry(&conn, None, 0), None);
    assert_eq!(db::pause_active_entry(&conn, None, -90), None);
    assert_eq!(db::pause_active_entry(&conn, None, 90), Some(90));
    assert_eq!(db::pause_active_entry(&conn, None, 90), Some(180));
    db::manual_pause(&conn, None);
    assert_eq!(
        db::pause_active_entry(&conn, None, 90),
        None,
        "a paused timer is not paused twice"
    );
}

#[test]
fn auto_close_does_not_fire_before_the_limit_and_fires_after_it() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::set_setting(&conn, "autoStopHours", "12").expect("setting");

    db::insert_test_running_entry(&conn, "early", &profile, 12 * 3600 - 120, 10_000);
    db::auto_close_stale(&conn);
    let open: Option<String> = conn
        .query_row("SELECT ended_at FROM entries WHERE id = 'early'", [], |row| {
            row.get(0)
        })
        .expect("entry");
    assert!(open.is_none());

    conn.execute("DELETE FROM entries", []).expect("clear");
    db::insert_test_running_entry(&conn, "late", &profile, 12 * 3600 + 120, 10_000);
    db::auto_close_stale(&conn);
    let closed: Option<String> = conn
        .query_row("SELECT ended_at FROM entries WHERE id = 'late'", [], |row| {
            row.get(0)
        })
        .expect("entry");
    assert!(closed.is_some());
}

#[test]
fn auto_close_keeps_an_open_pause_out_of_the_closed_duration() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::set_setting(&conn, "autoStopHours", "12").expect("setting");
    db::insert_test_running_entry(&conn, "run", &profile, 20 * 3600, 10_000);
    conn.execute(
        "UPDATE entries SET paused_at = ?1 WHERE id = 'run'",
        params![stamp(-120)],
    )
    .expect("open pause");

    db::auto_close_stale(&conn);

    let (seconds, amount): (i64, i64) = conn
        .query_row(
            "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'run'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("entry");
    assert!(
        (12 * 3600 - 2 * 3600 - 1..=12 * 3600 - 2 * 3600).contains(&seconds),
        "the open two-hour pause is not billed, got {seconds}"
    );
    assert_eq!(amount, db::amount_agorot(seconds, 10_000));
}

#[test]
fn syncing_a_timer_prices_it_exactly_like_stopping_will() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::set_setting(&conn, "roundingMinutes", "6").expect("setting");
    db::insert_test_running_entry(&conn, "run", &profile, 500, 9_000);

    db::sync_active_entry(&conn);
    let (duration, amount): (i64, i64) = conn
        .query_row(
            "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'run'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("entry");

    let billed = db::round_seconds(duration, 6);
    assert_eq!(amount, db::amount_agorot(billed, 9_000));
    assert_eq!(billed % 360, 0, "the price uses whole six-minute steps");
}

#[test]
fn syncing_with_no_running_entry_changes_nothing() {
    let conn = db::test_connection();
    db::sync_active_entry(&conn);
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 0);
}

// ---------------------------------------------------------------- payments

fn draft<'a>(client: Option<&'a str>, amount: f64) -> PaymentDraft<'a> {
    PaymentDraft {
        client_id: client,
        project_id: None,
        amount,
        currency: "",
        rate_to_base: 1.0,
        method: "bank",
        note: "",
        paid_at: "2026-02-01",
        mark_entries_paid: true,
    }
}

#[test]
fn settlement_stops_at_the_first_entry_the_money_cannot_cover() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    client(&conn, "c1", &profile);
    // 100 + 100 + 10 agorot, oldest first.
    entry(&conn, "e1", &profile, Some("c1"), None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 100, 1);
    entry(&conn, "e2", &profile, Some("c1"), None, "2026-01-02T09:00:00", Some("2026-01-02T10:00:00"), 3600, 100, 1);
    entry(&conn, "e3", &profile, Some("c1"), None, "2026-01-03T09:00:00", Some("2026-01-03T10:00:00"), 3600, 10, 1);

    let (settled, uncovered) =
        db::save_payment(&conn, &profile, "pay1", &draft(Some("c1"), 1.50)).expect("payment");

    assert_eq!(settled, 100, "only the first two shekels' worth is covered");
    assert_eq!(uncovered, 50);
    let rows = paid_map(&conn);
    assert_eq!(rows[0].1, 1);
    assert_eq!(rows[1].1, 0, "the second entry is not covered by the remainder");
    assert_eq!(rows[2].1, 0, "a later entry is never skipped ahead of an older one");
}

#[test]
fn an_exact_and_an_over_payment_report_the_right_remainder() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    client(&conn, "c1", &profile);
    entry(&conn, "e1", &profile, Some("c1"), None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 10_000, 1);

    let (settled, uncovered) =
        db::save_payment(&conn, &profile, "exact", &draft(Some("c1"), 100.0)).expect("exact");
    assert_eq!((settled, uncovered), (10_000, 0));

    conn.execute("UPDATE entries SET paid = 0, payment_id = NULL", []).expect("reset");
    let (settled, uncovered) =
        db::save_payment(&conn, &profile, "over", &draft(Some("c1"), 250.0)).expect("over");
    assert_eq!((settled, uncovered), (10_000, 15_000));
}

#[test]
fn settlement_ignores_unbillable_entries_and_other_profiles() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    insert_profile(&conn, "other", 10_000, "ILS");
    client(&conn, "c1", &profile);
    entry(&conn, "free", &profile, Some("c1"), None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 10_000, 0);
    entry(&conn, "mine", &profile, Some("c1"), None, "2026-01-02T09:00:00", Some("2026-01-02T10:00:00"), 3600, 10_000, 1);
    entry(&conn, "theirs", "other", None, None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 10_000, 1);

    let (settled, _) =
        db::save_payment(&conn, &profile, "pay", &draft(None, 500.0)).expect("payment");

    assert_eq!(settled, 10_000, "only the billable entry of this profile is settled");
    let theirs: i64 = conn
        .query_row("SELECT paid FROM entries WHERE id = 'theirs'", [], |row| row.get(0))
        .expect("row");
    assert_eq!(theirs, 0);
}

#[test]
fn a_payment_without_the_mark_flag_settles_nothing_and_zero_is_rejected() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    entry(&conn, "e1", &profile, None, None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 10_000, 1);

    let mut plain = draft(None, 500.0);
    plain.mark_entries_paid = false;
    assert_eq!(db::save_payment(&conn, &profile, "plain", &plain).expect("ok"), (0, 0));
    assert_eq!(paid_map(&conn)[0].1, 0);

    assert!(db::save_payment(&conn, &profile, "zero", &draft(None, 0.0)).is_err());
    assert!(db::save_payment(&conn, &profile, "negative", &draft(None, -5.0)).is_err());
    assert!(
        db::save_payment(&conn, &profile, "sub-agora", &draft(None, 0.004)).is_err(),
        "less than one agora is not a payment"
    );
}

#[test]
fn deleting_a_payment_gives_the_entries_back() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    entry(&conn, "e1", &profile, None, None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 10_000, 1);
    db::save_payment(&conn, &profile, "pay", &draft(None, 100.0)).expect("payment");
    assert_eq!(paid_map(&conn)[0].1, 1);

    db::delete_payment(&conn, "pay").expect("delete");

    let (paid, link) = {
        let rows = paid_map(&conn);
        (rows[0].1, rows[0].2.clone())
    };
    assert_eq!(paid, 0);
    assert!(link.is_none());
    let payments: i64 = conn
        .query_row("SELECT COUNT(*) FROM payments", [], |row| row.get(0))
        .expect("count");
    assert_eq!(payments, 0);
}

// ---------------------------------------------------------------- overlaps

#[test]
fn touching_edges_do_not_overlap_but_a_shared_minute_does() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    entry(&conn, "a", &profile, None, None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 0, 1);

    let none = db::overlapping_entries(&conn, &profile, None, "2026-01-01T10:00:00", "2026-01-01T11:00:00");
    assert_eq!(none, 0, "an entry starting where the other ends is fine");

    let one = db::overlapping_entries(&conn, &profile, None, "2026-01-01T09:59:00", "2026-01-01T10:30:00");
    assert_eq!(one, 1);

    let editing_itself = db::overlapping_entries(&conn, &profile, Some("a"), "2026-01-01T09:30:00", "2026-01-01T10:30:00");
    assert_eq!(editing_itself, 0, "an entry does not overlap itself");
}

#[test]
fn a_running_entry_blocks_the_present_but_not_the_future() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::insert_test_running_entry(&conn, "run", &profile, 3_600, 0);

    let now = db::overlapping_entries(&conn, &profile, None, &stamp(-30), &stamp(30));
    assert_eq!(now, 1, "a record over the minutes being charged is a clash");

    let future = db::overlapping_entries(&conn, &profile, None, &stamp(120), &stamp(180));
    assert_eq!(future, 0, "a later appointment is not a clash just because a timer runs");

    let past = db::overlapping_entries(&conn, &profile, None, &stamp(-300), &stamp(-240));
    assert_eq!(past, 0, "a window that ended before the timer started is free");
}

// ---------------------------------------------------------------- notifications

#[test]
fn notification_history_is_scoped_to_one_profile() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    insert_profile(&conn, "other", 0, "ILS");
    db::push_notification(&conn, &profile, "one", "body", "info").expect("push");
    db::push_notification(&conn, &profile, "two", "body", "info").expect("push");
    db::push_notification(&conn, "other", "three", "body", "info").expect("push");

    assert_eq!(db::notifications_for(&conn, &profile, 10).expect("list").len(), 2);
    assert_eq!(db::notifications_for(&conn, "other", 10).expect("list").len(), 1);
    assert_eq!(
        db::notifications_for(&conn, &profile, 1).expect("list").len(),
        1,
        "the limit is honoured"
    );

    assert_eq!(db::clear_notifications(&conn, &profile).expect("clear"), 2);
    assert_eq!(db::notifications_for(&conn, "other", 10).expect("list").len(), 1);
}

// ---------------------------------------------------------------- CSV

#[test]
fn csv_import_reads_hebrew_headers_quoted_commas_and_hh_mm_ss() {
    let mut conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    db::set_setting(&conn, "roundingMinutes", "0").expect("setting");

    let csv = "תאריך,התחלה,סיום,פרויקט,לקוח,תיאור,תגית\n\
               01/01/2026,09:00,10:30,\"אתר, גרסה 2\",אקמי,עבודה על האתר,פיתוח\n";
    let report = db::import_entries_csv(&mut conn, &profile, csv).expect("import");

    assert_eq!(report.imported, 1);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.clients_created, 1);
    assert_eq!(report.projects_created, 1);

    let (seconds, tag, project): (i64, String, String) = conn
        .query_row(
            "SELECT e.duration_sec, e.tag, p.name FROM entries e LEFT JOIN projects p ON p.id = e.project_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("row");
    assert_eq!(seconds, 5_400);
    assert_eq!(tag, "פיתוח");
    assert_eq!(project, "אתר, גרסה 2", "the quoted comma survived");
}

#[test]
fn csv_import_skips_reversed_and_duplicate_rows_and_rejects_broken_files() {
    let mut conn = db::test_connection();
    let profile = db::active_profile_id(&conn);

    let csv = "date,start,end,duration\n\
               2026-01-05,10:00,09:00,\n\
               2026-01-06,09:00,,1:30:00\n";
    let first = db::import_entries_csv(&mut conn, &profile, csv).expect("import");
    assert_eq!((first.imported, first.skipped), (1, 1));

    let again = db::import_entries_csv(&mut conn, &profile, csv).expect("re-import");
    assert_eq!((again.imported, again.skipped), (0, 2), "a second import bills nothing twice");

    assert!(db::import_entries_csv(&mut conn, &profile, "").is_err());
    assert!(db::import_entries_csv(&mut conn, &profile, "a,b,c\n1,2,3").is_err());
    assert!(db::import_entries_csv(&mut conn, &profile, "date,tag\n2026-01-01,x").is_err());
}

#[test]
fn csv_duration_accepts_colon_and_decimal_hours() {
    let mut conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let csv = "date,start,end\n2026-01-07,09:00,10:00\n";
    assert_eq!(db::import_entries_csv(&mut conn, &profile, csv).expect("ok").imported, 1);

    let mut conn2 = db::test_connection();
    let profile2 = db::active_profile_id(&conn2);
    let decimal = "date,start,duration\n2026-01-08,09:00,1.5\n";
    assert_eq!(db::import_entries_csv(&mut conn2, &profile2, decimal).expect("ok").imported, 1);
    let seconds: i64 = conn2
        .query_row("SELECT duration_sec FROM entries", [], |row| row.get(0))
        .expect("row");
    assert_eq!(seconds, 5_400);
}

// ---------------------------------------------------------------- backups

#[test]
fn backup_round_trip_keeps_every_agora() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    entry(&conn, "e1", &profile, None, None, "2026-01-01T09:00:00", Some("2026-01-01T10:00:00"), 3600, 1_234, 1);
    db::save_payment(&conn, &profile, "pay", &draft(None, 10.0)).expect("payment");

    let json = backup::export_json(&conn).expect("export");
    let mut target = db::test_connection();
    backup::import_json(&mut target, &json).expect("import");

    let amount: i64 = target
        .query_row("SELECT amount_agorot FROM entries WHERE id = 'e1'", [], |row| row.get(0))
        .expect("entry");
    let payment: i64 = target
        .query_row("SELECT amount_agorot FROM payments WHERE id = 'pay'", [], |row| row.get(0))
        .expect("payment");
    assert_eq!(amount, 1_234, "no float ever touches the stored amount");
    assert_eq!(payment, 1_000);
}

#[test]
fn a_schema_one_backup_in_shekels_is_scaled_on_import() {
    let mut conn = db::test_connection();
    let payload = serde_json::json!({
        "app": "WorkTime",
        "schema": 1,
        "data": {
            "profiles": [{"id": "p-old", "name": "old", "hourly_rate": 95.5, "currency": "ILS",
                          "color": "#7c9cff", "is_active": 1, "created_at": "2025-01-01T00:00:00"}],
            "clients": [],
            "projects": [],
            "entries": [{"id": "e-old", "profile_id": "p-old", "project_id": null, "client_id": null,
                         "description": "old", "started_at": "2025-01-01T09:00:00",
                         "ended_at": "2025-01-01T10:00:00", "duration_sec": 3600, "rate": 95.5,
                         "amount": 95.5, "billable": 1, "paid": 0, "created_at": "2025-01-01T00:00:00"}],
            "payments": [],
            "notifications": [],
            "settings": {}
        }
    });

    backup::import_json(&mut conn, &payload.to_string()).expect("import");

    let (rate, amount): (i64, i64) = conn
        .query_row("SELECT rate_agorot, amount_agorot FROM entries WHERE id = 'e-old'", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("entry");
    assert_eq!(rate, 9_550);
    assert_eq!(amount, 9_550);
}

// ---------------------------------------------------------------- the live database

#[test]
fn a_copy_of_the_live_database_is_v6_and_internally_consistent() {
    let path = match std::env::var("WORKTIME_DB_COPY") {
        Ok(path) => path,
        Err(_) => return, // nothing to inspect on a contributor machine or in CI
    };
    let conn = Connection::open(&path).expect("open the copy");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version");
    assert!(
        (6..=db::SCHEMA_VERSION).contains(&version),
        "a real database is at some schema this code knows how to read: {version}"
    );

    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity_check");
    assert_eq!(integrity, "ok");

    for (table, column) in [
        ("profiles", "hourly_rate_agorot"),
        ("clients", "hourly_rate_agorot"),
        ("projects", "budget_agorot"),
        ("entries", "amount_agorot"),
        ("payments", "amount_agorot"),
    ] {
        let declared: String = conn
            .query_row(
                &format!("SELECT type FROM pragma_table_info('{table}') WHERE name = '{column}'"),
                [],
                |row| row.get(0),
            )
            .unwrap_or_else(|_| panic!("{table}.{column} is missing"));
        assert_eq!(declared.to_uppercase(), "INTEGER", "{table}.{column}");
    }

    let bad_amounts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries
             WHERE amount_agorot <> (duration_sec * rate_agorot + 1800) / 3600",
            [],
            |row| row.get(0),
        )
        .expect("amount check");
    assert_eq!(bad_amounts, 0, "every stored amount matches its duration and rate");

    let orphan_notifications: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM notifications WHERE profile_id = '' OR profile_id IS NULL",
            [],
            |row| row.get(0),
        )
        .expect("notification check");
    assert_eq!(orphan_notifications, 0, "every notification has a profile");

    let negative: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE duration_sec < 0 OR paused_sec < 0
                  OR amount_agorot < 0",
            [],
            |row| row.get(0),
        )
        .expect("negative check");
    assert_eq!(negative, 0);

    let (entries, payments, clients, projects, profiles): (i64, i64, i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM entries), (SELECT COUNT(*) FROM payments),
                    (SELECT COUNT(*) FROM clients), (SELECT COUNT(*) FROM projects),
                    (SELECT COUNT(*) FROM profiles)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .expect("counts");
    println!(
        "live copy: schema v{version}, {entries} entries, {payments} payments, \
         {clients} clients, {projects} projects, {profiles} profiles"
    );

    // Opening through the app's own path must be a no-op on an already-current database.
    let scratch = std::env::temp_dir().join(format!("worktime-migrate-{}.db", std::process::id()));
    std::fs::copy(&path, &scratch).expect("copy for the migration run");
    // The app runs in WAL mode, so most of the data may live next to the file rather than
    // in it: a copy without the log would look empty and prove nothing.
    for suffix in ["-wal", "-shm"] {
        let from = format!("{path}{suffix}");
        if std::path::Path::new(&from).exists() {
            let _ = std::fs::copy(&from, format!("{}{suffix}", scratch.display()));
        }
    }
    let reopened = db::open(&scratch).expect("open through the app");
    let version_again: i64 = reopened
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version");
    let entries_again: i64 = reopened
        .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
        .expect("count");
    // Opening the installed data through the app's own path brings it up to this build.
    assert_eq!(
        version_again,
        db::SCHEMA_VERSION,
        "opening the live copy migrated it to the schema this build writes"
    );
    assert_eq!(entries_again, entries, "and lost no rows on the way");
    drop(reopened);
    let _ = std::fs::remove_file(&scratch);
    let _ = std::fs::remove_file(format!("{}-wal", scratch.display()));
    let _ = std::fs::remove_file(format!("{}-shm", scratch.display()));
}

// ------------------------------------------------------------- timezone storage

#[test]
fn a_legacy_wall_clock_stamp_is_read_as_the_instant_it_named() {
    let local = db::parse_local("2026-11-01T09:00:00").expect("legacy stamp");
    let utc = db::parse_local("2026-11-01T09:00:00Z").expect("utc stamp");
    let offset = (local - utc).num_hours().abs();
    assert!(
        (2..=3).contains(&offset),
        "the same wall clock should be the local offset away from UTC, got {offset}"
    );
}

#[test]
fn a_local_day_becomes_a_utc_range_that_contains_it() {
    let start = db::range_start("2026-11-29");
    let end = db::range_end("2026-11-29");
    assert!(start.ends_with('Z') && end.ends_with('Z'));
    assert!(start < end, "the range must not be empty");
    let inside = db::parse_local("2026-11-29T12:00:00Z").expect("stamp");
    let from = db::parse_local(&start).expect("start");
    let to = db::parse_local(&end).expect("end");
    assert!(from <= inside && inside <= to, "noon UTC is inside its own day");
}

// -------------------------------------------------------------------- expenses

#[test]
fn an_expense_counts_only_inside_its_own_range() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let draft = db::ExpenseDraft {
        project_id: None,
        client_id: None,
        category: "software",
        description: "Figma",
        amount: 123.45,
        spent_at: "2026-11-02T10:00:00",
    };
    let id = db::save_expense(&conn, &profile, None, &draft).expect("expense");

    let november = db::expense_total(
        &conn,
        &profile,
        &db::range_start("2026-11-01"),
        &db::range_end("2026-11-30"),
    );
    let december = db::expense_total(
        &conn,
        &profile,
        &db::range_start("2026-12-01"),
        &db::range_end("2026-12-31"),
    );
    assert_eq!(november, 12_345);
    assert_eq!(december, 0, "an expense does not leak into another month");

    db::delete_expense(&conn, &profile, &id).expect("delete");
    let after = db::expense_total(
        &conn,
        &profile,
        &db::range_start("2026-11-01"),
        &db::range_end("2026-11-30"),
    );
    assert_eq!(after, 0);
}

#[test]
fn an_expense_without_a_positive_amount_is_refused() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let draft = db::ExpenseDraft {
        project_id: None,
        client_id: None,
        category: "",
        description: "",
        amount: 0.0,
        spent_at: "2026-11-02T10:00:00",
    };
    assert!(db::save_expense(&conn, &profile, None, &draft).is_err());
}

// ------------------------------------------------------------------- currencies

#[test]
fn a_foreign_payment_keeps_its_currency_rate_and_converted_amount() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let draft = PaymentDraft {
        client_id: None,
        project_id: None,
        amount: 100.0,
        currency: "USD",
        rate_to_base: 3.7,
        method: "bank",
        note: "",
        paid_at: "2026-11-02T10:00:00",
        mark_entries_paid: false,
    };
    db::save_payment(&conn, &profile, "fx1", &draft).expect("payment");

    let (currency, rate, base, amount): (String, f64, i64, i64) = conn
        .query_row(
            "SELECT currency, rate_to_base, base_amount_agorot, amount_agorot
             FROM payments WHERE id = 'fx1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("payment row");
    assert_eq!(currency, "USD");
    assert_eq!(amount, 10_000, "the client's amount is kept as typed");
    assert_eq!(rate, 3.7);
    assert_eq!(base, 37_000, "totals add the converted amount");
}

#[test]
fn a_payment_without_a_rate_is_treated_as_the_profile_currency() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let draft = PaymentDraft {
        client_id: None,
        project_id: None,
        amount: 50.0,
        currency: "",
        rate_to_base: 0.0,
        method: "bank",
        note: "",
        paid_at: "2026-11-02T10:00:00",
        mark_entries_paid: false,
    };
    db::save_payment(&conn, &profile, "same", &draft).expect("payment");
    let (currency, base): (String, i64) = conn
        .query_row(
            "SELECT currency, base_amount_agorot FROM payments WHERE id = 'same'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("row");
    assert_eq!(currency, db::profile_currency(&conn, &profile));
    assert_eq!(base, 5_000);
}
