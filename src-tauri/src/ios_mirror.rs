use crate::runtime::{AppHandle, Emitter, State};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use tracing::info;

#[derive(Default)]
pub struct IosMirrorState {
    pub child: Mutex<Option<Child>>,
    pub server_name: Mutex<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosMirrorStatus {
    pub installed: bool,
    pub uxplay_path: Option<String>,
    pub running: bool,
    pub server_name: String,
    pub os: String,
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

fn find_uxplay_binary() -> Option<PathBuf> {
    let candidates = [
        "/opt/homebrew/bin/uxplay",
        "/usr/local/bin/uxplay",
        "/usr/bin/uxplay",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        let bin_name = if cfg!(target_os = "windows") {
            "uxplay.exe"
        } else {
            "uxplay"
        };
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_brew_binary() -> Option<PathBuf> {
    for c in ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"] {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("brew");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_uxplay_running(state: &IosMirrorState) -> bool {
    let mut guard = state.child.lock().unwrap();
    if let Some(ref mut ch) = *guard {
        match ch.try_wait() {
            Ok(None) => return true,
            _ => {
                *guard = None;
            }
        }
    }
    false
}

fn current_status(state: &IosMirrorState) -> IosMirrorStatus {
    let bin = find_uxplay_binary();
    let running = is_uxplay_running(state);
    let name = state
        .server_name
        .lock()
        .map(|s| {
            if s.trim().is_empty() {
                "Raydrop Mac".to_string()
            } else {
                s.clone()
            }
        })
        .unwrap_or_else(|_| "Raydrop Mac".to_string());

    IosMirrorStatus {
        installed: bin.is_some(),
        uxplay_path: bin.map(|p| p.to_string_lossy().to_string()),
        running,
        server_name: name,
        os: std::env::consts::OS.to_string(),
    }
}

#[tauri::command]
pub fn ios_mirror_get_status(state: State<'_, Arc<AppState>>) -> IosMirrorStatus {
    current_status(&state.ios_mirror)
}

#[tauri::command]
pub async fn ios_mirror_install(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<IosMirrorStatus, String> {
    if find_uxplay_binary().is_some() {
        return Ok(current_status(&state.ios_mirror));
    }

    #[cfg(target_os = "macos")]
    {
        let brew = find_brew_binary().ok_or_else(|| {
            "Homebrew not found. Install Homebrew from https://brew.sh first, then retry.".to_string()
        })?;
        let _ = app.emit(
            "ios_mirror_install_progress",
            json!({ "status": "installing", "message": "Installing uxplay via Homebrew (this may take 1-2 minutes)..." }),
        );
        let brew_str = brew.to_string_lossy().to_string();
        let out = tokio::task::spawn_blocking(move || {
            hidden_cmd(&brew_str).args(["install", "uxplay"]).output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Failed to run brew install uxplay: {e}"))?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "brew install uxplay failed".to_string()
            } else {
                err
            });
        }
        let _ = app.emit(
            "ios_mirror_install_progress",
            json!({ "status": "completed", "message": "UxPlay installed successfully!" }),
        );
        Ok(current_status(&state.ios_mirror))
    }

    #[cfg(target_os = "linux")]
    {
        let _ = app;
        Err("Install UxPlay on Linux via your package manager (e.g. `sudo apt install uxplay`).".to_string())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = app;
        Err("UxPlay AirPlay Mirroring is designed for macOS (and Linux).".to_string())
    }
}

#[tauri::command]
pub fn ios_mirror_start(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    server_name: Option<String>,
    resolution: Option<String>,
) -> Result<IosMirrorStatus, String> {
    let bin = find_uxplay_binary().ok_or_else(|| {
        "UxPlay is not installed. Click 'Install UxPlay' first.".to_string()
    })?;

    // Stop any existing instance cleanly
    {
        let mut guard = state.ios_mirror.child.lock().unwrap();
        if let Some(mut old) = guard.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
    }

    let name = server_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Raydrop Mac".to_string());
    *state.ios_mirror.server_name.lock().unwrap() = name.clone();

    let mut cmd = hidden_cmd(&bin.to_string_lossy());
    cmd.args(["-n", &name]);
    if let Some(res) = resolution.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "auto") {
        cmd.args(["-s", res]);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start uxplay: {e}"))?;

    *state.ios_mirror.child.lock().unwrap() = Some(child);
    info!("Started UxPlay AirPlay receiver as '{}'", name);

    let st = current_status(&state.ios_mirror);
    let _ = app.emit("ios_mirror_status_changed", &st);

    let app_c = app.clone();
    let state_c = state.inner().clone();
    crate::runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            if !is_uxplay_running(&state_c.ios_mirror) {
                let updated = current_status(&state_c.ios_mirror);
                let _ = app_c.emit("ios_mirror_status_changed", &updated);
                break;
            }
        }
    });

    Ok(st)
}

#[tauri::command]
pub fn ios_mirror_stop(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<IosMirrorStatus, String> {
    let mut guard = state.ios_mirror.child.lock().unwrap();
    if let Some(mut old) = guard.take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    drop(guard);
    let st = current_status(&state.ios_mirror);
    let _ = app.emit("ios_mirror_status_changed", &st);
    Ok(st)
}

pub fn shutdown_ios_mirror(state: &IosMirrorState) {
    if let Ok(mut guard) = state.child.lock() {
        if let Some(mut ch) = guard.take() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}
