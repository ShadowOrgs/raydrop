pub mod ai_agent;
#[cfg(feature = "desktop")]
pub mod android_mirror;
#[cfg(feature = "desktop")]
pub mod browser_bridge;
#[cfg(feature = "desktop")]
pub mod commands;
#[cfg(not(feature = "desktop"))]
pub use crate::runtime::commands_compat as commands;
pub mod crypto;
pub mod db;
pub mod db_manager;
pub mod devops_share;
pub mod folder_sync;
pub mod http_downloader;
#[cfg(feature = "desktop")]
pub mod image_tools;
#[cfg(feature = "desktop")]
pub mod ios_mirror;
pub mod llm_bridge;
pub mod mcp_library;
pub mod mcp_server;
#[cfg(feature = "desktop")]
pub mod media_converter;
#[cfg(feature = "desktop")]
pub mod media_player;
pub mod network;
pub mod os;
pub mod project_workspace;
#[cfg(feature = "desktop")]
pub mod remote_audio;
#[cfg(feature = "desktop")]
pub mod remote_capture;
pub mod remote_fs;
#[cfg(feature = "desktop")]
pub mod remote_input;
#[cfg(feature = "desktop")]
pub mod soundboard;
pub mod runtime;
pub mod skills;
pub mod ssh_manager;
pub mod state;
pub mod system_monitor;
pub mod telegram_bot;
pub mod torrent;
#[cfg(feature = "desktop")]
pub mod tray_badge;
pub mod uptime_monitor;
pub mod whatsapp_bot;
#[cfg(feature = "desktop")]
pub mod win_service;

use crate::db::storage::Database;
use crate::network::{
    mdns::start_mdns_daemon, signaling::start_signaling_daemon, transport::start_transport_listeners,
};
use crate::state::AppState;
use std::collections::HashMap;
use std::net::TcpListener as StdTcpListener;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
#[cfg(all(feature = "desktop", not(any(target_os = "android", target_os = "ios"))))]
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
#[cfg(feature = "desktop")]
#[allow(unused_imports)]
use tauri::{Emitter, Manager, WindowEvent};
#[allow(unused_imports)]
use tracing::info;

#[cfg(feature = "desktop")]
fn extract_send_paths(args: &[String]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut after_send = false;
    for arg in args {
        if after_send {
            if !arg.starts_with("--") {
                paths.push(arg.clone());
            }
        } else if arg == "--send" {
            after_send = true;
        }
    }
    paths
}

#[cfg(feature = "desktop")]
fn extract_convert_paths(args: &[String]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut after_convert = false;
    for arg in args {
        if after_convert {
            if !arg.starts_with("--") {
                paths.push(arg.clone());
            }
        } else if arg == "--convert" {
            after_convert = true;
        }
    }
    paths
}

#[cfg(feature = "desktop")]
fn extract_magnet_url(args: &[String]) -> Option<String> {
    for arg in args {
        let trimmed = arg.trim();
        if trimmed.starts_with("magnet:?") {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Keeps the main WebView "visible" (just parked off-screen) while this PC is hosting a Remote
/// Desktop session. Hiding / minimizing the window makes WebView2 suspend rendering and JS
/// timers, which froze the WebRTC capture pipeline running inside it.
#[cfg(feature = "desktop")]
pub mod host_window_guard {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Mutex;
    use tauri::{Manager, WebviewWindow};

    const NONE: u8 = 0;
    const FROM_HIDDEN: u8 = 1;
    const FROM_MINIMIZED: u8 = 2;

    static STATE: AtomicU8 = AtomicU8::new(NONE);
    static SAVED_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);

    fn is_system_agent() -> bool {
        std::env::args().any(|a| a == "--system-agent")
    }

    #[cfg(target_os = "windows")]
    fn park(win: &WebviewWindow, mode: u8) {
        if STATE.load(Ordering::SeqCst) != NONE {
            return;
        }
        if let Ok(p) = win.outer_position() {
            if p.x > -30000 && p.y > -30000 {
                if let Ok(mut g) = SAVED_POS.lock() {
                    *g = Some((p.x, p.y));
                }
            } else if let Ok(mut g) = SAVED_POS.lock() {
                *g = None;
            }
        }
        STATE.store(mode, Ordering::SeqCst);
        let _ = win.set_ignore_cursor_events(true);
        let _ = win.set_skip_taskbar(true);
        let _ = win.unminimize();
        let _ = win.set_position(tauri::PhysicalPosition::new(-32000, -32000));
        let _ = win.show();
    }

    #[cfg(target_os = "windows")]
    fn unpark_position(win: &WebviewWindow) {
        let _ = win.set_ignore_cursor_events(false);
        let saved = SAVED_POS.lock().ok().and_then(|g| *g);
        match saved {
            Some((x, y)) => {
                let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
            }
            None => {
                let _ = win.center();
            }
        }
    }

    /// Called on window close request. Returns true if the close was converted to "park".
    pub fn on_close_requested(win: &WebviewWindow) -> bool {
        #[cfg(target_os = "windows")]
        {
            if crate::remote_capture::is_remote_host_session_active() {
                park(win, FROM_HIDDEN);
                return true;
            }
        }
        let _ = win;
        false
    }

    /// Bring the main window back to the user (tray click, notification, dashboard menu).
    pub fn restore(win: &WebviewWindow) {
        #[cfg(target_os = "windows")]
        {
            if STATE.swap(NONE, Ordering::SeqCst) != NONE {
                unpark_position(win);
            }
        }
        let _ = win.set_skip_taskbar(false);
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }

    /// Background watcher: parks the window while hosting, restores previous state afterwards.
    pub fn start_watchdog(app: tauri::AppHandle) {
        #[cfg(target_os = "windows")]
        {
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let Some(win) = app.get_webview_window("main") else {
                    continue;
                };
                let hosting = crate::remote_capture::is_remote_host_session_active();
                let state = STATE.load(Ordering::SeqCst);
                if hosting {
                    if state == NONE {
                        let hidden = !win.is_visible().unwrap_or(true);
                        let minimized = win.is_minimized().unwrap_or(false);
                        if hidden {
                            park(&win, FROM_HIDDEN);
                        } else if minimized {
                            park(&win, FROM_MINIMIZED);
                        }
                    }
                } else if state != NONE {
                    let prev = STATE.swap(NONE, Ordering::SeqCst);
                    unpark_position(&win);
                    if !is_system_agent() {
                        let _ = win.set_skip_taskbar(false);
                    }
                    match prev {
                        FROM_HIDDEN => {
                            let _ = win.hide();
                        }
                        FROM_MINIMIZED => {
                            let _ = win.minimize();
                        }
                        _ => {}
                    }
                }
            });
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = app;
        }
    }
}

pub fn allocate_dynamic_port() -> u16 {
    StdTcpListener::bind("0.0.0.0:0")
        .and_then(|s| s.local_addr())
        .map(|a| a.port())
        .unwrap_or(53317)
}

pub fn create_headless_app_state() -> Result<Arc<AppState>, String> {
    let (db, identity, settings) =
        Database::init().map_err(|e| format!("Failed to initialize Raydrop SQLite database: {e}"))?;

    let local_ip = local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string());
    let listen_port = allocate_dynamic_port();

    let torrent_mgr = Arc::new(crate::torrent::TorrentManager::new(
        std::path::PathBuf::from(&settings.download_dir),
    ));

    let http_mgr = Arc::new(crate::http_downloader::HttpDownloadManager::new(
        std::path::PathBuf::from(&settings.download_dir),
        settings.auto_categorize,
        settings.max_concurrent_downloads,
    ));

    let folder_sync_mgr = Arc::new(crate::folder_sync::FolderSyncManager::new());

    Ok(Arc::new(AppState {
        db: Arc::new(db),
        identity,
        settings: Mutex::new(settings),
        local_ip,
        listen_port,
        wan_reflexive_addr: Mutex::new(None),
        signaling_connected: AtomicBool::new(false),
        signaling_tx: Mutex::new(None),
        quic_endpoint: Mutex::new(None),
        mesh_connections: Mutex::new(HashMap::new()),
        relay_streams: Mutex::new(HashMap::new()),
        pending_requests: Mutex::new(HashMap::new()),
        active_cancellations: Mutex::new(HashMap::new()),
        pending_wan_candidates: Mutex::new(HashMap::new()),
        queued_cli_files: Mutex::new(Vec::new()),
        queued_convert_files: Mutex::new(Vec::new()),
        active_web_share: Mutex::new(None),
        torrent_manager: torrent_mgr,
        pending_magnet_link: Mutex::new(None),
        http_downloader: http_mgr,
        folder_sync_watcher: folder_sync_mgr,
        pending_fs_requests: Mutex::new(HashMap::new()),
        pending_raybot_remote: Mutex::new(HashMap::new()),
        #[cfg(feature = "desktop")]
        second_screen: Arc::new(crate::network::second_screen::SecondScreenState::new()),
        #[cfg(feature = "desktop")]
        media_player: Arc::new(Mutex::new(crate::media_player::MediaPlayerState::default())),
        mcp_server: Arc::new(crate::mcp_server::McpServerManager::default()),
        telegram_bot: Arc::new(crate::telegram_bot::TelegramBotManager::default()),
        whatsapp_bot: Arc::new(crate::whatsapp_bot::WhatsAppBotManager::default()),
        llm_bridge: Arc::new(crate::llm_bridge::LlmBridgeManager::default()),
        ssh_manager: Arc::new(crate::ssh_manager::SshManager::default()),
        db_manager: Arc::new(crate::db_manager::DbManagerState::default()),
        devops_share: Arc::new(crate::devops_share::DevopsShareManager::default()),
        #[cfg(feature = "desktop")]
        android_mirror: Arc::new(crate::android_mirror::AndroidMirrorState::default()),
        #[cfg(feature = "desktop")]
        ios_mirror: Arc::new(crate::ios_mirror::IosMirrorState::default()),
        #[cfg(feature = "desktop")]
        soundboard: Arc::new(crate::soundboard::SoundboardState::default()),
    }))
}

#[cfg(feature = "desktop")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    {
        let current_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        let background_and_capture_switches = [
            "--enable-usermedia-screen-capturing",
            "--auto-select-desktop-capture-source=\"Entire screen\"",
            "--use-fake-ui-for-media-stream",
            "--autoplay-policy=no-user-gesture-required",
            "--disable-features=WebRtcHideLocalIpsWithMdns",
        ];
        let mut combined = current_args;
        for switch in &background_and_capture_switches {
            let key = switch.split('=').next().unwrap_or(switch);
            if !combined.contains(key) {
                if !combined.is_empty() {
                    combined.push(' ');
                }
                combined.push_str(switch);
            }
        }
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", combined);
    }

    tracing_subscriber::fmt::init();

    let initial_args: Vec<String> = std::env::args().collect();
    let initial_send_paths = extract_send_paths(&initial_args);
    let initial_convert_paths = extract_convert_paths(&initial_args);
    let initial_magnet = extract_magnet_url(&initial_args);
    let is_system_agent = initial_args.iter().any(|a| a == "--system-agent");
    #[cfg(target_os = "windows")]
    if is_system_agent {
        let wv_dir = std::path::PathBuf::from(r"C:\ProgramData\Raydrop\WebView2System");
        let _ = std::fs::create_dir_all(&wv_dir);
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &wv_dir);
    } else {
        crate::win_service::mark_user_desktop_active();
    }
    let start_minimized = is_system_agent
        || (initial_args.iter().any(|a| a == "--minimized")
            && initial_send_paths.is_empty()
            && initial_convert_paths.is_empty());

    let builder = tauri::Builder::default();

    #[cfg(desktop)]
    let builder = if !is_system_agent {
        builder.plugin(tauri_plugin_single_instance::init(move |app, argv, _cwd| {
        let paths = extract_send_paths(&argv);
        let convert_paths = extract_convert_paths(&argv);
        let magnet = extract_magnet_url(&argv);

        crate::network::transport::popup_and_focus_main_window(app);

        if let Some(state_ref) = app.try_state::<Arc<AppState>>() {
            if let Some(m) = magnet {
                info!("Received magnet URL from secondary instance: {}", m);
                if let Ok(mut pending) = state_ref.pending_magnet_link.lock() {
                    *pending = Some(m.clone());
                }
                let _ = app.emit("open_magnet_link", m);
            }

            if !paths.is_empty() {
                info!("Received CLI --send paths from secondary instance: {:?}", paths);
                if let Ok(mut q) = state_ref.queued_cli_files.lock() {
                    q.extend(paths.clone());
                }
                let _ = app.emit("cli_send_files", paths);
            }

            if !convert_paths.is_empty() {
                info!("Received CLI --convert paths from secondary instance: {:?}", convert_paths);
                if let Ok(mut q) = state_ref.queued_convert_files.lock() {
                    q.extend(convert_paths.clone());
                }
                let _ = app.emit("cli_convert_files", convert_paths);
            }
        }
    }))
    } else {
        builder
    };

    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .setup(move |app| {
            let handle = app.handle().clone();

            let (db, identity, settings) =
                Database::init().expect("Failed to initialize Raydrop SQLite database");

            let local_ip = local_ip_address::local_ip()
                .map(|ip| ip.to_string())
                .unwrap_or_else(|_| "127.0.0.1".to_string());
            let listen_port = allocate_dynamic_port();

            let torrent_mgr = Arc::new(crate::torrent::TorrentManager::new(
                std::path::PathBuf::from(&settings.download_dir),
            ));

            let http_mgr = Arc::new(crate::http_downloader::HttpDownloadManager::new(
                std::path::PathBuf::from(&settings.download_dir),
                settings.auto_categorize,
                settings.max_concurrent_downloads,
            ));

            let folder_sync_mgr = Arc::new(crate::folder_sync::FolderSyncManager::new());

            let persisted_media_player: crate::media_player::MediaPlayerState = db
                .get_setting("rayamp_persisted_state")
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<crate::media_player::MediaPlayerState>(&s).ok())
                .map(|mut m| {
                    m.is_playing = false;
                    m
                })
                .unwrap_or_default();

            let app_state = Arc::new(AppState {
                db: Arc::new(db),
                identity,
                settings: Mutex::new(settings),
                local_ip,
                listen_port,
                wan_reflexive_addr: Mutex::new(None),
                signaling_connected: AtomicBool::new(false),
                signaling_tx: Mutex::new(None),
                quic_endpoint: Mutex::new(None),
                mesh_connections: Mutex::new(HashMap::new()),
                relay_streams: Mutex::new(HashMap::new()),
                pending_requests: Mutex::new(HashMap::new()),
                active_cancellations: Mutex::new(HashMap::new()),
                pending_wan_candidates: Mutex::new(HashMap::new()),
                queued_cli_files: Mutex::new(initial_send_paths.clone()),
                queued_convert_files: Mutex::new(initial_convert_paths.clone()),
                active_web_share: Mutex::new(None),
                torrent_manager: torrent_mgr,
                pending_magnet_link: Mutex::new(initial_magnet.clone()),
                http_downloader: http_mgr,
                folder_sync_watcher: folder_sync_mgr.clone(),
                pending_fs_requests: Mutex::new(HashMap::new()),
                pending_raybot_remote: Mutex::new(HashMap::new()),
                second_screen: Arc::new(crate::network::second_screen::SecondScreenState::new()),
                media_player: Arc::new(Mutex::new(persisted_media_player)),
                mcp_server: Arc::new(crate::mcp_server::McpServerManager::default()),
                telegram_bot: Arc::new(crate::telegram_bot::TelegramBotManager::default()),
                whatsapp_bot: Arc::new(crate::whatsapp_bot::WhatsAppBotManager::default()),
                llm_bridge: Arc::new(crate::llm_bridge::LlmBridgeManager::default()),
                ssh_manager: Arc::new(crate::ssh_manager::SshManager::default()),
                db_manager: Arc::new(crate::db_manager::DbManagerState::default()),
                devops_share: Arc::new(crate::devops_share::DevopsShareManager::default()),
                android_mirror: Arc::new(crate::android_mirror::AndroidMirrorState::default()),
                ios_mirror: Arc::new(crate::ios_mirror::IosMirrorState::default()),
                soundboard: Arc::new(crate::soundboard::SoundboardState::default()),
            });

            let state_for_setup = app_state.clone();
            app.manage(app_state);

            #[cfg(desktop)]
            if !is_system_agent {
                // Build System Tray Menu (user desktop instance only, never for headless --system-agent)
                let is_disc = state_for_setup.is_discoverable();
                let is_autostart = state_for_setup
                    .settings
                    .lock()
                    .map(|s| s.autostart)
                    .unwrap_or(true);
                let toggle_label = if is_disc {
                    "Status: Visible (Online)"
                } else {
                    "Status: Hidden (Offline)"
                };
                let autostart_label = if is_autostart {
                    "Auto-Start at Boot: ON"
                } else {
                    "Auto-Start at Boot: OFF"
                };
                let toggle_item =
                    MenuItem::with_id(app, "toggle_disc", toggle_label, true, None::<&str>)?;
                let autostart_item =
                    MenuItem::with_id(app, "toggle_autostart", autostart_label, true, None::<&str>)?;
                let open_item =
                    MenuItem::with_id(app, "open_dashboard", "Open Dashboard", true, None::<&str>)?;
                let quit_item = MenuItem::with_id(app, "quit", "Quit Raydrop", true, None::<&str>)?;
                let menu = Menu::with_items(
                    app,
                    &[&toggle_item, &autostart_item, &open_item, &quit_item],
                )?;

                let state_tray = state_for_setup.clone();
                let toggle_item_clone = toggle_item.clone();
                let autostart_item_clone = autostart_item.clone();
                let state_menu = state_tray.clone();

                let mut tray_builder = TrayIconBuilder::with_id("main_tray")
                    .menu(&menu)
                    .tooltip("Raydrop — Universal P2P File Transfer")
                    .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                        "toggle_disc" => {
                            let next = !state_menu.is_discoverable();
                            let _ = state_menu
                                .db
                                .set_setting("discoverable", if next { "true" } else { "false" });
                            if let Ok(mut s) = state_menu.settings.lock() {
                                s.discoverable = next;
                            }
                            if !next {
                                *state_menu.signaling_tx.lock().unwrap() = None;
                                state_menu
                                    .signaling_connected
                                    .store(false, std::sync::atomic::Ordering::Relaxed);
                                let _ = app_handle.emit("signaling_status_changed", false);
                            }
                            let new_label = if next {
                                "Status: Visible (Online)"
                            } else {
                                "Status: Hidden (Offline)"
                            };
                            let _ = toggle_item_clone.set_text(new_label);
                            let _ = app_handle.emit("discoverability_changed", next);
                        }
                        "toggle_autostart" => {
                            let current = state_menu
                                .settings
                                .lock()
                                .map(|s| s.autostart)
                                .unwrap_or(true);
                            let next = !current;
                            let _ = crate::os::set_autostart(next);
                            let _ = state_menu
                                .db
                                .set_setting("autostart", if next { "true" } else { "false" });
                            if let Ok(mut s) = state_menu.settings.lock() {
                                s.autostart = next;
                            }
                            let new_label = if next {
                                "Auto-Start at Boot: ON"
                            } else {
                                "Auto-Start at Boot: OFF"
                            };
                            let _ = autostart_item_clone.set_text(new_label);
                            let _ = app_handle.emit("autostart_changed", next);
                        }
                        "open_dashboard" => {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                crate::host_window_guard::restore(&w);
                            }
                        }
                        "quit" => {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                let _ = w.destroy();
                            }
                            crate::remote_input::set_host_cursor_hidden(false);
                crate::remote_capture::set_host_cursor_transparent(false);
                            crate::remote_audio::stop_host_audio_loopback();
                            crate::remote_capture::stop_native_screen_capture();
                            if let Some(state_ref) = app_handle.try_state::<Arc<AppState>>() {
                                *state_ref.signaling_tx.lock().unwrap() = None;
                                state_ref.db.checkpoint_wal();
                            }
                            app_handle.exit(0);
                            std::process::exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            let app_handle = tray.app_handle();
                            if let Some(w) = app_handle.get_webview_window("main") {
                                crate::host_window_guard::restore(&w);
                            }
                        }
                    });

                if let Ok(tray_img) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                {
                    tray_builder = tray_builder.icon(tray_img);
                } else if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
                let _ = tray_builder.build(app)?;

                // Run tray badge sync & OS shell/registry registrations off the main UI thread
                // so the window message loop never shows "Not Responding" on startup.
                let handle_os_init = handle.clone();
                let state_os_init = state_tray.clone();
                std::thread::spawn(move || {
                    if let Ok(counts) = state_os_init.db.get_unread_chat_counts() {
                        let total: u32 = counts.values().sum();
                        crate::tray_badge::update_tray_unread_badge(&handle_os_init, total);
                    }

                    match crate::os::register_context_menu() {
                        Ok(msg) => info!("{msg}"),
                        Err(e) => info!("OS Context Menu registration skipped: {e}"),
                    }

                    match crate::os::register_magnet_protocol() {
                        Ok(msg) => info!("{msg}"),
                        Err(e) => info!("Magnet protocol registration skipped: {e}"),
                    }

                    if is_autostart {
                        match crate::os::set_autostart(true) {
                            Ok(msg) => info!("{msg}"),
                            Err(e) => info!("OS Autostart registration skipped: {e}"),
                        }
                    }
                });

                // Background Cross-Platform Clipboard History Watcher (Windows, macOS, Linux)
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                {
                    let app_cb = handle.clone();
                    let state_cb = state_for_setup.clone();
                    std::thread::spawn(move || {
                        let mut last_seq: u64 = 0;
                        let mut last_hash = String::new();
                        loop {
                            std::thread::sleep(std::time::Duration::from_millis(900));
                            if commands::is_clipboard_watcher_suppressed() {
                                continue;
                            }
                            let seq = commands::get_clipboard_sequence_number();
                            if seq != 0 && seq == last_seq {
                                continue;
                            }
                            if seq != 0 {
                                last_seq = seq;
                            }
                            if let Ok(content) = commands::read_clipboard_content() {
                                if content.trim().is_empty() || content.len() > 6_000_000 {
                                    continue;
                                }
                                let hash = blake3::hash(content.as_bytes()).to_hex().to_string();
                                if hash == last_hash {
                                    continue;
                                }
                                last_hash = hash;
                                if let Ok(true) = state_cb.db.record_clipboard_entry(&content) {
                                    let _ = app_cb.emit("clipboard_history_updated", ());
                                }
                            }
                        }
                    });
                }
            }

            // Show & focus main window on startup (desktop only)
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let Some(main_win) = app.get_webview_window("main") {
                if let Ok(win_img) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png"))
                {
                    let _ = main_win.set_icon(win_img);
                }
                if start_minimized {
                    if is_system_agent {
                        let _ = main_win.set_skip_taskbar(true);
                    }
                    let _ = main_win.hide();
                } else {
                    let _ = main_win.show();
                    let _ = main_win.unminimize();
                    let _ = main_win.set_focus();
                    if !initial_send_paths.is_empty() || initial_magnet.is_some() {
                        crate::network::transport::popup_and_focus_main_window(&handle);
                    }
                }
                let win_clone = main_win.clone();
                crate::host_window_guard::start_watchdog(handle.clone());
                main_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        // While hosting a remote session keep the WebView alive (parked off-screen)
                        if crate::host_window_guard::on_close_requested(&win_clone) {
                            return;
                        }
                        let _ = win_clone.hide();
                    }
                });
            }

            // Background Periodic Torrent Stats Broadcast (UI session only)
            if !is_system_agent {
            let handle_for_torrents = handle.clone();
            let state_for_torrents = state_for_setup.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_millis(2000));
                let mut recorded_completed = std::collections::HashSet::<String>::new();
                let mut initialized = false;
                loop {
                    interval.tick().await;
                    let tasks = state_for_torrents.torrent_manager.list_torrents().await;
                    if !initialized {
                        for task in &tasks {
                            if task.status == "completed" {
                                recorded_completed.insert(task.id.clone());
                            }
                        }
                        initialized = true;
                    }
                    if !tasks.is_empty() {
                        for task in &tasks {
                            if task.status == "completed" && !recorded_completed.contains(&task.id) {
                                recorded_completed.insert(task.id.clone());
                                crate::network::transport::notify_os(
                                    &handle_for_torrents,
                                    "Torrent Download Complete",
                                    &format!(
                                        "{} ({}) has finished downloading.",
                                        task.name,
                                        crate::network::transport::format_bytes_human(task.total_bytes)
                                    ),
                                );
                            }
                        }
                        let _ = handle_for_torrents.emit("torrent_stats_update", &tasks);
                    }
                }
            });

            // Background Periodic HTTP Download Stats Broadcast (UI session only)
            let handle_for_http = handle.clone();
            let state_for_http = state_for_setup.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_millis(1500));
                let mut recorded_completed = std::collections::HashSet::<String>::new();
                loop {
                    interval.tick().await;
                    let tasks = state_for_http.http_downloader.list_tasks().await;
                    if !tasks.is_empty() {
                        for task in &tasks {
                            if task.status == "completed" && !recorded_completed.contains(&task.id) {
                                recorded_completed.insert(task.id.clone());
                                let rec = crate::db::storage::TransferRecord {
                                    id: format!("http_{}", task.id),
                                    peer_device_id: "http_accelerator".to_string(),
                                    peer_alias: "HTTP Accelerator".to_string(),
                                    direction: "incoming".to_string(),
                                    network_route: "wan_p2p".to_string(),
                                    total_files: 1,
                                    total_bytes: task.total_bytes,
                                    transferred_bytes: task.downloaded_bytes,
                                    status: "completed".to_string(),
                                    target_path: Some(task.save_path.clone()),
                                    source_paths: Some(
                                        serde_json::to_string(&vec![&task.save_path])
                                            .unwrap_or_default(),
                                    ),
                                    error_reason: None,
                                    created_at: crate::db::storage::now_unix_secs(),
                                };
                                let _ = state_for_http.db.upsert_transfer(&rec);
                                let _ = handle_for_http.emit("transfer_state_changed", &rec);
                                crate::network::transport::notify_os(
                                    &handle_for_http,
                                    "Download Complete",
                                    &format!(
                                        "{} ({}) has finished downloading.",
                                        task.filename,
                                        crate::network::transport::format_bytes_human(
                                            task.total_bytes.max(task.downloaded_bytes)
                                        )
                                    ),
                                );
                            }
                        }
                        let _ = handle_for_http.emit("http_download_stats_update", &tasks);
                    }
                }
            });
            }

            // Start Background Networking Daemons (TCP + QUIC + mDNS + WAN Signaling/STUN)
            start_transport_listeners(handle.clone(), state_for_setup.clone());
            start_mdns_daemon(handle.clone(), state_for_setup.clone());
            start_signaling_daemon(handle.clone(), state_for_setup.clone());

            // Initialize Continuous Real-Time Folder Mirroring (staggered off main thread)
            let handle_sync = handle.clone();
            let state_sync = state_for_setup.clone();
            let fsm = folder_sync_mgr.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                fsm.init_all_auto_tasks(handle_sync, state_sync);
            });

            // Start Local Loopback Server for Chrome/Edge Browser Extension (IDM mode, user session only)
            if !is_system_agent {
                let ai_cfg = crate::ai_agent::load_ai_mcp_config(&state_for_setup.db);
                crate::mcp_server::restart_mcp_server(
                    handle.clone(),
                    state_for_setup.clone(),
                    ai_cfg.mcp_enabled,
                    ai_cfg.mcp_port,
                    ai_cfg.mcp_auth_token.clone(),
                );
                crate::telegram_bot::restart_telegram_bot(handle.clone(), state_for_setup.clone());
                #[cfg(desktop)]
                {
                    let handle_ytdlp = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                        let _ = crate::media_player::ensure_ytdlp_installed(Some(&handle_ytdlp)).await;
                    });
                }
                let handle_llm = handle.clone();
                let state_llm = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                    let _ = tokio::task::spawn_blocking(move || {
                        state_llm.llm_bridge.init_from_db(&handle_llm, &state_llm.db);
                    })
                    .await;
                });
                browser_bridge::start_browser_bridge_daemon(handle.clone(), state_for_setup.clone());
                let state_outbox = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                        if state_outbox
                            .signaling_connected
                            .load(std::sync::atomic::Ordering::Relaxed)
                        {
                            commands::probe_queued_transfer_peers_presence(&state_outbox);
                        }
                    }
                });
                let handle_bg = handle.clone();
                let state_bg = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                    db_manager::start_db_backup_scheduler(handle_bg.clone(), state_bg.clone());
                    uptime_monitor::start_uptime_monitor_loop(handle_bg.clone(), state_bg.clone());
                    whatsapp_bot::auto_start_whatsapp_bot_if_enabled(handle_bg, state_bg);
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            browser_bridge::run_web_speedtest,
            llm_bridge::get_llm_bridge_status,
            llm_bridge::update_llm_bridge_provider,
            llm_bridge::refresh_llm_bridge_models,
            llm_bridge::test_llm_bridge_provider,
            llm_bridge::get_llm_bridge_network_info,
            llm_bridge::discover_peer_llm_bridges,
            llm_bridge::get_peer_llm_proxies,
            llm_bridge::start_peer_llm_proxy,
            llm_bridge::stop_peer_llm_proxy,
            llm_bridge::detect_local_ai_services,
            mcp_library::mcp_library_list,
            mcp_library::mcp_library_supported_agents,
            mcp_library::mcp_library_inspect,
            mcp_library::mcp_library_save,
            mcp_library::mcp_library_delete,
            mcp_library::mcp_library_test,
            mcp_library::mcp_library_toggle_bot,
            mcp_library::mcp_library_install_agent,
            mcp_library::mcp_library_uninstall_agent,
            mcp_library::mcp_library_popular_presets,
            commands::get_app_state,
            commands::save_cloud_session,
            commands::logout_cloud_session,
            commands::sync_cloud_data_to_local,
            commands::delete_local_contact,
            commands::toggle_discoverability,
            commands::toggle_autostart,
            commands::update_settings,
            commands::set_ui_theme,
            commands::get_contacts,
            commands::add_wan_contact,
            commands::update_contact_trust,
            commands::initiate_transfer,
            commands::resume_transfer,
            commands::pause_transfer,
            commands::respond_transfer_request,
            commands::cancel_transfer,
            commands::get_transfer_history,
            commands::delete_transfer_record,
            commands::clear_transfer_history,
            commands::register_os_context_menu,
            commands::open_file_path,
            commands::open_folder_path,
            commands::focus_main_window,
            commands::get_win11_direct_menu,
            commands::toggle_win11_direct_menu,
            commands::check_app_update,
            commands::download_and_install_update,
            commands::send_chat_message,
            commands::get_chat_messages,
            commands::mark_chat_messages_read,
            commands::clear_chat_messages,
            commands::get_chat_thread_peers,
            commands::get_unread_chat_counts,
            commands::create_chat_group,
            commands::get_chat_groups,
            commands::get_chat_group,
            commands::update_chat_group_details,
            commands::invite_group_members,
            commands::remove_group_member,
            commands::set_member_role,
            commands::set_group_send_permission,
            commands::leave_chat_group,
            commands::send_group_chat_message,
            commands::update_tray_badge,
            commands::open_external_url,
            commands::get_file_thumbnail,
            commands::start_web_share,
            commands::stop_web_share,
            commands::read_system_clipboard,
            commands::read_system_clipboard_if_changed,
            commands::get_clipboard_sequence_number,
            commands::list_clipboard_history,
            commands::clipboard_read_rich,
            commands::clipboard_save_workspace_media,
            commands::clipboard_read_file_base64,
            commands::clipboard_download_to_downloads,
            commands::clipboard_copy_file_to_os,
            commands::tts_speak_indonesian,
            commands::copy_clipboard_history_item,
            commands::toggle_pin_clipboard_item,
            commands::delete_clipboard_history_item,
            commands::clear_clipboard_history,
            commands::update_clipboard_history_image,
            commands::list_notes,
            commands::save_note,
            commands::toggle_pin_note,
            commands::toggle_archive_note,
            commands::delete_note,
            commands::write_system_clipboard,
            commands::save_base64_image,
            commands::broadcast_clipboard,
            commands::set_speed_limit,
            commands::list_folder_sync_tasks,
            commands::add_folder_sync_task,
            commands::toggle_folder_sync_auto,
            commands::delete_folder_sync_task,
            commands::trigger_folder_sync,
            commands::add_torrent_magnet,
            commands::list_torrent_tasks,
            commands::pause_torrent_task,
            commands::resume_torrent_task,
            commands::delete_torrent_task,
            commands::get_pending_magnet_link,
            commands::add_http_download,
            commands::list_http_downloads,
            commands::pause_http_download,
            commands::resume_http_download,
            commands::update_http_download_url,
            commands::delete_http_download,
            commands::open_browser_extension_dir,
            commands::open_browser_extension_url,
            commands::set_my_avatar,
            commands::get_my_avatar,
            commands::get_peer_avatar,
            commands::set_contact_custom_name,
            commands::start_http_download_now,
            commands::execute_system_power_action,
            commands::calculate_file_hash,
            commands::get_direct_listen_address,
            commands::connect_peer_by_ip,
            commands::list_shared_folders,
            commands::add_shared_folder,
            commands::delete_shared_folder,
            commands::browse_remote_shares,
            commands::browse_remote_dir,
            commands::pull_remote_file,
            commands::send_meeting_signal,
            commands::request_peer_avatar,
            commands::get_remote_desktop_settings,
            commands::save_remote_desktop_settings,
            commands::verify_remote_desktop_pin,
            commands::simulate_remote_mouse_move,
            commands::simulate_remote_mouse_move_relative,
            commands::simulate_remote_gamepad,
            commands::request_direct_mesh,
            commands::respond_direct_mesh,
            commands::revoke_direct_mesh,
            commands::get_lan_connection_statuses,
            commands::get_virtual_display_status,
            commands::set_virtual_display_enabled,
            commands::set_client_keyboard_lock,
            commands::simulate_remote_mouse_click,
            commands::simulate_remote_mouse_wheel,
            commands::simulate_remote_keyboard_key,
            commands::simulate_remote_shortcut,
            commands::release_remote_modifiers,
            commands::get_host_screen_size,
            commands::set_host_cursor_hidden,
            commands::set_remote_host_session_active,
            commands::get_host_monitors,
            commands::set_host_target_monitor,
            commands::get_monitor_resolutions,
            commands::set_monitor_resolution,
            commands::get_extend_platform_info,
            commands::enable_linux_virtual_display,
            commands::disable_linux_virtual_display,
            commands::execute_remote_power_action,
            commands::send_wake_on_lan,
            commands::send_wake_on_lan_auto,
            commands::start_host_audio_loopback,
            commands::stop_host_audio_loopback,
            commands::start_second_screen_server,
            commands::set_second_screen_source,
            commands::stop_second_screen_server,
            commands::push_second_screen_frame,
            commands::record_activity_tick,
            commands::open_system_display_settings,
            commands::start_native_screen_capture,
            commands::stop_native_screen_capture,
            commands::ack_native_screen_frame,
            commands::is_secure_desktop_active,
            commands::check_unattended_boot_service,
            commands::install_unattended_boot_service,
            commands::check_windows_service_status,
            commands::install_windows_service,
            commands::uninstall_windows_service,
            commands::get_system_telemetry,
            commands::get_transfer_analytics,
            commands::get_image_metadata,
            commands::convert_and_process_images,
            commands::generate_mobile_icons_zip,
            commands::detect_document_engines,
            commands::convert_documents,
            commands::media_search_ytmusic,
            commands::media_resolve_stream,
            commands::media_download_ytmusic,
            commands::media_get_state,
            commands::media_sync_frontend_state,
            commands::media_dispatch_command,
            commands::media_list_playlists,
            commands::media_create_playlist,
            commands::media_rename_playlist,
            commands::media_delete_playlist,
            commands::media_list_playlist_items,
            commands::media_add_playlist_item,
            commands::media_remove_playlist_item,
            commands::media_reorder_playlist_items,
            commands::get_ai_mcp_config,
            commands::save_ai_mcp_config,
            commands::get_ai_mcp_runtime_status,
            ai_agent::raybot_list_sessions,
            ai_agent::raybot_create_session,
            ai_agent::raybot_rename_session,
            ai_agent::raybot_delete_session,
            ai_agent::raybot_get_messages,
            ai_agent::raybot_send_message,
            ai_agent::raybot_stop_agent,
            ai_agent::raybot_resolve_approval,
            ai_agent::raybot_undo_checkpoint,
            ai_agent::raybot_transcribe_audio_base64,
            ai_agent::raybot_local_wake_detect,
            ai_agent::raybot_remote_send_message,
            ai_agent::raybot_remote_get_projects_overview,
            ai_agent::raybot_remote_select_project,
            ai_agent::broadcast_rayamp_activity,
            commands::test_llm_connection_cmd,
            commands::verify_telegram_token_cmd,
            commands::detect_media_converter_engine,
            commands::convert_media_files,
            skills::commands::skills_init_library,
            skills::commands::skills_search,
            skills::commands::skills_get_detail,
            skills::commands::skills_get_files,
            skills::commands::skills_preview_file,
            skills::commands::skills_import_local_folder,
            skills::commands::skills_import_zip,
            skills::commands::skills_export_zip,
            skills::commands::skills_discover_github,
            skills::commands::skills_import_github,
            skills::commands::skills_delete,
            skills::commands::skills_toggle_favorite,
            skills::commands::skills_list_sources,
            skills::commands::skills_add_source,
            skills::commands::skills_toggle_source,
            skills::commands::skills_refresh_source,
            skills::commands::skills_remove_source,
            skills::commands::skills_detect_agents,
            skills::commands::skills_get_agents,
            skills::commands::skills_configure_agent_path,
            skills::commands::skills_validate_agent_path,
            skills::commands::skills_get_compatibility,
            skills::commands::skills_preview_install,
            skills::commands::skills_install,
            skills::commands::skills_list_installed,
            skills::commands::skills_scan_project_folder,
            skills::commands::skills_list_scanned_projects,
            skills::commands::skills_remove_scanned_project,
            skills::commands::skills_uninstall,
            skills::commands::skills_update_check,
            skills::commands::skills_rollback,
            skills::commands::skills_get_install_history,
            skills::commands::skills_list_presets,
            skills::commands::skills_save_preset,
            skills::commands::skills_delete_preset,
            skills::commands::skills_get_settings,
            skills::commands::skills_update_settings,
            skills::commands::skills_get_raybot_enabled,
            skills::commands::skills_toggle_raybot,
            project_workspace::raybot_get_projects_overview,
            project_workspace::raybot_set_projects_root,
            project_workspace::raybot_scan_projects,
            project_workspace::raybot_select_project,
            project_workspace::raybot_add_project_relation,
            ssh_manager::ssh_list_workspace,
            ssh_manager::ssh_save_group,
            ssh_manager::ssh_delete_group,
            ssh_manager::ssh_save_server,
            ssh_manager::ssh_delete_server,
            ssh_manager::ssh_connect,
            ssh_manager::ssh_test_connection,
            ssh_manager::ssh_send_input,
            ssh_manager::ssh_resize,
            ssh_manager::ssh_disconnect,
            ssh_manager::ssh_check_server_health,
            db_manager::dbm_list_overview,
            db_manager::dbm_save_group,
            db_manager::dbm_delete_group,
            db_manager::dbm_save_connection,
            db_manager::dbm_delete_connection,
            db_manager::dbm_install_tool,
            db_manager::dbm_start_local_server,
            db_manager::dbm_stop_local_server,
            db_manager::dbm_get_php_settings,
            db_manager::dbm_save_php_settings,
            db_manager::dbm_launch_admin,
            db_manager::dbm_stop_admin,
            db_manager::dbm_backup_now,
            db_manager::dbm_restore_backup,
            db_manager::dbm_save_schedule,
            db_manager::dbm_delete_schedule,
            db_manager::dbm_check_health,
            db_manager::dbm_test_connection,
            db_manager::dbm_create_database,
            uptime_monitor::uptime_list_overview,
            uptime_monitor::uptime_save_group,
            uptime_monitor::uptime_delete_group,
            uptime_monitor::uptime_save_monitor,
            uptime_monitor::uptime_delete_monitor,
            uptime_monitor::uptime_check_now,
            uptime_monitor::uptime_export_status_html,
            uptime_monitor::uptime_publish_status_page,
            uptime_monitor::uptime_unpublish_status_page,
            devops_share::devops_share_config,
            devops_share::devops_respond_share,
            llm_bridge::install_llm_bridge_cli,
            whatsapp_bot::wa_get_status,
            whatsapp_bot::wa_get_config,
            whatsapp_bot::wa_save_config,
            whatsapp_bot::wa_connect,
            whatsapp_bot::wa_disconnect,
            whatsapp_bot::wa_logout,
            whatsapp_bot::wa_list_groups,
            whatsapp_bot::wa_list_knowledge,
            whatsapp_bot::wa_add_knowledge,
            whatsapp_bot::wa_add_knowledge_file,
            whatsapp_bot::wa_delete_knowledge,
            whatsapp_bot::wa_list_commands,
            whatsapp_bot::wa_save_command,
            whatsapp_bot::wa_delete_command,
            whatsapp_bot::wa_get_logs,
            remote_input::check_vigem_installed,
            remote_input::install_vigem_driver,
            android_mirror::android_mirror_get_tools_status,
            android_mirror::android_mirror_install_tools,
            android_mirror::android_mirror_list_devices,
            android_mirror::android_mirror_connect_wifi,
            android_mirror::android_mirror_pair_wifi,
            android_mirror::android_mirror_switch_to_wifi,
            android_mirror::android_mirror_disconnect,
            android_mirror::android_mirror_push_or_install,
            android_mirror::android_mirror_start,
            android_mirror::android_mirror_stop,
            ios_mirror::ios_mirror_get_status,
            ios_mirror::ios_mirror_install,
            ios_mirror::ios_mirror_start,
            ios_mirror::ios_mirror_stop,
            soundboard::soundboard_sync_shortcuts,
            soundboard::soundboard_install_vbcable,
            soundboard::soundboard_build_share_bundle_json,
            soundboard::soundboard_save_imported_audio,
            soundboard::soundboard_save_share_bundle,
            soundboard::soundboard_read_share_bundle,
            soundboard::soundboard_save_temp_audio,
            soundboard::soundboard_write_text_file,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Raydrop Tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                crate::remote_input::set_host_cursor_hidden(false);
                crate::remote_capture::set_host_cursor_transparent(false);
                crate::remote_input::restore_client_gamebar_setting();
                crate::remote_audio::stop_host_audio_loopback();
                crate::remote_capture::stop_native_screen_capture();
                if let Some(state_ref) = app_handle.try_state::<Arc<AppState>>() {
                    crate::android_mirror::shutdown_all_scrcpy(&state_ref.android_mirror);
                    crate::ios_mirror::shutdown_ios_mirror(&state_ref.ios_mirror);
                    state_ref.whatsapp_bot.shutdown();
                    crate::db_manager::shutdown_local_db_servers(&state_ref.db_manager);
                    *state_ref.signaling_tx.lock().unwrap() = None;
                    state_ref.db.checkpoint_wal();
                }
            }
        });
}

