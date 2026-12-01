mod backup;
mod commands;
mod core;
mod db;
mod gdrive;
mod geometry;
mod idle;
mod models;
mod password;
mod reminders;
mod tray;
mod updates;

use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub struct AppState {
    pub db: Mutex<Connection>,
    pub notices: Mutex<HashMap<String, i64>>,
    pub tray: Mutex<Option<tray::TrayItems>>,
    /// Last position the floating clock was dragged to, in logical pixels. Written to the
    /// settings by `flush_floating_position` instead of on every move event.
    pub floating_pos: Mutex<Option<(f64, f64)>>,
    /// True while the app lock is up. Every data command refuses to run until the password
    /// has been checked, so hiding the window is not the only thing protecting the data.
    pub locked: Mutex<bool>,
}

const FLOATING_WIDTH: f64 = 252.0;
const FLOATING_HEIGHT: f64 = 92.0;
const FLOATING_MARGIN: f64 = 28.0;
/// Minimum part of the floating clock that has to stay on a screen for a saved position
/// to be reused; anything less means the window would be hard to find or grab.
const REACHABLE_WIDTH: f64 = 80.0;
const REACHABLE_HEIGHT: f64 = 40.0;

/// Where a test run may write, or `Ok(None)` for a normal launch.
///
/// `scripts/e2e` drives the real window over the WebView2 DevTools protocol, so it sets
/// `WORKTIME_E2E=1` and names a folder in `WORKTIME_DATA_DIR`. Test mode without a folder is an
/// error, never a fallback: a run that quietly opened the real profile would read and rewrite
/// the user's own database, which is the one thing this mode exists to prevent.
pub fn e2e_data_dir() -> Result<Option<std::path::PathBuf>, String> {
    if std::env::var("WORKTIME_E2E").ok().as_deref() != Some("1") {
        return Ok(None);
    }
    let dir = std::env::var("WORKTIME_DATA_DIR").unwrap_or_default();
    let dir = dir.trim();
    if dir.is_empty() {
        return Err("WORKTIME_E2E=1 requires WORKTIME_DATA_DIR".into());
    }
    Ok(Some(std::path::PathBuf::from(dir)))
}

/// The saved position of the floating clock, if it still lands on a connected monitor.
fn saved_floating_position(
    app: &AppHandle,
    width: f64,
    height: f64,
) -> Option<tauri::LogicalPosition<f64>> {
    let (x, y) = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let x = db::setting(&conn, "floatingX")?.parse::<f64>().ok()?;
        let y = db::setting(&conn, "floatingY")?.parse::<f64>().ok()?;
        (x, y)
    };

    let monitors: Vec<geometry::Rect> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            geometry::Rect::from_physical(
                position.x,
                position.y,
                size.width,
                size.height,
                monitor.scale_factor(),
            )
        })
        .collect();

    // With no monitor information there is nothing to check against, so trust the value.
    if monitors.is_empty() {
        return Some(tauri::LogicalPosition::new(x, y));
    }

    let window = geometry::Rect {
        x,
        y,
        width,
        height,
    };
    geometry::is_reachable(window, &monitors, REACHABLE_WIDTH, REACHABLE_HEIGHT)
        .then(|| tauri::LogicalPosition::new(x, y))
}

/// Stores the floating clock's last dragged position. A drag emits a move event per pixel,
/// so the position is collected there and written here (ticker, hide, quit) instead.
pub fn flush_floating_position(app: &AppHandle) {
    let (x, y) = {
        let state = app.state::<AppState>();
        let mut pending = state.floating_pos.lock().unwrap_or_else(|e| e.into_inner());
        match pending.take() {
            Some(position) => position,
            None => return,
        }
    };
    let state = app.state::<AppState>();
    let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let _ = db::set_setting(&conn, "floatingX", &format!("{x:.0}"));
    let _ = db::set_setting(&conn, "floatingY", &format!("{y:.0}"));
}

pub fn set_floating_visible(app: &AppHandle, visible: bool) -> Result<bool, String> {
    if !visible {
        flush_floating_position(app);
        if let Some(window) = app.get_webview_window("floating") {
            let _ = window.hide();
        }
        return Ok(false);
    }

    let mut created = false;
    let window = match app.get_webview_window("floating") {
        Some(window) => window,
        None => {
            created = true;
            WebviewWindowBuilder::new(app, "floating", WebviewUrl::App("floating.html".into()))
                .title("WorkTime — שעון צף")
                .inner_size(252.0, 92.0)
                .min_inner_size(180.0, 70.0)
                .resizable(false)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(false)
                .build()
                .map_err(|e| e.to_string())?
        }
    };

    if created {
        if let Ok(Some(monitor)) = app.primary_monitor() {
            let scale = monitor.scale_factor();
            let width = monitor.size().width as f64 / scale;
            let height = monitor.size().height as f64 / scale;
            let size = (width - 56.0).clamp(180.0, FLOATING_WIDTH);
            // Restore the last dragged position unless that spot is no longer on any screen
            // (monitor unplugged, resolution changed) — then start in the corner again.
            let position =
                saved_floating_position(app, size, FLOATING_HEIGHT).unwrap_or_else(|| {
                    tauri::LogicalPosition::new(FLOATING_MARGIN, height - FLOATING_HEIGHT - 96.0)
                });
            let _ = window.set_position(position);
            let _ = window.set_size(tauri::LogicalSize::new(size, FLOATING_HEIGHT));
        }
    }

    let on_top = {
        let state = app.state::<AppState>();
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db::setting_bool(&conn, "floatingAlwaysOnTop", true)
    };
    let _ = window.set_always_on_top(on_top);
    window.show().map_err(|e| e.to_string())?;
    let _ = window.set_focus();
    Ok(true)
}

/// Registers or removes the start/stop hotkey.
///
/// A shortcut another program already owns must never stop WorkTime from starting, so both
/// calls ignore their result; the setting simply has no effect until the conflict is gone.
/// It is applied from a short-lived thread because the plugin dispatches registration to the
/// main thread and waits for it, which would deadlock if called from setup.
pub fn apply_hotkey(app: &AppHandle, enabled: bool) {
    use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};
    let manager = app.global_shortcut();
    let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
    let _ = manager.unregister(shortcut);
    if enabled {
        let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
        let _ = manager.register(shortcut);
    }
}

pub fn run() {
    // A test instance has to coexist with the real one, so the single-instance guard is
    // skipped in that mode only.
    let e2e = e2e_data_dir().ok().flatten().is_some();
    let mut builder = tauri::Builder::default();
    if !e2e {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::open_main(app, None);
        }));
    }
    builder
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        tray::toggle_timer(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        // A local, rotating log file. It never leaves the machine on its own; the settings
        // screen can bundle the last one with a diagnostics report when the user asks.
        .plugin(
            tauri_plugin_log::Builder::new()
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::Stdout,
                ))
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("worktime".into()),
                    },
                ))
                .level(log::LevelFilter::Info)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(7))
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .setup(|app| {
            let data_dir = match e2e_data_dir()? {
                Some(dir) => dir,
                None => app
                    .path()
                    .app_data_dir()
                    .map_err(|e| format!("app data dir: {e}"))?,
            };
            std::fs::create_dir_all(&data_dir)?;
            let connection = db::open(&data_dir.join("worktime.db"))
                .map_err(|e| format!("database: {e}"))?;

            let floating_enabled = db::setting_bool(&connection, "floatingEnabled", false);
            // The lock is up from the first frame, before any data command can be called.
            let locked = db::setting_bool(&connection, "passwordEnabled", false)
                && !db::setting_or(&connection, "passwordHash", "").is_empty();
            log::info!(
                target: "app",
                "starting WorkTime {} (schema {}, locked: {})",
                app.package_info().version,
                db::SCHEMA_VERSION,
                locked
            );
            app.manage(AppState {
                db: Mutex::new(connection),
                notices: Mutex::new(HashMap::new()),
                tray: Mutex::new(None),
                floating_pos: Mutex::new(None),
                locked: Mutex::new(locked),
            });

            tray::build(app.handle())?;

            if floating_enabled {
                let _ = set_floating_visible(app.handle(), true);
            }

            // Ctrl+Alt+Space starts or stops from any window, which is the point of a tray
            // timer: switching tasks must not need a trip through the window.
            let hotkey_enabled = {
                let state = app.state::<AppState>();
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::setting_bool(&conn, "globalHotkeyEnabled", true)
            };
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(700));
                apply_hotkey(&handle, hotkey_enabled);
            });

            let hidden = std::env::args().any(|arg| arg == "--hidden");
            if hidden {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }

            commands::spawn_ticker(app.handle().clone());

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let auto = {
                    let state = handle.state::<AppState>();
                    let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                    db::setting_bool(&conn, "autoCheckUpdates", true)
                        && match db::setting(&conn, "lastUpdateCheck") {
                            Some(value) => db::parse_local(&value)
                                .map(|time| {
                                    (chrono::Utc::now().naive_utc() - time).num_hours() >= 12
                                })
                                .unwrap_or(true),
                            None => true,
                        }
                };
                if auto {
                    let _ = commands::check_updates(handle, Some(true)).await;
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            if let WindowEvent::Moved(position) = event {
                if window.label() == "floating" {
                    let scale = window.scale_factor().unwrap_or(1.0);
                    let scale = if scale > 0.0 { scale } else { 1.0 };
                    let state = window.state::<AppState>();
                    *state.floating_pos.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((position.x as f64 / scale, position.y as f64 / scale));
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::dashboard,
            commands::list_clients,
            commands::save_client,
            commands::delete_client,
            commands::list_projects,
            commands::save_project,
            commands::delete_project,
            commands::list_entries,
            commands::search_all,
            commands::running_timers,
            commands::start_timer,
            commands::stop_timer,
            commands::pause_timer,
            commands::resume_timer,
            commands::continue_last_entry,
            commands::save_entry,
            commands::delete_entry,
            commands::restore_entry,
            commands::set_entry_paid,
            commands::report,
            commands::export_report_csv,
            commands::export_payments_csv,
            commands::restore_backup,
            commands::import_entries_csv,
            commands::download_update,
            commands::list_payments,
            commands::save_payment,
            commands::delete_payment,
            commands::restore_payment,
            commands::list_notifications,
            commands::mark_notification,
            commands::clear_notifications,
            commands::save_settings,
            commands::save_profile,
            commands::delete_profile,
            commands::switch_profile,
            commands::set_floating,
            commands::timer,
            commands::check_updates,
            commands::open_url,
            commands::backup_local,
            commands::list_local_backups,
            commands::verify_local_backup,
            commands::restore_local_backup,
            commands::list_expenses,
            commands::save_expense,
            commands::delete_expense,
            commands::restore_expense,
            commands::budget_forecast,
            commands::backup_health,
            commands::lock_status,
            commands::unlock,
            commands::set_password,
            commands::clear_password,
            commands::frontend_log,
            commands::open_logs,
            commands::export_diagnostics,
            commands::notify,
            commands::quit_app,
            show_main,
            gdrive_status,
            gdrive_connect,
            gdrive_disconnect,
            gdrive_backup,
            gdrive_backups,
            gdrive_restore,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[tauri::command]
fn show_main(app: AppHandle, view: Option<String>) {
    tray::open_main(&app, view.as_deref());
}

#[tauri::command]
async fn gdrive_status(app: AppHandle) -> Result<models::DriveStatus, String> {
    Ok(gdrive::status(&app).await)
}

#[tauri::command]
async fn gdrive_connect(
    app: AppHandle,
    client_id: String,
    client_secret: String,
) -> Result<models::DriveStatus, String> {
    gdrive::connect(&app, client_id, client_secret).await
}

#[tauri::command]
async fn gdrive_disconnect(app: AppHandle) -> Result<(), String> {
    gdrive::disconnect(&app)
}

#[tauri::command]
async fn gdrive_backup(app: AppHandle) -> Result<models::DriveStatus, String> {
    gdrive::backup(&app).await
}

#[tauri::command]
async fn gdrive_backups(app: AppHandle) -> Result<Vec<models::DriveFile>, String> {
    gdrive::list_files(&app).await
}

#[tauri::command]
async fn gdrive_restore(app: AppHandle, file_id: String) -> Result<(), String> {
    gdrive::restore(&app, &file_id).await
}
