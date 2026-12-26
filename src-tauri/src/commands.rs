use crate::db::storage::{now_unix_secs, AppSettings, ChatGroup, ChatMessage, Contact, GroupMember, TransferRecord};
use crate::network::transport::{initiate_peer_transfer, resume_peer_transfer};
use crate::os::{register_context_menu, set_autostart};
use crate::state::{AppState, IncomingRequestDecision};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{atomic::Ordering, Arc};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize)]
pub struct AppStateSnapshot {
    pub settings: AppSettings,
    pub ed25519_pubkey: String,
    pub os_type: String,
    pub local_ip: String,
    pub mac_address: Option<String>,
    pub listen_port: u16,
    pub wan_reflexive_addr: Option<String>,
    pub signaling_connected: bool,
    pub queued_cli_files: Vec<String>,
    pub queued_convert_files: Vec<String>,
    pub my_rank_exp: u64,
}

#[derive(Debug, Deserialize)]
pub struct CloudDeviceItem {
    pub device_id: String,
    pub user_email: String,
    pub user_name: String,
    pub device_name: String,
    pub os_type: String,
    pub ed25519_pubkey: String,
    pub last_ip: Option<String>,
    pub is_online: bool,
}

#[derive(Debug, Deserialize)]
pub struct CloudContactItem {
    pub email: String,
    pub name: String,
    pub trust_level: String,
    pub devices: Vec<CloudDeviceItem>,
}

#[tauri::command]
pub async fn get_app_state(state: State<'_, Arc<AppState>>) -> Result<AppStateSnapshot, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let settings = st
            .settings
            .lock()
            .map_err(|e| e.to_string())?
            .clone();
        let wan_reflexive_addr = st
            .wan_reflexive_addr
            .lock()
            .map_err(|e| e.to_string())?
            .clone();
        let mut queued = st
            .queued_cli_files
            .lock()
            .map_err(|e| e.to_string())?;
        let queued_cli_files = std::mem::take(&mut *queued);

        let mut queued_conv = st
            .queued_convert_files
            .lock()
            .map_err(|e| e.to_string())?;
        let queued_convert_files = std::mem::take(&mut *queued_conv);

        Ok(AppStateSnapshot {
            settings,
            ed25519_pubkey: st.identity.public_hex(),
            os_type: std::env::consts::OS.to_string(),
            local_ip: st.local_ip.clone(),
            mac_address: get_local_mac_address(&st.local_ip),
            listen_port: st.listen_port,
            wan_reflexive_addr,
            signaling_connected: st.is_signaling_connected(),
            queued_cli_files,
            queued_convert_files,
            my_rank_exp: st.db.compute_my_rank_exp().unwrap_or(0),
        })
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub fn save_cloud_session(
    state: State<'_, Arc<AppState>>,
    user_id: String,
    user_email: String,
    user_name: String,
    auth_token: String,
    device_name: Option<String>,
) -> Result<AppSettings, String> {
    // Switch active SQLite DB to this user's isolated database (`storage_user_<uid>.db`)
    state.db.switch_user_db(Some(&user_id))?;

    state.db.set_setting("user_id", &user_id)?;
    state.db.set_setting("user_email", &user_email)?;
    state.db.set_setting("user_name", &user_name)?;
    state.db.set_setting("auth_token", &auth_token)?;

    let mut s = state.settings.lock().map_err(|e| e.to_string())?;
    s.user_id = Some(user_id);
    s.user_email = Some(user_email);
    s.user_name = Some(user_name);
    s.auth_token = Some(auth_token.clone());

    if let Some(dn) = device_name {
        let trimmed = dn.trim();
        if !trimmed.is_empty() {
            state.db.set_setting("alias_name", trimmed)?;
            s.alias_name = trimmed.to_string();
        }
    } else if let Ok(Some(saved_alias)) = state.db.get_setting("alias_name") {
        if !saved_alias.trim().is_empty() {
            s.alias_name = saved_alias;
        }
    }

    // Re-send authenticated REGISTER packet over active signaling WebSocket
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let ts = now_unix_secs();
        let sign_payload = format!("RAYDROP_REGISTER:{}:{ts}", state.identity.device_id);
        let sig = state.identity.sign_message(sign_payload.as_bytes());
        let reg_msg = json!({
            "type": "REGISTER",
            "device_id": state.identity.device_id,
            "alias_name": s.alias_name,
            "ed25519_pubkey": state.identity.public_hex(),
            "timestamp": ts,
            "signature": sig,
            "auth_token": auth_token
        })
        .to_string();
        let _ = tx.send(reg_msg);
    }

    state.db.checkpoint_wal();
    #[cfg(target_os = "windows")]
    let _ = crate::win_service::sync_config_to_system_service_dir();

    Ok(s.clone())
}

#[tauri::command]
pub fn logout_cloud_session(state: State<'_, Arc<AppState>>) -> Result<AppSettings, String> {
    state.db.switch_user_db(None)?;
    state.db.set_setting("user_id", "")?;
    state.db.set_setting("user_email", "")?;
    state.db.set_setting("user_name", "")?;
    state.db.set_setting("auth_token", "")?;

    let mut s = state.settings.lock().map_err(|e| e.to_string())?;
    s.user_id = None;
    s.user_email = None;
    s.user_name = None;
    s.auth_token = None;
    state.db.checkpoint_wal();
    #[cfg(target_os = "windows")]
    let _ = crate::win_service::sync_config_to_system_service_dir();
    Ok(s.clone())
}

#[tauri::command]
pub async fn sync_cloud_data_to_local(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    my_devices: Vec<CloudDeviceItem>,
    contacts: Vec<CloudContactItem>,
) -> Result<Vec<Contact>, String> {
    let st = state.inner().clone();
    let app_clone = app.clone();
    let online_peer_ids = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let online_peer_ids_clone = online_peer_ids.clone();
    let res = tokio::task::spawn_blocking(move || {
        let now = now_unix_secs();

        // 1. Upsert all other devices belonging to the user's own account (My Devices / Tailnet)
        for dev in my_devices {
            if dev.device_id == st.identity.device_id {
                continue;
            }
            let existing = st.db.get_contact(&dev.device_id).ok().flatten();
            let net_type = existing
                .as_ref()
                .map(|c| c.network_type.clone())
                .unwrap_or_else(|| "wan".to_string());
            let last_port = existing.as_ref().and_then(|c| c.last_known_port);
            let last_ip = existing
                .as_ref()
                .and_then(|c| c.last_known_ip.clone())
                .or(dev.last_ip);

            let c = Contact {
                device_id: dev.device_id,
                alias_name: dev.device_name,
                custom_name: existing.as_ref().and_then(|c| c.custom_name.clone()),
                user_email: Some(dev.user_email),
                user_name: Some(dev.user_name),
                os_type: Some(dev.os_type),
                is_own_device: true,
                ed25519_pubkey: Some(dev.ed25519_pubkey),
                network_type: net_type,
                last_known_ip: last_ip,
                last_known_port: last_port,
                trust_level: "trusted_auto_accept".to_string(),
                is_online: dev.is_online,
                last_seen_at: now,
                created_at: now,
                avatar_hash: existing.as_ref().and_then(|c| c.avatar_hash.clone()),
                rank_exp: existing.as_ref().map(|c| c.rank_exp).unwrap_or(0),
                mac_address: existing.as_ref().and_then(|c| c.mac_address.clone()),
                mesh_status: existing.as_ref().map(|c| c.mesh_status.clone()).unwrap_or_else(|| "approved".to_string()),
                app_version: existing.as_ref().and_then(|c| c.app_version.clone()),
            };
            let _ = st.db.upsert_contact(&c);
        }

        // 2. Upsert all devices belonging to saved Cloud Contacts
        for contact_group in contacts {
            for dev in contact_group.devices {
                if dev.device_id == st.identity.device_id {
                    continue;
                }
                let existing = st.db.get_contact(&dev.device_id).ok().flatten();
                let net_type = existing
                    .as_ref()
                    .map(|c| c.network_type.clone())
                    .unwrap_or_else(|| "wan".to_string());
                let last_port = existing.as_ref().and_then(|c| c.last_known_port);
                let last_ip = existing
                    .as_ref()
                    .and_then(|c| c.last_known_ip.clone())
                    .or(dev.last_ip);

                let c = Contact {
                    device_id: dev.device_id,
                    alias_name: dev.device_name,
                    custom_name: existing.as_ref().and_then(|c| c.custom_name.clone()),
                    user_email: Some(contact_group.email.clone()),
                    user_name: Some(contact_group.name.clone()),
                    os_type: Some(dev.os_type),
                    is_own_device: false,
                    ed25519_pubkey: Some(dev.ed25519_pubkey),
                    network_type: net_type,
                    last_known_ip: last_ip,
                    last_known_port: last_port,
                    trust_level: if existing.as_ref().map(|c| c.trust_level.as_str()) == Some("trusted_auto_accept")
                        && contact_group.trust_level != "blocked"
                    {
                        "trusted_auto_accept".to_string()
                    } else {
                        contact_group.trust_level.clone()
                    },
                    is_online: dev.is_online,
                    last_seen_at: now,
                    created_at: now,
                    avatar_hash: existing.as_ref().and_then(|c| c.avatar_hash.clone()),
                    rank_exp: existing.as_ref().map(|c| c.rank_exp).unwrap_or(0),
                    mac_address: existing.as_ref().and_then(|c| c.mac_address.clone()),
                    mesh_status: existing.as_ref().map(|c| c.mesh_status.clone()).unwrap_or_else(|| "none".to_string()),
                    app_version: existing.as_ref().and_then(|c| c.app_version.clone()),
                };
                if c.is_online {
                    if let Ok(mut guard) = online_peer_ids_clone.lock() {
                        guard.push(c.device_id.clone());
                    }
                }
                let _ = st.db.upsert_contact(&c);
            }
        }

        st.db.list_contacts()
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?;

    if let Ok(ids) = online_peer_ids.lock() {
        for pid in ids.iter() {
            flush_pending_for_peer(&app_clone, state.inner(), pid);
        }
    }
    res
}

#[tauri::command]
pub fn delete_local_contact(
    state: State<'_, Arc<AppState>>,
    device_id: Option<String>,
    email: Option<String>,
) -> Result<(), String> {
    if let Some(did) = device_id {
        state.db.delete_contact_by_device_id(&did)?;
    }
    if let Some(em) = email {
        state.db.delete_contacts_by_email(&em)?;
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_discoverability(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<bool, String> {
    state
        .db
        .set_setting("discoverable", if enabled { "true" } else { "false" })?;
    {
        let mut s = state.settings.lock().map_err(|e| e.to_string())?;
        s.discoverable = enabled;
    }
    if !enabled {
        // Immediately drop signaling channel so the WebSocket closes and server marks us offline
        *state.signaling_tx.lock().unwrap() = None;
        state
            .signaling_connected
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let _ = app.emit("signaling_status_changed", false);
    }
    Ok(enabled)
}

#[tauri::command]
pub fn toggle_autostart(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<bool, String> {
    let _ = set_autostart(enabled)?;
    state
        .db
        .set_setting("autostart", if enabled { "true" } else { "false" })?;
    let mut s = state.settings.lock().map_err(|e| e.to_string())?;
    s.autostart = enabled;
    Ok(enabled)
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, Arc<AppState>>,
    alias_name: String,
    download_dir: String,
    signaling_url: String,
    stun_addr: String,
    autostart: Option<bool>,
    speed_limit_mbps: Option<u32>,
    auto_categorize: Option<bool>,
    max_concurrent_downloads: Option<u32>,
) -> Result<AppSettings, String> {
    let resolved_stun = if stun_addr.trim().is_empty() {
        let host = signaling_url
            .trim()
            .trim_start_matches("wss://")
            .trim_start_matches("ws://")
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("stun.raydrop.web.id")
            .split(':')
            .next()
            .unwrap_or("stun.raydrop.web.id");
        format!("{host}:3478")
    } else {
        stun_addr.trim().to_string()
    };

    let clean_alias = if alias_name.trim().is_empty() {
        "Raydrop-Device".to_string()
    } else {
        alias_name.trim().to_string()
    };

    state.db.set_setting("alias_name", &clean_alias)?;
    state.db.set_setting("download_dir", &download_dir)?;
    state.db.set_setting("signaling_url", signaling_url.trim())?;
    state.db.set_setting("stun_addr", &resolved_stun)?;

    let (result_settings, auth_token_opt) = {
        let mut s = state.settings.lock().map_err(|e| e.to_string())?;
        s.alias_name = clean_alias.clone();
        s.download_dir = download_dir.clone();
        s.signaling_url = signaling_url.trim().to_string();
        s.stun_addr = resolved_stun;

        state.http_downloader.set_save_dir(std::path::PathBuf::from(download_dir));

        if let Some(limit) = speed_limit_mbps {
            state.db.set_setting("speed_limit_mbps", &limit.to_string())?;
            s.speed_limit_mbps = limit;
        }

        if let Some(cat) = auto_categorize {
            state.db.set_setting("auto_categorize", if cat { "true" } else { "false" })?;
            s.auto_categorize = cat;
            state.http_downloader.set_auto_categorize(cat);
        }

        if let Some(conc) = max_concurrent_downloads {
            state.db.set_setting("max_concurrent_downloads", &conc.to_string())?;
            s.max_concurrent_downloads = conc;
            state.http_downloader.set_max_concurrent_downloads(conc);
        }

        if let Some(auto) = autostart {
            let _ = set_autostart(auto);
            state
                .db
                .set_setting("autostart", if auto { "true" } else { "false" })?;
            s.autostart = auto;
        }

        (s.clone(), s.auth_token.clone())
    };

    // Re-register with signaling server and broadcast updated alias to all contacts
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let ts = now_unix_secs();
        let sign_payload = format!("RAYDROP_REGISTER:{}:{ts}", state.identity.device_id);
        let sig = state.identity.sign_message(sign_payload.as_bytes());
        let local_mac = get_local_mac_address(&state.local_ip);
        let reg_msg = json!({
            "type": "REGISTER",
            "device_id": state.identity.device_id,
            "alias_name": clean_alias,
            "ed25519_pubkey": state.identity.public_hex(),
            "timestamp": ts,
            "signature": sig,
            "auth_token": auth_token_opt,
            "mac_address": local_mac
        })
        .to_string();
        let _ = tx.send(reg_msg);

        if let Ok(contacts) = state.db.list_contacts() {
            let payload = json!({
                "control_type": "ALIAS_UPDATED",
                "alias_name": clean_alias,
            })
            .to_string();
            let hex_payload = hex::encode(payload.as_bytes());
            for c in contacts {
                if c.device_id == state.identity.device_id {
                    continue;
                }
                let msg = json!({
                    "type": "RELAY_CONTROL",
                    "session_id": format!("alias_ctl:{}", state.identity.device_id),
                    "from_device_id": state.identity.device_id,
                    "target_device_id": c.device_id,
                    "payload_json": hex_payload,
                })
                .to_string();
                let _ = tx.send(msg);
            }
        }
    }

    Ok(result_settings)
}

#[tauri::command]
pub fn set_ui_theme(
    state: State<'_, Arc<AppState>>,
    theme: String,
) -> Result<String, String> {
    let clean = theme.trim().to_string();
    state.db.set_setting("theme", &clean)?;
    if let Ok(mut s) = state.settings.lock() {
        s.theme = clean.clone();
    }
    Ok(clean)
}

#[tauri::command]
pub fn set_speed_limit(state: State<'_, Arc<AppState>>, speed_limit_mbps: u32) -> Result<u32, String> {
    state.db.set_setting("speed_limit_mbps", &speed_limit_mbps.to_string())?;
    let mut s = state.settings.lock().map_err(|e| e.to_string())?;
    s.speed_limit_mbps = speed_limit_mbps;
    Ok(speed_limit_mbps)
}

#[tauri::command]
pub async fn get_contacts(state: State<'_, Arc<AppState>>) -> Result<Vec<Contact>, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || st.db.list_contacts())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub fn add_wan_contact(
    state: State<'_, Arc<AppState>>,
    device_id: String,
    alias_name: String,
    direct_ip_port: Option<String>,
) -> Result<Contact, String> {
    let clean_id = device_id.trim().to_uppercase();
    if !clean_id.starts_with("RAY-") {
        return Err("Device ID must start with RAY-XXXX-XXXX-XXXX".to_string());
    }

    let (last_known_ip, last_known_port) = if let Some(addr_str) = direct_ip_port {
        let trimmed = addr_str.trim();
        if let Some((ip, port_s)) = trimmed.rsplit_once(':') {
            (Some(ip.to_string()), port_s.parse::<u16>().ok())
        } else if !trimmed.is_empty() {
            (Some(trimmed.to_string()), None)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let contact = Contact {
        device_id: clean_id.clone(),
        alias_name: alias_name.trim().to_string(),
        custom_name: None,
        user_email: None,
        user_name: None,
        os_type: None,
        is_own_device: false,
        ed25519_pubkey: None,
        network_type: "wan".to_string(),
        last_known_ip,
        last_known_port,
        trust_level: "ask".to_string(),
        is_online: false,
        last_seen_at: now_unix_secs(),
        created_at: now_unix_secs(),
        avatar_hash: None,
        rank_exp: 0,
        mac_address: None,
        mesh_status: "none".to_string(),
        app_version: None,
    };
    state.db.upsert_contact(&contact)?;

    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let lookup = json!({
            "type": "PEER_LOOKUP",
            "target_device_id": clean_id
        })
        .to_string();
        let _ = tx.send(lookup);
    }

    Ok(contact)
}

#[tauri::command]
pub fn update_contact_trust(
    state: State<'_, Arc<AppState>>,
    device_id: String,
    trust_level: String,
    user_email: Option<String>,
) -> Result<(), String> {
    if let Some(email) = user_email {
        if !email.trim().is_empty() {
            state.db.update_contact_trust_by_email(&email, &trust_level)?;
            return Ok(());
        }
    }
    state.db.update_contact_trust(&device_id, &trust_level)
}

#[tauri::command]
pub async fn initiate_transfer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    target_device_id: String,
    file_paths: Vec<String>,
    chat_attachment: Option<bool>,
) -> Result<String, String> {
    crate::network::transport::initiate_peer_transfer_with_options(
        app,
        state.inner().clone(),
        target_device_id,
        file_paths,
        chat_attachment.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn resume_transfer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    session_id: String,
) -> Result<String, String> {
    resume_peer_transfer(app, state.inner().clone(), session_id).await
}

pub(crate) fn send_transfer_control(
    state: &Arc<AppState>,
    session_id: &str,
    peer_device_id: &str,
    control_type: &str,
    reason: Option<&str>,
) {
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let payload = serde_json::json!({
            "control_type": control_type,
            "session_id": session_id,
            "reason": reason,
        })
        .to_string();
        let msg = serde_json::json!({
            "type": "RELAY_CONTROL",
            "session_id": format!("transfer_ctl:{}", session_id),
            "from_device_id": state.identity.device_id,
            "target_device_id": peer_device_id,
            "payload_json": hex::encode(payload.as_bytes())
        })
        .to_string();
        let _ = tx.send(msg);
    }
}

#[tauri::command]
pub fn pause_transfer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    session_id: String,
) -> Result<(), String> {
    if let Some(flag) = state
        .active_cancellations
        .lock()
        .map_err(|e| e.to_string())?
        .get(&session_id)
    {
        flag.store(true, Ordering::Relaxed);
    }
    if let Ok(Some(mut rec)) = state.db.get_transfer(&session_id) {
        let peer_id = rec.peer_device_id.clone();
        rec.status = "paused".to_string();
        let _ = state.db.upsert_transfer(&rec);
        let _ = app.emit("transfer_state_changed", &rec);
        send_transfer_control(state.inner(), &session_id, &peer_id, "TRANSFER_PAUSE", None);
    }
    Ok(())
}

#[tauri::command]
pub fn respond_transfer_request(
    state: State<'_, Arc<AppState>>,
    session_id: String,
    accepted: bool,
    target_directory: Option<String>,
) -> Result<(), String> {
    if let Some(sender) = state
        .pending_requests
        .lock()
        .map_err(|e| e.to_string())?
        .remove(&session_id)
    {
        let _ = sender.send(IncomingRequestDecision {
            accepted,
            target_directory,
        });
    }
    Ok(())
}

#[tauri::command]
pub fn cancel_transfer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    session_id: String,
) -> Result<(), String> {
    if let Some(flag) = state
        .active_cancellations
        .lock()
        .map_err(|e| e.to_string())?
        .get(&session_id)
    {
        flag.store(true, Ordering::Relaxed);
    }
    if let Ok(Some(mut rec)) = state.db.get_transfer(&session_id) {
        let peer_id = rec.peer_device_id.clone();
        let peer_reason = if rec.direction == "outgoing" {
            "Cancelled by sender"
        } else {
            "Cancelled by receiver"
        };
        rec.status = "cancelled".to_string();
        rec.error_reason = Some("Cancelled by you on this device".to_string());
        let _ = state.db.upsert_transfer(&rec);
        let _ = app.emit("transfer_state_changed", &rec);
        send_transfer_control(
            state.inner(),
            &session_id,
            &peer_id,
            "TRANSFER_CANCEL",
            Some(peer_reason),
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn get_transfer_history(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<TransferRecord>, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || st.db.list_transfers())
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
pub async fn delete_transfer_record(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    if let Some(raw_http_id) = id.strip_prefix("http_") {
        let _ = state.http_downloader.delete_task(raw_http_id, false).await;
    }
    state.db.delete_transfer_record(&id)
}

#[tauri::command]
pub fn clear_transfer_history(
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state.db.clear_transfer_history()
}

#[tauri::command]
pub fn register_os_context_menu() -> Result<String, String> {
    register_context_menu()
}

#[tauri::command]
pub fn get_win11_direct_menu() -> bool {
    crate::os::get_win11_direct_menu_status()
}

#[tauri::command]
pub fn toggle_win11_direct_menu(enabled: bool) -> Result<bool, String> {
    crate::os::set_win11_direct_menu(enabled)
}

#[cfg(target_os = "windows")]
mod win_shell {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::ptr;

    #[link(name = "shell32")]
    extern "system" {
        fn ILCreateFromPathW(psz_path: *const u16) -> *mut std::ffi::c_void;
        fn ILFree(pidl: *mut std::ffi::c_void);
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const std::ffi::c_void,
            cidl: u32,
            apidl: *const *const std::ffi::c_void,
            dw_flags: u32,
        ) -> i32;
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            lpOperation: *const u16,
            lpFile: *const u16,
            lpParameters: *const u16,
            lpDirectory: *const u16,
            nShowCmd: i32,
        ) -> usize;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut std::ffi::c_void, dw_co_init: u32) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
    }

    pub fn allow_foreground() {
        unsafe {
            let _ = AllowSetForegroundWindow(0xFFFF_FFFF);
        }
    }

    pub fn open_file_with_default_app(path: &Path) -> Result<(), String> {
        let clean_str = path
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', r"\");
        let wide: Vec<u16> = OsStr::new(&clean_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let open_op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let _ = AllowSetForegroundWindow(0xFFFF_FFFF);
            let res = ShellExecuteW(
                ptr::null_mut(),
                open_op.as_ptr(),
                wide.as_ptr(),
                ptr::null(),
                ptr::null(),
                1, // SW_SHOWNORMAL
            );
            if res > 32 {
                return Ok(());
            }
        }

        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &clean_str])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to open file: {e}"))?;
        Ok(())
    }

    pub fn reveal_and_select_file(path: &Path) -> Result<(), String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let clean_str = canonical
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', r"\");
        let wide: Vec<u16> = OsStr::new(&clean_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let _ = AllowSetForegroundWindow(0xFFFF_FFFF);
            let _ = CoInitializeEx(ptr::null_mut(), 0x2); // COINIT_APARTMENTTHREADED
            let pidl = ILCreateFromPathW(wide.as_ptr());
            if !pidl.is_null() {
                let hr = SHOpenFolderAndSelectItems(pidl, 0, ptr::null(), 0);
                ILFree(pidl);
                if hr >= 0 {
                    return Ok(());
                }
            }
        }

        // Fallback to explorer.exe /select,"<path>"
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", clean_str))
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
pub fn open_file_path(app: AppHandle, path: String) -> Result<(), String> {
    let p = std::path::PathBuf::from(&path);
    if !p.exists() {
        return Err(format!("File or folder not found: {path}"));
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_always_on_top(false);
    }

    #[cfg(target_os = "windows")]
    {
        win_shell::open_file_with_default_app(&p)?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&p)
            .spawn()
            .map_err(|e| format!("Failed to open file: {e}"))?;
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&p)
            .spawn()
            .map_err(|e| format!("Failed to open file: {e}"))?;
    }

    #[cfg(target_os = "android")]
    {
        use tauri::Emitter;
        let _ = app.emit("open_file_requested", &path);
    }

    Ok(())
}

#[tauri::command]
pub fn open_folder_path(app: AppHandle, path: String) -> Result<(), String> {
    let p = std::path::PathBuf::from(&path);

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_always_on_top(false);
    }

    // If the file is still downloading/paused as `.raypart`, select the `.raypart` file in Explorer!
    let target_item = if p.exists() {
        Some(p.clone())
    } else {
        let part_candidate = p.with_file_name(format!(
            "{}.raypart",
            p.file_name().and_then(|n| n.to_str()).unwrap_or("file")
        ));
        if part_candidate.exists() {
            Some(part_candidate)
        } else {
            None
        }
    };

    #[cfg(target_os = "windows")]
    {
        win_shell::allow_foreground();
        if let Some(ref item) = target_item {
            if item.is_file() {
                let item_for_ui = item.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = app.run_on_main_thread(move || {
                    let res = win_shell::reveal_and_select_file(&item_for_ui);
                    let _ = tx.send(res);
                });
                if let Ok(res) = rx.recv_timeout(std::time::Duration::from_secs(3)) {
                    return res;
                }
                return win_shell::reveal_and_select_file(item);
            }
        }

        let dir_to_open = if let Some(ref item) = target_item {
            if item.is_dir() {
                item.clone()
            } else if let Some(parent) = item.parent() {
                parent.to_path_buf()
            } else {
                return Err(format!("Folder not found: {path}"));
            }
        } else if let Some(parent) = p.parent() {
            if parent.exists() {
                parent.to_path_buf()
            } else {
                return Err(format!("Folder not found: {path}"));
            }
        } else {
            return Err(format!("Folder not found: {path}"));
        };

        let canonical = std::fs::canonicalize(&dir_to_open).unwrap_or(dir_to_open);
        let win_dir = canonical
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\");
        std::process::Command::new("explorer.exe")
            .arg(&win_dir)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(ref item) = target_item {
            if item.is_file() {
                std::process::Command::new("open")
                    .arg("-R")
                    .arg(item)
                    .spawn()
                    .map_err(|e| format!("Failed to open folder: {e}"))?;
                return Ok(());
            }
        }
        let dir_to_open = if p.exists() && p.is_dir() {
            p
        } else if let Some(parent) = p.parent() {
            parent.to_path_buf()
        } else {
            return Err(format!("Folder not found: {path}"));
        };
        std::process::Command::new("open")
            .arg(&dir_to_open)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }

    #[cfg(target_os = "linux")]
    {
        let dir_to_open = if p.exists() && p.is_dir() {
            p
        } else if let Some(parent) = p.parent() {
            parent.to_path_buf()
        } else {
            return Err(format!("Folder not found: {path}"));
        };
        std::process::Command::new("xdg-open")
            .arg(&dir_to_open)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }

    #[cfg(target_os = "android")]
    {
        use tauri::Emitter;
        let folder_path = if p.is_dir() {
            path.clone()
        } else if let Some(parent) = p.parent() {
            parent.to_string_lossy().to_string()
        } else {
            path.clone()
        };
        let _ = app.emit("open_folder_requested", &folder_path);
    }

    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_title: String,
    pub release_notes: String,
    pub release_date: String,
    pub html_url: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub is_building: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProgressPayload {
    pub downloaded: u64,
    pub total: u64,
    pub percent: f64,
    pub speed_bytes_sec: u64,
}

fn parse_semver(v: &str) -> Vec<u64> {
    let clean = v.trim_start_matches('v').trim_start_matches('V');
    clean
        .split(|c: char| c == '.' || c == '-' || c == '+')
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    let l_parts = parse_semver(latest);
    let c_parts = parse_semver(current);
    let max_len = l_parts.len().max(c_parts.len());
    for i in 0..max_len {
        let l = l_parts.get(i).copied().unwrap_or(0);
        let c = c_parts.get(i).copied().unwrap_or(0);
        if l > c {
            return true;
        } else if l < c {
            return false;
        }
    }
    false
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();

    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))?;

    // Strategy 1: Attempt standard GitHub API call
    let api_res = client
        .get("https://api.github.com/repos/asepindrak/raydrop/releases/latest")
        .send()
        .await;

    let mut parsed_release: Option<(String, String, String, String, String, Option<String>, Option<String>, Option<u64>)> = None;

    if let Ok(res) = api_res {
        if res.status().is_success() {
            if let Ok(release_val) = res.json::<serde_json::Value>().await {
                let tag_name = release_val["tag_name"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let release_title = release_val["name"]
                    .as_str()
                    .unwrap_or(&tag_name)
                    .to_string();
                let release_notes = release_val["body"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let release_date = release_val["published_at"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let html_url = release_val["html_url"]
                    .as_str()
                    .unwrap_or("https://github.com/asepindrak/raydrop/releases")
                    .to_string();

                let mut download_url = None;
                let mut asset_name = None;
                let mut asset_size = None;

                if let Some(assets) = release_val["assets"].as_array() {
                    #[cfg(target_os = "android")]
                    let target_asset = assets.iter().find(|a| {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        name.ends_with(".apk")
                    });

                    #[cfg(target_os = "windows")]
                    let target_asset = assets.iter().find(|a| {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        name.ends_with(".msi")
                    }).or_else(|| {
                        assets.iter().find(|a| {
                            let name = a["name"].as_str().unwrap_or("").to_lowercase();
                            name.ends_with(".exe")
                        })
                    });

                    #[cfg(target_os = "macos")]
                    let target_asset = assets.iter().find(|a| {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        name.ends_with(".dmg")
                    });

                    #[cfg(target_os = "linux")]
                    let target_asset = assets.iter().find(|a| {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        name.ends_with(".appimage")
                    }).or_else(|| {
                        assets.iter().find(|a| {
                            let name = a["name"].as_str().unwrap_or("").to_lowercase();
                            name.ends_with(".deb")
                        })
                    });

                    #[cfg(not(any(target_os = "android", target_os = "windows", target_os = "macos", target_os = "linux")))]
                    let target_asset = assets.iter().find(|a| {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        name.ends_with(".msi") || name.ends_with(".apk") || name.ends_with(".dmg") || name.ends_with(".appimage")
                    });

                    if let Some(a) = target_asset {
                        download_url = a["browser_download_url"].as_str().map(String::from);
                        asset_name = a["name"].as_str().map(String::from);
                        asset_size = a["size"].as_u64();
                    }
                }

                parsed_release = Some((tag_name, release_title, release_notes, release_date, html_url, download_url, asset_name, asset_size));
            }
        }
    }

    // Strategy 2: If API was rate-limited (HTTP 403) or unreachable, fallback to direct GitHub web redirect
    if parsed_release.is_none() {
        let web_res = client
            .get("https://github.com/asepindrak/raydrop/releases/latest")
            .send()
            .await
            .map_err(|e| format!("Unable to reach GitHub update server: {e}"))?;

        let final_url = web_res.url().to_string();
        // Expected redirect format: https://github.com/asepindrak/raydrop/releases/tag/vX.X.X
        let tag_name = final_url
            .split("/tag/")
            .nth(1)
            .map(|s| s.trim_matches('/').to_string())
            .unwrap_or_default();

        if tag_name.is_empty() {
            return Err("Unable to determine latest release tag from GitHub".to_string());
        }

        let clean_latest = tag_name.trim_start_matches('v').trim_start_matches('V').to_string();
        let release_title = format!("Raydrop {tag_name}");
        let html_url = format!("https://github.com/asepindrak/raydrop/releases/tag/{tag_name}");
        let release_notes = "Latest Raydrop Release. Visit GitHub Releases for full changelog.".to_string();
        let release_date = "".to_string();

        let mut download_url = None;
        let mut asset_name = None;
        let mut asset_size = None;

        #[cfg(target_os = "windows")]
        let candidate_filename = format!("Raydrop_{clean_latest}_x64_en-US.msi");
        #[cfg(target_os = "android")]
        let candidate_filename = "Raydrop-arm64-v8a.apk".to_string();
        #[cfg(target_os = "macos")]
        let candidate_filename = format!("Raydrop_{clean_latest}_universal.dmg");
        #[cfg(target_os = "linux")]
        let candidate_filename = format!("Raydrop_{clean_latest}_amd64.AppImage");
        #[cfg(not(any(target_os = "android", target_os = "windows", target_os = "macos", target_os = "linux")))]
        let candidate_filename = format!("Raydrop_{clean_latest}_x64_en-US.msi");

        let candidate_url = format!(
            "https://github.com/asepindrak/raydrop/releases/download/{tag_name}/{candidate_filename}"
        );

        // Check if candidate asset is available on GitHub release assets CDN
        if let Ok(head_res) = client.head(&candidate_url).send().await {
            if head_res.status().is_success() || head_res.status().is_redirection() {
                asset_size = head_res.content_length();
                download_url = Some(candidate_url);
                asset_name = Some(candidate_filename);
            }
        }

        parsed_release = Some((tag_name, release_title, release_notes, release_date, html_url, download_url, asset_name, asset_size));
    }

    let (tag_name, release_title, release_notes, release_date, html_url, download_url, asset_name, asset_size) =
        parsed_release.ok_or_else(|| "Failed to resolve release details".to_string())?;

    let clean_latest = tag_name.trim_start_matches('v').trim_start_matches('V').to_string();
    let is_newer = is_newer_version(&clean_latest, &current_version);

    let has_update = is_newer && download_url.is_some();
    let is_building = is_newer && download_url.is_none();

    Ok(UpdateCheckResult {
        has_update,
        current_version,
        latest_version: tag_name,
        release_title,
        release_notes,
        release_date,
        html_url,
        download_url,
        asset_name,
        asset_size,
        is_building,
    })
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    download_url: String,
    asset_name: String,
) -> Result<String, String> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    let client = reqwest::Client::builder()
        .user_agent("Raydrop-Desktop-App")
        .build()
        .map_err(|e| format!("Failed to create download client: {e}"))?;

    let res = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("Failed to initiate download: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("Download failed with HTTP {}", res.status()));
    }

    let total_bytes = res.content_length().unwrap_or(0);

    #[cfg(target_os = "android")]
    let (temp_file_path, mut file) = {
        let dl_path = std::path::PathBuf::from("/storage/emulated/0/Download").join(&asset_name);
        match tokio::fs::File::create(&dl_path).await {
            Ok(f) => (dl_path, f),
            Err(_) => {
                let fallback_path = crate::db::storage::resolve_app_data_dir()?.join(&asset_name);
                let f = tokio::fs::File::create(&fallback_path)
                    .await
                    .map_err(|e| format!("Failed to create temporary file: {e}"))?;
                (fallback_path, f)
            }
        }
    };

    #[cfg(not(target_os = "android"))]
    let (temp_file_path, mut file) = {
        let p = std::env::temp_dir().join(&asset_name);
        let f = tokio::fs::File::create(&p)
            .await
            .map_err(|e| format!("Failed to create temporary file: {e}"))?;
        (p, f)
    };

    let mut stream = res.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    let mut last_bytes: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Error downloading chunk: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed to write chunk to disk: {e}"))?;
        downloaded += chunk.len() as u64;

        if last_emit.elapsed() >= std::time::Duration::from_millis(150) || downloaded == total_bytes {
            let elapsed_sec = last_emit.elapsed().as_secs_f64();
            let speed = if elapsed_sec > 0.0 {
                ((downloaded.saturating_sub(last_bytes)) as f64 / elapsed_sec) as u64
            } else {
                0
            };
            last_bytes = downloaded;
            last_emit = std::time::Instant::now();

            let percent = if total_bytes > 0 {
                (downloaded as f64 / total_bytes as f64) * 100.0
            } else {
                0.0
            };

            let _ = app.emit(
                "app_update_progress",
                UpdateProgressPayload {
                    downloaded,
                    total: total_bytes,
                    percent,
                    speed_bytes_sec: speed,
                },
            );
        }
    }

    file.flush()
        .await
        .map_err(|e| format!("Failed to flush downloaded file: {e}"))?;
    drop(file);

    #[cfg(target_os = "windows")]
    {
        let is_msi = asset_name.to_lowercase().ends_with(".msi");
        let path_str = temp_file_path.to_string_lossy().to_string();

        if is_msi {
            // Ensure all child DB admin processes, SSH sessions, & signaling are closed before upgrading
            if let Some(state) = app.try_state::<Arc<AppState>>() {
                *state.signaling_tx.lock().unwrap() = None;
                if let Ok(mut admins) = state.db_manager.admins.lock() {
                    for (_, mut proc) in admins.drain() {
                        let _ = proc.child.kill();
                    }
                }
                if let Ok(mut sessions) = state.ssh_manager.sessions.lock() {
                    for (_, tx) in sessions.drain() {
                        let _ = tx.send(crate::ssh_manager::SshCmd::Close);
                    }
                }
            }

            // Check if RaydropService (Unattended Boot Service) is installed/running.
            // If active, it runs as SYSTEM and respawns `raydrop.exe --system-agent` every 1.5s,
            // locking `raydrop.exe` during MSI upgrade and causing reboot/respawn loops.
            let service_exists = {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                std::process::Command::new("sc")
                    .args(["query", "RaydropService"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false)
            };

            if service_exists {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let escaped_msi = path_str.replace('\'', "''");
                let script = format!(
                    "$ErrorActionPreference = 'SilentlyContinue'\r\n\
                     Stop-Service -Name 'RaydropService' -Force\r\n\
                     taskkill /F /IM raydrop.exe | Out-Null\r\n\
                     Start-Sleep -Milliseconds 700\r\n\
                     $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i', '\"{msi}\"' -Wait -PassThru\r\n\
                     if ($p -and $p.ExitCode -eq 0 -and (Get-Service -Name 'RaydropService')) {{ Start-Service -Name 'RaydropService' }}\r\n",
                    msi = escaped_msi
                );
                let ps_path = std::env::temp_dir().join("raydrop_upgrade_with_service.ps1");
                let _ = std::fs::write(&ps_path, script);
                let ps_escaped = ps_path.to_string_lossy().replace('\'', "''");
                let launch = format!(
                    "Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','{}' -Verb RunAs",
                    ps_escaped
                );
                std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", &launch])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| format!("Failed to launch elevated MSI upgrader: {e}"))?;
            } else {
                // Terminate any other lingering Raydrop instances (except ourselves) so MSI upgrade never leaves double instances.
                // If an elevated instance could not be killed unelevated, fall back to RunAs wrapper.
                let still_has_other = {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    let my_pid = std::process::id();
                    let filter = format!("PID ne {}", my_pid);
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/FI", &filter, "/IM", "raydrop.exe"])
                        .creation_flags(CREATE_NO_WINDOW)
                        .output();
                    std::process::Command::new("tasklist")
                        .args(["/FI", "IMAGENAME eq raydrop.exe", "/FI", &filter, "/NH"])
                        .creation_flags(CREATE_NO_WINDOW)
                        .output()
                        .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("raydrop.exe"))
                        .unwrap_or(false)
                };

                if still_has_other {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    let escaped_msi = path_str.replace('\'', "''");
                    let script = format!(
                        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
                         taskkill /F /IM raydrop.exe | Out-Null\r\n\
                         Start-Sleep -Milliseconds 600\r\n\
                         Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i', '\"{msi}\"' -Wait\r\n",
                        msi = escaped_msi
                    );
                    let ps_path = std::env::temp_dir().join("raydrop_upgrade_elevated.ps1");
                    let _ = std::fs::write(&ps_path, script);
                    let ps_escaped = ps_path.to_string_lossy().replace('\'', "''");
                    let launch = format!(
                        "Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','{}' -Verb RunAs",
                        ps_escaped
                    );
                    std::process::Command::new("powershell.exe")
                        .args(["-NoProfile", "-NonInteractive", "-Command", &launch])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn()
                        .map_err(|e| format!("Failed to launch elevated MSI installer: {e}"))?;
                } else {
                    std::process::Command::new("msiexec.exe")
                        .arg("/i")
                        .arg(&path_str)
                        .spawn()
                        .map_err(|e| format!("Failed to launch MSI installer: {e}"))?;
                }
            }

            let app_exit = app.clone();
            tokio::spawn(async move {
                tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
                let _ = app_exit;
                std::process::exit(0);
            });

            return Ok("Installer launched. Closing Raydrop for upgrade...".to_string());
        } else {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", path_str))
                .spawn()
                .ok();
            return Ok(format!("Updated executable saved to {}", path_str));
        }
    }

    #[cfg(target_os = "android")]
    {
        use tauri::Emitter;
        let path_str = temp_file_path.to_string_lossy().to_string();
        let _ = app.emit("open_file_requested", &path_str);
        return Ok(format!("File APK pembaruan tersimpan di Download: {asset_name}. Silakan buka pengelola file untuk menginstal."));
    }

    #[cfg(target_os = "macos")]
    {
        let path_str = temp_file_path.to_string_lossy().to_string();
        std::process::Command::new("open")
            .arg(&path_str)
            .spawn()
            .map_err(|e| format!("Failed to open DMG installer: {e}"))?;
        return Ok(format!(
            "DMG installer opened from {}. Drag Raydrop to Applications and relaunch.",
            path_str
        ));
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let path_str = temp_file_path.to_string_lossy().to_string();
        if path_str.to_lowercase().ends_with(".appimage") {
            let _ = std::fs::set_permissions(&temp_file_path, std::fs::Permissions::from_mode(0o755));

            // If running from an existing AppImage, replace it in-place when writable
            let launch_path = if let Ok(current_appimage) = std::env::var("APPIMAGE") {
                let current_pb = std::path::PathBuf::from(&current_appimage);
                if std::fs::copy(&temp_file_path, &current_pb).is_ok() {
                    let _ = std::fs::set_permissions(&current_pb, std::fs::Permissions::from_mode(0o755));
                    current_appimage
                } else {
                    path_str.clone()
                }
            } else {
                path_str.clone()
            };

            // Delay launch slightly so current single-instance exits before the new AppImage starts
            std::process::Command::new("sh")
                .arg("-c")
                .arg("sleep 1.2 && nohup \"$1\" >/dev/null 2>&1 &")
                .arg("sh")
                .arg(&launch_path)
                .spawn()
                .map_err(|e| format!("Failed to launch updated AppImage: {e}"))?;

            let app_exit = app.clone();
            tokio::spawn(async move {
                tokio::time::sleep(tokio::time::Duration::from_millis(600)).await;
                app_exit.exit(0);
            });

            return Ok(format!("Relaunching updated AppImage from {}...", launch_path));
        }

        std::process::Command::new("xdg-open")
            .arg(&path_str)
            .spawn()
            .map_err(|e| format!("Failed to open package: {e}"))?;
        return Ok(format!("Package saved to {}. Follow the installer prompt to complete the update.", path_str));
    }

    #[cfg(not(any(target_os = "windows", target_os = "android", target_os = "macos", target_os = "linux")))]
    {
        return Ok(format!("Downloaded update to {}", temp_file_path.to_string_lossy()));
    }
}

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

pub fn generate_image_thumbnail(file_path: &str, max_width: u32, max_height: u32) -> Result<String, String> {
    let path = std::path::Path::new(file_path);
    if !path.exists() {
        return Err("File not found".to_string());
    }

    let img = image::open(path).map_err(|e| format!("Failed to open image: {e}"))?;
    let thumb = img.thumbnail(max_width, max_height);

    let mut buf = std::io::Cursor::new(Vec::new());
    thumb
        .write_to(&mut buf, image::ImageFormat::Jpeg)
        .map_err(|e| format!("Failed to encode JPEG: {e}"))?;

    let encoded = BASE64_STANDARD.encode(buf.into_inner());
    Ok(format!("data:image/jpeg;base64,{encoded}"))
}

#[tauri::command]
pub async fn get_file_thumbnail(path: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || generate_image_thumbnail(&path, 320, 240))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

pub fn get_avatars_dir() -> std::path::PathBuf {
    if let Some(proj_dirs) = directories::ProjectDirs::from("com", "raydrop", "Raydrop") {
        let dir = proj_dirs.data_dir().join("avatars");
        let _ = std::fs::create_dir_all(&dir);
        dir
    } else {
        let dir = std::path::PathBuf::from("avatars");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
}

pub fn get_my_avatar_internal() -> Option<String> {
    let file = get_avatars_dir().join("my_avatar.png");
    if file.exists() {
        if let Ok(bytes) = std::fs::read(&file) {
            let b64 = BASE64_STANDARD.encode(&bytes);
            return Some(format!("data:image/png;base64,{b64}"));
        }
    }
    None
}

pub fn save_peer_avatar_internal(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_device_id: &str,
    base64_data: &str,
    avatar_hash: Option<&str>,
) -> Result<(), String> {
    let clean_data = if let Some(idx) = base64_data.find(',') {
        &base64_data[idx + 1..]
    } else {
        base64_data
    };

    let bytes = BASE64_STANDARD
        .decode(clean_data.trim())
        .map_err(|e| format!("Base64 decode error: {e}"))?;

    let safe_id: String = peer_device_id
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect();

    let target_path = get_avatars_dir().join(format!("{safe_id}.png"));
    std::fs::write(&target_path, &bytes).map_err(|e| format!("Failed to save avatar: {e}"))?;

    if let Some(h) = avatar_hash {
        let _ = state.db.set_contact_avatar_hash(peer_device_id, h);
    }

    let full_data_url = if base64_data.starts_with("data:image/") {
        base64_data.to_string()
    } else {
        format!("data:image/png;base64,{clean_data}")
    };

    let _ = app.emit(
        "peer_avatar_updated",
        serde_json::json!({
            "device_id": peer_device_id,
            "hash": avatar_hash,
            "avatar_data": full_data_url
        }),
    );

    Ok(())
}

pub fn auto_add_contact_from_chat(
    state: &Arc<AppState>,
    app: &AppHandle,
    peer_device_id: &str,
    peer_alias: Option<&str>,
) {
    let now = now_unix_secs();
    let existing = state.db.get_contact(peer_device_id).ok().flatten();
    let default_alias = format!(
        "Raydrop-{}",
        if peer_device_id.len() >= 6 {
            &peer_device_id[..6]
        } else {
            peer_device_id
        }
    );
    let alias = peer_alias
        .filter(|a| !a.trim().is_empty())
        .map(|a| a.to_string())
        .or_else(|| existing.as_ref().map(|c| c.alias_name.clone()))
        .unwrap_or(default_alias);

    let contact = Contact {
        device_id: peer_device_id.to_string(),
        alias_name: alias,
        custom_name: existing.as_ref().and_then(|c| c.custom_name.clone()),
        user_email: existing.as_ref().and_then(|c| c.user_email.clone()),
        user_name: existing.as_ref().and_then(|c| c.user_name.clone()),
        os_type: existing.as_ref().and_then(|c| c.os_type.clone()),
        is_own_device: existing.as_ref().map(|c| c.is_own_device).unwrap_or(false),
        ed25519_pubkey: existing.as_ref().and_then(|c| c.ed25519_pubkey.clone()),
        network_type: existing
            .as_ref()
            .map(|c| c.network_type.clone())
            .unwrap_or_else(|| "wan".to_string()),
        last_known_ip: existing.as_ref().and_then(|c| c.last_known_ip.clone()),
        last_known_port: existing.as_ref().and_then(|c| c.last_known_port),
        trust_level: existing
            .as_ref()
            .map(|c| c.trust_level.clone())
            .unwrap_or_else(|| "ask".to_string()),
        is_online: true,
        last_seen_at: now,
        created_at: existing.as_ref().map(|c| c.created_at).unwrap_or(now),
        avatar_hash: existing.as_ref().and_then(|c| c.avatar_hash.clone()),
        rank_exp: existing.as_ref().map(|c| c.rank_exp).unwrap_or(0),
        mac_address: existing.as_ref().and_then(|c| c.mac_address.clone()),
        mesh_status: existing.as_ref().map(|c| c.mesh_status.clone()).unwrap_or_else(|| "none".to_string()),
        app_version: existing.as_ref().and_then(|c| c.app_version.clone()),
    };
    let _ = state.db.upsert_contact(&contact);
    let _ = app.emit("contacts_updated", ());
    let _ = app.emit("peer_discovered", &contact);
}

#[tauri::command]
pub fn set_my_avatar(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    image_data: String,
) -> Result<String, String> {
    let bytes = if image_data.starts_with("data:image/") || image_data.contains(";base64,") {
        let clean = if let Some(pos) = image_data.find(',') {
            &image_data[pos + 1..]
        } else {
            &image_data
        };
        BASE64_STANDARD
            .decode(clean.trim())
            .map_err(|e| format!("Base64 decode error: {e}"))?
    } else {
        let p = std::path::Path::new(&image_data);
        if !p.exists() {
            return Err("Image file does not exist".to_string());
        }
        std::fs::read(p).map_err(|e| format!("Failed to read image file: {e}"))?
    };

    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Failed to decode image format: {e}"))?;

    // Square crop / resize to 192x192
    let resized = img.resize_to_fill(192, 192, image::imageops::FilterType::Lanczos3);

    let mut buf = std::io::Cursor::new(Vec::new());
    resized
        .write_to(&mut buf, image::ImageFormat::Png)
        .map_err(|e| format!("Failed to encode avatar PNG: {e}"))?;

    let png_bytes = buf.into_inner();
    let hash = blake3::hash(&png_bytes).to_hex().to_string();

    let my_avatar_file = get_avatars_dir().join("my_avatar.png");
    std::fs::write(&my_avatar_file, &png_bytes)
        .map_err(|e| format!("Failed to save avatar file: {e}"))?;

    state.db.set_setting("avatar_hash", &hash)?;

    let b64 = format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(&png_bytes)
    );

    let _ = app.emit(
        "my_avatar_updated",
        serde_json::json!({
            "hash": &hash,
            "avatar_data": &b64
        }),
    );

    // Broadcast new avatar to all contacts & connected peers
    broadcast_avatar_update(&state, &b64, &hash);

    Ok(b64)
}

pub fn send_avatar_update_to_peer(
    state: &Arc<AppState>,
    target_device_id: &str,
    avatar_data: &str,
    avatar_hash: &str,
) {
    let payload = serde_json::json!({
        "type": "AVATAR_UPDATE",
        "avatar_hash": avatar_hash,
        "avatar_data": avatar_data
    });
    let payload_str = payload.to_string();
    let hex_payload = hex::encode(payload_str.as_bytes());

    // 1. Send via active WAN signaling relay
    if let Some(sig_tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let packet = serde_json::json!({
            "type": "RELAY_CONTROL",
            "session_id": "avatar:sync",
            "from_device_id": state.identity.device_id,
            "target_device_id": target_device_id,
            "payload_json": hex_payload
        })
        .to_string();
        let _ = sig_tx.send(packet);
    }

    // 2. Also send directly via LAN TCP if contact has known local IP/port
    if let Ok(Some(contact)) = state.db.get_contact(target_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let my_dev_id = state.identity.device_id.clone();
            let av_hash = avatar_hash.to_string();
            let av_data = avatar_data.to_string();
            tauri::async_runtime::spawn(async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(2000),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = serde_json::json!({
                        "type": "AVATAR_UPDATE",
                        "from_device_id": my_dev_id,
                        "avatar_hash": av_hash,
                        "avatar_data": av_data
                    });
                    if let Ok(data) = serde_json::to_vec(&packet_val) {
                        let len_prefix = (data.len() as u32).to_be_bytes();
                        use tokio::io::AsyncWriteExt;
                        let _ = stream.write_all(&len_prefix).await;
                        let _ = stream.write_all(&data).await;
                    }
                }
            });
        }
    }
}

pub fn broadcast_avatar_update(
    state: &Arc<AppState>,
    avatar_data: &str,
    avatar_hash: &str,
) {
    if let Ok(contacts) = state.db.list_contacts() {
        for c in contacts {
            if c.device_id != state.identity.device_id {
                send_avatar_update_to_peer(state, &c.device_id, avatar_data, avatar_hash);
            }
        }
    }
}

pub fn request_peer_avatar_internal(
    state: &Arc<AppState>,
    peer_device_id: &str,
) {
    // 1. Send via active WAN signaling relay
    if let Some(sig_tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let payload = serde_json::json!({
            "type": "AVATAR_REQUEST"
        });
        let payload_str = payload.to_string();
        let hex_payload = hex::encode(payload_str.as_bytes());
        let packet = serde_json::json!({
            "type": "RELAY_CONTROL",
            "session_id": "avatar:sync",
            "from_device_id": state.identity.device_id,
            "target_device_id": peer_device_id,
            "payload_json": hex_payload
        })
        .to_string();
        let _ = sig_tx.send(packet);
    }

    // 2. Also send via LAN TCP
    if let Ok(Some(contact)) = state.db.get_contact(peer_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let my_dev_id = state.identity.device_id.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(2000),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = serde_json::json!({
                        "type": "AVATAR_REQUEST",
                        "from_device_id": my_dev_id
                    });
                    if let Ok(data) = serde_json::to_vec(&packet_val) {
                        let len_prefix = (data.len() as u32).to_be_bytes();
                        use tokio::io::AsyncWriteExt;
                        let _ = stream.write_all(&len_prefix).await;
                        let _ = stream.write_all(&data).await;
                    }
                }
            });
        }
    }
}

#[tauri::command]
pub async fn request_peer_avatar(
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
) -> Result<(), String> {
    request_peer_avatar_internal(&state, &peer_device_id);
    Ok(())
}

#[tauri::command]
pub fn get_my_avatar() -> Result<Option<String>, String> {
    Ok(get_my_avatar_internal())
}

#[tauri::command]
pub fn get_peer_avatar(peer_device_id: String) -> Result<Option<String>, String> {
    let safe_id: String = peer_device_id
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect();

    let file = get_avatars_dir().join(format!("{safe_id}.png"));
    if file.exists() {
        if let Ok(bytes) = std::fs::read(&file) {
            let b64 = BASE64_STANDARD.encode(&bytes);
            return Ok(Some(format!("data:image/png;base64,{b64}")));
        }
    }
    Ok(None)
}

#[tauri::command]
pub fn set_contact_custom_name(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
    custom_name: String,
) -> Result<Contact, String> {
    let trimmed = custom_name.trim();
    state.db.set_contact_custom_name(&device_id, trimmed)?;
    let _ = app.emit("contacts_updated", ());
    state
        .db
        .get_contact(&device_id)?
        .ok_or_else(|| "Contact not found".to_string())
}

#[tauri::command]
pub fn send_chat_message(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
    content: String,
    msg_type: Option<String>,
    transfer_session_id: Option<String>,
    files_json: Option<String>,
) -> Result<ChatMessage, String> {
    send_chat_message_internal(
        &app,
        state.inner(),
        peer_device_id,
        content,
        msg_type,
        transfer_session_id,
        files_json,
    )
}

pub(crate) fn send_chat_message_internal(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_device_id: String,
    content: String,
    msg_type: Option<String>,
    transfer_session_id: Option<String>,
    files_json: Option<String>,
) -> Result<ChatMessage, String> {
    let now = now_unix_secs();
    let msg_id = uuid::Uuid::new_v4().to_string();
    let effective_type = msg_type.unwrap_or_else(|| "text".to_string());

    // Enrich files_json with real file size and fast lightweight thumbnails (max 300x220)
    let enriched_files_json = if let Some(ref raw_json) = files_json {
        if let Ok(mut items) = serde_json::from_str::<Vec<serde_json::Value>>(raw_json) {
            for item in &mut items {
                if let Some(obj) = item.as_object_mut() {
                    let path_str = obj
                        .get("path")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let name_str = obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_lowercase();

                    if let Some(ref p) = path_str {
                        // 1. Populate real file size if missing or 0
                        let current_size = obj.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                        if current_size == 0 {
                            if let Ok(meta) = std::fs::metadata(p) {
                                obj.insert("size".to_string(), json!(meta.len()));
                            }
                        }

                        // 2. Generate lightweight base64 thumbnail if it's an image
                        let is_img = name_str.ends_with(".png")
                            || name_str.ends_with(".jpg")
                            || name_str.ends_with(".jpeg")
                            || name_str.ends_with(".webp")
                            || name_str.ends_with(".bmp")
                            || name_str.ends_with(".gif");

                        if is_img && obj.get("thumbnail").is_none() {
                            if let Ok(thumb_data) = generate_image_thumbnail(p, 300, 220) {
                                obj.insert("thumbnail".to_string(), json!(thumb_data));
                            }
                        }
                    }
                }
            }
            serde_json::to_string(&items).ok()
        } else {
            files_json.clone()
        }
    } else {
        None
    };

    let my_id = state.identity.device_id.clone();
    let my_alias = state.settings.lock().unwrap().alias_name.clone();

    let chat_msg = ChatMessage {
        id: msg_id.clone(),
        peer_device_id: peer_device_id.clone(),
        direction: "outgoing".to_string(),
        content: content.clone(),
        msg_type: effective_type.clone(),
        transfer_session_id: transfer_session_id.clone(),
        files_json: enriched_files_json.clone(),
        is_read: true,
        created_at: now,
        sender_device_id: Some(my_id.clone()),
        sender_alias: Some(my_alias.clone()),
        delivery_status: Some("pending".to_string()),
    };

    state.db.insert_chat_message(&chat_msg)?;

    // If this is a reply to an incoming chat, automatically add the peer to contacts on both sides
    if let Ok(has_incoming) = state.db.has_incoming_chat(&peer_device_id) {
        if has_incoming {
            auto_add_contact_from_chat(&state, &app, &peer_device_id, None);
        }
    }

    let my_avatar_hash = state.db.get_setting("avatar_hash").ok().flatten();
    let my_avatar_b64 = if my_avatar_hash.is_some() {
        get_my_avatar_internal()
    } else {
        None
    };

    let payload_obj = json!({
        "id": msg_id,
        "content": content,
        "msg_type": effective_type,
        "transfer_session_id": transfer_session_id,
        "files_json": enriched_files_json,
        "from_alias": state.settings.lock().unwrap().alias_name,
        "from_avatar_hash": my_avatar_hash,
        "from_rank_exp": state.db.compute_my_rank_exp().unwrap_or(0),
        "from_avatar_data": my_avatar_b64,
        "created_at": now
    })
    .to_string();

    dispatch_chat_packet_to_peer(state, &peer_device_id, &msg_id, &payload_obj);

    let _ = app.emit("chat_message_sent", &chat_msg);
    Ok(chat_msg)
}

pub(crate) fn dispatch_chat_packet_to_peer(
    state: &Arc<AppState>,
    peer_device_id: &str,
    msg_id: &str,
    payload_obj: &str,
) {
    let hex_payload = hex::encode(payload_obj.as_bytes());

    // 1. Send via active WAN signaling relay (queued server-side if peer is offline)
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let packet = json!({
            "type": "RELAY_CONTROL",
            "session_id": format!("chat:{msg_id}"),
            "from_device_id": state.identity.device_id,
            "target_device_id": peer_device_id,
            "payload_json": hex_payload
        })
        .to_string();
        let _ = tx.send(packet);
    }

    // 2. Also attempt direct LAN / Tailscale TCP delivery if contact has known local IP & port
    if let Ok(Some(contact)) = state.db.get_contact(peer_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let hex_p = hex_payload;
            let my_dev_id = state.identity.device_id.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(1500),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = json!({
                        "type": "CHAT",
                        "from_device_id": my_dev_id,
                        "payload_json": hex_p
                    });
                    if let Ok(data) = serde_json::to_vec(&packet_val) {
                        let len_prefix = (data.len() as u32).to_be_bytes();
                        use tokio::io::AsyncWriteExt;
                        let _ = stream.write_all(&len_prefix).await;
                        let _ = stream.write_all(&data).await;
                        let _ = stream.flush().await;
                    }
                }
            });
        }
    }
}

pub(crate) fn flush_pending_for_peer(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_device_id: &str,
) {
    // 1. Flush any pending outgoing chats
    if let Ok(pending_chats) = state.db.list_pending_outgoing_chats_for_peer(peer_device_id) {
        if !pending_chats.is_empty() {
            let my_alias = state.settings.lock().unwrap().alias_name.clone();
            let my_avatar_hash = state.db.get_setting("avatar_hash").ok().flatten();
            let my_rank = state.db.compute_my_rank_exp().unwrap_or(0);
            for msg in pending_chats {
                let payload_obj = json!({
                    "id": msg.id,
                    "content": msg.content,
                    "msg_type": msg.msg_type,
                    "transfer_session_id": msg.transfer_session_id,
                    "files_json": msg.files_json,
                    "from_alias": my_alias,
                    "from_avatar_hash": my_avatar_hash,
                    "from_rank_exp": my_rank,
                    "created_at": msg.created_at
                })
                .to_string();
                dispatch_chat_packet_to_peer(state, peer_device_id, &msg.id, &payload_obj);
            }
        }
    }

    // 2. Auto-resume any queued outgoing file transfers waiting for this peer
    if let Ok(queued_sids) = state.db.list_queued_outgoing_transfers_for_peer(peer_device_id) {
        for sid in queued_sids {
            let app_c = app.clone();
            let state_c = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::network::transport::resume_peer_transfer(app_c, state_c, sid).await;
            });
        }
    }
}

pub(crate) fn flush_all_pending_outbox(state: &Arc<AppState>) {
    if let Ok(pending_chats) = state.db.list_all_pending_outgoing_chats() {
        if !pending_chats.is_empty() {
            let my_id = state.identity.device_id.clone();
            let my_alias = state.settings.lock().unwrap().alias_name.clone();
            let my_avatar_hash = state.db.get_setting("avatar_hash").ok().flatten();
            let my_rank = state.db.compute_my_rank_exp().unwrap_or(0);
            for msg in pending_chats {
                if msg.peer_device_id.starts_with("group_") {
                    if let Ok(Some(group)) = state.db.get_chat_group(&msg.peer_device_id) {
                        let payload_obj = json!({
                            "id": msg.id,
                            "group_id": group.id,
                            "group_name": group.name,
                            "from_device_id": my_id,
                            "from_alias": my_alias,
                            "from_avatar_hash": my_avatar_hash,
                            "from_rank_exp": my_rank,
                            "content": msg.content,
                            "msg_type": msg.msg_type,
                            "files_json": msg.files_json,
                            "created_at": msg.created_at
                        })
                        .to_string();
                        for m in &group.members {
                            if m.device_id != my_id {
                                dispatch_chat_packet_to_peer(state, &m.device_id, &msg.id, &payload_obj);
                            }
                        }
                    }
                } else {
                    let payload_obj = json!({
                        "id": msg.id,
                        "content": msg.content,
                        "msg_type": msg.msg_type,
                        "transfer_session_id": msg.transfer_session_id,
                        "files_json": msg.files_json,
                        "from_alias": my_alias,
                        "from_avatar_hash": my_avatar_hash,
                        "from_rank_exp": my_rank,
                        "created_at": msg.created_at
                    })
                    .to_string();
                    dispatch_chat_packet_to_peer(state, &msg.peer_device_id, &msg.id, &payload_obj);
                }
            }
        }
    }
    probe_queued_transfer_peers_presence(state);
}

pub(crate) fn probe_queued_transfer_peers_presence(state: &Arc<AppState>) {
    let mut target_peers = std::collections::HashSet::new();

    if let Ok(queued) = state.db.list_all_queued_outgoing_transfers() {
        for (_, peer_id) in queued {
            target_peers.insert(peer_id);
        }
    }

    if let Ok(pending_chats) = state.db.list_all_pending_outgoing_chats() {
        let my_id = &state.identity.device_id;
        for msg in pending_chats {
            if msg.peer_device_id.starts_with("group_") {
                if let Ok(Some(group)) = state.db.get_chat_group(&msg.peer_device_id) {
                    for m in group.members {
                        if &m.device_id != my_id {
                            target_peers.insert(m.device_id);
                        }
                    }
                }
            } else {
                target_peers.insert(msg.peer_device_id);
            }
        }
    }

    if target_peers.is_empty() {
        return;
    }

    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        for peer_id in target_peers {
            let lookup = serde_json::json!({
                "type": "PEER_LOOKUP",
                "target_device_id": peer_id
            })
            .to_string();
            let _ = tx.send(lookup);
        }
    }
}

#[tauri::command]
pub fn get_chat_messages(
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<ChatMessage>, String> {
    state
        .db
        .list_chat_messages(&peer_device_id, limit.unwrap_or(200), offset.unwrap_or(0))
}

#[tauri::command]
pub fn mark_chat_messages_read(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
) -> Result<(), String> {
    let unread = state
        .db
        .list_unread_incoming_msg_ids(&peer_device_id)
        .unwrap_or_default();
    state.db.mark_chat_read(&peer_device_id)?;
    if let Ok(counts) = state.db.get_unread_chat_counts() {
        let total: u32 = counts.values().sum();
        crate::tray_badge::update_tray_unread_badge(&app, total);
    }
    if !unread.is_empty() {
        let mut by_sender: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for (mid, sender_id) in unread {
            by_sender.entry(sender_id).or_default().push(mid);
        }
        let my_id = state.identity.device_id.clone();
        if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
            for (sender_id, msg_ids) in by_sender {
                if sender_id == my_id {
                    continue;
                }
                let room_id = if peer_device_id.starts_with("group_") {
                    peer_device_id.clone()
                } else {
                    my_id.clone()
                };
                let payload = json!({
                    "peer_id": room_id,
                    "msg_ids": msg_ids,
                })
                .to_string();
                let packet = json!({
                    "type": "RELAY_CONTROL",
                    "session_id": format!("chat_read:{}", peer_device_id),
                    "from_device_id": my_id,
                    "target_device_id": sender_id,
                    "payload_json": hex::encode(payload.as_bytes()),
                })
                .to_string();
                let _ = tx.send(packet);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn update_tray_badge(app: AppHandle, count: u32) -> Result<(), String> {
    crate::tray_badge::update_tray_unread_badge(&app, count);
    Ok(())
}

#[tauri::command]
pub fn clear_chat_messages(
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
) -> Result<(), String> {
    state.db.clear_chat_messages(&peer_device_id)
}

#[tauri::command]
pub fn get_chat_thread_peers(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<(String, Option<String>, i64)>, String> {
    state.db.list_chat_thread_peers()
}

#[tauri::command]
pub fn get_unread_chat_counts(
    state: State<'_, Arc<AppState>>,
) -> Result<std::collections::HashMap<String, u32>, String> {
    state.db.get_unread_chat_counts()
}

pub fn send_raw_packet_to_device(
    state: &Arc<AppState>,
    target_device_id: &str,
    session_id: &str,
    payload_json: &str,
) {
    let hex_payload = hex::encode(payload_json.as_bytes());

    // 1. Send via WAN signaling relay
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let packet = json!({
            "type": "RELAY_CONTROL",
            "session_id": session_id,
            "from_device_id": state.identity.device_id,
            "target_device_id": target_device_id,
            "payload_json": hex_payload
        })
        .to_string();
        let _ = tx.send(packet);
    }

    // 2. Also send via direct LAN TCP if IP/port are known
    if let Ok(Some(contact)) = state.db.get_contact(target_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let hex_p = hex_payload.clone();
            let my_dev_id = state.identity.device_id.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(1500),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = json!({
                        "type": "CHAT",
                        "from_device_id": my_dev_id,
                        "payload_json": hex_p
                    });
                    if let Ok(data) = serde_json::to_vec(&packet_val) {
                        let len_prefix = (data.len() as u32).to_be_bytes();
                        use tokio::io::AsyncWriteExt;
                        let _ = stream.write_all(&len_prefix).await;
                        let _ = stream.write_all(&data).await;
                        let _ = stream.flush().await;
                    }
                }
            });
        }
    }
}

#[tauri::command]
pub fn create_chat_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
    description: Option<String>,
    avatar: Option<String>,
    member_device_ids: Vec<String>,
) -> Result<ChatGroup, String> {
    let now = now_unix_secs();
    let group_id = format!("group_{}_{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
    let my_id = state.identity.device_id.clone();
    let my_alias = state.settings.lock().unwrap().alias_name.clone();
    let my_avatar = get_my_avatar_internal();

    let mut members = Vec::new();
    // 1. Add creator as Owner (Admin Utama)
    members.push(GroupMember {
        device_id: my_id.clone(),
        alias: if my_alias.trim().is_empty() { "You".to_string() } else { my_alias.clone() },
        avatar: my_avatar,
        role: "owner".to_string(),
        joined_at: now,
    });

    // 2. Add invited members
    for dev_id in &member_device_ids {
        if dev_id == &my_id {
            continue;
        }
        let alias = state
            .db
            .get_contact(dev_id)
            .ok()
            .flatten()
            .and_then(|c| c.custom_name.or(Some(c.alias_name)))
            .unwrap_or_else(|| format!("Member ({})", &dev_id[..6.min(dev_id.len())]));

        members.push(GroupMember {
            device_id: dev_id.clone(),
            alias,
            avatar: None,
            role: "member".to_string(),
            joined_at: now,
        });
    }

    let group = ChatGroup {
        id: group_id.clone(),
        name: name.trim().to_string(),
        description: description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
        avatar,
        owner_id: my_id.clone(),
        send_permission: "all".to_string(),
        allowed_senders: Vec::new(),
        members,
        created_at: now,
        updated_at: now,
    };

    state.db.upsert_chat_group(&group)?;

    // Broadcast GROUP_INVITE to all invited members
    let invite_payload = json!({
        "control_type": "GROUP_INVITE",
        "group": &group,
        "invited_by": my_id,
        "invited_by_alias": my_alias,
    })
    .to_string();

    let state_arc = state.inner().clone();
    for dev_id in &member_device_ids {
        if dev_id != &my_id {
            send_raw_packet_to_device(&state_arc, dev_id, &format!("grp_ctl:{group_id}"), &invite_payload);
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn get_chat_groups(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<ChatGroup>, String> {
    state.db.list_chat_groups()
}

#[tauri::command]
pub fn get_chat_group(
    state: State<'_, Arc<AppState>>,
    group_id: String,
) -> Result<Option<ChatGroup>, String> {
    state.db.get_chat_group(&group_id)
}

#[tauri::command]
pub fn update_chat_group_details(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    name: String,
    description: Option<String>,
    avatar: Option<String>,
) -> Result<ChatGroup, String> {
    let mut group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = &state.identity.device_id;
    let is_admin = group.owner_id == *my_id || group.members.iter().any(|m| m.device_id == *my_id && m.role == "admin");
    if !is_admin {
        return Err("Hanya admin yang dapat mengubah info grup".to_string());
    }

    group.name = name.trim().to_string();
    group.description = description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    if avatar.is_some() {
        group.avatar = avatar;
    }
    group.updated_at = now_unix_secs();

    state.db.upsert_chat_group(&group)?;

    let update_payload = json!({
        "control_type": "GROUP_UPDATE",
        "group": &group,
    })
    .to_string();

    let state_arc = state.inner().clone();
    for m in &group.members {
        if &m.device_id != my_id {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &update_payload);
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn invite_group_members(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    new_device_ids: Vec<String>,
) -> Result<ChatGroup, String> {
    let mut group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = &state.identity.device_id;
    let my_alias = state.settings.lock().unwrap().alias_name.clone();

    // Requirement: Hanya admin yang bisa invite user
    let is_admin = group.owner_id == *my_id || group.members.iter().any(|m| m.device_id == *my_id && m.role == "admin");
    if !is_admin {
        return Err("Hanya admin yang dapat mengundang anggota ke grup ini".to_string());
    }

    let now = now_unix_secs();
    let mut added_ids = Vec::new();

    for dev_id in new_device_ids {
        if !group.members.iter().any(|m| m.device_id == dev_id) {
            let alias = state
                .db
                .get_contact(&dev_id)
                .ok()
                .flatten()
                .and_then(|c| c.custom_name.or(Some(c.alias_name)))
                .unwrap_or_else(|| format!("Member ({})", &dev_id[..6.min(dev_id.len())]));

            group.members.push(GroupMember {
                device_id: dev_id.clone(),
                alias,
                avatar: None,
                role: "member".to_string(),
                joined_at: now,
            });
            added_ids.push(dev_id);
        }
    }

    group.updated_at = now;
    state.db.upsert_chat_group(&group)?;

    let invite_payload = json!({
        "control_type": "GROUP_INVITE",
        "group": &group,
        "invited_by": my_id,
        "invited_by_alias": my_alias,
    })
    .to_string();

    let update_payload = json!({
        "control_type": "GROUP_UPDATE",
        "group": &group,
    })
    .to_string();

    let state_arc = state.inner().clone();
    for m in &group.members {
        if &m.device_id != my_id {
            if added_ids.contains(&m.device_id) {
                send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &invite_payload);
            } else {
                send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &update_payload);
            }
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn remove_group_member(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    target_device_id: String,
) -> Result<ChatGroup, String> {
    let mut group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = &state.identity.device_id;
    let is_owner = group.owner_id == *my_id;
    let is_admin = is_owner || group.members.iter().any(|m| m.device_id == *my_id && m.role == "admin");

    if !is_admin {
        return Err("Hanya admin yang dapat mengeluarkan anggota".to_string());
    }

    if target_device_id == group.owner_id {
        return Err("Admin Utama tidak dapat dikeluarkan dari grup".to_string());
    }

    if !is_owner {
        let target_role = group.members.iter().find(|m| m.device_id == target_device_id).map(|m| &m.role);
        if target_role == Some(&"admin".to_string()) {
            return Err("Hanya Admin Utama yang dapat mengeluarkan sesama admin".to_string());
        }
    }

    group.members.retain(|m| m.device_id != target_device_id);
    group.allowed_senders.retain(|id| id != &target_device_id);
    group.updated_at = now_unix_secs();
    state.db.upsert_chat_group(&group)?;

    let removed_payload = json!({
        "control_type": "GROUP_MEMBER_REMOVED",
        "group_id": group_id,
        "target_device_id": target_device_id,
    })
    .to_string();

    let update_payload = json!({
        "control_type": "GROUP_UPDATE",
        "group": &group,
    })
    .to_string();

    let state_arc = state.inner().clone();
    send_raw_packet_to_device(&state_arc, &target_device_id, &format!("grp_ctl:{group_id}"), &removed_payload);

    for m in &group.members {
        if &m.device_id != my_id {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &update_payload);
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn set_member_role(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    target_device_id: String,
    new_role: String,
) -> Result<ChatGroup, String> {
    let mut group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = &state.identity.device_id;

    // Requirement: Admin utama bisa menentukan siapa aja yang mau dijadikan admin
    if group.owner_id != *my_id {
        return Err("Hanya Admin Utama yang dapat mengangkat atau menurunkan admin".to_string());
    }

    if target_device_id == group.owner_id {
        return Err("Peran Admin Utama tidak dapat diubah".to_string());
    }

    if new_role != "admin" && new_role != "member" {
        return Err("Peran tidak valid. Pilihan: 'admin' atau 'member'".to_string());
    }

    let mut found = false;
    for m in &mut group.members {
        if m.device_id == target_device_id {
            m.role = new_role.clone();
            found = true;
            break;
        }
    }

    if !found {
        return Err("Anggota tidak ditemukan dalam grup".to_string());
    }

    group.updated_at = now_unix_secs();
    state.db.upsert_chat_group(&group)?;

    let update_payload = json!({
        "control_type": "GROUP_UPDATE",
        "group": &group,
    })
    .to_string();

    let state_arc = state.inner().clone();
    for m in &group.members {
        if &m.device_id != my_id {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &update_payload);
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn set_group_send_permission(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    send_permission: String,
    allowed_senders: Option<Vec<String>>,
) -> Result<ChatGroup, String> {
    let mut group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = &state.identity.device_id;
    let is_admin = group.owner_id == *my_id || group.members.iter().any(|m| m.device_id == *my_id && m.role == "admin");
    if !is_admin {
        return Err("Hanya admin yang dapat mengatur izin kirim pesan grup".to_string());
    }

    // Requirement: kirim chat (hanya admin, all member atau custom)
    match send_permission.as_str() {
        "all" | "admins_only" | "custom" => {}
        _ => return Err("Izin kirim pesan tidak valid. Pilihan: 'all', 'admins_only', atau 'custom'".to_string()),
    }

    group.send_permission = send_permission;
    if let Some(list) = allowed_senders {
        group.allowed_senders = list;
    }
    group.updated_at = now_unix_secs();
    state.db.upsert_chat_group(&group)?;

    let update_payload = json!({
        "control_type": "GROUP_UPDATE",
        "group": &group,
    })
    .to_string();

    let state_arc = state.inner().clone();
    for m in &group.members {
        if &m.device_id != my_id {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &update_payload);
        }
    }

    let _ = app.emit("chat_group_updated", &group);
    Ok(group)
}

#[tauri::command]
pub fn leave_chat_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
) -> Result<(), String> {
    let mut group = match state.db.get_chat_group(&group_id)? {
        Some(g) => g,
        None => return Ok(()),
    };

    let my_id = state.identity.device_id.clone();
    let was_owner = group.owner_id == my_id;

    group.members.retain(|m| m.device_id != my_id);
    group.allowed_senders.retain(|id| id != &my_id);

    if group.members.is_empty() {
        state.db.delete_chat_group(&group_id)?;
    } else {
        if was_owner {
            if let Some(admin) = group.members.iter_mut().find(|m| m.role == "admin") {
                admin.role = "owner".to_string();
                group.owner_id = admin.device_id.clone();
            } else if let Some(first_member) = group.members.first_mut() {
                first_member.role = "owner".to_string();
                group.owner_id = first_member.device_id.clone();
            }
        }
        group.updated_at = now_unix_secs();
        state.db.upsert_chat_group(&group)?;

        let left_payload = json!({
            "control_type": "GROUP_MEMBER_LEFT",
            "group_id": &group_id,
            "member_id": &my_id,
            "group": &group,
        })
        .to_string();

        let state_arc = state.inner().clone();
        for m in &group.members {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("grp_ctl:{group_id}"), &left_payload);
        }
    }

    let _ = state.db.delete_chat_group(&group_id);
    let _ = app.emit("chat_group_removed", &group_id);
    Ok(())
}

#[tauri::command]
pub fn send_group_chat_message(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    content: String,
    msg_type: Option<String>,
    files_json: Option<String>,
) -> Result<ChatMessage, String> {
    let group = state
        .db
        .get_chat_group(&group_id)?
        .ok_or_else(|| format!("Group not found: {group_id}"))?;

    let my_id = state.identity.device_id.clone();
    let my_alias = state.settings.lock().unwrap().alias_name.clone();

    // Check membership
    let my_member = group.members.iter().find(|m| m.device_id == my_id);
    if my_member.is_none() {
        return Err("Anda bukan anggota grup ini".to_string());
    }
    let role = &my_member.unwrap().role;
    let is_admin = role == "owner" || role == "admin";

    // Permission enforcement: all, admins_only, custom
    if group.send_permission == "admins_only" && !is_admin {
        return Err("Pengiriman pesan dibatasi: Hanya admin yang dapat mengirim pesan di grup ini".to_string());
    }
    if group.send_permission == "custom" && !is_admin && !group.allowed_senders.contains(&my_id) {
        return Err("Pengiriman pesan dibatasi: Anda tidak memiliki izin mengirim pesan di grup ini".to_string());
    }

    let now = now_unix_secs();
    let msg_id = uuid::Uuid::new_v4().to_string();
    let effective_type = msg_type.unwrap_or_else(|| "text".to_string());

    let my_avatar_hash = state.db.get_setting("avatar_hash").ok().flatten();
    let my_avatar_b64 = if my_avatar_hash.is_some() {
        get_my_avatar_internal()
    } else {
        None
    };

    let mut enriched_files_json = files_json.clone();
    let mut attached_paths: Vec<String> = Vec::new();
    if let Some(ref fj) = files_json {
        if let Ok(mut items) = serde_json::from_str::<Vec<serde_json::Value>>(fj) {
            for item in items.iter_mut() {
                if let Some(p_str) = item.get("path").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                    if !p_str.is_empty() {
                        attached_paths.push(p_str.clone());
                        if let Ok(meta) = std::fs::metadata(&p_str) {
                            if let Some(obj) = item.as_object_mut() {
                                obj.insert("size".to_string(), serde_json::json!(meta.len()));
                            }
                        }
                    }
                }
            }
            if let Ok(s) = serde_json::to_string(&items) {
                enriched_files_json = Some(s);
            }
        }
    }

    let chat_msg = ChatMessage {
        id: msg_id.clone(),
        peer_device_id: group_id.clone(),
        direction: "outgoing".to_string(),
        content: content.clone(),
        msg_type: effective_type.clone(),
        transfer_session_id: None,
        files_json: enriched_files_json.clone(),
        is_read: true,
        created_at: now,
        sender_device_id: Some(my_id.clone()),
        sender_alias: Some(my_alias.clone()),
        delivery_status: Some("pending".to_string()),
    };

    state.db.insert_chat_message(&chat_msg)?;

    let payload_obj = json!({
        "id": msg_id,
        "group_id": group_id,
        "group_name": group.name,
        "from_device_id": my_id,
        "from_alias": my_alias,
        "from_avatar_hash": my_avatar_hash,
        "from_rank_exp": state.db.compute_my_rank_exp().unwrap_or(0),
        "from_avatar_data": my_avatar_b64,
        "content": content,
        "msg_type": effective_type,
        "files_json": enriched_files_json,
        "created_at": now
    })
    .to_string();

    let state_arc = state.inner().clone();
    for m in &group.members {
        if m.device_id != my_id {
            send_raw_packet_to_device(&state_arc, &m.device_id, &format!("chat:{msg_id}"), &payload_obj);
            if !attached_paths.is_empty() {
                let app_c = app.clone();
                let st_c = state_arc.clone();
                let member_dev = m.device_id.clone();
                let paths_c = attached_paths.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::network::transport::initiate_peer_transfer_with_options(
                        app_c,
                        st_c,
                        member_dev,
                        paths_c,
                        true,
                    )
                    .await;
                });
            }
        }
    }

    let _ = app.emit("chat_message_sent", &chat_msg);
    Ok(chat_msg)
}

#[tauri::command]
pub fn focus_main_window(app: AppHandle) {
    crate::network::transport::popup_and_focus_main_window(&app);
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Invalid URL protocol".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let _ = &app;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
    }

    #[cfg(target_os = "macos")]
    {
        let _ = &app;
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
    }

    #[cfg(target_os = "linux")]
    {
        let _ = &app;
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
    }

    #[cfg(target_os = "android")]
    {
        use tauri_plugin_shell::ShellExt;
        app.shell()
            .open(&url, None)
            .map_err(|e| format!("Failed to open browser: {e}"))?;
    }

    Ok(())
}

#[tauri::command]
pub async fn start_web_share(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    paths: Vec<String>,
) -> Result<crate::network::web_share::WebShareInfo, String> {
    crate::network::web_share::start_web_share_server(app, state.inner().clone(), paths).await
}

#[tauri::command]
pub fn stop_web_share(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    crate::network::web_share::stop_web_share_server(&state);
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn encode_dynamic_image_to_data_url(dyn_img: image::DynamicImage) -> Option<String> {
    use base64::Engine;
    let mut png_bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    if dyn_img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() && png_bytes.len() <= 3_500_000 {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        return Some(format!("data:image/png;base64,{b64}"));
    }
    let resized = if dyn_img.width() > 1920 || dyn_img.height() > 1080 {
        dyn_img.resize(1920, 1080, image::imageops::FilterType::Triangle)
    } else {
        dyn_img
    };
    let mut jpg_bytes = Vec::new();
    let mut jpg_cursor = std::io::Cursor::new(&mut jpg_bytes);
    if resized.to_rgb8().write_to(&mut jpg_cursor, image::ImageFormat::Jpeg).is_ok() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&jpg_bytes);
        return Some(format!("data:image/jpeg;base64,{b64}"));
    }
    None
}

#[cfg(target_os = "windows")]
fn read_windows_clipboard_image_file() -> Option<String> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "user32")]
    extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn OpenClipboard(hwnd: isize) -> i32;
        fn GetClipboardData(format: u32) -> isize;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(hdrop: isize, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    }
    const CF_HDROP: u32 = 15;
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return None;
        }
        if OpenClipboard(0) == 0 {
            return None;
        }
        let mut found_path: Option<std::path::PathBuf> = None;
        let hdrop = GetClipboardData(CF_HDROP);
        if hdrop != 0 {
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, std::ptr::null_mut(), 0);
            for idx in 0..count.min(8) {
                let len = DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0);
                if len == 0 || len > 4096 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), len + 1);
                if copied > 0 {
                    let os_str = std::ffi::OsString::from_wide(&buf[..copied as usize]);
                    let p = std::path::PathBuf::from(os_str);
                    if let Some(ext) = p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()) {
                        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif") {
                            found_path = Some(p);
                            break;
                        }
                    }
                }
            }
        }
        CloseClipboard();
        if let Some(path) = found_path {
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.len() <= 20_000_000 {
                    if let Ok(dyn_img) = image::open(&path) {
                        return encode_dynamic_image_to_data_url(dyn_img);
                    }
                }
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn read_clipboard_content() -> Result<String, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?;
    if let Ok(text) = cb.get_text() {
        if !text.trim().is_empty() {
            return Ok(text);
        }
    }
    if let Ok(img) = cb.get_image() {
        use image::ImageBuffer;
        let width = img.width as u32;
        let height = img.height as u32;
        if let Some(buf) = ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, img.bytes.into_owned()) {
            if let Some(data_url) = encode_dynamic_image_to_data_url(image::DynamicImage::ImageRgba8(buf)) {
                return Ok(data_url);
            }
        }
    }
    drop(cb);
    #[cfg(target_os = "windows")]
    if let Some(data_url) = read_windows_clipboard_image_file() {
        return Ok(data_url);
    }
    let mut cb2 = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?;
    cb2.get_text().map_err(|e| format!("Clipboard read error: {e}"))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn write_clipboard_content(content: &str) -> Result<(), String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let mut cb = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(_) => {
            // Retry once after brief delay in case clipboard is momentarily held by OS/another app
            std::thread::sleep(std::time::Duration::from_millis(35));
            arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?
        }
    };

    if trimmed.starts_with("data:image/") {
        if let Some(comma_pos) = trimmed.find(',') {
            let b64_str = trimmed[comma_pos + 1..].trim();
            use base64::Engine;
            if let Ok(png_bytes) = base64::engine::general_purpose::STANDARD.decode(b64_str) {
                if let Ok(dyn_img) = image::load_from_memory(&png_bytes) {
                    let rgba = dyn_img.to_rgba8();
                    let w = rgba.width() as usize;
                    let h = rgba.height() as usize;
                    let raw = rgba.into_raw();
                    for attempt in 0..3 {
                        let img_data = arboard::ImageData {
                            width: w,
                            height: h,
                            bytes: std::borrow::Cow::Borrowed(&raw),
                        };
                        match cb.set_image(img_data) {
                            Ok(()) => return Ok(()),
                            Err(e) => {
                                if attempt == 2 {
                                    tracing::warn!("Failed to set raw image to clipboard after retries, falling back to text: {e}");
                                } else {
                                    std::thread::sleep(std::time::Duration::from_millis(40));
                                    if let Ok(new_cb) = arboard::Clipboard::new() {
                                        cb = new_cb;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for attempt in 0..3 {
        match cb.set_text(trimmed.to_string()) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if attempt == 2 {
                    return Err(format!("Clipboard write error: {e}"));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
                if let Ok(new_cb) = arboard::Clipboard::new() {
                    cb = new_cb;
                }
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
extern "system" {
    fn GetClipboardSequenceNumber() -> u32;
}

#[tauri::command]
pub fn get_clipboard_sequence_number() -> u64 {
    #[cfg(target_os = "windows")]
    {
        unsafe { GetClipboardSequenceNumber() as u64 }
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

#[tauri::command]
pub fn read_system_clipboard() -> Result<String, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        read_clipboard_content()
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        Err("Clipboard read is not supported on mobile native backend".to_string())
    }
}

#[tauri::command]
pub fn read_system_clipboard_if_changed(last_seq: u64) -> Result<Option<(u64, String)>, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let seq = get_clipboard_sequence_number();
        if seq != 0 && seq == last_seq {
            return Ok(None);
        }
        match read_clipboard_content() {
            Ok(content) if !content.trim().is_empty() => Ok(Some((seq, content))),
            Ok(_) => Ok(None),
            Err(_) => Ok(None),
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = last_seq;
        Ok(None)
    }
}

#[tauri::command]
pub fn list_clipboard_history(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::db::storage::ClipboardHistoryItem>, String> {
    state.db.list_clipboard_history(120)
}

#[tauri::command]
pub fn copy_clipboard_history_item(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    if let Some(content) = state.db.get_clipboard_history_content(&id)? {
        suppress_clipboard_watcher(2000);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        write_clipboard_content(&content)?;
        let _ = state.db.record_clipboard_entry(&content);
        let _ = app.emit("clipboard_history_updated", ());
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_pin_clipboard_item(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<bool, String> {
    let pinned = state.db.toggle_pin_clipboard_item(&id)?;
    let _ = app.emit("clipboard_history_updated", ());
    Ok(pinned)
}

#[tauri::command]
pub fn delete_clipboard_history_item(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.db.delete_clipboard_item(&id)?;
    let _ = app.emit("clipboard_history_updated", ());
    Ok(())
}

#[tauri::command]
pub fn clear_clipboard_history(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state.db.clear_unpinned_clipboard_history()?;
    let _ = app.emit("clipboard_history_updated", ());
    Ok(())
}

static SUPPRESS_CLIPBOARD_UNTIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn suppress_clipboard_watcher(ms: u64) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    SUPPRESS_CLIPBOARD_UNTIL_MS.store(now_ms.saturating_add(ms), std::sync::atomic::Ordering::Relaxed);
}

pub fn is_clipboard_watcher_suppressed() -> bool {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    now_ms < SUPPRESS_CLIPBOARD_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed)
}

#[tauri::command]
pub fn update_clipboard_history_image(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    _id: String,
    data_url: String,
    copy_to_clipboard: bool,
) -> Result<(), String> {
    // Keep original image intact; save edited image as a new history entry
    let _ = state.db.record_clipboard_entry(&data_url)?;
    if copy_to_clipboard {
        suppress_clipboard_watcher(2500);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        write_clipboard_content(&data_url)?;
    }
    let _ = app.emit("clipboard_history_updated", ());
    Ok(())
}

#[tauri::command]
pub fn list_notes(
    state: State<'_, Arc<AppState>>,
    include_archived: bool,
) -> Result<Vec<crate::db::storage::NoteItem>, String> {
    state.db.list_notes(include_archived)
}

#[tauri::command]
pub fn save_note(
    state: State<'_, Arc<AppState>>,
    note: crate::db::storage::NoteItem,
) -> Result<crate::db::storage::NoteItem, String> {
    state.db.upsert_note(note)
}

#[tauri::command]
pub fn toggle_pin_note(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    state.db.toggle_pin_note(&id)
}

#[tauri::command]
pub fn toggle_archive_note(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    state.db.toggle_archive_note(&id)
}

#[tauri::command]
pub fn delete_note(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    state.db.delete_note(&id)
}

#[tauri::command]
pub fn write_system_clipboard(content: String) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        write_clipboard_content(&content)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = content;
        Ok(())
    }
}

#[tauri::command]
pub fn save_base64_image(
    state: State<'_, Arc<AppState>>,
    data_url: String,
    custom_filename: Option<String>,
) -> Result<String, String> {
    let trimmed = data_url.trim();
    if trimmed.is_empty() {
        return Err("Empty image data".to_string());
    }

    let (ext, b64_str) = if let Some(comma_pos) = trimmed.find(',') {
        let header = &trimmed[..comma_pos].to_lowercase();
        let ext = if header.contains("image/jpeg") || header.contains("image/jpg") {
            "jpg"
        } else if header.contains("image/webp") {
            "webp"
        } else if header.contains("image/gif") {
            "gif"
        } else {
            "png"
        };
        (ext, trimmed[comma_pos + 1..].trim())
    } else {
        ("png", trimmed)
    };

    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64_str)
        .map_err(|e| format!("Base64 decode failed: {e}"))?;

    let dl_dir_str = {
        let s = state.settings.lock().map_err(|e| e.to_string())?;
        s.download_dir.clone()
    };

    let download_dir = if !dl_dir_str.trim().is_empty() {
        std::path::PathBuf::from(dl_dir_str)
    } else {
        std::env::current_dir().unwrap_or_default()
    };

    if !download_dir.exists() {
        let _ = std::fs::create_dir_all(&download_dir);
    }

    let filename = if let Some(cf) = custom_filename {
        let t = cf.trim();
        if !t.is_empty() {
            if t.contains('.') {
                t.to_string()
            } else {
                format!("{t}.{ext}")
            }
        } else {
            format!("raydrop-image-{}.{ext}", now_unix_secs())
        }
    } else {
        format!("raydrop-image-{}.{ext}", now_unix_secs())
    };

    let target_path = download_dir.join(&filename);
    std::fs::write(&target_path, bytes)
        .map_err(|e| format!("Failed to write image file: {e}"))?;

    tracing::info!("Saved image to {}", target_path.display());
    Ok(target_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn broadcast_clipboard(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    content: String,
    target_device_ids: Option<Vec<String>>,
) -> Result<u32, String> {
    if content.trim().is_empty() {
        return Err("Clipboard text cannot be empty".to_string());
    }

    let targets: Vec<String> = if let Some(ids) = target_device_ids {
        if !ids.is_empty() {
            ids
        } else {
            let all = state.db.list_contacts().map_err(|e| e.to_string())?;
            all.into_iter()
                .filter(|c| c.is_own_device || c.trust_level == "trusted_auto_accept")
                .map(|c| c.device_id)
                .collect()
        }
    } else {
        let all = state.db.list_contacts().map_err(|e| e.to_string())?;
        all.into_iter()
            .filter(|c| c.is_own_device || c.trust_level == "trusted_auto_accept")
            .map(|c| c.device_id)
            .collect()
    };

    if targets.is_empty() {
        return Err("No trusted devices found. Add a contact or device first.".to_string());
    }

    let mut sent_count = 0;
    for peer_id in targets {
        if send_chat_message(
            app.clone(),
            state.clone(),
            peer_id,
            content.clone(),
            Some("clipboard".to_string()),
            None,
            None,
        )
        .is_ok()
        {
            sent_count += 1;
        }
    }

    Ok(sent_count)
}

#[tauri::command]
pub fn list_folder_sync_tasks(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::db::storage::FolderSyncTask>, String> {
    state.db.list_folder_sync_tasks()
}

#[tauri::command]
pub fn add_folder_sync_task(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    local_path: String,
    target_device_id: String,
    is_auto_sync: bool,
) -> Result<crate::db::storage::FolderSyncTask, String> {
    let p = std::path::Path::new(&local_path);
    if !p.exists() || !p.is_dir() {
        return Err("Selected path does not exist or is not a directory".to_string());
    }

    let contact = state
        .db
        .get_contact(&target_device_id)?
        .ok_or_else(|| "Target device not found in contacts".to_string())?;

    let task = crate::db::storage::FolderSyncTask {
        id: uuid::Uuid::new_v4().to_string(),
        local_path,
        target_device_id,
        target_alias: contact.alias_name,
        is_auto_sync,
        last_sync_at: None,
        created_at: now_unix_secs(),
    };

    state.db.insert_folder_sync_task(&task)?;

    if is_auto_sync {
        let _ = state.folder_sync_watcher.start_watching(
            task.id.clone(),
            task.local_path.clone(),
            task.target_device_id.clone(),
            app,
            state.inner().clone(),
        );
    }

    Ok(task)
}

#[tauri::command]
pub fn toggle_folder_sync_auto(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    task_id: String,
    is_auto: bool,
) -> Result<(), String> {
    state.db.update_folder_sync_auto_flag(&task_id, is_auto)?;
    if is_auto {
        if let Ok(Some(task)) = state.db.get_folder_sync_task(&task_id) {
            let _ = state.folder_sync_watcher.start_watching(
                task.id,
                task.local_path,
                task.target_device_id,
                app,
                state.inner().clone(),
            );
        }
    } else {
        state.folder_sync_watcher.stop_watching(&task_id);
    }
    Ok(())
}

#[tauri::command]
pub fn delete_folder_sync_task(
    state: State<'_, Arc<AppState>>,
    task_id: String,
) -> Result<(), String> {
    state.folder_sync_watcher.stop_watching(&task_id);
    state.db.delete_folder_sync_task(&task_id)
}

#[tauri::command]
pub async fn trigger_folder_sync(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    task_id: String,
) -> Result<String, String> {
    let task = state
        .db
        .get_folder_sync_task(&task_id)?
        .ok_or_else(|| "Folder sync task not found".to_string())?;

    let p = std::path::Path::new(&task.local_path);
    if !p.exists() || !p.is_dir() {
        return Err("Local folder no longer exists on disk".to_string());
    }

    let session_id = initiate_peer_transfer(
        app,
        state.inner().clone(),
        task.target_device_id,
        vec![task.local_path],
    )
    .await?;

    let _ = state.db.update_folder_sync_last_time(&task_id, now_unix_secs());
    Ok(session_id)
}

#[tauri::command]
pub fn list_shared_folders(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::db::storage::SharedFolder>, String> {
    state.db.list_shared_folders()
}

#[tauri::command]
pub fn add_shared_folder(
    state: State<'_, Arc<AppState>>,
    name: String,
    local_path: String,
) -> Result<crate::db::storage::SharedFolder, String> {
    let p = std::path::Path::new(&local_path);
    if !p.exists() || !p.is_dir() {
        return Err("Selected path does not exist or is not a directory".to_string());
    }

    let folder = crate::db::storage::SharedFolder {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        local_path,
        is_active: true,
        created_at: now_unix_secs(),
    };

    state.db.insert_shared_folder(&folder)?;
    Ok(folder)
}

#[tauri::command]
pub fn delete_shared_folder(
    state: State<'_, Arc<AppState>>,
    folder_id: String,
) -> Result<(), String> {
    state.db.delete_shared_folder(&folder_id)
}

#[tauri::command]
pub async fn browse_remote_shares(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
) -> Result<Vec<crate::remote_fs::RemoteShareEntry>, String> {
    let req = serde_json::json!({
        "action": "list_shares"
    });
    let resp = crate::remote_fs::send_remote_fs_request(&app, &state, &peer_device_id, req).await?;
    if !resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("Failed to list remote shared folders");
        return Err(err.to_string());
    }

    let shares = serde_json::from_value::<Vec<crate::remote_fs::RemoteShareEntry>>(
        resp.get("shares").cloned().unwrap_or(serde_json::json!([]))
    ).map_err(|e| format!("Failed to parse shares: {e}"))?;

    Ok(shares)
}

#[tauri::command]
pub async fn browse_remote_dir(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
    share_id: String,
    subpath: String,
) -> Result<Vec<crate::remote_fs::RemoteFileItem>, String> {
    let req = serde_json::json!({
        "action": "list_dir",
        "share_id": share_id,
        "subpath": subpath
    });
    let resp = crate::remote_fs::send_remote_fs_request(&app, &state, &peer_device_id, req).await?;
    if !resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("Failed to list remote directory");
        return Err(err.to_string());
    }

    let entries = serde_json::from_value::<Vec<crate::remote_fs::RemoteFileItem>>(
        resp.get("entries").cloned().unwrap_or(serde_json::json!([]))
    ).map_err(|e| format!("Failed to parse directory entries: {e}"))?;

    Ok(entries)
}

#[tauri::command]
pub async fn pull_remote_file(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_device_id: String,
    share_id: String,
    relative_path: String,
) -> Result<String, String> {
    let req = serde_json::json!({
        "action": "pull_file",
        "share_id": share_id,
        "relative_path": relative_path
    });
    let resp = crate::remote_fs::send_remote_fs_request(&app, &state, &peer_device_id, req).await?;
    if !resp.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("Failed to pull remote file");
        return Err(err.to_string());
    }

    let msg = resp.get("message").and_then(|v| v.as_str()).unwrap_or("Transfer initiated");
    Ok(msg.to_string())
}

#[tauri::command]
pub async fn send_meeting_signal(
    _app: AppHandle,
    state: State<'_, Arc<AppState>>,
    target_device_id: String,
    session_id: String,
    payload: serde_json::Value,
) -> Result<(), String> {
    let payload_str = payload.to_string();
    let hex_payload = hex::encode(payload_str.as_bytes());

    // 1. Send via active WAN signaling relay
    let sent_via_relay = if let Some(sig_tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let packet = serde_json::json!({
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

    // 2. Also send directly via LAN TCP if contact has known local IP/port
    let mut lan_sent = false;
    if let Ok(Some(contact)) = state.db.get_contact(&target_device_id) {
        if let (Some(ip), Some(port)) = (contact.last_known_ip, contact.last_known_port) {
            let target_addr = format!("{}:{}", ip, port);
            let my_dev_id = state.identity.device_id.clone();
            let sid = session_id.clone();
            let p_clone = payload.clone();
            let send_lan = async move {
                if let Ok(Ok(mut stream)) = tokio::time::timeout(
                    std::time::Duration::from_millis(1500),
                    tokio::net::TcpStream::connect(&target_addr),
                )
                .await
                {
                    let packet_val = serde_json::json!({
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
                tauri::async_runtime::spawn(async move {
                    let _ = send_lan.await;
                });
            } else {
                // When WAN relay is down, await LAN TCP so caller gets an honest error if LAN also fails
                lan_sent = send_lan.await;
            }
        }
    }

    if sent_via_relay || lan_sent {
        Ok(())
    } else {
        Err("Signaling server is not connected and LAN peer is unreachable. Retrying...".to_string())
    }
}

#[tauri::command]
pub async fn add_torrent_magnet(
    state: State<'_, Arc<AppState>>,
    magnet_url: String,
    custom_path: Option<String>,
) -> Result<crate::torrent::TorrentTaskInfo, String> {
    state.torrent_manager.add_magnet(&magnet_url, custom_path).await
}

#[tauri::command]
pub async fn list_torrent_tasks(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::torrent::TorrentTaskInfo>, String> {
    Ok(state.torrent_manager.list_torrents().await)
}

#[tauri::command]
pub async fn pause_torrent_task(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.torrent_manager.pause_torrent(&id).await
}

#[tauri::command]
pub async fn resume_torrent_task(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.torrent_manager.resume_torrent(&id).await
}

#[tauri::command]
pub async fn delete_torrent_task(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_files: bool,
) -> Result<(), String> {
    state.torrent_manager.delete_torrent(&id, delete_files).await
}

#[tauri::command]
pub fn get_pending_magnet_link(
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    let mut lock = state.pending_magnet_link.lock().map_err(|e| e.to_string())?;
    Ok(lock.take())
}

#[tauri::command]
pub async fn add_http_download(
    state: State<'_, Arc<AppState>>,
    url: String,
    custom_save_dir: Option<String>,
    custom_filename: Option<String>,
) -> Result<crate::http_downloader::HttpDownloadTaskInfo, String> {
    state
        .http_downloader
        .add_download(&url, custom_save_dir, custom_filename)
        .await
}

#[tauri::command]
pub async fn list_http_downloads(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::http_downloader::HttpDownloadTaskInfo>, String> {
    Ok(state.http_downloader.list_tasks().await)
}

#[tauri::command]
pub async fn pause_http_download(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.http_downloader.pause_task(&id).await
}

#[tauri::command]
pub async fn resume_http_download(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.http_downloader.resume_task(&id).await
}

#[tauri::command]
pub async fn update_http_download_url(
    state: State<'_, Arc<AppState>>,
    id: String,
    new_url: String,
) -> Result<crate::http_downloader::HttpDownloadTaskInfo, String> {
    state.http_downloader.update_download_url(&id, &new_url).await
}

#[tauri::command]
pub async fn delete_http_download(
    state: State<'_, Arc<AppState>>,
    id: String,
    delete_file: bool,
) -> Result<(), String> {
    let res = state.http_downloader.delete_task(&id, delete_file).await;
    let _ = state.db.delete_transfer_record(&format!("http_{}", id));
    res
}

#[tauri::command]
pub async fn open_browser_extension_dir(app: AppHandle) -> Result<String, String> {
    let mut candidate_paths = Vec::new();

    // 1. Persistent unpacked directory in user app data
    if let Some(proj_dirs) = directories::ProjectDirs::from("com", "raydrop", "Raydrop") {
        let ext_dir = proj_dirs.data_dir().join("browser-extension");
        let icons_dir = ext_dir.join("icons");
        let _ = std::fs::create_dir_all(&icons_dir);

        let manifest_bytes = include_bytes!("../../browser-extension/manifest.json");
        let bg_bytes = include_bytes!("../../browser-extension/background.js");
        let debug_collector_bytes = include_bytes!("../../browser-extension/debug_collector.js");
        let popup_html_bytes = include_bytes!("../../browser-extension/popup.html");
        let popup_js_bytes = include_bytes!("../../browser-extension/popup.js");
        let icon16_bytes = include_bytes!("../../browser-extension/icons/icon16.png");
        let icon32_bytes = include_bytes!("../../browser-extension/icons/icon32.png");
        let icon48_bytes = include_bytes!("../../browser-extension/icons/icon48.png");
        let icon128_bytes = include_bytes!("../../browser-extension/icons/icon128.png");

        let _ = std::fs::write(ext_dir.join("manifest.json"), manifest_bytes);
        let _ = std::fs::write(ext_dir.join("background.js"), bg_bytes);
        let _ = std::fs::write(ext_dir.join("debug_collector.js"), debug_collector_bytes);
        let _ = std::fs::write(ext_dir.join("popup.html"), popup_html_bytes);
        let _ = std::fs::write(ext_dir.join("popup.js"), popup_js_bytes);
        let _ = std::fs::write(icons_dir.join("icon16.png"), icon16_bytes);
        let _ = std::fs::write(icons_dir.join("icon32.png"), icon32_bytes);
        let _ = std::fs::write(icons_dir.join("icon48.png"), icon48_bytes);
        let _ = std::fs::write(icons_dir.join("icon128.png"), icon128_bytes);

        candidate_paths.push(ext_dir);
    }

    // 2. Dev or source repository directory
    if let Ok(cwd) = std::env::current_dir() {
        candidate_paths.push(cwd.join("browser-extension"));
        candidate_paths.push(cwd.join("..").join("browser-extension"));
    }

    for p in candidate_paths {
        if p.exists() {
            let path_str = p.to_string_lossy().to_string();
            let _ = open_folder_path(app.clone(), path_str.clone());
            return Ok(path_str);
        }
    }

    Err("Browser extension folder could not be located.".to_string())
}

#[cfg(target_os = "windows")]
fn read_chromium_last_profile(local_state_rel: &str) -> String {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let path = std::path::PathBuf::from(local_app_data).join(local_state_rel);
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(last) = json
                    .get("profile")
                    .and_then(|p| p.get("last_used"))
                    .and_then(|v| v.as_str())
                {
                    if !last.trim().is_empty() {
                        return last.to_string();
                    }
                }
            }
        }
    }
    "Default".to_string()
}

#[tauri::command]
pub async fn open_browser_extension_url(_browser: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let browser_clean = _browser.to_lowercase();
        let (exe_name, ext_url, local_state_rel) = match browser_clean.as_str() {
            "chrome" => (
                "chrome",
                "chrome://extensions",
                r"Google\Chrome\User Data\Local State",
            ),
            "edge" => (
                "msedge",
                "edge://extensions",
                r"Microsoft\Edge\User Data\Local State",
            ),
            "brave" => (
                "brave",
                "brave://extensions",
                r"BraveSoftware\Brave-Browser\User Data\Local State",
            ),
            _ => return Ok(()),
        };
        let profile = read_chromium_last_profile(local_state_rel);
        let profile_arg = format!("--profile-directory={}", profile);
        let _ = std::process::Command::new("cmd")
            .args(["/c", "start", "", exe_name, &profile_arg, ext_url])
            .spawn();
    }
    Ok(())
}

#[tauri::command]
pub async fn start_http_download_now(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.http_downloader.start_task_now(&id).await
}

#[tauri::command]
pub fn execute_system_power_action(action: String) -> Result<(), String> {
    match action.to_lowercase().as_str() {
        "shutdown" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("shutdown")
                    .args(["/s", "/t", "0"])
                    .spawn()
                    .map_err(|e| format!("Shutdown failed: {e}"))?;
            }
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("osascript")
                    .args(["-e", "tell app \"System Events\" to shut down"])
                    .spawn()
                    .map_err(|e| format!("Shutdown failed: {e}"))?;
            }
            #[cfg(target_os = "linux")]
            {
                std::process::Command::new("systemctl")
                    .arg("poweroff")
                    .spawn()
                    .map_err(|e| format!("Shutdown failed: {e}"))?;
            }
        }
        "sleep" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .spawn()
                    .map_err(|e| format!("Sleep failed: {e}"))?;
            }
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("osascript")
                    .args(["-e", "tell app \"System Events\" to sleep"])
                    .spawn()
                    .map_err(|e| format!("Sleep failed: {e}"))?;
            }
            #[cfg(target_os = "linux")]
            {
                std::process::Command::new("systemctl")
                    .arg("suspend")
                    .spawn()
                    .map_err(|e| format!("Sleep failed: {e}"))?;
            }
        }
        "hibernate" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("shutdown")
                    .args(["/h"])
                    .spawn()
                    .map_err(|e| format!("Hibernate failed: {e}"))?;
            }
            #[cfg(target_os = "linux")]
            {
                std::process::Command::new("systemctl")
                    .arg("hibernate")
                    .spawn()
                    .map_err(|e| format!("Hibernate failed: {e}"))?;
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            {
                return Err("Hibernate is not supported on this platform".to_string());
            }
        }
        _ => return Err(format!("Unknown power action: {action}")),
    }
    Ok(())
}

#[tauri::command]
pub async fn calculate_file_hash(path: String) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncReadExt;

    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| format!("Failed to open file: {e}"))?;
    let mut buffer = vec![0u8; 1024 * 1024]; // 1MB buffer
    let mut hasher = Sha256::new();

    loop {
        let n = file
            .read(&mut buffer)
            .await
            .map_err(|e| format!("Read error: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

#[derive(Serialize)]
pub struct DirectAddressInfo {
    pub ip: String,
    pub port: u16,
}

#[tauri::command]
pub fn get_direct_listen_address(state: State<'_, Arc<AppState>>) -> Result<DirectAddressInfo, String> {
    Ok(DirectAddressInfo {
        ip: state.local_ip.clone(),
        port: state.listen_port,
    })
}

#[tauri::command]
pub async fn connect_peer_by_ip(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ip: String,
    port: Option<u16>,
) -> Result<Contact, String> {
    use tokio::net::TcpStream;
    let target_port = port.unwrap_or(state.listen_port);
    let target_addr = format!("{}:{}", ip.trim(), target_port);

    let stream = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        TcpStream::connect(&target_addr),
    )
    .await
    .map_err(|_| format!("Connection to {target_addr} timed out"))?
    .map_err(|e| format!("Failed to connect to {target_addr}: {e}"))?;

    let (mut reader, mut writer) = tokio::io::split(stream);

    let my_avatar_hash = state.db.get_setting("avatar_hash").ok().flatten();
    let my_alias = state.settings.lock().map(|s| s.alias_name.clone()).unwrap_or_else(|_| "Raydrop".to_string());
    let ping = serde_json::json!({
        "type": "DIRECT_PING",
        "device_id": state.identity.device_id,
        "alias_name": my_alias,
        "os_type": std::env::consts::OS,
        "listen_port": state.listen_port,
        "avatar_hash": my_avatar_hash,
    });

    crate::network::transport::write_json_packet(&mut writer, &ping).await?;
    let resp: serde_json::Value = crate::network::transport::read_json_packet(&mut reader).await?;

    let peer_dev_id = resp.get("device_id").and_then(|v| v.as_str()).ok_or("Invalid response from peer")?.to_string();
    let peer_alias = resp.get("alias_name").and_then(|v| v.as_str()).unwrap_or("Raydrop").to_string();
    let peer_os = resp.get("os_type").and_then(|v| v.as_str()).map(|s| s.to_string());
    let peer_listen_port = resp.get("listen_port").and_then(|v| v.as_u64()).map(|p| p as u16).unwrap_or(target_port);
    let peer_avatar_hash = resp.get("avatar_hash").and_then(|v| v.as_str()).map(|s| s.to_string());

    let existing = state.db.get_contact(&peer_dev_id).ok().flatten();
    let contact = Contact {
        device_id: peer_dev_id,
        alias_name: peer_alias,
        custom_name: existing.as_ref().and_then(|e| e.custom_name.clone()),
        user_email: existing.as_ref().and_then(|e| e.user_email.clone()),
        user_name: existing.as_ref().and_then(|e| e.user_name.clone()),
        os_type: peer_os,
        is_own_device: false,
        ed25519_pubkey: None,
        network_type: "lan".to_string(),
        last_known_ip: Some(ip.trim().to_string()),
        last_known_port: Some(peer_listen_port),
        trust_level: existing.as_ref().map(|e| e.trust_level.clone()).unwrap_or_else(|| "ask".to_string()),
        is_online: true,
        last_seen_at: crate::db::storage::now_unix_secs(),
        created_at: crate::db::storage::now_unix_secs(),
        avatar_hash: peer_avatar_hash.clone().or_else(|| existing.as_ref().and_then(|e| e.avatar_hash.clone())),
        rank_exp: existing.as_ref().map(|e| e.rank_exp).unwrap_or(0),
        mac_address: existing.as_ref().and_then(|e| e.mac_address.clone()),
        mesh_status: existing.as_ref().map(|e| e.mesh_status.clone()).unwrap_or_else(|| "none".to_string()),
        app_version: existing.as_ref().and_then(|e| e.app_version.clone()),
    };

    state.db.upsert_contact(&contact)?;
    if peer_avatar_hash.is_some() {
        request_peer_avatar_internal(&state, &contact.device_id);
    }
    let _ = app.emit("contacts_updated", ());
    let _ = app.emit("lan_contacts_updated", ());

    Ok(contact)
}

// ----------------- Remote Desktop Control Commands -----------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RemoteDesktopSettings {
    pub enabled: bool,
    pub pin: String,
    pub unattended: bool,
}

pub(crate) fn remote_desktop_access_enabled(db: &crate::db::storage::Database) -> bool {
    db.get_setting("remote_desktop_enabled")
        .ok()
        .flatten()
        .map_or(true, |value| matches!(value.as_str(), "true" | "1"))
}

#[tauri::command]
pub async fn get_remote_desktop_settings(
    state: State<'_, Arc<AppState>>,
) -> Result<RemoteDesktopSettings, String> {
    let enabled = remote_desktop_access_enabled(&state.db);
    let pin_opt = state.db.get_setting("remote_desktop_pin").unwrap_or(None);
    let unattended_str = state.db.get_setting("remote_desktop_unattended").unwrap_or(None).unwrap_or_else(|| "true".to_string());

    let pin = match pin_opt {
        Some(p) if !p.trim().is_empty() => p.trim().to_string(),
        _ => {
            // Generate a friendly 6-digit default PIN and persist it
            let gen_pin = format!("{:06}", (rand::random::<u32>() % 900000) + 100000);
            let _ = state.db.set_setting("remote_desktop_pin", &gen_pin);
            gen_pin
        }
    };

    Ok(RemoteDesktopSettings {
        enabled,
        pin,
        unattended: unattended_str == "true" || unattended_str == "1",
    })
}

#[tauri::command]
pub async fn save_remote_desktop_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
    pin: String,
    unattended: bool,
) -> Result<(), String> {
    let clean_pin = pin.trim();
    if clean_pin.is_empty() {
        return Err("PIN Remote Desktop tidak boleh kosong".to_string());
    }
    state.db.set_setting("remote_desktop_enabled", if enabled { "true" } else { "false" })?;
    state.db.set_setting("remote_desktop_pin", clean_pin)?;
    state.db.set_setting("remote_desktop_unattended", if unattended { "true" } else { "false" })?;
    state.db.checkpoint_wal();
    #[cfg(target_os = "windows")]
    {
        crate::host_window_guard::set_remote_access_enabled(enabled);
        reconcile_remote_host_window(&app);
        if enabled && !std::env::args().any(|arg| arg == "--system-agent") {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(error) = crate::host_window_guard::start_remote_engine(&handle) {
                    tracing::warn!(%error, "Remote host WebView unavailable, using the main WebView");
                }
            });
        }
        let _ = crate::win_service::sync_config_to_system_service_dir();
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub async fn verify_remote_desktop_pin(
    state: State<'_, Arc<AppState>>,
    pin: String,
) -> Result<bool, String> {
    let current = state.db.get_setting("remote_desktop_pin").unwrap_or(None).unwrap_or_default();
    Ok(pin.trim() == current.trim() && !current.trim().is_empty())
}

#[tauri::command]
pub async fn simulate_remote_mouse_move(
    norm_x: f32,
    norm_y: f32,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_mouse_move(norm_x, norm_y))
        .await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn simulate_remote_mouse_move_relative(dx: i32, dy: i32) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_mouse_move_relative(dx, dy)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn simulate_remote_gamepad(
    buttons: u32,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    lt: f32,
    rt: f32,
) -> Result<(), String> {
    crate::remote_input::simulate_gamepad_input(buttons, lx, ly, rx, ry, lt, rt)
}

pub(crate) fn send_mesh_control(state: &Arc<AppState>, peer_device_id: &str, control_type: &str) {
    if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
        let my_alias = state
            .settings
            .lock()
            .map(|s| s.alias_name.clone())
            .unwrap_or_else(|_| "Raydrop Peer".to_string());
        let payload = serde_json::json!({
            "control_type": control_type,
            "from_alias": my_alias,
        })
        .to_string();
        let msg = serde_json::json!({
            "type": "RELAY_CONTROL",
            "session_id": format!("mesh_ctl:{}", state.identity.device_id),
            "from_device_id": state.identity.device_id,
            "target_device_id": peer_device_id,
            "payload_json": hex::encode(payload.as_bytes()),
        })
        .to_string();
        let _ = tx.send(msg);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LanStatusInfo {
    pub active: bool,
    pub kind: String, // "local" | "tailscale" | "raydrop_mesh" | "none"
    pub label: String,
    pub detail: String,
    pub ip: Option<String>,
    pub local_active: bool,
    pub tailscale_active: bool,
    pub mesh_active: bool,
}

fn is_tailscale_ipv4(ip_str: &str) -> bool {
    if let Ok(std::net::IpAddr::V4(v4)) = ip_str.trim().parse::<std::net::IpAddr>() {
        let o = v4.octets();
        return o[0] == 100 && (64..=127).contains(&o[1]);
    }
    false
}

#[derive(Debug, Clone, Serialize)]
pub struct VirtualDisplayStatus {
    pub supported: bool,
    pub installed: bool,
    pub enabled: bool,
    pub status_text: String,
}

#[tauri::command]
pub async fn get_virtual_display_status() -> Result<VirtualDisplayStatus, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let ps_script = r#"
            $dev = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object {
                $_.InstanceId -match 'MttVDD' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD'))
            } | Select-Object -First 1 Status, InstanceId
            if ($null -eq $dev) {
                Write-Output "NONE"
            } else {
                Write-Output "$($dev.Status)|$($dev.InstanceId)"
            }
        "#;
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", ps_script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to query PnP device: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() || text == "NONE" {
            return Ok(VirtualDisplayStatus {
                supported: true,
                installed: false,
                enabled: false,
                status_text: "Not Installed".to_string(),
            });
        }
        let status_part = text.split('|').next().unwrap_or("Unknown").trim();
        let enabled = status_part.eq_ignore_ascii_case("OK");
        return Ok(VirtualDisplayStatus {
            supported: true,
            installed: true,
            enabled,
            status_text: if enabled {
                "Active".to_string()
            } else {
                format!("Disabled ({status_part})")
            },
        });
    }

    #[cfg(target_os = "linux")]
    {
        let info = crate::remote_input::get_extend_platform_info();
        return Ok(VirtualDisplayStatus {
            supported: info.has_xrandr && info.session_type == "x11",
            installed: info.has_xrandr,
            enabled: info.virtual_active,
            status_text: if info.virtual_active {
                "Active".to_string()
            } else {
                "Off".to_string()
            },
        });
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Ok(VirtualDisplayStatus {
            supported: false,
            installed: false,
            enabled: false,
            status_text: "Unsupported".to_string(),
        })
    }
}

#[tauri::command]
pub async fn set_virtual_display_enabled(
    app: AppHandle,
    enabled: bool,
) -> Result<VirtualDisplayStatus, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use tauri::Manager;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let mut install_ps_path = String::new();
        if let Ok(res_dir) = app.path().resource_dir() {
            let candidates = [
                res_dir.join("_up_").join("assets").join("VirtualDisplayDriver").join("install-vdd.ps1"),
                res_dir.join("assets").join("VirtualDisplayDriver").join("install-vdd.ps1"),
            ];
            for c in candidates {
                if c.exists() {
                    install_ps_path = c.to_string_lossy().to_string();
                    break;
                }
            }
        }

        let action_script = if enabled {
            format!(
                r#"
                $devs = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object {{
                    $_.InstanceId -match 'MttVDD' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD'))
                }}
                if ($devs) {{
                    foreach ($d in $devs) {{
                        Enable-PnpDevice -InstanceId $d.InstanceId -Confirm:$false -ErrorAction SilentlyContinue
                    }}
                }} elseif ('{install_path}' -ne '' -and (Test-Path '{install_path}')) {{
                    & '{install_path}'
                }}
                "#,
                install_path = install_ps_path.replace('\'', "''")
            )
        } else {
            r#"
                $devs = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object {
                    $_.InstanceId -match 'MttVDD' -or ($_.HardwareID -and ($_.HardwareID -match 'MttVDD'))
                }
                if ($devs) {
                    foreach ($d in $devs) {
                        Disable-PnpDevice -InstanceId $d.InstanceId -Confirm:$false -ErrorAction SilentlyContinue
                    }
                }
            "#
            .to_string()
        };

        let encoded = {
            use base64::Engine as _;
            let utf16: Vec<u8> = action_script
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            base64::engine::general_purpose::STANDARD.encode(utf16)
        };

        let launcher = format!(
            "Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}' -Verb RunAs -Wait",
            encoded
        );

        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to toggle Virtual Display Driver: {e}"))?;

        if !status.success() {
            return Err("Perubahan Virtual Display Driver dibatalkan atau membutuhkan izin Administrator.".to_string());
        }

        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        return get_virtual_display_status().await;
    }

    #[cfg(target_os = "linux")]
    {
        let _ = app;
        if enabled {
            crate::remote_input::enable_linux_virtual_display(1366, 768)?;
        } else {
            crate::remote_input::disable_linux_virtual_display()?;
        }
        return get_virtual_display_status().await;
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (app, enabled);
        Err("Virtual Display toggle is not supported on this OS".to_string())
    }
}

#[tauri::command]
pub async fn get_lan_connection_statuses(
    state: State<'_, Arc<AppState>>,
) -> Result<std::collections::HashMap<String, LanStatusInfo>, String> {
    Ok(compute_lan_connection_statuses(state.inner()))
}

pub(crate) fn compute_lan_connection_statuses(
    state: &Arc<AppState>,
) -> std::collections::HashMap<String, LanStatusInfo> {
    let mut my_tailscale_on = false;
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                let o = v4.octets();
                if o[0] == 100 && (64..=127).contains(&o[1]) {
                    my_tailscale_on = true;
                    break;
                }
            }
        }
    }

    let contacts = state.db.list_contacts().unwrap_or_default();
    let mesh_guard = state.mesh_connections.lock().unwrap();
    let mut map = std::collections::HashMap::new();

    for c in contacts {
        let mesh_active = mesh_guard
            .get(&c.device_id)
            .map(|conn| conn.close_reason().is_none())
            .unwrap_or(false);

        let ip_is_tailscale = c
            .last_known_ip
            .as_deref()
            .map(is_tailscale_ipv4)
            .unwrap_or(false);

        let tailscale_active = c.is_online && ip_is_tailscale && my_tailscale_on;
        let local_active =
            c.is_online && c.network_type == "lan" && !ip_is_tailscale && c.last_known_ip.is_some();

        let (active, kind, label) = if local_active {
            (true, "local".to_string(), "Local LAN".to_string())
        } else if tailscale_active {
            (true, "tailscale".to_string(), "Tailscale".to_string())
        } else if mesh_active {
            (true, "raydrop_mesh".to_string(), "Raydrop Mesh".to_string())
        } else {
            (false, "none".to_string(), "WAN".to_string())
        };

        let mut parts = Vec::new();
        if local_active {
            parts.push(format!(
                "Local LAN ({})",
                c.last_known_ip.as_deref().unwrap_or("mDNS")
            ));
        }
        if tailscale_active {
            parts.push(format!(
                "Tailscale ({})",
                c.last_known_ip.as_deref().unwrap_or("100.x")
            ));
        }
        if mesh_active {
            parts.push("Raydrop Direct Mesh (QUIC P2P aktif)".to_string());
        }
        let detail = if parts.is_empty() {
            if ip_is_tailscale && !my_tailscale_on {
                "Tailscale di perangkat ini sedang OFF dan Direct Mesh belum terhubung".to_string()
            } else {
                "Tidak ada jalur LAN aktif (menggunakan WAN / Relay)".to_string()
            }
        } else {
            format!("Terhubung via {}", parts.join(" • "))
        };

        map.insert(
            c.device_id,
            LanStatusInfo {
                active,
                kind,
                label,
                detail,
                ip: c.last_known_ip,
                local_active,
                tailscale_active,
                mesh_active,
            },
        );
    }

    map
}

#[tauri::command]
pub async fn request_direct_mesh(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), String> {
    state.db.set_contact_mesh_status(&device_id, "pending_out")?;
    let _ = app.emit("contacts_updated", ());
    send_mesh_control(state.inner(), &device_id, "MESH_REQUEST");
    Ok(())
}

#[tauri::command]
pub async fn respond_direct_mesh(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
    accept: bool,
) -> Result<(), String> {
    let status = if accept { "approved" } else { "none" };
    state.db.set_contact_mesh_status(&device_id, status)?;
    let _ = app.emit("contacts_updated", ());
    send_mesh_control(
        state.inner(),
        &device_id,
        if accept { "MESH_APPROVE" } else { "MESH_REVOKE" },
    );
    if accept {
        let st = state.inner().clone();
        let pid = device_id.clone();
        tauri::async_runtime::spawn(async move {
            let _ = crate::network::transport::warm_direct_mesh_peer(&st, &pid).await;
        });
    } else {
        state.mesh_connections.lock().unwrap().remove(&device_id);
    }
    Ok(())
}

#[tauri::command]
pub async fn revoke_direct_mesh(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), String> {
    state.db.set_contact_mesh_status(&device_id, "none")?;
    state.mesh_connections.lock().unwrap().remove(&device_id);
    let _ = app.emit("contacts_updated", ());
    send_mesh_control(state.inner(), &device_id, "MESH_REVOKE");
    Ok(())
}

#[tauri::command]
pub async fn set_client_keyboard_lock(
    app: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    crate::remote_input::set_client_keyboard_lock(app, enabled)
}

#[tauri::command]
pub async fn simulate_remote_mouse_click(
    button: String,
    action: String,
    alt: Option<bool>,
    ctrl: Option<bool>,
    shift: Option<bool>,
    meta: Option<bool>,
    norm_x: Option<f32>,
    norm_y: Option<f32>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_mouse_click_at(&button, &action, alt, ctrl, shift, meta, norm_x, norm_y))
        .await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn release_remote_modifiers() -> Result<(), String> {
    tokio::task::spawn_blocking(crate::remote_input::release_all_modifiers).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn simulate_remote_mouse_wheel(
    delta_y: i32,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_mouse_wheel(delta_y)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn simulate_remote_keyboard_key(
    key: String,
    code: String,
    action: String,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_keyboard_key(&key, &code, &action)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn simulate_remote_shortcut(
    shortcut: String,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::simulate_shortcut(&shortcut)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_host_screen_size() -> Result<(u32, u32), String> {
    Ok(crate::remote_input::get_screen_size())
}

#[tauri::command]
pub async fn set_remote_host_session_active(app: AppHandle, window: tauri::WebviewWindow, active: bool) -> Result<(), String> {
    let from_engine = window.label() == crate::host_window_guard::REMOTE_ENGINE_LABEL;
    if crate::host_window_guard::engine_is_ready() != from_engine {
        return Ok(());
    }
    crate::remote_capture::set_remote_host_session_active(active);
    #[cfg(target_os = "windows")]
    {
        let handle = app.clone();
        let (done, ready) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            crate::host_window_guard::set_host_power_request(active);
            if let Some(win) = handle.get_webview_window("main") {
                crate::host_window_guard::reconcile(&win);
            }
            let _ = done.send(());
        }).map_err(|error| error.to_string())?;
        ready.await.map_err(|error| error.to_string())?;
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub fn remote_host_engine_ready() -> bool {
    crate::host_window_guard::engine_is_ready()
}

#[tauri::command]
pub fn mark_remote_host_engine_ready(app: AppHandle, window: tauri::WebviewWindow) -> Result<bool, String> {
    if window.label() != crate::host_window_guard::REMOTE_ENGINE_LABEL {
        return Err("Remote host engine window required.".to_string());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if crate::remote_capture::is_remote_host_session_active() {
            return Ok(false);
        }
        crate::host_window_guard::mark_engine_ready();
        #[cfg(target_os = "windows")]
        reconcile_remote_host_window(&app);
        let _ = app.emit("remote_host_engine_ready", ());
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
    Ok(true)
}

#[cfg(target_os = "windows")]
fn reconcile_remote_host_window(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = handle.get_webview_window("main") {
            crate::host_window_guard::reconcile(&win);
        }
    });
}

#[tauri::command]
pub async fn minimize_remote_host_window(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(win) = handle.get_webview_window("main") {
            if crate::host_window_guard::engine_is_ready() {
                let _ = win.hide();
            } else {
                crate::host_window_guard::minimize(&win);
            }
        }
    }).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_host_cursor_hidden(hidden: bool) -> Result<(), String> {
    crate::remote_input::set_host_cursor_hidden(hidden);
    crate::remote_capture::set_host_cursor_transparent(hidden);
    Ok(())
}

#[tauri::command]
pub async fn get_host_monitors() -> Result<Vec<crate::remote_input::MonitorInfo>, String> {
    crate::remote_input::ensure_default_secondary_resolution();
    Ok(crate::remote_input::list_monitors())
}

#[tauri::command]
pub async fn set_host_target_monitor(monitor_index: Option<i32>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::remote_input::set_target_monitor(monitor_index))
        .await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn get_monitor_resolutions(monitor_index: i32) -> Result<Vec<(u32, u32)>, String> {
    Ok(crate::remote_input::list_monitor_resolutions(monitor_index))
}

#[tauri::command]
pub async fn set_monitor_resolution(
    monitor_index: i32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    crate::remote_input::set_monitor_resolution(monitor_index, width, height)
}

#[tauri::command]
pub async fn get_extend_platform_info() -> Result<crate::remote_input::ExtendPlatformInfo, String> {
    Ok(crate::remote_input::get_extend_platform_info())
}

#[tauri::command]
pub async fn enable_linux_virtual_display(
    width: Option<u32>,
    height: Option<u32>,
) -> Result<crate::remote_input::MonitorInfo, String> {
    crate::remote_input::enable_linux_virtual_display(width.unwrap_or(1366), height.unwrap_or(768))
}

#[tauri::command]
pub async fn disable_linux_virtual_display() -> Result<(), String> {
    crate::remote_input::disable_linux_virtual_display()
}

#[tauri::command]
pub async fn execute_remote_power_action(action: String) -> Result<(), String> {
    crate::remote_input::execute_power_action(&action)
}

pub fn get_local_mac_address(_local_ip: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "iphlpapi")]
        extern "system" {
            fn SendARP(dest_ip: u32, src_ip: u32, mac_addr: *mut u8, phy_addr_len: *mut u32) -> u32;
        }
        if let Ok(ipv4) = _local_ip.trim().parse::<std::net::Ipv4Addr>() {
            let dest = u32::from_ne_bytes(ipv4.octets());
            let mut mac = [0u8; 6];
            let mut len = 6u32;
            let ret = unsafe { SendARP(dest, 0, mac.as_mut_ptr(), &mut len) };
            if ret == 0 && len == 6 && mac.iter().any(|&b| b != 0) {
                return Some(format!(
                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
                ));
            }
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "lo" {
                    continue;
                }
                if let Ok(addr) = std::fs::read_to_string(entry.path().join("address")) {
                    let trimmed = addr.trim().to_uppercase();
                    if !trimmed.is_empty() && trimmed != "00:00:00:00:00:00" && trimmed.len() == 17 {
                        return Some(trimmed);
                    }
                }
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("ifconfig").output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("ether ") {
                    let mac = rest.trim().to_uppercase();
                    if mac.len() == 17 && mac != "00:00:00:00:00:00" {
                        return Some(mac);
                    }
                }
            }
        }
        None
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = _local_ip;
        None
    }
}

#[tauri::command]
pub async fn send_wake_on_lan(
    mac_address: String,
    target_host: Option<String>,
    port: Option<u16>,
) -> Result<(), String> {
    let clean: String = mac_address
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if clean.len() != 12 {
        return Err("Invalid MAC address. Expected 12 hex characters (e.g. AA:BB:CC:DD:EE:FF).".to_string());
    }
    let mut mac_bytes = [0u8; 6];
    for i in 0..6 {
        mac_bytes[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid hex byte in MAC address".to_string())?;
    }

    let mut packet = Vec::with_capacity(102);
    packet.extend_from_slice(&[0xFFu8; 6]);
    for _ in 0..16 {
        packet.extend_from_slice(&mac_bytes);
    }

    let socket = std::net::UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("Failed to bind UDP socket for WoL: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("Failed to enable UDP broadcast: {e}"))?;

    let target_port = port.unwrap_or(9);

    if let Some(host) = target_host.map(|h| h.trim().to_string()).filter(|h| !h.is_empty()) {
        use std::net::ToSocketAddrs;
        let addr_str = format!("{host}:{target_port}");
        let addrs: Vec<_> = addr_str
            .to_socket_addrs()
            .map_err(|e| format!("Failed to resolve WAN/DDNS host '{host}': {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("No IP addresses resolved for '{host}'"));
        }
        let mut sent_any = false;
        let mut last_err = None;
        for addr in addrs {
            match socket.send_to(&packet, addr) {
                Ok(_) => sent_any = true,
                Err(e) => last_err = Some(e.to_string()),
            }
        }
        if !sent_any {
            return Err(format!(
                "Failed to send WAN Magic Packet to '{addr_str}': {}",
                last_err.unwrap_or_else(|| "unknown error".to_string())
            ));
        }
        // Also broadcast locally in case sender happens to be on the same LAN
        let _ = socket.send_to(&packet, "255.255.255.255:9");
    } else {
        let _ = socket.send_to(&packet, format!("255.255.255.255:{target_port}"));
        if target_port != 9 {
            let _ = socket.send_to(&packet, "255.255.255.255:9");
        }
        let _ = socket.send_to(&packet, "255.255.255.255:7");
    }
    Ok(())
}

fn ip_subnet_prefix(ip: &str) -> Option<String> {
    let parts: Vec<&str> = ip.trim().split('.').collect();
    if parts.len() == 4 {
        Some(format!("{}.{}.{}", parts[0], parts[1], parts[2]))
    } else {
        None
    }
}

/// Sends WoL locally/WAN, and when WAN host is omitted, automatically relays the Magic Packet
/// through any online non-blocked contact on the same LAN (or own online devices).
#[tauri::command]
pub async fn send_wake_on_lan_auto(
    state: State<'_, Arc<AppState>>,
    target_device_id: Option<String>,
    mac_address: String,
    target_host: Option<String>,
    port: Option<u16>,
) -> Result<String, String> {
    send_wake_on_lan_auto_inner(&state, target_device_id, mac_address, target_host, port).await
}

pub async fn send_wake_on_lan_auto_inner(
    state: &Arc<AppState>,
    target_device_id: Option<String>,
    mac_address: String,
    target_host: Option<String>,
    port: Option<u16>,
) -> Result<String, String> {
    let has_wan_host = target_host
        .as_ref()
        .map(|h| !h.trim().is_empty())
        .unwrap_or(false);
    let local_res = send_wake_on_lan(mac_address.clone(), target_host.clone(), port).await;
    if has_wan_host {
        local_res?;
        return Ok(format!(
            "WAN Magic Packet sent to {}",
            target_host.unwrap_or_default().trim()
        ));
    }
    // Validate MAC even if local UDP broadcast fails on restricted mobile/VPN interfaces
    if let Err(ref e) = local_res {
        if e.contains("Invalid MAC") || e.contains("Invalid hex") {
            return Err(e.clone());
        }
    }

    let my_device_id = state
        .settings
        .lock()
        .map(|s| s.device_id.clone())
        .unwrap_or_default();

    let mut relayed_names: Vec<String> = Vec::new();
    let tx_opt = state
        .signaling_tx
        .lock()
        .ok()
        .and_then(|g| g.clone());

    if let Some(tx) = tx_opt {
        if let Ok(contacts) = state.db.list_contacts() {
            let target_subnet = target_device_id
                .as_deref()
                .and_then(|tid| contacts.iter().find(|c| c.device_id == tid))
                .and_then(|c| c.last_known_ip.as_deref())
                .and_then(ip_subnet_prefix);

            let mut candidates: Vec<(u8, crate::db::storage::Contact)> = contacts
                .into_iter()
                .filter(|c| {
                    c.is_online
                        && c.device_id != my_device_id
                        && c.trust_level != "blocked"
                        && Some(c.device_id.as_str()) != target_device_id.as_deref()
                })
                .map(|c| {
                    let same_subnet = target_subnet.as_ref().is_some_and(|sub| {
                        c.last_known_ip
                            .as_deref()
                            .and_then(ip_subnet_prefix)
                            .as_ref()
                            == Some(sub)
                    });
                    let score = if same_subnet {
                        0
                    } else if c.is_own_device {
                        1
                    } else {
                        2
                    };
                    (score, c)
                })
                .collect();

            candidates.sort_by_key(|(score, _)| *score);

            let payload = serde_json::json!({
                "mac_address": mac_address,
                "port": port.unwrap_or(9),
            });
            let payload_hex = hex::encode(payload.to_string().as_bytes());

            for (_, peer) in candidates.into_iter().take(3) {
                let msg = serde_json::json!({
                    "type": "RELAY_CONTROL",
                    "session_id": format!("wol_ctl:{}", uuid::Uuid::new_v4()),
                    "target_device_id": peer.device_id,
                    "from_device_id": my_device_id,
                    "payload_json": payload_hex,
                });
                if tx.send(msg.to_string()).is_ok() {
                    relayed_names.push(peer.custom_name.unwrap_or(peer.alias_name));
                }
            }
        }
    }

    if relayed_names.is_empty() {
        Ok("LAN Magic Packet broadcast sent locally.".to_string())
    } else {
        Ok(format!(
            "LAN Magic Packet sent locally & relayed via: {}",
            relayed_names.join(", ")
        ))
    }
}

#[tauri::command]
pub async fn start_host_audio_loopback(app: AppHandle) -> Result<(), String> {
    crate::remote_audio::start_host_audio_loopback(app)
}

#[tauri::command]
pub async fn stop_host_audio_loopback() -> Result<(), String> {
    crate::remote_audio::stop_host_audio_loopback();
    Ok(())
}

#[tauri::command]
pub async fn start_second_screen_server(
    native_capture: Option<bool>,
    monitor_index: Option<i32>,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::network::second_screen::SecondScreenInfo, String> {
    crate::network::second_screen::start_second_screen_server(
        state.second_screen.clone(),
        native_capture.unwrap_or(false),
        monitor_index.unwrap_or(0),
    )
    .await
}

#[tauri::command]
pub async fn set_second_screen_source(
    native_capture: bool,
    monitor_index: Option<i32>,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .second_screen
        .set_native_capture(native_capture, monitor_index);
    Ok(())
}

#[tauri::command]
pub async fn stop_second_screen_server(
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state.second_screen.stop();
    Ok(())
}

#[tauri::command]
pub async fn push_second_screen_frame(
    frame_base64: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state.second_screen.push_frame_b64(&frame_base64);
    Ok(())
}

#[tauri::command]
pub async fn record_activity_tick(
    active_features: Vec<String>,
    seconds: u64,
    state: State<'_, Arc<AppState>>,
) -> Result<u64, String> {
    let mut features = active_features;
    let second_screen_on = state
        .second_screen
        .active_flag
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|f| f.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(false);
    if second_screen_on && !features.iter().any(|f| f == "second_screen") {
        features.push("second_screen".to_string());
    }
    state
        .db
        .add_activity_usage_seconds(&features, seconds.min(60))
}

#[tauri::command]
pub async fn open_system_display_settings() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/c", "start", "ms-settings:display"])
            .spawn()
            .map_err(|e| format!("Failed to open Display Settings: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("/System/Library/PreferencePanes/Displays.prefPane")
            .spawn()
            .map_err(|e| format!("Failed to open Display Settings: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn start_native_screen_capture(app: AppHandle, window: tauri::WebviewWindow) -> Result<u64, String> {
    if window.label() != crate::host_window_guard::REMOTE_ENGINE_LABEL {
        return Err("Desktop capture belongs to the remote host engine. Wait for the engine to become ready.".into());
    }
    tokio::task::spawn_blocking(move || crate::remote_capture::start_native_screen_capture(app))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn stop_native_screen_capture(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != crate::host_window_guard::REMOTE_ENGINE_LABEL {
        return Ok(());
    }
    tokio::task::spawn_blocking(crate::remote_capture::stop_native_screen_capture).await.map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    reconcile_remote_host_window(&app);
    #[cfg(not(target_os = "windows"))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub async fn next_native_screen_frame(generation: u64, after: u32) -> tauri::ipc::Response {
    tauri::ipc::Response::new(crate::remote_capture::next_native_screen_frame(generation, after).await)
}

#[tauri::command]
pub async fn is_secure_desktop_active() -> Result<bool, String> {
    Ok(crate::win_service::is_winlogon_or_system_agent())
}

#[tauri::command]
pub async fn check_unattended_boot_service() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let out = std::process::Command::new("schtasks")
            .args(["/Query", "/TN", "RaydropUnattendedHost"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        return Ok(out.map(|o| o.status.success()).unwrap_or(false));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(false)
    }
}

#[tauri::command]
pub async fn install_unattended_boot_service() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_str = exe.to_string_lossy().replace('\'', "''");
        let task_cmd = format!(
            "/Create /TN \"RaydropUnattendedHost\" /TR \"\\\"{}\\\" --minimized\" /SC ONLOGON /RL HIGHEST /F",
            exe_str
        );
        let ps_cmd = format!(
            "Start-Process schtasks -ArgumentList '{}' -Verb RunAs -Wait",
            task_cmd.replace('\'', "''")
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
            .status()
            .map_err(|e| format!("Failed to elevate task scheduler: {e}"))?;
        if status.success() {
            Ok("Elevated Boot Service registered! Raydrop will auto-start with Admin/UIPI remote control privileges on logon.".to_string())
        } else {
            Err("Administrator permission was cancelled or failed.".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Unattended boot service registration is currently supported on Windows.".to_string())
    }
}

#[tauri::command]
pub async fn check_windows_service_status() -> Result<String, String> {
    Ok(crate::win_service::check_service_status())
}

#[tauri::command]
pub async fn install_windows_service() -> Result<String, String> {
    crate::win_service::install_service_elevated()
}

#[tauri::command]
pub async fn uninstall_windows_service() -> Result<String, String> {
    crate::win_service::uninstall_service_elevated()
}

#[tauri::command]
pub async fn get_system_telemetry() -> Result<crate::system_monitor::SystemTelemetry, String> {
    tokio::task::spawn_blocking(crate::system_monitor::collect_system_telemetry)
        .await
        .map_err(|e| format!("System telemetry task error: {e}"))
}

#[tauri::command]
pub async fn get_transfer_analytics(
    state: State<'_, Arc<AppState>>,
) -> Result<crate::db::storage::TransferAnalytics, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_transfer_analytics())
        .await
        .map_err(|e| format!("Transfer analytics task error: {e}"))?
}

#[tauri::command]
pub fn get_image_metadata(path: String) -> Result<crate::image_tools::ImageMeta, String> {
    crate::image_tools::get_image_metadata(&path)
}

#[tauri::command]
pub async fn convert_and_process_images(
    input_paths: Vec<String>,
    target_format: String,
    resize_width: Option<u32>,
    resize_height: Option<u32>,
    keep_aspect: bool,
    quality: Option<u8>,
    output_dir: Option<String>,
) -> Result<Vec<crate::image_tools::ConvertResult>, String> {
    tokio::task::spawn_blocking(move || {
        crate::image_tools::convert_and_process_images(
            input_paths,
            target_format,
            resize_width,
            resize_height,
            keep_aspect,
            quality,
            output_dir,
        )
    })
    .await
    .map_err(|e| format!("Image task error: {e}"))?
}

#[tauri::command]
pub async fn generate_mobile_icons_zip(
    input_path: String,
    platform: String,
    output_zip_path: Option<String>,
) -> Result<crate::image_tools::MobileIconZipResult, String> {
    tokio::task::spawn_blocking(move || {
        crate::image_tools::generate_mobile_icons_zip(input_path, platform, output_zip_path)
    })
    .await
    .map_err(|e| format!("Icon zip task error: {e}"))?
}

#[tauri::command]
pub async fn detect_document_engines() -> Result<crate::image_tools::DocumentEnginesInfo, String> {
    tokio::task::spawn_blocking(crate::image_tools::detect_document_engines)
        .await
        .map_err(|e| format!("Engine detection error: {e}"))
}

#[tauri::command]
pub async fn convert_documents(
    input_paths: Vec<String>,
    target_format: String,
    output_dir: Option<String>,
) -> Result<Vec<crate::image_tools::DocumentConvertResult>, String> {
    tokio::task::spawn_blocking(move || {
        crate::image_tools::convert_documents(input_paths, target_format, output_dir)
    })
    .await
    .map_err(|e| format!("Document convert task error: {e}"))?
}

// ── Media Player (Winamp Audio/Video + YouTube Music + Playlists) ──

#[tauri::command]
pub async fn media_search_ytmusic(
    query: String,
    filter: Option<String>,
) -> Result<Vec<crate::media_player::YtMusicSearchItem>, String> {
    crate::media_player::search_ytmusic(&query, filter.as_deref().unwrap_or("all")).await
}

#[tauri::command]
pub async fn media_resolve_stream(
    app: AppHandle,
    video_id: String,
    prefer_video: Option<bool>,
) -> Result<crate::media_player::ResolvedMediaStream, String> {
    crate::media_player::resolve_ytmusic_stream(
        Some(&app),
        &video_id,
        prefer_video.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn media_download_playable_fallback(
    app: AppHandle,
    video_id: String,
    prefer_video: Option<bool>,
) -> Result<crate::media_player::ResolvedMediaStream, String> {
    crate::media_player::download_playable_fallback(
        Some(&app),
        &video_id,
        prefer_video.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn media_download_ytmusic(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    video_id: String,
    title: Option<String>,
    format: String,
    output_dir: Option<String>,
) -> Result<crate::media_player::MediaDownloadResult, String> {
    let dir = match output_dir.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(d) => d,
        None => state
            .settings
            .lock()
            .map(|s| s.download_dir.clone())
            .map_err(|e| e.to_string())?,
    };
    crate::media_player::download_ytmusic_media(
        Some(&app),
        &video_id,
        title.as_deref(),
        &format,
        &dir,
    )
    .await
}

#[tauri::command]
pub fn media_get_state(
    state: State<'_, Arc<AppState>>,
) -> Result<crate::media_player::MediaPlayerState, String> {
    state
        .media_player
        .lock()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn media_sync_frontend_state(
    state: State<'_, Arc<AppState>>,
    player_state: crate::media_player::MediaPlayerState,
) -> Result<(), String> {
    let should_persist = {
        let mut guard = state.media_player.lock().map_err(|e| e.to_string())?;
        let old_ids: Vec<&str> = guard.queue.iter().map(|t| t.id.as_str()).collect();
        let new_ids: Vec<&str> = player_state.queue.iter().map(|t| t.id.as_str()).collect();
        let changed = old_ids != new_ids
            || guard.current_index != player_state.current_index
            || guard.shuffle != player_state.shuffle
            || guard.repeat_mode != player_state.repeat_mode
            || guard.muted != player_state.muted
            || guard.video_mode != player_state.video_mode
            || guard.active_playlist_id != player_state.active_playlist_id
            || (guard.volume - player_state.volume).abs() > 0.01;
        *guard = player_state.clone();
        changed
    };
    if should_persist {
        let mut snapshot = player_state;
        snapshot.is_playing = false;
        if let Ok(json) = serde_json::to_string(&snapshot) {
            let _ = state.db.set_setting("rayamp_persisted_state", &json);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn media_dispatch_command(
    app: AppHandle,
    action: String,
    payload: Option<serde_json::Value>,
) -> Result<(), String> {
    let _ = app.emit(
        "media_player_remote_action",
        serde_json::json!({
            "action": action,
            "payload": payload.unwrap_or(serde_json::Value::Null),
        }),
    );
    Ok(())
}

#[tauri::command]
pub fn media_list_playlists(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<crate::db::storage::MediaPlaylist>, String> {
    state.db.list_media_playlists()
}

#[tauri::command]
pub fn media_create_playlist(
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<crate::db::storage::MediaPlaylist, String> {
    state.db.create_media_playlist(&name)
}

#[tauri::command]
pub fn media_rename_playlist(
    state: State<'_, Arc<AppState>>,
    id: String,
    name: String,
) -> Result<(), String> {
    state.db.rename_media_playlist(&id, &name)
}

#[tauri::command]
pub fn media_delete_playlist(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.db.delete_media_playlist(&id)
}

#[tauri::command]
pub fn media_list_playlist_items(
    state: State<'_, Arc<AppState>>,
    playlist_id: String,
) -> Result<Vec<crate::db::storage::MediaPlaylistItem>, String> {
    state.db.list_media_playlist_items(&playlist_id)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn media_add_playlist_item(
    state: State<'_, Arc<AppState>>,
    playlist_id: String,
    source_type: String,
    title: String,
    artist: String,
    duration_secs: u64,
    uri_or_id: String,
    thumbnail_url: Option<String>,
    is_video: bool,
) -> Result<crate::db::storage::MediaPlaylistItem, String> {
    state.db.add_media_playlist_item(
        &playlist_id,
        &source_type,
        &title,
        &artist,
        duration_secs,
        &uri_or_id,
        thumbnail_url.as_deref(),
        is_video,
    )
}

#[tauri::command]
pub fn media_remove_playlist_item(
    state: State<'_, Arc<AppState>>,
    item_id: String,
) -> Result<(), String> {
    state.db.remove_media_playlist_item(&item_id)
}

#[tauri::command]
pub fn media_reorder_playlist_items(
    state: State<'_, Arc<AppState>>,
    playlist_id: String,
    item_ids: Vec<String>,
) -> Result<(), String> {
    state.db.reorder_media_playlist_items(&playlist_id, &item_ids)
}

// ── AI Agent, MCP Server & Telegram Bot Settings ──

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AiMcpRuntimeStatus {
    pub mcp: crate::mcp_server::McpServerRuntime,
    pub telegram: crate::telegram_bot::TelegramBotStatus,
}

#[tauri::command]
pub fn get_ai_mcp_config(
    state: State<'_, Arc<AppState>>,
) -> Result<crate::ai_agent::AiMcpConfig, String> {
    Ok(crate::ai_agent::load_ai_mcp_config(&state.db))
}

#[tauri::command]
pub fn save_ai_mcp_config(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    config: crate::ai_agent::AiMcpConfig,
) -> Result<crate::ai_agent::AiMcpConfig, String> {
    crate::ai_agent::save_ai_mcp_config(&state.db, &config)?;
    crate::mcp_server::restart_mcp_server(
        app.clone(),
        state.inner().clone(),
        config.mcp_enabled,
        config.mcp_port,
        config.mcp_auth_token.clone(),
    );
    crate::telegram_bot::restart_telegram_bot(app, state.inner().clone());
    Ok(config)
}

#[tauri::command]
pub fn get_ai_mcp_runtime_status(
    state: State<'_, Arc<AppState>>,
) -> Result<AiMcpRuntimeStatus, String> {
    let mcp = state
        .mcp_server
        .runtime
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let telegram = state
        .telegram_bot
        .status
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    Ok(AiMcpRuntimeStatus { mcp, telegram })
}

#[tauri::command]
pub async fn test_llm_connection_cmd(
    config: crate::ai_agent::AiMcpConfig,
) -> Result<String, String> {
    crate::ai_agent::test_llm_connection(&config).await
}

#[tauri::command]
pub async fn verify_telegram_token_cmd(token: String) -> Result<String, String> {
    crate::telegram_bot::verify_telegram_token(&token).await
}

// ── Video / Audio Media Converter (FFmpeg) ──

#[tauri::command]
pub async fn detect_media_converter_engine() -> Result<crate::media_converter::MediaEngineInfo, String> {
    Ok(crate::media_converter::detect_media_engine().await)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn convert_media_files(
    app: AppHandle,
    input_paths: Vec<String>,
    mode: String,
    target_format: String,
    quality_preset: String,
    resolution: String,
    audio_bitrate: String,
    output_dir: Option<String>,
) -> Result<Vec<crate::media_converter::MediaConvertResult>, String> {
    crate::media_converter::convert_media_files(
        &app,
        input_paths,
        mode,
        target_format,
        quality_preset,
        resolution,
        audio_bitrate,
        output_dir,
    )
    .await
}

fn cpe_guess_kind_and_mime(name: &str) -> (&'static str, &'static str) {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".png") {
        ("image", "image/png")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        ("image", "image/jpeg")
    } else if lower.ends_with(".webp") {
        ("image", "image/webp")
    } else if lower.ends_with(".gif") {
        ("image", "image/gif")
    } else if lower.ends_with(".bmp") {
        ("image", "image/bmp")
    } else if lower.ends_with(".mp4") {
        ("video", "video/mp4")
    } else if lower.ends_with(".webm") {
        ("video", "video/webm")
    } else if lower.ends_with(".mov") {
        ("video", "video/quicktime")
    } else if lower.ends_with(".mkv") {
        ("video", "video/x-matroska")
    } else if lower.ends_with(".avi") {
        ("video", "video/x-msvideo")
    } else if lower.ends_with(".pdf") {
        ("file", "application/pdf")
    } else if lower.ends_with(".zip") {
        ("file", "application/zip")
    } else {
        ("file", "application/octet-stream")
    }
}

#[cfg(target_os = "windows")]
fn read_windows_clipboard_first_file() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "user32")]
    extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn OpenClipboard(hwnd: isize) -> i32;
        fn GetClipboardData(format: u32) -> isize;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(hdrop: isize, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    }
    const CF_HDROP: u32 = 15;
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 || OpenClipboard(0) == 0 {
            return None;
        }
        let mut found: Option<std::path::PathBuf> = None;
        let hdrop = GetClipboardData(CF_HDROP);
        if hdrop != 0 {
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, std::ptr::null_mut(), 0);
            if count > 0 {
                let len = DragQueryFileW(hdrop, 0, std::ptr::null_mut(), 0);
                if len > 0 && len <= 4096 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    let copied = DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), len + 1);
                    if copied > 0 {
                        let p = std::path::PathBuf::from(std::ffi::OsString::from_wide(
                            &buf[..copied as usize],
                        ));
                        if p.is_file() {
                            found = Some(p);
                        }
                    }
                }
            }
        }
        CloseClipboard();
        found
    }
}

#[tauri::command]
pub async fn clipboard_read_rich() -> Result<serde_json::Value, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        #[cfg(target_os = "windows")]
        if let Some(file_path) = read_windows_clipboard_first_file() {
            let file_name = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let size_bytes = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
            let (kind, mime) = cpe_guess_kind_and_mime(&file_name);
            let mut data_url: Option<String> = None;
            if kind == "image" && size_bytes <= 20_000_000 {
                if let Ok(img) = image::open(&file_path) {
                    data_url = encode_dynamic_image_to_data_url(img);
                }
            }
            return Ok(serde_json::json!({
                "kind": kind,
                "file_path": file_path.to_string_lossy().to_string(),
                "file_name": file_name,
                "mime": mime,
                "size_bytes": size_bytes,
                "data_url": data_url,
            }));
        }

        let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?;
        if let Ok(img) = cb.get_image() {
            use image::ImageBuffer;
            let w = img.width as u32;
            let h = img.height as u32;
            if let Some(buf) =
                ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, img.bytes.into_owned())
            {
                if let Some(data_url) =
                    encode_dynamic_image_to_data_url(image::DynamicImage::ImageRgba8(buf))
                {
                    return Ok(serde_json::json!({
                        "kind": "image",
                        "file_name": format!("clipboard_{w}x{h}.png"),
                        "mime": "image/png",
                        "size_bytes": data_url.len(),
                        "data_url": data_url,
                    }));
                }
            }
        }
        if let Ok(text) = cb.get_text() {
            return Ok(serde_json::json!({
                "kind": "text",
                "text": text,
            }));
        }
        return Ok(serde_json::json!({ "kind": "empty" }));
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Ok(serde_json::json!({ "kind": "empty" }))
}

#[tauri::command]
pub async fn clipboard_save_workspace_media(
    filename: String,
    base64_data: String,
) -> Result<serde_json::Value, String> {
    use base64::Engine as _;

    let clean_b64 = base64_data.split(',').last().unwrap_or(&base64_data).trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("Invalid base64 data: {e}"))?;
    let safe_name: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe_name = if safe_name.trim_matches('_').is_empty() {
        "media.bin".to_string()
    } else {
        safe_name
    };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let base_dir = directories::BaseDirs::new()
        .map(|b| b.data_local_dir().join("Raydrop").join("clipboard_workspace"))
        .unwrap_or_else(|| std::env::temp_dir().join("raydrop_clipboard_workspace"));
    std::fs::create_dir_all(&base_dir).map_err(|e| e.to_string())?;
    let out_path = base_dir.join(format!("{ts}_{safe_name}"));
    std::fs::write(&out_path, &bytes).map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "local_path": out_path.to_string_lossy().to_string(),
        "size_bytes": bytes.len(),
    }))
}

#[tauri::command]
pub async fn clipboard_read_file_base64(
    file_path: String,
    max_bytes: Option<u64>,
) -> Result<serde_json::Value, String> {
    use base64::Engine as _;

    let p = std::path::PathBuf::from(&file_path);
    let meta = std::fs::metadata(&p).map_err(|e| format!("File not found: {e}"))?;
    let limit = max_bytes.unwrap_or(20 * 1024 * 1024);
    if meta.len() > limit {
        return Err(format!(
            "File terlalu besar ({:.1} MB, maks {:.1} MB untuk workspace sync).",
            meta.len() as f64 / (1024.0 * 1024.0),
            limit as f64 / (1024.0 * 1024.0)
        ));
    }
    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
    let file_name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let (kind, mime) = cpe_guess_kind_and_mime(&file_name);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);

    Ok(serde_json::json!({
        "file_name": file_name,
        "kind": kind,
        "mime": mime,
        "size_bytes": bytes.len(),
        "base64": b64,
    }))
}

#[tauri::command]
pub async fn clipboard_download_to_downloads(
    filename: String,
    local_path: Option<String>,
    base64_data: Option<String>,
) -> Result<String, String> {
    use base64::Engine as _;

    let bytes = if let Some(lp) = local_path.filter(|s| !s.trim().is_empty()) {
        std::fs::read(&lp).map_err(|e| format!("Failed to read source file: {e}"))?
    } else if let Some(b64) = base64_data.filter(|s| !s.trim().is_empty()) {
        let clean = b64.split(',').last().unwrap_or(&b64).trim();
        base64::engine::general_purpose::STANDARD
            .decode(clean)
            .map_err(|e| format!("Invalid base64: {e}"))?
    } else {
        return Err("No file data available to download.".to_string());
    };

    let dl_dir = directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|d| d.join("RAYDROP")))
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;

    let safe_name: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe_name = if safe_name.trim().is_empty() {
        "raydrop_clipboard_item".to_string()
    } else {
        safe_name
    };
    let mut target = dl_dir.join(&safe_name);
    if target.exists() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        target = dl_dir.join(format!("{ts}_{safe_name}"));
    }
    std::fs::write(&target, &bytes).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn clipboard_copy_file_to_os(file_path: String) -> Result<(), String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let (kind, _) = cpe_guess_kind_and_mime(&file_path);
        if kind == "image" {
            if let Ok(img) = image::open(&file_path) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let img_data = arboard::ImageData {
                        width: w as usize,
                        height: h as usize,
                        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                    };
                    if cb.set_image(img_data).is_ok() {
                        return Ok(());
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        #[repr(C)]
        struct DropFiles {
            p_files: u32,
            pt_x: i32,
            pt_y: i32,
            f_nc: i32,
            f_wide: i32,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> isize;
            fn GlobalLock(h_mem: isize) -> *mut u8;
            fn GlobalUnlock(h_mem: isize) -> i32;
            fn GlobalFree(h_mem: isize) -> isize;
        }
        #[link(name = "user32")]
        extern "system" {
            fn OpenClipboard(hwnd: isize) -> i32;
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(u_format: u32, h_mem: isize) -> isize;
            fn CloseClipboard() -> i32;
        }
        const CF_HDROP: u32 = 15;
        const GMEM_MOVEABLE: u32 = 0x0002;
        const GMEM_ZEROINIT: u32 = 0x0040;

        let wide: Vec<u16> = std::ffi::OsStr::new(&file_path)
            .encode_wide()
            .chain([0u16, 0u16])
            .collect();
        let header_size = std::mem::size_of::<DropFiles>();
        let total_bytes = header_size + wide.len() * 2;
        unsafe {
            let h_mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
            if h_mem == 0 {
                return Err("GlobalAlloc failed".to_string());
            }
            let ptr = GlobalLock(h_mem);
            if ptr.is_null() {
                GlobalFree(h_mem);
                return Err("GlobalLock failed".to_string());
            }
            let df = DropFiles {
                p_files: header_size as u32,
                pt_x: 0,
                pt_y: 0,
                f_nc: 0,
                f_wide: 1,
            };
            std::ptr::copy_nonoverlapping(&df as *const DropFiles as *const u8, ptr, header_size);
            std::ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                ptr.add(header_size),
                wide.len() * 2,
            );
            GlobalUnlock(h_mem);
            if OpenClipboard(0) == 0 {
                GlobalFree(h_mem);
                return Err("OpenClipboard failed".to_string());
            }
            EmptyClipboard();
            if SetClipboardData(CF_HDROP, h_mem) == 0 {
                CloseClipboard();
                GlobalFree(h_mem);
                return Err("SetClipboardData failed".to_string());
            }
            CloseClipboard();
        }
        return Ok(());
    }
    #[cfg(all(not(target_os = "windows"), not(any(target_os = "android", target_os = "ios"))))]
    return write_clipboard_content(&file_path);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = file_path;
        Ok(())
    }
}

#[tauri::command]
pub async fn tts_speak_indonesian(text: String) -> Result<String, String> {
    use base64::Engine as _;

    let clean = text.trim();
    if clean.is_empty() {
        return Err("Empty text".to_string());
    }

    // Split into <= 180 char chunks on word boundaries for Google TTS endpoint
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in clean.split_whitespace() {
        if current.len() + word.len() + 1 > 175 && !current.is_empty() {
            chunks.push(current.trim().to_string());
            current.clear();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let mut mp3_bytes: Vec<u8> = Vec::new();
    for (idx, chunk) in chunks.into_iter().take(4).enumerate() {
        let idx_str = idx.to_string();
        let resp = client
            .get("https://translate.google.com/translate_tts")
            .query(&[
                ("ie", "UTF-8"),
                ("tl", "id"),
                ("client", "tw-ob"),
                ("idx", idx_str.as_str()),
                ("q", chunk.as_str()),
            ])
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
            )
            .header("Referer", "https://translate.google.com/")
            .send()
            .await
            .map_err(|e| format!("TTS request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("TTS HTTP {}", resp.status()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        mp3_bytes.extend_from_slice(&bytes);
    }

    if mp3_bytes.is_empty() {
        return Err("Empty TTS audio".to_string());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&mp3_bytes);
    Ok(format!("data:audio/mpeg;base64,{b64}"))
}

