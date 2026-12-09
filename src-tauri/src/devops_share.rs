use crate::db::storage::{now_unix_secs, Database};
use crate::network::transport::notify_os;
use crate::state::AppState;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use crate::runtime::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingDevopsShare {
    pub share_id: String,
    pub from_device_id: String,
    pub from_alias: String,
    pub item_type: String, // "ssh" | "db" | "uptime"
    pub item_name: String,
    pub summary: String,
    pub item_json: Value,
}

#[derive(Default)]
pub struct DevopsShareManager {
    pub pending: Mutex<HashMap<String, PendingDevopsShare>>,
    seen_ids: Mutex<HashSet<String>>,
}

async fn send_devops_signal(
    state: &Arc<AppState>,
    target_device_id: &str,
    session_id: &str,
    payload: Value,
) -> Result<(), String> {
    let payload_str = payload.to_string();
    let hex_payload = hex::encode(payload_str.as_bytes());

    let sent_via_relay = if let Some(sig_tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let packet = json!({
            "type": "RELAY_CONTROL",
            "session_id": session_id,
            "from_device_id": state.identity.device_id,
            "target_device_id": target_device_id,
            "payload_json": hex_payload
        })
        .to_string();
        sig_tx.send(packet).is_ok()
    } else {
        false
    };

    let mut lan_sent = false;
    if let Ok(Some(contact)) = state.db.get_contact(target_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let my_dev_id = state.identity.device_id.clone();
            let sid = session_id.to_string();
            let p_clone = payload.clone();
            let send_lan = async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(1500),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = json!({
                        "type": "MEETING_SIGNAL",
                        "from_device_id": my_dev_id,
                        "session_id": sid,
                        "payload": p_clone
                    });
                    if let Ok(data) = serde_json::to_vec(&packet_val) {
                        let len_prefix = (data.len() as u32).to_be_bytes();
                        use tokio::io::AsyncWriteExt;
                        if stream.write_all(&len_prefix).await.is_ok()
                            && stream.write_all(&data).await.is_ok()
                        {
                            return true;
                        }
                    }
                }
                false
            };
            if sent_via_relay {
                crate::runtime::spawn(async move {
                    let _ = send_lan.await;
                });
            } else {
                lan_sent = send_lan.await;
            }
        }
    }

    if sent_via_relay || lan_sent {
        Ok(())
    } else {
        Err("Target device tidak dapat dijangkau (WAN & LAN offline).".to_string())
    }
}

fn save_shared_devops_item(db: &Database, item_type: &str, item: &Value) -> Result<String, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let now = now_unix_secs() as i64;
    match item_type {
        "ssh" => {
            let new_id = format!("ssh_{}", uuid::Uuid::new_v4().simple());
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Shared SSH");
            let host = item.get("host").and_then(|v| v.as_str()).unwrap_or("");
            let port = item.get("port").and_then(|v| v.as_i64()).unwrap_or(22);
            let username = item.get("username").and_then(|v| v.as_str()).unwrap_or("root");
            let auth_type = item.get("auth_type").and_then(|v| v.as_str()).unwrap_or("password");
            let password = item.get("password").and_then(|v| v.as_str()).unwrap_or("");
            let private_key_path = item.get("private_key_path").and_then(|v| v.as_str()).unwrap_or("");
            let notes = item.get("notes").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute(
                "INSERT INTO ssh_servers (id, group_id, name, host, port, username, auth_type, password, private_key_path, notes, last_connected_at, created_at)
                 VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)",
                params![new_id, name, host, port, username, auth_type, password, private_key_path, notes, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(name.to_string())
        }
        "db" => {
            let new_id = format!("dbc_{}", uuid::Uuid::new_v4().simple());
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Shared DB");
            let db_type = item.get("db_type").and_then(|v| v.as_str()).unwrap_or("mysql");
            let host = item.get("host").and_then(|v| v.as_str()).unwrap_or("127.0.0.1");
            let port = item.get("port").and_then(|v| v.as_i64()).unwrap_or(3306);
            let username = item.get("username").and_then(|v| v.as_str()).unwrap_or("");
            let password = item.get("password").and_then(|v| v.as_str()).unwrap_or("");
            let database_name = item.get("database_name").and_then(|v| v.as_str()).unwrap_or("");
            let admin_tool = item.get("admin_tool").and_then(|v| v.as_str()).unwrap_or("adminer");
            conn.execute(
                "INSERT INTO db_connections (id, group_id, name, db_type, host, port, username, password, database_name, ssh_server_id, admin_tool, backup_dir, created_at)
                 VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', ?9, '', ?10)",
                params![new_id, name, db_type, host, port, username, password, database_name, admin_tool, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(name.to_string())
        }
        "uptime" => {
            let new_id = format!("upm_{}", uuid::Uuid::new_v4().simple());
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Shared Monitor");
            let monitor_type = item.get("monitor_type").and_then(|v| v.as_str()).unwrap_or("http");
            let target = item.get("target").and_then(|v| v.as_str()).unwrap_or("").trim();
            let interval_minutes = item.get("interval_minutes").and_then(|v| v.as_i64()).unwrap_or(5).max(1);
            let timeout_secs = item.get("timeout_secs").and_then(|v| v.as_i64()).unwrap_or(10).clamp(2, 60);
            let expected_status = item.get("expected_status").and_then(|v| v.as_i64()).unwrap_or(200);
            let enabled = if item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 };
            conn.execute(
                "INSERT INTO uptime_monitors (id, group_id, name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled, current_status, last_latency_ms, last_checked_at, last_error, created_at)
                 VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'unknown', 0, 0, '', ?9)",
                params![new_id, name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(name.to_string())
        }
        _ => Err(format!("Unknown DevOps item_type: {}", item_type)),
    }
}

pub fn handle_devops_share_signal(
    app: &AppHandle,
    state: &Arc<AppState>,
    from_device_id: &str,
    session_id: &str,
    payload: &Value,
) -> bool {
    if !session_id.starts_with("devops_share:") {
        return false;
    }

    let kind = payload.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let share_id = payload
        .get("share_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if kind == "DEVOPS_SHARE_ACK" {
        let accepted = payload.get("accepted").and_then(|v| v.as_bool()).unwrap_or(false);
        let item_name = payload.get("item_name").and_then(|v| v.as_str()).unwrap_or("Config");
        let peer_alias = payload.get("from_alias").and_then(|v| v.as_str()).unwrap_or(from_device_id);
        let _ = app.emit(
            "devops_share_ack",
            json!({
                "share_id": share_id,
                "accepted": accepted,
                "item_name": item_name,
                "peer_alias": peer_alias,
            }),
        );
        return true;
    }

    if kind != "DEVOPS_SHARE_OFFER" || share_id.is_empty() {
        return true;
    }

    // Deduplicate dual-path (WAN + LAN) delivery
    {
        let mut seen = state.devops_share.seen_ids.lock().unwrap();
        if seen.contains(&share_id) {
            return true;
        }
        if seen.len() > 200 {
            seen.clear();
        }
        seen.insert(share_id.clone());
    }

    let contact = state.db.get_contact(from_device_id).ok().flatten();
    let trust_level = contact
        .as_ref()
        .map(|c| {
            if c.is_own_device {
                "trusted_auto_accept".to_string()
            } else {
                c.trust_level.clone()
            }
        })
        .unwrap_or_else(|| "ask".to_string());

    if trust_level == "blocked" {
        return true;
    }

    let item_type = payload.get("item_type").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let item_name = payload.get("item_name").and_then(|v| v.as_str()).unwrap_or("Config").to_string();
    let summary = payload.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let from_alias = payload
        .get("from_alias")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| contact.as_ref().map(|c| c.custom_name.clone().unwrap_or_else(|| c.alias_name.clone())))
        .unwrap_or_else(|| from_device_id.to_string());
    let item_json = payload.get("item_json").cloned().unwrap_or(Value::Null);

    let offer = PendingDevopsShare {
        share_id: share_id.clone(),
        from_device_id: from_device_id.to_string(),
        from_alias: from_alias.clone(),
        item_type: item_type.clone(),
        item_name: item_name.clone(),
        summary,
        item_json: item_json.clone(),
    };

    if trust_level == "trusted_auto_accept" {
        if save_shared_devops_item(&state.db, &item_type, &item_json).is_ok() {
            let _ = app.emit(
                "devops_config_received",
                json!({
                    "item_type": item_type,
                    "item_name": item_name,
                    "from_alias": from_alias,
                    "auto_accepted": true,
                }),
            );
            notify_os(
                app,
                "Raydrop Auto-Accept: DevOps Config",
                &format!("{} ({}) dari {} otomatis tersimpan.", item_name, item_type.to_uppercase(), from_alias),
            );
            let st_c = state.clone();
            let target = from_device_id.to_string();
            let sid = format!("devops_share:{}", share_id);
            let my_alias = state.settings.lock().unwrap().alias_name.clone();
            let ack = json!({
                "kind": "DEVOPS_SHARE_ACK",
                "share_id": share_id,
                "accepted": true,
                "item_name": item_name,
                "from_alias": my_alias,
            });
            crate::runtime::spawn(async move {
                let _ = send_devops_signal(&st_c, &target, &sid, ack).await;
            });
        }
    } else {
        state
            .devops_share
            .pending
            .lock()
            .unwrap()
            .insert(share_id, offer.clone());
        crate::network::transport::popup_and_focus_main_window(app);
        let _ = app.emit("incoming_devops_share", &offer);
    }

    true
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn devops_share_config(
    state: State<'_, Arc<AppState>>,
    target_device_id: String,
    item_type: String,
    item_id: String,
) -> Result<String, String> {
    let (item_name, summary, item_json) = {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        match item_type.as_str() {
            "ssh" => conn
                .query_row(
                    "SELECT name, host, port, username, auth_type, password, private_key_path, notes FROM ssh_servers WHERE id = ?1",
                    params![item_id],
                    |r| {
                        let name: String = r.get(0)?;
                        let host: String = r.get(1)?;
                        let port: i64 = r.get(2)?;
                        let username: String = r.get(3)?;
                        let auth_type: String = r.get(4)?;
                        let password: String = r.get(5)?;
                        let key_path: String = r.get(6)?;
                        let notes: String = r.get(7)?;
                        Ok((
                            name.clone(),
                            format!("{}@{}:{}", username, host, port),
                            json!({
                                "name": name,
                                "host": host,
                                "port": port,
                                "username": username,
                                "auth_type": auth_type,
                                "password": password,
                                "private_key_path": key_path,
                                "notes": notes,
                            }),
                        ))
                    },
                )
                .map_err(|_| "SSH Server tidak ditemukan".to_string())?,
            "db" => conn
                .query_row(
                    "SELECT name, db_type, host, port, username, password, database_name, admin_tool FROM db_connections WHERE id = ?1",
                    params![item_id],
                    |r| {
                        let name: String = r.get(0)?;
                        let db_type: String = r.get(1)?;
                        let host: String = r.get(2)?;
                        let port: i64 = r.get(3)?;
                        let username: String = r.get(4)?;
                        let password: String = r.get(5)?;
                        let database_name: String = r.get(6)?;
                        let admin_tool: String = r.get(7)?;
                        Ok((
                            name.clone(),
                            format!("{} • {}:{}/{}", db_type, host, port, database_name),
                            json!({
                                "name": name,
                                "db_type": db_type,
                                "host": host,
                                "port": port,
                                "username": username,
                                "password": password,
                                "database_name": database_name,
                                "admin_tool": admin_tool,
                            }),
                        ))
                    },
                )
                .map_err(|_| "Database Connection tidak ditemukan".to_string())?,
            "uptime" => conn
                .query_row(
                    "SELECT name, monitor_type, target, interval_minutes, timeout_secs, expected_status, enabled FROM uptime_monitors WHERE id = ?1",
                    params![item_id],
                    |r| {
                        let name: String = r.get(0)?;
                        let monitor_type: String = r.get(1)?;
                        let target: String = r.get(2)?;
                        let interval_minutes: i64 = r.get(3)?;
                        let timeout_secs: i64 = r.get(4)?;
                        let expected_status: i64 = r.get(5)?;
                        let enabled: bool = r.get::<_, i64>(6)? != 0;
                        Ok((
                            name.clone(),
                            format!("{} • {}", monitor_type.to_uppercase(), target),
                            json!({
                                "name": name,
                                "monitor_type": monitor_type,
                                "target": target,
                                "interval_minutes": interval_minutes,
                                "timeout_secs": timeout_secs,
                                "expected_status": expected_status,
                                "enabled": enabled,
                            }),
                        ))
                    },
                )
                .map_err(|_| "Uptime Monitor tidak ditemukan".to_string())?,
            _ => return Err(format!("Unsupported item_type: {}", item_type)),
        }
    };

    let share_id = format!("dvs_{}", uuid::Uuid::new_v4().simple());
    let my_alias = state.settings.lock().unwrap().alias_name.clone();
    let payload = json!({
        "kind": "DEVOPS_SHARE_OFFER",
        "share_id": share_id,
        "from_device_id": state.identity.device_id,
        "from_alias": my_alias,
        "item_type": item_type,
        "item_name": item_name,
        "summary": summary,
        "item_json": item_json,
    });

    send_devops_signal(
        state.inner(),
        &target_device_id,
        &format!("devops_share:{}", share_id),
        payload,
    )
    .await?;

    Ok(share_id)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn devops_respond_share(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    share_id: String,
    accepted: bool,
) -> Result<(), String> {
    let offer = state
        .devops_share
        .pending
        .lock()
        .unwrap()
        .remove(&share_id)
        .ok_or_else(|| "Share offer sudah kadaluarsa atau tidak ditemukan.".to_string())?;

    if accepted {
        save_shared_devops_item(&state.db, &offer.item_type, &offer.item_json)?;
        let _ = app.emit(
            "devops_config_received",
            json!({
                "item_type": offer.item_type,
                "item_name": offer.item_name,
                "from_alias": offer.from_alias,
                "auto_accepted": false,
            }),
        );
    }

    let my_alias = state.settings.lock().unwrap().alias_name.clone();
    let ack = json!({
        "kind": "DEVOPS_SHARE_ACK",
        "share_id": share_id,
        "accepted": accepted,
        "item_name": offer.item_name,
        "from_alias": my_alias,
    });
    let _ = send_devops_signal(
        state.inner(),
        &offer.from_device_id,
        &format!("devops_share:{}", share_id),
        ack,
    )
    .await;

    Ok(())
}
