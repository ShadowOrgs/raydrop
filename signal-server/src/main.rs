use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, DefaultBodyLimit, Path, State,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
    routing::{delete, get, patch, post},
    Router,
};
use dashmap::DashMap;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{net::UdpSocket, sync::mpsc};
use tower_http::cors::CorsLayer;
use tracing::{info, warn};
use uuid::Uuid;

const MAX_HTTP_BODY_BYTES: usize = 64 * 1024; // 64 KB max JSON body
const MAX_WS_MESSAGE_BYTES: usize = 16 * 1024 * 1024; // 16 MB max WebSocket frame (supports vision & generated images)
const PEER_CHANNEL_CAPACITY: usize = 1024; // Bounded per-peer queue to buffer high-throughput E2EE relay stream frames
const AUTH_RATE_WINDOW_SECS: u64 = 300; // 5-minute window
const MAX_AUTH_ATTEMPTS_PER_WINDOW: u32 = 10; // Max 10 failed login/register attempts per 5 mins per IP
const AUTH_LOCKOUT_SECS: u64 = 600; // 10-minute temporary ban on brute-force
const MAX_WS_MSGS_PER_SEC: u32 = 2500; // Per-socket message flood limit (generous for high-throughput E2EE relay stream frames)

#[derive(Clone)]
struct RateLimitBucket {
    failures: u32,
    window_start: u64,
    locked_until: u64,
}

#[derive(Clone)]
struct ServerState {
    peers: Arc<DashMap<String, PeerSession>>,
    auth_limiter: Arc<DashMap<String, RateLimitBucket>>,
    db: Arc<Mutex<Connection>>,
    web_shares: Arc<DashMap<String, WebShareSession>>,
    pending_downloads: Arc<DashMap<String, mpsc::Sender<Result<axum::body::Bytes, String>>>>,
    pending_llm_requests: Arc<DashMap<String, tokio::sync::oneshot::Sender<(u16, serde_json::Value)>>>,
    uptime_pages: Arc<DashMap<String, serde_json::Value>>,
    active_rd_peers: Arc<DashMap<String, (String, String)>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebShareItem {
    pub id: usize,
    pub name: String,
    pub size_bytes: u64,
}

#[allow(dead_code)]
#[derive(Clone)]
struct WebShareSession {
    share_id: String,
    sender_device_id: String,
    sender_alias: String,
    files: Vec<WebShareItem>,
    total_bytes: u64,
    created_at: u64,
}

#[allow(dead_code)]
struct PeerSession {
    conn_id: Uuid,
    user_id: Option<String>,
    user_email: Option<String>,
    alias_name: String,
    ed25519_pubkey: String,
    tx: mpsc::Sender<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserProfile {
    pub id: String,
    pub email: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceNode {
    pub device_id: String,
    pub user_id: String,
    pub user_email: String,
    pub user_name: String,
    pub device_name: String,
    pub os_type: String,
    pub ed25519_pubkey: String,
    pub last_ip: Option<String>,
    pub is_online: bool,
    pub last_seen_at: u64,
    pub created_at: u64,
    #[serde(default)]
    pub app_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ContactWithDevices {
    pub user_id: String,
    pub email: String,
    pub name: String,
    pub trust_level: String,
    pub is_online: bool,
    pub devices: Vec<DeviceNode>,
}

#[derive(Debug, Deserialize)]
struct RegisterRequest {
    email: String,
    name: String,
    password: String,
    device_id: String,
    device_name: String,
    os_type: String,
    ed25519_pubkey: String,
}

#[derive(Debug, Deserialize)]
struct LoginRequest {
    email: String,
    password: String,
    device_id: String,
    device_name: String,
    os_type: String,
    ed25519_pubkey: String,
}

#[derive(Debug, Deserialize)]
struct RenameDeviceRequest {
    device_name: String,
}

#[derive(Debug, Deserialize)]
struct AddContactRequest {
    email: String,
    trust_level: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UpdateContactTrustRequest {
    email: String,
    trust_level: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type")]
enum SignalMessage {
    #[serde(rename = "REGISTER")]
    Register {
        device_id: String,
        alias_name: String,
        ed25519_pubkey: String,
        timestamp: u64,
        signature: String,
        auth_token: Option<String>,
        #[serde(default)]
        app_version: Option<String>,
    },
    #[serde(rename = "PEER_LOOKUP")]
    PeerLookup { target_device_id: String },
    #[serde(rename = "CONNECT_INTENT")]
    ConnectIntent {
        session_id: String,
        from_device_id: String,
        from_alias: String,
        from_ed25519_pubkey: String,
        target_device_id: String,
        lan_candidates: Vec<String>,
        wan_candidate: Option<String>,
    },
    #[serde(rename = "CANDIDATE_ANSWER")]
    CandidateAnswer {
        session_id: String,
        from_device_id: String,
        from_ed25519_pubkey: String,
        target_device_id: String,
        lan_candidates: Vec<String>,
        wan_candidate: Option<String>,
    },
    #[serde(rename = "RELAY_CONTROL")]
    RelayControl {
        session_id: String,
        from_device_id: String,
        target_device_id: String,
        payload_json: String,
    },
    #[serde(rename = "REGISTER_WEB_SHARE")]
    RegisterWebShare {
        share_id: String,
        sender_device_id: String,
        sender_alias: String,
        files: Vec<WebShareItem>,
        total_bytes: u64,
    },
    #[serde(rename = "UNREGISTER_WEB_SHARE")]
    UnregisterWebShare {
        share_id: String,
        sender_device_id: String,
    },
    #[serde(rename = "WEB_SHARE_CHUNK")]
    WebShareChunk {
        download_id: String,
        data_base64: String,
    },
    #[serde(rename = "WEB_SHARE_EOF")]
    WebShareEof {
        download_id: String,
    },
    #[serde(rename = "WEB_SHARE_ERROR")]
    WebShareError {
        download_id: String,
        error: String,
    },
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Extracts real client IP behind Traefik / reverse proxy (`X-Forwarded-For` / `X-Real-IP`)
fn extract_client_ip(headers: &HeaderMap, fallback_addr: SocketAddr) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first_ip) = xff.split(',').next() {
            let trimmed = first_ip.trim();
            if !trimmed.is_empty() && trimmed.len() <= 64 {
                return trimmed.to_string();
            }
        }
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let trimmed = xri.trim();
        if !trimmed.is_empty() && trimmed.len() <= 64 {
            return trimmed.to_string();
        }
    }
    fallback_addr.ip().to_string()
}

/// Checks if `client_ip` is currently rate-limited / locked out from auth endpoints.
fn check_auth_rate_limit(state: &ServerState, client_ip: &str) -> Result<(), u64> {
    let now = now_secs();
    if let Some(mut entry) = state.auth_limiter.get_mut(client_ip) {
        if entry.locked_until > now {
            return Err(entry.locked_until - now);
        }
        if now.saturating_sub(entry.window_start) > AUTH_RATE_WINDOW_SECS {
            entry.failures = 0;
            entry.window_start = now;
            entry.locked_until = 0;
        }
    }
    Ok(())
}

/// Records a failed auth attempt or rate-limited action for `client_ip`.
fn record_auth_failure(state: &ServerState, client_ip: &str) {
    let now = now_secs();
    let mut entry = state
        .auth_limiter
        .entry(client_ip.to_string())
        .or_insert(RateLimitBucket {
            failures: 0,
            window_start: now,
            locked_until: 0,
        });
    if now.saturating_sub(entry.window_start) > AUTH_RATE_WINDOW_SECS {
        entry.failures = 1;
        entry.window_start = now;
        entry.locked_until = 0;
    } else {
        entry.failures += 1;
        if entry.failures >= MAX_AUTH_ATTEMPTS_PER_WINDOW {
            entry.locked_until = now + AUTH_LOCKOUT_SECS;
            warn!(
                "SECURITY: IP {} locked out for {}s due to repeated auth failures",
                client_ip, AUTH_LOCKOUT_SECS
            );
        }
    }
}

fn clear_auth_failures(state: &ServerState, client_ip: &str) {
    state.auth_limiter.remove(client_ip);
}

/// Constant-time string comparison to prevent timing side-channel attacks on password hashes and tokens.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hash_password(password: &str, salt_hex: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"RAYDROP_AUTH_V2:");
    hasher.update(salt_hex.as_bytes());
    hasher.update(b":");
    hasher.update(password.as_bytes());
    // Perform 10,000 rounds of iterated BLAKE3 key stretching (compatible with existing DB hashes)
    let mut current = hasher.finalize();
    for _ in 0..10_000 {
        let mut h = blake3::Hasher::new();
        h.update(current.as_bytes());
        h.update(salt_hex.as_bytes());
        current = h.finalize();
    }
    current.to_hex().to_string()
}

fn generate_random_hex(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Verifies that `device_id` (`RAY-XXXX-XXXX-XXXX`) is mathematically derived from `ed25519_pubkey_hex`.
fn verify_device_id_matches_pubkey(device_id: &str, ed25519_pubkey_hex: &str) -> bool {
    let Ok(pub_bytes) = hex::decode(ed25519_pubkey_hex) else {
        return false;
    };
    let Ok(pub_arr): Result<[u8; 32], _> = pub_bytes.try_into() else {
        return false;
    };
    if VerifyingKey::from_bytes(&pub_arr).is_err() {
        return false;
    }
    let hash = blake3::hash(&pub_arr);
    let hex_hash = hash.to_hex().to_uppercase();
    let expected_id = format!(
        "RAY-{}-{}-{}",
        &hex_hash[0..4],
        &hex_hash[4..8],
        &hex_hash[8..12]
    );
    device_id == expected_id
}

fn init_database(db_path: &str) -> Connection {
    if let Some(parent) = std::path::Path::new(db_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(db_path)
        .or_else(|_| Connection::open("./signal.db"))
        .expect("Failed to open SQLite database");

    let _ = conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            email TEXT UNIQUE NOT NULL,
            name TEXT NOT NULL,
            password_salt TEXT NOT NULL,
            password_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sessions (
            token TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            device_id TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS devices (
            device_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            device_name TEXT NOT NULL,
            os_type TEXT NOT NULL,
            ed25519_pubkey TEXT NOT NULL,
            last_ip TEXT,
            last_seen_at INTEGER NOT NULL,
            created_at INTEGER NOT NULL,
            FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS user_contacts (
            owner_user_id TEXT NOT NULL,
            contact_user_id TEXT NOT NULL,
            trust_level TEXT NOT NULL DEFAULT 'ask',
            created_at INTEGER NOT NULL,
            PRIMARY KEY (owner_user_id, contact_user_id),
            FOREIGN KEY(owner_user_id) REFERENCES users(id) ON DELETE CASCADE,
            FOREIGN KEY(contact_user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS offline_relay_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            target_device_id TEXT NOT NULL,
            from_device_id TEXT NOT NULL,
            session_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_offline_relay_target ON offline_relay_messages(target_device_id, created_at);

        CREATE TABLE IF NOT EXISTS public_audio_packs (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            author_name TEXT NOT NULL DEFAULT 'Anonymous',
            author_device_id TEXT NOT NULL DEFAULT '',
            item_count INTEGER NOT NULL DEFAULT 1,
            downloads INTEGER NOT NULL DEFAULT 0,
            payload_json TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_public_audio_kind ON public_audio_packs(kind, created_at DESC);

        CREATE TABLE IF NOT EXISTS clipboard_workspaces (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            owner_user_id TEXT NOT NULL,
            is_personal INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            FOREIGN KEY(owner_user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS clipboard_workspace_members (
            workspace_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'member',
            added_at INTEGER NOT NULL,
            PRIMARY KEY (workspace_id, user_id),
            FOREIGN KEY(workspace_id) REFERENCES clipboard_workspaces(id) ON DELETE CASCADE,
            FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS clipboard_text_items (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            author_name TEXT NOT NULL DEFAULT 'User',
            device_id TEXT NOT NULL DEFAULT '',
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY(workspace_id) REFERENCES clipboard_workspaces(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_clip_ws_items ON clipboard_text_items(workspace_id, created_at DESC);
        ",
    );
    let _ = conn.execute("ALTER TABLE devices ADD COLUMN app_version TEXT", []);
    let _ = conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS public_audio_packs (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            author_name TEXT NOT NULL DEFAULT 'Anonymous',
            author_device_id TEXT NOT NULL DEFAULT '',
            item_count INTEGER NOT NULL DEFAULT 1,
            downloads INTEGER NOT NULL DEFAULT 0,
            payload_json TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_public_audio_kind ON public_audio_packs(kind, created_at DESC);

        CREATE TABLE IF NOT EXISTS clipboard_workspaces (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            owner_user_id TEXT NOT NULL,
            is_personal INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            FOREIGN KEY(owner_user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS clipboard_workspace_members (
            workspace_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'member',
            added_at INTEGER NOT NULL,
            PRIMARY KEY (workspace_id, user_id),
            FOREIGN KEY(workspace_id) REFERENCES clipboard_workspaces(id) ON DELETE CASCADE,
            FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS clipboard_text_items (
            id TEXT PRIMARY KEY,
            workspace_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            author_name TEXT NOT NULL DEFAULT 'User',
            device_id TEXT NOT NULL DEFAULT '',
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            FOREIGN KEY(workspace_id) REFERENCES clipboard_workspaces(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_clip_ws_items ON clipboard_text_items(workspace_id, created_at DESC);
        ",
    );

    info!("Initialized persistent SQLite database at {db_path}");
    conn
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let http_addr = std::env::var("SIGNAL_HTTP_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let udp_addr = std::env::var("SIGNAL_UDP_ADDR").unwrap_or_else(|_| "0.0.0.0:3478".to_string());
    let db_path = std::env::var("SIGNAL_DB_PATH").unwrap_or_else(|_| "/data/signal.db".to_string());

    let conn = init_database(&db_path);
    let state = ServerState {
        peers: Arc::new(DashMap::new()),
        auth_limiter: Arc::new(DashMap::new()),
        db: Arc::new(Mutex::new(conn)),
        web_shares: Arc::new(DashMap::new()),
        pending_downloads: Arc::new(DashMap::new()),
        pending_llm_requests: Arc::new(DashMap::new()),
        uptime_pages: Arc::new(DashMap::new()),
        active_rd_peers: Arc::new(DashMap::new()),
    };

    // Periodically prune expired rate-limit entries every 10 minutes
    let limiter_cleanup = state.auth_limiter.clone();
    let web_shares_cleanup = state.web_shares.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            let now = now_secs();
            limiter_cleanup.retain(|_, v| {
                v.locked_until > now || now.saturating_sub(v.window_start) <= AUTH_RATE_WINDOW_SECS
            });
            web_shares_cleanup.retain(|_, v| now.saturating_sub(v.created_at) < 86400);
        }
    });

    // Spawn UDP STUN / Reflexive Address Discovery Listener
    let udp_bind = udp_addr.clone();
    tokio::spawn(async move {
        match UdpSocket::bind(&udp_bind).await {
            Ok(sock) => {
                info!("Raydrop UDP STUN reflector listening on {udp_bind}");
                let mut buf = [0u8; 512];
                loop {
                    if let Ok((len, peer_addr)) = sock.recv_from(&mut buf).await {
                        if len > 256 {
                            continue; // Drop oversized UDP packets to prevent amplification
                        }
                        let req = &buf[..len];
                        if req.starts_with(b"RAYD_STUN") {
                            let resp = json!({
                                "type": "STUN_REFLEXIVE",
                                "reflexive_addr": peer_addr.to_string(),
                                "ip": peer_addr.ip().to_string(),
                                "port": peer_addr.port()
                            })
                            .to_string();
                            let _ = sock.send_to(resp.as_bytes(), peer_addr).await;
                        } else if len >= 20 && req[0] == 0x00 && req[1] == 0x01 {
                            let resp_json = peer_addr.to_string();
                            let _ = sock.send_to(resp_json.as_bytes(), peer_addr).await;
                        }
                    }
                }
            }
            Err(e) => warn!("Failed to bind UDP STUN reflector on {udp_bind}: {e}"),
        }
    });

    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/ws", get(ws_handler))
        .route("/api/auth/register", post(register_handler))
        .route("/api/auth/login", post(login_handler))
        .route("/api/state", get(get_cloud_state_handler))
        .route(
            "/api/devices/:device_id",
            patch(rename_device_handler).delete(delete_device_handler),
        )
        .route(
            "/api/contacts",
            post(add_contact_handler).patch(update_contact_trust_handler),
        )
        .route("/api/contacts/:email", delete(delete_contact_handler))
        .route("/share/:share_id", get(web_share_page_handler))
        .route(
            "/share/:share_id/download/:file_id",
            get(web_share_download_handler),
        )
        .route("/share/:share_id/api/info", get(web_share_info_handler))
        .route(
            "/api/uptime/publish",
            post(uptime_publish_handler).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .route(
            "/api/uptime/status/:share_id",
            get(uptime_status_json_handler).delete(uptime_unpublish_handler),
        )
        .route("/status/:share_id", get(uptime_status_page_handler))
        .route(
            "/api/audio-library",
            get(list_public_audio_packs_handler)
                .post(publish_public_audio_pack_handler)
                .layer(DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
        .route(
            "/api/audio-library/:pack_id",
            get(get_public_audio_pack_handler).delete(delete_public_audio_pack_handler),
        )
        .route(
            "/api/clipboard/workspaces",
            get(list_clipboard_workspaces_handler).post(create_clipboard_workspace_handler),
        )
        .route(
            "/api/clipboard/workspaces/:ws_id",
            delete(delete_clipboard_workspace_handler),
        )
        .route(
            "/api/clipboard/workspaces/:ws_id/invite",
            post(invite_clipboard_workspace_member_handler),
        )
        .route(
            "/api/clipboard/workspaces/:ws_id/members/:member_user_id",
            delete(remove_clipboard_workspace_member_handler),
        )
        .route(
            "/api/clipboard/workspaces/:ws_id/items",
            get(list_clipboard_text_items_handler)
                .post(upsert_clipboard_text_item_handler)
                .layer(DefaultBodyLimit::max(1024 * 1024)),
        )
        .route(
            "/api/clipboard/workspaces/:ws_id/items/:item_id",
            delete(delete_clipboard_text_item_handler),
        )
        .route(
            "/llm/:device_id/:provider_id/v1/*rest",
            post(llm_http_relay_handler)
                .get(llm_http_relay_handler)
                .options(llm_http_options_handler)
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&http_addr)
        .await
        .expect("Failed to bind HTTP signaling port");
    info!("Raydrop WSS Signaling & Cloud Account server listening on {http_addr}");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();
}

async fn health_handler() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "service": "raydrop-signal-server",
        "version": "2.1.0"
    }))
}

async fn uptime_publish_handler(
    State(state): State<ServerState>,
    Json(payload): Json<serde_json::Value>,
) -> impl IntoResponse {
    let share_id = payload
        .get("share_id")
        .and_then(|v| v.as_str())
        .unwrap_or("all")
        .trim()
        .to_string();
    if share_id.is_empty() || share_id.len() > 160 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid share_id" }))).into_response();
    }
    state.uptime_pages.insert(share_id.clone(), payload);
    Json(json!({ "ok": true, "url": format!("/status/{share_id}") })).into_response()
}

#[derive(Deserialize)]
struct UptimeUnpublishQuery {
    device_id: Option<String>,
}

async fn uptime_unpublish_handler(
    State(state): State<ServerState>,
    Path(share_id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<UptimeUnpublishQuery>,
) -> impl IntoResponse {
    if let Some(existing) = state.uptime_pages.get(&share_id) {
        if let Some(req_dev) = query.device_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(stored_dev) = existing.get("device_id").and_then(|v| v.as_str()) {
                if stored_dev != req_dev {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(json!({ "error": "device_id mismatch" })),
                    )
                        .into_response();
                }
            }
        }
    }
    let removed = state.uptime_pages.remove(&share_id).is_some();
    Json(json!({ "ok": true, "removed": removed })).into_response()
}

async fn uptime_status_json_handler(
    State(state): State<ServerState>,
    Path(share_id): Path<String>,
) -> impl IntoResponse {
    match state.uptime_pages.get(&share_id) {
        Some(v) => Json(v.clone()).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "Status page not found" }))).into_response(),
    }
}

async fn uptime_status_page_handler(
    State(state): State<ServerState>,
    Path(share_id): Path<String>,
) -> impl IntoResponse {
    let Some(entry) = state.uptime_pages.get(&share_id) else {
        let not_found_html = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Status Page Not Found • Raydrop</title>
<style>
  body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#020617;color:#e2e8f0;font-family:system-ui,-apple-system,sans-serif;padding:24px}
  .box{max-width:440px;background:#0f172a;border:1px solid #1e293b;border-radius:16px;padding:24px;text-align:center}
  h1{margin:0 0 8px;font-size:18px;color:#fb7185}
  p{margin:0;font-size:13px;color:#94a3b8;line-height:1.5}
</style>
</head>
<body>
  <div class="box">
    <h1>Status Page Not Found</h1>
    <p>This shared uptime status link has been removed or is no longer active.</p>
  </div>
</body>
</html>"#;
        return (StatusCode::NOT_FOUND, axum::response::Html(not_found_html.to_string())).into_response();
    };
    let group_name = entry
        .get("group_name")
        .and_then(|g| g.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Raydrop Status".to_string());
    drop(entry);
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>{group_name} • Raydrop Uptime Status</title>
<style>
  body{{margin:0;background:#020617;color:#e2e8f0;font-family:system-ui,-apple-system,sans-serif;padding:24px}}
  .wrap{{max-width:860px;margin:0 auto}}
  .hdr{{display:flex;justify-content:space-between;align-items:center;margin-bottom:20px;flex-wrap:wrap;gap:12px}}
  .card{{background:#0f172a;border:1px solid #1e293b;border-radius:16px;padding:16px;margin-bottom:12px}}
  .row{{display:flex;justify-content:space-between;align-items:center;gap:12px;margin-bottom:10px}}
  .badge{{padding:3px 10px;border-radius:999px;font-size:11px;font-weight:700;text-transform:uppercase}}
  .up{{background:rgba(16,185,129,.15);color:#34d399;border:1px solid rgba(16,185,129,.4)}}
  .down{{background:rgba(244,63,94,.15);color:#fb7185;border:1px solid rgba(244,63,94,.4)}}
  .bars{{display:flex;gap:3px;height:26px;align-items:stretch}}
  .bar{{flex:1;min-width:3px;border-radius:2px;background:#1e293b}}
  .bar.up{{background:#10b981;border:none;padding:0}}
  .bar.down{{background:#f43f5e;border:none;padding:0}}
  .meta{{font-size:12px;color:#94a3b8;font-family:monospace}}
</style>
</head>
<body>
<div class="wrap">
  <div class="hdr">
    <div><h1 style="margin:0;font-size:20px">{group_name}</h1><div class="meta" id="updated">Loading...</div></div>
    <span class="meta">Auto-refresh 15s</span>
  </div>
  <div id="list"></div>
</div>
<script>
const sid = {share_id_json};
async function load(){{
  try{{
    const r = await fetch('/api/uptime/status/' + encodeURIComponent(sid));
    if(!r.ok){{ document.getElementById('list').innerHTML='<div class="card">Status page belum dipublish atau expired.</div>'; return; }}
    const d = await r.json();
    document.getElementById('updated').textContent = 'Updated: ' + new Date((d.updated_at||0)*1000).toLocaleString();
    const checks = d.checks || [];
    document.getElementById('list').innerHTML = (d.monitors||[]).map(m => {{
      const mc = checks.filter(c => c.monitor_id === m.id).slice(0, 60).reverse();
      const bars = mc.map(c => `<span class="bar ${{c.status==='up'?'up':'down'}}" title="${{c.status.toUpperCase()}} • ${{c.latency_ms}}ms • ${{new Date(c.checked_at*1000).toLocaleTimeString()}}"></span>`).join('');
      return `<div class="card"><div class="row"><div><strong>${{m.name}}</strong><div class="meta">${{m.target}} • ${{m.last_latency_ms}}ms</div></div><span class="badge ${{m.current_status==='up'?'up':'down'}}">${{m.current_status}}</span></div><div class="bars">${{bars}}</div></div>`;
    }}).join('');
  }}catch(e){{}}
}}
load(); setInterval(load, 15000);
</script>
</body>
</html>"#,
        group_name = group_name.replace('<', "&lt;").replace('>', "&gt;"),
        share_id_json = serde_json::to_string(&share_id).unwrap_or_else(|_| "\"all\"".to_string()),
    );
    axum::response::Html(html).into_response()
}

async fn llm_http_options_handler() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            ("Access-Control-Allow-Origin", "*"),
            ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
            ("Access-Control-Allow-Headers", "Content-Type, Authorization"),
        ],
        "",
    )
}

async fn llm_http_relay_handler(
    State(state): State<ServerState>,
    Path((device_id, provider_id, rest)): Path<(String, String, String)>,
    method: axum::http::Method,
    headers: HeaderMap,
    body_bytes: axum::body::Bytes,
) -> impl IntoResponse {
    let Some(peer) = state.peers.get(&device_id) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": {
                    "message": format!("Target Raydrop device '{}' is offline or not connected to relay", device_id),
                    "type": "server_error",
                    "code": "device_offline"
                }
            })),
        );
    };
    let peer_tx = peer.tx.clone();
    drop(peer);

    let bearer_token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .map(|s| s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")).unwrap_or(s))
        .unwrap_or("")
        .to_string();

    let body_val: serde_json::Value = if body_bytes.is_empty() {
        serde_json::Value::Null
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "error": {
                            "message": format!("Invalid JSON body: {e}"),
                            "type": "invalid_request_error",
                            "code": "invalid_json"
                        }
                    })),
                );
            }
        }
    };

    let req_id = Uuid::new_v4().to_string();
    let (tx, rx) = tokio::sync::oneshot::channel::<(u16, serde_json::Value)>();
    state.pending_llm_requests.insert(req_id.clone(), tx);

    let clean_rest = rest.trim_start_matches('/');
    let path = format!("/v1/{}", clean_rest);
    let inner_payload = json!({
        "type": "llm_http_req",
        "req_id": req_id,
        "provider_id": provider_id,
        "method": method.as_str(),
        "path": path,
        "bearer_token": bearer_token,
        "body": body_val
    });
    let hex_payload = hex::encode(inner_payload.to_string().as_bytes());
    let msg_str = json!({
        "type": "RELAY_CONTROL",
        "session_id": format!("llm_bridge:http:{}", req_id),
        "from_device_id": "__signal_http__",
        "target_device_id": device_id,
        "payload_json": hex_payload
    })
    .to_string();

    if peer_tx.send(msg_str).await.is_err() {
        state.pending_llm_requests.remove(&req_id);
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "error": {
                    "message": "Failed to forward request to host Raydrop device",
                    "type": "server_error",
                    "code": "relay_send_failed"
                }
            })),
        );
    }

    match tokio::time::timeout(std::time::Duration::from_secs(180), rx).await {
        Ok(Ok((code, val))) => {
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
            (status, Json(val))
        }
        Ok(Err(_)) | Err(_) => {
            state.pending_llm_requests.remove(&req_id);
            (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({
                    "error": {
                        "message": "Timed out waiting for host Raydrop LLM Bridge response",
                        "type": "server_error",
                        "code": "gateway_timeout"
                    }
                })),
            )
        }
    }
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

async fn web_share_page_handler(
    State(state): State<ServerState>,
    Path(share_id): Path<String>,
) -> impl IntoResponse {
    let session_opt = state.web_shares.get(&share_id).map(|s| s.clone());
    let (status, html) = match session_opt {
        Some(session) => (
            StatusCode::OK,
            generate_web_receiver_html(
                &session.files,
                &session.sender_alias,
                &share_id,
                session.total_bytes,
            ),
        ),
        None => (
            StatusCode::NOT_FOUND,
            generate_expired_share_html(&share_id),
        ),
    };

    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        "text/html; charset=utf-8".parse().unwrap(),
    );
    (status, headers, html).into_response()
}

async fn web_share_info_handler(
    State(state): State<ServerState>,
    Path(share_id): Path<String>,
) -> impl IntoResponse {
    match state.web_shares.get(&share_id) {
        Some(session) => Json(json!({
            "status": "ok",
            "share_id": share_id,
            "sender_alias": session.sender_alias,
            "files": session.files,
            "total_bytes": session.total_bytes,
            "total_human": format_bytes_human(session.total_bytes),
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Share not found or expired" })),
        )
            .into_response(),
    }
}

async fn web_share_download_handler(
    State(state): State<ServerState>,
    Path((share_id, file_id)): Path<(String, usize)>,
) -> impl IntoResponse {
    let session = match state.web_shares.get(&share_id) {
        Some(s) => s.clone(),
        None => {
            return (
                StatusCode::NOT_FOUND,
                "Web Share session expired or not found",
            )
                .into_response();
        }
    };

    let target_file = match session.files.iter().find(|f| f.id == file_id) {
        Some(f) => f.clone(),
        None => return (StatusCode::NOT_FOUND, "File not found in share session").into_response(),
    };

    let sender = match state.peers.get(&session.sender_device_id) {
        Some(p) => p,
        None => {
            return (
                StatusCode::BAD_GATEWAY,
                "Sender device is currently offline",
            )
                .into_response();
        }
    };

    let download_id = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel::<Result<axum::body::Bytes, String>>(64);
    state.pending_downloads.insert(download_id.clone(), tx);

    let req_msg = json!({
        "type": "WEB_SHARE_REQ",
        "download_id": download_id.clone(),
        "share_id": share_id,
        "file_id": file_id
    })
    .to_string();

    if sender.tx.send(req_msg).await.is_err() {
        state.pending_downloads.remove(&download_id);
        return (StatusCode::BAD_GATEWAY, "Failed to reach sender device").into_response();
    }

    let stream = tokio_stream::wrappers::ReceiverStream::new(rx)
        .map(|res| res.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e)));

    let safe_filename = target_file.name.replace('"', "\\\"");
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        "application/octet-stream".parse().unwrap(),
    );
    headers.insert(
        axum::http::header::CONTENT_LENGTH,
        target_file.size_bytes.to_string().parse().unwrap(),
    );
    headers.insert(
        axum::http::header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{safe_filename}\"")
            .parse()
            .unwrap(),
    );
    headers.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
        "*".parse().unwrap(),
    );

    (StatusCode::OK, headers, axum::body::Body::from_stream(stream)).into_response()
}

fn generate_web_receiver_html(
    files: &[WebShareItem],
    sender_name: &str,
    share_id: &str,
    total_bytes: u64,
) -> String {
    let mut files_html = String::new();
    let total_human = format_bytes_human(total_bytes);

    for f in files {
        let size_str = format_bytes_human(f.size_bytes);
        files_html.push_str(&format!(
            r#"<div class="file-card">
                <div class="file-info">
                  <div class="file-icon">📄</div>
                  <div class="file-meta">
                    <div class="file-name" title="{0}">{0}</div>
                    <div class="file-size">{1}</div>
                  </div>
                </div>
                <a href="/share/{2}/download/{3}" download class="btn-dl">
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                    <polyline points="7 10 12 15 17 10"></polyline>
                    <line x1="12" y1="15" x2="12" y2="3"></line>
                  </svg>
                  <span>Download</span>
                </a>
              </div>"#,
            f.name, size_str, share_id, f.id
        ));
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no">
  <title>Raydrop - Download Shared Files</title>
  <link rel="icon" href="https://raw.githubusercontent.com/asepindrak/raydrop/main/assets/logo.png">
  <style>
    * {{ box-sizing: border-box; margin: 0; padding: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; }}
    body {{ background: #070b13; color: #f1f5f9; min-height: 100vh; display: flex; flex-direction: column; align-items: center; padding: 28px 16px; }}
    .container {{ width: 100%; max-width: 520px; display: flex; flex-direction: column; gap: 20px; }}
    .header {{ text-align: center; margin-top: 12px; }}
    .logo-badge {{ display: inline-flex; align-items: center; gap: 8px; background: rgba(56, 189, 248, 0.12); border: 1px solid rgba(56, 189, 248, 0.3); padding: 6px 14px; border-radius: 999px; color: #38bdf8; font-size: 13px; font-weight: 700; letter-spacing: 0.03em; margin-bottom: 12px; }}
    .pulse {{ width: 8px; height: 8px; border-radius: 999px; background: #38bdf8; box-shadow: 0 0 12px #38bdf8; }}
    h1 {{ font-size: 24px; font-weight: 800; color: #ffffff; letter-spacing: -0.02em; }}
    .subtitle {{ font-size: 14px; color: #94a3b8; margin-top: 6px; }}
    .sender-box {{ background: rgba(30, 41, 59, 0.7); border: 1px solid rgba(255, 255, 255, 0.08); border-radius: 16px; padding: 16px; display: flex; justify-content: space-between; align-items: center; backdrop-filter: blur(12px); }}
    .sender-title {{ font-size: 11px; text-transform: uppercase; color: #64748b; font-weight: 700; letter-spacing: 0.05em; }}
    .sender-name {{ font-size: 16px; font-weight: 700; color: #38bdf8; margin-top: 2px; }}
    .total-badge {{ background: #0f172a; border: 1px solid #334155; padding: 6px 12px; border-radius: 10px; font-size: 13px; font-weight: 600; color: #cbd5e1; }}
    .files-list {{ display: flex; flex-direction: column; gap: 10px; }}
    .file-card {{ background: rgba(17, 24, 39, 0.9); border: 1px solid rgba(255, 255, 255, 0.07); border-radius: 16px; padding: 14px 16px; display: flex; align-items: center; justify-content: space-between; gap: 12px; box-shadow: 0 4px 20px rgba(0,0,0,0.3); transition: transform 0.2s; }}
    .file-card:active {{ transform: scale(0.98); }}
    .file-info {{ display: flex; align-items: center; gap: 12px; min-width: 0; }}
    .file-icon {{ font-size: 24px; }}
    .file-meta {{ min-width: 0; }}
    .file-name {{ font-size: 14px; font-weight: 600; color: #f8fafc; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 210px; }}
    .file-size {{ font-size: 12px; color: #94a3b8; margin-top: 2px; }}
    .btn-dl {{ display: inline-flex; align-items: center; gap: 6px; background: linear-gradient(135deg, #0284c7, #4f46e5); color: #ffffff; text-decoration: none; padding: 9px 15px; border-radius: 12px; font-size: 13px; font-weight: 700; shrink-0; box-shadow: 0 4px 14px rgba(2, 132, 199, 0.4); transition: filter 0.2s; }}
    .btn-dl:hover {{ filter: brightness(1.1); }}
    .footer {{ text-align: center; font-size: 12px; color: #64748b; margin-top: 24px; }}
    .footer a {{ color: #38bdf8; text-decoration: none; font-weight: 600; }}
  </style>
</head>
<body>
  <div class="container">
    <div class="header">
      <div class="logo-badge">
        <span class="pulse"></span>
        <span>RAYDROP WEB SHARE</span>
      </div>
      <h1>Download Shared Files</h1>
      <p class="subtitle">Direct browser download over encrypted P2P relay</p>
    </div>

    <div class="sender-box">
      <div>
        <div class="sender-title">Sender Device</div>
        <div class="sender-name">{sender_name}</div>
      </div>
      <div class="total-badge">
        {total_human} • {0} File(s)
      </div>
    </div>

    <div class="files-list">
      {files_html}
    </div>

    <div class="footer">
      Powered by <a href="https://raydrop.web.id" target="_blank" rel="noopener">Raydrop Universal P2P</a> • Zero Cloud Storage
    </div>
  </div>
</body>
</html>"#,
        files.len()
    )
}

fn generate_expired_share_html(share_id: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>Raydrop - Share Expired</title>
  <style>
    * {{ box-sizing: border-box; margin: 0; padding: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; }}
    body {{ background: #070b13; color: #f1f5f9; min-height: 100vh; display: flex; flex-direction: column; align-items: center; justify-content: center; padding: 24px 16px; text-align: center; }}
    .card {{ background: rgba(17, 24, 39, 0.9); border: 1px solid rgba(255, 255, 255, 0.08); border-radius: 20px; padding: 32px 24px; max-width: 440px; width: 100%; box-shadow: 0 10px 30px rgba(0,0,0,0.5); }}
    .icon {{ font-size: 48px; margin-bottom: 16px; }}
    h1 {{ font-size: 20px; font-weight: 800; color: #ffffff; margin-bottom: 8px; }}
    p {{ font-size: 14px; color: #94a3b8; line-height: 1.5; margin-bottom: 20px; }}
    .btn {{ display: inline-block; background: #0284c7; color: #fff; padding: 10px 20px; border-radius: 12px; text-decoration: none; font-weight: 700; font-size: 13px; }}
  </style>
</head>
<body>
  <div class="card">
    <div class="icon">⌛</div>
    <h1>Share Session Expired</h1>
    <p>This Web Share session (<code>{share_id}</code>) has expired or the sender device is offline.</p>
    <a href="https://raydrop.web.id" class="btn">Learn More about Raydrop</a>
  </div>
</body>
</html>"#
    )
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string())
        .filter(|t| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()))
}

fn authenticate_token(conn: &Connection, token: &str) -> Option<UserProfile> {
    conn.query_row(
        "SELECT u.id, u.email, u.name
         FROM sessions s
         JOIN users u ON u.id = s.user_id
         WHERE s.token = ?1",
        params![token],
        |row| {
            Ok(UserProfile {
                id: row.get(0)?,
                email: row.get(1)?,
                name: row.get(2)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn query_user_devices(
    conn: &Connection,
    peers: &DashMap<String, PeerSession>,
    user_id: &str,
) -> Vec<DeviceNode> {
    let mut stmt = match conn.prepare(
        "SELECT d.device_id, d.user_id, u.email, u.name, d.device_name, d.os_type,
                d.ed25519_pubkey, d.last_ip, d.last_seen_at, d.created_at, d.app_version
         FROM devices d
         JOIN users u ON u.id = d.user_id
         WHERE d.user_id = ?1
         ORDER BY d.last_seen_at DESC",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    let rows = match stmt.query_map(params![user_id], |row| {
        let dev_id: String = row.get(0)?;
        let is_online = peers.contains_key(&dev_id);
        Ok(DeviceNode {
            device_id: dev_id,
            user_id: row.get(1)?,
            user_email: row.get(2)?,
            user_name: row.get(3)?,
            device_name: row.get(4)?,
            os_type: row.get(5)?,
            ed25519_pubkey: row.get(6)?,
            last_ip: row.get(7)?,
            is_online,
            last_seen_at: row.get::<_, i64>(8)? as u64,
            created_at: row.get::<_, i64>(9)? as u64,
            app_version: row.get(10).ok().flatten(),
        })
    }) {
        Ok(r) => r,
        Err(_) => return vec![],
    };

    rows.filter_map(|r| r.ok()).collect()
}

fn query_user_contacts(
    conn: &Connection,
    peers: &DashMap<String, PeerSession>,
    owner_user_id: &str,
) -> Vec<ContactWithDevices> {
    let mut stmt = match conn.prepare(
        "SELECT u.id, u.email, u.name, uc.trust_level
         FROM user_contacts uc
         JOIN users u ON u.id = uc.contact_user_id
         WHERE uc.owner_user_id = ?1
         ORDER BY u.name ASC",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    let base_contacts: Vec<(String, String, String, String)> = match stmt.query_map(
        params![owner_user_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ) {
        Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
        Err(_) => return vec![],
    };

    base_contacts
        .into_iter()
        .map(|(uid, email, name, trust_level)| {
            let devices = query_user_devices(conn, peers, &uid);
            let is_online = devices.iter().any(|d| d.is_online);
            ContactWithDevices {
                user_id: uid,
                email,
                name,
                trust_level,
                is_online,
                devices,
            }
        })
        .collect()
}

fn upsert_device_record(
    conn: &Connection,
    device_id: &str,
    user_id: &str,
    device_name: &str,
    os_type: &str,
    ed25519_pubkey: &str,
    last_ip: Option<&str>,
) -> Result<(), String> {
    if !verify_device_id_matches_pubkey(device_id, ed25519_pubkey) {
        return Err("Device ID does not match Ed25519 public key".to_string());
    }

    // Prevent key spoofing: if device_id already exists, its Ed25519 public key must match
    let existing_pubkey: Option<String> = conn
        .query_row(
            "SELECT ed25519_pubkey FROM devices WHERE device_id = ?1",
            params![device_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(saved_pk) = existing_pubkey {
        if !constant_time_eq(saved_pk.as_bytes(), ed25519_pubkey.as_bytes()) {
            return Err("Cryptographic key mismatch for existing device_id".to_string());
        }
    }

    let now = now_secs() as i64;
    let safe_name: String = device_name.trim().chars().take(64).collect();
    let safe_os: String = os_type.trim().chars().take(32).collect();

    conn.execute(
        "INSERT INTO devices (device_id, user_id, device_name, os_type, ed25519_pubkey, last_ip, last_seen_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(device_id) DO UPDATE SET
            user_id = excluded.user_id,
            device_name = excluded.device_name,
            os_type = excluded.os_type,
            last_ip = COALESCE(excluded.last_ip, devices.last_ip),
            last_seen_at = excluded.last_seen_at",
        params![
            device_id,
            user_id,
            safe_name,
            safe_os,
            ed25519_pubkey,
            last_ip,
            now,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

async fn register_handler(
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<ServerState>,
    Json(req): Json<RegisterRequest>,
) -> impl IntoResponse {
    let client_ip = extract_client_ip(&headers, addr);
    if let Err(wait_secs) = check_auth_rate_limit(&state, &client_ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": format!("Terlalu banyak percobaan. Silakan tunggu {wait_secs} detik.")
            })),
        );
    }

    let email = req.email.trim().to_lowercase();
    let name: String = req.name.trim().chars().take(80).collect();
    if !email.contains('@')
        || email.len() > 128
        || name.is_empty()
        || req.password.len() < 4
        || req.password.len() > 256
    {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Please provide a valid email, name, and password (4-256 chars)." })),
        );
    }

    if !verify_device_id_matches_pubkey(&req.device_id, &req.ed25519_pubkey) {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid cryptographic device identity." })),
        );
    }

    let conn = state.db.lock().unwrap();
    let exists: Option<String> = conn
        .query_row(
            "SELECT id FROM users WHERE email = ?1",
            params![&email],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);

    if exists.is_some() {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "Email is already registered. Please sign in instead." })),
        );
    }

    let user_id = Uuid::new_v4().to_string();
    let salt = generate_random_hex(16);
    let pw_hash = hash_password(&req.password, &salt);
    let now = now_secs() as i64;

    if let Err(e) = conn.execute(
        "INSERT INTO users (id, email, name, password_salt, password_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![&user_id, &email, &name, &salt, &pw_hash, now],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Database error: {e}") })),
        );
    }

    let _ = upsert_device_record(
        &conn,
        &req.device_id,
        &user_id,
        &req.device_name,
        &req.os_type,
        &req.ed25519_pubkey,
        Some(&client_ip),
    );

    let token = generate_random_hex(32);
    let _ = conn.execute(
        "INSERT INTO sessions (token, user_id, device_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![&token, &user_id, &req.device_id, now],
    );

    let my_devices = query_user_devices(&conn, &state.peers, &user_id);
    let contacts = query_user_contacts(&conn, &state.peers, &user_id);
    clear_auth_failures(&state, &client_ip);

    info!("Registered new user: {email} ({name}) on device {}", req.device_id);

    (
        StatusCode::OK,
        Json(json!({
            "token": token,
            "user": {
                "id": user_id,
                "email": email,
                "name": name
            },
            "my_devices": my_devices,
            "contacts": contacts
        })),
    )
}

async fn login_handler(
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<ServerState>,
    Json(req): Json<LoginRequest>,
) -> impl IntoResponse {
    let client_ip = extract_client_ip(&headers, addr);
    if let Err(wait_secs) = check_auth_rate_limit(&state, &client_ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": format!("Terlalu banyak percobaan login gagal. Silakan tunggu {wait_secs} detik.")
            })),
        );
    }

    if req.password.len() > 256 || req.email.len() > 128 {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid credentials." })),
        );
    }

    if !verify_device_id_matches_pubkey(&req.device_id, &req.ed25519_pubkey) {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid cryptographic device identity." })),
        );
    }

    let email = req.email.trim().to_lowercase();
    let conn = state.db.lock().unwrap();

    let row: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT id, name, password_salt, password_hash FROM users WHERE email = ?1",
            params![&email],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .unwrap_or(None);

    let Some((user_id, name, salt, expected_hash)) = row else {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Email atau password salah." })),
        );
    };

    let computed = hash_password(&req.password, &salt);
    if !constant_time_eq(computed.as_bytes(), expected_hash.as_bytes()) {
        record_auth_failure(&state, &client_ip);
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Email atau password salah." })),
        );
    }

    clear_auth_failures(&state, &client_ip);

    let _ = upsert_device_record(
        &conn,
        &req.device_id,
        &user_id,
        &req.device_name,
        &req.os_type,
        &req.ed25519_pubkey,
        Some(&client_ip),
    );

    let token = generate_random_hex(32);
    let now = now_secs() as i64;
    let _ = conn.execute(
        "INSERT INTO sessions (token, user_id, device_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![&token, &user_id, &req.device_id, now],
    );

    let my_devices = query_user_devices(&conn, &state.peers, &user_id);
    let contacts = query_user_contacts(&conn, &state.peers, &user_id);

    info!("User logged in: {email} on device {}", req.device_id);
    drop(conn);
    broadcast_presence_update(&state, &user_id);

    (
        StatusCode::OK,
        Json(json!({
            "token": token,
            "user": {
                "id": user_id,
                "email": email,
                "name": name
            },
            "my_devices": my_devices,
            "contacts": contacts
        })),
    )
}

async fn get_cloud_state_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        );
    };

    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        );
    };

    let my_devices = query_user_devices(&conn, &state.peers, &user.id);
    let contacts = query_user_contacts(&conn, &state.peers, &user.id);

    (
        StatusCode::OK,
        Json(json!({
            "user": user,
            "my_devices": my_devices,
            "contacts": contacts
        })),
    )
}

async fn rename_device_handler(
    headers: HeaderMap,
    Path(target_device_id): Path<String>,
    State(state): State<ServerState>,
    Json(req): Json<RenameDeviceRequest>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };

    let safe_name: String = req.device_name.trim().chars().take(64).collect();
    let _ = conn.execute(
        "UPDATE devices SET device_name = ?1 WHERE device_id = ?2 AND user_id = ?3",
        params![safe_name, &target_device_id, &user.id],
    );

    let my_devices = query_user_devices(&conn, &state.peers, &user.id);
    drop(conn);
    broadcast_presence_update(&state, &user.id);

    (StatusCode::OK, Json(json!({ "my_devices": my_devices })))
}

async fn delete_device_handler(
    headers: HeaderMap,
    Path(target_device_id): Path<String>,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };

    let _ = conn.execute(
        "DELETE FROM devices WHERE device_id = ?1 AND user_id = ?2",
        params![&target_device_id, &user.id],
    );
    let _ = conn.execute(
        "DELETE FROM sessions WHERE device_id = ?1 AND user_id = ?2",
        params![&target_device_id, &user.id],
    );

    let my_devices = query_user_devices(&conn, &state.peers, &user.id);
    drop(conn);
    broadcast_presence_update(&state, &user.id);

    (StatusCode::OK, Json(json!({ "my_devices": my_devices })))
}

async fn add_contact_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Json(req): Json<AddContactRequest>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };
    let target_email = req.email.trim().to_lowercase();
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };

    if target_email == user.email {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Your own email is already managed under 'My Devices'." })),
        );
    }

    let target_user: Option<(String, String)> = conn
        .query_row(
            "SELECT id, name FROM users WHERE email = ?1",
            params![&target_email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .unwrap_or(None);

    let Some((target_uid, _target_name)) = target_user else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("No registered Raydrop user found with email '{target_email}'.") })),
        );
    };

    let raw_trust = req.trust_level.unwrap_or_else(|| "ask".to_string());
    let trust = match raw_trust.as_str() {
        "ask" | "trusted_auto_accept" | "blocked" => raw_trust,
        _ => "ask".to_string(),
    };
    let now = now_secs() as i64;
    let _ = conn.execute(
        "INSERT INTO user_contacts (owner_user_id, contact_user_id, trust_level, created_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(owner_user_id, contact_user_id) DO UPDATE SET trust_level = excluded.trust_level",
        params![&user.id, &target_uid, &trust, now],
    );

    // Also add reverse contact entry (default 'ask') if not present so both users see each other
    let _ = conn.execute(
        "INSERT OR IGNORE INTO user_contacts (owner_user_id, contact_user_id, trust_level, created_at)
         VALUES (?1, ?2, 'ask', ?3)",
        params![&target_uid, &user.id, now],
    );

    let contacts = query_user_contacts(&conn, &state.peers, &user.id);
    drop(conn);
    broadcast_presence_update(&state, &target_uid);

    (StatusCode::OK, Json(json!({ "contacts": contacts })))
}

async fn update_contact_trust_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Json(req): Json<UpdateContactTrustRequest>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };
    let trust = match req.trust_level.as_str() {
        "ask" | "trusted_auto_accept" | "blocked" => req.trust_level.as_str(),
        _ => "ask",
    };
    let target_email = req.email.trim().to_lowercase();
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };

    let _ = conn.execute(
        "UPDATE user_contacts
         SET trust_level = ?1
         WHERE owner_user_id = ?2
           AND contact_user_id = (SELECT id FROM users WHERE email = ?3)",
        params![trust, &user.id, &target_email],
    );

    let contacts = query_user_contacts(&conn, &state.peers, &user.id);
    (StatusCode::OK, Json(json!({ "contacts": contacts })))
}

async fn delete_contact_handler(
    headers: HeaderMap,
    Path(target_email): Path<String>,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };
    let clean_email = target_email.trim().to_lowercase();
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        );
    };

    let _ = conn.execute(
        "DELETE FROM user_contacts
         WHERE owner_user_id = ?1
           AND contact_user_id = (SELECT id FROM users WHERE email = ?2)",
        params![&user.id, &clean_email],
    );

    let contacts = query_user_contacts(&conn, &state.peers, &user.id);
    (StatusCode::OK, Json(json!({ "contacts": contacts })))
}

fn broadcast_presence_update(state: &ServerState, changed_user_id: &str) {
    let notify_msg = json!({
        "type": "CLOUD_STATE_CHANGED",
        "user_id": changed_user_id
    })
    .to_string();

    for entry in state.peers.iter() {
        let _ = entry.value().tx.try_send(notify_msg.clone());
    }
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    let client_ip = extract_client_ip(&headers, addr);
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| handle_socket(socket, client_ip, state))
}

fn verify_registration(
    device_id: &str,
    ed25519_pubkey_hex: &str,
    timestamp: u64,
    signature_hex: &str,
) -> bool {
    // Anti-Replay protection: registration timestamp must be within 10 minutes of server clock
    let now = now_secs();
    if now.abs_diff(timestamp) > 600 {
        return false;
    }

    let Ok(pub_bytes) = hex::decode(ed25519_pubkey_hex) else {
        return false;
    };
    let Ok(pub_arr): Result<[u8; 32], _> = pub_bytes.try_into() else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(&pub_arr) else {
        return false;
    };

    let hash = blake3::hash(&pub_arr);
    let hex_hash = hash.to_hex().to_uppercase();
    let expected_id = format!(
        "RAY-{}-{}-{}",
        &hex_hash[0..4],
        &hex_hash[4..8],
        &hex_hash[8..12]
    );
    if device_id != expected_id {
        return false;
    }

    let Ok(sig_bytes) = hex::decode(signature_hex) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&sig_bytes) else {
        return false;
    };

    let msg = format!("RAYDROP_REGISTER:{device_id}:{timestamp}");
    verifying_key.verify(msg.as_bytes(), &sig).is_ok()
}

async fn handle_socket(socket: WebSocket, client_ip: String, state: ServerState) {
    let conn_id = Uuid::new_v4();
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = mpsc::channel::<String>(PEER_CHANNEL_CAPACITY);

    let writer_task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(20));
        ping_interval.tick().await;

        loop {
            tokio::select! {
                Some(msg) = rx.recv() => {
                    if ws_tx.send(Message::Text(msg)).await.is_err() {
                        break;
                    }
                }
                _ = ping_interval.tick() => {
                    if ws_tx.send(Message::Ping(vec![0x53, 0x49, 0x47])).await.is_err() {
                        break;
                    }
                }
                else => break,
            }
        }
    });

    let mut registered_id: Option<String> = None;
    let mut registered_pubkey: Option<String> = None;
    let mut registered_user_id: Option<String> = None;
    let mut rate_window = Instant::now();
    let mut msg_count_in_sec: u32 = 0;

    while let Some(Ok(msg)) = ws_rx.next().await {
        if rate_window.elapsed().as_secs() >= 1 {
            rate_window = Instant::now();
            msg_count_in_sec = 0;
        }
        msg_count_in_sec += 1;
        if msg_count_in_sec > MAX_WS_MSGS_PER_SEC {
            warn!("Rate limit exceeded on WebSocket from {client_ip}");
            break;
        }

        if let Message::Text(text) = msg {
            if text.len() > MAX_WS_MESSAGE_BYTES {
                break;
            }
            if let Ok(parsed) = serde_json::from_str::<SignalMessage>(&text) {
                match parsed {
                    SignalMessage::Register {
                        device_id,
                        alias_name,
                        ed25519_pubkey,
                        timestamp,
                        signature,
                        auth_token,
                        app_version,
                    } => {
                        if verify_registration(&device_id, &ed25519_pubkey, timestamp, &signature) {
                            let mut uid_opt = None;
                            let mut email_opt = None;
                            let safe_alias: String = alias_name.trim().chars().take(64).collect();
                            let safe_ver = app_version.map(|v| v.trim().chars().take(32).collect::<String>()).filter(|v| !v.is_empty());

                            if let Some(tok) = auth_token {
                                let conn = state.db.lock().unwrap();
                                if let Some(u) = authenticate_token(&conn, &tok) {
                                    let _ = conn.execute(
                                        "UPDATE devices SET last_ip = ?1, last_seen_at = ?2, app_version = COALESCE(?3, app_version) WHERE device_id = ?4 AND user_id = ?5",
                                        params![&client_ip, now_secs() as i64, &safe_ver, &device_id, &u.id],
                                    );
                                    uid_opt = Some(u.id);
                                    email_opt = Some(u.email);
                                }
                            }

                            info!(
                                "Peer registered: {device_id} ({safe_alias}, email={:?}) from {client_ip}",
                                email_opt
                            );
                            state.peers.insert(
                                device_id.clone(),
                                PeerSession {
                                    conn_id,
                                    user_id: uid_opt.clone(),
                                    user_email: email_opt,
                                    alias_name: safe_alias,
                                    ed25519_pubkey: ed25519_pubkey.clone(),
                                    tx: tx.clone(),
                                },
                            );
                            registered_id = Some(device_id.clone());
                            registered_pubkey = Some(ed25519_pubkey);
                            registered_user_id = uid_opt.clone();

                            let _ = tx.try_send(
                                json!({
                                    "type": "REGISTER_OK",
                                    "device_id": device_id,
                                    "public_ip": client_ip
                                })
                                .to_string(),
                            );

                            if let Some(ref uid) = uid_opt {
                                broadcast_presence_update(&state, uid);
                            }

                            // Flush any queued offline chat/ack messages for this device
                            let queued_msgs: Vec<(i64, String, String, String)> = {
                                let conn = state.db.lock().unwrap();
                                let cutoff = (now_secs() as i64) - 7 * 24 * 3600;
                                let _ = conn.execute(
                                    "DELETE FROM offline_relay_messages WHERE created_at < ?1",
                                    params![cutoff],
                                );
                                let mut rows_out = Vec::new();
                                if let Ok(mut stmt) = conn.prepare(
                                    "SELECT id, from_device_id, session_id, payload_json FROM offline_relay_messages WHERE target_device_id = ?1 ORDER BY id ASC LIMIT 200",
                                ) {
                                    if let Ok(iter) = stmt.query_map(params![&device_id], |r| {
                                        Ok((
                                            r.get::<_, i64>(0)?,
                                            r.get::<_, String>(1)?,
                                            r.get::<_, String>(2)?,
                                            r.get::<_, String>(3)?,
                                        ))
                                    }) {
                                        for row in iter.flatten() {
                                            rows_out.push(row);
                                        }
                                    }
                                }
                                rows_out
                            };

                            if !queued_msgs.is_empty() {
                                let tx_flush = tx.clone();
                                let db_flush = state.db.clone();
                                let dev_flush = device_id.clone();
                                tokio::spawn(async move {
                                    let mut delivered_ids = Vec::new();
                                    for (row_id, from_dev, sess_id, p_json) in queued_msgs {
                                        let msg_str = json!({
                                            "type": "RELAY_CONTROL",
                                            "session_id": sess_id,
                                            "from_device_id": from_dev,
                                            "target_device_id": dev_flush,
                                            "payload_json": p_json
                                        })
                                        .to_string();
                                        if tx_flush.send(msg_str).await.is_ok() {
                                            delivered_ids.push(row_id);
                                        } else {
                                            break;
                                        }
                                    }
                                    if !delivered_ids.is_empty() {
                                        let conn = db_flush.lock().unwrap();
                                        for rid in delivered_ids {
                                            let _ = conn.execute(
                                                "DELETE FROM offline_relay_messages WHERE id = ?1",
                                                params![rid],
                                            );
                                        }
                                    }
                                });
                            }
                        } else {
                            warn!("Invalid Ed25519 registration signature from {client_ip}");
                        }
                    }
                    SignalMessage::PeerLookup { target_device_id } => {
                        if registered_id.is_none() {
                            continue;
                        }
                        if let Some(peer) = state.peers.get(&target_device_id) {
                            let _ = tx.try_send(
                                json!({
                                    "type": "PEER_STATUS",
                                    "device_id": target_device_id,
                                    "alias_name": peer.alias_name,
                                    "ed25519_pubkey": peer.ed25519_pubkey,
                                    "is_online": true
                                })
                                .to_string(),
                            );
                        } else {
                            let _ = tx.try_send(
                                json!({
                                    "type": "PEER_STATUS",
                                    "device_id": target_device_id,
                                    "is_online": false
                                })
                                .to_string(),
                            );
                        }
                    }
                    SignalMessage::ConnectIntent {
                        session_id,
                        from_device_id,
                        from_alias,
                        from_ed25519_pubkey,
                        target_device_id,
                        lan_candidates,
                        wan_candidate,
                    } => {
                        // Anti-spoofing: sender must be cryptographically registered as `from_device_id`
                        let Some(ref authed_id) = registered_id else {
                            continue;
                        };
                        let Some(ref authed_pk) = registered_pubkey else {
                            continue;
                        };
                        if &from_device_id != authed_id || &from_ed25519_pubkey != authed_pk {
                            warn!("Blocked spoofed CONNECT_INTENT from {authed_id} claiming {from_device_id}");
                            continue;
                        }
                        if let Some(target) = state.peers.get(&target_device_id) {
                            let _ = target.tx.try_send(
                                json!({
                                    "type": "CONNECT_INTENT",
                                    "session_id": session_id,
                                    "from_device_id": from_device_id,
                                    "from_alias": from_alias,
                                    "from_ed25519_pubkey": from_ed25519_pubkey,
                                    "target_device_id": target_device_id,
                                    "lan_candidates": lan_candidates,
                                    "wan_candidate": wan_candidate
                                })
                                .to_string(),
                            );
                        }
                    }
                    SignalMessage::CandidateAnswer {
                        session_id,
                        from_device_id,
                        from_ed25519_pubkey,
                        target_device_id,
                        lan_candidates,
                        wan_candidate,
                    } => {
                        let Some(ref authed_id) = registered_id else {
                            continue;
                        };
                        let Some(ref authed_pk) = registered_pubkey else {
                            continue;
                        };
                        if &from_device_id != authed_id || &from_ed25519_pubkey != authed_pk {
                            warn!("Blocked spoofed CANDIDATE_ANSWER from {authed_id}");
                            continue;
                        }
                        if let Some(initiator) = state.peers.get(&target_device_id) {
                            let _ = initiator.tx.try_send(
                                json!({
                                    "type": "CANDIDATE_ANSWER",
                                    "session_id": session_id,
                                    "from_device_id": from_device_id,
                                    "from_ed25519_pubkey": from_ed25519_pubkey,
                                    "target_device_id": target_device_id,
                                    "lan_candidates": lan_candidates,
                                    "wan_candidate": wan_candidate
                                })
                                .to_string(),
                            );
                            let punch_msg = json!({
                                "type": "PUNCH_SYNC",
                                "session_id": session_id,
                                "peer_wan_candidate": wan_candidate
                            })
                            .to_string();
                            let _ = initiator.tx.try_send(punch_msg);
                        }
                    }
                    SignalMessage::RelayControl {
                        session_id,
                        from_device_id,
                        target_device_id,
                        payload_json,
                    } => {
                        let Some(ref authed_id) = registered_id else {
                            continue;
                        };
                        if &from_device_id != authed_id {
                            warn!("Blocked spoofed RELAY_CONTROL from {authed_id}");
                            continue;
                        }
                        if payload_json.len() > 16 * 1024 * 1024 {
                            warn!("Blocked oversized RELAY_CONTROL payload ({} bytes) from {authed_id}", payload_json.len());
                            continue;
                        }
                        if target_device_id == "__signal_http__" && session_id.starts_with("llm_bridge:http:") {
                            if let Ok(bytes) = hex::decode(&payload_json) {
                                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                                    if let Some(req_id) = val.get("req_id").and_then(|v| v.as_str()) {
                                        let status = val.get("status").and_then(|v| v.as_u64()).unwrap_or(502) as u16;
                                        let body = val.get("body").cloned().unwrap_or_else(|| json!({}));
                                        if let Some((_, tx)) = state.pending_llm_requests.remove(req_id) {
                                            let _ = tx.send((status, body));
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        if session_id.starts_with("remote:") {
                            let is_ended = hex::decode(&payload_json)
                                .ok()
                                .and_then(|b| String::from_utf8(b).ok())
                                .map(|s| s.contains("remote_session_ended"))
                                .unwrap_or(false);
                            if is_ended {
                                if state
                                    .active_rd_peers
                                    .get(&from_device_id)
                                    .map(|e| e.1 == session_id)
                                    .unwrap_or(false)
                                {
                                    state.active_rd_peers.remove(&from_device_id);
                                }
                                if state
                                    .active_rd_peers
                                    .get(&target_device_id)
                                    .map(|e| e.1 == session_id)
                                    .unwrap_or(false)
                                {
                                    state.active_rd_peers.remove(&target_device_id);
                                }
                            } else {
                                state.active_rd_peers.insert(
                                    from_device_id.clone(),
                                    (target_device_id.clone(), session_id.clone()),
                                );
                                state.active_rd_peers.insert(
                                    target_device_id.clone(),
                                    (from_device_id.clone(), session_id.clone()),
                                );
                            }
                        }

                        if let Some(target) = state.peers.get(&target_device_id) {
                            let msg_str = json!({
                                "type": "RELAY_CONTROL",
                                "session_id": session_id,
                                "from_device_id": from_device_id,
                                "target_device_id": target_device_id,
                                "payload_json": payload_json
                            })
                            .to_string();
                            if let Err(tokio::sync::mpsc::error::TrySendError::Full(msg)) =
                                target.tx.try_send(msg_str)
                            {
                                let target_tx = target.tx.clone();
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(5),
                                    target_tx.send(msg),
                                )
                                .await;
                            }
                        } else if session_id.starts_with("chat:")
                            || session_id.starts_with("chat_ack:")
                            || session_id.starts_with("chat_read:")
                            || session_id.starts_with("group_meta:")
                            || session_id.starts_with("grp_ctl:")
                        {
                            let conn = state.db.lock().unwrap();
                            let count: i64 = conn
                                .query_row(
                                    "SELECT COUNT(*) FROM offline_relay_messages WHERE target_device_id = ?1",
                                    params![&target_device_id],
                                    |r| r.get(0),
                                )
                                .unwrap_or(0);
                            if count < 200 {
                                let _ = conn.execute(
                                    "INSERT INTO offline_relay_messages (target_device_id, from_device_id, session_id, payload_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                                    params![
                                        &target_device_id,
                                        &from_device_id,
                                        &session_id,
                                        &payload_json,
                                        now_secs() as i64
                                    ],
                                );
                            }
                        }
                    }
                    SignalMessage::RegisterWebShare {
                        share_id,
                        sender_device_id,
                        sender_alias,
                        files,
                        total_bytes,
                    } => {
                        if let Some(ref authed_id) = registered_id {
                            if &sender_device_id == authed_id {
                                info!(
                                    "Registered Public Web Share {share_id} for peer {authed_id} ({} files, {total_bytes} bytes)",
                                    files.len()
                                );
                                state.web_shares.insert(
                                    share_id.clone(),
                                    WebShareSession {
                                        share_id,
                                        sender_device_id: authed_id.clone(),
                                        sender_alias,
                                        files,
                                        total_bytes,
                                        created_at: now_secs(),
                                    },
                                );
                            }
                        }
                    }
                    SignalMessage::UnregisterWebShare {
                        share_id,
                        sender_device_id,
                    } => {
                        if let Some(ref authed_id) = registered_id {
                            if &sender_device_id == authed_id {
                                info!("Unregistered Public Web Share {share_id} for {authed_id}");
                                state.web_shares.remove(&share_id);
                            }
                        }
                    }
                    SignalMessage::WebShareChunk {
                        download_id,
                        data_base64,
                    } => {
                        if let Some(tx) = state.pending_downloads.get(&download_id) {
                            use base64::Engine;
                            if let Ok(bytes) =
                                base64::engine::general_purpose::STANDARD.decode(data_base64)
                            {
                                let _ = tx.send(Ok(axum::body::Bytes::from(bytes))).await;
                            }
                        }
                    }
                    SignalMessage::WebShareEof { download_id } => {
                        state.pending_downloads.remove(&download_id);
                    }
                    SignalMessage::WebShareError { download_id, error } => {
                        if let Some((_, tx)) = state.pending_downloads.remove(&download_id) {
                            let _ = tx.send(Err(error)).await;
                        }
                    }
                }
            }
        }
    }

    if let Some(id) = registered_id {
        let is_current = if let Some(peer) = state.peers.get(&id) {
            peer.conn_id == conn_id
        } else {
            false
        };
        if is_current {
            state.peers.remove(&id);
            state.web_shares.retain(|_, v| v.sender_device_id != id);
            if let Some((_, (rd_peer_id, rd_sess_id))) = state.active_rd_peers.remove(&id) {
                state.active_rd_peers.remove(&rd_peer_id);
                if let Some(rd_target) = state.peers.get(&rd_peer_id) {
                    let end_payload = hex::encode(
                        json!({
                            "type": "remote_session_ended",
                            "reason": "Peer disconnected"
                        })
                        .to_string()
                        .as_bytes(),
                    );
                    let end_msg = json!({
                        "type": "RELAY_CONTROL",
                        "session_id": rd_sess_id,
                        "from_device_id": id,
                        "target_device_id": rd_peer_id,
                        "payload_json": end_payload
                    })
                    .to_string();
                    let _ = rd_target.tx.try_send(end_msg);
                }
            }
            info!("Peer disconnected: {id}");
            if let Some(uid) = registered_user_id {
                broadcast_presence_update(&state, &uid);
            }
        } else {
            info!("Stale peer session closed for {id}, keeping active connection.");
        }
    }
    writer_task.abort();
}

#[derive(Deserialize)]
struct AudioLibListQuery {
    kind: Option<String>,
    q: Option<String>,
}

#[derive(Deserialize)]
struct PublishAudioPackBody {
    kind: String,
    title: String,
    description: Option<String>,
    author_name: Option<String>,
    author_device_id: Option<String>,
    item_count: Option<i64>,
    payload_json: String,
}

#[derive(Deserialize)]
struct DeleteAudioPackQuery {
    device_id: Option<String>,
}

async fn list_public_audio_packs_handler(
    State(state): State<ServerState>,
    axum::extract::Query(query): axum::extract::Query<AudioLibListQuery>,
) -> impl IntoResponse {
    let kind_filter = query
        .kind
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s == "soundboard" || s == "voicechanger");
    let search_like = query
        .q
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let conn = state.db.lock().unwrap();
    let mut stmt = match conn.prepare(
        "SELECT id, kind, title, description, author_name, author_device_id, item_count, downloads, created_at
         FROM public_audio_packs
         WHERE (?1 IS NULL OR kind = ?1)
           AND (?2 IS NULL OR LOWER(title) LIKE ?2 OR LOWER(description) LIKE ?2 OR LOWER(author_name) LIKE ?2)
         ORDER BY downloads DESC, created_at DESC
         LIMIT 120",
    ) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {e}") })),
            )
                .into_response();
        }
    };

    let rows = stmt
        .query_map(rusqlite::params![kind_filter, search_like], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "kind": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "description": r.get::<_, String>(3)?,
                "author_name": r.get::<_, String>(4)?,
                "author_device_id": r.get::<_, String>(5)?,
                "item_count": r.get::<_, i64>(6)?,
                "downloads": r.get::<_, i64>(7)?,
                "created_at": r.get::<_, i64>(8)?,
            }))
        })
        .ok();

    let mut items = Vec::new();
    if let Some(iter) = rows {
        for item in iter.flatten() {
            items.push(item);
        }
    }

    (StatusCode::OK, Json(json!({ "items": items }))).into_response()
}

async fn publish_public_audio_pack_handler(
    State(state): State<ServerState>,
    Json(body): Json<PublishAudioPackBody>,
) -> impl IntoResponse {
    let kind = body.kind.trim().to_lowercase();
    if kind != "soundboard" && kind != "voicechanger" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "kind must be 'soundboard' or 'voicechanger'" })),
        )
            .into_response();
    }
    let title: String = body.title.trim().chars().take(120).collect();
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "title is required" })),
        )
            .into_response();
    }
    if body.payload_json.trim().is_empty()
        || serde_json::from_str::<serde_json::Value>(&body.payload_json).is_err()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "payload_json must be valid JSON" })),
        )
            .into_response();
    }

    let id = format!("pack_{}", uuid::Uuid::new_v4().simple());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let desc: String = body
        .description
        .unwrap_or_default()
        .trim()
        .chars()
        .take(400)
        .collect();
    let author_raw = body.author_name.unwrap_or_default();
    let author_trimmed: String = author_raw.trim().chars().take(80).collect();
    let author = if author_trimmed.is_empty() {
        "Raydrop User".to_string()
    } else {
        author_trimmed
    };
    let author_dev = body.author_device_id.unwrap_or_default().trim().to_string();
    let item_count = body.item_count.unwrap_or(1).max(1);

    let conn = state.db.lock().unwrap();
    if let Err(e) = conn.execute(
        "INSERT INTO public_audio_packs (id, kind, title, description, author_name, author_device_id, item_count, downloads, payload_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9)",
        rusqlite::params![id, kind, title, desc, author, author_dev, item_count, body.payload_json, now],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to publish pack: {e}") })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({ "ok": true, "id": id, "kind": kind, "title": title })),
    )
        .into_response()
}

async fn get_public_audio_pack_handler(
    State(state): State<ServerState>,
    Path(pack_id): Path<String>,
) -> impl IntoResponse {
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE public_audio_packs SET downloads = downloads + 1 WHERE id = ?1",
        rusqlite::params![pack_id],
    );
    let res = conn.query_row(
        "SELECT id, kind, title, description, author_name, item_count, downloads, payload_json, created_at
         FROM public_audio_packs WHERE id = ?1",
        rusqlite::params![pack_id],
        |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "kind": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "description": r.get::<_, String>(3)?,
                "author_name": r.get::<_, String>(4)?,
                "item_count": r.get::<_, i64>(5)?,
                "downloads": r.get::<_, i64>(6)?,
                "payload_json": r.get::<_, String>(7)?,
                "created_at": r.get::<_, i64>(8)?,
            }))
        },
    );

    match res {
        Ok(val) => (StatusCode::OK, Json(val)).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Audio pack not found" })),
        )
            .into_response(),
    }
}

async fn delete_public_audio_pack_handler(
    State(state): State<ServerState>,
    Path(pack_id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<DeleteAudioPackQuery>,
) -> impl IntoResponse {
    let dev_id = query.device_id.unwrap_or_default().trim().to_string();
    if dev_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "device_id is required" })),
        )
            .into_response();
    }
    let conn = state.db.lock().unwrap();
    let changed = conn
        .execute(
            "DELETE FROM public_audio_packs WHERE id = ?1 AND author_device_id = ?2 AND author_device_id != ''",
            rusqlite::params![pack_id, dev_id],
        )
        .unwrap_or(0);
    if changed == 0 {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Pack not found or unauthorized" })),
        )
            .into_response();
    }
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

fn ensure_personal_clipboard_workspace(conn: &Connection, user_id: &str) {
    let personal_id = format!("ws_personal_{user_id}");
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clipboard_workspaces WHERE owner_user_id = ?1 AND is_personal = 1",
            params![user_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let _ = conn.execute(
            "INSERT OR IGNORE INTO clipboard_workspaces (id, name, owner_user_id, is_personal, created_at)
             VALUES (?1, 'Personal clipboard', ?2, 1, ?3)",
            params![personal_id, user_id, now],
        );
    }
}

fn user_can_access_clipboard_workspace(conn: &Connection, ws_id: &str, user_id: &str) -> bool {
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clipboard_workspaces w
             LEFT JOIN clipboard_workspace_members m ON m.workspace_id = w.id AND m.user_id = ?2
             WHERE w.id = ?1 AND (w.owner_user_id = ?2 OR m.user_id IS NOT NULL)",
            params![ws_id, user_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    cnt > 0
}

fn build_workspace_members_json(
    state: &ServerState,
    conn: &Connection,
    ws_id: &str,
    owner_user_id: &str,
) -> Vec<serde_json::Value> {
    let mut member_ids: Vec<(String, String)> = vec![(owner_user_id.to_string(), "owner".to_string())];
    if let Ok(mut stmt) = conn.prepare(
        "SELECT user_id, role FROM clipboard_workspace_members WHERE workspace_id = ?1 ORDER BY added_at ASC",
    ) {
        if let Ok(rows) = stmt.query_map(params![ws_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (uid, role) in rows.flatten() {
                if uid != owner_user_id {
                    member_ids.push((uid, role));
                }
            }
        }
    }

    let mut result = Vec::new();
    for (uid, role) in member_ids {
        if let Ok((email, name)) = conn.query_row(
            "SELECT email, name FROM users WHERE id = ?1",
            params![uid],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ) {
            let mut online_devices: Vec<String> = Vec::new();
            let mut all_devices: Vec<String> = Vec::new();
            if let Ok(mut dstmt) =
                conn.prepare("SELECT device_id FROM devices WHERE user_id = ?1")
            {
                if let Ok(drows) = dstmt.query_map(params![uid], |r| r.get::<_, String>(0)) {
                    for did in drows.flatten() {
                        all_devices.push(did.clone());
                        if state.peers.contains_key(&did) {
                            online_devices.push(did);
                        }
                    }
                }
            }
            result.push(json!({
                "user_id": uid,
                "email": email,
                "name": name,
                "role": role,
                "online_device_ids": online_devices,
                "all_device_ids": all_devices,
            }));
        }
    }
    result
}

async fn list_clipboard_workspaces_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    ensure_personal_clipboard_workspace(&conn, &user.id);

    let mut workspaces = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT DISTINCT w.id, w.name, w.owner_user_id, w.is_personal, w.created_at
         FROM clipboard_workspaces w
         LEFT JOIN clipboard_workspace_members m ON m.workspace_id = w.id AND m.user_id = ?1
         WHERE w.owner_user_id = ?1 OR m.user_id IS NOT NULL
         ORDER BY w.is_personal DESC, w.created_at ASC",
    ) {
        if let Ok(rows) = stmt.query_map(params![user.id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get::<_, i64>(4)?,
            ))
        }) {
            for (id, name, owner_id, is_personal, created_at) in rows.flatten() {
                let members = build_workspace_members_json(&state, &conn, &id, &owner_id);
                workspaces.push(json!({
                    "id": id,
                    "name": name,
                    "owner_user_id": owner_id,
                    "is_personal": is_personal,
                    "created_at": created_at,
                    "members": members,
                }));
            }
        }
    }

    (StatusCode::OK, Json(json!({ "workspaces": workspaces }))).into_response()
}

#[derive(Deserialize)]
struct CreateClipboardWorkspaceBody {
    name: String,
}

async fn create_clipboard_workspace_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Json(body): Json<CreateClipboardWorkspaceBody>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let name: String = body.name.trim().chars().take(64).collect();
    if name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Workspace name is required" })),
        )
            .into_response();
    }
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    let id = format!("ws_{}", Uuid::new_v4().simple());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if let Err(e) = conn.execute(
        "INSERT INTO clipboard_workspaces (id, name, owner_user_id, is_personal, created_at)
         VALUES (?1, ?2, ?3, 0, ?4)",
        params![id, name, user.id, now],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("DB error: {e}") })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "workspace": {
                "id": id,
                "name": name,
                "owner_user_id": user.id,
                "is_personal": false,
                "created_at": now,
                "members": build_workspace_members_json(&state, &conn, &id, &user.id),
            }
        })),
    )
        .into_response()
}

async fn delete_clipboard_workspace_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path(ws_id): Path<String>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    let changed = conn
        .execute(
            "DELETE FROM clipboard_workspaces WHERE id = ?1 AND owner_user_id = ?2 AND is_personal = 0",
            params![ws_id, user.id],
        )
        .unwrap_or(0);
    if changed == 0 {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Cannot delete personal workspace or unauthorized" })),
        )
            .into_response();
    }
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

#[derive(Deserialize)]
struct InviteClipboardMemberBody {
    email: String,
}

async fn invite_clipboard_workspace_member_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path(ws_id): Path<String>,
    Json(body): Json<InviteClipboardMemberBody>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let email = body.email.trim().to_lowercase();
    if email.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Email user wajib diisi" })),
        )
            .into_response();
    }

    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    let is_owner: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clipboard_workspaces WHERE id = ?1 AND owner_user_id = ?2 AND is_personal = 0",
            params![ws_id, user.id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if is_owner == 0 {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Hanya pemilik shared workspace yang dapat mengundang user." })),
        )
            .into_response();
    }

    let target: Option<(String, String)> = conn
        .query_row(
            "SELECT id, name FROM users WHERE LOWER(email) = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .unwrap_or(None);

    let Some((target_uid, target_name)) = target else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Akun Raydrop dengan email tersebut tidak ditemukan." })),
        )
            .into_response();
    };

    if target_uid == user.id {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Anda sudah menjadi pemilik workspace ini." })),
        )
            .into_response();
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let _ = conn.execute(
        "INSERT OR IGNORE INTO clipboard_workspace_members (workspace_id, user_id, role, added_at)
         VALUES (?1, ?2, 'member', ?3)",
        params![ws_id, target_uid, now],
    );

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "invited_user": { "user_id": target_uid, "email": email, "name": target_name }
        })),
    )
        .into_response()
}

async fn remove_clipboard_workspace_member_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path((ws_id, member_user_id)): Path<(String, String)>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    let owner_id: Option<String> = conn
        .query_row(
            "SELECT owner_user_id FROM clipboard_workspaces WHERE id = ?1",
            params![ws_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);

    let Some(oid) = owner_id else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Workspace not found" })),
        )
            .into_response();
    };

    if oid != user.id && member_user_id != user.id {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let _ = conn.execute(
        "DELETE FROM clipboard_workspace_members WHERE workspace_id = ?1 AND user_id = ?2",
        params![ws_id, member_user_id],
    );
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

async fn list_clipboard_text_items_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path(ws_id): Path<String>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    if !user_can_access_clipboard_workspace(&conn, &ws_id, &user.id) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "No access to this workspace" })),
        )
            .into_response();
    }

    let mut items = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, workspace_id, user_id, author_name, device_id, title, content, created_at, updated_at
         FROM clipboard_text_items
         WHERE workspace_id = ?1
         ORDER BY updated_at DESC, created_at DESC
         LIMIT 150",
    ) {
        if let Ok(rows) = stmt.query_map(params![ws_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "workspace_id": r.get::<_, String>(1)?,
                "user_id": r.get::<_, String>(2)?,
                "author_name": r.get::<_, String>(3)?,
                "device_id": r.get::<_, String>(4)?,
                "title": r.get::<_, String>(5)?,
                "content": r.get::<_, String>(6)?,
                "created_at": r.get::<_, i64>(7)?,
                "updated_at": r.get::<_, i64>(8)?,
            }))
        }) {
            for item in rows.flatten() {
                items.push(item);
            }
        }
    }

    (StatusCode::OK, Json(json!({ "items": items }))).into_response()
}

#[derive(Deserialize)]
struct UpsertClipboardTextBody {
    id: Option<String>,
    title: Option<String>,
    content: String,
    author_name: Option<String>,
    device_id: Option<String>,
    created_at: Option<i64>,
}

async fn upsert_clipboard_text_item_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path(ws_id): Path<String>,
    Json(body): Json<UpsertClipboardTextBody>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    if body.content.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Text content cannot be empty" })),
        )
            .into_response();
    }

    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    if !user_can_access_clipboard_workspace(&conn, &ws_id, &user.id) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "No access to this workspace" })),
        )
            .into_response();
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let item_id = body
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("cpt_{}", Uuid::new_v4().simple()));
    let title: String = body.title.unwrap_or_default().trim().chars().take(120).collect();
    let author: String = body
        .author_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| user.name.clone())
        .trim()
        .chars()
        .take(64)
        .collect();
    let device_id = body.device_id.unwrap_or_default().trim().to_string();
    let created_at = body.created_at.unwrap_or(now);

    if let Err(e) = conn.execute(
        "INSERT INTO clipboard_text_items (id, workspace_id, user_id, author_name, device_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
           title = excluded.title,
           content = excluded.content,
           updated_at = excluded.updated_at",
        params![item_id, ws_id, user.id, author, device_id, title, body.content, created_at, now],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("DB error: {e}") })),
        )
            .into_response();
    }

    (StatusCode::OK, Json(json!({ "ok": true, "id": item_id }))).into_response()
}

async fn delete_clipboard_text_item_handler(
    headers: HeaderMap,
    State(state): State<ServerState>,
    Path((ws_id, item_id)): Path<(String, String)>,
) -> impl IntoResponse {
    let Some(token) = extract_bearer_token(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization Bearer token" })),
        )
            .into_response();
    };
    let conn = state.db.lock().unwrap();
    let Some(user) = authenticate_token(&conn, &token) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Session expired or invalid token" })),
        )
            .into_response();
    };

    if !user_can_access_clipboard_workspace(&conn, &ws_id, &user.id) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "No access to this workspace" })),
        )
            .into_response();
    }

    let _ = conn.execute(
        "DELETE FROM clipboard_text_items WHERE id = ?1 AND workspace_id = ?2",
        params![item_id, ws_id],
    );
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}
