use crate::db::storage::now_unix_secs;
use crate::network::nat::{discover_wan_reflexive_address, execute_udp_hole_punch};
use crate::state::{AppState, WanCandidateResponse};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, Arc};
use std::time::Duration;
use crate::runtime::{AppHandle, Emitter};
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{info, warn};

pub fn start_signaling_daemon(app: AppHandle, state: Arc<AppState>) {
    crate::runtime::spawn(async move {
        loop {
            if !state.is_discoverable() {
                if state.signaling_connected.swap(false, Ordering::Relaxed) {
                    let _ = app.emit("signaling_status_changed", false);
                }
                *state.signaling_tx.lock().unwrap() = None;
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }

            let (sig_url, stun_addr, alias_name, auth_token) = {
                let s = state.settings.lock().unwrap();
                (
                    s.signaling_url.clone(),
                    s.stun_addr.clone(),
                    s.alias_name.clone(),
                    s.auth_token.clone(),
                )
            };

            if sig_url.trim().is_empty() {
                state.signaling_connected.store(false, Ordering::Relaxed);
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }

            // Refresh our public WAN candidate via STUN before registering
            if let Some(reflexive) =
                discover_wan_reflexive_address(state.listen_port, &stun_addr).await
            {
                *state.wan_reflexive_addr.lock().unwrap() = Some(reflexive);
            }

            match connect_async(&sig_url).await {
                Ok((ws_stream, _)) => {
                    info!("Connected to WAN signaling server: {sig_url}");
                    state.signaling_connected.store(true, Ordering::Relaxed);
                    let _ = app.emit("signaling_status_changed", true);

                    // Re-emit status after brief delay to ensure frontend webview catches it even on cold boot
                    let app_delayed = app.clone();
                    crate::runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                        let _ = app_delayed.emit("signaling_status_changed", true);
                    });

                    let (mut ws_tx, mut ws_rx) = ws_stream.split();
                    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
                    *state.signaling_tx.lock().unwrap() = Some(tx.clone());

                    // Send authenticated REGISTER message
                    let ts = now_unix_secs();
                    let sign_payload =
                        format!("RAYDROP_REGISTER:{}:{ts}", state.identity.device_id);
                    let sig = state.identity.sign_message(sign_payload.as_bytes());

                    let local_mac = crate::commands::get_local_mac_address(&state.local_ip);
                    let reg_msg = json!({
                        "type": "REGISTER",
                        "device_id": state.identity.device_id,
                        "alias_name": alias_name,
                        "ed25519_pubkey": state.identity.public_hex(),
                        "timestamp": ts,
                        "signature": sig,
                        "auth_token": auth_token,
                        "mac_address": local_mac,
                        "app_version": env!("CARGO_PKG_VERSION")
                    })
                    .to_string();
                    let _ = tx.send(reg_msg);

                    // Query online status of all saved contacts
                    if let Ok(contacts) = state.db.list_contacts() {
                        for c in contacts {
                            let lookup = json!({
                                "type": "PEER_LOOKUP",
                                "target_device_id": c.device_id
                            })
                            .to_string();
                            let _ = tx.send(lookup);
                        }
                    }

                    let writer = tokio::spawn(async move {
                        let mut ping_interval = tokio::time::interval(Duration::from_secs(15));
                        ping_interval.tick().await;

                        loop {
                            tokio::select! {
                                outbound_opt = rx.recv() => {
                                    match outbound_opt {
                                        Some(outbound) => {
                                            if ws_tx.send(Message::Text(outbound)).await.is_err() {
                                                break;
                                            }
                                        }
                                        None => {
                                            let _ = ws_tx.send(Message::Close(None)).await;
                                            break;
                                        }
                                    }
                                }
                                _ = ping_interval.tick() => {
                                    // Send keepalive ping to maintain NAT state tables and firewall tunnels open indefinitely
                                    if ws_tx.send(Message::Ping(vec![0x52, 0x41, 0x59, 0x44])).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                    });

                    let mut last_rx_at = std::time::Instant::now();
                    loop {
                        if !state.is_discoverable() {
                            info!("Discoverability disabled (Hidden/Offline) — disconnecting signaling");
                            break;
                        }
                        // Dead Peer Detection: If no message, ping, or pong is received within 45s,
                        // assume intermediate NAT/firewall dropped the silent TCP socket and force reconnect
                        let next_frame = tokio::time::timeout(Duration::from_millis(1000), ws_rx.next()).await;
                        match next_frame {
                            Ok(Some(Ok(msg))) => {
                                last_rx_at = std::time::Instant::now();
                                match msg {
                                    Message::Text(text) => {
                                        handle_signaling_message(&app, &state, &text).await;
                                    }
                                    Message::Ping(_) | Message::Pong(_) => {
                                        // Heartbeat alive!
                                    }
                                    Message::Close(_) => {
                                        info!("Signaling WebSocket closed by server");
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                            Ok(Some(Err(e))) => {
                                warn!("Signaling WebSocket connection error: {e}");
                                break;
                            }
                            Ok(None) => {
                                info!("Signaling WebSocket stream ended");
                                break;
                            }
                            Err(_) => {
                                if last_rx_at.elapsed() >= Duration::from_secs(25) {
                                    warn!("Signaling WebSocket idle heartbeat timeout (25s) — forcing reconnect");
                                    break;
                                }
                            }
                        }
                    }

                    writer.abort();
                    state.signaling_connected.store(false, Ordering::Relaxed);
                    *state.signaling_tx.lock().unwrap() = None;
                    let _ = app.emit("signaling_status_changed", false);
                }
                Err(e) => {
                    warn!("Signaling connection failed ({sig_url}): {e}");
                    state.signaling_connected.store(false, Ordering::Relaxed);
                    let _ = app.emit("signaling_status_changed", false);
                }
            }

            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

async fn handle_signaling_message(app: &AppHandle, state: &Arc<AppState>, text: &str) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(msg_type) = val.get("type").and_then(|v| v.as_str()) else {
        return;
    };

    match msg_type {
        "REGISTER_OK" => {
            crate::commands::flush_all_pending_outbox(state);
        }
        "CLOUD_STATE_CHANGED" => {
            let _ = app.emit("cloud_state_changed", ());
            crate::commands::probe_queued_transfer_peers_presence(state);
        }
        "PEER_STATUS" => {
            if let (Some(device_id), Some(is_online)) = (
                val.get("device_id").and_then(|v| v.as_str()),
                val.get("is_online").and_then(|v| v.as_bool()),
            ) {
                let _ = state.db.update_contact_online(device_id, is_online);
                if let Some(new_alias) = val.get("alias_name").and_then(|v| v.as_str()) {
                    let clean = new_alias.trim();
                    if !clean.is_empty() {
                        let _ = state.db.update_contact_alias(device_id, clean);
                    }
                }
                let _ = app.emit("contacts_updated", ());
                if is_online {
                    crate::commands::flush_pending_for_peer(app, state, device_id);
                }
            }
        }
        "CONNECT_INTENT" => {
            if !state.is_discoverable() {
                return;
            }
            let session_id = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let from_device_id = val
                .get("from_device_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let peer_wan = val
                .get("wan_candidate")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let mut my_wan = state.wan_reflexive_addr.lock().unwrap().clone();
            if my_wan.is_none() {
                let port = state.listen_port;
                let s_addr = state.settings.lock().unwrap().stun_addr.clone();
                if let Some(refl) = discover_wan_reflexive_address(port, &s_addr).await {
                    *state.wan_reflexive_addr.lock().unwrap() = Some(refl.clone());
                    my_wan = Some(refl);
                }
            }

            if let Some(ref peer_wan_addr) = peer_wan {
                let port = state.listen_port;
                let sid = session_id.clone();
                execute_udp_hole_punch(port, peer_wan_addr, &sid).await;
            }

            let my_lan = crate::network::transport::collect_all_lan_addresses(state.listen_port);

            if let Some(tx) = state.signaling_tx.lock().unwrap().as_ref() {
                let answer = json!({
                    "type": "CANDIDATE_ANSWER",
                    "session_id": session_id,
                    "from_device_id": state.identity.device_id,
                    "from_ed25519_pubkey": state.identity.public_hex(),
                    "target_device_id": from_device_id,
                    "lan_candidates": my_lan,
                    "wan_candidate": my_wan
                })
                .to_string();
                let _ = tx.send(answer);
            }
        }
        "CANDIDATE_ANSWER" => {
            let session_id = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let lan_candidates: Vec<String> = val
                .get("lan_candidates")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let wan_candidate = val
                .get("wan_candidate")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let peer_ed25519_pubkey = val
                .get("from_ed25519_pubkey")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();

            if let Some(ref peer_wan_addr) = wan_candidate {
                let port = state.listen_port;
                let addr = peer_wan_addr.clone();
                let sid = session_id.clone();
                tokio::spawn(async move {
                    execute_udp_hole_punch(port, &addr, &sid).await;
                });
            }

            if let Some(waiter) = state
                .pending_wan_candidates
                .lock()
                .unwrap()
                .remove(&session_id)
            {
                let _ = waiter.send(WanCandidateResponse {
                    lan_candidates,
                    wan_candidate,
                    peer_ed25519_pubkey,
                });
            }
        }
        "RELAY_CONTROL" => {
            let session_id = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let from_device_id = val
                .get("from_device_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let payload_json = val
                .get("payload_json")
                .and_then(|v| v.as_str())
                .unwrap_or_default();

            if session_id.is_empty() || from_device_id.is_empty() {
                return;
            }

            // Peer Alias Update Broadcast Handler
            if session_id.starts_with("alias_ctl:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(ctl_val) = serde_json::from_slice::<Value>(&bytes) {
                        if let Some(new_alias) = ctl_val.get("alias_name").and_then(|v| v.as_str()) {
                            let clean = new_alias.trim();
                            if !clean.is_empty() {
                                let _ = state.db.update_contact_alias(&from_device_id, clean);
                                let _ = app.emit("contacts_updated", ());
                                let _ = app.emit("lan_contacts_updated", ());
                            }
                        }
                    }
                }
                return;
            }

            // LAN Peer Wake-on-LAN Relay Handler (allows any non-blocked contact to wake a PC on this LAN)
            if session_id.starts_with("wol_ctl:") {
                let is_allowed_sender = state
                    .db
                    .list_contacts()
                    .map(|list| {
                        list.into_iter()
                            .any(|c| c.device_id == from_device_id && c.trust_level != "blocked")
                    })
                    .unwrap_or(false);
                if is_allowed_sender {
                    if let Ok(bytes) = hex::decode(payload_json) {
                        if let Ok(ctl_val) = serde_json::from_slice::<Value>(&bytes) {
                            let mac = ctl_val
                                .get("mac_address")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let port = ctl_val.get("port").and_then(|v| v.as_u64()).map(|p| p as u16);
                            if !mac.is_empty() {
                                info!("Executing LAN WoL relay for MAC {} requested by {}", mac, from_device_id);
                                tokio::spawn(async move {
                                    let _ = crate::commands::send_wake_on_lan(mac, None, port).await;
                                });
                            }
                        }
                    }
                }
                return;
            }

            // Direct Mesh Virtual LAN Approval & Sync Handler
            if session_id.starts_with("mesh_ctl:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(ctl_val) = serde_json::from_slice::<Value>(&bytes) {
                        let ctl_type = ctl_val.get("control_type").and_then(|v| v.as_str()).unwrap_or("");
                        let from_alias = ctl_val
                            .get("from_alias")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Raydrop Peer")
                            .to_string();
                        match ctl_type {
                            "MESH_REQUEST" => {
                                let _ = state.db.set_contact_mesh_status(&from_device_id, "pending_in");
                                let _ = app.emit("contacts_updated", ());
                                let _ = app.emit(
                                    "mesh_request_received",
                                    serde_json::json!({
                                        "device_id": from_device_id,
                                        "alias_name": from_alias,
                                    }),
                                );
                                crate::network::transport::notify_os(
                                    app,
                                    "Direct Mesh LAN Request",
                                    &format!("{} wants to connect via Raydrop Direct Mesh (Virtual LAN).", from_alias),
                                );
                            }
                            "MESH_APPROVE" => {
                                let _ = state.db.set_contact_mesh_status(&from_device_id, "approved");
                                let _ = app.emit("contacts_updated", ());
                                let st = state.clone();
                                let pid = from_device_id.clone();
                                crate::runtime::spawn(async move {
                                    let _ = crate::network::transport::warm_direct_mesh_peer(&st, &pid).await;
                                });
                            }
                            "MESH_REVOKE" => {
                                let _ = state.db.set_contact_mesh_status(&from_device_id, "none");
                                state.mesh_connections.lock().unwrap().remove(&from_device_id);
                                let _ = app.emit("contacts_updated", ());
                            }
                            _ => {}
                        }
                    }
                }
                return;
            }

            // Transfer Control WAN Relay Handler (2-way Cancel, Pause, Resume sync)
            if session_id.starts_with("transfer_ctl:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(ctl_val) = serde_json::from_slice::<Value>(&bytes) {
                        let ctl_type = ctl_val.get("control_type").and_then(|v| v.as_str()).unwrap_or("");
                        let sid = ctl_val.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
                        let reason = ctl_val.get("reason").and_then(|v| v.as_str()).map(|s| s.to_string());
                        if !sid.is_empty() {
                            match ctl_type {
                                "TRANSFER_CANCEL" => {
                                    if let Some(flag) = state.active_cancellations.lock().unwrap().get(sid) {
                                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    if let Ok(Some(mut rec)) = state.db.get_transfer(sid) {
                                        if rec.status != "completed" && rec.status != "cancelled" {
                                            rec.status = "cancelled".to_string();
                                            rec.error_reason = Some(reason.unwrap_or_else(|| {
                                                if rec.direction == "incoming" {
                                                    "Cancelled by sender".to_string()
                                                } else {
                                                    "Cancelled by receiver".to_string()
                                                }
                                            }));
                                            let _ = state.db.upsert_transfer(&rec);
                                            let _ = app.emit("transfer_state_changed", &rec);
                                        }
                                    }
                                }
                                "TRANSFER_FAILED" => {
                                    if let Some(flag) = state.active_cancellations.lock().unwrap().get(sid) {
                                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    if let Ok(Some(mut rec)) = state.db.get_transfer(sid) {
                                        if rec.status != "completed" && rec.status != "cancelled" {
                                            rec.status = "failed".to_string();
                                            rec.error_reason = Some(
                                                reason.unwrap_or_else(|| "Transfer failed on remote peer".to_string()),
                                            );
                                            let _ = state.db.upsert_transfer(&rec);
                                            let _ = app.emit("transfer_state_changed", &rec);
                                        }
                                    }
                                }
                                "TRANSFER_PAUSE" => {
                                    if let Some(flag) = state.active_cancellations.lock().unwrap().get(sid) {
                                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    if let Ok(Some(mut rec)) = state.db.get_transfer(sid) {
                                        if rec.status == "in_progress" {
                                            rec.status = "paused".to_string();
                                            let _ = state.db.upsert_transfer(&rec);
                                            let _ = app.emit("transfer_state_changed", &rec);
                                        }
                                    }
                                }
                                "TRANSFER_RESUME" => {
                                    if let Ok(Some(rec)) = state.db.get_transfer(sid) {
                                        if rec.direction == "outgoing"
                                            && (rec.status == "paused" || rec.status == "failed")
                                        {
                                            let app_c = app.clone();
                                            let state_c = state.clone();
                                            let sid_owned = sid.to_string();
                                            crate::runtime::spawn(async move {
                                                let _ = crate::network::transport::resume_peer_transfer(
                                                    app_c,
                                                    state_c,
                                                    sid_owned,
                                                )
                                                .await;
                                            });
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                return;
            }

            // Group Control WAN Relay Handler (Invite, update, remove, leave)
            if session_id.starts_with("grp_ctl:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(ctl_val) = serde_json::from_slice::<Value>(&bytes) {
                        let ctl_type = ctl_val.get("control_type").and_then(|v| v.as_str()).unwrap_or("");
                        if ctl_type == "GROUP_INVITE" || ctl_type == "GROUP_UPDATE" || ctl_type == "GROUP_MEMBER_LEFT" {
                            if let Some(group_val) = ctl_val.get("group") {
                                if let Ok(group) = serde_json::from_value::<crate::db::storage::ChatGroup>(group_val.clone()) {
                                    let _ = state.db.upsert_chat_group(&group);
                                    let _ = app.emit("chat_group_updated", &group);
                                }
                            }
                        } else if ctl_type == "GROUP_MEMBER_REMOVED" {
                            let gid = ctl_val.get("group_id").and_then(|v| v.as_str()).unwrap_or("");
                            let target = ctl_val.get("target_device_id").and_then(|v| v.as_str()).unwrap_or("");
                            if target == state.identity.device_id {
                                let _ = state.db.delete_chat_group(gid);
                                let _ = app.emit("chat_group_removed", gid);
                            }
                        }
                    }
                }
                return;
            }

            // Real-time P2P Chat Packet Handler (Zero Server DB, E2EE Relay / Direct)
            if session_id.starts_with("chat:") {
                if let Ok(Some(contact)) = state.db.get_contact(&from_device_id) {
                    if contact.trust_level == "blocked" {
                        warn!("Dropped chat packet from blocked peer: {from_device_id}");
                        return;
                    }
                }

                let bytes = match hex::decode(payload_json) {
                    Ok(b) => b,
                    Err(_) => return,
                };
                let payload_str = match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let Ok(chat_val) = serde_json::from_str::<Value>(&payload_str) else {
                    return;
                };

                let msg_id = chat_val
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_else(|| session_id.trim_start_matches("chat:"))
                    .to_string();
                let content = chat_val
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let msg_type = chat_val
                    .get("msg_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("text")
                    .to_string();
                let transfer_session_id = chat_val
                    .get("transfer_session_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let files_json = chat_val
                    .get("files_json")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let created_at = chat_val
                    .get("created_at")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(now_unix_secs);

                let from_alias = chat_val
                    .get("from_alias")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");

                let maybe_group_id = chat_val.get("group_id").and_then(|v| v.as_str());
                let peer_id = if let Some(gid) = maybe_group_id {
                    gid.to_string()
                } else {
                    from_device_id.clone()
                };

                let chat_msg = crate::db::storage::ChatMessage {
                    id: msg_id.clone(),
                    peer_device_id: peer_id,
                    direction: "incoming".to_string(),
                    content,
                    msg_type,
                    transfer_session_id,
                    files_json,
                    is_read: false,
                    created_at,
                    sender_device_id: Some(from_device_id.clone()),
                    sender_alias: Some(from_alias.to_string()),
                    delivery_status: None,
                };

                let from_alias = chat_val
                    .get("from_alias")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let avatar_data = chat_val
                    .get("from_avatar_data")
                    .and_then(|v| v.as_str());
                let avatar_hash = chat_val
                    .get("from_avatar_hash")
                    .and_then(|v| v.as_str());
                if let Some(exp) = chat_val.get("from_rank_exp").and_then(|v| v.as_u64()) {
                    let _ = state.db.update_contact_rank_exp(&from_device_id, exp);
                }

                if let Some(av_data) = avatar_data {
                    let _ = crate::commands::save_peer_avatar_internal(
                        app,
                        state,
                        &from_device_id,
                        av_data,
                        avatar_hash,
                    );
                }

                let is_new = match state.db.insert_chat_message_if_new(&chat_msg) {
                    Ok(is_new) => is_new,
                    Err(error) => {
                        tracing::warn!("Failed to persist incoming chat: {}", error);
                        return;
                    }
                };
                if is_new {
                    if let Ok(counts) = state.db.get_unread_chat_counts() {
                        let total: u32 = counts.values().sum();
                        #[cfg(feature = "desktop")]
                        crate::tray_badge::update_tray_unread_badge(app, total);
                    }

                    // Auto-contact if replied (two-way chat established)
                    if let Ok(has_outgoing) = state.db.has_outgoing_chat(&from_device_id) {
                        if has_outgoing {
                            crate::commands::auto_add_contact_from_chat(
                                state,
                                app,
                                &from_device_id,
                                Some(from_alias),
                            );
                        }
                    }

                    // Windows & OS notification banner (bottom-right, without opening/focusing main window)
                    crate::network::transport::show_incoming_chat_notification(app, state, &from_device_id, from_alias, &chat_msg);

                    if chat_msg.msg_type == "clipboard" {
                        crate::network::transport::process_incoming_clipboard_if_trusted(
                            app,
                            state,
                            &from_device_id,
                            &chat_msg.content,
                        );
                    }
                    let _ = app.emit("chat_message_received", &chat_msg);
                }

                // Send delivery ACK back to sender (queued on signal-server if sender went offline)
                if let Some(sig_tx) = state.signaling_tx.lock().unwrap().as_ref() {
                    let ack_payload = serde_json::json!({ "msg_id": msg_id }).to_string();
                    let ack_packet = serde_json::json!({
                        "type": "RELAY_CONTROL",
                        "session_id": format!("chat_ack:{}", msg_id),
                        "from_device_id": state.identity.device_id,
                        "target_device_id": from_device_id,
                        "payload_json": hex::encode(ack_payload.as_bytes()),
                    })
                    .to_string();
                    let _ = sig_tx.send(ack_packet);
                }
                return;
            }

            if session_id.starts_with("chat_ack:") {
                let mut ack_msg_id = session_id.trim_start_matches("chat_ack:").to_string();
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        if let Some(id_str) = val.get("msg_id").and_then(|v| v.as_str()) {
                            ack_msg_id = id_str.to_string();
                        }
                    }
                }
                if !ack_msg_id.is_empty() {
                    if let Ok(Some(peer_id)) = state.db.mark_chat_message_delivered(&ack_msg_id) {
                        let _ = app.emit(
                            "chat_delivery_updated",
                            serde_json::json!({
                                "id": ack_msg_id,
                                "peer_device_id": peer_id,
                                "delivery_status": "delivered"
                            }),
                        );
                    }
                }
                return;
            }

            if session_id.starts_with("chat_read:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        let room_id = val
                            .get("peer_id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| from_device_id.clone());
                        let msg_ids: Vec<String> = val
                            .get("msg_ids")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if state
                            .db
                            .mark_chat_messages_read_by_peer(&room_id, &msg_ids)
                            .is_ok()
                        {
                            let _ = app.emit(
                                "chat_read_updated",
                                serde_json::json!({
                                    "peer_device_id": room_id,
                                    "msg_ids": msg_ids
                                }),
                            );
                        }
                    }
                }
                return;
            }

            // Remote Folder Browser WAN Relay Handler (Request from client)
            if session_id.starts_with("fs:") {
                let req_id = session_id.trim_start_matches("fs:").to_string();
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(req_val) = serde_json::from_slice::<Value>(&bytes) {
                        let app_c = app.clone();
                        let state_c = state.clone();
                        let from_dev = from_device_id.clone();
                        let rid = req_id.clone();
                        crate::runtime::spawn(async move {
                            let resp = crate::remote_fs::handle_host_fs_request(&app_c, &state_c, req_val).await;
                            let resp_str = resp.to_string();
                            let hex_resp = hex::encode(resp_str.as_bytes());
                            if let Some(sig_tx) = state_c.signaling_tx.lock().unwrap().as_ref() {
                                let packet = serde_json::json!({
                                    "type": "RELAY_CONTROL",
                                    "session_id": format!("fs_resp:{}", rid),
                                    "from_device_id": state_c.identity.device_id,
                                    "target_device_id": from_dev,
                                    "payload_json": hex_resp
                                })
                                .to_string();
                                let _ = sig_tx.send(packet);
                            }
                        });
                    }
                }
                return;
            }

            // Remote Folder Browser WAN Relay Handler (Response to client)
            if session_id.starts_with("fs_resp:") {
                let req_id = session_id.trim_start_matches("fs_resp:").to_string();
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(resp_val) = serde_json::from_slice::<Value>(&bytes) {
                        let mut map = state.pending_fs_requests.lock().unwrap();
                        if let Some(tx) = map.remove(&req_id) {
                            let _ = tx.send(resp_val);
                        }
                    }
                }
                return;
            }

            // P2P Voice & Online Meeting Room Signaling Handler & Remote Desktop Signaling
            if session_id.starts_with("meeting:") || session_id.starts_with("remote:") || session_id.starts_with("llm_bridge:") || session_id.starts_with("devops_share:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(signal_val) = serde_json::from_slice::<Value>(&bytes) {
                        if handle_emergency_power_signal(&state, &from_device_id, &signal_val) {
                            return;
                        }
                        if crate::devops_share::handle_devops_share_signal(
                            &app,
                            &state,
                            &from_device_id,
                            &session_id,
                            &signal_val,
                        ) {
                            return;
                        }
                        if crate::llm_bridge::handle_llm_bridge_relay_signal(
                            &app,
                            &state,
                            &from_device_id,
                            &session_id,
                            &signal_val,
                        ) {
                            return;
                        }
                        crate::network::transport::emit_meeting_signal(&app, &from_device_id, &session_id, signal_val);
                    }
                }
                return;
            }

            // RayAmp Now-Playing Activity Broadcast (Discord-style)
            if session_id == "rayamp:activity" {
                if let Ok(bytes) = hex::decode(&payload_json) {
                    if let Ok(act_val) = serde_json::from_slice::<Value>(&bytes) {
                        let _ = app.emit(
                            "peer_rayamp_activity",
                            serde_json::json!({
                                "from_device_id": from_device_id,
                                "is_playing": act_val.get("is_playing").and_then(|v| v.as_bool()).unwrap_or(false),
                                "title": act_val.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                                "artist": act_val.get("artist").and_then(|v| v.as_str()).unwrap_or(""),
                                "source_type": act_val.get("source_type").and_then(|v| v.as_str()).unwrap_or("local"),
                            }),
                        );
                    }
                }
                return;
            }

            // Remote RayBot Chat Execution & Response Handler (Own Devices)
            if session_id.starts_with("raybot:") {
                if let Ok(bytes) = hex::decode(&payload_json) {
                    if let Ok(rb_val) = serde_json::from_slice::<Value>(&bytes) {
                        let kind = rb_val.get("kind").and_then(|v| v.as_str()).unwrap_or_default();
                        let req_id = rb_val
                            .get("req_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        if kind == "RAYBOT_REMOTE_REQ" && !req_id.is_empty() {
                            let app_clone = app.clone();
                            let state_clone = state.clone();
                            let from_id = from_device_id.clone();
                            let text = rb_val
                                .get("text")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let history = rb_val
                                .get("history")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let attachments: Vec<crate::ai_agent::RaybotAttachment> = rb_val
                                .get("attachments")
                                .cloned()
                                .and_then(|v| serde_json::from_value(v).ok())
                                .unwrap_or_default();
                            crate::runtime::spawn(async move {
                                let res = crate::ai_agent::execute_remote_raybot_prompt(
                                    &app_clone,
                                    &state_clone,
                                    text,
                                    history,
                                    attachments,
                                )
                                .await;
                                let resp_payload = match res {
                                    Ok((reply, atts)) => serde_json::json!({
                                        "kind": "RAYBOT_REMOTE_RES",
                                        "req_id": req_id,
                                        "ok": true,
                                        "reply": reply,
                                        "attachments": atts,
                                    }),
                                    Err(err) => serde_json::json!({
                                        "kind": "RAYBOT_REMOTE_RES",
                                        "req_id": req_id,
                                        "ok": false,
                                        "error": err,
                                    }),
                                };
                                let payload_hex = hex::encode(resp_payload.to_string().as_bytes());
                                let relay_msg = serde_json::json!({
                                    "type": "RELAY_CONTROL",
                                    "from_device_id": state_clone.identity.device_id,
                                    "target_device_id": from_id,
                                    "session_id": format!("raybot:{}", req_id),
                                    "payload_json": payload_hex,
                                });
                                if let Ok(guard) = state_clone.signaling_tx.lock() {
                                    if let Some(tx) = guard.as_ref() {
                                        let _ = tx.send(relay_msg.to_string());
                                    }
                                }
                            });
                        } else if (kind == "RAYBOT_REMOTE_PROJECTS_REQ"
                            || kind == "RAYBOT_REMOTE_SELECT_PROJECT_REQ")
                            && !req_id.is_empty()
                        {
                            let from_id = from_device_id.clone();
                            let res = if kind == "RAYBOT_REMOTE_SELECT_PROJECT_REQ" {
                                let name = rb_val
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                crate::project_workspace::select_active_project(&state.db, &name)
                                    .and_then(|_| {
                                        crate::project_workspace::get_projects_overview(&state.db)
                                    })
                            } else {
                                crate::project_workspace::get_projects_overview(&state.db)
                            };
                            let resp_payload = match res {
                                Ok(overview) => serde_json::json!({
                                    "kind": "RAYBOT_REMOTE_PROJECTS_RES",
                                    "req_id": req_id,
                                    "overview": overview,
                                }),
                                Err(err) => serde_json::json!({
                                    "kind": "RAYBOT_REMOTE_PROJECTS_RES",
                                    "req_id": req_id,
                                    "error": err,
                                }),
                            };
                            let payload_hex = hex::encode(resp_payload.to_string().as_bytes());
                            let relay_msg = serde_json::json!({
                                "type": "RELAY_CONTROL",
                                "from_device_id": state.identity.device_id,
                                "target_device_id": from_id,
                                "session_id": format!("raybot:{}", req_id),
                                "payload_json": payload_hex,
                            });
                            if let Ok(guard) = state.signaling_tx.lock() {
                                if let Some(tx) = guard.as_ref() {
                                    let _ = tx.send(relay_msg.to_string());
                                }
                            }
                        } else if kind == "RAYBOT_REMOTE_PROJECTS_RES" && !req_id.is_empty() {
                            if let Some(tx) = state
                                .pending_fs_requests
                                .lock()
                                .ok()
                                .and_then(|mut m| m.remove(&req_id))
                            {
                                let _ = tx.send(rb_val);
                            }
                        } else if kind == "RAYBOT_REMOTE_RES" && !req_id.is_empty() {
                            let sender_opt = state
                                .pending_raybot_remote
                                .lock()
                                .ok()
                                .and_then(|mut m| m.remove(&req_id));
                            if let Some(tx) = sender_opt {
                                let ok = rb_val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                                if ok {
                                    let reply = rb_val
                                        .get("reply")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let atts: Vec<crate::ai_agent::RaybotAttachment> = rb_val
                                        .get("attachments")
                                        .cloned()
                                        .and_then(|v| serde_json::from_value(v).ok())
                                        .unwrap_or_default();
                                    let _ = tx.send(Ok((reply, atts)));
                                } else {
                                    let err = rb_val
                                        .get("error")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("Remote RayBot error")
                                        .to_string();
                                    let _ = tx.send(Err(err));
                                }
                            }
                        }
                    }
                }
                return;
            }

            // Real-Time P2P Avatar Synchronization Handler (WAN Relay)
            if session_id.starts_with("avatar:") {
                if let Ok(bytes) = hex::decode(payload_json) {
                    if let Ok(av_val) = serde_json::from_slice::<Value>(&bytes) {
                        let pkt_type = av_val.get("type").and_then(|v| v.as_str()).unwrap_or_default();
                        if pkt_type == "AVATAR_UPDATE" {
                            let av_data = av_val.get("avatar_data").and_then(|v| v.as_str());
                            let av_hash = av_val.get("avatar_hash").and_then(|v| v.as_str());
                            if let Some(data) = av_data {
                                let _ = crate::commands::save_peer_avatar_internal(
                                    app,
                                    state,
                                    &from_device_id,
                                    data,
                                    av_hash,
                                );
                                let _ = app.emit("contacts_updated", ());
                            }
                        } else if pkt_type == "AVATAR_REQUEST" {
                            if let Some(my_b64) = crate::commands::get_my_avatar_internal() {
                                let my_hash = state.db.get_setting("avatar_hash").ok().flatten().unwrap_or_default();
                                crate::commands::send_avatar_update_to_peer(state, &from_device_id, &my_b64, &my_hash);
                            }
                        }
                    }
                }
                return;
            }

            let existing_tx = state
                .relay_streams
                .lock()
                .unwrap()
                .get(&session_id)
                .cloned();

            let tx = if let Some(tx) = existing_tx {
                tx
            } else if !payload_json.is_empty() && state.is_discoverable() {
                let (reader, writer) = crate::network::transport::create_ws_relay_stream(
                    state.clone(),
                    session_id.clone(),
                    from_device_id,
                );
                let app_c = app.clone();
                let state_c = state.clone();
                crate::runtime::spawn(async move {
                    let dummy_addr: std::net::SocketAddr = "0.0.0.0:0".parse().unwrap();
                    if let Err(e) = crate::network::transport::handle_incoming_stream(
                        app_c,
                        state_c,
                        reader,
                        writer,
                        dummy_addr,
                        "wan_p2p".to_string(),
                    )
                    .await
                    {
                        warn!("Incoming WSS relay stream error: {e}");
                    }
                });
                match state.relay_streams.lock().unwrap().get(&session_id).cloned() {
                    Some(t) => t,
                    None => return,
                }
            } else {
                return;
            };

            if payload_json.is_empty() {
                let _ = tx.send(Vec::new());
            } else if let Ok(bytes) = hex::decode(payload_json) {
                let _ = tx.send(bytes);
            }
        }
        "WEB_SHARE_REQ" => {
            let download_id = val
                .get("download_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let share_id = val
                .get("share_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let file_id = val
                .get("file_id")
                .and_then(|v| v.as_u64())
                .unwrap_or_default() as usize;

            let state_c = state.clone();
            let app_c = app.clone();
            crate::runtime::spawn(async move {
                crate::network::web_share::handle_relay_download_request(
                    app_c,
                    state_c,
                    download_id,
                    share_id,
                    file_id,
                )
                .await;
            });
        }
        _ => {}
    }
}

pub fn handle_emergency_power_signal(
    state: &Arc<AppState>,
    from_device_id: &str,
    payload: &Value,
) -> bool {
    if payload.get("type").and_then(|v| v.as_str()) != Some("remote_emergency_power") {
        return false;
    }

    let action = payload
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let pin = payload.get("pin").and_then(|v| v.as_str()).unwrap_or("").trim();

    if !matches!(action.as_str(), "restart" | "shutdown" | "sleep") {
        warn!("Rejected invalid emergency power action '{}' from {}", action, from_device_id);
        return true;
    }

    let is_own_device = state
        .db
        .get_contact(from_device_id)
        .ok()
        .flatten()
        .map(|c| c.is_own_device)
        .unwrap_or(false);

    if !is_own_device {
        warn!(
            "Rejected emergency power '{}' from non-own device {}",
            action, from_device_id
        );
        return true;
    }

    let expected_pin = state
        .db
        .get_setting("remote_desktop_pin")
        .ok()
        .flatten()
        .unwrap_or_default();

    if expected_pin.trim().is_empty() || pin != expected_pin.trim() {
        warn!(
            "Rejected emergency power '{}' from {} due to invalid PIN",
            action, from_device_id
        );
        return true;
    }

    info!(
        "Executing out-of-band emergency power '{}' requested by own device {}",
        action, from_device_id
    );
    #[cfg(feature = "desktop")]
    if let Err(e) = crate::remote_input::execute_power_action(&action) {
        warn!("Emergency power '{}' failed: {}", action, e);
    }
    true
}
