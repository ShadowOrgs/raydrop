use crate::db::storage::{now_unix_secs, Database};
use crate::state::AppState;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::runtime::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UptimeGroup {
    pub id: String,
    pub name: String,
    pub color: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UptimeMonitor {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub monitor_type: String,
    pub target: String,
    pub interval_minutes: i64,
    pub timeout_secs: i64,
    pub expected_status: i64,
    pub enabled: bool,
    pub current_status: String,
    pub last_latency_ms: i64,
    pub last_checked_at: i64,
    pub last_error: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UptimeCheckRecord {
    pub id: i64,
    pub monitor_id: String,
    pub status: String,
    pub latency_ms: i64,
    pub status_code: i64,
    pub error_msg: String,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UptimeOverview {
    pub groups: Vec<UptimeGroup>,
    pub monitors: Vec<UptimeMonitor>,
    pub recent_checks: Vec<UptimeCheckRecord>,
}

pub fn load_monitors(db: &Database) -> Result<Vec<UptimeMonitor>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, group_id, name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled, current_status, last_latency_ms, last_checked_at, last_error, created_at
             FROM uptime_monitors ORDER BY name ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(UptimeMonitor {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                monitor_type: r.get(3)?,
                target: r.get(4)?,
                interval_minutes: r.get(5)?,
                timeout_secs: r.get(6)?,
                expected_status: r.get(7)?,
                enabled: r.get::<_, i64>(8)? != 0,
                current_status: r.get(9)?,
                last_latency_ms: r.get(10)?,
                last_checked_at: r.get(11)?,
                last_error: r.get(12)?,
                created_at: r.get(13)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn add_http_monitor(
    db: &Database,
    name: &str,
    url: &str,
    interval_minutes: i64,
) -> Result<String, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = crate::db::storage::now_unix_secs() as i64;
    conn.execute(
        "INSERT INTO uptime_monitors (id, group_id, name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled, current_status, last_latency_ms, last_checked_at, created_at)
         VALUES (?1, 'default', ?2, 'http', ?3, ?4, 10, 200, 1, 'pending', 0, 0, ?5)",
        rusqlite::params![id, name, url, interval_minutes, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(id)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_list_overview(state: State<'_, Arc<AppState>>) -> Result<UptimeOverview, String> {
    let groups = {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, name, color, created_at FROM uptime_groups ORDER BY name ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UptimeGroup {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let monitors = load_monitors(&state.db)?;
    let recent_checks = {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, monitor_id, status, latency_ms, status_code, error_msg, checked_at
                 FROM uptime_checks ORDER BY id DESC LIMIT 1000",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UptimeCheckRecord {
                    id: r.get(0)?,
                    monitor_id: r.get(1)?,
                    status: r.get(2)?,
                    latency_ms: r.get(3)?,
                    status_code: r.get(4)?,
                    error_msg: r.get(5)?,
                    checked_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    Ok(UptimeOverview {
        groups,
        monitors,
        recent_checks,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_save_group(
    state: State<'_, Arc<AppState>>,
    id: Option<String>,
    name: String,
    color: Option<String>,
) -> Result<UptimeGroup, String> {
    if name.trim().is_empty() {
        return Err("Group name cannot be empty".to_string());
    }
    let gid = id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("upg_{}", uuid::Uuid::new_v4().simple()));
    let col = color.unwrap_or_else(|| "#10b981".to_string());
    let now = now_unix_secs() as i64;
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO uptime_groups (id, name, color, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
        params![gid, name.trim(), col, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(UptimeGroup {
        id: gid,
        name: name.trim().to_string(),
        color: col,
        created_at: now,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_delete_group(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM uptime_monitors WHERE group_id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if count > 0 {
        return Err(format!(
            "Group masih memiliki {} monitor. Hapus atau pindahkan monitor terlebih dahulu.",
            count
        ));
    }
    conn.execute("DELETE FROM uptime_groups WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    let removed_share: Option<(String, String)> = conn
        .query_row(
            "SELECT share_id, server_base_url FROM uptime_shares WHERE share_key = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let _ = conn.execute("DELETE FROM uptime_shares WHERE share_key = ?1", params![id]);
    drop(conn);
    let st = state.inner().clone();
    let device_id = state.identity.device_id.clone();
    crate::runtime::spawn(async move {
        if let Some((share_id, base_url)) = removed_share {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
            {
                let _ = client
                    .delete(format!(
                        "{}/api/uptime/status/{}?device_id={}",
                        base_url.trim_end_matches('/'),
                        share_id,
                        device_id
                    ))
                    .send()
                    .await;
            }
        }
        sync_active_uptime_shares(&st).await;
    });
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct SaveUptimeMonitorInput {
    pub id: Option<String>,
    pub group_id: Option<String>,
    pub name: String,
    pub monitor_type: Option<String>,
    pub target: String,
    pub interval_minutes: Option<i64>,
    pub timeout_secs: Option<i64>,
    pub expected_status: Option<i64>,
    pub enabled: Option<bool>,
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_save_monitor(
    state: State<'_, Arc<AppState>>,
    input: SaveUptimeMonitorInput,
) -> Result<UptimeMonitor, String> {
    let saved = save_monitor_db(&state.db, input)?;
    let st = state.inner().clone();
    crate::runtime::spawn(async move {
        sync_active_uptime_shares(&st).await;
    });
    Ok(saved)
}

pub fn save_monitor_db(db: &Database, input: SaveUptimeMonitorInput) -> Result<UptimeMonitor, String> {
    if input.name.trim().is_empty() || input.target.trim().is_empty() {
        return Err("Monitor name and target URL/host are required".to_string());
    }
    let mid = input
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("upm_{}", uuid::Uuid::new_v4().simple()));
    let now = now_unix_secs() as i64;
    let group_id = input.group_id.unwrap_or_default();
    let monitor_type = input.monitor_type.unwrap_or_else(|| "http".to_string());
    let interval = input.interval_minutes.unwrap_or(5).max(1);
    let timeout = input.timeout_secs.unwrap_or(10).clamp(2, 60);
    let expected = input.expected_status.unwrap_or(200);
    let enabled = input.enabled.unwrap_or(true);

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO uptime_monitors (id, group_id, name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled, current_status, last_latency_ms, last_checked_at, last_error, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'unknown', 0, 0, '', ?10)
         ON CONFLICT(id) DO UPDATE SET
           group_id = excluded.group_id,
           name = excluded.name,
           monitor_type = excluded.monitor_type,
           target = excluded.target,
           interval_minutes = excluded.interval_minutes,
           timeout_secs = excluded.timeout_secs,
           expected_status = excluded.expected_status,
           enabled = excluded.enabled",
        params![
            mid,
            group_id,
            input.name.trim(),
            monitor_type,
            input.target.trim(),
            interval,
            timeout,
            expected,
            if enabled { 1 } else { 0 },
            now
        ],
    )
    .map_err(|e| e.to_string())?;

    drop(conn);
    load_monitors(db)?
        .into_iter()
        .find(|m| m.id == mid)
        .ok_or_else(|| "Monitor not found".to_string())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_delete_monitor(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM uptime_checks WHERE monitor_id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM uptime_monitors WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    drop(conn);
    let st = state.inner().clone();
    crate::runtime::spawn(async move {
        sync_active_uptime_shares(&st).await;
    });
    Ok(())
}

async fn send_telegram_uptime_alert(db: &Database, text: &str) {
    let cfg = crate::ai_agent::load_ai_mcp_config(db);
    if !cfg.telegram_enabled
        || cfg.telegram_bot_token.trim().is_empty()
        || cfg.telegram_allowed_users.is_empty()
    {
        return;
    }
    let client = reqwest::Client::new();
    let url = format!(
        "https://api.telegram.org/bot{}/sendMessage",
        cfg.telegram_bot_token.trim()
    );
    for uid in cfg.telegram_allowed_users {
        let _ = client
            .post(&url)
            .json(&serde_json::json!({
                "chat_id": uid,
                "text": text,
                "parse_mode": "Markdown"
            }))
            .send()
            .await;
    }
}

pub async fn run_single_uptime_check(
    app: &AppHandle,
    db: &Database,
    db_manager: &crate::db_manager::DbManagerState,
    mon: &UptimeMonitor,
) -> UptimeCheckRecord {
    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_secs(mon.timeout_secs.clamp(2, 60) as u64);

    let (status, status_code, error_msg) = if mon.monitor_type == "database" {
        match tokio::time::timeout(
            timeout,
            crate::db_manager::check_connection_health_internal(db, db_manager, mon.target.trim()),
        )
        .await
        {
            Ok(Ok(h)) if h.ok => ("up".to_string(), 0i64, String::new()),
            Ok(Ok(h)) => ("down".to_string(), 0i64, h.message),
            Ok(Err(e)) => ("down".to_string(), 0i64, e),
            Err(_) => ("down".to_string(), 0i64, "Database health check timed out".to_string()),
        }
    } else if mon.monitor_type == "tcp" {
        match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(mon.target.trim())).await {
            Ok(Ok(_)) => ("up".to_string(), 0i64, String::new()),
            Ok(Err(e)) => ("down".to_string(), 0i64, e.to_string()),
            Err(_) => ("down".to_string(), 0i64, "TCP connection timed out".to_string()),
        }
    } else {
        let raw_target = mon.target.trim();
        let url_target = if raw_target.starts_with("http://") || raw_target.starts_with("https://") {
            raw_target.to_string()
        } else {
            format!("https://{raw_target}")
        };
        let build_client = |no_proxy: bool| {
            let mut b = reqwest::Client::builder()
                .connect_timeout(timeout)
                .timeout(timeout)
                .danger_accept_invalid_certs(true)
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) RaydropUptime/1.0");
            if no_proxy {
                b = b.no_proxy();
            }
            b.build()
        };
        let first_attempt = match build_client(false) {
            Ok(c) => c.get(&url_target).send().await,
            Err(e) => Err(e),
        };
        let final_attempt = match first_attempt {
            Ok(resp) => Ok(resp),
            Err(_) => match build_client(true) {
                Ok(c2) => c2.get(&url_target).send().await,
                Err(e2) => Err(e2),
            },
        };
        match final_attempt {
            Ok(resp) => {
                let code = resp.status().as_u16() as i64;
                if code == mon.expected_status || (mon.expected_status == 200 && (200..400).contains(&code)) {
                    ("up".to_string(), code, String::new())
                } else {
                    ("down".to_string(), code, format!("Unexpected HTTP {}", code))
                }
            }
            Err(e) => ("down".to_string(), 0i64, e.to_string()),
        }
    };

    let latency_ms = start.elapsed().as_millis() as i64;
    let now = now_unix_secs() as i64;

    if let Ok(conn) = db.conn.lock() {
        let _ = conn.execute(
            "UPDATE uptime_monitors
             SET current_status = ?1, last_latency_ms = ?2, last_checked_at = ?3, last_error = ?4
             WHERE id = ?5",
            params![status, latency_ms, now, error_msg, mon.id],
        );
        let _ = conn.execute(
            "INSERT INTO uptime_checks (monitor_id, status, latency_ms, status_code, error_msg, checked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![mon.id, status, latency_ms, status_code, error_msg, now],
        );
        let _ = conn.execute(
            "DELETE FROM uptime_checks WHERE monitor_id = ?1 AND id NOT IN (
                SELECT id FROM uptime_checks WHERE monitor_id = ?1 ORDER BY id DESC LIMIT 200
            )",
            params![mon.id],
        );
    }

    if mon.current_status != status && (status == "down" || (mon.current_status == "down" && status == "up")) {
        let _ = app.emit(
            "uptime_alert",
            serde_json::json!({
                "monitor_id": mon.id,
                "name": mon.name,
                "target": mon.target,
                "status": status,
                "latency_ms": latency_ms,
                "error_msg": error_msg,
            }),
        );
        let tg_msg = if status == "down" {
            format!(
                "🔴 *SERVER DOWN*: `{}`\nTarget: `{}`\nError: `{}`",
                mon.name, mon.target, error_msg
            )
        } else {
            format!(
                "🟢 *SERVER UP*: `{}`\nTarget: `{}`\nLatency: `{}ms`",
                mon.name, mon.target, latency_ms
            )
        };
        crate::ai_agent::push_raybot_alert_message(app, db, &tg_msg);
        send_telegram_uptime_alert(db, &tg_msg).await;
    }

    UptimeCheckRecord {
        id: now,
        monitor_id: mon.id.clone(),
        status,
        latency_ms,
        status_code,
        error_msg,
        checked_at: now,
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn uptime_check_now(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    monitor_id: String,
) -> Result<UptimeCheckRecord, String> {
    let mon = load_monitors(&state.db)?
        .into_iter()
        .find(|m| m.id == monitor_id)
        .ok_or_else(|| "Monitor not found".to_string())?;
    let rec = run_single_uptime_check(&app, &state.db, &state.db_manager, &mon).await;
    sync_active_uptime_shares(&state).await;
    Ok(rec)
}

async fn publish_status_page_inner(
    state: &AppState,
    group_id: Option<&str>,
    server_base_url: &str,
    share_id: Option<&str>,
) -> Result<(String, String), String> {
    let base = server_base_url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("Raydrop server URL is empty".to_string());
    }
    let device_id = state.identity.device_id.clone();
    let gid = group_id.unwrap_or("").trim().to_string();
    let scope = if gid.is_empty() { "all".to_string() } else { gid.clone() };
    let expected_prefix = format!("{}-{}-", device_id, scope);
    let resolved_share_id = match share_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) if existing.starts_with(&expected_prefix) => existing.to_string(),
        _ => {
            let tok = uuid::Uuid::new_v4().simple().to_string();
            format!("{}{}", expected_prefix, &tok[..12])
        }
    };
    let (group_name, group_color, share_id) = if gid.is_empty() {
        (
            "All Monitors".to_string(),
            "#10b981".to_string(),
            resolved_share_id,
        )
    } else {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT name, color FROM uptime_groups WHERE id = ?1",
                params![gid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let (gn, gc) = row.unwrap_or_else(|| ("Monitor Group".to_string(), "#10b981".to_string()));
        (gn, gc, resolved_share_id)
    };

    let all_monitors = load_monitors(&state.db)?;
    let monitors: Vec<UptimeMonitor> = all_monitors
        .into_iter()
        .filter(|m| gid.is_empty() || m.group_id == gid)
        .collect();
    let monitor_ids: std::collections::HashSet<String> =
        monitors.iter().map(|m| m.id.clone()).collect();

    let recent_checks: Vec<UptimeCheckRecord> = {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, monitor_id, status, latency_ms, status_code, error_msg, checked_at
                 FROM uptime_checks ORDER BY id DESC LIMIT 1000",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UptimeCheckRecord {
                    id: r.get(0)?,
                    monitor_id: r.get(1)?,
                    status: r.get(2)?,
                    latency_ms: r.get(3)?,
                    status_code: r.get(4)?,
                    error_msg: r.get(5)?,
                    checked_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok())
            .filter(|c| monitor_ids.contains(&c.monitor_id))
            .collect()
    };

    let payload = serde_json::json!({
        "device_id": device_id,
        "share_id": share_id,
        "group_name": group_name,
        "group_color": group_color,
        "monitors": monitors,
        "checks": recent_checks,
        "updated_at": now_unix_secs(),
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{}/api/uptime/publish", base))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to publish to Raydrop server: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Server returned HTTP {}", resp.status()));
    }
    Ok((format!("{}/status/{}", base, share_id), share_id))
}

async fn sync_active_uptime_shares(state: &AppState) {
    let shares: Vec<(String, String, String)> = {
        let Ok(conn) = state.db.conn.lock() else {
            return;
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT group_id, share_id, server_base_url FROM uptime_shares",
        ) else {
            return;
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))) else {
            return;
        };
        rows.filter_map(|r| r.ok()).collect()
    };

    for (gid, share_id, base_url) in shares {
        let gid_opt = if gid.is_empty() { None } else { Some(gid.as_str()) };
        let _ = publish_status_page_inner(state, gid_opt, &base_url, Some(&share_id)).await;
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn uptime_publish_status_page(
    state: State<'_, Arc<AppState>>,
    group_id: Option<String>,
    server_base_url: String,
    share_id: Option<String>,
) -> Result<String, String> {
    let base = server_base_url.trim().trim_end_matches('/').to_string();
    let gid = group_id.unwrap_or_default().trim().to_string();
    let share_key = if gid.is_empty() { "all".to_string() } else { gid.clone() };
    let (url, resolved_share_id) = publish_status_page_inner(
        &state,
        if gid.is_empty() { None } else { Some(gid.as_str()) },
        &base,
        share_id.as_deref(),
    )
    .await?;

    if let Ok(conn) = state.db.conn.lock() {
        let _ = conn.execute(
            "INSERT INTO uptime_shares (share_key, group_id, share_id, server_base_url, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(share_key) DO UPDATE SET
               group_id = excluded.group_id,
               share_id = excluded.share_id,
               server_base_url = excluded.server_base_url,
               updated_at = excluded.updated_at",
            params![share_key, gid, resolved_share_id, base, now_unix_secs() as i64],
        );
    }

    Ok(url)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn uptime_unpublish_status_page(
    state: State<'_, Arc<AppState>>,
    group_id: Option<String>,
    server_base_url: String,
    share_id: Option<String>,
) -> Result<(), String> {
    let base = server_base_url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("Raydrop server URL is empty".to_string());
    }
    let device_id = state.identity.device_id.clone();
    let gid = group_id.unwrap_or_default().trim().to_string();
    let share_key = if gid.is_empty() { "all".to_string() } else { gid.clone() };
    if let Ok(conn) = state.db.conn.lock() {
        let _ = conn.execute("DELETE FROM uptime_shares WHERE share_key = ?1", params![share_key]);
    }
    let device_prefix = format!("{}-", device_id);
    let share_id = match share_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(explicit) if explicit.starts_with(&device_prefix) => explicit,
        _ => {
            if gid.is_empty() {
                format!("{}-all", device_id)
            } else {
                format!("{}-{}", device_id, gid)
            }
        }
    };

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .delete(format!(
            "{}/api/uptime/status/{}?device_id={}",
            base, share_id, device_id
        ))
        .send()
        .await
        .map_err(|e| format!("Failed to unpublish from Raydrop server: {}", e))?;
    if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NOT_FOUND {
        return Err(format!("Server returned HTTP {}", resp.status()));
    }
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn uptime_export_status_html(state: State<'_, Arc<AppState>>) -> Result<String, String> {
    let monitors = load_monitors(&state.db)?;
    let mut rows = String::new();
    for m in &monitors {
        let badge = if m.current_status == "up" {
            "<span style='color:#10b981;font-weight:700'>UP</span>"
        } else if m.current_status == "down" {
            "<span style='color:#f43f5e;font-weight:700'>DOWN</span>"
        } else {
            "<span style='color:#94a3b8'>UNKNOWN</span>"
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td><code>{}</code></td><td>{}</td><td>{} ms</td></tr>",
            m.name, m.target, badge, m.last_latency_ms
        ));
    }
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset='utf-8'><title>Raydrop Status Page</title><style>body{{font-family:system-ui;background:#020617;color:#e2e8f0;padding:32px}}table{{width:100%;border-collapse:collapse;margin-top:16px}}th,td{{padding:12px;border-bottom:1px solid #1e293b;text-align:left}}</style></head><body><h1>Raydrop Uptime Status</h1><table><thead><tr><th>Service</th><th>Target</th><th>Status</th><th>Latency</th></tr></thead><tbody>{}</tbody></table></body></html>",
        rows
    );
    let out_path = std::env::temp_dir().join("raydrop-status-page.html");
    std::fs::write(&out_path, html.as_bytes()).map_err(|e| e.to_string())?;
    Ok(out_path.to_string_lossy().to_string())
}

pub fn start_uptime_monitor_loop(app: AppHandle, state: Arc<AppState>) {
    crate::runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        let mut first_sync = true;
        loop {
            interval.tick().await;
            let monitors = load_monitors(&state.db).unwrap_or_default();
            let now = now_unix_secs() as i64;
            let mut any_checked = false;
            for mon in monitors {
                if !mon.enabled {
                    continue;
                }
                if now - mon.last_checked_at < mon.interval_minutes * 60 {
                    continue;
                }
                run_single_uptime_check(&app, &state.db, &state.db_manager, &mon).await;
                any_checked = true;
            }
            if first_sync || any_checked {
                first_sync = false;
                sync_active_uptime_shares(&state).await;
            }
        }
    });
}
