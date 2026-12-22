use base64::Engine as _;
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader as StdBufReader};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceApiProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub model_id: String,
    pub base_gender: String,
    pub pitch_shift: i32,
    pub speed: f32,
    pub stability: i32,
    pub protect: f32,
    pub rms_mix: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceApiStatus {
    pub running: bool,
    pub port: u16,
    pub api_key: String,
    pub local_ip: String,
    pub tailscale_ip: Option<String>,
    pub public_url: Option<String>,
    pub voices_count: usize,
}

#[derive(Debug, Deserialize)]
struct ElevenLabsTtsRequest {
    text: String,
    #[serde(default)]
    voice_settings: Option<ElevenLabsVoiceSettings>,
}

#[derive(Debug, Deserialize)]
struct ElevenLabsVoiceSettings {
    stability: Option<f32>,
    similarity_boost: Option<f32>,
    pitch_shift: Option<i32>,
}

struct ServerHandle {
    port: u16,
    shutdown_tx: oneshot::Sender<()>,
    tunnel_child: Option<std::process::Child>,
}

struct VoiceApiShared {
    api_key: Mutex<String>,
    profiles: Mutex<Vec<VoiceApiProfile>>,
    public_url: Mutex<Option<String>>,
    server: Mutex<Option<ServerHandle>>,
}

static VOICE_API_SHARED: std::sync::OnceLock<Arc<VoiceApiShared>> = std::sync::OnceLock::new();

fn shared() -> &'static Arc<VoiceApiShared> {
    VOICE_API_SHARED.get_or_init(|| {
        let default_key = format!("rdv_{}", &uuid::Uuid::new_v4().simple().to_string()[..20]);
        Arc::new(VoiceApiShared {
            api_key: Mutex::new(default_key),
            profiles: Mutex::new(Vec::new()),
            public_url: Mutex::new(None),
            server: Mutex::new(None),
        })
    })
}

fn detect_network_ips() -> (String, Option<String>) {
    let mut local_ip = "127.0.0.1".to_string();
    let mut tailscale_ip: Option<String> = None;
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if v4.is_loopback() {
                    continue;
                }
                let octets = v4.octets();
                if octets[0] == 100 && (64..=127).contains(&octets[1]) {
                    tailscale_ip = Some(v4.to_string());
                } else if name.to_lowercase().contains("tailscale") {
                    tailscale_ip = Some(v4.to_string());
                } else if local_ip == "127.0.0.1" {
                    local_ip = v4.to_string();
                }
            }
        }
    }
    (local_ip, tailscale_ip)
}

fn check_auth(headers: &HashMap<String, String>, expected: &str) -> bool {
    if expected.trim().is_empty() {
        return true;
    }
    if let Some(xi) = headers.get("xi-api-key") {
        if xi.trim() == expected.trim() {
            return true;
        }
    }
    if let Some(auth) = headers.get("authorization") {
        if let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            if tok.trim() == expected.trim() {
                return true;
            }
        }
    }
    false
}

async fn synthesize_base_tts_data_url(text: &str) -> Result<String, String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Empty text".to_string());
    }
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
    for (idx, chunk) in chunks.into_iter().take(6).enumerate() {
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
    let b64 = base64::engine::general_purpose::STANDARD.encode(mp3_bytes);
    Ok(format!("data:audio/mpeg;base64,{}", b64))
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    status_text: &str,
    content_type: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nConnection: close\r\n\r\n",
        status,
        status_text,
        content_type,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

async fn handle_http_conn(mut stream: TcpStream, st: Arc<VoiceApiShared>) {
    let mut buf = vec![0u8; 65536];
    let n = match stream.read(&mut buf).await {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req_raw = String::from_utf8_lossy(&buf[..n]);
    let (head_part, mut body_part) = match req_raw.split_once("\r\n\r\n") {
        Some((h, b)) => (h, b.as_bytes().to_vec()),
        None => return,
    };

    let mut lines = head_part.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    if method.eq_ignore_ascii_case("OPTIONS") {
        write_http_response(&mut stream, 204, "No Content", "text/plain", b"").await;
        return;
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while body_part.len() < content_len && body_part.len() < 1_048_576 {
        let mut extra = vec![0u8; 8192];
        match stream.read(&mut extra).await {
            Ok(0) | Err(_) => break,
            Ok(m) => body_part.extend_from_slice(&extra[..m]),
        }
    }

    if path == "/health" {
        let json = serde_json::json!({ "ok": true, "service": "raydrop-voice-api" }).to_string();
        write_http_response(&mut stream, 200, "OK", "application/json", json.as_bytes()).await;
        return;
    }

    let expected = st.api_key.lock().map(|g| g.clone()).unwrap_or_default();
    if !check_auth(&headers, &expected) {
        let err = serde_json::json!({ "detail": "Invalid API key" }).to_string();
        write_http_response(&mut stream, 401, "Unauthorized", "application/json", err.as_bytes()).await;
        return;
    }

    if method.eq_ignore_ascii_case("GET") && path == "/v1/voices" {
        let list = st.profiles.lock().map(|g| g.clone()).unwrap_or_default();
        let voices: Vec<serde_json::Value> = list
            .into_iter()
            .map(|p| {
                serde_json::json!({
                    "voice_id": p.id,
                    "name": p.name,
                    "category": "generated",
                    "description": p.description,
                    "labels": {
                        "gender": p.base_gender,
                        "model_id": p.model_id
                    },
                    "settings": {
                        "stability": (p.stability as f32) / 7.0,
                        "similarity_boost": p.protect * 2.0,
                        "pitch_shift": p.pitch_shift,
                        "speed": p.speed
                    }
                })
            })
            .collect();
        let json = serde_json::json!({ "voices": voices }).to_string();
        write_http_response(&mut stream, 200, "OK", "application/json", json.as_bytes()).await;
        return;
    }

    if method.eq_ignore_ascii_case("POST") && path.starts_with("/v1/text-to-speech/") {
        let voice_id = path.trim_start_matches("/v1/text-to-speech/").split('?').next().unwrap_or("");
        let req: ElevenLabsTtsRequest = match serde_json::from_slice(&body_part) {
            Ok(r) => r,
            Err(e) => {
                let err = serde_json::json!({ "detail": format!("Invalid JSON: {e}") }).to_string();
                write_http_response(&mut stream, 400, "Bad Request", "application/json", err.as_bytes()).await;
                return;
            }
        };
        if req.text.trim().is_empty() {
            let err = serde_json::json!({ "detail": "text is required" }).to_string();
            write_http_response(&mut stream, 400, "Bad Request", "application/json", err.as_bytes()).await;
            return;
        }

        let profile = st.profiles.lock().ok().and_then(|list| {
            list.iter()
                .find(|p| p.id == voice_id || p.model_id == voice_id)
                .cloned()
        });
        let (model_id, mut pitch, mut stability, mut protect, rms_mix) = match profile {
            Some(p) => (p.model_id, p.pitch_shift, p.stability, p.protect, p.rms_mix),
            None => (voice_id.to_string(), 0, 5, 0.45, 0.15),
        };
        if let Some(vs) = req.voice_settings {
            if let Some(p) = vs.pitch_shift {
                pitch = p;
            }
            if let Some(s) = vs.stability {
                stability = ((s.clamp(0.0, 1.0) * 6.0).round() as i32 + 1).clamp(1, 7);
            }
            if let Some(sim) = vs.similarity_boost {
                protect = (sim.clamp(0.0, 1.0) * 0.5).clamp(0.05, 0.5);
            }
        }

        let raw_tts_url = match synthesize_base_tts_data_url(&req.text).await {
            Ok(u) => u,
            Err(e) => {
                let err = serde_json::json!({ "detail": format!("Base TTS error: {e}") }).to_string();
                write_http_response(&mut stream, 500, "Internal Server Error", "application/json", err.as_bytes()).await;
                return;
            }
        };
        let converted_url = match crate::ai_voice_engine::ai_voice_tts_convert_with_params(
            raw_tts_url,
            model_id,
            Some(pitch),
            Some(stability),
            Some(protect),
            Some(rms_mix),
        )
        .await
        {
            Ok(u) => u,
            Err(e) => {
                let err = serde_json::json!({ "detail": format!("RVC error: {e}") }).to_string();
                write_http_response(&mut stream, 500, "Internal Server Error", "application/json", err.as_bytes()).await;
                return;
            }
        };

        let b64 = converted_url
            .split_once("base64,")
            .map(|(_, b)| b.trim())
            .unwrap_or("");
        match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(wav_bytes) => {
                write_http_response(&mut stream, 200, "OK", "audio/wav", &wav_bytes).await;
            }
            Err(e) => {
                let err = serde_json::json!({ "detail": format!("Decode error: {e}") }).to_string();
                write_http_response(&mut stream, 500, "Internal Server Error", "application/json", err.as_bytes()).await;
            }
        }
        return;
    }

    let err = serde_json::json!({ "detail": "Not found" }).to_string();
    write_http_response(&mut stream, 404, "Not Found", "application/json", err.as_bytes()).await;
}

fn current_status() -> VoiceApiStatus {
    let st = shared();
    let (local_ip, tailscale_ip) = detect_network_ips();
    let srv = st.server.lock().ok();
    let (running, port) = srv
        .as_ref()
        .and_then(|g| g.as_ref().map(|h| (true, h.port)))
        .unwrap_or((false, 17890));
    let api_key = st.api_key.lock().map(|g| g.clone()).unwrap_or_default();
    let public_url = st.public_url.lock().ok().and_then(|g| g.clone());
    let voices_count = st.profiles.lock().map(|g| g.len()).unwrap_or(0);
    VoiceApiStatus {
        running,
        port,
        api_key,
        local_ip,
        tailscale_ip,
        public_url,
        voices_count,
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn voice_api_get_status() -> Result<VoiceApiStatus, String> {
    Ok(current_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn voice_api_sync_profiles(profiles: Vec<VoiceApiProfile>) -> Result<usize, String> {
    let st = shared();
    let len = profiles.len();
    if let Ok(mut guard) = st.profiles.lock() {
        *guard = profiles;
    }
    Ok(len)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn voice_api_set_config(api_key: Option<String>, public_url: Option<String>) -> Result<VoiceApiStatus, String> {
    let st = shared();
    if let Some(k) = api_key {
        if let Ok(mut g) = st.api_key.lock() {
            *g = k.trim().to_string();
        }
    }
    if let Some(u) = public_url {
        let trimmed = u.trim().to_string();
        if let Ok(mut g) = st.public_url.lock() {
            *g = if trimmed.is_empty() { None } else { Some(trimmed) };
        }
    }
    Ok(current_status())
}

fn managed_cloudflared_path() -> Result<PathBuf, String> {
    let base = BaseDirs::new()
        .map(|b| b.data_local_dir().join("raydrop").join("bin"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-bin"));
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let name = if cfg!(target_os = "windows") {
        "cloudflared.exe"
    } else {
        "cloudflared"
    };
    Ok(base.join(name))
}

async fn find_or_install_cloudflared() -> Result<String, String> {
    if let Ok(p) = managed_cloudflared_path() {
        if p.is_file() {
            return Ok(p.to_string_lossy().to_string());
        }
    }
    for candidate in ["cloudflared", "/opt/homebrew/bin/cloudflared", "/usr/local/bin/cloudflared"] {
        let mut probe = tokio::process::Command::new(candidate);
        probe.arg("--version");
        #[cfg(target_os = "windows")]
        probe.creation_flags(0x08000000);
        if let Ok(out) = probe.output().await {
            if out.status.success() {
                return Ok(candidate.to_string());
            }
        }
    }

    let url = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe",
        ("linux", "aarch64") => "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm64",
        ("linux", _) => "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64",
        _ => return Err("Silakan install cloudflared (brew install cloudflared) untuk Auto Tunnel di macOS.".to_string()),
    };

    let target = managed_cloudflared_path()?;
    let tmp = target.with_extension("tmp");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh cloudflared: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Gagal mengunduh cloudflared: HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().to_string())
}

fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '|' || c == ')')
        .unwrap_or(rest.len());
    let candidate = &rest[..end];
    if candidate.contains(".trycloudflare.com") {
        Some(candidate.trim_end_matches('/').to_string())
    } else {
        None
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn voice_api_start(port: Option<u16>, auto_tunnel: Option<bool>) -> Result<VoiceApiStatus, String> {
    voice_api_stop().await?;
    let target_port = port.unwrap_or(17890);
    let st = shared().clone();
    let addr = SocketAddr::from(([0, 0, 0, 0], target_port));
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("Gagal bind port {}: {}", target_port, e))?;

    let (tx, mut rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    if let Ok((stream, _)) = accepted {
                        let st_c = st.clone();
                        tokio::spawn(async move {
                            handle_http_conn(stream, st_c).await;
                        });
                    }
                }
            }
        }
    });

    let mut tunnel_child: Option<std::process::Child> = None;
    let should_tunnel = auto_tunnel.unwrap_or(true);
    let has_manual_public = shared()
        .public_url
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .map(|u| !u.trim().is_empty() && !u.contains(".trycloudflare.com"))
        .unwrap_or(false);

    if should_tunnel && !has_manual_public {
        if let Ok(cf_bin) = find_or_install_cloudflared().await {
            let mut cmd = std::process::Command::new(&cf_bin);
            cmd.args([
                "tunnel",
                "--url",
                &format!("http://127.0.0.1:{}", target_port),
                "--no-autoupdate",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            if let Ok(mut child) = cmd.spawn() {
                let (url_tx, url_rx) = oneshot::channel::<String>();
                let url_tx_shared = Arc::new(Mutex::new(Some(url_tx)));

                if let Some(stderr) = child.stderr.take() {
                    let tx_ref = url_tx_shared.clone();
                    std::thread::spawn(move || {
                        let reader = StdBufReader::new(stderr);
                        for line in reader.lines().map_while(Result::ok) {
                            if let Some(found) = extract_trycloudflare_url(&line) {
                                if let Ok(mut g) = shared().public_url.lock() {
                                    *g = Some(found.clone());
                                }
                                if let Ok(mut t) = tx_ref.lock() {
                                    if let Some(sender) = t.take() {
                                        let _ = sender.send(found);
                                    }
                                }
                            }
                        }
                    });
                }
                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), url_rx).await;
                tunnel_child = Some(child);
            }
        }
    }

    if let Ok(mut guard) = shared().server.lock() {
        *guard = Some(ServerHandle {
            port: target_port,
            shutdown_tx: tx,
            tunnel_child,
        });
    }
    Ok(current_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn voice_api_stop() -> Result<VoiceApiStatus, String> {
    shutdown_sync();
    Ok(current_status())
}

pub fn shutdown_sync() {
    let st = shared();
    if let Ok(mut guard) = st.server.lock() {
        if let Some(mut h) = guard.take() {
            let _ = h.shutdown_tx.send(());
            if let Some(ref mut child) = h.tunnel_child {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    if let Ok(mut g) = st.public_url.lock() {
        if g.as_deref().map(|u| u.contains(".trycloudflare.com")).unwrap_or(false) {
            *g = None;
        }
    }
}
