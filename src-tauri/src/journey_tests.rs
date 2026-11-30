//! A working day, replayed through the same code the screens call.
//!
//! The billing and time rules only ever fail on real sequences — an entry edited after a
//! payment, a timer paused over lunch, a client in another currency, a backup written and
//! read back — so these tests drive whole journeys instead of single functions.

use super::*;
use rusqlite::params;

fn add_client(
    conn: &Connection,
    profile: &str,
    id: &str,
    name: &str,
    rate_agorot: Option<i64>,
    currency: &str,
    currency_rate: f64,
) {
    conn.execute(
        "INSERT INTO clients (id, profile_id, name, contact, email, phone, address, notes,
            hourly_rate_agorot, archived, created_at, currency, currency_rate)
         VALUES (?1, ?2, ?3, '', '', '', '', '', ?4, 0, ?5, ?6, ?7)",
        params![id, profile, name, rate_agorot, db::now_str(), currency, currency_rate],
    )
    .expect("client");
}

fn add_project(
    conn: &Connection,
    profile: &str,
    id: &str,
    client_id: Option<&str>,
    name: &str,
    rate_agorot: Option<i64>,
    budget_agorot: Option<i64>,
) {
    conn.execute(
        "INSERT INTO projects (id, profile_id, client_id, name, description, status,
            hourly_rate_agorot, budget_agorot, color, archived, created_at)
         VALUES (?1, ?2, ?3, ?4, '', 'active', ?5, ?6, '#7c9cff', 0, ?7)",
        params![id, profile, client_id, name, rate_agorot, budget_agorot, db::now_str()],
    )
    .expect("project");
}

fn entry_input(
    started_at: &str,
    ended_at: &str,
    project_id: Option<&str>,
    description: &str,
) -> EntryInput {
    EntryInput {
        id: None,
        project_id: project_id.map(str::to_string),
        description: description.to_string(),
        tag: String::new(),
        started_at: started_at.to_string(),
        ended_at: ended_at.to_string(),
        billable: true,
        paid: false,
    }
}

/// How many seconds of work a client or project is still owed for.
fn unpaid_for(conn: &Connection, profile: &str, column: &str, id: &str) -> i64 {
    conn.query_row(
        &format!(
            "SELECT COALESCE(SUM(amount_agorot),0) FROM entries
             WHERE profile_id = ?1 AND {column} = ?2 AND billable = 1 AND paid = 0"
        ),
        params![profile, id],
        |row| row.get(0),
    )
    .expect("unpaid")
}

// ------------------------------------------------------------------ typing an entry by hand

#[test]
fn a_form_entry_typed_in_local_time_is_stored_in_utc_and_reads_back_the_same() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let mut input = entry_input("2026-11-29T09:00", "2026-11-29T10:30", None, "בדיקות");
    input.tag = "פיתוח".into();

    save_entry_into(&conn, &input).expect("save");

    let stored: String = conn
        .query_row("SELECT started_at FROM entries", [], |row| row.get(0))
        .expect("stamp");
    assert!(stored.ends_with('Z'), "stored as a UTC instant: {stored}");
    assert_eq!(
        stored,
        db::format_stamp(db::parse_local("2026-11-29T09:00").expect("parse")),
        "the instant matches the local time the form held"
    );

    // The journal screen asks for a local date range, not an instant.
    let from = db::range_start("2026-11-29");
    let to = db::range_end("2026-11-29");
    let page = entries_for(
        &conn,
        &profile,
        &EntryQuery {
            from: &from,
            to: &to,
            client_id: None,
            project_id: None,
            tag: None,
            search: None,
            limit: 500,
            offset: 0,
        },
    );
    assert_eq!(page.total, 1, "the entry lands on the day it was typed for");
    assert_eq!(page.entries[0].duration_sec, 90 * 60);
    assert_eq!(page.entries[0].tag, "פיתוח");
}

#[test]
fn a_day_at_the_office_prices_every_entry_from_the_project_rate() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    add_client(&conn, &profile, "c1", "לקוח", None, "", 1.0);
    add_project(&conn, &profile, "p1", Some("c1"), "אתר", Some(25_000), Some(300_000));

    save_entry_into(&conn, &entry_input("2026-11-29T09:00", "2026-11-29T11:00", Some("p1"), "בוקר"))
        .expect("morning");
    save_entry_into(&conn, &entry_input("2026-11-29T12:00", "2026-11-29T15:30", Some("p1"), "צהריים"))
        .expect("afternoon");

    let (seconds, amount, client_ids): (i64, i64, i64) = conn
        .query_row(
            "SELECT SUM(duration_sec), SUM(amount_agorot),
                    (SELECT COUNT(*) FROM entries WHERE client_id = 'c1')
             FROM entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("totals");
    assert_eq!(seconds, 5 * 3600 + 1800, "two hours plus three and a half");
    assert_eq!(amount, 13_750 * 10, "5.5 hours at 250/hour");
    assert_eq!(client_ids, 2, "both entries inherit the project's client");

    // Two entries, one page, and the totals above the page agree with it.
    let page = entries_for(
        &conn,
        &profile,
        &EntryQuery {
            from: &db::range_start("2026-11-29"),
            to: &db::range_end("2026-11-29"),
            client_id: None,
            project_id: None,
            tag: None,
            search: None,
            limit: 500,
            offset: 0,
        },
    );
    assert_eq!(page.total, 2);
    assert_eq!(page.total_seconds, seconds);
    assert_eq!(page.total_amount, 1_375.0);
}

#[test]
fn two_records_over_the_same_minutes_are_refused_and_the_first_one_survives() {
    let conn = db::test_connection();
    save_entry_into(&conn, &entry_input("2026-11-29T09:00", "2026-11-29T10:00", None, "ראשון"))
        .expect("first");

    let error = save_entry_into(&conn, &entry_input("2026-11-29T09:30", "2026-11-29T10:30", None, "שני"))
        .expect_err("an overlap must be refused");
    assert!(error.contains("חופף"), "a clear message comes back: {error}");

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 1, "nothing was written by the refused entry");
}

#[test]
fn an_entry_edited_to_a_later_time_moves_with_its_price() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    conn.execute(
        "UPDATE profiles SET hourly_rate_agorot = 20000 WHERE id = ?1",
        params![profile],
    )
    .expect("rate");

    save_entry_into(&conn, &entry_input("2026-11-29T09:00", "2026-11-29T10:00", None, "טעות"))
        .expect("save");
    let (id, amount): (String, i64) = conn
        .query_row("SELECT id, amount_agorot FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("row");
    assert_eq!(amount, 20_000, "an hour at 200 is 200 shekels");

    let mut edit = entry_input("2026-11-29T09:00", "2026-11-29T11:30", None, "מתוקן");
    edit.id = Some(id);
    save_entry_into(&conn, &edit).expect("edit");

    let (duration, amount): (i64, i64) = conn
        .query_row("SELECT duration_sec, amount_agorot FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("row");
    assert_eq!(duration, 9_000);
    assert_eq!(amount, 50_000, "2.5 hours at 200 is rewritten, not added");
}

// ------------------------------------------------------------------------------ the timer

#[test]
fn a_timer_paused_over_lunch_bills_only_the_time_that_was_worked() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    conn.execute(
        "UPDATE profiles SET hourly_rate_agorot = 10000 WHERE id = ?1",
        params![profile],
    )
    .expect("rate");

    begin_entry(&conn, None, Some("עבודה".into()), String::new(), None, false).expect("start");
    // The computer was on for an hour before lunch.
    conn.execute(
        "UPDATE entries SET started_at = ?1",
        params![db::format_stamp(db::now_utc() - chrono::Duration::seconds(3600))],
    )
    .expect("age the entry");

    assert_eq!(db::manual_pause(&conn, None), Some(3600), "frozen after an hour");
    // Lunch lasted fifteen minutes.
    conn.execute(
        "UPDATE entries SET paused_at = ?1",
        params![db::format_stamp(db::now_utc() - chrono::Duration::seconds(900))],
    )
    .expect("age the pause");

    let paused = db::manual_resume(&conn, None).expect("resume");
    assert_eq!(paused, 900, "the pause is recorded, not lost");

    let (worked, amount): (i64, i64) = conn
        .query_row("SELECT duration_sec, amount_agorot FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("row");
    assert_eq!(worked, 2_700, "an hour of work without the quarter hour of lunch");
    assert_eq!(amount, 7_500, "45 minutes at 100 an hour is 75 shekels");

    let closed = stop_active(&conn, None).expect("stop").expect("an entry was closed");
    assert_eq!(closed, 2_700);
}

#[test]
fn starting_a_second_timer_closes_the_first_one_instead_of_stacking() {
    let conn = db::test_connection();
    begin_entry(&conn, None, Some("ראשון".into()), String::new(), None, false).expect("first");
    conn.execute(
        "UPDATE entries SET started_at = ?1",
        params![db::format_stamp(db::now_utc() - chrono::Duration::seconds(600))],
    )
    .expect("age");

    begin_entry(&conn, None, Some("שני".into()), String::new(), None, false).expect("second");

    let (open, closed): (i64, i64) = conn
        .query_row(
            "SELECT SUM(ended_at IS NULL), SUM(ended_at IS NOT NULL) FROM entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("counts");
    assert_eq!((open, closed), (1, 1), "exactly one timer can run at a time");
}

// ---------------------------------------------------------------------------- the money

#[test]
fn a_dollar_payment_settles_oldest_first_and_only_what_it_covers() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    add_client(&conn, &profile, "c1", "חו״ל", Some(10_000), "USD", 3.7);
    add_project(&conn, &profile, "p1", Some("c1"), "פרויקט", None, None);

    save_entry_into(&conn, &entry_input("2026-11-01T09:00", "2026-11-01T12:00", Some("p1"), "ישן"))
        .expect("old"); // 300
    save_entry_into(&conn, &entry_input("2026-11-02T09:00", "2026-11-02T11:00", Some("p1"), "חדש"))
        .expect("new"); // 200
    assert_eq!(unpaid_for(&conn, &profile, "project_id", "p1"), 50_000);

    // 100 dollars at 3.7 is 370 shekels: it covers the 300 entry, 70 is left over.
    let draft = db::PaymentDraft {
        client_id: Some("c1"),
        project_id: Some("p1"),
        amount: 100.0,
        currency: "USD",
        rate_to_base: 3.7,
        method: "העברה",
        note: "",
        paid_at: "2026-11-03T10:00",
        mark_entries_paid: true,
    };
    let (settled, uncovered) = db::save_payment(&conn, &profile, "pay1", &draft).expect("payment");
    assert_eq!(settled, 30_000, "the oldest entry was paid in full");
    assert_eq!(uncovered, 7_000, "the rest of the payment is reported back");

    let (stored_currency, stored_base): (String, i64) = conn
        .query_row(
            "SELECT currency, base_amount_agorot FROM payments WHERE id = 'pay1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("payment");
    assert_eq!(stored_currency, "USD");
    assert_eq!(stored_base, 37_000, "the ledger keeps the converted amount");

    assert_eq!(
        unpaid_for(&conn, &profile, "project_id", "p1"),
        20_000,
        "only the second entry is still owed"
    );
}

#[test]
fn a_payment_typed_after_midnight_is_stored_at_the_same_instant_as_the_form_showed() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    let draft = db::PaymentDraft {
        client_id: None,
        project_id: None,
        amount: 500.0,
        currency: "",
        rate_to_base: 1.0,
        method: "",
        note: "",
        paid_at: "2026-11-03T00:30",
        mark_entries_paid: false,
    };
    db::save_payment(&conn, &profile, "pay1", &draft).expect("payment");

    let stored: String = conn
        .query_row("SELECT paid_at FROM payments WHERE id = 'pay1'", [], |row| {
            row.get(0)
        })
        .expect("paid_at");
    assert_eq!(
        stored,
        db::format_stamp(db::parse_local("2026-11-03T00:30").expect("parse")),
        "the ledger keeps the instant, not the wall clock on the form"
    );
    // The day filter in the reports works on stored stamps, so it can only agree if the
    // payment and the entries are written in the same zone.
    let from = db::range_start("2026-11-03");
    let to = db::range_end("2026-11-03");
    assert!(stored >= from && stored <= to, "00:30 belongs to its own day");
}

#[test]
fn editing_an_entry_back_to_unpaid_releases_the_payment_that_had_settled_it() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    add_client(&conn, &profile, "c1", "לקוח", Some(10_000), "", 1.0);
    conn.execute(
        "UPDATE profiles SET hourly_rate_agorot = 10000 WHERE id = ?1",
        params![profile],
    )
    .expect("rate");

    save_entry_into(&conn, &entry_input("2026-11-01T09:00", "2026-11-01T10:00", None, "עבודה"))
        .expect("save");
    let id: String = conn
        .query_row("SELECT id FROM entries", [], |row| row.get(0))
        .expect("id");

    let draft = db::PaymentDraft {
        client_id: Some("c1"),
        project_id: None,
        amount: 100.0,
        currency: "",
        rate_to_base: 1.0,
        method: "",
        note: "",
        paid_at: "2026-11-02T10:00",
        mark_entries_paid: true,
    };
    db::save_payment(&conn, &profile, "pay1", &draft).expect("payment");
    let paid: i64 = conn
        .query_row("SELECT paid FROM entries", [], |row| row.get(0))
        .expect("paid");
    assert_eq!(paid, 0, "the payment was for a client with no entries of its own");

    // The client has entries, and a payment that covers them.
    let draft = db::PaymentDraft {
        client_id: None,
        ..draft
    };
    let (settled, _) = db::save_payment(&conn, &profile, "pay1", &draft).expect("payment");
    assert_eq!(settled, 10_000);
    let link: Option<String> = conn
        .query_row("SELECT payment_id FROM entries", [], |row| row.get(0))
        .expect("link");
    assert_eq!(link.as_deref(), Some("pay1"));

    // The user corrects the entry and marks it unpaid again.
    let mut edit = entry_input("2026-11-01T09:00", "2026-11-01T10:00", None, "עבודה");
    edit.id = Some(id);
    edit.paid = false;
    save_entry_into(&conn, &edit).expect("edit");

    let (paid, link): (i64, Option<String>) = conn
        .query_row("SELECT paid, payment_id FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("row");
    assert_eq!(paid, 0);
    assert_eq!(link, None, "the entry no longer belongs to the old payment");
}

#[test]
fn an_expense_lowers_the_month_and_the_report_shows_profit() {
    let conn = db::test_connection();
    let profile = db::active_profile_id(&conn);
    conn.execute(
        "UPDATE profiles SET hourly_rate_agorot = 20000 WHERE id = ?1",
        params![profile],
    )
    .expect("rate");

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    save_entry_into(
        &conn,
        &entry_input(
            &format!("{today}T09:00"),
            &format!("{today}T13:00"),
            None,
            "חצי יום",
        ),
    )
    .expect("entry");

    let expense = db::ExpenseDraft {
        project_id: None,
        client_id: None,
        category: "ציוד",
        description: "כבל",
        amount: 120.0,
        spent_at: &format!("{today}T12:00"),
    };
    db::save_expense(&conn, &profile, None, &expense).expect("expense");

    let report = report_for(&conn, &today, &today);
    assert_eq!(report.total_earnings, 800.0, "four hours at 200");
    assert_eq!(report.total_expenses, 120.0);
    assert_eq!(report.profit, 680.0);

    assert_eq!(
        db::expense_total(&conn, &profile, &db::today_start(), &db::today_end()),
        12_000
    );
}

// ---------------------------------------------------------------------------- the backup

#[test]
fn a_backup_written_tonight_and_restored_tomorrow_keeps_every_number() {
    let source = db::test_connection();
    let profile = db::active_profile_id(&source);
    add_client(&source, &profile, "c1", "לקוח", Some(10_000), "USD", 3.7);
    add_project(&source, &profile, "p1", Some("c1"), "פרויקט", None, Some(500_000));
    save_entry_into(&source, &entry_input("2026-11-29T09:00", "2026-11-29T10:00", Some("p1"), "עבודה"))
        .expect("entry");
    let expense = db::ExpenseDraft {
        project_id: Some("p1"),
        client_id: Some("c1"),
        category: "נסיעות",
        description: "רכבת",
        amount: 45.5,
        spent_at: "2026-11-29T08:00",
    };
    db::save_expense(&source, &profile, None, &expense).expect("expense");
    let draft = db::PaymentDraft {
        client_id: Some("c1"),
        project_id: Some("p1"),
        amount: 50.0,
        currency: "USD",
        rate_to_base: 3.7,
        method: "",
        note: "",
        paid_at: "2026-11-29T20:00",
        mark_entries_paid: true,
    };
    db::save_payment(&source, &profile, "pay1", &draft).expect("payment");

    let json = crate::backup::export_json(&source).expect("export");

    let mut restored = db::test_connection();
    crate::backup::import_json(&mut restored, &json).expect("import");

    for query in [
        "SELECT COUNT(*) FROM entries",
        "SELECT COUNT(*) FROM payments",
        "SELECT COUNT(*) FROM expenses",
        "SELECT COUNT(*) FROM clients",
        "SELECT COUNT(*) FROM projects",
    ] {
        let (before, after): (i64, i64) = (
            source.query_row(query, [], |row| row.get(0)).expect("before"),
            restored.query_row(query, [], |row| row.get(0)).expect("after"),
        );
        assert_eq!(before, after, "{query}");
    }

    let original: (i64, i64) = source
        .query_row(
            "SELECT amount_agorot, duration_sec FROM entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("original");
    let copy: (i64, i64) = restored
        .query_row(
            "SELECT amount_agorot, duration_sec FROM entries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("copy");
    assert_eq!(original, copy, "money and time survive the trip");

    let base: i64 = restored
        .query_row("SELECT base_amount_agorot FROM payments", [], |row| row.get(0))
        .expect("base");
    assert_eq!(base, 18_500, "the converted amount is restored, not recomputed");

    let currency: String = restored
        .query_row("SELECT currency FROM clients WHERE id = 'c1'", [], |row| row.get(0))
        .expect("client currency");
    assert_eq!(currency, "USD", "the client's billing currency survives too");
}

// ------------------------------------------------------------ the database on this machine

/// The build installed here is one schema behind. Opening a copy of its database must move
/// it to the current schema without changing a single row's money or time.
#[test]
fn the_installed_database_upgrades_without_losing_anything() {
    let Ok(source) = std::env::var("WORKTIME_DB_COPY") else {
        return; // nothing to inspect on a machine that never ran the app
    };
    let dir = std::env::temp_dir().join(format!("worktime-upgrade-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let target = dir.join("upgraded.db");
    std::fs::copy(&source, &target).expect("copy the database");
    for suffix in ["-wal", "-shm"] {
        let from = format!("{source}{suffix}");
        if std::path::Path::new(&from).exists() {
            let _ = std::fs::copy(&from, dir.join(format!("upgraded.db{suffix}")));
        }
    }

    let before = Connection::open(&target).expect("open the copy");
    let before_version: i64 = before
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    let before_entries: Vec<(String, i64, i64)> = {
        let mut stmt = before
            .prepare("SELECT id, duration_sec, amount_agorot FROM entries ORDER BY id")
            .expect("prepare");
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("rows");
        rows.flatten().collect()
    };
    let before_settings: Vec<(String, String)> = {
        let mut stmt = before
            .prepare("SELECT key, value FROM settings ORDER BY key")
            .expect("prepare");
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("rows");
        rows.flatten().collect()
    };
    let before_profiles: i64 = before
        .query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))
        .expect("profiles");
    drop(before);

    let conn = db::open(&target).expect("the upgrade runs");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    assert_eq!(version, db::SCHEMA_VERSION, "the copy is now current");
    assert!(
        version > before_version,
        "the installed database really was older ({before_version} -> {version})"
    );

    let after_entries: Vec<(String, i64, i64)> = {
        let mut stmt = conn
            .prepare("SELECT id, duration_sec, amount_agorot FROM entries ORDER BY id")
            .expect("prepare");
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("rows");
        rows.flatten().collect()
    };
    assert_eq!(before_entries, after_entries, "every entry keeps its money and time");
    // The upgrade may seed a new default; it may never change or drop one the user has.
    for (key, value) in &before_settings {
        let after: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .expect("setting lookup");
        assert_eq!(after.as_ref(), Some(value), "the setting {key} survived");
    }
    assert_eq!(
        before_profiles,
        conn.query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get::<_, i64>(0))
            .expect("profiles"),
        "no profile was dropped"
    );

    // Old rows carried a local wall clock with no zone; they must now be instants.
    let naive: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE ended_at IS NOT NULL AND ended_at NOT LIKE '%Z'",
            [],
            |row| row.get(0),
        )
        .expect("stamp check");
    assert_eq!(naive, 0, "every closed entry got a UTC stamp");

    // And the app can actually read it: the journal and the report work on the upgraded file.
    let profile = db::active_profile_id(&conn);
    let page = entries_for(
        &conn,
        &profile,
        &EntryQuery {
            from: &db::add_days(&chrono::Local::now().format("%Y-%m-%d").to_string(), -365),
            to: &db::range_end(&chrono::Local::now().format("%Y-%m-%d").to_string()),
            client_id: None,
            project_id: None,
            tag: None,
            search: None,
            limit: 500,
            offset: 0,
        },
    );
    assert_eq!(page.total as usize, after_entries.len());

    let _ = std::fs::remove_dir_all(&dir);
}
