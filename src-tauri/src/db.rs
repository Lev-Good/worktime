use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

/// The schema version this build writes. Every database — brand new or years old — reaches
/// it by running the same steps, so a fresh install and an upgrade end up identical and the
/// upgrade path is exercised by every test run.
pub const SCHEMA_VERSION: i64 = 11;

/// Minutes without keyboard or mouse input after which a running timer stops charging,
/// until the user is back. `0` turns the idle pause off.
pub const DEFAULT_IDLE_PAUSE_MINUTES: i64 = 15;

pub const DEFAULT_SETTINGS: &[(&str, &str)] = &[
    ("theme", "dark"),
    ("currency", "ILS"),
    ("workdayHours", "8.5"),
    ("dailyGoalHours", "8"),
    ("workStart", "09:00"),
    ("workEnd", "18:00"),
    ("idleReminderMinutes", "45"),
    ("idlePauseMinutes", "15"),
    ("notificationsEnabled", "true"),
    ("roundingMinutes", "0"),
    // Billing policy: a minimum for short entries, and what a night or weekend hour is worth.
    ("billingMinimumMinutes", "0"),
    ("billingNightFrom", "22:00"),
    ("billingNightTo", "06:00"),
    ("billingNightMultiplier", "1"),
    ("billingWeekendMultiplier", "1"),
    // How many timers may run at once. 1 keeps the classic behaviour.
    ("maxParallelTimers", "2"),
    ("autoStopHours", "12"),
    ("floatingEnabled", "false"),
    ("floatingSeconds", "true"),
    ("floatingOpacity", "0.94"),
    ("floatingAlwaysOnTop", "true"),
    ("floatingCompact", "false"),
    ("trayShowTimer", "true"),
    ("autostart", "false"),
    ("autoCheckUpdates", "true"),
    ("updateRepo", "Lev-Good/worktime"),
    ("backupEnabled", "false"),
    ("backupIntervalHours", "24"),
    // How many automatic backups to keep before the oldest is removed.
    ("backupKeep", "10"),
    ("gdriveClientId", ""),
    ("gdriveClientSecret", ""),
    ("gdriveFolderId", ""),
    ("gdriveAccount", ""),
    ("lastBackupAt", ""),
    ("lastUpdateCheck", ""),
    // The app lock. Only a hash is stored; the hint is written by the user.
    ("passwordEnabled", "false"),
    ("passwordHash", ""),
    ("passwordHint", ""),
    ("billableDefault", "true"),
    ("firstRun", "true"),
    // A global shortcut makes the timer reachable from any window, which is the whole point
    // of a tray app. `true` here means "registered at startup", not "remembered enabled".
    ("globalHotkeyEnabled", "true"),
    // Warn once when a timer has been running this many hours with nobody stopping it.
    ("longTimerHours", "5"),
    // Invoice details. Empty means the printed invoice simply omits the line.
    ("businessName", ""),
    ("businessTaxId", ""),
    ("businessAddress", ""),
    ("businessPhone", ""),
    ("invoiceNote", ""),
    ("vatRate", "0"),
    ("workTypes", "פיתוח,פגישות,אדמין,תמיכה"),
];

/// The current moment in UTC, which is what every stored timestamp is.
///
/// Storing UTC instead of a local wall-clock reading is what keeps a record honest across a
/// daylight-saving switch and across a move to another timezone: the instant is the instant,
/// and only the display is local.
pub fn now_utc() -> NaiveDateTime {
    Utc::now().naive_utc()
}

/// The one timestamp format the database uses: UTC, seconds, trailing `Z`. It is fixed-width
/// and sorts correctly as a string, which every range query relies on.
pub fn format_stamp(at: NaiveDateTime) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn now_str() -> String {
    format_stamp(now_utc())
}

/// A local wall-clock reading as the UTC instant it names.
fn local_to_utc(local: NaiveDateTime) -> NaiveDateTime {
    Local
        .from_local_datetime(&local)
        .single()
        .or_else(|| Local.from_local_datetime(&local).earliest())
        .map(|at| at.naive_utc())
        .unwrap_or(local)
}

fn utc_start_of(date: NaiveDate) -> String {
    crate::core::day_window(date).0
}

fn utc_end_of(date: NaiveDate) -> String {
    crate::core::day_window(date).1
}

pub fn today_start() -> String {
    utc_start_of(Local::now().date_naive())
}

pub fn today_end() -> String {
    utc_end_of(Local::now().date_naive())
}

fn week_start_date_naive() -> NaiveDate {
    let now = Local::now();
    now.date_naive() - Duration::days(now.weekday().num_days_from_sunday() as i64)
}

/// The first moment of the local week (Sunday) as a UTC instant.
pub fn week_start() -> String {
    utc_start_of(week_start_date_naive())
}

/// The local date the week starts on, for the day strip in the dashboard.
pub fn week_start_date() -> String {
    week_start_date_naive().format("%Y-%m-%d").to_string()
}

/// Where today sits in its month: the day number (from 1) and how many days the month has.
/// The budget forecast divides by these, so a projection is "per calendar day", not "per
/// logged-in day".
pub fn month_progress() -> (u32, u32) {
    let now = Local::now();
    let (year, month) = if now.month() == 12 {
        (now.year() + 1, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    let first_next = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(now.date_naive());
    let days = (first_next - Duration::days(1)).day();
    (now.day(), days)
}

pub fn month_start() -> String {
    let now = Local::now();
    utc_start_of(NaiveDate::from_ymd_opt(now.year(), now.month(), 1).unwrap_or(now.date_naive()))
}

/// A local date (`2026-11-29`) as the UTC instant its first second begins at.
pub fn range_start(date: &str) -> String {
    match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(day) => utc_start_of(day),
        Err(_) => date.to_string(),
    }
}

/// A local date as the UTC instant its last second ends at.
pub fn range_end(date: &str) -> String {
    match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(day) => utc_end_of(day),
        Err(_) => date.to_string(),
    }
}

pub fn add_days(date: &str, days: i64) -> String {
    let d = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .unwrap_or_else(|_| Local::now().date_naive());
    (d + Duration::days(days)).format("%Y-%m-%d").to_string()
}

/// Parses a stored timestamp into the UTC instant it names.
///
/// Rows written before version 7 hold a local wall-clock reading without a suffix; those are
/// read as local time so an old database keeps its meaning after the upgrade.
pub fn parse_local(value: &str) -> Option<NaiveDateTime> {
    let raw = value.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(at) = DateTime::parse_from_rfc3339(raw) {
        return Some(at.naive_utc());
    }
    let as_utc = raw.ends_with('Z');
    let body = raw.trim_end_matches('Z');
    for format in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(body, format) {
            return Some(if as_utc { naive } else { local_to_utc(naive) });
        }
    }
    None
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=4000;",
    )?;
    migrate(&conn)?;
    seed(&conn)?;
    Ok(conn)
}

/// Money is stored as whole agorot (1/100 of a shekel) in `INTEGER` columns, so adding
/// amounts is exact integer arithmetic instead of binary fractions that drift.
///
/// Shekels to agorot, rounding halves away from zero: 12.345 becomes 1235.
pub fn to_agorot(shekels: f64) -> i64 {
    if !shekels.is_finite() {
        return 0;
    }
    (shekels * 100.0).round() as i64
}

/// Agorot back to shekels, for the JSON boundary and display only.
pub fn to_shekels(agorot: i64) -> f64 {
    agorot as f64 / 100.0
}

/// Billable amount in agorot for `seconds` at `rate_agorot` per hour, rounded to the agora.
///
/// The multiplication is done in `i128`, so neither a long entry nor a high rate can
/// overflow the intermediate value, and the rounding is the same half-up rule as `to_agorot`.
pub fn amount_agorot(seconds: i64, rate_agorot: i64) -> i64 {
    if seconds <= 0 || rate_agorot <= 0 {
        return 0;
    }
    let numerator = seconds as i128 * rate_agorot as i128;
    ((numerator + 1800) / 3600) as i64
}

/// Seconds actually worked: the clock time minus the parts the machine was asleep or the
/// user was away. Never negative.
pub fn worked_seconds(elapsed_sec: i64, paused_sec: i64) -> i64 {
    (elapsed_sec.max(0) - paused_sec.max(0)).max(0)
}

/// `HH:MM` as minutes from midnight, with a fallback for a setting that was typed wrong.
fn clock_minutes(value: &str, fallback: u32) -> u32 {
    let mut parts = value.trim().split(':');
    let hours: u32 = match parts.next().and_then(|v| v.trim().parse().ok()) {
        Some(hours) if hours < 24 => hours,
        _ => return fallback,
    };
    let minutes: u32 = parts
        .next()
        .and_then(|v| v.trim().parse().ok())
        .filter(|minutes| *minutes < 60)
        .unwrap_or(0);
    hours * 60 + minutes
}

/// The billing policy the settings currently describe.
pub fn billing_rules(conn: &Connection) -> crate::core::BillingRules {
    crate::core::BillingRules {
        rounding_minutes: setting_i64(conn, "roundingMinutes", 0),
        minimum_minutes: setting_i64(conn, "billingMinimumMinutes", 0),
        night_from: clock_minutes(&setting_or(conn, "billingNightFrom", "22:00"), 22 * 60),
        night_to: clock_minutes(&setting_or(conn, "billingNightTo", "06:00"), 6 * 60),
        night_multiplier: setting_f64(conn, "billingNightMultiplier", 1.0),
        weekend_multiplier: setting_f64(conn, "billingWeekendMultiplier", 1.0),
    }
}

/// What `worked` seconds of `started_at..ended_at` are worth under the current policy.
///
/// The stored stamps are UTC, and the policy speaks about local nights and weekends, so the
/// two are converted here, in one place. An unreadable stamp falls back to plain arithmetic.
pub fn price_amount(
    conn: &Connection,
    started_at: &str,
    ended_at: &str,
    worked: i64,
    rate_agorot: i64,
) -> i64 {
    let rules = billing_rules(conn);
    let local = |stamp: &str| {
        parse_local(stamp).map(|at| Local.from_utc_datetime(&at).naive_local())
    };
    match (local(started_at), local(ended_at)) {
        (Some(started), Some(ended)) => {
            crate::core::billable_amount(worked, started, ended, rate_agorot, &rules)
        }
        _ => amount_agorot(worked, rate_agorot),
    }
}

/// Rounds a duration up to the nearest whole `rounding_minutes` step.
/// `0` (or any non-positive value) leaves the duration unchanged.
///
/// The pricing path goes through `core::round_up_seconds`; this stays as the database-side
/// spelling of the same rule, which its own tests pin down.
#[allow(dead_code)]
pub fn round_seconds(seconds: i64, rounding_minutes: i64) -> i64 {
    let step = rounding_minutes * 60;
    if step <= 0 {
        return seconds;
    }
    ((seconds + step - 1) / step) * step
}

/// The column names of a table, in the order they were created. Used by the trash helpers so
/// a row is copied column-for-column without listing the schema twice.
fn table_columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut columns = Vec::new();
    if let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) {
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) {
            columns = rows.flatten().collect();
        }
    }
    columns
}

/// Moves a row out of the live table and into its `_trash` counterpart.
///
/// Deleting by moving means every existing query keeps working untouched: a deleted entry is
/// simply not in `entries` any more, while the exact row — id, amounts, payment link — waits
/// in `entries_trash` for an undo.
pub fn archive_row(conn: &Connection, table: &str, id: &str) -> Result<(), String> {
    let columns = table_columns(conn, table);
    let listed = columns.join(", ");
    let trash = format!("{table}_trash");
    let moved = conn
        .execute(
            &format!(
                "INSERT INTO {trash} ({listed}, deleted_at) SELECT {listed}, ?1 FROM {table} WHERE id = ?2"
            ),
            params![now_str(), id],
        )
        .map_err(|e| e.to_string())?;
    if moved == 0 {
        return Err("הרשומה לא נמצאה".into());
    }
    conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Puts an archived row back exactly as it was, id included, so undo is not a re-creation
/// that loses its rate, its amount or whether it was already paid.
pub fn restore_row(conn: &Connection, table: &str, id: &str) -> Result<(), String> {
    let columns = table_columns(conn, table);
    let listed = columns.join(", ");
    let trash = format!("{table}_trash");
    let moved = conn
        .execute(
            &format!("INSERT INTO {table} ({listed}) SELECT {listed} FROM {trash} WHERE id = ?1"),
            params![id],
        )
        .map_err(|e| e.to_string())?;
    if moved == 0 {
        return Err("אין רשומה לשחזר".into());
    }
    conn.execute(&format!("DELETE FROM {trash} WHERE id = ?1"), params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Restores a payment and re-applies it to the entries it can cover, so the debt and the
/// ledger agree again after an undo.
pub fn restore_payment(conn: &Connection, id: &str) -> Result<(), String> {
    restore_row(conn, "payments", id)?;
    let row: Option<(String, Option<String>, Option<String>, i64)> = conn
        .query_row(
            "SELECT profile_id, client_id, project_id, base_amount_agorot FROM payments
             WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((profile_id, client_id, project_id, amount)) = row {
        conn.execute(
            "UPDATE entries SET paid = 0, payment_id = NULL WHERE payment_id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        settle_entries(
            conn,
            &profile_id,
            id,
            client_id.as_deref(),
            project_id.as_deref(),
            amount,
        )?;
    }
    Ok(())
}

fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn set_schema_version(conn: &Connection, version: i64) -> rusqlite::Result<()> {
    conn.execute_batch(&format!("PRAGMA user_version = {version}"))
}

/// Brings any database up to `SCHEMA_VERSION`, one numbered step at a time.
///
/// A version 0 database may be empty (a new install) or full of old rows (an install from
/// before versions were recorded); step 1 creates the original tables with
/// `CREATE TABLE IF NOT EXISTS`, so it is a no-op for an existing database, and steps 2 to 4
/// then convert and extend whatever was already there.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let mut version = schema_version(conn)?;
    while version < SCHEMA_VERSION {
        match version {
            0 => create_initial_schema(conn)?,
            1 => upgrade_money_to_agorot(conn)?,
            2 => add_paused_seconds(conn)?,
            3 => add_notification_profiles(conn)?,
            4 => add_entry_payment_link(conn)?,
            5 => add_entry_work_type_and_pause(conn)?,
            6 => to_utc_timestamps(conn)?,
            7 => add_expenses(conn)?,
            8 => add_currency_columns(conn)?,
            9 => add_trash_tables(conn)?,
            10 => add_query_indexes(conn)?,
            // A version this build does not know cannot be migrated forward safely.
            _ => return Err(rusqlite::Error::InvalidQuery),
        }
        version += 1;
        set_schema_version(conn, version)?;
    }
    Ok(())
}

/// Version 1: the original schema, with money as `REAL` shekels.
fn create_initial_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS profiles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            hourly_rate REAL NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'ILS',
            color TEXT NOT NULL DEFAULT '#7c9cff',
            is_active INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS clients (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL,
            contact TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL DEFAULT '',
            phone TEXT NOT NULL DEFAULT '',
            address TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            hourly_rate REAL,
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            client_id TEXT,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'active',
            hourly_rate REAL,
            budget REAL,
            color TEXT NOT NULL DEFAULT '#7c9cff',
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS entries (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            project_id TEXT,
            client_id TEXT,
            description TEXT NOT NULL DEFAULT '',
            started_at TEXT NOT NULL,
            ended_at TEXT,
            duration_sec INTEGER NOT NULL DEFAULT 0,
            rate REAL NOT NULL DEFAULT 0,
            amount REAL NOT NULL DEFAULT 0,
            billable INTEGER NOT NULL DEFAULT 1,
            paid INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS payments (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            client_id TEXT,
            project_id TEXT,
            amount REAL NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'ILS',
            method TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            paid_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS notifications (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            body TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL DEFAULT 'info',
            created_at TEXT NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_entries_started ON entries(started_at);
        CREATE INDEX IF NOT EXISTS idx_entries_profile ON entries(profile_id, started_at);
        CREATE INDEX IF NOT EXISTS idx_entries_project ON entries(project_id);
        CREATE INDEX IF NOT EXISTS idx_payments_paid_at ON payments(paid_at);
        "#,
    )
}

/// Version 2: money moves from `REAL` shekels to `INTEGER` agorot.
///
/// Each table is rebuilt rather than patched, because `ALTER TABLE` cannot change a column's
/// type or affinity: a rebuilt table declares the money columns `INTEGER`, so SQLite stores
/// and returns whole numbers. Existing values are multiplied by 100 and rounded, which is
/// exact for every amount the app could have written (it always rounded to cents itself).
fn upgrade_money_to_agorot(conn: &Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        r#"
        CREATE TABLE profiles_v2 (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            hourly_rate_agorot INTEGER NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'ILS',
            color TEXT NOT NULL DEFAULT '#7c9cff',
            is_active INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        INSERT INTO profiles_v2 (id, name, hourly_rate_agorot, currency, color, is_active, created_at)
            SELECT id, name, CAST(ROUND(hourly_rate * 100) AS INTEGER), currency, color,
                   is_active, created_at
            FROM profiles;
        DROP TABLE profiles;
        ALTER TABLE profiles_v2 RENAME TO profiles;

        CREATE TABLE clients_v2 (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL,
            contact TEXT NOT NULL DEFAULT '',
            email TEXT NOT NULL DEFAULT '',
            phone TEXT NOT NULL DEFAULT '',
            address TEXT NOT NULL DEFAULT '',
            notes TEXT NOT NULL DEFAULT '',
            hourly_rate_agorot INTEGER,
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        INSERT INTO clients_v2 (id, profile_id, name, contact, email, phone, address, notes,
                hourly_rate_agorot, archived, created_at)
            SELECT id, profile_id, name, contact, email, phone, address, notes,
                   CASE WHEN hourly_rate IS NULL THEN NULL
                        ELSE CAST(ROUND(hourly_rate * 100) AS INTEGER) END,
                   archived, created_at
            FROM clients;
        DROP TABLE clients;
        ALTER TABLE clients_v2 RENAME TO clients;

        CREATE TABLE projects_v2 (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            client_id TEXT,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'active',
            hourly_rate_agorot INTEGER,
            budget_agorot INTEGER,
            color TEXT NOT NULL DEFAULT '#7c9cff',
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        INSERT INTO projects_v2 (id, profile_id, client_id, name, description, status,
                hourly_rate_agorot, budget_agorot, color, archived, created_at)
            SELECT id, profile_id, client_id, name, description, status,
                   CASE WHEN hourly_rate IS NULL THEN NULL
                        ELSE CAST(ROUND(hourly_rate * 100) AS INTEGER) END,
                   CASE WHEN budget IS NULL THEN NULL
                        ELSE CAST(ROUND(budget * 100) AS INTEGER) END,
                   color, archived, created_at
            FROM projects;
        DROP TABLE projects;
        ALTER TABLE projects_v2 RENAME TO projects;

        CREATE TABLE entries_v2 (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            project_id TEXT,
            client_id TEXT,
            description TEXT NOT NULL DEFAULT '',
            started_at TEXT NOT NULL,
            ended_at TEXT,
            duration_sec INTEGER NOT NULL DEFAULT 0,
            rate_agorot INTEGER NOT NULL DEFAULT 0,
            amount_agorot INTEGER NOT NULL DEFAULT 0,
            billable INTEGER NOT NULL DEFAULT 1,
            paid INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        INSERT INTO entries_v2 (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
            SELECT id, profile_id, project_id, client_id, description, started_at, ended_at,
                   duration_sec,
                   CAST(ROUND(rate * 100) AS INTEGER),
                   CAST(ROUND(amount * 100) AS INTEGER),
                   billable, paid, created_at
            FROM entries;
        DROP TABLE entries;
        ALTER TABLE entries_v2 RENAME TO entries;

        CREATE TABLE payments_v2 (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            client_id TEXT,
            project_id TEXT,
            amount_agorot INTEGER NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'ILS',
            method TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            paid_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        INSERT INTO payments_v2 (id, profile_id, client_id, project_id, amount_agorot, currency,
                method, note, paid_at, created_at)
            SELECT id, profile_id, client_id, project_id,
                   CAST(ROUND(amount * 100) AS INTEGER),
                   currency, method, note, paid_at, created_at
            FROM payments;
        DROP TABLE payments;
        ALTER TABLE payments_v2 RENAME TO payments;

        CREATE INDEX IF NOT EXISTS idx_entries_started ON entries(started_at);
        CREATE INDEX IF NOT EXISTS idx_entries_profile ON entries(profile_id, started_at);
        CREATE INDEX IF NOT EXISTS idx_entries_project ON entries(project_id);
        CREATE INDEX IF NOT EXISTS idx_payments_paid_at ON payments(paid_at);
        "#,
    )?;
    tx.commit()
}

/// Version 3: how much of an entry the machine was asleep or the user was away.
fn add_paused_seconds(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "ALTER TABLE entries ADD COLUMN paused_sec INTEGER NOT NULL DEFAULT 0",
        [],
    )?;
    Ok(())
}

/// Version 4: a notification belongs to the profile that received it, so the centre shows the
/// reminders of one business instead of mixing work and freelance.
fn add_notification_profiles(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "ALTER TABLE notifications ADD COLUMN profile_id TEXT NOT NULL DEFAULT ''",
        [],
    )?;
    // Everything written before this version came from whichever profile was active then.
    // A database with no profile at all has nothing to attribute the rows to, and they stay
    // unowned rather than being lost.
    conn.execute(
        "UPDATE notifications SET profile_id = COALESCE(
             (SELECT id FROM profiles WHERE is_active = 1 LIMIT 1), '')
         WHERE profile_id = ''",
        [],
    )?;
    Ok(())
}

/// Version 5: which payment marked an entry as paid, so deleting or editing that payment
/// can release exactly the entries it settled instead of guessing.
fn add_entry_payment_link(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("ALTER TABLE entries ADD COLUMN payment_id TEXT", [])?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_entries_payment ON entries(payment_id)",
        [],
    )?;
    Ok(())
}

/// Version 6: a free-form work type (tag) per entry, and the moment a manual pause began.
///
/// `paused_sec` already existed for machine-idle time. `paused_at` is what makes a pause
/// look like a running-but-frozen timer instead of a stopped one, and it keeps the frozen
/// duration honest when the pause is resumed or the entry is stopped.
fn add_entry_work_type_and_pause(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "ALTER TABLE entries ADD COLUMN tag TEXT NOT NULL DEFAULT ''",
        [],
    )?;
    conn.execute("ALTER TABLE entries ADD COLUMN paused_at TEXT", [])?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_entries_tag ON entries(profile_id, tag)",
        [],
    )?;
    Ok(())
}

/// Version 7: every stored timestamp becomes a UTC instant with a trailing `Z`.
///
/// The rows written before this version are local wall-clock readings. They are re-read as
/// local time in this machine's zone and written back as the UTC instant they named, so an
/// entry that said "09:00" still happened at nine in the morning.
fn to_utc_timestamps(conn: &Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (table, column) in [
        ("profiles", "created_at"),
        ("clients", "created_at"),
        ("projects", "created_at"),
        ("entries", "started_at"),
        ("entries", "ended_at"),
        ("entries", "paused_at"),
        ("entries", "created_at"),
        ("payments", "paid_at"),
        ("payments", "created_at"),
        ("notifications", "created_at"),
    ] {
        let mut stmt = tx.prepare(&format!(
            "SELECT rowid, {column} FROM {table} WHERE {column} IS NOT NULL"
        ))?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .flatten()
            .collect();
        drop(stmt);
        for (rowid, value) in rows {
            if value.trim().is_empty() || value.ends_with('Z') || value.contains('+') {
                continue;
            }
            if let Ok(naive) = NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S") {
                tx.execute(
                    &format!("UPDATE {table} SET {column} = ?1 WHERE rowid = ?2"),
                    params![format_stamp(local_to_utc(naive)), rowid],
                )?;
            }
        }
    }
    tx.commit()
}

/// Version 8: expenses, so the app can show profit and not only income.
fn add_expenses(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS expenses (
            id TEXT PRIMARY KEY,
            profile_id TEXT NOT NULL DEFAULT '',
            project_id TEXT,
            client_id TEXT,
            category TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            amount_agorot INTEGER NOT NULL DEFAULT 0,
            spent_at TEXT NOT NULL,
            billable INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_expenses_profile_date ON expenses(profile_id, spent_at);
        "#,
    )
}

/// Version 9: a client can bill in its own currency, and a payment remembers the rate it was
/// recorded at so a later rate change cannot rewrite an old total.
fn add_currency_columns(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "ALTER TABLE clients ADD COLUMN currency TEXT NOT NULL DEFAULT ''",
        [],
    )?;
    conn.execute(
        "ALTER TABLE clients ADD COLUMN currency_rate REAL NOT NULL DEFAULT 1",
        [],
    )?;
    conn.execute(
        "ALTER TABLE payments ADD COLUMN rate_to_base REAL NOT NULL DEFAULT 1",
        [],
    )?;
    conn.execute(
        "ALTER TABLE payments ADD COLUMN base_amount_agorot INTEGER NOT NULL DEFAULT 0",
        [],
    )?;
    // Every payment recorded before this version was already in the profile's currency.
    conn.execute(
        "UPDATE payments SET base_amount_agorot = amount_agorot WHERE base_amount_agorot = 0",
        [],
    )?;
    Ok(())
}

/// Version 10: deleted rows are moved aside instead of vanishing, so an accidental delete can
/// be undone from the same screen that made it.
fn add_trash_tables(conn: &Connection) -> rusqlite::Result<()> {
    for table in ["entries", "payments", "expenses"] {
        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS {table}_trash AS SELECT * FROM {table} WHERE 0;
             ALTER TABLE {table}_trash ADD COLUMN deleted_at TEXT NOT NULL DEFAULT '';"
        ))?;
    }
    Ok(())
}

/// Version 11: the indexes the journal, the dashboard and the reports actually read by.
///
/// Without them a range query walks every entry ever recorded; with them it walks only the
/// range. They cost a few hundred kilobytes and a little insert time, and they are what keeps
/// the screens fast when a profile holds twenty thousand rows instead of four.
fn add_query_indexes(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_entries_profile_started
             ON entries(profile_id, started_at);
         CREATE INDEX IF NOT EXISTS idx_entries_profile_open
             ON entries(profile_id, ended_at);
         CREATE INDEX IF NOT EXISTS idx_entries_client
             ON entries(client_id);
         CREATE INDEX IF NOT EXISTS idx_entries_project
             ON entries(project_id);
         CREATE INDEX IF NOT EXISTS idx_entries_payment
             ON entries(payment_id);
         CREATE INDEX IF NOT EXISTS idx_payments_profile_paid
             ON payments(profile_id, paid_at);
         CREATE INDEX IF NOT EXISTS idx_expenses_profile_spent
             ON expenses(profile_id, spent_at);
         CREATE INDEX IF NOT EXISTS idx_notifications_profile_created
             ON notifications(profile_id, created_at);",
    )
}

fn seed(conn: &Connection) -> rusqlite::Result<()> {
    for (key, value) in DEFAULT_SETTINGS {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
            params![key, value],
        )?;
    }

    let count: i64 = conn.query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))?;
    if count == 0 {
        let id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO profiles (id, name, hourly_rate_agorot, currency, color, is_active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
            params![id, "עבודה", 0_i64, "ILS", "#7c9cff", now_str()],
        )?;
    }
    Ok(())
}

pub fn setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn setting_or(conn: &Connection, key: &str, fallback: &str) -> String {
    setting(conn, key).unwrap_or_else(|| fallback.to_string())
}

pub fn setting_f64(conn: &Connection, key: &str, fallback: f64) -> f64 {
    setting(conn, key)
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(fallback)
}

pub fn setting_i64(conn: &Connection, key: &str, fallback: i64) -> i64 {
    setting(conn, key)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(fallback)
}

pub fn setting_bool(conn: &Connection, key: &str, fallback: bool) -> bool {
    setting(conn, key)
        .map(|v| v == "true" || v == "1")
        .unwrap_or(fallback)
}

/// The currency of a profile, falling back to the global setting for a profile that has
/// none. Money belongs to the profile, not to the machine: two businesses can bill in two
/// currencies.
pub fn profile_currency(conn: &Connection, profile_id: &str) -> String {
    conn.query_row(
        "SELECT currency FROM profiles WHERE id = ?1",
        params![profile_id],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .map(|currency| currency.trim().to_string())
    .filter(|currency| !currency.is_empty())
    .unwrap_or_else(|| setting_or(conn, "currency", "ILS"))
}

pub fn all_settings(conn: &Connection) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = DEFAULT_SETTINGS
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM settings") {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                map.insert(row.0, row.1);
            }
        }
    }
    map
}

pub fn active_profile_id(conn: &Connection) -> String {
    if let Ok(id) = conn.query_row(
        "SELECT id FROM profiles WHERE is_active = 1 LIMIT 1",
        [],
        |row| row.get::<_, String>(0),
    ) {
        return id;
    }
    if let Ok(id) = conn.query_row("SELECT id FROM profiles LIMIT 1", [], |row| {
        row.get::<_, String>(0)
    }) {
        let _ = conn.execute("UPDATE profiles SET is_active = 1 WHERE id = ?1", params![id]);
        return id;
    }
    String::new()
}

/// Recomputes the duration of the running entry so every aggregate query stays
/// a plain SUM over stored columns.
pub fn sync_active_entry(conn: &Connection) {
    let mut open: Vec<(String, i64, String, i64, Option<String>)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, rate_agorot, started_at, paused_sec, paused_at FROM entries
         WHERE ended_at IS NULL",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        }) {
            open = rows.flatten().collect();
        }
    }

    for (id, rate_agorot, started_at, paused, paused_at) in open {
        // A manual pause freezes the clock where it stopped; the resume adds the whole gap
        // to `paused_sec`, so nothing is charged for it.
        if paused_at.is_some() {
            continue;
        }
        let elapsed = parse_local(&started_at)
            .map(|start| (now_utc() - start).num_seconds().max(0))
            .unwrap_or(0);
        // Suspended or idle time is kept out of the clock, not just out of the price: the
        // duration the user sees is the time actually worked.
        let worked = worked_seconds(elapsed, paused);
        // The amount is priced the way stopping will price it — rounding, minimum and the
        // night/weekend premiums included — so the number the user watches does not jump.
        let amount = price_amount(conn, &started_at, &now_str(), worked, rate_agorot);
        let _ = conn.execute(
            "UPDATE entries SET duration_sec = ?1, amount_agorot = ?2 WHERE id = ?3",
            params![worked, amount, id],
        );
    }
}

/// Keeps `seconds` of the running entry out of the bill: the machine was suspended, or the
/// user was away longer than allowed. Returns the new total of paused seconds, or `None`
/// when no timer is running.
pub fn pause_active_entry(conn: &Connection, id: Option<&str>, seconds: i64) -> Option<i64> {
    if seconds <= 0 {
        return None;
    }
    let active: Option<(String, i64)> = conn
        .query_row(
            "SELECT id, paused_sec FROM entries WHERE ended_at IS NULL AND paused_at IS NULL
               AND (?1 IS NULL OR id = ?1)
             ORDER BY started_at DESC LIMIT 1",
            params![id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()
        .ok()
        .flatten();

    let (id, paused) = active?;
    let paused = paused + seconds;
    conn.execute(
        "UPDATE entries SET paused_sec = ?1 WHERE id = ?2",
        params![paused, id],
    )
    .ok()?;
    Some(paused)
}

/// Freezes the running timer where it is — lunch, a phone call — without closing the entry.
/// Returns the seconds it had worked when it was frozen, or `None` when no timer is running
/// or it is already paused.
pub fn manual_pause(conn: &Connection, id: Option<&str>) -> Option<i64> {
    sync_active_entry(conn);
    let active: Option<(String, i64)> = conn
        .query_row(
            "SELECT id, duration_sec FROM entries
             WHERE ended_at IS NULL AND paused_at IS NULL AND (?1 IS NULL OR id = ?1)
             ORDER BY started_at DESC LIMIT 1",
            params![id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()
        .ok()
        .flatten();

    let (id, worked) = active?;
    conn.execute(
        "UPDATE entries SET paused_at = ?1 WHERE id = ?2",
        params![now_str(), id],
    )
    .ok()?;
    Some(worked)
}

/// Ends a manual pause. The whole pause is added to `paused_sec`, so the resumed timer
/// continues from the same worked duration it was frozen at.
pub fn manual_resume(conn: &Connection, id: Option<&str>) -> Option<i64> {
    let active: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT id, paused_at, paused_sec FROM entries
             WHERE ended_at IS NULL AND paused_at IS NOT NULL AND (?1 IS NULL OR id = ?1)
             ORDER BY started_at DESC LIMIT 1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()
        .ok()
        .flatten();

    let (id, paused_at, paused) = active?;
    let extra = parse_local(&paused_at)
        .map(|at| (now_utc() - at).num_seconds().max(0))
        .unwrap_or(0);
    let paused = paused + extra;
    conn.execute(
        "UPDATE entries SET paused_sec = ?1, paused_at = NULL WHERE id = ?2",
        params![paused, id],
    )
    .ok()?;
    sync_active_entry(conn);
    Some(paused)
}

/// Whether the running timer is currently frozen by a manual pause.
pub fn is_paused(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE ended_at IS NULL AND paused_at IS NOT NULL",
        [],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0)
        > 0
}

/// Closes an entry that has been running longer than the configured limit.
pub fn auto_close_stale(conn: &Connection) {
    let limit = setting_i64(conn, "autoStopHours", 12);
    if limit <= 0 {
        return;
    }
    let mut open: Vec<(String, String, i64, String, i64, Option<String>)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, started_at, rate_agorot, profile_id, paused_sec, paused_at FROM entries
         WHERE ended_at IS NULL",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        }) {
            open = rows.flatten().collect();
        }
    }

    // Several timers may be open at once, so each is checked on its own rather than only the
    // newest one hiding a forgotten timer behind it.
    for (id, started_at, rate_agorot, profile_id, paused, paused_at) in open {
        let start = match parse_local(&started_at) {
            Some(start) => start,
            None => continue,
        };
        let elapsed = (now_utc() - start).num_seconds();
        if elapsed <= limit * 3600 {
            continue;
        }
        let end = start + Duration::seconds(limit * 3600);
        // The limit is wall clock, so suspended time inside it is not charged — and a
        // pause that is still open at that moment counts as unpaused time too.
        let open_pause = paused_at
            .as_deref()
            .and_then(parse_local)
            .map(|at| (now_utc() - at).num_seconds().max(0))
            .unwrap_or(0);
        let seconds = worked_seconds(limit * 3600, paused + open_pause);
        let ended_at = format_stamp(end);
        let amount = price_amount(conn, &started_at, &ended_at, seconds, rate_agorot);
        let _ = conn.execute(
            "UPDATE entries SET ended_at = ?1, duration_sec = ?2, amount_agorot = ?3 WHERE id = ?4",
            params![ended_at, seconds, amount, id],
        );
        let _ = push_notification(
            conn,
            &profile_id,
            "טיימר נסגר אוטומטית",
            &format!("העבודה נמשכה מעל {} שעות ולכן נסגרה אוטומטית.", limit),
            "warning",
        );
    }
}

pub fn push_notification(
    conn: &Connection,
    profile_id: &str,
    title: &str,
    body: &str,
    kind: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO notifications (id, profile_id, title, body, kind, created_at, read)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        params![
            uuid::Uuid::new_v4().to_string(),
            profile_id,
            title,
            body,
            kind,
            now_str()
        ],
    )?;
    Ok(())
}

/// One row of the notification centre, newest first.
pub struct NotificationRow {
    pub id: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub created_at: String,
    pub read: bool,
}

/// The notification history of a single profile. Notifications raised in another profile are
/// not part of this business and are not shown here.
pub fn notifications_for(
    conn: &Connection,
    profile_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<NotificationRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, body, kind, created_at, read FROM notifications
         WHERE profile_id = ?1 ORDER BY created_at DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![profile_id, limit], |row| {
        Ok(NotificationRow {
            id: row.get(0)?,
            title: row.get(1)?,
            body: row.get(2)?,
            kind: row.get(3)?,
            created_at: row.get(4)?,
            read: row.get::<_, i64>(5)? == 1,
        })
    })?;
    Ok(rows.flatten().collect())
}

/// Clears one profile's history and leaves every other profile's notifications alone.
pub fn clear_notifications(conn: &Connection, profile_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM notifications WHERE profile_id = ?1",
        params![profile_id],
    )
}

/// What the payment form supplied. A plain struct, free of Tauri, so the settlement rules can
/// be unit tested against a real database.
pub struct PaymentDraft<'a> {
    pub client_id: Option<&'a str>,
    pub project_id: Option<&'a str>,
    pub amount: f64,
    pub currency: &'a str,
    pub rate_to_base: f64,
    pub method: &'a str,
    pub note: &'a str,
    pub paid_at: &'a str,
    pub mark_entries_paid: bool,
}

/// What the expense form supplied.
pub struct ExpenseDraft<'a> {
    pub project_id: Option<&'a str>,
    pub client_id: Option<&'a str>,
    pub category: &'a str,
    pub description: &'a str,
    pub amount: f64,
    pub spent_at: &'a str,
}

/// Creates or updates an expense and returns its id.
///
/// Expenses are money that went out, so they are subtracted from income rather than billed:
/// marking one billable only says it can be re-charged to a client later.
pub fn save_expense(
    conn: &Connection,
    profile_id: &str,
    expense_id: Option<&str>,
    draft: &ExpenseDraft,
) -> Result<String, String> {
    let amount_agorot = to_agorot(draft.amount);
    if amount_agorot <= 0 {
        return Err("יש להזין סכום חיובי".into());
    }
    let spent = parse_local(draft.spent_at).ok_or("תאריך ההוצאה אינו תקין")?;
    let spent_at = format_stamp(spent);
    let id = expense_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM expenses WHERE id = ?1 AND profile_id = ?2",
            params![id, profile_id],
            |row| row.get(0),
        )
        .unwrap_or(0);

    if exists > 0 {
        conn.execute(
            "UPDATE expenses SET project_id = ?1, client_id = ?2, category = ?3,
                description = ?4, amount_agorot = ?5, spent_at = ?6
             WHERE id = ?7 AND profile_id = ?8",
            params![
                draft.project_id,
                draft.client_id,
                draft.category.trim(),
                draft.description.trim(),
                amount_agorot,
                spent_at,
                id,
                profile_id
            ],
        )
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "INSERT INTO expenses (id, profile_id, project_id, client_id, category, description,
                amount_agorot, spent_at, billable, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
            params![
                id,
                profile_id,
                draft.project_id,
                draft.client_id,
                draft.category.trim(),
                draft.description.trim(),
                amount_agorot,
                spent_at,
                now_str()
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(id)
}

pub fn delete_expense(conn: &Connection, profile_id: &str, id: &str) -> Result<(), String> {
    let own: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM expenses WHERE id = ?1 AND profile_id = ?2",
            params![id, profile_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if own == 0 {
        return Err("ההוצאה לא נמצאה".into());
    }
    archive_row(conn, "expenses", id)
}

/// Every expense of the profile whose local day falls in `[from, to)`.
pub fn expense_total(conn: &Connection, profile_id: &str, from_utc: &str, to_utc: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(amount_agorot),0) FROM expenses
         WHERE profile_id = ?1 AND spent_at >= ?2 AND spent_at <= ?3",
        params![profile_id, from_utc, to_utc],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Records a payment and settles the entries it covers.
///
/// `markEntriesPaid` used to mark every matching entry paid no matter how much was paid, so a
/// small payment could wipe a whole month of debt. The amount is now spent on the oldest unpaid
/// entries in the filter, and only entries it fully covers are marked, so "pending payment"
/// stays the money that is really still owed.
///
/// Returns `(settled, uncovered)` in agorot: how much of the payment was applied to entries and
/// how much was left over. Both are zero when the payment was not asked to settle entries.
pub fn save_payment(
    conn: &Connection,
    profile_id: &str,
    payment_id: &str,
    draft: &PaymentDraft,
) -> Result<(i64, i64), String> {
    let amount_agorot = to_agorot(draft.amount);
    if amount_agorot <= 0 {
        return Err("יש להזין סכום חיובי".into());
    }
    let rate = if draft.rate_to_base.is_finite() && draft.rate_to_base > 0.0 {
        draft.rate_to_base
    } else {
        1.0
    };
    let currency = {
        let chosen = draft.currency.trim();
        if chosen.is_empty() {
            profile_currency(conn, profile_id)
        } else {
            chosen.to_string()
        }
    };
    // Everything downstream — totals, settlement, the ledger — works in the profile's
    // currency, so the converted amount is stored instead of being recomputed from a rate
    // that may have changed since.
    let base_agorot = crate::core::converted_agorot(amount_agorot, rate);
    // The form sends the moment the user saw on their own clock; the ledger keeps the
    // instant, exactly like entries and expenses do, so "today's payments" cannot slip a day.
    let paid_at = parse_local(draft.paid_at)
        .map(format_stamp)
        .unwrap_or_else(|| draft.paid_at.to_string());

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM payments WHERE id = ?1 AND profile_id = ?2",
            params![payment_id, profile_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if exists > 0 {
        conn.execute(
            "UPDATE payments SET client_id = ?1, project_id = ?2, amount_agorot = ?3,
                currency = ?4, rate_to_base = ?5, base_amount_agorot = ?6,
                method = ?7, note = ?8, paid_at = ?9
             WHERE id = ?10 AND profile_id = ?11",
            params![
                draft.client_id,
                draft.project_id,
                amount_agorot,
                currency,
                rate,
                base_agorot,
                draft.method,
                draft.note,
                paid_at,
                payment_id,
                profile_id
            ],
        )
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "INSERT INTO payments (id, profile_id, client_id, project_id, amount_agorot,
                currency, rate_to_base, base_amount_agorot, method, note, paid_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                payment_id,
                profile_id,
                draft.client_id,
                draft.project_id,
                amount_agorot,
                currency,
                rate,
                base_agorot,
                draft.method,
                draft.note,
                paid_at,
                now_str()
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    // Start from a clean slate: an edit may have changed the amount or the client, and the
    // entries the payment settled before must not keep the old, now-wrong state.
    conn.execute(
        "UPDATE entries SET paid = 0, payment_id = NULL WHERE payment_id = ?1",
        params![payment_id],
    )
    .map_err(|e| e.to_string())?;

    if draft.mark_entries_paid {
        // Entries are priced in the profile's currency, so the settlement spends the
        // converted amount, not the foreign number the user typed.
        let settled = settle_entries(
            conn,
            profile_id,
            payment_id,
            draft.client_id,
            draft.project_id,
            base_agorot,
        )?;
        return Ok((settled, base_agorot - settled));
    }
    Ok((0, 0))
}

/// Marks the oldest unpaid entries the amount covers as settled by `payment_id`.
///
/// Allocation stops at the first entry the remaining amount does not fully cover, so the
/// entries a payment settles are a contiguous oldest-first run rather than an arbitrary
/// subset. A payment too small for the next entry settles nothing and stays a partial payment
/// against it, which is exactly what the unpaid total should keep showing.
///
/// Returns the amount in agorot that was actually applied to entries.
fn settle_entries(
    conn: &Connection,
    profile_id: &str,
    payment_id: &str,
    client_id: Option<&str>,
    project_id: Option<&str>,
    amount_agorot: i64,
) -> Result<i64, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, amount_agorot FROM entries
             WHERE profile_id = ?1 AND billable = 1 AND paid = 0
               AND (?2 IS NULL OR client_id = ?2)
               AND (?3 IS NULL OR project_id = ?3)
             ORDER BY started_at ASC, id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows: Vec<(String, i64)> = stmt
        .query_map(params![profile_id, client_id, project_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();

    let mut spent = 0_i64;
    for (entry_id, amount) in rows {
        if amount > 0 && spent + amount > amount_agorot {
            break;
        }
        conn.execute(
            "UPDATE entries SET paid = 1, payment_id = ?1 WHERE id = ?2",
            params![payment_id, entry_id],
        )
        .map_err(|e| e.to_string())?;
        spent += amount;
    }
    Ok(spent)
}

/// Deleting a payment also releases the entries it settled: a payment recorded by mistake must
/// not leave the debt marked as paid with nothing behind it.
pub fn delete_payment(conn: &Connection, payment_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE entries SET paid = 0, payment_id = NULL WHERE payment_id = ?1",
        params![payment_id],
    )
    .map_err(|e| e.to_string())?;
    // Kept in the trash rather than destroyed, so "בטל מחיקה" restores the same record.
    archive_row(conn, "payments", payment_id)
}

/// How many other entries of the profile share any part of `[start, end)`.
///
/// A running entry has no end yet, so it ends at this moment: a record covering the minutes the
/// timer is already charging would duplicate them, while a later record — an appointment that
/// has not started — is not a clash just because the timer happens to be running.
pub fn overlapping_entries(
    conn: &Connection,
    profile_id: &str,
    entry_id: Option<&str>,
    start: &str,
    end: &str,
) -> i64 {
    // The caller may hand over a local wall-clock reading from a form or a CSV row; the
    // comparison happens on stored, normalised UTC stamps so the two cannot drift apart.
    let start = parse_local(start).map(format_stamp).unwrap_or_else(|| start.to_string());
    let end = parse_local(end).map(format_stamp).unwrap_or_else(|| end.to_string());
    let id = entry_id.unwrap_or("");
    // With several timers running at once the open rows overlap each other on purpose, so a
    // clash check that counted them would refuse every edit. In that mode only finished
    // entries can clash; the running time is still guarded while a single timer is used.
    let open: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE profile_id = ?1 AND ended_at IS NULL",
            params![profile_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if open > 1 {
        return conn
            .query_row(
                "SELECT COUNT(*) FROM entries
                 WHERE profile_id = ?1 AND id <> ?2 AND started_at < ?3
                   AND ended_at IS NOT NULL AND ended_at > ?4",
                params![profile_id, id, end, start],
                |row| row.get(0),
            )
            .unwrap_or(0);
    }
    conn.query_row(
        "SELECT COUNT(*) FROM entries
         WHERE profile_id = ?1 AND id <> ?2
           AND started_at < ?3
           AND COALESCE(ended_at, ?5) > ?4",
        params![profile_id, id, end, start, now_str()],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// The hourly rate that applies to a new entry, in agorot: the project's own rate first,
/// then the client's, then the profile's.
pub fn resolve_rate_agorot(
    conn: &Connection,
    project_id: Option<&str>,
    client_id: Option<&str>,
    profile_id: &str,
) -> i64 {
    if let Some(pid) = project_id {
        if let Ok(Some(rate)) = conn
            .query_row(
                "SELECT hourly_rate_agorot FROM projects WHERE id = ?1",
                params![pid],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
        {
            if let Some(rate) = rate {
                if rate > 0 {
                    return rate;
                }
            }
        }
    }
    if let Some(cid) = client_id {
        if let Ok(Some(rate)) = conn
            .query_row(
                "SELECT hourly_rate_agorot FROM clients WHERE id = ?1",
                params![cid],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
        {
            if let Some(rate) = rate {
                if rate > 0 {
                    return rate;
                }
            }
        }
    }
    conn.query_row(
        "SELECT hourly_rate_agorot FROM profiles WHERE id = ?1",
        params![profile_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or(0)
}

/// In-memory database with the real schema and defaults, for unit tests only.
#[cfg(test)]
pub fn test_connection() -> Connection {
    let conn = Connection::open_in_memory().expect("in-memory database");
    migrate(&conn).expect("schema");
    seed(&conn).expect("defaults");
    conn
}

/// A still-running entry that started `seconds_ago`, for unit tests only.
#[cfg(test)]
pub fn insert_test_running_entry(
    conn: &Connection,
    id: &str,
    profile_id: &str,
    seconds_ago: i64,
    rate_agorot: i64,
) {
    let started_at = format_stamp(now_utc() - Duration::seconds(seconds_ago));
    conn.execute(
        "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
            ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
         VALUES (?1, ?2, NULL, NULL, '', ?3, NULL, 0, ?4, 0, 1, 0, ?3)",
        params![id, profile_id, started_at, rate_agorot],
    )
    .expect("insert entry");
}

/// What a CSV import actually did, so the settings screen can report it instead of a bare
/// "done" that hides skipped rows.
pub struct ImportReport {
    pub imported: i64,
    pub skipped: i64,
    pub clients_created: i64,
    pub projects_created: i64,
}

/// Splits one CSV line, honouring quoted fields and doubled quotes inside them, so a project
/// called `אתר, גרסה 2` survives a round trip through Excel.
fn csv_fields(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            }
            '"' => quoted = true,
            ch if ch == delimiter && !quoted => fields.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    fields.push(current);
    fields
}

fn csv_date(raw: &str) -> Option<chrono::NaiveDate> {
    let raw = raw.trim();
    ["%Y-%m-%d", "%d/%m/%Y", "%d.%m.%Y", "%d-%m-%Y"]
        .iter()
        .find_map(|format| chrono::NaiveDate::parse_from_str(raw, format).ok())
}

fn csv_time(raw: &str) -> Option<chrono::NaiveTime> {
    let raw = raw.trim();
    ["%H:%M:%S", "%H:%M"]
        .iter()
        .find_map(|format| chrono::NaiveTime::parse_from_str(raw, format).ok())
}

/// Excel writes a comma in one locale and a semicolon in another, and a pasted table can be
/// tab-separated. Whichever character shows up most in the header row is the one to split on.
fn detect_delimiter(line: &str) -> char {
    let candidates = [',', ';', '\t'];
    candidates
        .iter()
        .map(|delimiter| (*delimiter, line.matches(*delimiter).count()))
        .max_by_key(|(_, count)| *count)
        .filter(|(_, count)| *count > 0)
        .map(|(delimiter, _)| delimiter)
        .unwrap_or(',')
}

/// Reads a date cell that may also carry its time (`2026-11-29 09:00`, `29/11/2026T09:00`),
/// which is what an Excel column formatted as date-and-time looks like after an export.
fn csv_datetime(raw: &str) -> Option<(chrono::NaiveDate, Option<chrono::NaiveTime>)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (date_part, time_part) = match raw.split_once('T').or_else(|| raw.split_once(' ')) {
        Some((date, time)) => (date.trim(), Some(time.trim())),
        None => (raw, None),
    };
    let date = csv_date(date_part)?;
    Some((date, time_part.and_then(csv_time)))
}

/// A duration cell may be `HH:MM:SS` (Toggl) or decimal hours (a hand-made sheet).
fn csv_duration(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.contains(':') {
        // `1:30` is an hour and a half, not a minute and a half — the two-part form Excel and
        // Toggl write is hours:minutes. Only a three-part value has seconds.
        let parts: Vec<&str> = raw.split(':').collect();
        let numbers: Vec<i64> = parts
            .iter()
            .map(|part| part.trim().parse().unwrap_or(0))
            .collect();
        return match numbers.as_slice() {
            [hours, minutes] => Some(hours * 3600 + minutes * 60),
            [hours, minutes, seconds, ..] => Some(hours * 3600 + minutes * 60 + seconds),
            _ => None,
        };
    }
    let hours: f64 = raw.replace(',', ".").parse().ok()?;
    if !hours.is_finite() || hours <= 0.0 {
        return None;
    }
    Some((hours * 3600.0).round() as i64)
}

/// The client named in the import, created if this profile does not have it yet.
/// Returns its id and whether it was created.
fn ensure_client(conn: &Connection, profile: &str, name: &str) -> (String, bool) {
    if let Ok(id) = conn.query_row(
        "SELECT id FROM clients WHERE profile_id = ?1 AND name = ?2 COLLATE NOCASE LIMIT 1",
        params![profile, name],
        |row| row.get::<_, String>(0),
    ) {
        return (id, false);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let _ = conn.execute(
        "INSERT INTO clients (id, profile_id, name, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, profile, name, now_str()],
    );
    (id, true)
}

/// The project named in the import, created (and linked to the client) when missing.
fn ensure_project(
    conn: &Connection,
    profile: &str,
    name: &str,
    client_id: Option<&str>,
) -> (String, bool) {
    if let Ok(id) = conn.query_row(
        "SELECT id FROM projects WHERE profile_id = ?1 AND name = ?2 COLLATE NOCASE LIMIT 1",
        params![profile, name],
        |row| row.get::<_, String>(0),
    ) {
        return (id, false);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let _ = conn.execute(
        "INSERT INTO projects (id, profile_id, client_id, name, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, profile, client_id, name, now_str()],
    );
    (id, true)
}

/// Imports entries from a CSV exported elsewhere (Toggl, Clockify, a hand-made sheet).
///
/// The header row is matched by name, so English and Hebrew exports both work, and a row
/// that cannot be understood is counted and skipped instead of aborting the file. Clients
/// and projects named in the file are created when missing, because an import that leaves
/// every entry unassigned is not worth the effort. Overlapping rows are skipped, so a file
/// imported twice does not double-bill the same minutes.
pub fn import_entries_csv(
    conn: &mut Connection,
    profile_id: &str,
    raw: &str,
) -> Result<ImportReport, String> {
    let mut lines = raw.lines().filter(|line| !line.trim().is_empty());
    let header_line = lines.next().ok_or("הקובץ ריק")?;
    let delimiter = detect_delimiter(header_line);
    let header: Vec<String> = csv_fields(header_line.trim_start_matches('\u{feff}'), delimiter)
        .iter()
        .map(|name| name.trim().to_lowercase())
        .collect();
    let column = |names: &[&str]| header.iter().position(|name| names.contains(&name.as_str()));

    let date_col = column(&["date", "start date", "תאריך"]).ok_or("לא נמצאה עמודת תאריך")?;
    let start_col = column(&["start", "start time", "started", "התחלה", "שעת התחלה"]);
    let end_col = column(&["end", "end time", "ended", "סיום", "שעת סיום"]);
    let duration_col = column(&["duration", "hours", "משך", "שעות"]);
    if start_col.is_none() && duration_col.is_none() {
        return Err("לא נמצאה עמודת התחלה או משך".into());
    }
    let project_col = column(&["project", "פרויקט"]);
    let client_col = column(&["client", "לקוח"]);
    let description_col = column(&["description", "task", "תיאור", "משימה"]);
    let billable_col = column(&["billable", "לחיוב"]);
    let tag_col = column(&["tags", "tag", "תגית", "סוג עבודה"]);
    let rate_col = column(&["rate", "hourly rate", "תעריף", "תעריף שעתי"]);

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut report = ImportReport {
        imported: 0,
        skipped: 0,
        clients_created: 0,
        projects_created: 0,
    };

    for line in lines {
        let fields = csv_fields(line, delimiter);
        let cell = |index: Option<usize>| {
            index
                .and_then(|index| fields.get(index))
                .map(|value| value.trim().to_string())
                .unwrap_or_default()
        };

        let (date, inline_start) = match csv_datetime(&cell(Some(date_col))) {
            Some(parsed) => parsed,
            None => {
                report.skipped += 1;
                continue;
            }
        };
        let start = csv_time(&cell(start_col))
            .or(inline_start)
            .unwrap_or_else(|| chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default());
        let began = date.and_time(start);
        let ended = match (csv_time(&cell(end_col)), csv_duration(&cell(duration_col))) {
            (Some(end), _) => date.and_time(end),
            (None, Some(seconds)) => began + Duration::seconds(seconds.max(60)),
            _ => {
                report.skipped += 1;
                continue;
            }
        };
        let seconds = (ended - began).num_seconds();
        if seconds <= 0 {
            report.skipped += 1;
            continue;
        }
        // A CSV row says "nine in the morning where the user is"; the database stores the
        // instant that was, so a re-import compares like with like.
        let started_at = format_stamp(local_to_utc(began));
        let ended_at = format_stamp(local_to_utc(ended));
        if overlapping_entries(&tx, profile_id, None, &started_at, &ended_at) > 0 {
            report.skipped += 1;
            continue;
        }

        let client_name = cell(client_col);
        let (client_id, client_created) = if client_name.is_empty() {
            (String::new(), false)
        } else {
            ensure_client(&tx, profile_id, &client_name)
        };
        if client_created {
            report.clients_created += 1;
        }

        let project_name = cell(project_col);
        let project_id = if project_name.is_empty() {
            None
        } else {
            let (id, created) = ensure_project(
                &tx,
                profile_id,
                &project_name,
                if client_id.is_empty() {
                    None
                } else {
                    Some(client_id.as_str())
                },
            );
            if created {
                report.projects_created += 1;
            }
            Some(id)
        };

        let billable = matches!(
            cell(billable_col).to_lowercase().as_str(),
            "" | "yes" | "true" | "1" | "כן"
        );
        // An explicit rate column wins: an import from another tool is meant to reproduce what
        // was billed there, not what this profile charges today.
        let typed_rate = cell(rate_col).replace(',', ".");
        let rate = typed_rate
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(to_agorot)
            .unwrap_or_else(|| {
                resolve_rate_agorot(
                    &tx,
                    project_id.as_deref(),
                    if client_id.is_empty() {
                        None
                    } else {
                        Some(client_id.as_str())
                    },
                    profile_id,
                )
            });
        let amount = price_amount(&tx, &started_at, &ended_at, seconds, rate);
        tx.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, tag, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?6)",
            params![
                uuid::Uuid::new_v4().to_string(),
                profile_id,
                project_id,
                if client_id.is_empty() {
                    None
                } else {
                    Some(client_id.clone())
                },
                cell(description_col),
                started_at,
                ended_at,
                seconds,
                rate,
                amount,
                billable as i64,
                cell(tag_col)
            ],
        )
        .map_err(|e| e.to_string())?;
        report.imported += 1;
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert_profile(conn: &Connection, id: &str, rate_agorot: i64) {
        conn.execute(
            "INSERT INTO profiles (id, name, hourly_rate_agorot, currency, color, is_active, created_at)
             VALUES (?1, 'test', ?2, 'ILS', '#7c9cff', 0, '2026-01-01T00:00:00')",
            params![id, rate_agorot],
        )
        .expect("insert profile");
    }

    fn insert_client(conn: &Connection, id: &str, profile_id: &str, rate_agorot: Option<i64>) {
        conn.execute(
            "INSERT INTO clients (id, profile_id, name, hourly_rate_agorot, created_at)
             VALUES (?1, ?2, 'client', ?3, '2026-01-01T00:00:00')",
            params![id, profile_id, rate_agorot],
        )
        .expect("insert client");
    }

    fn insert_project(conn: &Connection, id: &str, client_id: &str, rate_agorot: Option<i64>) {
        conn.execute(
            "INSERT INTO projects (id, profile_id, client_id, name, hourly_rate_agorot, created_at)
             VALUES (?1, '', ?2, 'project', ?3, '2026-01-01T00:00:00')",
            params![id, client_id, rate_agorot],
        )
        .expect("insert project");
    }

    fn set_rate(conn: &Connection, table: &str, id: &str, rate_agorot: Option<i64>) {
        conn.execute(
            &format!("UPDATE {table} SET hourly_rate_agorot = ?1 WHERE id = ?2"),
            params![rate_agorot, id],
        )
        .expect("update rate");
    }

    #[test]
    fn shekels_become_whole_agorot_and_back() {
        assert_eq!(to_agorot(0.0), 0);
        assert_eq!(to_agorot(250.0), 25_000);
        assert_eq!(to_agorot(12.344), 1_234);
        assert_eq!(to_agorot(12.346), 1_235);
        assert_eq!(to_agorot(0.005), 1);
        assert_eq!(to_agorot(1234.5678), 123_457);
        assert_eq!(to_agorot(f64::NAN), 0);
        assert_eq!(to_shekels(123_457), 1234.57);
    }

    #[test]
    fn round_seconds_rounds_up_to_the_step() {
        assert_eq!(round_seconds(61, 5), 300);
        assert_eq!(round_seconds(300, 5), 300);
        assert_eq!(round_seconds(301, 5), 600);
        assert_eq!(round_seconds(3600, 15), 3600);
        assert_eq!(round_seconds(3601, 15), 4500);
        assert_eq!(round_seconds(90, 1), 120);
        assert_eq!(round_seconds(0, 30), 0);
    }

    #[test]
    fn round_seconds_is_a_no_op_when_rounding_is_off() {
        assert_eq!(round_seconds(301, 0), 301);
        assert_eq!(round_seconds(301, -5), 301);
    }

    #[test]
    fn amount_is_the_hourly_rate_in_agorot() {
        assert_eq!(amount_agorot(3600, 10_000), 10_000);
        assert_eq!(amount_agorot(5400, 12_000), 18_000);
        assert_eq!(amount_agorot(900, 25_000), 6_250);
        assert_eq!(amount_agorot(1, 8_500), 2);
        assert_eq!(amount_agorot(3600, 0), 0);
    }

    #[test]
    fn amount_sums_exactly_where_floats_would_drift() {
        // Ten one-ore entries at 0.10 must add up to exactly one shekel, not 0.9999999.
        let one = amount_agorot(36, 1_000);
        assert_eq!(one, 10);
        let total: i64 = (0..10).map(|_| one).sum();
        assert_eq!(total, 100, "the sum is whole agorot, so it cannot drift");
        assert_eq!(to_shekels(total), 1.0);
    }

    #[test]
    fn resolve_rate_prefers_the_project_then_client_then_profile() {
        let conn = test_connection();
        insert_profile(&conn, "p1", 9_000);
        insert_client(&conn, "c1", "p1", Some(18_000));
        insert_project(&conn, "pr1", "c1", Some(25_000));

        assert_eq!(resolve_rate_agorot(&conn, Some("pr1"), Some("c1"), "p1"), 25_000);

        set_rate(&conn, "projects", "pr1", None);
        assert_eq!(resolve_rate_agorot(&conn, Some("pr1"), Some("c1"), "p1"), 18_000);

        set_rate(&conn, "projects", "pr1", Some(0));
        assert_eq!(resolve_rate_agorot(&conn, Some("pr1"), Some("c1"), "p1"), 18_000);

        set_rate(&conn, "clients", "c1", None);
        assert_eq!(resolve_rate_agorot(&conn, Some("pr1"), Some("c1"), "p1"), 9_000);

        set_rate(&conn, "clients", "c1", Some(0));
        assert_eq!(resolve_rate_agorot(&conn, Some("pr1"), Some("c1"), "p1"), 9_000);
    }

    #[test]
    fn resolve_rate_falls_back_when_ids_are_unknown_or_missing() {
        let conn = test_connection();
        insert_profile(&conn, "p1", 9_000);
        insert_client(&conn, "c1", "p1", Some(18_000));

        assert_eq!(resolve_rate_agorot(&conn, Some("missing"), Some("c1"), "p1"), 18_000);
        assert_eq!(resolve_rate_agorot(&conn, None, None, "p1"), 9_000);
        assert_eq!(resolve_rate_agorot(&conn, None, None, "missing"), 0);
    }

    #[test]
    fn auto_close_stale_closes_a_timer_at_the_configured_limit() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "stale", &profile, 20 * 3600, 10_000);

        auto_close_stale(&conn);

        let (ended_at, duration_sec, amount): (Option<String>, i64, i64) = conn
            .query_row(
                "SELECT ended_at, duration_sec, amount_agorot FROM entries WHERE id = 'stale'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("entry");
        assert!(ended_at.is_some(), "stale timer should be closed");
        assert_eq!(duration_sec, 12 * 3600);
        assert_eq!(amount, 120_000);
    }

    #[test]
    fn auto_close_stale_leaves_a_fresh_timer_running() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "fresh", &profile, 3600, 10_000);

        auto_close_stale(&conn);

        let ended_at: Option<String> = conn
            .query_row("SELECT ended_at FROM entries WHERE id = 'fresh'", [], |row| row.get(0))
            .expect("entry");
        assert!(ended_at.is_none(), "fresh timer must keep running");
    }

    #[test]
    fn auto_close_stale_is_disabled_when_the_limit_is_zero() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        set_setting(&conn, "autoStopHours", "0").expect("setting");
        insert_test_running_entry(&conn, "stale", &profile, 20 * 3600, 10_000);

        auto_close_stale(&conn);

        let ended_at: Option<String> = conn
            .query_row("SELECT ended_at FROM entries WHERE id = 'stale'", [], |row| row.get(0))
            .expect("entry");
        assert!(ended_at.is_none(), "a zero limit disables automatic closing");
    }

    #[test]
    fn sync_active_entry_prices_the_running_entry_the_way_stopping_will() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        set_setting(&conn, "roundingMinutes", "15").expect("setting");
        insert_test_running_entry(&conn, "running", &profile, 301, 12_000);

        sync_active_entry(&conn);

        let (duration, amount): (i64, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'running'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("entry");
        assert!(
            (301..900).contains(&duration),
            "the clock keeps counting the real seconds, got {duration}"
        );
        assert_ne!(duration % 900, 0, "the stored duration is not rounded, only the price is");
        assert_eq!(amount, 3_000, "the live amount is the 900s step that stopping charges");
    }

    #[test]
    fn sync_active_entry_charges_the_exact_time_when_rounding_is_off() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "running", &profile, 600, 36_000);

        sync_active_entry(&conn);

        let (duration, amount): (i64, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'running'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("entry");
        assert_eq!(amount, amount_agorot(duration, 36_000));
        assert!((5_900..6_100).contains(&amount), "600s at 360/h is about 60.00, got {amount}");
    }

    #[test]
    fn paused_time_is_kept_out_of_the_running_clock() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "running", &profile, 3600, 36_000);

        assert_eq!(
            pause_active_entry(&conn, None, 1800),
            Some(1800),
            "the sleep is recorded on the running entry"
        );
        sync_active_entry(&conn);

        let (duration, amount): (i64, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'running'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("entry");
        assert!(
            (1795..=1805).contains(&duration),
            "one hour minus the half hour asleep is about 1800s, got {duration}"
        );
        assert!(
            (17_995..=18_050).contains(&amount),
            "half an hour at 360/h is about 180.00, got {amount}"
        );
    }

    #[test]
    fn pausing_without_a_running_timer_does_nothing() {
        let conn = test_connection();
        assert_eq!(pause_active_entry(&conn, None, 60), None);
        assert_eq!(pause_active_entry(&conn, None, 0), None);
    }

    #[test]
    fn worked_seconds_never_goes_negative() {
        assert_eq!(worked_seconds(600, 0), 600);
        assert_eq!(worked_seconds(600, 600), 0);
        assert_eq!(worked_seconds(600, 900), 0, "a pause cannot invent negative work");
        assert_eq!(worked_seconds(-5, 0), 0);
    }

    /// A second profile, to prove that notifications do not leak between businesses.
    fn add_second_profile(conn: &Connection) {
        conn.execute(
            "INSERT INTO profiles (id, name, hourly_rate_agorot, currency, color, is_active, created_at)
             VALUES ('p2', 'פרילנס', 0, 'ILS', '#7c9cff', 0, '2025-01-01T00:00:00')",
            [],
        )
        .expect("second profile");
    }

    #[test]
    fn a_notification_belongs_to_the_profile_that_raised_it() {
        let conn = test_connection();
        let active = active_profile_id(&conn);
        add_second_profile(&conn);

        push_notification(&conn, &active, "הטיימר כבוי", "", "reminder").expect("active notice");
        push_notification(&conn, "p2", "גרסה חדשה", "", "update").expect("other notice");

        let mine = notifications_for(&conn, &active, 120).expect("active list");
        assert_eq!(mine.len(), 1, "only this profile's notifications are listed");
        assert_eq!(mine[0].title, "הטיימר כבוי");
        assert!(!mine[0].read);

        let other = notifications_for(&conn, "p2", 120).expect("other list");
        assert_eq!(other.len(), 1, "the other profile keeps its own history");
        assert_eq!(other[0].title, "גרסה חדשה");

        assert!(
            notifications_for(&conn, "missing", 120).expect("empty list").is_empty(),
            "an unknown profile has no notifications"
        );
    }

    #[test]
    fn clearing_the_centre_keeps_other_profiles_notifications() {
        let conn = test_connection();
        let active = active_profile_id(&conn);
        add_second_profile(&conn);
        push_notification(&conn, &active, "שלי", "", "info").expect("active notice");
        push_notification(&conn, "p2", "של השני", "", "info").expect("other notice");

        assert_eq!(clear_notifications(&conn, &active).expect("clear"), 1);

        assert!(notifications_for(&conn, &active, 120).expect("active list").is_empty());
        assert_eq!(
            notifications_for(&conn, "p2", 120).expect("other list").len(),
            1,
            "clearing one profile's history must not touch the other's"
        );
    }

    #[test]
    fn upgrading_gives_existing_notifications_to_the_active_profile() {
        let conn = legacy_database();
        conn.execute(
            "INSERT INTO notifications (id, title, body, kind, created_at, read)
             VALUES ('n1', 'ישנה', '', 'info', '2025-01-05T00:00:00', 0)",
            [],
        )
        .expect("legacy notification");

        migrate(&conn).expect("upgrade");

        let owner: String = conn
            .query_row("SELECT profile_id FROM notifications WHERE id = 'n1'", [], |row| row.get(0))
            .expect("owner");
        assert_eq!(
            owner, "p1",
            "a notification written before the upgrade stays visible in the profile that had it"
        );
        assert_eq!(notifications_for(&conn, "p1", 120).expect("list").len(), 1);
    }

    fn payment_draft<'a>(client: Option<&'a str>, amount: f64, mark: bool) -> PaymentDraft<'a> {
        PaymentDraft {
            client_id: client,
            project_id: None,
            amount,
            currency: "",
            rate_to_base: 1.0,
            method: "bank",
            note: "",
            paid_at: "2026-11-10T10:00:00",
            mark_entries_paid: mark,
        }
    }

    /// Three one-hour entries of 60 each for client c1, all billable and unpaid.
    fn payment_fixture() -> Connection {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "INSERT INTO clients (id, profile_id, name, created_at)
             VALUES ('c1', ?1, 'client', '2026-01-01T00:00:00')",
            params![profile],
        )
        .expect("client");
        for (id, day) in [("e1", "01"), ("e2", "02"), ("e3", "03")] {
            conn.execute(
                "INSERT INTO entries (id, profile_id, project_id, client_id, description,
                    started_at, ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid,
                    created_at)
                 VALUES (?1, ?2, NULL, 'c1', '', ?3, ?3, 3600, 10000, 6000, 1, 0, ?3)",
                params![id, profile, format!("2026-11-{day}T09:00:00")],
            )
            .expect("entry");
        }
        conn
    }

    fn paid_ids(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT id FROM entries WHERE paid = 1 ORDER BY started_at, id")
            .expect("query");
        stmt.query_map([], |row| row.get::<_, String>(0))
            .expect("rows")
            .flatten()
            .collect()
    }

    #[test]
    fn a_payment_settles_only_the_entries_it_covers_oldest_first() {
        let conn = payment_fixture();
        let profile = active_profile_id(&conn);

        let (settled, uncovered) = save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 130.0, true),
        )
        .expect("payment");
        assert_eq!(settled, 12_000, "two entries of 60 were applied");
        assert_eq!(uncovered, 1_000, "the remaining 10 has no open entry to cover");

        assert_eq!(paid_ids(&conn), vec!["e1", "e2"], "120 is covered, the third 60 is not");
        let linked: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE payment_id = 'pay1'",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(linked, 2, "the payment remembers exactly what it settled");
    }

    #[test]
    fn a_payment_that_covers_everything_settles_the_whole_filter() {
        let conn = payment_fixture();
        let profile = active_profile_id(&conn);

        let (settled, uncovered) = save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 180.0, true),
        )
        .expect("payment");
        assert_eq!(settled, 18_000, "the whole payment was applied");
        assert_eq!(uncovered, 0, "an exact payment leaves nothing over");

        assert_eq!(paid_ids(&conn), vec!["e1", "e2", "e3"]);
    }

    #[test]
    fn a_payment_too_small_for_the_next_entry_settles_nothing() {
        let conn = payment_fixture();
        let profile = active_profile_id(&conn);

        let (settled, uncovered) = save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 50.0, true),
        )
        .expect("payment");
        assert_eq!(settled, 0, "nothing could be closed with 50 against a 60 entry");
        assert_eq!(uncovered, 5_000, "the whole payment stays open");

        assert!(
            paid_ids(&conn).is_empty(),
            "a partial payment leaves the entry unpaid instead of wiping it"
        );
        let payments: i64 = conn
            .query_row("SELECT COUNT(*) FROM payments", [], |row| row.get(0))
            .expect("payments");
        assert_eq!(payments, 1, "the payment itself is still recorded");
    }

    #[test]
    fn editing_a_payment_replaces_what_it_had_settled() {
        let conn = payment_fixture();
        let profile = active_profile_id(&conn);

        save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 130.0, true),
        )
        .expect("payment");
        assert_eq!(paid_ids(&conn), vec!["e1", "e2"]);

        save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 50.0, true),
        )
        .expect("edit");

        assert!(
            paid_ids(&conn).is_empty(),
            "the smaller amount no longer covers an entry"
        );
        let payments: i64 = conn
            .query_row("SELECT COUNT(*) FROM payments", [], |row| row.get(0))
            .expect("payments");
        assert_eq!(payments, 1, "an edit changes the payment instead of adding another");
    }

    #[test]
    fn deleting_a_payment_releases_the_entries_it_settled() {
        let conn = payment_fixture();
        let profile = active_profile_id(&conn);

        save_payment(
            &conn,
            &profile,
            "pay1",
            &payment_draft(Some("c1"), 180.0, true),
        )
        .expect("payment");
        assert_eq!(paid_ids(&conn).len(), 3);

        delete_payment(&conn, "pay1").expect("delete");

        assert!(paid_ids(&conn).is_empty(), "the debt is outstanding again");
        let linked: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE payment_id IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(linked, 0);
    }

    #[test]
    fn a_payment_uses_the_currency_of_its_profile() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "UPDATE profiles SET currency = 'USD' WHERE id = ?1",
            params![profile],
        )
        .expect("currency");

        save_payment(&conn, &profile, "pay1", &payment_draft(None, 100.0, false))
            .expect("payment");

        let currency: String = conn
            .query_row("SELECT currency FROM payments WHERE id = 'pay1'", [], |row| {
                row.get(0)
            })
            .expect("payment");
        assert_eq!(
            currency, "USD",
            "the profile decides the currency, not the machine-wide setting"
        );
    }

    #[test]
    fn overlaps_are_found_but_touching_edges_are_not() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
             VALUES ('e1', ?1, NULL, NULL, '', '2026-11-01T09:00:00Z', '2026-11-01T10:00:00Z',
                3600, 10000, 10000, 1, 0, '2026-11-01T09:00:00Z')",
            params![profile],
        )
        .expect("entry");

        assert_eq!(
            overlapping_entries(&conn, &profile, None, "2026-11-01T09:30:00Z", "2026-11-01T09:45:00Z"),
            1
        );
        assert_eq!(
            overlapping_entries(&conn, &profile, None, "2026-11-01T10:00:00Z", "2026-11-01T11:00:00Z"),
            0,
            "back-to-back entries share an edge, not time"
        );
        assert_eq!(
            overlapping_entries(
                &conn,
                &profile,
                Some("e1"),
                "2026-11-01T09:30:00Z",
                "2026-11-01T09:45:00Z"
            ),
            0,
            "an entry does not overlap itself while being edited"
        );
    }

    #[test]
    fn a_running_entry_blocks_only_the_time_it_has_already_charged() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "run", &profile, 3600, 10_000);
        let now = Local::now().naive_local();
        let at = |offset: i64| {
            (now + Duration::seconds(offset))
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string()
        };

        assert_eq!(
            overlapping_entries(&conn, &profile, None, &at(-300), &at(300)),
            1,
            "a record over the minutes already charged is a clash"
        );
        assert_eq!(
            overlapping_entries(&conn, &profile, None, &at(1800), &at(3600)),
            0,
            "a record that starts later does not clash with a running timer"
        );
    }

    #[test]
    fn a_fresh_database_is_created_at_the_current_schema_version() {
        let conn = test_connection();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        let kind: String = conn
            .query_row("SELECT typeof(hourly_rate_agorot) FROM profiles LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("profile");
        assert_eq!(kind, "integer", "money columns must hold whole agorot");
    }

    /// A database exactly as version 1 left it: real money, no paused column, no version.
    fn legacy_database() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory database");
        create_initial_schema(&conn).expect("v1 schema");
        conn.execute_batch(
            r#"
            INSERT INTO profiles (id, name, hourly_rate, currency, color, is_active, created_at)
                VALUES ('p1', 'עבודה', 250.4, 'ILS', '#7c9cff', 1, '2025-01-01T00:00:00');
            INSERT INTO clients (id, profile_id, name, hourly_rate, created_at)
                VALUES ('c1', 'p1', 'לקוח', 180.01, '2025-01-02T00:00:00');
            INSERT INTO projects (id, profile_id, client_id, name, hourly_rate, budget, created_at)
                VALUES ('pr1', 'p1', 'c1', 'פרויקט', NULL, 5000.55, '2025-01-03T00:00:00');
            INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                    ended_at, duration_sec, rate, amount, billable, paid, created_at)
                VALUES ('e1', 'p1', 'pr1', 'c1', '', '2025-02-01T09:00:00', '2025-02-01T10:30:00',
                        5400, 83.33, 123.456, 1, 1, '2025-02-01T09:00:00');
            INSERT INTO payments (id, profile_id, client_id, project_id, amount, currency, paid_at, created_at)
                VALUES ('m1', 'p1', 'c1', 'pr1', 19.99, 'ILS', '2025-02-02T10:00:00', '2025-02-02T10:00:00');
            INSERT INTO settings (key, value) VALUES ('currency', 'ILS');
            "#,
        )
        .expect("legacy rows");
        assert_eq!(schema_version(&conn).unwrap(), 0, "an old install has no recorded version");
        conn
    }

    #[test]
    fn upgrading_converts_stored_shekels_to_whole_agorot() {
        let conn = legacy_database();

        migrate(&conn).expect("upgrade");

        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        let profile: i64 = conn
            .query_row("SELECT hourly_rate_agorot FROM profiles WHERE id = 'p1'", [], |row| row.get(0))
            .expect("profile");
        assert_eq!(profile, 25_040, "250.40 shekels an hour the same as before, exactly");

        let client: i64 = conn
            .query_row("SELECT hourly_rate_agorot FROM clients WHERE id = 'c1'", [], |row| row.get(0))
            .expect("client");
        assert_eq!(client, 18_001);

        let (budget, rate): (i64, Option<i64>) = conn
            .query_row(
                "SELECT budget_agorot, hourly_rate_agorot FROM projects WHERE id = 'pr1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("project");
        assert_eq!(budget, 500_055);
        assert_eq!(rate, None, "a project without its own rate stays without one");

        let (rate, amount, kind): (i64, i64, String) = conn
            .query_row(
                "SELECT rate_agorot, amount_agorot, typeof(amount_agorot) FROM entries WHERE id = 'e1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("entry");
        assert_eq!(rate, 8_333);
        assert_eq!(amount, 12_346, "123.456 shekels becomes 12346 agorot");
        assert_eq!(kind, "integer", "the rebuilt column stores whole numbers");

        let paid: i64 = conn
            .query_row("SELECT amount_agorot FROM payments WHERE id = 'm1'", [], |row| row.get(0))
            .expect("payment");
        assert_eq!(paid, 1_999);
    }

    #[test]
    fn upgrading_keeps_every_row_and_adds_the_paused_column() {
        let conn = legacy_database();

        migrate(&conn).expect("upgrade");

        for table in ["profiles", "clients", "projects", "entries", "payments"] {
            let rows: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
                .expect("count");
            assert_eq!(rows, 1, "{table} kept its single row");
        }
        let paused: i64 = conn
            .query_row("SELECT paused_sec FROM entries WHERE id = 'e1'", [], |row| row.get(0))
            .expect("paused column");
        assert_eq!(paused, 0, "a finished entry from before the upgrade has nothing paused");
        let currency: String = conn
            .query_row("SELECT value FROM settings WHERE key = 'currency'", [], |row| row.get(0))
            .expect("settings survive the rebuild");
        assert_eq!(currency, "ILS");
    }

    #[test]
    fn upgrading_leaves_paid_entries_unlinked_until_a_payment_settles_them() {
        let conn = legacy_database();

        migrate(&conn).expect("upgrade");

        let (paid, payment_id): (i64, Option<String>) = conn
            .query_row("SELECT paid, payment_id FROM entries WHERE id = 'e1'", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("entry");
        assert_eq!(paid, 1, "an entry that was already paid stays paid");
        assert_eq!(
            payment_id, None,
            "it predates payment links, so no payment claims to have settled it"
        );
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let conn = legacy_database();
        migrate(&conn).expect("first upgrade");
        let before: (i64, i64, i64) = conn
            .query_row(
                "SELECT (SELECT hourly_rate_agorot FROM profiles WHERE id = 'p1'),
                        (SELECT amount_agorot FROM entries WHERE id = 'e1'),
                        (SELECT amount_agorot FROM payments WHERE id = 'm1')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("values");

        migrate(&conn).expect("second upgrade is a no-op");

        let after: (i64, i64, i64) = conn
            .query_row(
                "SELECT (SELECT hourly_rate_agorot FROM profiles WHERE id = 'p1'),
                        (SELECT amount_agorot FROM entries WHERE id = 'e1'),
                        (SELECT amount_agorot FROM payments WHERE id = 'm1')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("values");
        assert_eq!(before, after, "amounts are never multiplied by 100 twice");
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    }
}

#[cfg(test)]
mod v6_tests {
    use super::*;

    fn running_values(conn: &Connection) -> (i64, Option<String>) {
        conn.query_row(
            "SELECT paused_sec, paused_at FROM entries WHERE id = 'e1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("running row")
    }

    fn duration(conn: &Connection) -> i64 {
        conn.query_row("SELECT duration_sec FROM entries WHERE id = 'e1'", [], |row| {
            row.get(0)
        })
        .expect("duration")
    }

    #[test]
    fn a_manual_pause_freezes_the_clock_and_the_resume_does_not_charge_it() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        insert_test_running_entry(&conn, "e1", &profile, 3_600, 10_000);

        assert_eq!(manual_pause(&conn, None), Some(3_600), "pause reports the frozen time");
        assert!(is_paused(&conn));
        let (frozen_work, paused_at) = running_values(&conn);
        assert_eq!(frozen_work, 0, "nothing has been paused yet besides this one");
        assert!(paused_at.is_some(), "the open pause is recorded on the row");

        // While frozen the clock must not move, no matter how often the ticker syncs.
        sync_active_entry(&conn);
        assert_eq!(duration(&conn), 3_600, "a paused timer stands still");

        assert!(manual_resume(&conn, None).is_some());
        assert!(!is_paused(&conn));
        let (paused, paused_at) = running_values(&conn);
        assert_eq!(paused, 0, "a pause of no seconds costs no seconds");
        assert!(paused_at.is_none(), "the pause is closed");
        assert!(
            (3_600..=3_602).contains(&duration(&conn)),
            "resuming continues from the frozen time instead of counting the pause"
        );
    }

    #[test]
    fn pausing_nothing_and_resuming_nothing_are_harmless() {
        let conn = test_connection();
        assert_eq!(manual_pause(&conn, None), None);
        assert_eq!(manual_resume(&conn, None), None);
        assert!(!is_paused(&conn));
    }

    #[test]
    fn the_upgrade_adds_a_tag_and_a_pause_moment_to_entries() {
        let conn = test_connection();
        let mut columns: Vec<String> = Vec::new();
        let mut stmt = conn.prepare("SELECT name FROM pragma_table_info('entries')").expect("pragma");
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
            columns = rows.flatten().collect();
        }
        assert!(columns.contains(&"tag".to_string()));
        assert!(columns.contains(&"paused_at".to_string()));
    }

    #[test]
    fn csv_import_creates_clients_projects_and_prices_rows() {
        let mut conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "UPDATE profiles SET hourly_rate_agorot = 20000 WHERE id = ?1",
            params![profile],
        )
        .expect("rate");
        let raw = "\u{feff}Project,Client,Description,Start date,Start time,End time,Duration,Billable,Tags\n\
                   אתר,לקוח א,עיצוב,2026-11-02,09:00,10:30,01:30:00,yes,פיתוח\n\
                   ,,רשומה בלי תאריך,not-a-date,09:00,10:00,01:00:00,yes,\n";

        let report = import_entries_csv(&mut conn, &profile, raw).expect("import");
        assert_eq!(report.imported, 1);
        assert_eq!(report.skipped, 1, "an unreadable row is counted, not fatal");
        assert_eq!(report.clients_created, 1);
        assert_eq!(report.projects_created, 1);

        let (seconds, amount, tag, billable): (i64, i64, String, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot, tag, billable FROM entries WHERE profile_id = ?1",
                params![profile],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("entry");
        assert_eq!(seconds, 5_400);
        assert_eq!(amount, 30_000, "1.5 hours at 200");
        assert_eq!(tag, "פיתוח");
        assert_eq!(billable, 1);

        let linked: String = conn
            .query_row(
                "SELECT c.name FROM projects p JOIN clients c ON c.id = p.client_id WHERE p.name = 'אתר'",
                [],
                |row| row.get(0),
            )
            .expect("project client");
        assert_eq!(linked, "לקוח א");
    }

    #[test]
    fn csv_import_skips_rows_that_overlap_what_is_already_there() {
        let mut conn = test_connection();
        let profile = active_profile_id(&conn);
        let raw = "Date,Start,End,Description\n2026-11-02,09:00,10:00,עבודה\n";
        assert_eq!(import_entries_csv(&mut conn, &profile, raw).expect("first").imported, 1);

        let again = import_entries_csv(&mut conn, &profile, raw).expect("second");
        assert_eq!(again.imported, 0, "importing the same file twice adds nothing");
        assert_eq!(again.skipped, 1);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
    }

    #[test]
    fn csv_import_reads_an_excel_sheet_with_semicolons_and_a_typed_rate() {
        let mut conn = test_connection();
        let profile = active_profile_id(&conn);
        let raw = "תאריך;משך;פרויקט;לקוח;תיאור;תעריף\n29/11/2026 09:00;1:30;אתר;לקוח א;עבודה;300\n";
        let report = import_entries_csv(&mut conn, &profile, raw).expect("import");
        assert_eq!(report.imported, 1, "semicolons and a date with a time are understood");

        let (seconds, rate, amount): (i64, i64, i64) = conn
            .query_row(
                "SELECT duration_sec, rate_agorot, amount_agorot FROM entries",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("entry");
        assert_eq!(seconds, 5_400, "an hour and a half from the duration column");
        assert_eq!(rate, 30_000, "the sheet's own rate wins over the profile's");
        assert_eq!(amount, 45_000);
    }

    #[test]
    fn a_minimum_makes_a_short_entry_worth_a_whole_block() {
        let conn = test_connection();
        set_setting(&conn, "billingMinimumMinutes", "30").expect("minimum");
        // 09:05 local, five minutes of work at 200 NIS an hour.
        let amount = price_amount(
            &conn,
            "2026-11-29T07:00:00Z",
            "2026-11-29T07:05:00Z",
            300,
            20_000,
        );
        assert_eq!(amount, 10_000, "five minutes still bills half an hour");
    }

    #[test]
    fn a_deleted_entry_waits_in_the_trash_and_comes_back_unchanged() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, tag, created_at)
             VALUES ('gone', ?1, NULL, NULL, 'עבודה', '2026-11-29T07:00:00Z',
                '2026-11-29T08:00:00Z', 3600, 20000, 20000, 1, 1, 'פיתוח', '2026-11-29T07:00:00Z')",
            params![profile],
        )
        .expect("entry");

        archive_row(&conn, "entries", "gone").expect("delete");
        let live: i64 = conn
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .expect("live");
        let trashed: i64 = conn
            .query_row("SELECT COUNT(*) FROM entries_trash", [], |row| row.get(0))
            .expect("trash");
        assert_eq!((live, trashed), (0, 1), "the row is moved, not lost");

        restore_row(&conn, "entries", "gone").expect("undo");
        let row: (String, i64, i64, i64, String) = conn
            .query_row(
                "SELECT description, duration_sec, rate_agorot, amount_agorot, tag
                 FROM entries WHERE id = 'gone'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .expect("restored");
        assert_eq!(
            row,
            ("עבודה".into(), 3_600, 20_000, 20_000, "פיתוח".into()),
            "the undo restores the same row, price and tag included"
        );
    }

    #[test]
    fn restoring_a_payment_settles_its_hours_again() {
        let conn = test_connection();
        let profile = active_profile_id(&conn);
        conn.execute(
            "INSERT INTO clients (id, profile_id, name, created_at)
             VALUES ('c1', ?1, 'לקוח', '2026-11-01T00:00:00Z')",
            params![profile],
        )
        .expect("client");
        conn.execute(
            "INSERT INTO entries (id, profile_id, client_id, description, started_at, ended_at,
                duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
             VALUES ('e1', ?1, 'c1', '', '2026-11-29T07:00:00Z', '2026-11-29T08:00:00Z',
                3600, 20000, 20000, 1, 0, '2026-11-29T07:00:00Z')",
            params![profile],
        )
        .expect("entry");
        let draft = PaymentDraft {
            client_id: Some("c1"),
            project_id: None,
            amount: 200.0,
            currency: "ILS",
            rate_to_base: 1.0,
            method: "",
            note: "",
            paid_at: "2026-11-29T07:00:00",
            mark_entries_paid: true,
        };
        save_payment(&conn, &profile, "pay1", &draft).expect("payment");
        delete_payment(&conn, "pay1").expect("delete");
        let paid_after_delete: i64 = conn
            .query_row("SELECT paid FROM entries WHERE id = 'e1'", [], |row| row.get(0))
            .expect("entry");
        assert_eq!(paid_after_delete, 0, "deleting releases the hours");

        restore_payment(&conn, "pay1").expect("undo");
        let (paid, linked): (i64, String) = conn
            .query_row(
                "SELECT paid, payment_id FROM entries WHERE id = 'e1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("entry");
        assert_eq!((paid, linked.as_str()), (1, "pay1"));
    }
}
