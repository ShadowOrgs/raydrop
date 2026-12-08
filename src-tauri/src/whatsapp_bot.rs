use crate::ai_agent::{
    build_persona_system_prompt, chat_plain_llm, chat_with_mcp_tools_with_media, load_ai_mcp_config,
    transcribe_audio_file,
};
use crate::db::storage::{now_unix_secs, resolve_app_data_dir, Database};
use crate::state::AppState;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use crate::runtime::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;
use tracing::{info, warn};

const WA_CONFIG_KEY: &str = "wa_bot_config_json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaGroupEntry {
    pub jid: String,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WhatsAppBotConfig {
    pub enabled: bool,
    pub dm_mode: String, // "all" | "selected" | "off"
    pub allowed_numbers: Vec<String>,
    pub group_mode: String, // "exclude_all" | "selected" | "all"
    pub allowed_groups: Vec<WaGroupEntry>,
    pub group_require_mention: bool,
    pub allow_self_chat: bool,
    pub owner_numbers: Vec<String>,
    pub reply_delay_ms: u64,
    pub bot_role_prompt: String,
}

impl Default for WhatsAppBotConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            dm_mode: "all".to_string(),
            allowed_numbers: Vec::new(),
            group_mode: "exclude_all".to_string(),
            allowed_groups: Vec::new(),
            group_require_mention: true,
            allow_self_chat: true,
            owner_numbers: Vec::new(),
            reply_delay_ms: 1200,
            bot_role_prompt: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WhatsAppBotStatus {
    pub worker_running: bool,
    pub connected: bool,
    pub connecting: bool,
    pub phone: Option<String>,
    pub name: Option<String>,
    pub qr_data_url: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaKnowledgeDoc {
    pub id: String,
    pub title: String,
    pub filename: String,
    pub content: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaCommand {
    pub id: String,
    pub trigger: String,
    pub description: String,
    pub mode: String, // "static" | "ai_prompt"
    pub response_template: String,
    pub owner_only: bool,
    pub enabled: bool,
    pub created_at: u64,
}

pub struct WhatsAppBotManager {
    pub status: Mutex<WhatsAppBotStatus>,
    stdin_tx: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    child_pid: Mutex<Option<u32>>,
    pending_groups: Mutex<HashMap<String, oneshot::Sender<Result<Vec<Value>, String>>>>,
    pending_sends: Mutex<HashMap<String, oneshot::Sender<Result<(), String>>>>,
    logs: Mutex<VecDeque<String>>,
}

impl Default for WhatsAppBotManager {
    fn default() -> Self {
        Self {
            status: Mutex::new(WhatsAppBotStatus::default()),
            stdin_tx: Mutex::new(None),
            child_pid: Mutex::new(None),
            pending_groups: Mutex::new(HashMap::new()),
            pending_sends: Mutex::new(HashMap::new()),
            logs: Mutex::new(VecDeque::with_capacity(100)),
        }
    }
}

impl WhatsAppBotManager {
    fn push_log(&self, line: String) {
        if let Ok(mut guard) = self.logs.lock() {
            if guard.len() >= 100 {
                guard.pop_front();
            }
            guard.push_back(line);
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut tx_g) = self.stdin_tx.lock() {
            if let Some(tx) = tx_g.as_ref() {
                let _ = tx.send(json!({ "action": "disconnect" }).to_string());
            }
            *tx_g = None;
        }
        if let Ok(mut pid_g) = self.child_pid.lock() {
            if let Some(pid) = pid_g.take() {
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/PID", &pid.to_string()])
                        .creation_flags(CREATE_NO_WINDOW)
                        .output();
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = std::process::Command::new("kill")
                        .args(["-TERM", &pid.to_string()])
                        .output();
                }
            }
        }
        if let Ok(mut st) = self.status.lock() {
            st.worker_running = false;
            st.connected = false;
            st.connecting = false;
        }
    }
}

pub fn normalize_phone_digits(raw: &str) -> String {
    let base = raw.split('@').next().unwrap_or(raw);
    let base = base.split(':').next().unwrap_or(base);
    let digits: String = base.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return String::new();
    }
    if let Some(rest) = digits.strip_prefix('0') {
        format!("62{}", rest)
    } else {
        digits
    }
}

fn phone_matches_list(phone_digits: &str, list: &[String]) -> bool {
    if phone_digits.is_empty() {
        return false;
    }
    let norm = normalize_phone_digits(phone_digits);
    list.iter().any(|entry| {
        let e = normalize_phone_digits(entry);
        !e.is_empty() && e == norm
    })
}

pub fn load_wa_config(db: &Database) -> WhatsAppBotConfig {
    match db.get_setting(WA_CONFIG_KEY) {
        Ok(Some(raw)) => serde_json::from_str(&raw).unwrap_or_default(),
        _ => WhatsAppBotConfig::default(),
    }
}

pub fn save_wa_config_db(db: &Database, cfg: &WhatsAppBotConfig) -> Result<(), String> {
    let raw = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
    db.set_setting(WA_CONFIG_KEY, &raw)
}

const EMBEDDED_WA_INDEX_MJS: &str = include_str!("../../wa-bridge/index.mjs");
const EMBEDDED_WA_PARSE_DOC_MJS: &str = include_str!("../../wa-bridge/parse-doc.mjs");
const EMBEDDED_WA_PACKAGE_JSON: &str = include_str!("../../wa-bridge/package.json");
const EMBEDDED_WA_PACKAGE_LOCK: &str = include_str!("../../wa-bridge/package-lock.json");

fn resolve_wa_bridge_dir(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("wa-bridge"));
        candidates.push(res_dir.join("_up_").join("wa-bridge"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("wa-bridge"));
            candidates.push(dir.join("resources").join("wa-bridge"));
            candidates.push(dir.join("_up_").join("wa-bridge"));
        }
    }
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        candidates.push(PathBuf::from(manifest_dir).join("..").join("wa-bridge"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("wa-bridge"));
        candidates.push(cwd.join("..").join("wa-bridge"));
    }
    candidates
        .into_iter()
        .find(|p| p.join("index.mjs").exists())
}

fn sync_wa_bridge_file(dest_dir: &std::path::Path, src_dir: Option<&PathBuf>, filename: &str, embedded: &str) -> Result<(), String> {
    let content = src_dir
        .and_then(|d| std::fs::read_to_string(d.join(filename)).ok())
        .unwrap_or_else(|| embedded.to_string());
    let dest_path = dest_dir.join(filename);
    let needs_write = match std::fs::read_to_string(&dest_path) {
        Ok(existing) => existing != content,
        Err(_) => true,
    };
    if needs_write {
        std::fs::write(&dest_path, content)
            .map_err(|e| format!("Gagal menulis {}: {}", dest_path.display(), e))?;
    }
    Ok(())
}

fn prepare_wa_bridge_runtime_dir(
    app: &AppHandle,
    state: Option<&Arc<AppState>>,
    fresh_path: &str,
) -> Result<PathBuf, String> {
    let bundled_dir = resolve_wa_bridge_dir(app);
    // In dev workspace where node_modules already exists alongside source, reuse it directly
    if let Some(ref dir) = bundled_dir {
        if dir.join("node_modules").join("@whiskeysockets").exists()
            && dir.join("parse-doc.mjs").exists()
        {
            return Ok(dir.clone());
        }
    }

    // In production (or clean workspace), extract/sync wa-bridge scripts into writable app data dir
    let runtime_dir = resolve_app_data_dir()?.join("wa-bridge");
    std::fs::create_dir_all(&runtime_dir)
        .map_err(|e| format!("Gagal membuat folder wa-bridge runtime: {}", e))?;

    sync_wa_bridge_file(&runtime_dir, bundled_dir.as_ref(), "index.mjs", EMBEDDED_WA_INDEX_MJS)?;
    sync_wa_bridge_file(&runtime_dir, bundled_dir.as_ref(), "parse-doc.mjs", EMBEDDED_WA_PARSE_DOC_MJS)?;
    sync_wa_bridge_file(&runtime_dir, bundled_dir.as_ref(), "package.json", EMBEDDED_WA_PACKAGE_JSON)?;
    sync_wa_bridge_file(&runtime_dir, bundled_dir.as_ref(), "package-lock.json", EMBEDDED_WA_PACKAGE_LOCK)?;

    if !runtime_dir.join("node_modules").join("@whiskeysockets").exists() {
        if let Some(st) = state {
            st.whatsapp_bot
                .push_log("Installing WhatsApp Bridge dependencies (first-time setup)...".to_string());
        }
        let output = {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                std::process::Command::new("cmd")
                    .args(["/C", "npm", "install", "--omit=dev"])
                    .current_dir(&runtime_dir)
                    .env("PATH", fresh_path)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::process::Command::new("npm")
                    .args(["install", "--omit=dev"])
                    .current_dir(&runtime_dir)
                    .env("PATH", fresh_path)
                    .output()
            }
        }
        .map_err(|e| format!("Gagal menjalankan npm install untuk wa-bridge: {e}"))?;

        if !output.status.success() {
            let err_txt = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Gagal install dependensi wa-bridge (npm install --omit=dev): {}",
                if err_txt.is_empty() { "unknown error".to_string() } else { err_txt }
            ));
        }
    }

    Ok(runtime_dir)
}

fn find_node_executable(fresh_path: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("where")
            .arg("node")
            .env("PATH", fresh_path)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|s| s.trim().to_string())
                .find(|s| !s.is_empty());
            if line.is_some() {
                return line;
            }
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        let out = std::process::Command::new("which")
            .arg("node")
            .env("PATH", fresh_path)
            .output()
            .ok()?;
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|s| s.trim().to_string())
                .find(|s| !s.is_empty());
        }
        None
    }
}

pub fn ensure_wa_bridge_worker(app: &AppHandle, state: &Arc<AppState>) -> Result<(), String> {
    if state.whatsapp_bot.stdin_tx.lock().unwrap().is_some() {
        return Ok(());
    }

    let fresh_path = crate::llm_bridge::get_fresh_system_path();
    let node_bin = find_node_executable(&fresh_path)
        .ok_or_else(|| "Node.js tidak ditemukan di sistem. Silakan install Node.js LTS terlebih dahulu.".to_string())?;
    let bridge_dir = prepare_wa_bridge_runtime_dir(app, Some(state), &fresh_path)?;

    let auth_dir = resolve_app_data_dir()?.join("wa-session");
    let _ = std::fs::create_dir_all(&auth_dir);

    let mut cmd = std::process::Command::new(&node_bin);
    cmd.arg(bridge_dir.join("index.mjs"))
        .current_dir(&bridge_dir)
        .env("PATH", &fresh_path)
        .env("WA_AUTH_DIR", auth_dir.to_string_lossy().to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn wa-bridge: {e}"))?;
    let pid = child.id();
    *state.whatsapp_bot.child_pid.lock().unwrap() = Some(pid);

    let stdin = child.stdin.take().ok_or("No stdin on wa-bridge")?;
    let stdout = child.stdout.take().ok_or("No stdout on wa-bridge")?;
    let stderr = child.stderr.take();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    *state.whatsapp_bot.stdin_tx.lock().unwrap() = Some(tx);
    if let Ok(mut st) = state.whatsapp_bot.status.lock() {
        st.worker_running = true;
        st.last_error = None;
    }

    // Writer thread
    std::thread::spawn(move || {
        let mut writer = stdin;
        for line in rx {
            if writer.write_all(line.as_bytes()).is_err() {
                break;
            }
            if writer.write_all(b"\n").is_err() {
                break;
            }
            let _ = writer.flush();
        }
    });

    // Stderr logger thread
    if let Some(err_stream) = stderr {
        let st_err = state.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(err_stream);
            for line in reader.lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    st_err.whatsapp_bot.push_log(format!("[stderr] {}", line));
                }
            }
        });
    }

    // Stdout event reader thread
    let app_c = app.clone();
    let st_c = state.clone();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match ev_type {
                "ready" => {
                    st_c.whatsapp_bot.push_log("wa-bridge worker ready".to_string());
                }
                "log" => {
                    if let Some(m) = val.get("message").and_then(|v| v.as_str()) {
                        st_c.whatsapp_bot.push_log(m.to_string());
                    }
                }
                "qr" => {
                    let qr_url = val
                        .get("qr_data_url")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    if let Ok(mut st) = st_c.whatsapp_bot.status.lock() {
                        st.qr_data_url = qr_url.clone();
                        st.connecting = true;
                        st.connected = false;
                    }
                    let _ = app_c.emit("wa_status_changed", st_c.whatsapp_bot.status.lock().unwrap().clone());
                }
                "status" => {
                    let connected = val.get("connected").and_then(|v| v.as_bool()).unwrap_or(false);
                    let connecting = val.get("connecting").and_then(|v| v.as_bool()).unwrap_or(false);
                    let phone = val.get("phone").and_then(|v| v.as_str()).map(|s| s.to_string());
                    let name = val.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
                    let qr_data_url = val
                        .get("qr_data_url")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let last_error = val
                        .get("last_error")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());

                    if let Ok(mut st) = st_c.whatsapp_bot.status.lock() {
                        st.connected = connected;
                        st.connecting = connecting;
                        st.phone = phone;
                        st.name = name;
                        st.qr_data_url = qr_data_url;
                        st.last_error = last_error;
                    }
                    let _ = app_c.emit("wa_status_changed", st_c.whatsapp_bot.status.lock().unwrap().clone());

                    if connected {
                        // Sync LIDs for configured allowed_numbers and owner_numbers
                        let cfg = load_wa_config(&st_c.db);
                        let mut phones = cfg.allowed_numbers.clone();
                        phones.extend(cfg.owner_numbers.clone());
                        if !phones.is_empty() {
                            send_worker_cmd(&st_c, json!({ "action": "sync_lids", "phones": phones }));
                        }
                    }
                }
                "groups_list" => {
                    let req_id = val.get("req_id").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(tx) = st_c.whatsapp_bot.pending_groups.lock().unwrap().remove(req_id) {
                        if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
                            let _ = tx.send(Err(err.to_string()));
                        } else {
                            let groups = val
                                .get("groups")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let _ = tx.send(Ok(groups));
                        }
                    }
                }
                "send_result" => {
                    let req_id = val.get("req_id").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some(tx) = st_c.whatsapp_bot.pending_sends.lock().unwrap().remove(req_id) {
                        if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                            let _ = tx.send(Ok(()));
                        } else {
                            let err = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Send failed")
                                .to_string();
                            let _ = tx.send(Err(err));
                        }
                    }
                }
                "incoming_message" => {
                    let app_m = app_c.clone();
                    let st_m = st_c.clone();
                    let payload = val.clone();
                    crate::runtime::spawn(async move {
                        handle_incoming_wa_message(app_m, st_m, payload).await;
                    });
                }
                _ => {}
            }
        }

        let _ = child.wait();
        *st_c.whatsapp_bot.stdin_tx.lock().unwrap() = None;
        *st_c.whatsapp_bot.child_pid.lock().unwrap() = None;
        if let Ok(mut st) = st_c.whatsapp_bot.status.lock() {
            st.worker_running = false;
            st.connected = false;
            st.connecting = false;
        }
        let _ = app_c.emit("wa_status_changed", st_c.whatsapp_bot.status.lock().unwrap().clone());
    });

    Ok(())
}

pub fn send_worker_cmd(state: &Arc<AppState>, payload: Value) -> bool {
    if let Ok(guard) = state.whatsapp_bot.stdin_tx.lock() {
        if let Some(tx) = guard.as_ref() {
            return tx.send(payload.to_string()).is_ok();
        }
    }
    false
}

fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.len() <= max_bytes {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max_bytes).min(text.len());
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = text.len();
        }
        chunks.push(&text[start..end]);
        start = end;
    }
    chunks
}

async fn send_wa_image_reply(
    state: &Arc<AppState>,
    chat_jid: &str,
    image_path: &str,
    caption: &str,
    quoted_key: Option<&Value>,
    quoted_msg: Option<&Value>,
) {
    let req_id = format!("wai_{}", uuid::Uuid::new_v4().simple());
    let (tx, rx) = oneshot::channel();
    state
        .whatsapp_bot
        .pending_sends
        .lock()
        .unwrap()
        .insert(req_id.clone(), tx);

    let cmd = json!({
        "action": "send_message",
        "req_id": req_id,
        "chat_jid": chat_jid,
        "text": caption,
        "image_path": image_path,
        "quoted_key": quoted_key,
        "quoted_message": quoted_msg,
    });
    if !send_worker_cmd(state, cmd) {
        state.whatsapp_bot.pending_sends.lock().unwrap().remove(&req_id);
        return;
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(20), rx).await;
}

fn extract_send_image_tags(reply: &str, out_images: &mut Vec<String>, is_owner: bool) -> String {
    let kb_img_root = resolve_app_data_dir()
        .ok()
        .map(|d| d.join("wa-knowledge-images"))
        .and_then(|d| std::fs::canonicalize(d).ok());
    let mut cleaned_lines = Vec::new();
    for line in reply.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[SEND_IMAGE:") {
            if let Some(path_str) = rest.strip_suffix(']') {
                let p = path_str.trim();
                let path_obj = std::path::Path::new(p);
                if !p.is_empty() && path_obj.exists() {
                    let allowed = if is_owner {
                        true
                    } else if let (Some(root), Ok(canon)) = (&kb_img_root, std::fs::canonicalize(path_obj)) {
                        canon.starts_with(root)
                    } else {
                        false
                    };
                    if allowed {
                        out_images.push(p.to_string());
                        continue;
                    }
                }
            }
        }
        cleaned_lines.push(line);
    }
    cleaned_lines.join("\n").trim().to_string()
}

async fn send_wa_text_reply(
    state: &Arc<AppState>,
    chat_jid: &str,
    text: &str,
    quoted_key: Option<&Value>,
    quoted_msg: Option<&Value>,
) {
    for (idx, chunk) in split_utf8_chunks(text, 3500).into_iter().enumerate() {
        if chunk.trim().is_empty() {
            continue;
        }
        let req_id = format!("was_{}", uuid::Uuid::new_v4().simple());
        let (tx, rx) = oneshot::channel();
        state
            .whatsapp_bot
            .pending_sends
            .lock()
            .unwrap()
            .insert(req_id.clone(), tx);

        let cmd = json!({
            "action": "send_message",
            "req_id": req_id,
            "chat_jid": chat_jid,
            "text": chunk,
            "quoted_key": if idx == 0 { quoted_key } else { None },
            "quoted_message": if idx == 0 { quoted_msg } else { None },
        });
        if !send_worker_cmd(state, cmd) {
            state.whatsapp_bot.pending_sends.lock().unwrap().remove(&req_id);
            break;
        }
        match tokio::time::timeout(std::time::Duration::from_secs(15), rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => {
                state
                    .whatsapp_bot
                    .push_log(format!("Reply failed to {}: {}", chat_jid, e));
                warn!("WA send failed to {}: {}", chat_jid, e);
            }
            _ => {
                state.whatsapp_bot.pending_sends.lock().unwrap().remove(&req_id);
            }
        }
    }
}

fn list_knowledge_docs(db: &Database) -> Result<Vec<WaKnowledgeDoc>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, title, filename, content, created_at FROM wa_knowledge_docs ORDER BY created_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(WaKnowledgeDoc {
                id: r.get(0)?,
                title: r.get(1)?,
                filename: r.get(2)?,
                content: r.get(3)?,
                created_at: r.get::<_, i64>(4)? as u64,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    for r in rows {
        list.push(r.map_err(|e| e.to_string())?);
    }
    Ok(list)
}

fn chunk_text_with_overlap(text: &str, max_chars: usize, overlap: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").trim().to_string();
    if normalized.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = normalized.chars().collect();
    if chars.len() <= max_chars {
        return vec![normalized];
    }
    let mut chunks = Vec::new();
    let mut idx = 0usize;
    while idx < chars.len() {
        let end = (idx + max_chars).min(chars.len());
        let mut slice_end = end;
        if end < chars.len() {
            let search_start = idx + (max_chars / 2);
            for pos in (search_start..end).rev() {
                if chars[pos] == '\n' || chars[pos] == '.' || chars[pos] == '?' || chars[pos] == '!' {
                    slice_end = pos + 1;
                    break;
                }
            }
        }
        let chunk_str: String = chars[idx..slice_end].iter().collect();
        let trimmed = chunk_str.trim().to_string();
        if !trimmed.is_empty() {
            chunks.push(trimmed);
        }
        if slice_end >= chars.len() {
            break;
        }
        let step = (slice_end - idx).saturating_sub(overlap).max(max_chars / 2).max(1);
        idx += step;
    }
    chunks
}

fn tokenize_for_rag(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for raw in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
    {
        tokens.push(raw.to_string());
        if let Some(stem) = raw.strip_suffix("nya") {
            if stem.len() >= 3 {
                tokens.push(stem.to_string());
            }
        }
        if raw.contains("bayar") || raw.contains("payment") {
            tokens.push("bayar".to_string());
            tokens.push("pembayaran".to_string());
            tokens.push("payment".to_string());
        }
        if raw == "qr" || raw.contains("qris") {
            tokens.push("qris".to_string());
        }
    }
    tokens
}

fn insert_knowledge_doc_with_chunks(
    db: &Database,
    title: &str,
    filename: &str,
    content: &str,
) -> Result<(), String> {
    let doc_id = format!("wak_{}", uuid::Uuid::new_v4().simple());
    let now = now_unix_secs() as i64;
    let chunks = chunk_text_with_overlap(content, 1200, 200);
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO wa_knowledge_docs (id, title, filename, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![doc_id, title, filename, content, now],
    )
    .map_err(|e| e.to_string())?;
    for (i, ch) in chunks.into_iter().enumerate() {
        let cid = format!("wakc_{}_{}", doc_id, i);
        let _ = conn.execute(
            "INSERT INTO wa_knowledge_chunks (id, doc_id, chunk_index, content) VALUES (?1, ?2, ?3, ?4)",
            params![cid, doc_id, i as i64, ch],
        );
    }
    Ok(())
}

fn retrieve_knowledge_context(db: &Database, query: &str) -> String {
    let query_terms = tokenize_for_rag(query);
    let rows: Vec<(String, String)> = {
        let Ok(conn) = db.conn.lock() else {
            return String::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT d.title, c.content FROM wa_knowledge_chunks c JOIN wa_knowledge_docs d ON d.id = c.doc_id",
        ) else {
            return String::new();
        };
        let Ok(mapped) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) else {
            return String::new();
        };
        mapped.filter_map(Result::ok).collect()
    };

    if rows.is_empty() {
        // Fallback for any pre-chunking docs
        let docs = list_knowledge_docs(db).unwrap_or_default();
        if docs.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        for doc in docs.into_iter().take(4) {
            let snip: String = doc.content.chars().take(1500).collect();
            out.push_str(&format!("### [Knowledge: {}]\n{}\n\n", doc.title, snip));
        }
        return out;
    }

    let mut scored: Vec<(usize, String, String)> = rows
        .into_iter()
        .map(|(title, content)| {
            let hay = format!("{} {}", title, content).to_lowercase();
            let score = if query_terms.is_empty() {
                1
            } else {
                query_terms.iter().filter(|t| hay.contains(t.as_str())).count()
            };
            (score, title, content)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out = String::new();
    for (_, title, chunk) in scored.into_iter().take(6) {
        out.push_str(&format!("### [Knowledge: {}]\n{}\n\n", title, chunk));
    }
    out
}

fn list_wa_commands_db(db: &Database) -> Result<Vec<WaCommand>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, trigger, description, mode, response_template, owner_only, enabled, created_at FROM wa_commands ORDER BY trigger ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(WaCommand {
                id: r.get(0)?,
                trigger: r.get(1)?,
                description: r.get(2)?,
                mode: r.get(3)?,
                response_template: r.get(4)?,
                owner_only: r.get::<_, i64>(5)? != 0,
                enabled: r.get::<_, i64>(6)? != 0,
                created_at: r.get::<_, i64>(7)? as u64,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    for r in rows {
        list.push(r.map_err(|e| e.to_string())?);
    }
    Ok(list)
}

fn load_wa_chat_history(db: &Database, chat_jid: &str, limit: usize) -> Vec<Value> {
    let Ok(conn) = db.conn.lock() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT role, content FROM wa_chat_history WHERE chat_jid = ?1 ORDER BY created_at DESC LIMIT ?2",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![chat_jid, limit as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    }) else {
        return Vec::new();
    };
    let mut items: Vec<(String, String)> = rows.filter_map(Result::ok).collect();
    items.reverse();
    items
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect()
}

fn insert_wa_chat_message(db: &Database, chat_jid: &str, role: &str, content: &str, sender_name: &str) {
    if let Ok(conn) = db.conn.lock() {
        let id = format!("wam_{}", uuid::Uuid::new_v4().simple());
        let _ = conn.execute(
            "INSERT INTO wa_chat_history (id, chat_jid, role, content, sender_name, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, chat_jid, role, content, sender_name, now_unix_secs() as i64],
        );
    }
}

async fn handle_incoming_wa_message(app: AppHandle, state: Arc<AppState>, val: Value) {
    let chat_jid = val.get("chat_jid").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let sender_phone = val.get("sender_phone").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let sender_name = val.get("sender_name").and_then(|v| v.as_str()).unwrap_or("User").to_string();
    let is_group = val.get("is_group").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_from_me = val.get("is_from_me").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_mentioned = val.get("is_mentioned").and_then(|v| v.as_bool()).unwrap_or(false);
    let text = val.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let media_kind = val.get("media_kind").and_then(|v| v.as_str()).unwrap_or("");
    let media_path = val.get("media_path").and_then(|v| v.as_str()).unwrap_or("");
    let image_data_url = val.get("image_data_url").and_then(|v| v.as_str());
    let file_name = val.get("file_name").and_then(|v| v.as_str()).unwrap_or("");
    let extracted_text = val.get("extracted_text").and_then(|v| v.as_str()).unwrap_or("");
    let raw_key = val.get("raw_key");
    let raw_msg_stub = val.get("raw_message_stub");

    if chat_jid.is_empty()
        || (text.is_empty() && media_kind.is_empty())
        || chat_jid == "status@broadcast"
        || chat_jid.ends_with("@broadcast")
        || chat_jid.ends_with("@newsletter")
    {
        return;
    }

    let cfg = load_wa_config(&state.db);
    if !cfg.enabled {
        return;
    }

    if is_from_me && !cfg.allow_self_chat {
        return;
    }

    // Apply Group / DM filtering rules
    if is_group {
        match cfg.group_mode.as_str() {
            "exclude_all" => return,
            "selected" => {
                if !cfg.allowed_groups.iter().any(|g| g.jid == chat_jid) {
                    return;
                }
            }
            "all" => {}
            _ => return,
        }
        if cfg.group_require_mention && !is_mentioned && !text.starts_with('/') {
            return;
        }
    } else if !is_from_me {
        match cfg.dm_mode.as_str() {
            "off" => return,
            "selected" => {
                if !phone_matches_list(&sender_phone, &cfg.allowed_numbers) {
                    return;
                }
            }
            "all" => {}
            _ => return,
        }
    }

    let is_owner = is_from_me || phone_matches_list(&sender_phone, &cfg.owner_numbers);
    state.whatsapp_bot.push_log(format!(
        "Incoming [{}] {} ({}): {}",
        if is_group { "GROUP" } else { "DM" },
        sender_name,
        if sender_phone.is_empty() { &chat_jid } else { &sender_phone },
        text.chars().take(80).collect::<String>()
    ));

    // Check custom /commands
    let mut effective_prompt = text.clone();
    if text.starts_with('/') {
        let first_word = text.split_whitespace().next().unwrap_or("").to_lowercase();
        let args = text[first_word.len()..].trim().to_string();
        let commands = list_wa_commands_db(&state.db).unwrap_or_default();
        if let Some(cmd) = commands.into_iter().find(|c| c.enabled && c.trigger.to_lowercase() == first_word) {
            if cmd.owner_only && !is_owner {
                send_wa_text_reply(
                    &state,
                    &chat_jid,
                    "Maaf, perintah ini hanya dapat digunakan oleh Owner/Admin.",
                    raw_key,
                    raw_msg_stub,
                )
                .await;
                return;
            }
            if cmd.mode == "static" {
                let reply = cmd.response_template.replace("{args}", &args).replace("{sender}", &sender_name);
                send_wa_text_reply(&state, &chat_jid, &reply, raw_key, raw_msg_stub).await;
                return;
            }
            effective_prompt = format!(
                "[Command {} triggered]\nInstruction: {}\nUser input: {}",
                cmd.trigger, cmd.response_template, args
            );
        }
    }

    // Typing indicator + natural anti-ban delay
    send_worker_cmd(&state, json!({ "action": "send_typing", "chat_jid": chat_jid }));
    if cfg.reply_delay_ms > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(cfg.reply_delay_ms.min(5000))).await;
    }

    let ai_cfg = load_ai_mcp_config(&state.db);

    // Enrich prompt with incoming Image / Voice Note / Document content
    if media_kind == "document" && !file_name.is_empty() {
        let doc_note = if !extracted_text.is_empty() {
            format!("[User sent file: {}]\nExtracted content:\n{}", file_name, extracted_text)
        } else {
            format!("[User sent file: {} (saved at {})]", file_name, media_path)
        };
        effective_prompt = if effective_prompt.is_empty() {
            doc_note
        } else {
            format!("{}\n\n{}", effective_prompt, doc_note)
        };
    } else if media_kind == "audio" && !media_path.is_empty() {
        let transcript = transcribe_audio_file(&ai_cfg, media_path).await;
        let voice_note = match transcript {
            Ok(t) if !t.is_empty() => format!("[Voice Note Transcript]: {}", t),
            _ => format!("[User sent a voice note saved at: {}]", media_path),
        };
        effective_prompt = if effective_prompt.is_empty() {
            voice_note
        } else {
            format!("{}\n\n{}", effective_prompt, voice_note)
        };
    } else if media_kind == "image" {
        if effective_prompt.is_empty() {
            effective_prompt = "Tolong lihat dan jelaskan gambar yang saya kirim ini.".to_string();
        }
        if is_owner && !media_path.is_empty() {
            effective_prompt = format!("{}\n\n[Attached Image: {}]", effective_prompt, media_path);
        }
    }

    let knowledge_ctx = retrieve_knowledge_context(&state.db, &effective_prompt);
    let mut history = load_wa_chat_history(&state.db, &chat_jid, 14);

    let sender_label = if sender_phone.is_empty() {
        sender_name.clone()
    } else {
        format!("{} ({})", sender_name, sender_phone)
    };

    let mut sys_prompt = build_persona_system_prompt(&ai_cfg);
    if !cfg.bot_role_prompt.trim().is_empty() {
        sys_prompt.push_str("\n\nWhatsApp Bot Role & Instructions:\n");
        sys_prompt.push_str(cfg.bot_role_prompt.trim());
    }
    if !knowledge_ctx.is_empty() {
        sys_prompt.push_str("\n\nRelevant Knowledge Base:\n");
        sys_prompt.push_str(&knowledge_ctx);
        if knowledge_ctx.contains("Saved Path:") {
            sys_prompt.push_str("\nIf the user requests an image from the Knowledge Base (such as QRIS, pricelist, or catalog), include `[SEND_IMAGE:<Saved Path>]` on its own line in your reply to send that image.\n");
        }
    }
    sys_prompt.push_str(&format!(
        "\n\nSender: {} | Channel: {}",
        sender_label,
        if is_group { "WhatsApp Group" } else { "WhatsApp DM" }
    ));

    let mut out_images: Vec<String> = Vec::new();
    let reply_res = if is_owner {
        let owner_prompt = format!(
            "[WhatsApp Owner Message from {}]\n{}\n\n{}",
            sender_label,
            if knowledge_ctx.is_empty() { String::new() } else { format!("Knowledge Base:\n{}\n", knowledge_ctx) },
            effective_prompt
        );
        chat_with_mcp_tools_with_media(
            &app,
            &state,
            &ai_cfg,
            &mut history,
            &owner_prompt,
            &mut out_images,
        )
        .await
    } else {
        // Non-owner / Customer / Group: strict sandbox without PC/SSH/MCP tools (supports Vision images!)
        chat_plain_llm(&ai_cfg, &sys_prompt, &history, &effective_prompt, image_data_url).await
    };

    match reply_res {
        Ok(raw_reply) => {
            let reply = extract_send_image_tags(&raw_reply, &mut out_images, is_owner);
            if !reply.trim().is_empty() || !out_images.is_empty() {
                insert_wa_chat_message(&state.db, &chat_jid, "user", &text, &sender_name);
                if !reply.trim().is_empty() {
                    insert_wa_chat_message(&state.db, &chat_jid, "assistant", &reply, &ai_cfg.persona_name);
                    send_wa_text_reply(&state, &chat_jid, &reply, raw_key, raw_msg_stub).await;
                }
                for img_path in out_images {
                    send_wa_image_reply(&state, &chat_jid, &img_path, "", raw_key, raw_msg_stub).await;
                }
            }
        }
        Err(err) => {
            state.whatsapp_bot.push_log(format!("LLM error: {}", err));
            warn!("WhatsApp bot LLM error: {}", err);
        }
    }
}

pub fn auto_start_whatsapp_bot_if_enabled(app: AppHandle, state: Arc<AppState>) {
    let cfg = load_wa_config(&state.db);
    if !cfg.enabled {
        return;
    }
    let app_c = app.clone();
    let st_c = state.clone();
    crate::runtime::spawn(async move {
        if let Err(e) = ensure_wa_bridge_worker(&app_c, &st_c) {
            st_c.whatsapp_bot.push_log(format!("Auto-start skipped: {}", e));
            return;
        }
        send_worker_cmd(&st_c, json!({ "action": "connect" }));
        info!("WhatsApp Bot auto-started from saved config");
    });
}

// ============================================================================
// Tauri Commands
// ============================================================================

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_get_status(state: State<'_, Arc<AppState>>) -> WhatsAppBotStatus {
    state.whatsapp_bot.status.lock().unwrap().clone()
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_get_config(state: State<'_, Arc<AppState>>) -> WhatsAppBotConfig {
    load_wa_config(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_save_config(
    state: State<'_, Arc<AppState>>,
    config: WhatsAppBotConfig,
) -> Result<WhatsAppBotConfig, String> {
    save_wa_config_db(&state.db, &config)?;
    let mut phones = config.allowed_numbers.clone();
    phones.extend(config.owner_numbers.clone());
    if !phones.is_empty() {
        send_worker_cmd(state.inner(), json!({ "action": "sync_lids", "phones": phones }));
    }
    Ok(config)
}

pub async fn connect_wa_bot(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<WhatsAppBotStatus, String> {
    let st = state.clone();
    let app_c = app.clone();
    tokio::task::spawn_blocking(move || ensure_wa_bridge_worker(&app_c, &st))
        .await
        .map_err(|e| format!("Task join error: {e}"))??;
    send_worker_cmd(state, serde_json::json!({ "action": "connect" }));
    Ok(state.whatsapp_bot.status.lock().unwrap().clone())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn wa_connect(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<WhatsAppBotStatus, String> {
    let st = state.inner().clone();
    let app_c = app.clone();
    tokio::task::spawn_blocking(move || ensure_wa_bridge_worker(&app_c, &st))
        .await
        .map_err(|e| format!("Task join error: {e}"))??;
    send_worker_cmd(state.inner(), json!({ "action": "connect" }));
    Ok(state.whatsapp_bot.status.lock().unwrap().clone())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_disconnect(state: State<'_, Arc<AppState>>) -> WhatsAppBotStatus {
    send_worker_cmd(state.inner(), json!({ "action": "disconnect" }));
    state.whatsapp_bot.status.lock().unwrap().clone()
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_logout(state: State<'_, Arc<AppState>>) -> WhatsAppBotStatus {
    send_worker_cmd(state.inner(), json!({ "action": "logout" }));
    state.whatsapp_bot.status.lock().unwrap().clone()
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn wa_list_groups(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Value>, String> {
    let req_id = format!("wag_{}", uuid::Uuid::new_v4().simple());
    let (tx, rx) = oneshot::channel();
    state
        .whatsapp_bot
        .pending_groups
        .lock()
        .unwrap()
        .insert(req_id.clone(), tx);

    if !send_worker_cmd(state.inner(), json!({ "action": "list_groups", "req_id": req_id })) {
        state.whatsapp_bot.pending_groups.lock().unwrap().remove(&req_id);
        return Err("WhatsApp worker is not running.".to_string());
    }

    tokio::time::timeout(std::time::Duration::from_secs(15), rx)
        .await
        .map_err(|_| {
            state.whatsapp_bot.pending_groups.lock().unwrap().remove(&req_id);
            "Timed out fetching WhatsApp groups.".to_string()
        })?
        .map_err(|_| "Group fetch channel closed.".to_string())?
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_list_knowledge(state: State<'_, Arc<AppState>>) -> Result<Vec<WaKnowledgeDoc>, String> {
    list_knowledge_docs(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_add_knowledge(
    state: State<'_, Arc<AppState>>,
    title: String,
    filename: String,
    content: String,
) -> Result<Vec<WaKnowledgeDoc>, String> {
    let eff_title = if title.trim().is_empty() { filename.clone() } else { title.trim().to_string() };
    insert_knowledge_doc_with_chunks(&state.db, &eff_title, filename.trim(), &content)?;
    list_knowledge_docs(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn wa_add_knowledge_file(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    file_path: String,
    title: Option<String>,
) -> Result<Vec<WaKnowledgeDoc>, String> {
    let st = state.inner().clone();
    let app_c = app.clone();
    tokio::task::spawn_blocking(move || {
        let p = PathBuf::from(&file_path);
        let fname = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document")
            .to_string();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let eff_title = title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| p.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname).to_string());

        let content = if matches!(ext.as_str(), "txt" | "md" | "markdown" | "csv" | "json" | "log" | "yaml" | "yml") {
            std::fs::read_to_string(&p).map_err(|e| format!("Failed to read file: {e}"))?
        } else if matches!(ext.as_str(), "pdf" | "docx" | "xlsx" | "xls") {
            let fresh_path = crate::llm_bridge::get_fresh_system_path();
            let node_bin = find_node_executable(&fresh_path)
                .ok_or_else(|| "Node.js diperlukan untuk parsing PDF/DOCX/XLSX.".to_string())?;
            let bridge_dir = prepare_wa_bridge_runtime_dir(&app_c, None, &fresh_path)?;
            let mut cmd = std::process::Command::new(&node_bin);
            cmd.arg(bridge_dir.join("parse-doc.mjs"))
                .arg(&file_path)
                .current_dir(&bridge_dir)
                .env("PATH", &fresh_path);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = cmd.output().map_err(|e| format!("Failed to run doc parser: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let parsed: Value = serde_json::from_str(&stdout)
                .map_err(|_| format!("Document parser error: {}", String::from_utf8_lossy(&out.stderr)))?;
            if !parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Err(parsed
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Failed to parse document")
                    .to_string());
            }
            parsed.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string()
        } else if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif") {
            let kb_img_dir = resolve_app_data_dir()?.join("wa-knowledge-images");
            let _ = std::fs::create_dir_all(&kb_img_dir);
            let dest = kb_img_dir.join(format!("{}_{}", now_unix_secs(), fname));
            std::fs::copy(&p, &dest).map_err(|e| format!("Failed to copy image: {e}"))?;
            format!("[Image Knowledge Asset: {}]\nType: image\nFilename: {}\nSaved Path: {}", eff_title, fname, dest.to_string_lossy())
        } else {
            return Err(format!("Format file '.{}' belum didukung.", ext));
        };

        if content.trim().is_empty() {
            return Err("Dokumen tidak memiliki teks yang bisa diekstrak.".to_string());
        }
        insert_knowledge_doc_with_chunks(&st.db, &eff_title, &fname, &content)?;
        list_knowledge_docs(&st.db)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_delete_knowledge(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Vec<WaKnowledgeDoc>, String> {
    {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM wa_knowledge_chunks WHERE doc_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM wa_knowledge_docs WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    list_knowledge_docs(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_list_commands(state: State<'_, Arc<AppState>>) -> Result<Vec<WaCommand>, String> {
    list_wa_commands_db(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_save_command(
    state: State<'_, Arc<AppState>>,
    id: Option<String>,
    trigger: String,
    description: String,
    mode: String,
    response_template: String,
    owner_only: bool,
    enabled: bool,
) -> Result<Vec<WaCommand>, String> {
    let mut trig = trigger.trim().to_lowercase();
    if trig.is_empty() {
        return Err("Trigger command tidak boleh kosong.".to_string());
    }
    if !trig.starts_with('/') {
        trig = format!("/{}", trig);
    }
    let cid = id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("wac_{}", uuid::Uuid::new_v4().simple()));
    let now = now_unix_secs() as i64;
    {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO wa_commands (id, trigger, description, mode, response_template, owner_only, enabled, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET trigger=?2, description=?3, mode=?4, response_template=?5, owner_only=?6, enabled=?7",
            params![
                cid,
                trig,
                description.trim(),
                if mode == "ai_prompt" { "ai_prompt" } else { "static" },
                response_template,
                if owner_only { 1 } else { 0 },
                if enabled { 1 } else { 0 },
                now,
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    list_wa_commands_db(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_delete_command(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Vec<WaCommand>, String> {
    {
        let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM wa_commands WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
    }
    list_wa_commands_db(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn wa_get_logs(state: State<'_, Arc<AppState>>) -> Vec<String> {
    state
        .whatsapp_bot
        .logs
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}
