use crate::db;
use crate::models::*;
use crate::AppState;
use chrono::Local;
use rusqlite::{params, Connection, OptionalExtension, ToSql};
use std::sync::MutexGuard;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt as AutostartExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

type CmdResult<T> = Result<T, String>;

const ENTRY_SELECT: &str = "SELECT e.id, e.profile_id, e.project_id, p.name, e.client_id, c.name,
        e.description, e.started_at, e.ended_at, e.duration_sec, e.rate_agorot, e.amount_agorot,
        e.billable, e.paid, e.paused_sec, e.tag, e.paused_at
     FROM entries e
     LEFT JOIN projects p ON p.id = e.project_id
     LEFT JOIN clients c ON c.id = e.client_id";

fn map_entry(row: &rusqlite::Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        project_id: row.get(2)?,
        project_name: row.get(3)?,
        client_id: row.get(4)?,
        client_name: row.get(5)?,
        description: row.get(6)?,
        started_at: row.get(7)?,
        ended_at: row.get(8)?,
        duration_sec: row.get(9)?,
        rate: db::to_shekels(row.get(10)?),
        amount: db::to_shekels(row.get(11)?),
        billable: row.get::<_, i64>(12)? == 1,
        paid: row.get::<_, i64>(13)? == 1,
        paused_sec: row.get(14)?,
        tag: row.get(15)?,
        paused_at: row.get(16)?,
    })
}

fn lock<'a>(state: &'a State<'_, AppState>) -> MutexGuard<'a, Connection> {
    state.db.lock().unwrap_or_else(|e| e.into_inner())
}

fn active_entry(conn: &Connection) -> Option<Entry> {
    conn.query_row(
        &format!("{ENTRY_SELECT} WHERE e.ended_at IS NULL ORDER BY e.started_at DESC LIMIT 1"),
        [],
        map_entry,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn snapshot_of(conn: &Connection) -> TimerSnapshot {
    db::sync_active_entry(conn);
    let active = active_entry(conn);
    TimerSnapshot {
        running: active.is_some(),
        elapsed_sec: active.as_ref().map(|e| e.duration_sec).unwrap_or(0),
        project_name: active.as_ref().and_then(|e| e.project_name.clone()),
        client_name: active.as_ref().and_then(|e| e.client_name.clone()),
        description: active
            .as_ref()
            .map(|e| e.description.clone())
            .unwrap_or_default(),
        rate: active.as_ref().map(|e| e.rate).unwrap_or(0.0),
        paused: active
            .as_ref()
            .map(|entry| entry.paused_at.is_some())
            .unwrap_or(false),
        active,
    }
}

pub fn timer_snapshot(app: &AppHandle) -> TimerSnapshot {
    let state = app.state::<AppState>();
    let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
    snapshot_of(&conn)
}

fn broadcast(app: &AppHandle) {
    let snapshot = timer_snapshot(app);
    let _ = app.emit("tick", &snapshot);
    let _ = app.emit("state-changed", ());
    crate::tray::refresh(app);
}

/// Worked seconds in the range, and the money that range is actually worth in agorot.
///
/// Hours count every entry (the time was spent), money counts only entries marked
/// billable, so the dashboard agrees with the report and with "pending payment".
pub(crate) fn section_total(conn: &Connection, profile: &str, from: &str, to: &str) -> (i64, i64) {
    conn.query_row(
        "SELECT COALESCE(SUM(duration_sec),0),
                COALESCE(SUM(CASE WHEN billable = 1 THEN amount_agorot ELSE 0 END),0)
         FROM entries
         WHERE profile_id = ?1 AND started_at >= ?2 AND started_at <= ?3",
        params![profile, from, to],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap_or((0, 0))
}

/// Money already collected, in agorot: paid and billable entries only.
fn paid_total(conn: &Connection, profile: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(amount_agorot),0) FROM entries
         WHERE profile_id = ?1 AND paid = 1 AND billable = 1",
        params![profile],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

#[tauri::command]
pub fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Bootstrap> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    db::sync_active_entry(&conn);
    db::auto_close_stale(&conn);

    let mut profiles = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT p.id, p.name, p.hourly_rate_agorot, p.currency, p.color, p.is_active,
                    p.created_at,
                    COALESCE((SELECT SUM(duration_sec) FROM entries WHERE profile_id = p.id),0)
                 FROM profiles p ORDER BY p.is_active DESC, p.created_at ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Profile {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    hourly_rate: db::to_shekels(row.get(2)?),
                    currency: row.get(3)?,
                    color: row.get(4)?,
                    is_active: row.get::<_, i64>(5)? == 1,
                    created_at: row.get(6)?,
                    total_seconds: row.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            profiles.push(row);
        }
    }

    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);

    Ok(Bootstrap {
        version: app.package_info().version.to_string(),
        settings: db::all_settings(&conn),
        active_profile_id: db::active_profile_id(&conn),
        profiles,
        timer: snapshot_of(&conn),
        floating_visible: app
            .get_webview_window("floating")
            .map(|w| w.is_visible().unwrap_or(false))
            .unwrap_or(false),
        autostart_enabled,
    })
}

#[tauri::command]
pub fn dashboard(state: State<'_, AppState>) -> CmdResult<Dashboard> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    Ok(dashboard_for(&conn))
}

/// The dashboard numbers, free of Tauri, so the load test can time the same work the screen
/// does.
pub(crate) fn dashboard_for(conn: &Connection) -> Dashboard {
    db::sync_active_entry(conn);
    let profile = db::active_profile_id(conn);

    let (today_seconds, today_earnings) =
        section_total(conn, &profile, &db::today_start(), &db::today_end());
    let (week_seconds, week_earnings) =
        section_total(conn, &profile, &db::week_start(), &db::today_end());
    let (month_seconds, month_earnings) =
        section_total(conn, &profile, &db::month_start(), &db::today_end());
    let today_expenses = db::expense_total(conn, &profile, &db::today_start(), &db::today_end());
    let month_expenses = db::expense_total(conn, &profile, &db::month_start(), &db::today_end());

    let unpaid_total: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount_agorot),0) FROM entries
             WHERE profile_id = ?1 AND billable = 1 AND paid = 0",
            params![profile],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let paid_total = paid_total(conn, &profile);
    let entries_today: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3",
            params![profile, db::today_start(), db::today_end()],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let active_projects: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM projects WHERE profile_id = ?1 AND archived = 0",
            params![profile],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let active_clients: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clients WHERE profile_id = ?1 AND archived = 0",
            params![profile],
            |row| row.get(0),
        )
        .unwrap_or(0);

    let mut per_day: Vec<(String, i64)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT date(started_at,'localtime') AS day, SUM(duration_sec) FROM entries
         WHERE profile_id = ?1 AND started_at >= ?2 GROUP BY day",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, db::week_start()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        }) {
            per_day = rows.flatten().collect();
        }
    }

    let week_start_date = db::week_start_date();
    let names = ["א׳", "ב׳", "ג׳", "ד׳", "ה׳", "ו׳", "ש׳"];
    let mut week_days = Vec::new();
    for index in 0..7 {
        let date = db::add_days(&week_start_date, index);
        let seconds = per_day
            .iter()
            .find(|(d, _)| d == &date)
            .map(|(_, s)| *s)
            .unwrap_or(0);
        week_days.push(DayStat {
            date: date.clone(),
            label: names[index as usize].to_string(),
            seconds,
        });
    }

    Dashboard {
        today_seconds,
        week_seconds,
        month_seconds,
        today_earnings: db::to_shekels(today_earnings),
        week_earnings: db::to_shekels(week_earnings),
        unpaid_total: db::to_shekels(unpaid_total),
        paid_total: db::to_shekels(paid_total),
        today_expenses: db::to_shekels(today_expenses),
        month_earnings: db::to_shekels(month_earnings),
        month_expenses: db::to_shekels(month_expenses),
        month_profit: db::to_shekels(crate::core::profit_agorot(
            month_earnings,
            month_expenses,
        )),
        entries_today,
        active_projects,
        active_clients,
        week_days,
    }
}

#[tauri::command]
pub fn list_clients(state: State<'_, AppState>) -> CmdResult<Vec<Client>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.profile_id, c.name, c.contact, c.email, c.phone, c.address, c.notes,
                    c.hourly_rate_agorot, c.archived, c.created_at,
                    COALESCE((SELECT SUM(duration_sec) FROM entries WHERE client_id = c.id),0),
                    COALESCE((SELECT SUM(amount_agorot) FROM entries WHERE client_id = c.id AND paid = 0 AND billable = 1),0),
                    (SELECT MIN(started_at) FROM entries WHERE client_id = c.id AND paid = 0 AND billable = 1),
                    c.currency, c.currency_rate
             FROM clients c WHERE c.profile_id = ?1
             ORDER BY c.archived ASC, c.name COLLATE NOCASE ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile], |row| {
            Ok(Client {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                name: row.get(2)?,
                contact: row.get(3)?,
                email: row.get(4)?,
                phone: row.get(5)?,
                address: row.get(6)?,
                notes: row.get(7)?,
                hourly_rate: row.get::<_, Option<i64>>(8)?.map(db::to_shekels),
                archived: row.get::<_, i64>(9)? == 1,
                created_at: row.get(10)?,
                total_seconds: row.get(11)?,
                unpaid_amount: db::to_shekels(row.get::<_, i64>(12)?),
                oldest_unpaid_at: row.get(13)?,
                currency: row.get(14)?,
                currency_rate: row.get(15)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub fn save_client(app: AppHandle, state: State<'_, AppState>, client: ClientInput) -> CmdResult<Client> {
    let name = client.name.trim().to_string();
    if name.is_empty() {
        return Err("יש להזין שם לקוח".into());
    }
    let id = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let id = client.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clients WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        // Empty currency means "bill this client in the profile's currency", which is what
        // every client created before currencies existed does.
        let client_currency = client
            .currency
            .clone()
            .unwrap_or_default()
            .trim()
            .to_uppercase();
        let client_rate = client
            .currency_rate
            .filter(|rate| rate.is_finite() && *rate > 0.0)
            .unwrap_or(1.0);
        if exists > 0 {
            conn.execute(
                "UPDATE clients SET name = ?1, contact = ?2, email = ?3, phone = ?4, address = ?5,
                    notes = ?6, hourly_rate_agorot = ?7, archived = ?8, currency = ?9,
                    currency_rate = ?10 WHERE id = ?11",
                params![
                    name,
                    client.contact,
                    client.email,
                    client.phone,
                    client.address,
                    client.notes,
                    client.hourly_rate.map(db::to_agorot),
                    client.archived as i64,
                    client_currency,
                    client_rate,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "INSERT INTO clients (id, profile_id, name, contact, email, phone, address, notes,
                    hourly_rate_agorot, archived, created_at, currency, currency_rate)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    id,
                    profile,
                    name,
                    client.contact,
                    client.email,
                    client.phone,
                    client.address,
                    client.notes,
                    client.hourly_rate.map(db::to_agorot),
                    client.archived as i64,
                    db::now_str(),
                    client_currency,
                    client_rate
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        id
    };
    // Screens beyond this one read clients from the app-wide state (a project's client list,
    // the timer's project picker), so a save has to refresh everyone, not just the tray.
    broadcast(&app);
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    conn.query_row(
        "SELECT c.id, c.profile_id, c.name, c.contact, c.email, c.phone, c.address, c.notes,
                c.hourly_rate_agorot, c.archived, c.created_at, 0, 0, c.currency, c.currency_rate
         FROM clients c WHERE c.id = ?1 AND c.profile_id = ?2",
        params![id, profile],
        |row| {
            Ok(Client {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                name: row.get(2)?,
                contact: row.get(3)?,
                email: row.get(4)?,
                phone: row.get(5)?,
                address: row.get(6)?,
                notes: row.get(7)?,
                hourly_rate: row.get::<_, Option<i64>>(8)?.map(db::to_shekels),
                archived: row.get::<_, i64>(9)? == 1,
                created_at: row.get(10)?,
                total_seconds: 0,
                unpaid_amount: 0.0,
                // A client that was just saved has no queried entries behind it yet.
                oldest_unpaid_at: None,
                currency: row.get(13)?,
                currency_rate: row.get(14)?,
            })
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_client(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        conn.execute("UPDATE projects SET client_id = NULL WHERE client_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE entries SET client_id = NULL WHERE client_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE payments SET client_id = NULL WHERE client_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM clients WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn list_projects(state: State<'_, AppState>) -> CmdResult<Vec<Project>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let mut stmt = conn
        .prepare(
            "SELECT p.id, p.profile_id, p.client_id, c.name, p.name, p.description, p.status,
                    p.hourly_rate_agorot, p.budget_agorot, p.color, p.archived, p.created_at,
                    COALESCE((SELECT SUM(duration_sec) FROM entries WHERE project_id = p.id),0),
                    COALESCE((SELECT SUM(amount_agorot) FROM entries WHERE project_id = p.id AND paid = 0 AND billable = 1),0),
                    (SELECT MAX(started_at) FROM entries WHERE project_id = p.id)
             FROM projects p LEFT JOIN clients c ON c.id = p.client_id
             WHERE p.profile_id = ?1
             ORDER BY p.archived ASC, COALESCE((SELECT MAX(started_at) FROM entries WHERE project_id = p.id), p.created_at) DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile], |row| {
            Ok(Project {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                client_id: row.get(2)?,
                client_name: row.get(3)?,
                name: row.get(4)?,
                description: row.get(5)?,
                status: row.get(6)?,
                hourly_rate: row.get::<_, Option<i64>>(7)?.map(db::to_shekels),
                budget: row.get::<_, Option<i64>>(8)?.map(db::to_shekels),
                color: row.get(9)?,
                archived: row.get::<_, i64>(10)? == 1,
                created_at: row.get(11)?,
                total_seconds: row.get(12)?,
                unpaid_amount: db::to_shekels(row.get::<_, i64>(13)?),
                last_used_at: row.get(14)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub fn save_project(app: AppHandle, state: State<'_, AppState>, project: ProjectInput) -> CmdResult<Project> {
    let name = project.name.trim().to_string();
    if name.is_empty() {
        return Err("יש להזין שם פרויקט".into());
    }
    let id = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let id = project.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM projects WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let status = project.status.clone().unwrap_or_else(|| "active".into());
        let color = project.color.clone().unwrap_or_else(|| "#7c9cff".into());
        if exists > 0 {
            conn.execute(
                "UPDATE projects SET name = ?1, client_id = ?2, description = ?3, status = ?4,
                    hourly_rate_agorot = ?5, budget_agorot = ?6, color = ?7, archived = ?8 WHERE id = ?9",
                params![
                    name,
                    project.client_id,
                    project.description,
                    status,
                    project.hourly_rate.map(db::to_agorot),
                    project.budget.map(db::to_agorot),
                    color,
                    project.archived as i64,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "INSERT INTO projects (id, profile_id, client_id, name, description, status,
                    hourly_rate_agorot, budget_agorot, color, archived, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    profile,
                    project.client_id,
                    name,
                    project.description,
                    status,
                    project.hourly_rate.map(db::to_agorot),
                    project.budget.map(db::to_agorot),
                    color,
                    project.archived as i64,
                    db::now_str()
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        id
    };
    // Same reason as save_client: the project list feeds the timer picker and quick start.
    broadcast(&app);
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    conn.query_row(
        "SELECT p.id, p.profile_id, p.client_id, c.name, p.name, p.description, p.status,
                p.hourly_rate_agorot, p.budget_agorot, p.color, p.archived, p.created_at, 0, 0, NULL
         FROM projects p LEFT JOIN clients c ON c.id = p.client_id
         WHERE p.id = ?1 AND p.profile_id = ?2",
        params![id, profile],
        |row| {
            Ok(Project {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                client_id: row.get(2)?,
                client_name: row.get(3)?,
                name: row.get(4)?,
                description: row.get(5)?,
                status: row.get(6)?,
                hourly_rate: row.get::<_, Option<i64>>(7)?.map(db::to_shekels),
                budget: row.get::<_, Option<i64>>(8)?.map(db::to_shekels),
                color: row.get(9)?,
                archived: row.get::<_, i64>(10)? == 1,
                created_at: row.get(11)?,
                total_seconds: 0,
                unpaid_amount: 0.0,
                last_used_at: None,
            })
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_project(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        conn.execute("UPDATE entries SET project_id = NULL WHERE project_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE payments SET project_id = NULL WHERE project_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM projects WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn list_entries(
    state: State<'_, AppState>,
    from: Option<String>,
    to: Option<String>,
    client_id: Option<String>,
    project_id: Option<String>,
    tag: Option<String>,
    search: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<EntriesPage> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    db::sync_active_entry(&conn);
    let profile = db::active_profile_id(&conn);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let from = db::range_start(&from.unwrap_or_else(|| db::add_days(&today, -30)));
    let to = db::range_end(&to.unwrap_or(today));
    let query = EntryQuery {
        from: &from,
        to: &to,
        client_id: client_id.as_deref().filter(|value| !value.is_empty()),
        project_id: project_id.as_deref().filter(|value| !value.is_empty()),
        tag: tag.as_deref().filter(|value| !value.is_empty()),
        search: search
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty()),
        limit: limit.unwrap_or(ENTRIES_PAGE_MAX).clamp(1, ENTRIES_PAGE_MAX),
        offset: offset.unwrap_or(0).max(0),
    };
    Ok(entries_for(&conn, &profile, &query))
}

/// Largest page `list_entries` will return in one go.
const ENTRIES_PAGE_MAX: i64 = 500;

struct EntryQuery<'a> {
    from: &'a str,
    to: &'a str,
    client_id: Option<&'a str>,
    project_id: Option<&'a str>,
    tag: Option<&'a str>,
    search: Option<&'a str>,
    limit: i64,
    offset: i64,
}

/// The filters shared by the page query and the totals query, so both always agree.
/// It binds `?1`..`?7`; the page query continues with `?8` (limit) and `?9` (offset).
const ENTRIES_FILTER: &str = r#"
    e.profile_id = ?1 AND e.started_at >= ?2 AND e.started_at <= ?3
      AND (?4 IS NULL OR e.client_id = ?4)
      AND (?5 IS NULL OR e.project_id = ?5)
      AND (?6 IS NULL OR e.description LIKE ?6 ESCAPE '\')
      AND (?7 IS NULL OR e.tag = ?7)"#;

/// One page of the journal plus the totals of every matching entry, so the screen never
/// shows fewer rows than the numbers above it account for.
fn entries_for(conn: &Connection, profile: &str, query: &EntryQuery) -> EntriesPage {
    let search = query.search.map(like_pattern);
    // The bind values for `ENTRIES_FILTER`, in the order its placeholders expect. Both
    // statements bind the same list, so a filter cannot reach one query and miss the other.
    let mut binds: Vec<&dyn ToSql> = vec![
        &profile,
        &query.from,
        &query.to,
        &query.client_id,
        &query.project_id,
        &search,
        &query.tag,
    ];

    // Hours cover every matching entry; money only covers billable ones, exactly like the report.
    let (total, total_seconds, total_amount): (i64, i64, i64) = conn
        .query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(e.duration_sec),0),
                        COALESCE(SUM(CASE WHEN e.billable = 1 THEN e.amount_agorot ELSE 0 END),0)
                 FROM entries e WHERE {ENTRIES_FILTER}"
            ),
            &binds[..],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap_or((0, 0, 0));

    binds.push(&query.limit);
    binds.push(&query.offset);

    let mut entries = Vec::new();
    if let Ok(mut stmt) = conn.prepare(&format!(
        "{ENTRY_SELECT} WHERE {ENTRIES_FILTER}
         ORDER BY e.started_at DESC, e.id DESC LIMIT ?8 OFFSET ?9"
    )) {
        if let Ok(rows) = stmt.query_map(&binds[..], map_entry) {
            entries = rows.flatten().collect();
        }
    }

    EntriesPage {
        has_more: (query.offset + entries.len() as i64) < total,
        entries,
        total,
        total_seconds,
        total_amount: db::to_shekels(total_amount),
    }
}

/// Turns a search term into a LIKE pattern, escaping `%`, `_` and the escape character
/// itself so a term typed by the user only ever matches those characters literally.
fn like_pattern(term: &str) -> String {
    let mut pattern = String::with_capacity(term.len() + 2);
    pattern.push('%');
    for ch in term.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    pattern
}

#[cfg(test)]
mod entries_tests {
    use super::*;

    fn insert_entry(
        conn: &Connection,
        profile: &str,
        id: &str,
        description: &str,
        started_at: &str,
        billable: bool,
    ) {
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description,
                started_at, ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid,
                created_at)
             VALUES (?1, ?2, NULL, NULL, ?3, ?4, ?4, 3600, 10000, 10000, ?5, 0, ?4)",
            params![id, profile, description, started_at, billable as i64],
        )
        .expect("entry");
    }

    /// A seeded in-memory database with the production schema, shared by the unit tests.
    fn fixture() -> Connection {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        // e2 is not billable: its hour counts as time but must never count as money.
        insert_entry(&conn, &profile, "e0", "עבודה על אתר תדמית", "2026-11-02T09:00:00", true);
        insert_entry(&conn, &profile, "e1", "100% מהמפרט הושלם", "2026-11-02T12:00:00", true);
        insert_entry(&conn, &profile, "e2", "פגישת צוות", "2026-11-03T09:00:00", false);
        conn
    }

    fn query<'a>(from: &'a str, to: &'a str, search: Option<&'a str>) -> EntryQuery<'a> {
        EntryQuery {
            from,
            to,
            client_id: None,
            project_id: None,
            tag: None,
            search,
            limit: 50,
            offset: 0,
        }
    }

    #[test]
    fn search_matches_the_description_and_escapes_wildcards() {
        let conn = fixture();
        let profile = db::active_profile_id(&conn);

        let page = entries_for(&conn, &profile, &query("2026-11-01", "2026-11-30", Some("אתר")));
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].id, "e0");

        // A "%" typed by the user must match a literal percent sign, not act as a wildcard.
        let percent = entries_for(&conn, &profile, &query("2026-11-01", "2026-11-30", Some("%")));
        assert_eq!(percent.total, 1, "a percent sign is a character, not a wildcard");
        assert_eq!(percent.entries[0].id, "e1");

        let underscore = entries_for(&conn, &profile, &query("2026-11-01", "2026-11-30", Some("_")));
        assert_eq!(underscore.total, 0, "no description contains an underscore");

        // The escape character itself is escaped too, so a path stays a literal search.
        insert_entry(&conn, &profile, "e3", "גיבוי ל-C:\\work", "2026-11-06T09:00:00", true);
        let backslash = entries_for(&conn, &profile, &query("2026-11-01", "2026-11-30", Some("\\")));
        assert_eq!(backslash.total, 1, "a backslash is a character, not an escape");
        assert_eq!(backslash.entries[0].id, "e3");
    }

    #[test]
    fn a_page_reports_the_full_totals_and_whether_more_rows_follow() {
        let conn = fixture();
        let profile = db::active_profile_id(&conn);

        let mut first = query("2026-11-01", "2026-11-30", None);
        first.limit = 2;
        let page = entries_for(&conn, &profile, &first);
        assert_eq!(page.entries.len(), 2, "the page is limited");
        assert_eq!(page.total, 3, "the total is not");
        assert_eq!(page.total_seconds, 10_800, "hours cover every entry");
        assert_eq!(
            page.total_amount, 200.0,
            "money covers only the billable entries"
        );
        assert!(page.has_more);
        assert_eq!(page.entries[0].id, "e2", "newest first");
        assert_eq!(page.entries[1].id, "e1");

        let mut second = query("2026-11-01", "2026-11-30", None);
        second.limit = 2;
        second.offset = 2;
        let page = entries_for(&conn, &profile, &second);
        assert_eq!(page.entries.len(), 1, "the offset skips the rows already shown");
        assert_eq!(page.entries[0].id, "e0");
        assert!(!page.has_more);

        let mut beyond = query("2026-11-01", "2026-11-30", None);
        beyond.offset = 99;
        let empty = entries_for(&conn, &profile, &beyond);
        assert!(empty.entries.is_empty(), "an offset past the end returns no rows");
        assert!(!empty.has_more, "and nothing left to load");
        assert_eq!(empty.total, 3, "the totals still describe the whole range");
    }
}

#[tauri::command]
pub fn start_timer(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: Option<String>,
    description: Option<String>,
    parallel: Option<bool>,
) -> CmdResult<TimerSnapshot> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        begin_entry(
            &conn,
            project_id,
            description,
            String::new(),
            None,
            parallel.unwrap_or(false),
        )?;
    }
    broadcast(&app);
    Ok(timer_snapshot(&app))
}

/// Starts a fresh entry, closing whatever ran before it. Shared by the buttons, the tray menu
/// and "continue last", so all of them price and bill a new entry the same way.
fn begin_entry(
    conn: &Connection,
    project_id: Option<String>,
    description: Option<String>,
    tag: String,
    billable: Option<bool>,
    parallel: bool,
) -> Result<(), String> {
    if parallel {
        // A second timer is for the call that happens while the first task is still open.
        // It is capped, so a stuck timer cannot quietly accumulate a pile of them.
        let open: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE profile_id = ?1 AND ended_at IS NULL",
                params![db::active_profile_id(conn)],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let limit = db::setting_i64(conn, "maxParallelTimers", 2).clamp(1, 8);
        if open >= limit {
            return Err(format!(
                "כבר רצים {open} טיימרים. אפשר להעלות את המגבלה בהגדרות או לעצור אחד מהם"
            ));
        }
    } else {
        let _ = stop_active(conn, None)?;
    }
    let profile = db::active_profile_id(conn);
    let client_id: Option<String> = match &project_id {
        Some(pid) => conn
            .query_row(
                "SELECT client_id FROM projects WHERE id = ?1",
                params![pid],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten(),
        None => None,
    };
    let rate = db::resolve_rate_agorot(conn, project_id.as_deref(), client_id.as_deref(), &profile);
    let description = description.unwrap_or_default().trim().to_string();
    conn.execute(
        "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
            ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, tag, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, ?7, 0, ?8, 0, ?9, ?6)",
        params![
            uuid::Uuid::new_v4().to_string(),
            profile,
            project_id,
            client_id,
            description,
            db::now_str(),
            rate,
            billable.unwrap_or_else(|| db::setting_bool(conn, "billableDefault", true)) as i64,
            tag
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Closes the running entry and returns the number of seconds it was credited with, or
/// `None` when there was nothing to stop.
fn stop_active(conn: &Connection, id: Option<&str>) -> Result<Option<i64>, String> {
    // A pause that is still open ends with the entry: those minutes were not worked.
    let _ = db::manual_resume(conn, id);
    db::sync_active_entry(conn);
    // The rate is read in agorot straight from the row, so the price is computed once,
    // in integers, without a shekel round trip in between.
    let active: Option<(String, i64, i64, String)> = conn
        .query_row(
            "SELECT id, duration_sec, rate_agorot, started_at FROM entries
             WHERE ended_at IS NULL AND (?1 IS NULL OR id = ?1)
             ORDER BY started_at DESC LIMIT 1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .ok()
        .flatten();

    if let Some((id, worked, rate_agorot, started_at)) = active {
        let seconds = worked.max(0);
        let ended_at = db::now_str();
        // The stored duration stays the time actually worked; rounding, the minimum and the
        // night/weekend premiums change what it costs, not how long it took.
        let amount = db::price_amount(conn, &started_at, &ended_at, seconds, rate_agorot);
        conn.execute(
            "UPDATE entries SET ended_at = ?1, duration_sec = ?2, amount_agorot = ?3 WHERE id = ?4",
            params![ended_at, seconds, amount, id],
        )
        .map_err(|e| e.to_string())?;
        return Ok(Some(seconds));
    }
    Ok(None)
}

#[tauri::command]
pub fn stop_timer(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> CmdResult<TimerSnapshot> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let _ = stop_active(&conn, id.as_deref())?;
    }
    broadcast(&app);
    Ok(timer_snapshot(&app))
}

/// Freezes the running timer (lunch, a phone call) instead of stopping it, so the entry stays
/// whole and the paused minutes are never billed.
#[tauri::command]
pub fn pause_timer(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> CmdResult<TimerSnapshot> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        if db::manual_pause(&conn, id.as_deref()).is_none() {
            return Err("אין טיימר פעיל להשהות".into());
        }
    }
    broadcast(&app);
    Ok(timer_snapshot(&app))
}

#[tauri::command]
pub fn resume_timer(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> CmdResult<TimerSnapshot> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        if db::manual_resume(&conn, id.as_deref()).is_none() {
            return Err("הטיימר אינו מושהה".into());
        }
    }
    broadcast(&app);
    Ok(timer_snapshot(&app))
}

/// Starts a new entry that copies the project, description, tag and billable flag of the last
/// finished one — the most common way a day's work is reported.
#[tauri::command]
pub fn continue_last_entry(app: AppHandle, state: State<'_, AppState>) -> CmdResult<TimerSnapshot> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let last: Option<(Option<String>, String, i64, String)> = conn
            .query_row(
                "SELECT project_id, description, billable, tag FROM entries
                 WHERE profile_id = ?1 AND ended_at IS NOT NULL
                 ORDER BY started_at DESC LIMIT 1",
                params![profile],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten();
        let (project_id, description, billable, tag) =
            last.ok_or("אין רשומה קודמת שאפשר להמשיך ממנה")?;
        let description = Some(description).filter(|text| !text.trim().is_empty());
        begin_entry(&conn, project_id, description, tag, Some(billable == 1), false)?;
    }
    broadcast(&app);
    Ok(timer_snapshot(&app))
}

#[tauri::command]
pub fn save_entry(app: AppHandle, state: State<'_, AppState>, entry: EntryInput) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        save_entry_into(&conn, &entry)?;
    }
    broadcast(&app);
    Ok(())
}

/// Checks and stores one entry, without Tauri around it, so a whole day of form edits can be
/// replayed in a test exactly as the screens send them.
fn save_entry_into(conn: &Connection, entry: &EntryInput) -> Result<(), String> {
    let start = entry.started_at.trim().replace(' ', "T");
    let end = entry.ended_at.trim().replace(' ', "T");
    let started = db::parse_local(&start).ok_or("שעת התחלה לא תקינה")?;
    let ended = db::parse_local(&end).ok_or("שעת סיום לא תקינה")?;
    if ended < started {
        return Err("שעת הסיום חייבת להיות אחרי שעת ההתחלה".into());
    }
    // One storage format, whoever sent the values: what goes in is the UTC stamp.
    let start = db::format_stamp(started);
    let end = db::format_stamp(ended);
    let seconds = (ended - started).num_seconds();
    let profile = db::active_profile_id(conn);
    // Two records covering the same minutes would double-bill that time, so a new or
    // edited entry may not overlap any other entry of the same profile.
    if db::overlapping_entries(conn, &profile, entry.id.as_deref(), &start, &end) > 0 {
        return Err("טווח הזמנים חופף לרישומת עבודה אחרת".into());
    }
    let client_id: Option<String> = match &entry.project_id {
        Some(pid) => conn
            .query_row(
                "SELECT client_id FROM projects WHERE id = ?1",
                params![pid],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten(),
        None => None,
    };
    let rate = db::resolve_rate_agorot(conn, entry.project_id.as_deref(), client_id.as_deref(), &profile);
    // A typed entry follows the same billing policy as a stopped timer, so rounding, the
    // minimum and the night/weekend premiums cannot be true for one and ignored by the other.
    let amount = db::price_amount(conn, &start, &end, seconds, rate);

    if let Some(id) = &entry.id {
        conn.execute(
            "UPDATE entries SET project_id = ?1, client_id = ?2, description = ?3, started_at = ?4,
                ended_at = ?5, duration_sec = ?6, rate_agorot = ?7, amount_agorot = ?8,
                billable = ?9, paid = ?10,
                payment_id = CASE WHEN ?10 = 0 THEN NULL ELSE payment_id END,
                tag = ?12
             WHERE id = ?11",
            params![
                entry.project_id,
                client_id,
                entry.description,
                start,
                end,
                seconds,
                rate,
                amount,
                entry.billable as i64,
                entry.paid as i64,
                id,
                entry.tag.trim()
            ],
        )
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, tag, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?6)",
            params![
                uuid::Uuid::new_v4().to_string(),
                profile,
                entry.project_id,
                client_id,
                entry.description,
                start,
                end,
                seconds,
                rate,
                amount,
                entry.billable as i64,
                entry.paid as i64,
                entry.tag.trim()
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    log::info!(target: "entry", "saved {start}..{end} ({seconds}s)");
    Ok(())
}

#[tauri::command]
pub fn delete_entry(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        // Moved to `entries_trash` rather than destroyed. The whole row survives, so an undo
        // restores the same record — same id, same stored rate and amount, same paid state.
        db::archive_row(&conn, "entries", &id)?;
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn restore_entry(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        db::restore_row(&conn, "entries", &id)?;
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn set_entry_paid(app: AppHandle, state: State<'_, AppState>, id: String, paid: bool) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        // Un-marking an entry also forgets the payment that had settled it, so the entry
        // is not silently re-linked the next time that payment is edited.
        conn.execute(
            "UPDATE entries SET paid = ?1,
                payment_id = CASE WHEN ?1 = 1 THEN payment_id ELSE NULL END
             WHERE id = ?2",
            params![paid as i64, id],
        )
        .map_err(|e| e.to_string())?;
    }
    broadcast(&app);
    Ok(())
}

/// Every timer that is open right now, oldest first. The dashboard uses it to show a row per
/// running timer instead of pretending only one can run.
#[tauri::command]
pub fn running_timers(state: State<'_, AppState>) -> CmdResult<Vec<Entry>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    db::sync_active_entry(&conn);
    let profile = db::active_profile_id(&conn);
    let mut stmt = conn
        .prepare(&format!(
            "{ENTRY_SELECT} WHERE e.profile_id = ?1 AND e.ended_at IS NULL
             ORDER BY e.started_at ASC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile], map_entry)
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

/// One query across the things a user actually looks for: a phrase from a note, a client, a
/// project, an expense or a payment. Each kind is capped, so a single noisy table cannot push
/// the useful hit off the list.
#[tauri::command]
pub fn search_all(
    state: State<'_, AppState>,
    query: String,
    limit: Option<i64>,
) -> CmdResult<Vec<SearchHit>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let term = query.trim();
    if term.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let profile = db::active_profile_id(&conn);
    let pattern = like_pattern(term);
    let per_kind = limit.unwrap_or(5).clamp(1, 10);
    let mut hits: Vec<SearchHit> = Vec::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT e.id, e.description, COALESCE(p.name,''), COALESCE(c.name,''), e.started_at,
                e.duration_sec
         FROM entries e
         LEFT JOIN projects p ON p.id = e.project_id
         LEFT JOIN clients c ON c.id = e.client_id
         WHERE e.profile_id = ?1 AND (
            e.description LIKE ?2 ESCAPE '\\' OR p.name LIKE ?2 ESCAPE '\\'
            OR c.name LIKE ?2 ESCAPE '\\' OR e.tag LIKE ?2 ESCAPE '\\')
         ORDER BY e.started_at DESC LIMIT ?3",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, pattern, per_kind], |row| {
            let description: String = row.get(1)?;
            let project: String = row.get(2)?;
            let client: String = row.get(3)?;
            let seconds: i64 = row.get(5)?;
            let title = if !description.trim().is_empty() {
                description
            } else if !project.is_empty() {
                project.clone()
            } else {
                "רשומת זמן".to_string()
            };
            let subtitle = [project, client, duration_label(seconds)]
                .iter()
                .filter(|part| !part.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            Ok(SearchHit {
                kind: "entry".into(),
                id: row.get(0)?,
                title,
                subtitle,
                date: row.get(4)?,
                view: "entries".into(),
            })
        }) {
            hits.extend(rows.flatten());
        }
    }

    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, name, contact, email, phone, created_at FROM clients
         WHERE profile_id = ?1 AND (
            name LIKE ?2 ESCAPE '\\' OR contact LIKE ?2 ESCAPE '\\'
            OR email LIKE ?2 ESCAPE '\\' OR phone LIKE ?2 ESCAPE '\\')
         ORDER BY name LIMIT ?3",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, pattern, per_kind], |row| {
            let contact: String = row.get(2)?;
            let email: String = row.get(3)?;
            let phone: String = row.get(4)?;
            let subtitle = [contact, email, phone]
                .iter()
                .filter(|part| !part.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            Ok(SearchHit {
                kind: "client".into(),
                id: row.get(0)?,
                title: row.get(1)?,
                subtitle,
                date: row.get(5)?,
                view: "clients".into(),
            })
        }) {
            hits.extend(rows.flatten());
        }
    }

    if let Ok(mut stmt) = conn.prepare(
        "SELECT p.id, p.name, p.description, COALESCE(c.name,''), p.created_at
         FROM projects p LEFT JOIN clients c ON c.id = p.client_id
         WHERE p.profile_id = ?1 AND (
            p.name LIKE ?2 ESCAPE '\\' OR p.description LIKE ?2 ESCAPE '\\'
            OR c.name LIKE ?2 ESCAPE '\\')
         ORDER BY p.archived ASC, p.created_at DESC LIMIT ?3",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, pattern, per_kind], |row| {
            let description: String = row.get(2)?;
            let client: String = row.get(3)?;
            let subtitle = [client, description]
                .iter()
                .filter(|part| !part.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            Ok(SearchHit {
                kind: "project".into(),
                id: row.get(0)?,
                title: row.get(1)?,
                subtitle,
                date: row.get(4)?,
                view: "projects".into(),
            })
        }) {
            hits.extend(rows.flatten());
        }
    }

    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, description, category, spent_at FROM expenses
         WHERE profile_id = ?1 AND (
            description LIKE ?2 ESCAPE '\\' OR category LIKE ?2 ESCAPE '\\')
         ORDER BY spent_at DESC LIMIT ?3",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, pattern, per_kind], |row| {
            let description: String = row.get(1)?;
            let category: String = row.get(2)?;
            Ok(SearchHit {
                kind: "expense".into(),
                id: row.get(0)?,
                title: if description.trim().is_empty() {
                    "הוצאה".to_string()
                } else {
                    description
                },
                subtitle: category,
                date: row.get(3)?,
                view: "expenses".into(),
            })
        }) {
            hits.extend(rows.flatten());
        }
    }

    if let Ok(mut stmt) = conn.prepare(
        "SELECT p.id, p.amount_agorot, p.currency, p.note, p.method, p.paid_at, COALESCE(c.name,'')
         FROM payments p LEFT JOIN clients c ON c.id = p.client_id
         WHERE p.profile_id = ?1 AND (
            p.note LIKE ?2 ESCAPE '\\' OR c.name LIKE ?2 ESCAPE '\\' OR p.method LIKE ?2 ESCAPE '\\')
         ORDER BY p.paid_at DESC LIMIT ?3",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, pattern, per_kind], |row| {
            let amount: i64 = row.get(1)?;
            let currency: String = row.get(2)?;
            let note: String = row.get(3)?;
            let client: String = row.get(6)?;
            Ok(SearchHit {
                kind: "payment".into(),
                id: row.get(0)?,
                title: format!(
                    "תשלום {:.2} {currency}",
                    db::to_shekels(amount)
                ),
                subtitle: [client, note].iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · "),
                date: row.get(5)?,
                view: "payments".into(),
            })
        }) {
            hits.extend(rows.flatten());
        }
    }

    Ok(hits)
}

#[tauri::command]
pub fn report(state: State<'_, AppState>, from: String, to: String) -> CmdResult<Report> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    Ok(report_for(&conn, &from, &to))
}

/// Builds the report for a date range. Free of Tauri so it can be unit tested.
fn report_for(conn: &Connection, from: &str, to: &str) -> Report {
    db::sync_active_entry(conn);
    let profile = db::active_profile_id(conn);
    // The range is entered as local dates and compared as the UTC instants those days
    // actually begin and end at, so a late-evening entry never lands in the wrong day.
    let from_ts = db::range_start(from);
    let to_ts = db::range_end(to);

    // Hours cover every entry in the range; money only covers billable entries.
    let (total_seconds, total_earnings, entry_count): (i64, i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(duration_sec),0),
                    COALESCE(SUM(CASE WHEN billable = 1 THEN amount_agorot ELSE 0 END),0), COUNT(*)
             FROM entries WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3",
            params![profile, from_ts, to_ts],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap_or((0, 0, 0));

    let billable_seconds: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(duration_sec),0) FROM entries
             WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3 AND billable = 1",
            params![profile, from_ts, to_ts],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let paid_earnings: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount_agorot),0) FROM entries
             WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3 AND billable = 1 AND paid = 1",
            params![profile, from_ts, to_ts],
            |row| row.get(0),
        )
        .unwrap_or(0);

    let mut by_day = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT date(started_at,'localtime') AS day, COALESCE(SUM(duration_sec),0),
                COALESCE(SUM(CASE WHEN billable = 1 THEN amount_agorot ELSE 0 END),0)
         FROM entries WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3
         GROUP BY day ORDER BY day ASC",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, from_ts, to_ts], |row| {
            let day: String = row.get(0)?;
            let label = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d")
                .map(|d| d.format("%d/%m").to_string())
                .unwrap_or_else(|_| day.clone());
            Ok(SummaryRow {
                key: day,
                label,
                seconds: row.get(1)?,
                earnings: db::to_shekels(row.get::<_, i64>(2)?),
                color: None,
            })
        }) {
            by_day = rows.flatten().collect();
        }
    }

    let mut by_client = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT COALESCE(c.id,''), COALESCE(c.name,'ללא לקוח'), COALESCE(SUM(e.duration_sec),0),
                COALESCE(SUM(CASE WHEN e.billable = 1 THEN e.amount_agorot ELSE 0 END),0)
         FROM entries e LEFT JOIN clients c ON c.id = e.client_id
         WHERE e.profile_id = ?1 AND e.started_at BETWEEN ?2 AND ?3
         GROUP BY COALESCE(c.id,'') ORDER BY 3 DESC",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, from_ts, to_ts], |row| {
            Ok(SummaryRow {
                key: row.get(0)?,
                label: row.get(1)?,
                seconds: row.get(2)?,
                earnings: db::to_shekels(row.get::<_, i64>(3)?),
                color: None,
            })
        }) {
            by_client = rows.flatten().collect();
        }
    }

    let mut by_project = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT COALESCE(p.id,''), COALESCE(p.name,'ללא פרויקט'), COALESCE(SUM(e.duration_sec),0),
                COALESCE(SUM(CASE WHEN e.billable = 1 THEN e.amount_agorot ELSE 0 END),0), p.color
         FROM entries e LEFT JOIN projects p ON p.id = e.project_id
         WHERE e.profile_id = ?1 AND e.started_at BETWEEN ?2 AND ?3
         GROUP BY COALESCE(p.id,'') ORDER BY 3 DESC",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, from_ts, to_ts], |row| {
            Ok(SummaryRow {
                key: row.get(0)?,
                label: row.get(1)?,
                seconds: row.get(2)?,
                earnings: db::to_shekels(row.get::<_, i64>(3)?),
                color: row.get(4)?,
            })
        }) {
            by_project = rows.flatten().collect();
        }
    }

    let mut by_tag = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT COALESCE(NULLIF(e.tag,''),'ללא תגית') AS tag,
                COALESCE(SUM(e.duration_sec),0),
                COALESCE(SUM(CASE WHEN e.billable = 1 THEN e.amount_agorot ELSE 0 END),0)
         FROM entries e WHERE e.profile_id = ?1 AND e.started_at BETWEEN ?2 AND ?3
         GROUP BY tag ORDER BY 2 DESC",
    ) {
        if let Ok(rows) = stmt.query_map(params![profile, from_ts, to_ts], |row| {
            Ok(SummaryRow {
                key: row.get(0)?,
                label: row.get(0)?,
                seconds: row.get(1)?,
                earnings: db::to_shekels(row.get::<_, i64>(2)?),
                color: None,
            })
        }) {
            by_tag = rows.flatten().collect();
        }
    }

    // The row list used to travel with the report, even though no screen read it: at twenty
    // thousand entries that was megabytes of JSON built per view. The CSV export streams its
    // own rows instead, and the screens use the paginated journal when they need entries.

    // Profit is what the report was missing: income minus the money spent to earn it.
    let total_expenses = db::expense_total(conn, &profile, &from_ts, &to_ts);

    Report {
        from: from.to_string(),
        to: to.to_string(),
        total_seconds,
        billable_seconds,
        total_earnings: db::to_shekels(total_earnings),
        paid_earnings: db::to_shekels(paid_earnings),
        unpaid_earnings: db::to_shekels(total_earnings - paid_earnings),
        total_expenses: db::to_shekels(total_expenses),
        profit: db::to_shekels(crate::core::profit_agorot(total_earnings, total_expenses)),
        entry_count,
        by_day,
        by_client,
        by_project,
        by_tag,
    }
}

#[cfg(test)]
mod report_tests {
    use super::*;

    /// A seeded in-memory database with the production schema, shared by the unit tests.
    fn fixture() -> Connection {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        conn.execute(
            "INSERT INTO clients (id, profile_id, name, created_at)
             VALUES ('c1', ?1, 'client', '2026-01-01T00:00:00')",
            params![profile],
        )
        .expect("client");
        conn.execute(
            "INSERT INTO projects (id, profile_id, client_id, name, created_at)
             VALUES ('pr1', ?1, 'c1', 'project', '2026-01-01T00:00:00')",
            params![profile],
        )
        .expect("project");

        // Billable and still unpaid.
        insert_entry(&conn, &profile, "b1", "2026-11-02T09:00:00", 3600, 10_000, true, false);
        // Not billable but priced: this is the money that must not leak into the totals.
        insert_entry(&conn, &profile, "nb1", "2026-11-02T13:00:00", 7200, 20_000, false, false);
        // Billable and paid.
        insert_entry(&conn, &profile, "b2", "2026-11-03T10:00:00", 1800, 5_000, true, true);
        // A whole day of non-billable work.
        insert_entry(&conn, &profile, "nb2", "2026-11-04T10:00:00", 3600, 9_000, false, false);
        // Non-billable and flagged as paid.
        insert_entry(&conn, &profile, "nb3", "2026-11-05T10:00:00", 3600, 7_000, false, true);

        conn
    }

    fn insert_entry(
        conn: &Connection,
        profile_id: &str,
        id: &str,
        started_at: &str,
        duration_sec: i64,
        amount_agorot: i64,
        billable: bool,
        paid: bool,
    ) {
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
             VALUES (?1, ?2, 'pr1', 'c1', '', ?3, ?3, ?4, 10000, ?5, ?6, ?7, ?3)",
            params![
                id,
                profile_id,
                started_at,
                duration_sec,
                amount_agorot,
                billable as i64,
                paid as i64
            ],
        )
        .expect("entry");
    }

    fn row<'a>(rows: &'a [SummaryRow], key: &str) -> &'a SummaryRow {
        rows.iter().find(|row| row.key == key).expect("row")
    }

    #[test]
    fn report_counts_hours_from_every_entry_but_money_only_from_billable_ones() {
        let conn = fixture();
        let report = report_for(&conn, "2026-11-01", "2026-11-30");

        assert_eq!((report.from.as_str(), report.to.as_str()), ("2026-11-01", "2026-11-30"));
        assert_eq!(report.entry_count, 5);
        assert_eq!(report.total_seconds, 19_800, "every entry counts towards the hours");
        assert_eq!(report.billable_seconds, 5_400, "3600 + 1800");
        assert_eq!(report.total_earnings, 150.0, "100 + 50, not the 460 stored on all five");
        assert_eq!(report.paid_earnings, 50.0, "the paid non-billable 70 is not earnings");
        assert_eq!(report.unpaid_earnings, 100.0);

        let day = row(&report.by_day, "2026-11-02");
        assert_eq!(day.seconds, 10_800, "the non-billable 7200s still shows up as hours");
        assert_eq!(day.earnings, 100.0, "but only the billable 100 is money");
        assert_eq!(row(&report.by_day, "2026-11-04").seconds, 3_600);
        assert_eq!(row(&report.by_day, "2026-11-04").earnings, 0.0);

        let client = row(&report.by_client, "c1");
        assert_eq!(client.seconds, 19_800);
        assert_eq!(client.earnings, 150.0);

        let project = row(&report.by_project, "pr1");
        assert_eq!(project.seconds, 19_800);
        assert_eq!(project.earnings, 150.0);
    }

    #[test]
    fn report_shows_hours_but_no_money_for_a_non_billable_day() {
        let conn = fixture();
        let report = report_for(&conn, "2026-11-04", "2026-11-04");

        assert_eq!(report.entry_count, 1);
        assert_eq!(report.total_seconds, 3_600, "the hours are still reported");
        assert_eq!(report.billable_seconds, 0);
        assert_eq!(report.total_earnings, 0.0);
        assert_eq!(report.paid_earnings, 0.0);
        assert_eq!(report.unpaid_earnings, 0.0, "nothing is outstanding either");
        assert_eq!(row(&report.by_day, "2026-11-04").earnings, 0.0);
        assert_eq!(row(&report.by_client, "c1").earnings, 0.0);
        assert_eq!(row(&report.by_project, "pr1").earnings, 0.0);
    }
}

#[tauri::command]
pub fn export_report_csv(app: AppHandle, state: State<'_, AppState>, from: String, to: String) -> CmdResult<String> {
    require_unlocked(&state)?;
    let mut csv = String::from("\u{feff}תאריך,התחלה,סיום,לקוח,פרויקט,תיאור,שעות,תעריף,סכום,לחיוב,שולם\n");
    {
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let mut stmt = conn
            .prepare(&format!(
                "{ENTRY_SELECT} WHERE e.profile_id = ?1 AND e.started_at BETWEEN ?2 AND ?3
                 ORDER BY e.started_at ASC"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(
                params![profile, db::range_start(&from), db::range_end(&to)],
                map_entry,
            )
            .map_err(|e| e.to_string())?;
        for entry in rows.flatten() {
        let hours = (entry.duration_sec as f64 / 3600.0 * 100.0).round() / 100.0;
        let row = [
            entry.started_at[..10].to_string(),
            entry.started_at[11..16].to_string(),
            entry
                .ended_at
                .as_ref()
                .map(|e| e.get(11..16).unwrap_or("").to_string())
                .unwrap_or_default(),
            entry.client_name.clone().unwrap_or_default(),
            entry.project_name.clone().unwrap_or_default(),
            entry.description.clone(),
            format!("{hours:.2}"),
            format!("{:.2}", entry.rate),
            format!("{:.2}", entry.amount),
            if entry.billable { "כן" } else { "לא" }.to_string(),
            if entry.paid { "כן" } else { "לא" }.to_string(),
        ];
        csv.push_str(
            &row.iter()
                .map(|cell| format!("\"{}\"", cell.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(","),
        );
            csv.push('\n');
        }
    }

    let dir = dirs_backup_dir(&app)?;
    let path = dir.join(format!("worktime-report-{from}-{to}.csv"));
    std::fs::write(&path, csv).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// The payment ledger as a CSV, for an accountant who asks "how much came in this year"
/// rather than for the hours behind it.
#[tauri::command]
pub fn export_payments_csv(
    app: AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> CmdResult<String> {
    let rows: Vec<(String, String, String, String, i64, String, String)> = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let mut stmt = conn
            .prepare(
                "SELECT pm.paid_at, COALESCE(c.name,''), COALESCE(p.name,''), pm.method,
                        pm.amount_agorot, pm.currency, pm.note
                 FROM payments pm
                 LEFT JOIN clients c ON c.id = pm.client_id
                 LEFT JOIN projects p ON p.id = pm.project_id
                 WHERE pm.profile_id = ?1 AND substr(pm.paid_at,1,10) BETWEEN ?2 AND ?3
                 ORDER BY pm.paid_at ASC",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map(params![profile, from, to], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        mapped.flatten().collect()
    };

    let cell = |value: &str| format!("\"{}\"", value.replace('"', "\"\""));
    let mut csv = String::from("\u{feff}תאריך,לקוח,פרויקט,אמצעי,סכום,מטבע,הערה\n");
    for (paid_at, client, project, method, amount, currency, note) in rows {
        let day = paid_at.get(..10).unwrap_or(&paid_at).to_string();
        let line = [
            cell(&day),
            cell(&client),
            cell(&project),
            cell(&method),
            format!("{:.2}", db::to_shekels(amount)),
            cell(&currency),
            cell(&note),
        ]
        .join(",");
        csv.push_str(&line);
        csv.push('\n');
    }

    let dir = dirs_backup_dir(&app)?;
    let path = dir.join(format!("worktime-payments-{from}-{to}.csv"));
    std::fs::write(&path, csv).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// Replaces all data with a local JSON backup. The current state is written to the backups
/// folder first, so a restore of the wrong file can itself be undone.
#[tauri::command]
pub fn restore_backup(app: AppHandle, json: String) -> CmdResult<String> {
    log::info!(target: "backup", "restoring from {} bytes", json.len());
    let safety = write_safety_backup(&app)?;
    {
        let state = app.state::<AppState>();
        let mut conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        crate::backup::import_json(&mut conn, &json)?;
    }
    broadcast(&app);
    Ok(safety)
}

/// Imports hours from a CSV (Toggl/Clockify/Excel export) into the active profile.
#[tauri::command]
pub fn import_entries_csv(
    app: AppHandle,
    state: State<'_, AppState>,
    raw: String,
) -> CmdResult<ImportSummary> {
    let report = {
        let mut conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        db::import_entries_csv(&mut conn, &profile, &raw)?
    };
    broadcast(&app);
    Ok(ImportSummary {
        imported: report.imported,
        skipped: report.skipped,
        clients_created: report.clients_created,
        projects_created: report.projects_created,
    })
}

/// Downloads a release installer and starts it, so updating is one click instead of a trip to
/// the browser. Only GitHub's own download hosts are accepted, so a tampered release URL
/// cannot point the app at an arbitrary executable.
fn is_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    url: String,
    signature_url: Option<String>,
) -> CmdResult<String> {
    if !is_github_url(&url) {
        return Err("כתובת ההורדה אינה של GitHub".into());
    }
    let response = reqwest::get(&url).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("ההורדה נכשלה ({})", response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;

    // Nothing downloaded from the network runs on this machine before its signature proves
    // that the release owner built it. A release without a signature is a manual download
    // from the release page, never a silent installer.
    let signature_url = signature_url.ok_or(
        "המהדורה הזו לא פורסמה עם חתימה, ולכן לא ניתן להתקין אותה מתוך התוכנה. אפשר להוריד אותה מדף המהדורה.",
    )?;
    if !is_github_url(&signature_url) {
        return Err("כתובת החתימה אינה של GitHub".into());
    }
    let signature = reqwest::get(&signature_url)
        .await
        .map_err(|e| format!("לא ניתן להוריד את החתימה: {e}"))?
        .text()
        .await
        .map_err(|e| format!("החתימה אינה קריאה: {e}"))?;
    crate::updates::verify_installer(&bytes, &signature)
        .map_err(|e| format!("העדכון לא עבר אימות חתימה ולא יורד: {e}"))?;
    log::info!(target: "update", "installer verified ({} bytes)", bytes.len());
    let name = url
        .rsplit('/')
        .next()
        .unwrap_or("worktime-update.exe")
        .split('?')
        .next()
        .unwrap_or("worktime-update.exe")
        .replace(['/', '\\'], "");
    let name = if name.is_empty() { "worktime-update.exe".to_string() } else { name };
    let dir = dirs_backup_dir(&app)?.join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        std::process::Command::new(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(path.to_string_lossy().to_string())
}

fn dirs_backup_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    // A test run keeps its exports beside its own database instead of the user's Documents.
    if let Some(dir) = crate::e2e_data_dir().ok().flatten() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        return Ok(dir);
    }
    let base = app
        .path()
        .document_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| e.to_string())?;
    let dir = base.join("WorkTime");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[tauri::command]
pub fn list_payments(state: State<'_, AppState>) -> CmdResult<Vec<Payment>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let mut stmt = conn
        .prepare(
            "SELECT pm.id, pm.profile_id, pm.client_id, c.name, pm.project_id, p.name,
                    pm.amount_agorot, pm.currency, pm.method, pm.note, pm.paid_at, pm.created_at,
                    pm.rate_to_base, pm.base_amount_agorot
             FROM payments pm
             LEFT JOIN clients c ON c.id = pm.client_id
             LEFT JOIN projects p ON p.id = pm.project_id
             WHERE pm.profile_id = ?1 ORDER BY pm.paid_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile], |row| {
            Ok(Payment {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                client_id: row.get(2)?,
                client_name: row.get(3)?,
                project_id: row.get(4)?,
                project_name: row.get(5)?,
                amount: db::to_shekels(row.get(6)?),
                currency: row.get(7)?,
                method: row.get(8)?,
                note: row.get(9)?,
                paid_at: row.get(10)?,
                created_at: row.get(11)?,
                rate_to_base: row.get(12)?,
                base_amount: db::to_shekels(row.get::<_, i64>(13)?),
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub fn save_payment(app: AppHandle, state: State<'_, AppState>, payment: PaymentInput) -> CmdResult<PaymentSettlement> {
    let (settled, uncovered) = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let id = payment
            .id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let draft = db::PaymentDraft {
            client_id: payment.client_id.as_deref(),
            project_id: payment.project_id.as_deref(),
            amount: payment.amount,
            currency: &payment.currency,
            rate_to_base: payment.rate_to_base.unwrap_or(1.0),
            method: &payment.method,
            note: &payment.note,
            paid_at: &payment.paid_at,
            mark_entries_paid: payment.mark_entries_paid,
        };
        log::info!(
            target: "payment",
            "payment {id}: {:.2} {} -> {} agorot",
            payment.amount,
            payment.currency,
            db::to_agorot(payment.amount)
        );
        db::save_payment(&conn, &profile, &id, &draft)?
    };
    broadcast(&app);
    Ok(PaymentSettlement {
        settled: db::to_shekels(settled),
        uncovered: db::to_shekels(uncovered),
    })
}

#[tauri::command]
pub fn delete_payment(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        db::delete_payment(&conn, &id)?;
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn restore_payment(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        db::restore_payment(&conn, &id)?;
    }
    broadcast(&app);
    Ok(())
}

/// The notification centre of the active profile only. A reminder raised in one profile says
/// nothing about another business, and the unread badge in the UI is derived from this list.
#[tauri::command]
pub fn list_notifications(state: State<'_, AppState>) -> CmdResult<Vec<NotificationItem>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let rows = db::notifications_for(&conn, &profile, 120).map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|row| NotificationItem {
            id: row.id,
            title: row.title,
            body: row.body,
            kind: row.kind,
            created_at: row.created_at,
            read: row.read,
        })
        .collect())
}

#[tauri::command]
pub fn mark_notification(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    read: bool,
) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        conn.execute(
            "UPDATE notifications SET read = ?1 WHERE id = ?2 AND profile_id = ?3",
            params![read as i64, id, profile],
        )
        .map_err(|e| e.to_string())?;
    }
    // The unread count sits in the sidebar, outside this screen.
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn clear_notifications(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        db::clear_notifications(&conn, &profile).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("state-changed", ());
    Ok(())
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: std::collections::HashMap<String, String>) -> CmdResult<std::collections::HashMap<String, String>> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        for (key, value) in &settings {
            db::set_setting(&conn, key, value).map_err(|e| e.to_string())?;
        }

        if let Some(value) = settings.get("autostart") {
            let enabled = value == "true";
            let manager = app.autolaunch();
            let result = if enabled { manager.enable() } else { manager.disable() };
            let _ = result;
        }
    }

    if let Some(value) = settings.get("globalHotkeyEnabled") {
        crate::apply_hotkey(&app, value == "true");
    }

    if let Some(value) = settings.get("floatingEnabled") {
        let _ = crate::set_floating_visible(&app, value == "true");
    }
    apply_floating_options(&app);
    let _ = app.emit("settings-changed", ());
    let _ = app.emit("state-changed", ());
    crate::tray::refresh(&app);
    require_unlocked(&state)?;
    let conn = lock(&state);
    Ok(db::all_settings(&conn))
}

fn apply_floating_options(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("floating") {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let on_top = db::setting_bool(&conn, "floatingAlwaysOnTop", true);
        let _ = window.set_always_on_top(on_top);
    }
    let _ = app.emit("floating-options", ());
}

#[tauri::command]
pub fn save_profile(app: AppHandle, state: State<'_, AppState>, profile: ProfileInput) -> CmdResult<Profile> {
    let name = profile.name.trim().to_string();
    if name.is_empty() {
        return Err("יש להזין שם פרופיל".into());
    }
    let id = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let id = profile.id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM profiles WHERE id = ?1", params![id], |row| row.get(0))
            .unwrap_or(0);
        let currency = profile
            .currency
            .clone()
            .unwrap_or_else(|| db::setting_or(&conn, "currency", "ILS"));
        let color = profile.color.clone().unwrap_or_else(|| "#7c9cff".into());
        if exists > 0 {
            conn.execute(
                "UPDATE profiles SET name = ?1, hourly_rate_agorot = ?2, currency = ?3, color = ?4
                 WHERE id = ?5",
                params![
                    name,
                    db::to_agorot(profile.hourly_rate),
                    currency,
                    color,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        } else {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))
                .unwrap_or(0);
            conn.execute(
                "INSERT INTO profiles (id, name, hourly_rate_agorot, currency, color, is_active,
                    created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    name,
                    db::to_agorot(profile.hourly_rate),
                    currency,
                    color,
                    (count == 0) as i64,
                    db::now_str()
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        id
    };
    broadcast(&app);
    require_unlocked(&state)?;
    let conn = lock(&state);
    conn.query_row(
        "SELECT id, name, hourly_rate_agorot, currency, color, is_active, created_at, 0
         FROM profiles WHERE id = ?1",
        params![id],
        |row| {
            Ok(Profile {
                id: row.get(0)?,
                name: row.get(1)?,
                hourly_rate: db::to_shekels(row.get(2)?),
                currency: row.get(3)?,
                color: row.get(4)?,
                is_active: row.get::<_, i64>(5)? == 1,
                created_at: row.get(6)?,
                total_seconds: 0,
            })
        },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_profile(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM profiles", [], |row| row.get(0))
            .unwrap_or(0);
        if count <= 1 {
            return Err("לא ניתן למחוק את הפרופיל היחיד במערכת".into());
        }
        let was_active: i64 = conn
            .query_row(
                "SELECT is_active FROM profiles WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        conn.execute("DELETE FROM entries WHERE profile_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM payments WHERE profile_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM projects WHERE profile_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM clients WHERE profile_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM profiles WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        if was_active == 1 {
            if let Ok(next) = conn.query_row("SELECT id FROM profiles LIMIT 1", [], |row| {
                row.get::<_, String>(0)
            }) {
                conn.execute("UPDATE profiles SET is_active = 1 WHERE id = ?1", params![next])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    broadcast(&app);
    Ok(())
}

/// Minutes and hours as a short Hebrew label, for notification bodies.
fn duration_label(seconds: i64) -> String {
    let minutes = (seconds.max(0) + 30) / 60;
    if minutes >= 60 {
        format!("{} ש׳ ו-{} דק׳", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} דק׳")
    }
}

#[tauri::command]
pub fn switch_profile(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        // Choosing the profile that is already active must not stop the running timer.
        if db::active_profile_id(&conn) == id {
            return Ok(());
        }
        // Switching closes the running entry; say so in the profile that owned it, because
        // otherwise the timer just disappears and the time looks lost.
        let owner: Option<String> = conn
            .query_row(
                "SELECT profile_id FROM entries WHERE ended_at IS NULL
                 ORDER BY started_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let stopped = stop_active(&conn, None)?;
        conn.execute("UPDATE profiles SET is_active = 0", [])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE profiles SET is_active = 1 WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        if let (Some(owner), Some(seconds)) = (owner, stopped) {
            let _ = db::push_notification(
                &conn,
                &owner,
                "הטיימר הופסק עם החלפת הפרופיל",
                &format!(
                    "רשומת העבודה נסגרה ונשמרה ({}). הפעם הבאה תמשיך בפרופיל החדש.",
                    duration_label(seconds)
                ),
                "warning",
            );
        }
    }
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn set_floating(app: AppHandle, state: State<'_, AppState>, visible: bool) -> CmdResult<bool> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        db::set_setting(&conn, "floatingEnabled", if visible { "true" } else { "false" })
            .map_err(|e| e.to_string())?;
    }
    let result = crate::set_floating_visible(&app, visible)?;
    crate::tray::refresh(&app);
    let _ = app.emit("state-changed", ());
    Ok(result)
}

#[tauri::command]
pub fn timer(state: State<'_, AppState>) -> CmdResult<TimerSnapshot> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    Ok(snapshot_of(&conn))
}

#[tauri::command]
pub async fn check_updates(app: AppHandle, force: Option<bool>) -> CmdResult<UpdateInfo> {
    let (repo, current) = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        (
            db::setting_or(&conn, "updateRepo", "Lev-Good/worktime"),
            app.package_info().version.to_string(),
        )
    };
    let info = crate::updates::check(&repo, &current).await.map_err(|e| e)?;
    {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let _ = db::set_setting(&conn, "lastUpdateCheck", &db::now_str());
        if info.has_update && force.unwrap_or(false) {
            let _ = db::push_notification(
                &conn,
                &db::active_profile_id(&conn),
                &format!("גרסה חדשה זמינה: {}", info.latest_version),
                "עדכון התוכנה זמין להורדה מדף המהדורה בגיטהאב.",
                "update",
            );
        }
    }
    Ok(info)
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("כתובת לא חוקית".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::flush_floating_position(&app);
    app.exit(0);
}

/// Writes a full export to the local backups folder and returns its path.
///
/// Used both by the manual backup button and by the Google Drive restore, which saves the
/// current data here before replacing everything.
fn backups_dir(app: &AppHandle) -> CmdResult<std::path::PathBuf> {
    let dir = dirs_backup_dir(app)?.join("backups");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn write_backup_with_prefix(app: &AppHandle, prefix: &str) -> CmdResult<String> {
    let json = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        crate::backup::export_json(&conn)?
    };
    let dir = backups_dir(app)?;
    let path = dir.join(format!(
        "{prefix}-{}.json",
        Local::now().format("%Y%m%d-%H%M%S")
    ));
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    // The home screen shows whether backups are actually happening; a manual one counts too.
    let state = app.state::<AppState>();
    {
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let _ = db::set_setting(&conn, "lastBackupAt", &db::now_str());
    }
    log::info!(target: "backup", "local backup written to {}", path.display());
    Ok(path.to_string_lossy().to_string())
}

/// Keeps the newest `backupKeep` regular backups and removes older ones, so there is a
/// history to go back to without the folder growing forever. Files written just before a
/// restore are kept separately, because they are the way back from a wrong restore.
fn prune_local_backups(app: &AppHandle) -> CmdResult<()> {
    let keep = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db::setting_i64(&conn, "backupKeep", 10).clamp(1, 100) as usize
    };
    let dir = backups_dir(app)?;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with("worktime-") && name.ends_with(".json"))
                .unwrap_or(false)
        })
        .collect();
    // Names carry a sortable timestamp, so lexical order is chronological order.
    files.sort();
    while files.len() > keep {
        let oldest = files.remove(0);
        let _ = std::fs::remove_file(oldest);
    }
    Ok(())
}

pub(crate) fn write_local_backup(app: &AppHandle) -> CmdResult<String> {
    let path = write_backup_with_prefix(app, "worktime")?;
    prune_local_backups(app)?;
    Ok(path)
}

/// The state of the data just before a restore, so restoring the wrong file is itself
/// undoable.
fn write_safety_backup(app: &AppHandle) -> CmdResult<String> {
    write_backup_with_prefix(app, "before-restore")
}

/// `20261130-120000` in a backup file name as `30/11/2026 12:00`, for the history list.
fn backup_display_time(name: &str) -> String {
    let stem = name.trim_end_matches(".json");
    let parts: Vec<&str> = stem.rsplit('-').take(2).collect();
    if parts.len() != 2 {
        return String::new();
    }
    let time = chrono::NaiveTime::parse_from_str(parts[0], "%H%M%S");
    let date = chrono::NaiveDate::parse_from_str(parts[1], "%Y%m%d");
    match (date, time) {
        (Ok(date), Ok(time)) => format!(
            "{} {}",
            date.format("%d/%m/%Y"),
            time.format("%H:%M")
        ),
        _ => String::new(),
    }
}

/// Resolves a backup name inside the backups folder, refusing anything that could point
/// somewhere else on disk.
fn local_backup_path(app: &AppHandle, name: &str) -> CmdResult<std::path::PathBuf> {
    let clean = name.trim();
    if clean.is_empty()
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
        || !clean.ends_with(".json")
    {
        return Err("שם קובץ הגיבוי אינו תקין".into());
    }
    let path = backups_dir(app)?.join(clean);
    if !path.is_file() {
        return Err("קובץ הגיבוי לא נמצא".into());
    }
    Ok(path)
}

#[tauri::command]
pub fn list_local_backups(app: AppHandle) -> CmdResult<Vec<LocalBackup>> {
    let dir = backups_dir(&app)?;
    let mut files: Vec<LocalBackup> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".json") {
                return None;
            }
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            Some(LocalBackup {
                created_at: backup_display_time(&name),
                name,
                size,
            })
        })
        .collect();
    // Newest first; the timestamp in the name is what the list sorts by.
    files.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(files)
}

/// Opens a backup and reports what is inside it, without touching the live data.
#[tauri::command]
pub fn verify_local_backup(app: AppHandle, name: String) -> CmdResult<BackupCheck> {
    let path = local_backup_path(&app, &name)?;
    let json = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let check = crate::backup::inspect_json(&json)?;
    Ok(BackupCheck {
        schema: check.schema,
        exported_at: check.exported_at,
        profiles: check.profiles,
        clients: check.clients,
        projects: check.projects,
        entries: check.entries,
        payments: check.payments,
        expenses: check.expenses,
    })
}

/// Point-in-time restore: brings the data back to the moment a listed backup was written.
/// The current state is saved first, so this too can be undone.
#[tauri::command]
pub fn restore_local_backup(app: AppHandle, name: String) -> CmdResult<String> {
    let path = local_backup_path(&app, &name)?;
    let json = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    // Never replace real data with a file that cannot be read back.
    crate::backup::inspect_json(&json)?;
    let safety = write_safety_backup(&app)?;
    {
        let state = app.state::<AppState>();
        let mut conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        crate::backup::import_json(&mut conn, &json)?;
    }
    broadcast(&app);
    log::info!(target: "backup", "restored local backup {name}");
    Ok(safety)
}

#[tauri::command]
pub fn backup_local(app: AppHandle) -> CmdResult<String> {
    write_local_backup(&app)
}

#[tauri::command]
pub fn notify(app: AppHandle, state: State<'_, AppState>, title: String, body: String) -> CmdResult<()> {
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        if !db::setting_bool(&conn, "notificationsEnabled", true) {
            return Ok(());
        }
        let profile = db::active_profile_id(&conn);
        let _ = db::push_notification(&conn, &profile, &title, &body, "info");
    }
    let _ = app
        .notification()
        .builder()
        .title(&title)
        .body(&body)
        .show();
    let _ = app.emit("state-changed", ());
    Ok(())
}

// ------------------------------------------------------------------------------- the guard

const LOCKED_MESSAGE: &str = "התוכנה נעולה — יש להזין סיסמה כדי להמשיך";

/// Every data command goes through here first. The UI lock screen is the polite part; this is
/// the part that decides, so a locked app cannot be read through the IPC bridge either.
fn require_unlocked(state: &State<'_, AppState>) -> CmdResult<()> {
    if *state.locked.lock().unwrap_or_else(|e| e.into_inner()) {
        return Err(LOCKED_MESSAGE.into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------- app lock

#[tauri::command]
pub fn lock_status(state: State<'_, AppState>) -> CmdResult<LockStatus> {
    // Deliberately not guarded: this is what the lock screen asks while the app is locked.
    let conn = lock(&state);
    let enabled = db::setting_bool(&conn, "passwordEnabled", false)
        && !db::setting_or(&conn, "passwordHash", "").is_empty();
    let locked = *state.locked.lock().unwrap_or_else(|e| e.into_inner());
    Ok(LockStatus {
        enabled,
        locked,
        hint: db::setting_or(&conn, "passwordHint", ""),
    })
}

#[tauri::command]
pub fn unlock(state: State<'_, AppState>, password: String) -> CmdResult<bool> {
    let stored = {
        let conn = lock(&state);
        db::setting_or(&conn, "passwordHash", "")
    };
    if !crate::password::verify(&password, &stored) {
        log::warn!(target: "lock", "unlock refused: wrong password");
        return Ok(false);
    }
    *state.locked.lock().unwrap_or_else(|e| e.into_inner()) = false;
    log::info!(target: "lock", "unlocked");
    Ok(true)
}

/// Sets or replaces the lock password. Changing an existing one requires knowing it.
#[tauri::command]
pub fn set_password(
    state: State<'_, AppState>,
    current: String,
    password: String,
    hint: String,
) -> CmdResult<()> {
    require_unlocked(&state)?;
    crate::password::validate(&password)?;
    require_unlocked(&state)?;
    let conn = lock(&state);
    let existing = db::setting_or(&conn, "passwordHash", "");
    if !existing.is_empty() && !crate::password::verify(&current, &existing) {
        return Err("הסיסמה הנוכחית אינה נכונה".into());
    }
    let hash = crate::password::hash(&password)?;
    db::set_setting(&conn, "passwordHash", &hash).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "passwordHint", hint.trim()).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "passwordEnabled", "true").map_err(|e| e.to_string())?;
    log::info!(target: "lock", "password set");
    Ok(())
}

#[tauri::command]
pub fn clear_password(state: State<'_, AppState>, current: String) -> CmdResult<()> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let existing = db::setting_or(&conn, "passwordHash", "");
    if !existing.is_empty() && !crate::password::verify(&current, &existing) {
        return Err("הסיסמה הנוכחית אינה נכונה".into());
    }
    db::set_setting(&conn, "passwordHash", "").map_err(|e| e.to_string())?;
    db::set_setting(&conn, "passwordHint", "").map_err(|e| e.to_string())?;
    db::set_setting(&conn, "passwordEnabled", "false").map_err(|e| e.to_string())?;
    *state.locked.lock().unwrap_or_else(|e| e.into_inner()) = false;
    log::info!(target: "lock", "password cleared");
    Ok(())
}

// ----------------------------------------------------------------------------- expenses

#[tauri::command]
pub fn list_expenses(state: State<'_, AppState>) -> CmdResult<Vec<Expense>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let mut stmt = conn
        .prepare(
            "SELECT e.id, e.profile_id, e.project_id, p.name, e.client_id, c.name, e.category,
                    e.description, e.amount_agorot, e.spent_at, e.billable, e.created_at
             FROM expenses e
             LEFT JOIN projects p ON p.id = e.project_id
             LEFT JOIN clients c ON c.id = e.client_id
             WHERE e.profile_id = ?1 ORDER BY e.spent_at DESC, e.created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile], |row| {
            Ok(Expense {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                project_id: row.get(2)?,
                project_name: row.get(3)?,
                client_id: row.get(4)?,
                client_name: row.get(5)?,
                category: row.get(6)?,
                description: row.get(7)?,
                amount: db::to_shekels(row.get(8)?),
                spent_at: row.get(9)?,
                billable: row.get::<_, i64>(10)? == 1,
                created_at: row.get(11)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub fn save_expense(
    app: AppHandle,
    state: State<'_, AppState>,
    expense: ExpenseInput,
) -> CmdResult<String> {
    require_unlocked(&state)?;
    let id = {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        let draft = db::ExpenseDraft {
            project_id: expense.project_id.as_deref(),
            client_id: expense.client_id.as_deref(),
            category: &expense.category,
            description: &expense.description,
            amount: expense.amount,
            spent_at: &expense.spent_at,
        };
        db::save_expense(&conn, &profile, expense.id.as_deref(), &draft)?
    };
    log::info!(target: "expenses", "expense saved {id}");
    broadcast(&app);
    Ok(id)
}

#[tauri::command]
pub fn delete_expense(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    require_unlocked(&state)?;
    {
        let conn = lock(&state);
        let profile = db::active_profile_id(&conn);
        db::delete_expense(&conn, &profile, &id)?;
    }
    log::info!(target: "expenses", "expense archived {id}");
    broadcast(&app);
    Ok(())
}

#[tauri::command]
pub fn restore_expense(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    require_unlocked(&state)?;
    {
        let conn = lock(&state);
        db::restore_row(&conn, "expenses", &id)?;
    }
    broadcast(&app);
    Ok(())
}

// ------------------------------------------------------------------------------ forecasts

/// Projects each budgeted project's spend to the end of the month, so the alert arrives while
/// there is still time to act on it instead of after the money is gone.
#[tauri::command]
pub fn budget_forecast(state: State<'_, AppState>) -> CmdResult<Vec<BudgetForecastRow>> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let profile = db::active_profile_id(&conn);
    let (day, days) = db::month_progress();
    let from = db::month_start();
    let to = db::today_end();

    let mut stmt = conn
        .prepare(
            "SELECT p.id, p.name, p.budget_agorot,
                    COALESCE((SELECT SUM(e.amount_agorot) FROM entries e
                              WHERE e.project_id = p.id AND e.billable = 1
                                AND e.started_at BETWEEN ?2 AND ?3),0)
             FROM projects p
             WHERE p.profile_id = ?1 AND p.budget_agorot > 0 AND p.archived = 0
             ORDER BY p.name COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let rows: Vec<(String, String, i64, i64)> = stmt
        .query_map(params![profile, from, to], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();

    Ok(rows
        .into_iter()
        .map(|(project_id, name, budget, spent)| {
            let forecast = crate::core::budget_forecast(budget, spent, day, days);
            BudgetForecastRow {
                project_id,
                name,
                budget: db::to_shekels(budget),
                spent: db::to_shekels(spent),
                projected: db::to_shekels(forecast.projected_agorot),
                state: match forecast.state {
                    crate::core::BudgetState::Over => "over",
                    crate::core::BudgetState::Watch => "watch",
                    crate::core::BudgetState::Safe => "safe",
                    crate::core::BudgetState::Unset => "unset",
                }
                .to_string(),
                days_until_over: forecast.days_until_over,
            }
        })
        .collect())
}

// -------------------------------------------------------------------------- backup health

#[tauri::command]
pub fn backup_health(state: State<'_, AppState>) -> CmdResult<BackupHealth> {
    require_unlocked(&state)?;
    let conn = lock(&state);
    let enabled = db::setting_bool(&conn, "backupEnabled", false);
    let drive_connected = !db::setting_or(&conn, "gdriveAccount", "").is_empty();
    let last_backup_at = db::setting_or(&conn, "lastBackupAt", "");
    let hours_since = db::parse_local(&last_backup_at)
        .map(|at| (db::now_utc() - at).num_hours())
        .filter(|hours| *hours >= 0);
    Ok(BackupHealth {
        enabled,
        drive_connected,
        last_backup_at,
        hours_since,
    })
}

// --------------------------------------------------------------------------- diagnostics

/// A UI error worth keeping: the console of a packaged app is not something a user can send.
#[tauri::command]
pub fn frontend_log(level: String, message: String) {
    match level.as_str() {
        "error" => log::error!(target: "ui", "{message}"),
        "warn" => log::warn!(target: "ui", "{message}"),
        _ => log::info!(target: "ui", "{message}"),
    }
}

#[tauri::command]
pub fn open_logs(app: AppHandle) -> CmdResult<()> {
    let dir = app
        .path()
        .app_log_dir()
        .map_err(|e| format!("לא נמצאה תיקיית לוגים: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// One text file with everything a bug report needs: versions, row counts and the tail of the
/// log. Nothing leaves the machine — the user decides whether to send it.
#[tauri::command]
pub fn export_diagnostics(
    app: AppHandle,
    state: State<'_, AppState>,
    note: String,
) -> CmdResult<String> {
    require_unlocked(&state)?;
    let mut report = String::new();
    report.push_str("WorkTime diagnostics\n");
    report.push_str(&format!("version: {}\n", app.package_info().version));
    report.push_str(&format!(
        "generated: {}\n",
        Local::now().format("%Y-%m-%d %H:%M:%S")
    ));
    report.push_str(&format!("os: {}\n", std::env::consts::OS));
    {
        require_unlocked(&state)?;
        let conn = lock(&state);
        let schema: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap_or(-1);
        report.push_str(&format!("schema: {schema}\n"));
        for table in ["profiles", "clients", "projects", "entries", "payments", "expenses"] {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
                .unwrap_or(-1);
            report.push_str(&format!("{table}: {count}\n"));
        }
    }
    if !note.trim().is_empty() {
        report.push_str(&format!("\nwhat happened:\n{}\n", note.trim()));
    }

    let log_dir = app.path().app_log_dir().ok();
    if let Some(dir) = log_dir {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("log") {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        if newest.as_ref().map(|(at, _)| modified > *at).unwrap_or(true) {
                            newest = Some((modified, path));
                        }
                    }
                }
            }
            if let Some((_, path)) = newest {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let tail: String = text.chars().rev().take(60_000).collect::<String>();
                    report.push_str("\n--- log tail ---\n");
                    report.push_str(&tail.chars().rev().collect::<String>());
                }
            }
        }
    }

    let dir = dirs_backup_dir(&app)?.join("diagnostics");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!(
        "worktime-diagnostics-{}.txt",
        Local::now().format("%Y%m%d-%H%M%S")
    ));
    std::fs::write(&path, report).map_err(|e| e.to_string())?;
    log::info!(target: "diagnostics", "exported to {}", path.display());
    Ok(path.to_string_lossy().to_string())
}

pub fn spawn_ticker(app: AppHandle) {
    std::thread::spawn(move || {
        let mut tick: u64 = 0;
        let mut last_beat = Local::now().naive_local();
        let mut idle_notified = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            tick += 1;
            // The wall clock, not a monotonic timer: it is what jumps forward when the
            // machine suspends, which is exactly the gap that must not be billed.
            let now = Local::now().naive_local();
            let gap = (now - last_beat).num_seconds();
            last_beat = now;
            pause_unavailable(&app, gap, &mut idle_notified);
            crate::flush_floating_position(&app);
            let snapshot = timer_snapshot(&app);
            let _ = app.emit("tick", &snapshot);
            crate::tray::sync_status(&app, &snapshot);
            if tick % 30 == 0 {
                crate::reminders::check(&app);
                crate::gdrive::auto_backup_if_due(&app);
            }
        }
    });
}

/// The seconds of a tick that cannot have been worked: a suspended machine (the ticker
/// missed its beat by far more than a second) or a user who has been away past the limit.
pub fn unavailable_seconds(gap: i64, idle_millis: Option<u64>, idle_limit_minutes: i64) -> i64 {
    if gap <= 0 {
        return 0;
    }
    if gap >= crate::idle::SLEEP_GAP_SECONDS {
        return gap;
    }
    match idle_millis {
        Some(millis) if idle_limit_minutes > 0 && millis >= idle_limit_minutes as u64 * 60_000 => gap,
        _ => 0,
    }
}

/// Keeps suspended and idle time out of the running entry, and says so once per episode so
/// the user knows why the number stopped moving.
fn pause_unavailable(app: &AppHandle, gap: i64, idle_notified: &mut bool) {
    let seconds = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let limit = db::setting_i64(&conn, "idlePauseMinutes", db::DEFAULT_IDLE_PAUSE_MINUTES);
        unavailable_seconds(gap, crate::idle::idle_millis(), limit)
    };
    if seconds <= 0 {
        *idle_notified = false;
        return;
    }

    let paused = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db::pause_active_entry(&conn, None, seconds)
    };
    if paused.is_none() {
        return;
    }

    if gap >= crate::idle::SLEEP_GAP_SECONDS {
        *idle_notified = false;
        notice(
            app,
            "זמן שינה לא נספר",
            &format!(
                "המחשב לא הגיב במשך {} דקות, ולכן הזמן הזה לא נכלל ברשומה.",
                (gap / 60).max(1)
            ),
            "warning",
        );
    } else if !*idle_notified {
        *idle_notified = true;
        notice(
            app,
            "הטיימר הושהה — אין פעילות",
            "לא זוהתה פעילות במקלדת או בעכבר, ולכן הזמן לא נכלל ברשומה. הוא ימשיך להיספר ברגע שתחזרו.",
            "warning",
        );
    }
}

/// Records a notification in the app and shows it on the desktop, unless the user muted them.
fn notice(app: &AppHandle, title: &str, body: &str, kind: &str) {
    {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !db::setting_bool(&conn, "notificationsEnabled", true) {
            return;
        }
        let profile = db::active_profile_id(&conn);
        let _ = db::push_notification(&conn, &profile, title, body, kind);
    }
    let _ = app.notification().builder().title(title).body(body).show();
    let _ = app.emit("state-changed", ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_active_rounds_up_and_prices_the_entry() {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        db::set_setting(&conn, "roundingMinutes", "15").expect("setting");
        db::insert_test_running_entry(&conn, "running", &profile, 301, 12_000);

        let stopped = stop_active(&conn, None).expect("stop");
        assert_eq!(stopped, Some(301), "the caller gets back the seconds it worked");

        let (ended_at, duration_sec, amount): (Option<String>, i64, i64) = conn
            .query_row(
                "SELECT ended_at, duration_sec, amount_agorot FROM entries WHERE id = 'running'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("entry");
        assert!(ended_at.is_some(), "the timer should be closed");
        assert_eq!(
            duration_sec, 301,
            "the stored duration is the time actually worked"
        );
        assert_eq!(amount, 3_000, "301s rounds up to 15 minutes, 3000 agorot");
    }

    #[test]
    fn stop_active_is_a_no_op_when_no_timer_is_running() {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        db::insert_test_running_entry(&conn, "running", &profile, 600, 10_000);

        let _ = stop_active(&conn, None).expect("first stop");
        let closed: (i64, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot FROM entries WHERE id = 'running'",
                [],
                |row| {
                    Ok((row.get(0)?, row.get(1)?))
                },
            )
            .expect("entry");

        assert_eq!(
            stop_active(&conn, None).expect("second stop is a no-op"),
            None,
            "nothing was running to close"
        );

        let after: (i64, i64, i64) = conn
            .query_row(
                "SELECT duration_sec, amount_agorot, (SELECT COUNT(*) FROM entries) FROM entries WHERE id = 'running'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("entry");
        assert_eq!(
            after,
            (closed.0, closed.1, 1),
            "a second stop must not touch the closed entry or open a new one"
        );
    }

    fn insert_finished_entry(
        conn: &Connection,
        id: &str,
        profile: &str,
        hour: u32,
        duration_sec: i64,
        amount_agorot: i64,
        billable: bool,
        paid: bool,
    ) {
        let started_at = Local::now()
            .date_naive()
            .and_hms_opt(hour, 0, 0)
            .expect("clock time")
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string();
        conn.execute(
            "INSERT INTO entries (id, profile_id, project_id, client_id, description, started_at,
                ended_at, duration_sec, rate_agorot, amount_agorot, billable, paid, created_at)
             VALUES (?1, ?2, NULL, NULL, '', ?3, ?3, ?4, 10000, ?5, ?6, ?7, ?3)",
            params![
                id,
                profile,
                started_at,
                duration_sec,
                amount_agorot,
                billable as i64,
                paid as i64
            ],
        )
        .expect("insert entry");
    }

    #[test]
    fn section_total_counts_every_hour_but_only_billable_money() {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        insert_finished_entry(&conn, "billed", &profile, 9, 3600, 10_000, true, false);
        insert_finished_entry(&conn, "internal", &profile, 10, 1800, 5_000, false, false);
        insert_finished_entry(&conn, "short", &profile, 11, 600, 2_000, true, false);

        let (seconds, amount) =
            section_total(&conn, &profile, &db::today_start(), &db::today_end());

        assert_eq!(seconds, 6000, "hours still include the non-billable entry");
        assert_eq!(amount, 12_000, "money counts the billable entries only");
    }

    #[test]
    fn paid_total_ignores_entries_paid_but_marked_not_billable() {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        insert_finished_entry(&conn, "paid-billable", &profile, 9, 3600, 10_000, true, true);
        insert_finished_entry(&conn, "paid-extra", &profile, 10, 3600, 5_000, false, true);
        insert_finished_entry(&conn, "open", &profile, 11, 3600, 3_000, true, false);

        assert_eq!(paid_total(&conn, &profile), 10_000);
    }

    #[test]
    fn unavailable_seconds_skips_sleep_and_respects_the_idle_limit() {
        // A tick that arrives on time is work, whatever the keyboard is doing.
        assert_eq!(unavailable_seconds(1, None, 15), 0);
        assert_eq!(unavailable_seconds(1, Some(60_000), 15), 0, "a quiet minute is not idle");

        // No input past the limit: the tick stops being work.
        assert_eq!(unavailable_seconds(1, Some(15 * 60_000), 15), 1);
        assert_eq!(unavailable_seconds(1, Some(10 * 60_000), 15), 0);
        assert_eq!(unavailable_seconds(1, Some(10 * 60_000), 0), 0, "0 turns the idle pause off");

        // A missed beat of a minute and a half or more means the machine was suspended.
        assert_eq!(
            unavailable_seconds(crate::idle::SLEEP_GAP_SECONDS, Some(0), 15),
            crate::idle::SLEEP_GAP_SECONDS
        );
        assert_eq!(unavailable_seconds(3 * 3600, None, 15), 3 * 3600, "a whole sleep is skipped");
        assert_eq!(unavailable_seconds(0, Some(60 * 60_000), 15), 0, "a zero gap adds nothing");
    }

    /// The load test that answers "where does it break?" before a user does. Twenty thousand
    /// entries is about two years of a busy freelancer; the bounds are deliberately loose so a
    /// slow CI machine does not fail the build, while a lost index or an accidental full-table
    /// scan in a screen query still does.
    #[test]
    fn twenty_thousand_entries_keep_the_screens_fast() {
        let conn = db::test_connection();
        let profile = db::active_profile_id(&conn);
        let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).expect("date");

        conn.execute_batch("BEGIN").expect("begin");
        {
            let mut stmt = conn
                .prepare(
                    "INSERT INTO entries (id, profile_id, description, started_at, ended_at,
                        duration_sec, rate_agorot, amount_agorot, billable, paid, tag, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 1800, 20000, 10000, 1, 0, 'פיתוח', ?4)",
                )
                .expect("insert statement");
            for index in 0..20_000_i64 {
                let began = day.and_hms_opt(0, 0, 0).unwrap() + chrono::Duration::minutes(index * 7);
                let ended = began + chrono::Duration::minutes(30);
                stmt.execute(rusqlite::params![
                    format!("e{index}"),
                    profile,
                    format!("עבודה {index}"),
                    db::format_stamp(began),
                    db::format_stamp(ended)
                ])
                .expect("insert entry");
            }
        }
        conn.execute_batch("COMMIT").expect("commit");

        let from = db::range_start("2026-01-01");
        let to = db::range_end("2026-12-31");
        let query = EntryQuery {
            from: &from,
            to: &to,
            client_id: None,
            project_id: None,
            tag: None,
            search: Some("עבודה 199"),
            limit: 100,
            offset: 0,
        };

        let started = std::time::Instant::now();
        let page = entries_for(&conn, &profile, &query);
        let list_ms = started.elapsed().as_millis();

        let started = std::time::Instant::now();
        let report = report_for(&conn, "2026-01-01", "2026-12-31");
        let report_ms = started.elapsed().as_millis();

        let started = std::time::Instant::now();
        let dashboard = dashboard_for(&conn);
        let dashboard_ms = started.elapsed().as_millis();

        eprintln!(
            "20k entries: journal page {list_ms} ms ({} matches), report {report_ms} ms, \
             dashboard {dashboard_ms} ms",
            page.total
        );

        assert_eq!(report.entry_count, 20_000, "the whole year is accounted for");
        assert!(dashboard.today_seconds >= 0);
        assert!(list_ms < 3_000, "the journal page must not scan 20k rows: {list_ms} ms");
        assert!(report_ms < 3_000, "the report must stay aggregate SQL: {report_ms} ms");
        assert!(dashboard_ms < 3_000, "the dashboard must stay fast: {dashboard_ms} ms");

        let indexed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index'
                   AND name = 'idx_entries_profile_started'",
                [],
                |row| row.get(0),
            )
            .expect("index lookup");
        assert_eq!(indexed, 1, "the range index exists on an upgraded database too");
    }
}

#[cfg(test)]
#[path = "journey_tests.rs"]
mod journey_tests;
