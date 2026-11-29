use crate::db;
use crate::AppState;
use chrono::Local;
use rusqlite::params;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn check(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut pending: Option<(String, String, &'static str)> = None;

    {
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        if !db::setting_bool(&conn, "notificationsEnabled", true) {
            return;
        }

        let profile = db::active_profile_id(&conn);
        let now = Local::now();
        let clock = now.format("%H:%M").to_string();
        let work_start = db::setting_or(&conn, "workStart", "09:00");
        let work_end = db::setting_or(&conn, "workEnd", "18:00");
        let within_work_hours = clock >= work_start && clock <= work_end;

        let running: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE ended_at IS NULL",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0;

        let today_seconds: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(duration_sec),0) FROM entries
                 WHERE profile_id = ?1 AND started_at BETWEEN ?2 AND ?3",
                params![profile, db::today_start(), db::today_end()],
                |row| row.get(0),
            )
            .unwrap_or(0);

        let idle_minutes = db::setting_i64(&conn, "idleReminderMinutes", 45);
        let goal_hours = db::setting_f64(&conn, "dailyGoalHours", 8.0);

        let mut notices = state.notices.lock().unwrap_or_else(|e| e.into_inner());
        let now_ts = now.timestamp();

        if within_work_hours && !running && idle_minutes > 0 {
            let last = *notices.get("idle").unwrap_or(&0);
            let last_activity: Option<String> = conn
                .query_row(
                    "SELECT MAX(COALESCE(ended_at, started_at)) FROM entries WHERE profile_id = ?1 AND started_at >= ?2",
                    params![profile, db::today_start()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten();
            let minutes_since_activity = last_activity
                .and_then(|value| db::parse_local(&value))
                .map(|time| (now.naive_local() - time).num_minutes())
                .unwrap_or(999);

            if minutes_since_activity >= idle_minutes && now_ts - last >= idle_minutes * 60 {
                notices.insert("idle".into(), now_ts);
                pending = Some((
                    "הטיימר כבוי".into(),
                    format!(
                        "עברו {} דקות מאז הרשומה האחרונה. אפשר להתחיל עבודה جديدة מהתפריט בשורת המשימות.",
                        minutes_since_activity.min(999)
                    ),
                    "reminder",
                ));
            }
        }

        if goal_hours > 0.0 && today_seconds as f64 >= goal_hours * 3600.0 {
            let last = *notices.get("goal").unwrap_or(&0);
            if now_ts - last > 12 * 3600 {
                notices.insert("goal".into(), now_ts);
                pending = Some((
                    "הגעתם ליעד היומי 🎯".into(),
                    format!(
                        "צברתם {} שעות עבודה היום (יעד: {} שעות).",
                        (today_seconds as f64 / 3600.0 * 10.0).round() / 10.0,
                        goal_hours
                    ),
                    "goal",
                ));
            }
        }
        // A timer that has been running for hours is usually a forgotten one, and the auto
        // close only kicks in at the configured limit. A warning leaves time to fix it.
        if pending.is_none() {
            let limit = db::setting_i64(&conn, "longTimerHours", 5);
            let running_entry = conn
                .query_row(
                    "SELECT id, started_at, paused_at FROM entries
                     WHERE ended_at IS NULL ORDER BY started_at DESC LIMIT 1",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .ok();
            if let Some((entry_id, started_at, paused_at)) = running_entry {
                let hours = db::parse_local(&started_at)
                    .map(|start| (now.naive_local() - start).num_minutes() as f64 / 60.0)
                    .unwrap_or(0.0);
                if limit > 0 && paused_at.is_none() && hours >= limit as f64 {
                    let key = format!("long:{entry_id}");
                    let last = *notices.get(&key).unwrap_or(&0);
                    if now_ts - last >= 6 * 3600 {
                        notices.insert(key, now_ts);
                        pending = Some((
                            "הטיימר רץ כבר הרבה זמן".into(),
                            format!(
                                "הרשומה פתוחה כבר {:.1} שעות. אפשר לעצור אותה או להשהות אותה מהתפריט.",
                                hours
                            ),
                            "warning",
                        ));
                    }
                }
            }
        }

        // Fixed-price projects lose money quietly once the budget is spent, so crossing 80%
        // and 100% is worth a notice instead of a progress bar nobody watches.
        if pending.is_none() {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT p.id, p.name, p.budget_agorot,
                        COALESCE((SELECT SUM(amount_agorot) FROM entries
                                  WHERE project_id = p.id AND billable = 1),0)
                 FROM projects p
                 WHERE p.profile_id = ?1 AND p.budget_agorot > 0 AND p.archived = 0",
            ) {
                let rows: Vec<(String, String, i64, i64)> = stmt
                    .query_map(params![profile], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .map(|rows| rows.flatten().collect())
                    .unwrap_or_default();
                for (project_id, name, budget, spent) in rows {
                    if budget <= 0 {
                        continue;
                    }
                    let percent = spent as f64 / budget as f64;
                    let threshold = if percent >= 1.0 {
                        100
                    } else if percent >= 0.8 {
                        80
                    } else {
                        0
                    };
                    if threshold == 0 {
                        continue;
                    }
                    let key = format!("budget:{project_id}:{threshold}");
                    let last = *notices.get(&key).unwrap_or(&0);
                    if now_ts - last < 12 * 3600 {
                        continue;
                    }
                    notices.insert(key, now_ts);
                    pending = Some((
                        if threshold == 100 {
                            "התקציב של הפרויקט נגמר"
                        } else {
                            "הפרויקט מתקרב לגבול התקציב"
                        }
                        .to_string(),
                        format!(
                            "{}: נוצלו {}% מהתקציב ({:.0} מתוך {:.0}).",
                            name,
                            (percent * 100.0).round() as i64,
                            spent as f64 / 100.0,
                            budget as f64 / 100.0
                        ),
                        "warning",
                    ));
                    break;
                }
            }
        }

        // The 80%/100% notices arrive when the budget is already almost gone. A projection
        // says "at this pace it runs out in four days" while there is still a choice to make.
        if pending.is_none() {
            let (day, days) = db::month_progress();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT p.id, p.name, p.budget_agorot,
                        COALESCE((SELECT SUM(e.amount_agorot) FROM entries e
                                  WHERE e.project_id = p.id AND e.billable = 1
                                    AND e.started_at BETWEEN ?2 AND ?3),0)
                 FROM projects p
                 WHERE p.profile_id = ?1 AND p.budget_agorot > 0 AND p.archived = 0",
            ) {
                let rows: Vec<(String, String, i64, i64)> = stmt
                    .query_map(params![profile, db::month_start(), db::today_end()], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .map(|rows| rows.flatten().collect())
                    .unwrap_or_default();
                for (project_id, name, budget, spent) in rows {
                    let forecast = crate::core::budget_forecast(budget, spent, day, days);
                    if forecast.state != crate::core::BudgetState::Watch {
                        continue;
                    }
                    let key = format!("forecast:{project_id}");
                    let last = *notices.get(&key).unwrap_or(&0);
                    if now_ts - last < 24 * 3600 {
                        continue;
                    }
                    notices.insert(key, now_ts);
                    pending = Some((
                        "התקציב עומד להיגמר".to_string(),
                        format!(
                            "{}: בקצב הנוכחי התקציב ייגמר בעוד {} ימים, לפני סוף החודש.",
                            name,
                            forecast.days_until_over.unwrap_or(0).max(1)
                        ),
                        "warning",
                    ));
                    break;
                }
            }
        }
    }

    if let Some((title, body, kind)) = pending {
        {
            let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
            let profile = db::active_profile_id(&conn);
            let _ = db::push_notification(&conn, &profile, &title, &body, kind);
        }
        let _ = app.notification().builder().title(&title).body(&body).show();
        let _ = app.emit("state-changed", ());
    }
}
