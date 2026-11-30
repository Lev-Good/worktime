use crate::commands;
use crate::db;
use crate::models::TimerSnapshot;
use crate::AppState;
use tauri::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

/// The tray items whose text or state changes while the app runs. Keeping them lets a
/// refresh rewrite labels in place instead of tearing the icon and its menu down, which is
/// what used to happen on every saved change and every command that saved one.
#[derive(Clone)]
pub struct TrayItems {
    status: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    continue_last: MenuItem<Wry>,
    floating: CheckMenuItem<Wry>,
    mute: CheckMenuItem<Wry>,
    today: MenuItem<Wry>,
    unpaid: MenuItem<Wry>,
    /// Project submenu entries in menu order: a rename updates the label in place, and only a
    /// project appearing, disappearing or moving forces a rebuild.
    projects: Vec<(String, MenuItem<Wry>)>,
    /// Profile submenu entries in menu order, for the same reason.
    profiles: Vec<(String, CheckMenuItem<Wry>)>,
}

/// Everything the menu shows, read once so a rebuild and an in-place refresh can never
/// disagree about what the tray should say.
struct MenuData {
    snapshot: TimerSnapshot,
    floating_enabled: bool,
    notifications_enabled: bool,
    profiles: Vec<(String, String)>,
    active_profile: String,
    projects: Vec<(String, String)>,
    today_seconds: i64,
    today_earnings: i64,
    unpaid: i64,
    symbol: &'static str,
    show_timer: bool,
}

pub fn currency_symbol(code: &str) -> &'static str {
    match code {
        "ILS" => "₪",
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        _ => "₪",
    }
}

fn hhmmss(seconds: i64) -> String {
    let s = seconds.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    format!("{h:02}:{m:02}:{sec:02}")
}

fn hours_label(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

pub fn status_text(snapshot: &TimerSnapshot, show_timer: bool) -> String {
    if !show_timer {
        return "WorkTime".to_string();
    }
    if snapshot.running {
        let project = snapshot
            .project_name
            .clone()
            .unwrap_or_else(|| "ללא פרויקט".to_string());
        if snapshot.paused {
            format!("⏸ {} · מושהה · {}", hhmmss(snapshot.elapsed_sec), project)
        } else {
            format!("⏱ {} · {}", hhmmss(snapshot.elapsed_sec), project)
        }
    } else {
        format!("⏱ {} · לא פעיל", hhmmss(0))
    }
}

fn toggle_label(running: bool) -> &'static str {
    if running {
        "⏹ עצור וסכם"
    } else {
        "▶ התחל עבודה"
    }
}

fn pause_label(paused: bool) -> &'static str {
    if paused {
        "▶ המשך עבודה"
    } else {
        "⏸ הפסקה"
    }
}

fn today_text(data: &MenuData) -> String {
    format!(
        "היום: {} שעות · {}{:.0}",
        hours_label(data.today_seconds),
        data.symbol,
        db::to_shekels(data.today_earnings)
    )
}

fn unpaid_text(data: &MenuData) -> String {
    format!(
        "ממתין לתשלום: {}{:.0}",
        data.symbol,
        db::to_shekels(data.unpaid)
    )
}

fn menu_data(app: &AppHandle) -> MenuData {
    let state = app.state::<AppState>();
    let (
        snapshot,
        floating_enabled,
        notifications_enabled,
        profiles,
        active_profile,
        projects,
        today_seconds,
        today_earnings,
        unpaid,
        currency,
        show_timer,
    ) = {
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let profile = db::active_profile_id(&conn);
        let mut profiles: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id, name FROM profiles ORDER BY created_at ASC")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                profiles = rows.flatten().collect();
            }
        }
        let mut projects: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name FROM projects WHERE profile_id = ?1 AND archived = 0
             ORDER BY COALESCE((SELECT MAX(started_at) FROM entries WHERE project_id = projects.id), created_at) DESC
             LIMIT 8",
        ) {
            if let Ok(rows) = stmt.query_map(rusqlite::params![profile], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                projects = rows.flatten().collect();
            }
        }
        let (today_seconds, today_earnings) =
            commands::section_total(&conn, &profile, &db::today_start(), &db::today_end());
        let unpaid: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount_agorot),0) FROM entries
                 WHERE profile_id = ?1 AND billable = 1 AND paid = 0",
                rusqlite::params![profile],
                |row| row.get(0),
            )
            .unwrap_or(0);
        (
            commands::snapshot_of(&conn),
            db::setting_bool(&conn, "floatingEnabled", false),
            db::setting_bool(&conn, "notificationsEnabled", true),
            profiles,
            profile,
            projects,
            today_seconds,
            today_earnings,
            unpaid,
            db::setting_or(&conn, "currency", "ILS"),
            db::setting_bool(&conn, "trayShowTimer", true),
        )
    };

    MenuData {
        snapshot,
        floating_enabled,
        notifications_enabled,
        profiles,
        active_profile,
        projects,
        today_seconds,
        today_earnings,
        unpaid,
        symbol: currency_symbol(&currency),
        show_timer,
    }
}

/// Writes a label only when it differs, so a tick that changes nothing never touches the
/// native menu (and never redraws a menu the user has open).
fn set_text(item: &MenuItem<Wry>, text: &str) {
    if item.text().map(|current| current != text).unwrap_or(true) {
        let _ = item.set_text(text);
    }
}

fn set_check_text(item: &CheckMenuItem<Wry>, text: &str) {
    if item.text().map(|current| current != text).unwrap_or(true) {
        let _ = item.set_text(text);
    }
}

fn set_enabled(item: &MenuItem<Wry>, enabled: bool) {
    if item
        .is_enabled()
        .map(|current| current != enabled)
        .unwrap_or(true)
    {
        let _ = item.set_enabled(enabled);
    }
}

fn set_checked(item: &CheckMenuItem<Wry>, checked: bool) {
    if item
        .is_checked()
        .map(|current| current != checked)
        .unwrap_or(true)
    {
        let _ = item.set_checked(checked);
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let _ = app.remove_tray_by_id("main");

    let data = menu_data(app);
    let snapshot = &data.snapshot;

    let status = MenuItem::with_id(
        app,
        "status",
        status_text(snapshot, data.show_timer),
        false,
        None::<&str>,
    )?;
    let toggle = MenuItem::with_id(
        app,
        "toggle",
        toggle_label(snapshot.running),
        true,
        None::<&str>,
    )?;
    let pause = MenuItem::with_id(
        app,
        "pause",
        pause_label(snapshot.paused),
        snapshot.running,
        None::<&str>,
    )?;
    let continue_last = MenuItem::with_id(
        app,
        "continue_last",
        "המשך את הרשומה האחרונה",
        !snapshot.running,
        None::<&str>,
    )?;
    let open = MenuItem::with_id(app, "open", "פתח את WorkTime", true, None::<&str>)?;
    let nav_dashboard = MenuItem::with_id(app, "nav:dashboard", "לוח בקרה", true, None::<&str>)?;
    let nav_entries = MenuItem::with_id(app, "nav:entries", "יומן עבודה", true, None::<&str>)?;
    let nav_clients = MenuItem::with_id(app, "nav:clients", "לקוחות", true, None::<&str>)?;
    let nav_projects = MenuItem::with_id(app, "nav:projects", "פרויקטים", true, None::<&str>)?;
    let nav_reports = MenuItem::with_id(app, "nav:reports", "דוחות וסיכומים", true, None::<&str>)?;
    let nav_payments = MenuItem::with_id(app, "nav:payments", "תשלומים", true, None::<&str>)?;
    let nav_notifications = MenuItem::with_id(
        app,
        "nav:notifications",
        "התראות והודעות",
        true,
        None::<&str>,
    )?;
    let nav_settings = MenuItem::with_id(app, "nav:settings", "הגדרות", true, None::<&str>)?;
    let floating_item = CheckMenuItem::with_id(
        app,
        "floating",
        "שעון צף על המסך",
        true,
        data.floating_enabled,
        None::<&str>,
    )?;
    let mute_item = CheckMenuItem::with_id(
        app,
        "mute",
        "התראות",
        true,
        data.notifications_enabled,
        None::<&str>,
    )?;

    let today_item = MenuItem::with_id(app, "sum_today", today_text(&data), false, None::<&str>)?;
    let unpaid_item =
        MenuItem::with_id(app, "sum_unpaid", unpaid_text(&data), false, None::<&str>)?;

    let backup_item = MenuItem::with_id(
        app,
        "gdrive_backup",
        "גיבוי ל-Google Drive",
        true,
        None::<&str>,
    )?;
    let update_item =
        MenuItem::with_id(app, "check_updates", "בדוק עדכוני גרסה", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "יציאה", true, None::<&str>)?;

    let mut project_items: Vec<(String, MenuItem<Wry>)> = Vec::new();
    for (id, name) in &data.projects {
        project_items.push((
            id.clone(),
            MenuItem::with_id(app, format!("proj:{id}"), name, true, None::<&str>)?,
        ));
    }
    let mut project_refs: Vec<&dyn IsMenuItem<Wry>> = project_items
        .iter()
        .map(|(_, item)| item as &dyn IsMenuItem<Wry>)
        .collect();
    let new_project = MenuItem::with_id(app, "nav:projects", "פרויקט חדש…", true, None::<&str>)?;
    project_refs.push(&new_project);
    let projects_menu = Submenu::with_items(app, "התחל עבודה בפרויקט", true, &project_refs)?;

    let mut profile_items: Vec<(String, CheckMenuItem<Wry>)> = Vec::new();
    for (id, name) in &data.profiles {
        profile_items.push((
            id.clone(),
            CheckMenuItem::with_id(
                app,
                format!("profile:{id}"),
                name,
                true,
                *id == data.active_profile,
                None::<&str>,
            )?,
        ));
    }
    let profile_refs: Vec<&dyn IsMenuItem<Wry>> = profile_items
        .iter()
        .map(|(_, item)| item as &dyn IsMenuItem<Wry>)
        .collect();
    let profiles_menu = Submenu::with_items(app, "פרופיל פעיל", true, &profile_refs)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;

    let items: Vec<&dyn IsMenuItem<Wry>> = vec![
        &status,
        &toggle,
        &pause,
        &continue_last,
        &open,
        &sep1,
        &projects_menu,
        &floating_item,
        &mute_item,
        &profiles_menu,
        &sep2,
        &today_item,
        &unpaid_item,
        &nav_dashboard,
        &nav_entries,
        &nav_clients,
        &nav_projects,
        &nav_reports,
        &nav_payments,
        &nav_notifications,
        &sep3,
        &backup_item,
        &update_item,
        &nav_settings,
        &quit_item,
    ];
    let menu = Menu::with_items(app, &items)?;

    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip(status_text(snapshot, true))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu_event)
        .build(app)?;

    {
        let state = app.state::<AppState>();
        let mut handle = state.tray.lock().unwrap_or_else(|e| e.into_inner());
        *handle = Some(TrayItems {
            status,
            toggle,
            pause,
            continue_last,
            floating: floating_item,
            mute: mute_item,
            today: today_item,
            unpaid: unpaid_item,
            projects: project_items,
            profiles: profile_items,
        });
    }

    Ok(())
}

/// Brings the tray menu up to date without touching the icon: labels and states are rewritten
/// in place, and the menu is only rebuilt when its composition changed (a project or profile
/// appeared, disappeared, or the project submenu was reordered by a newer entry).
pub fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = update(&handle);
    });
}

fn update(app: &AppHandle) -> tauri::Result<()> {
    let data = menu_data(app);
    match items(app) {
        Some(items) if keeps_composition(&items, &data) => {
            if let Some(tray) = app.tray_by_id("main") {
                let _ = tray.set_tooltip(Some(status_text(&data.snapshot, true)));
            }
            sync_items(&items, &data);
            Ok(())
        }
        _ => build(app),
    }
}

/// A copy of the stored items, taken without holding the lock: every call below may hop to
/// the main thread, and a rebuild there needs the same lock.
fn items(app: &AppHandle) -> Option<TrayItems> {
    let state = app.state::<AppState>();
    let guard = state.tray.lock().unwrap_or_else(|e| e.into_inner());
    guard.clone()
}

fn keeps_composition(items: &TrayItems, data: &MenuData) -> bool {
    let projects_match = items.projects.len() == data.projects.len()
        && items
            .projects
            .iter()
            .zip(&data.projects)
            .all(|((id, _), (wanted, _))| id == wanted);
    let profiles_match = items.profiles.len() == data.profiles.len()
        && items
            .profiles
            .iter()
            .zip(&data.profiles)
            .all(|((id, _), (wanted, _))| id == wanted);
    projects_match && profiles_match
}

fn sync_items(items: &TrayItems, data: &MenuData) {
    apply_timer(
        items,
        &data.snapshot,
        &status_text(&data.snapshot, data.show_timer),
    );
    set_checked(&items.floating, data.floating_enabled);
    set_checked(&items.mute, data.notifications_enabled);
    set_text(&items.today, &today_text(data));
    set_text(&items.unpaid, &unpaid_text(data));
    for ((_, item), (_, name)) in items.projects.iter().zip(&data.projects) {
        set_text(item, name);
    }
    for ((id, item), (_, name)) in items.profiles.iter().zip(&data.profiles) {
        set_check_text(item, name);
        set_checked(item, *id == data.active_profile);
    }
}

/// The labels that follow the timer itself; this is all a second-by-second tick may touch,
/// because it needs no database read.
fn apply_timer(items: &TrayItems, snapshot: &TimerSnapshot, status: &str) {
    set_text(&items.status, status);
    set_text(&items.toggle, toggle_label(snapshot.running));
    set_text(&items.pause, pause_label(snapshot.paused));
    set_enabled(&items.pause, snapshot.running);
    set_enabled(&items.continue_last, !snapshot.running);
}

pub fn sync_status(app: &AppHandle, snapshot: &TimerSnapshot) {
    let show_timer = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db::setting_bool(&conn, "trayShowTimer", true)
    };
    let text = status_text(snapshot, show_timer);
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(status_text(snapshot, true)));
    }
    if let Some(items) = items(app) {
        apply_timer(&items, snapshot, &text);
    }
}

pub fn open_main(app: &AppHandle, view: Option<&str>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        if let Some(view) = view {
            let _ = app.emit("navigate", view.to_string());
        }
    }
}

pub(crate) fn toggle_timer(app: &AppHandle) {
    let state = app.state::<AppState>();
    let running = {
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT COUNT(*) FROM entries WHERE ended_at IS NULL",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0)
            > 0
    };
    if running {
        let _ = commands::stop_timer(app.clone(), app.state::<AppState>(), None);
    } else {
        let project_id = {
            let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
            let profile = db::active_profile_id(&conn);
            conn.query_row(
                "SELECT id FROM projects WHERE profile_id = ?1 AND archived = 0
                 ORDER BY COALESCE((SELECT MAX(started_at) FROM entries WHERE project_id = projects.id), created_at) DESC
                 LIMIT 1",
                rusqlite::params![profile],
                |row| row.get::<_, String>(0),
            )
            .ok()
        };
        let _ = commands::start_timer(app.clone(), app.state::<AppState>(), project_id, None, None);
    }
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().0.clone();
    if let Some(view) = id.strip_prefix("nav:") {
        open_main(app, Some(view));
        return;
    }
    if let Some(project_id) = id.strip_prefix("proj:") {
        let _ = commands::start_timer(
            app.clone(),
            app.state::<AppState>(),
            Some(project_id.to_string()),
            None,
            None,
        );
        return;
    }
    if let Some(profile_id) = id.strip_prefix("profile:") {
        let _ =
            commands::switch_profile(app.clone(), app.state::<AppState>(), profile_id.to_string());
        return;
    }

    match id.as_str() {
        "toggle" => toggle_timer(app),
        "pause" => {
            let paused = {
                let state = app.state::<AppState>();
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::is_paused(&conn)
            };
            if paused {
                let _ = commands::resume_timer(app.clone(), app.state::<AppState>(), None);
            } else {
                let _ = commands::pause_timer(app.clone(), app.state::<AppState>(), None);
            }
        }
        "continue_last" => {
            let _ = commands::continue_last_entry(app.clone(), app.state::<AppState>());
        }
        "open" => open_main(app, None),
        "floating" => {
            let enabled = {
                let state = app.state::<AppState>();
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::setting_bool(&conn, "floatingEnabled", false)
            };
            let _ = commands::set_floating(app.clone(), app.state::<AppState>(), !enabled);
        }
        "mute" => {
            let enabled = {
                let state = app.state::<AppState>();
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::setting_bool(&conn, "notificationsEnabled", true)
            };
            let mut map = std::collections::HashMap::new();
            map.insert(
                "notificationsEnabled".to_string(),
                if enabled { "false" } else { "true" }.to_string(),
            );
            let _ = commands::save_settings(app.clone(), app.state::<AppState>(), map);
        }
        "gdrive_backup" => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                match crate::gdrive::backup(&handle).await {
                    Ok(_) => {
                        let _ = commands::notify(
                            handle.clone(),
                            handle.state::<AppState>(),
                            "הגיבוי הושלם".into(),
                            "הנתונים הועלו בהצלחה לחשבון Google Drive.".into(),
                        );
                    }
                    Err(err) => {
                        let _ = commands::notify(
                            handle.clone(),
                            handle.state::<AppState>(),
                            "הגיבוי נכשל".into(),
                            err,
                        );
                    }
                }
            });
        }
        "check_updates" => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                match commands::check_updates(handle.clone(), Some(true)).await {
                    Ok(info) => {
                        if !info.has_update {
                            let _ = commands::notify(
                                handle.clone(),
                                handle.state::<AppState>(),
                                "אין עדכונים".into(),
                                format!("אתם מעודכנים — גרסה {}.", info.current_version),
                            );
                        }
                    }
                    Err(err) => {
                        let _ = commands::notify(
                            handle.clone(),
                            handle.state::<AppState>(),
                            "בדיקת העדכונים נכשלה".into(),
                            err,
                        );
                    }
                }
            });
        }
        "quit" => {
            crate::flush_floating_position(app);
            app.exit(0)
        }
        _ => {}
    }
}
