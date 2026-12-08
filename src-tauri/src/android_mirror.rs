use crate::db::storage::resolve_app_data_dir;
use crate::runtime::{AppHandle, Emitter, State};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::Mutex as AsyncMutex;
#[allow(unused_imports)]
use tracing::info;

static INSTALL_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();

#[derive(Default)]
pub struct AndroidMirrorState {
    pub active_children: Mutex<HashMap<String, Child>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidMirrorToolsStatus {
    pub scrcpy_installed: bool,
    pub adb_installed: bool,
    pub scrcpy_path: Option<String>,
    pub adb_path: Option<String>,
    pub scrcpy_version: Option<String>,
    pub install_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdbDeviceInfo {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub product: String,
    pub transport_type: String, // "usb" | "wifi"
    pub is_mirroring: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScrcpyLaunchOptions {
    pub serial: String,
    pub max_size: Option<u32>,
    pub max_fps: Option<u32>,
    pub video_bit_rate: Option<String>,
    pub turn_screen_off: bool,
    pub stay_awake: bool,
    pub no_audio: bool,
    pub always_on_top: bool,
    pub show_touches: bool,
    pub read_only: bool,
}

fn hidden_cmd(bin: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(bin);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn tools_base_dir() -> PathBuf {
    resolve_app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("tools")
        .join("scrcpy")
}

fn find_binary_in_dir(dir: &Path, bin_name: &str) -> Option<PathBuf> {
    if !dir.exists() {
        return None;
    }
    let direct = dir.join(bin_name);
    if direct.is_file() {
        return Some(direct);
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let sub = p.join(bin_name);
                if sub.is_file() {
                    return Some(sub);
                }
            }
        }
    }
    None
}

fn find_in_system_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_tool_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let scrcpy_bin = if cfg!(target_os = "windows") {
        "scrcpy.exe"
    } else {
        "scrcpy"
    };
    let adb_bin = if cfg!(target_os = "windows") {
        "adb.exe"
    } else {
        "adb"
    };
    let local_dir = tools_base_dir();

    let scrcpy = find_binary_in_dir(&local_dir, scrcpy_bin)
        .or_else(|| find_in_system_path(scrcpy_bin));
    let adb = find_binary_in_dir(&local_dir, adb_bin).or_else(|| find_in_system_path(adb_bin));
    (scrcpy, adb)
}

fn detect_tools_status() -> AndroidMirrorToolsStatus {
    let (scrcpy, adb) = resolve_tool_paths();
    let scrcpy_version = scrcpy.as_ref().and_then(|p| {
        let out = hidden_cmd(&p.to_string_lossy()).arg("--version").output().ok()?;
        let txt = String::from_utf8_lossy(&out.stdout);
        txt.lines().next().map(|l| l.trim().to_string())
    });

    AndroidMirrorToolsStatus {
        scrcpy_installed: scrcpy.is_some(),
        adb_installed: adb.is_some(),
        scrcpy_path: scrcpy.map(|p| p.to_string_lossy().to_string()),
        adb_path: adb.map(|p| p.to_string_lossy().to_string()),
        scrcpy_version,
        install_dir: tools_base_dir().to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub fn android_mirror_get_tools_status() -> AndroidMirrorToolsStatus {
    detect_tools_status()
}

#[tauri::command]
pub async fn android_mirror_install_tools(
    app: AppHandle,
) -> Result<AndroidMirrorToolsStatus, String> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = app;
        return Err("Android Mirror (scrcpy) is only supported on Desktop.".to_string());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let lock = INSTALL_LOCK.get_or_init(|| AsyncMutex::new(()));
        let _guard = lock.lock().await;

        let current = detect_tools_status();
        if current.scrcpy_installed && current.adb_installed {
            let _ = app.emit(
                "android_mirror_install_progress",
                json!({ "status": "completed", "percent": 100, "message": "scrcpy & adb already installed" }),
            );
            return Ok(current);
        }

        let _ = app.emit(
            "android_mirror_install_progress",
            json!({ "status": "resolving", "percent": 5, "message": "Fetching latest Genymobile/scrcpy release..." }),
        );

        #[cfg(target_os = "macos")]
        {
            let _ = app.emit(
                "android_mirror_install_progress",
                json!({ "status": "downloading", "percent": 30, "message": "Installing scrcpy & android-platform-tools via Homebrew..." }),
            );
            let out = tokio::task::spawn_blocking(|| {
                hidden_cmd("brew")
                    .args(["install", "scrcpy", "android-platform-tools"])
                    .output()
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Homebrew failed: {e}. Install Homebrew or run `brew install scrcpy android-platform-tools`."))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            let st = detect_tools_status();
            let _ = app.emit(
                "android_mirror_install_progress",
                json!({ "status": "completed", "percent": 100, "message": "Installed via Homebrew" }),
            );
            return Ok(st);
        }

        #[cfg(not(target_os = "macos"))]
        {
            use futures_util::StreamExt;
            use tokio::io::AsyncWriteExt;

            let client = reqwest::Client::builder()
                .user_agent("Raydrop-Desktop-App")
                .timeout(std::time::Duration::from_secs(180))
                .build()
                .map_err(|e| e.to_string())?;

            let release_json: serde_json::Value = client
                .get("https://api.github.com/repos/Genymobile/scrcpy/releases/latest")
                .send()
                .await
                .map_err(|e| format!("Failed to fetch scrcpy release info: {e}"))?
                .json()
                .await
                .map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;

            let want_prefix = if cfg!(target_os = "windows") {
                "scrcpy-win64-"
            } else if cfg!(target_arch = "aarch64") {
                "scrcpy-linux-aarch64-"
            } else {
                "scrcpy-linux-x86_64-"
            };
            let want_ext = if cfg!(target_os = "windows") {
                ".zip"
            } else {
                ".tar.gz"
            };

            let assets = release_json["assets"]
                .as_array()
                .ok_or("No assets found in latest Genymobile/scrcpy release")?;
            let asset = assets
                .iter()
                .find(|a| {
                    let name = a["name"].as_str().unwrap_or("");
                    name.starts_with(want_prefix) && name.ends_with(want_ext)
                })
                .ok_or_else(|| {
                    format!(
                        "No matching scrcpy asset found ({want_prefix}*{want_ext}) in latest release"
                    )
                })?;

            let asset_name = asset["name"].as_str().unwrap_or("scrcpy.archive");
            let download_url = asset["browser_download_url"]
                .as_str()
                .ok_or("Missing browser_download_url")?;

            let install_dir = tools_base_dir();
            let _ = std::fs::create_dir_all(&install_dir);
            let archive_path = install_dir.join(asset_name);

            let resp = client
                .get(download_url)
                .send()
                .await
                .map_err(|e| format!("Failed to download {asset_name}: {e}"))?;
            let total = resp.content_length().unwrap_or(0);

            let mut file = tokio::fs::File::create(&archive_path)
                .await
                .map_err(|e| e.to_string())?;
            let mut stream = resp.bytes_stream();
            let mut downloaded: u64 = 0;
            let mut last_pct: u64 = 0;

            while let Some(chunk_res) = stream.next().await {
                let chunk = chunk_res.map_err(|e| format!("Download stream error: {e}"))?;
                file.write_all(&chunk).await.map_err(|e| e.to_string())?;
                downloaded += chunk.len() as u64;
                if total > 0 {
                    let pct = ((downloaded * 85) / total).min(85) + 5;
                    if pct >= last_pct + 5 {
                        last_pct = pct;
                        let _ = app.emit(
                            "android_mirror_install_progress",
                            json!({
                                "status": "downloading",
                                "percent": pct,
                                "message": format!("Downloading {asset_name} ({:.1} MB)...", downloaded as f64 / 1_048_576.0)
                            }),
                        );
                    }
                }
            }
            file.flush().await.map_err(|e| e.to_string())?;
            drop(file);

            let _ = app.emit(
                "android_mirror_install_progress",
                json!({ "status": "extracting", "percent": 92, "message": format!("Extracting {asset_name}...") }),
            );

            let archive_clone = archive_path.clone();
            let dir_clone = install_dir.clone();
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                if cfg!(target_os = "windows") {
                    let f = std::fs::File::open(&archive_clone).map_err(|e| e.to_string())?;
                    let mut zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
                    for i in 0..zip.len() {
                        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
                        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                            continue;
                        };
                        let out_path = dir_clone.join(rel);
                        if entry.is_dir() {
                            let _ = std::fs::create_dir_all(&out_path);
                        } else {
                            if let Some(parent) = out_path.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            let mut out_file =
                                std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
                            std::io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
                        }
                    }
                } else {
                    let out = hidden_cmd("tar")
                        .args([
                            "-xzf",
                            &archive_clone.to_string_lossy(),
                            "-C",
                            &dir_clone.to_string_lossy(),
                        ])
                        .output()
                        .map_err(|e| format!("tar extraction failed: {e}"))?;
                    if !out.status.success() {
                        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                    }
                }
                let _ = std::fs::remove_file(&archive_clone);
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())??;

            let st = detect_tools_status();
            let _ = app.emit(
                "android_mirror_install_progress",
                json!({ "status": "completed", "percent": 100, "message": "scrcpy & adb ready!" }),
            );
            info!("Installed scrcpy + adb to {}", st.install_dir);
            Ok(st)
        }
    }
}

fn require_adb() -> Result<PathBuf, String> {
    resolve_tool_paths()
        .1
        .ok_or_else(|| "ADB not installed. Click 'Install scrcpy + ADB' first.".to_string())
}

fn prune_finished_children(state: &AndroidMirrorState) -> Vec<String> {
    let mut map = state.active_children.lock().unwrap();
    let mut active = Vec::new();
    let mut finished = Vec::new();
    for (serial, child) in map.iter_mut() {
        match child.try_wait() {
            Ok(Some(_)) => finished.push(serial.clone()),
            Ok(None) => active.push(serial.clone()),
            Err(_) => finished.push(serial.clone()),
        }
    }
    for s in finished {
        map.remove(&s);
    }
    active
}

#[tauri::command]
pub fn android_mirror_list_devices(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<AdbDeviceInfo>, String> {
    let adb = require_adb()?;
    let active_serials = prune_finished_children(&state.android_mirror);

    let out = hidden_cmd(&adb.to_string_lossy())
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("Failed to run adb devices: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);

    let mut devices = Vec::new();
    for line in text.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(dev_state) = parts.next() else {
            continue;
        };
        let mut model = String::new();
        let mut product = String::new();
        for tok in parts {
            if let Some(m) = tok.strip_prefix("model:") {
                model = m.replace('_', " ");
            } else if let Some(p) = tok.strip_prefix("product:") {
                product = p.to_string();
            }
        }
        let transport_type = if serial.contains(':') {
            "wifi".to_string()
        } else {
            "usb".to_string()
        };
        devices.push(AdbDeviceInfo {
            serial: serial.to_string(),
            state: dev_state.to_string(),
            model: if model.is_empty() {
                serial.to_string()
            } else {
                model
            },
            product,
            transport_type,
            is_mirroring: active_serials.contains(&serial.to_string()),
        });
    }
    Ok(devices)
}

#[tauri::command]
pub fn android_mirror_connect_wifi(address: String) -> Result<String, String> {
    let adb = require_adb()?;
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return Err("IP address is required".to_string());
    }
    let target = if trimmed.contains(':') {
        trimmed.to_string()
    } else {
        format!("{trimmed}:5555")
    };
    let out = hidden_cmd(&adb.to_string_lossy())
        .args(["connect", &target])
        .output()
        .map_err(|e| format!("adb connect failed: {e}"))?;
    let msg = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stdout).trim(),
        String::from_utf8_lossy(&out.stderr).trim()
    )
    .trim()
    .to_string();
    if !out.status.success() || msg.to_lowercase().contains("cannot") || msg.to_lowercase().contains("failed") {
        return Err(if msg.is_empty() {
            "adb connect failed".to_string()
        } else {
            msg
        });
    }
    Ok(msg)
}

#[tauri::command]
pub fn android_mirror_pair_wifi(address: String, pairing_code: String) -> Result<String, String> {
    let adb = require_adb()?;
    let addr = address.trim();
    let code = pairing_code.trim();
    if addr.is_empty() || code.is_empty() {
        return Err("Pairing IP:port and 6-digit pairing code are required".to_string());
    }
    let out = hidden_cmd(&adb.to_string_lossy())
        .args(["pair", addr, code])
        .output()
        .map_err(|e| format!("adb pair failed: {e}"))?;
    let msg = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stdout).trim(),
        String::from_utf8_lossy(&out.stderr).trim()
    )
    .trim()
    .to_string();
    if !out.status.success() || msg.to_lowercase().contains("failed") {
        return Err(if msg.is_empty() {
            "adb pair failed".to_string()
        } else {
            msg
        });
    }
    Ok(msg)
}

#[tauri::command]
pub fn android_mirror_switch_to_wifi(serial: String, port: Option<u16>) -> Result<String, String> {
    let adb = require_adb()?;
    let adb_str = adb.to_string_lossy().to_string();
    let p = port.unwrap_or(5555);

    let ip_out = hidden_cmd(&adb_str)
        .args(["-s", &serial, "shell", "ip", "route"])
        .output()
        .map_err(|e| format!("Failed to read device IP: {e}"))?;
    let route_txt = String::from_utf8_lossy(&ip_out.stdout);
    let device_ip = route_txt
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(2)
        .find(|w| w[0] == "src")
        .map(|w| w[1].to_string())
        .ok_or_else(|| "Could not detect device Wi-Fi IP. Make sure Wi-Fi is connected on Android.".to_string())?;

    let tcpip_out = hidden_cmd(&adb_str)
        .args(["-s", &serial, "tcpip", &p.to_string()])
        .output()
        .map_err(|e| format!("adb tcpip failed: {e}"))?;
    if !tcpip_out.status.success() {
        return Err(String::from_utf8_lossy(&tcpip_out.stderr).trim().to_string());
    }

    std::thread::sleep(std::time::Duration::from_millis(900));
    let target = format!("{device_ip}:{p}");
    let conn_out = hidden_cmd(&adb_str)
        .args(["connect", &target])
        .output()
        .map_err(|e| format!("adb connect failed: {e}"))?;
    let msg = String::from_utf8_lossy(&conn_out.stdout).trim().to_string();
    Ok(format!("Connected wirelessly to {target} ({msg}). You can now unplug USB."))
}

#[tauri::command]
pub fn android_mirror_disconnect(address: String) -> Result<String, String> {
    let adb = require_adb()?;
    let out = hidden_cmd(&adb.to_string_lossy())
        .args(["disconnect", address.trim()])
        .output()
        .map_err(|e| format!("adb disconnect failed: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[tauri::command]
pub fn android_mirror_push_or_install(serial: String, file_path: String) -> Result<String, String> {
    let adb = require_adb()?;
    let adb_str = adb.to_string_lossy().to_string();
    let lower = file_path.to_lowercase();
    if lower.ends_with(".apk") {
        let out = hidden_cmd(&adb_str)
            .args(["-s", &serial, "install", "-r", &file_path])
            .output()
            .map_err(|e| format!("adb install failed: {e}"))?;
        let msg = format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .trim()
        .to_string();
        if !out.status.success() || msg.contains("Failure") {
            return Err(msg);
        }
        Ok(format!("APK installed: {msg}"))
    } else {
        let out = hidden_cmd(&adb_str)
            .args(["-s", &serial, "push", &file_path, "/sdcard/Download/"])
            .output()
            .map_err(|e| format!("adb push failed: {e}"))?;
        let msg = format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .trim()
        .to_string();
        if !out.status.success() {
            return Err(msg);
        }
        Ok(format!("Pushed to /sdcard/Download/: {msg}"))
    }
}

#[tauri::command]
pub fn android_mirror_start(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    options: ScrcpyLaunchOptions,
) -> Result<String, String> {
    let (scrcpy_opt, adb_opt) = resolve_tool_paths();
    let scrcpy = scrcpy_opt.ok_or_else(|| "scrcpy not installed. Click 'Install scrcpy + ADB' first.".to_string())?;
    let serial = options.serial.trim().to_string();
    if serial.is_empty() {
        return Err("Device serial is required".to_string());
    }

    let _ = prune_finished_children(&state.android_mirror);
    {
        let mut map = state.android_mirror.active_children.lock().unwrap();
        if let Some(mut old) = map.remove(&serial) {
            let _ = old.kill();
        }
    }

    let mut cmd = hidden_cmd(&scrcpy.to_string_lossy());
    if let Some(adb) = adb_opt {
        cmd.env("ADB", adb);
    }
    cmd.arg("-s").arg(&serial);
    cmd.arg("--window-title")
        .arg(format!("Raydrop Android Mirror - {serial}"));

    if let Some(ms) = options.max_size {
        if ms > 0 {
            cmd.arg("--max-size").arg(ms.to_string());
        }
    }
    if let Some(fps) = options.max_fps {
        if fps > 0 {
            cmd.arg("--max-fps").arg(fps.to_string());
        }
    }
    if let Some(ref br) = options.video_bit_rate {
        if !br.trim().is_empty() {
            cmd.arg("--video-bit-rate").arg(br.trim());
        }
    }
    if options.turn_screen_off {
        cmd.arg("--turn-screen-off");
    }
    if options.stay_awake {
        cmd.arg("--stay-awake");
    }
    if options.no_audio {
        cmd.arg("--no-audio");
    }
    if options.always_on_top {
        cmd.arg("--always-on-top");
    }
    if options.show_touches {
        cmd.arg("--show-touches");
    }
    if options.read_only {
        cmd.arg("--no-control");
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch scrcpy: {e}"))?;

    {
        let mut map = state.android_mirror.active_children.lock().unwrap();
        map.insert(serial.clone(), child);
    }

    let app_c = app.clone();
    let state_c = state.inner().clone();
    let serial_c = serial.clone();
    crate::runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let active = prune_finished_children(&state_c.android_mirror);
            if !active.contains(&serial_c) {
                let _ = app_c.emit("android_mirror_sessions_updated", active);
                break;
            }
        }
    });

    let _ = app.emit(
        "android_mirror_sessions_updated",
        prune_finished_children(&state.android_mirror),
    );
    Ok(format!("Mirroring started for {serial}"))
}

#[tauri::command]
pub fn android_mirror_stop(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    serial: String,
) -> Result<(), String> {
    let mut map = state.android_mirror.active_children.lock().unwrap();
    if let Some(mut child) = map.remove(serial.trim()) {
        let _ = child.kill();
        let _ = child.wait();
    }
    drop(map);
    let _ = app.emit(
        "android_mirror_sessions_updated",
        prune_finished_children(&state.android_mirror),
    );
    Ok(())
}

pub fn shutdown_all_scrcpy(state: &AndroidMirrorState) {
    if let Ok(mut map) = state.active_children.lock() {
        for (_, mut child) in map.drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
