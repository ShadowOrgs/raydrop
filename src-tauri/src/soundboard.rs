#[allow(unused_imports)]
use crate::runtime::{AppHandle, Emitter, State};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "windows")]
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundShortcutEntry {
    pub id: String,
    pub shortcut: String,
}

#[derive(Default)]
pub struct SoundboardState {
    pub shortcuts: Mutex<Vec<SoundShortcutEntry>>,
    pub watcher_started: Mutex<bool>,
}

#[tauri::command]
pub fn soundboard_sync_shortcuts(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    shortcuts: Vec<SoundShortcutEntry>,
) -> Result<(), String> {
    {
        let mut guard = state.soundboard.shortcuts.lock().map_err(|e| e.to_string())?;
        *guard = shortcuts
            .into_iter()
            .filter(|s| !s.shortcut.trim().is_empty())
            .collect();
    }

    #[cfg(target_os = "windows")]
    {
        let mut started = state
            .soundboard
            .watcher_started
            .lock()
            .map_err(|e| e.to_string())?;
        if !*started {
            *started = true;
            let app_c = app.clone();
            let state_c = state.inner().clone();
            std::thread::spawn(move || {
                run_windows_global_hotkey_loop(app_c, state_c);
            });
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
    }

    Ok(())
}

#[tauri::command]
pub async fn soundboard_install_vbcable() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use std::io::Read;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let temp_dir = std::env::temp_dir().join("raydrop_vbcable");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir)
            .map_err(|e| format!("Gagal membuat folder temporary: {e}"))?;

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))?;

        let urls = [
            "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip",
            "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack43.zip",
        ];

        let mut zip_bytes: Option<Vec<u8>> = None;
        let mut last_err = String::new();
        for url in urls {
            match client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(bytes) = resp.bytes().await {
                        if !bytes.is_empty() {
                            zip_bytes = Some(bytes.to_vec());
                            break;
                        }
                    }
                }
                Ok(resp) => {
                    last_err = format!("HTTP {}", resp.status());
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
        }

        let zip_data = zip_bytes.ok_or_else(|| {
            format!("Gagal mengunduh VB-Cable ({last_err}). Download manual dari https://vb-audio.com/Cable/")
        })?;

        let extract_dir = temp_dir.clone();
        let setup_exe = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            let cursor = std::io::Cursor::new(zip_data);
            let mut archive = zip::ZipArchive::new(cursor)
                .map_err(|e| format!("Gagal membuka arsip VB-Cable: {e}"))?;

            let mut found_x64: Option<std::path::PathBuf> = None;
            let mut found_x86: Option<std::path::PathBuf> = None;

            for i in 0..archive.len() {
                let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
                let Some(rel) = file.enclosed_name().map(|p| p.to_path_buf()) else {
                    continue;
                };
                let out_path = extract_dir.join(&rel);
                if file.is_dir() {
                    let _ = std::fs::create_dir_all(&out_path);
                    continue;
                }
                if let Some(parent) = out_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let mut buf = Vec::new();
                file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                std::fs::write(&out_path, buf).map_err(|e| e.to_string())?;

                if let Some(fname) = out_path.file_name().and_then(|s| s.to_str()) {
                    if fname.eq_ignore_ascii_case("VBCABLE_Setup_x64.exe") {
                        found_x64 = Some(out_path);
                    } else if fname.eq_ignore_ascii_case("VBCABLE_Setup.exe") {
                        found_x86 = Some(out_path);
                    }
                }
            }

            #[cfg(target_arch = "x86")]
            let chosen = found_x86.or(found_x64);
            #[cfg(not(target_arch = "x86"))]
            let chosen = found_x64.or(found_x86);

            chosen.ok_or_else(|| "Installer VBCABLE_Setup_x64.exe tidak ditemukan dalam arsip.".to_string())
        })
        .await
        .map_err(|e| e.to_string())??;

        let exe_str = setup_exe.to_string_lossy().replace('\'', "''");
        let ps_cmd = format!(
            "Start-Process -FilePath '{exe_str}' -ArgumentList '-i','-h' -Verb RunAs -Wait"
        );

        let out = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Gagal menjalankan installer VB-Cable: {e}"))?;

        if out.status.success() {
            Ok("VB-Audio Virtual Cable terinstall! Pilih 'CABLE Input' di Soundboard Settings dan 'CABLE Output' sebagai Microphone di Discord (restart Discord jika belum muncul).".to_string())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(format!(
                "Instalasi VB-Cable dibatalkan atau gagal ({stderr}). Silakan klik Yes pada prompt Administrator atau download dari https://vb-audio.com/Cable/"
            ))
        }
    }
    #[cfg(target_os = "macos")]
    {
        Err("On macOS, install BlackHole 2ch (`brew install blackhole-2ch`) and select it as Mic Output in Soundboard Settings.".to_string())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Err("On Linux, create a virtual sink with `pactl load-module module-null-sink sink_name=RaydropMic` and select it as Mic Output.".to_string())
    }
}

#[cfg(target_os = "windows")]
fn parse_vk_combo(combo: &str) -> Option<(bool, bool, bool, i32)> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut main_vk: Option<i32> = None;

    for raw in combo.split('+') {
        let tok = raw.trim().to_ascii_uppercase();
        match tok.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" => alt = true,
            "SHIFT" => shift = true,
            "META" | "WIN" | "SUPER" => {}
            "SPACE" => main_vk = Some(0x20),
            "ENTER" | "RETURN" => main_vk = Some(0x0D),
            "TAB" => main_vk = Some(0x09),
            "ESC" | "ESCAPE" => main_vk = Some(0x1B),
            "BACKSPACE" => main_vk = Some(0x08),
            "UP" | "ARROWUP" => main_vk = Some(0x26),
            "DOWN" | "ARROWDOWN" => main_vk = Some(0x28),
            "LEFT" | "ARROWLEFT" => main_vk = Some(0x25),
            "RIGHT" | "ARROWRIGHT" => main_vk = Some(0x27),
            s if s.starts_with('F') && s.len() <= 3 => {
                if let Ok(n) = s[1..].parse::<i32>() {
                    if (1..=12).contains(&n) {
                        main_vk = Some(0x70 + (n - 1));
                    }
                }
            }
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    main_vk = Some(b as i32);
                } else {
                    match b {
                        b'-' => main_vk = Some(0xBD),
                        b'=' => main_vk = Some(0xBB),
                        b'[' => main_vk = Some(0xDB),
                        b']' => main_vk = Some(0xDD),
                        b';' => main_vk = Some(0xBA),
                        b'\'' => main_vk = Some(0xDE),
                        b',' => main_vk = Some(0xBC),
                        b'.' => main_vk = Some(0xBE),
                        b'/' => main_vk = Some(0xBF),
                        b'`' => main_vk = Some(0xC0),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    main_vk.map(|vk| (ctrl, alt, shift, vk))
}

#[cfg(target_os = "windows")]
fn run_windows_global_hotkey_loop(app: AppHandle, state: Arc<AppState>) {
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12; // Alt
    const VK_SHIFT: i32 = 0x10;

    let mut held_ids: HashSet<String> = HashSet::new();
    loop {
        let list = state
            .soundboard
            .shortcuts
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        if list.is_empty() {
            held_ids.clear();
            std::thread::sleep(std::time::Duration::from_millis(250));
            continue;
        }

        let ctrl_down = unsafe { GetAsyncKeyState(VK_CONTROL) } < 0;
        let alt_down = unsafe { GetAsyncKeyState(VK_MENU) } < 0;
        let shift_down = unsafe { GetAsyncKeyState(VK_SHIFT) } < 0;

        for entry in &list {
            let Some((need_ctrl, need_alt, need_shift, vk)) = parse_vk_combo(&entry.shortcut) else {
                continue;
            };
            let key_down = unsafe { GetAsyncKeyState(vk) } < 0;
            let pressed = key_down
                && ctrl_down == need_ctrl
                && alt_down == need_alt
                && shift_down == need_shift;

            if pressed {
                if !held_ids.contains(&entry.id) {
                    held_ids.insert(entry.id.clone());
                    let _ = app.emit("soundboard_trigger_pad", &entry.id);
                }
            } else {
                held_ids.remove(&entry.id);
            }
        }

        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePadInput {
    pub name: String,
    pub color: Option<String>,
    pub shortcut: Option<String>,
    pub volume: Option<f32>,
    pub duration_sec: Option<f64>,
    pub src: String,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePadExport {
    pub name: String,
    pub color: String,
    pub shortcut: String,
    pub volume: f32,
    pub duration_sec: Option<f64>,
    pub src: String,
    pub audio_base64: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundboardShareBundle {
    pub version: u32,
    pub board_name: String,
    pub pads: Vec<SharePadExport>,
}

fn guess_audio_mime(path: &str) -> &'static str {
    let lower = path.to_lowercase();
    if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".m4a") {
        "audio/mp4"
    } else if lower.ends_with(".webm") {
        "audio/webm"
    } else if lower.ends_with(".flac") {
        "audio/flac"
    } else {
        "audio/mpeg"
    }
}

#[tauri::command]
pub fn soundboard_build_share_bundle_json(
    board_name: String,
    pads_json: String,
) -> Result<String, String> {
    use base64::Engine;

    let inputs: Vec<SharePadInput> =
        serde_json::from_str(&pads_json).map_err(|e| format!("Invalid pads JSON: {e}"))?;

    let mut exported = Vec::with_capacity(inputs.len());
    for p in inputs {
        let mut audio_base64 = None;
        let mut mime_type = None;

        if let Some(ref lp) = p.local_path {
            if let Ok(bytes) = std::fs::read(lp) {
                if bytes.len() <= 15 * 1024 * 1024 {
                    audio_base64 =
                        Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
                    mime_type = Some(guess_audio_mime(lp).to_string());
                }
            }
        }

        exported.push(SharePadExport {
            name: p.name,
            color: p.color.unwrap_or_else(|| "blue".to_string()),
            shortcut: p.shortcut.unwrap_or_default(),
            volume: p.volume.unwrap_or(1.0),
            duration_sec: p.duration_sec,
            src: p.src,
            audio_base64,
            mime_type,
        });
    }

    let bundle = SoundboardShareBundle {
        version: 1,
        board_name,
        pads: exported,
    };
    serde_json::to_string(&bundle).map_err(|e| format!("Failed to serialize bundle: {e}"))
}

#[tauri::command]
pub fn soundboard_save_share_bundle(
    board_name: String,
    pads_json: String,
    target_path: Option<String>,
) -> Result<String, String> {
    let json_str = soundboard_build_share_bundle_json(board_name.clone(), pads_json)?;

    let out_path = if let Some(tp) = target_path.filter(|s| !s.trim().is_empty()) {
        std::path::PathBuf::from(tp)
    } else {
        let safe_name: String = board_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let safe_name = if safe_name.trim_matches('_').is_empty() {
            "soundboard".to_string()
        } else {
            safe_name
        };
        std::env::temp_dir().join(format!("{safe_name}.rayboard.json"))
    };

    std::fs::write(&out_path, json_str.as_bytes())
        .map_err(|e| format!("Failed to write bundle file: {e}"))?;

    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn soundboard_read_share_bundle(file_path: String) -> Result<String, String> {
    std::fs::read_to_string(&file_path).map_err(|e| format!("Failed to read bundle file: {e}"))
}

#[tauri::command]
pub fn soundboard_save_temp_audio(filename: String, audio_base64: String) -> Result<String, String> {
    use base64::Engine;

    let clean_b64 = audio_base64
        .split(',')
        .last()
        .unwrap_or(&audio_base64)
        .trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("Invalid base64 audio: {e}"))?;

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
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("anime_voice_{ts}.webm")
    } else {
        safe_name
    };

    let out_path = std::env::temp_dir().join(safe_name);
    std::fs::write(&out_path, bytes)
        .map_err(|e| format!("Failed to write temp audio: {e}"))?;

    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn soundboard_save_imported_audio(
    filename: String,
    audio_base64: String,
) -> Result<String, String> {
    use base64::Engine;

    let clean_b64 = audio_base64
        .split(',')
        .last()
        .unwrap_or(&audio_base64)
        .trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("Invalid base64 audio: {e}"))?;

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
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let final_name = if safe_name.trim_matches('_').is_empty() {
        format!("imp_{ts}.mp3")
    } else {
        format!("imp_{ts}_{safe_name}")
    };

    let base_dir = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join(".local").join("share"))
        })
        .unwrap_or_else(std::env::temp_dir)
        .join("com.raydrop.app")
        .join("soundboard_imports");

    std::fs::create_dir_all(&base_dir)
        .map_err(|e| format!("Failed to create soundboard_imports dir: {e}"))?;

    let out_path = base_dir.join(final_name);
    std::fs::write(&out_path, bytes)
        .map_err(|e| format!("Failed to write imported audio: {e}"))?;

    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn soundboard_write_text_file(
    file_path: Option<String>,
    default_filename: String,
    content: String,
) -> Result<String, String> {
    let out_path = if let Some(tp) = file_path.filter(|s| !s.trim().is_empty()) {
        std::path::PathBuf::from(tp)
    } else {
        let safe_name: String = default_filename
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
            "voice_preset.rayvoice.json".to_string()
        } else {
            safe_name
        };
        std::env::temp_dir().join(safe_name)
    };

    std::fs::write(&out_path, content.as_bytes())
        .map_err(|e| format!("Failed to write file: {e}"))?;

    Ok(out_path.to_string_lossy().to_string())
}
