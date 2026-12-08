use clap::{Parser, Subcommand};
use qrcode::{Color, QrCode};
use raydrop_lib::ai_agent::{load_ai_mcp_config, save_ai_mcp_config};
use raydrop_lib::db::storage::resolve_app_data_dir;
use raydrop_lib::network::{
    mdns::start_mdns_daemon, signaling::start_signaling_daemon,
    transport::start_transport_listeners,
};
use raydrop_lib::runtime::HeadlessApp;
use raydrop_lib::whatsapp_bot::{connect_wa_bot, load_wa_config, save_wa_config_db};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tracing::{error, info, warn};

#[derive(Parser)]
#[command(
    name = "raydrop",
    version,
    about = "Raydrop Headless Server & CLI (P2P, LLM Bridge, MCP, WhatsApp/Telegram Bot, DevOps)"
)]
struct Cli {
    /// Override persistent data directory (SQLite, WA session, keys)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run Raydrop headless server daemon (P2P, LLM Bridge, MCP, WhatsApp/Telegram Bot, Uptime, DB Backup, Sync)
    Serve {
        /// Skip P2P networking (mDNS, QUIC/TCP, WAN signaling)
        #[arg(long)]
        no_p2p: bool,
        /// Skip LLM Bridge providers
        #[arg(long)]
        no_llm: bool,
        /// Skip MCP HTTP/SSE server
        #[arg(long)]
        no_mcp: bool,
        /// Skip Telegram Bot
        #[arg(long)]
        no_tg: bool,
        /// Skip WhatsApp Bot auto-connect
        #[arg(long)]
        no_wa: bool,
        /// Force WhatsApp Bot auto-connect even if disabled in config
        #[arg(long)]
        wa: bool,
        /// Skip DB Backup scheduler & Uptime monitor
        #[arg(long)]
        no_devops: bool,
        /// Auto-accept incoming P2P file/folder transfers from any peer (not just own devices)
        #[arg(long)]
        auto_accept: bool,
        /// Override download directory for incoming transfers
        #[arg(long)]
        download_dir: Option<PathBuf>,
    },
    /// Send files or folders to a peer device over P2P (LAN/WAN)
    Send {
        /// Target peer Device ID or Alias
        #[arg(long, short)]
        to: String,
        /// One or more file/folder paths to send
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Show recent P2P file/folder transfer history
    Transfers {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Show server identity, paths, and configured services status
    Status,
    /// Login to your Raydrop account interactively (links this server to My Devices & enables auto-accept DevOps Share)
    Login,
    /// Logout from your Raydrop account on this server
    Logout,
    /// Manage WhatsApp Bot & CS (login QR in terminal, config, status, logout)
    Wa {
        #[command(subcommand)]
        action: WaCommands,
    },
    /// Manage Telegram Bot configuration
    Tg {
        #[command(subcommand)]
        action: TgCommands,
    },
    /// Manage LLM Bridge & MCP Server
    Llm {
        #[command(subcommand)]
        action: LlmCommands,
    },
    /// Manage Uptime Monitors
    Monitor {
        #[command(subcommand)]
        action: MonitorCommands,
    },
    /// Manage Databases (list, health, backup, restore, schedules, history, tools)
    Db {
        #[command(subcommand)]
        action: DbCommands,
    },
    /// Manage P2P Peer identity & discoverability
    Peer {
        #[command(subcommand)]
        action: PeerCommands,
    },
    /// Update Raydrop CLI from GitHub Releases
    Update,
}

#[derive(Subcommand)]
enum WaCommands {
    /// Connect WhatsApp Bridge and render QR code directly in terminal
    Login,
    /// Show WhatsApp Bot configuration
    Status,
    /// Update WhatsApp Bot configuration
    Config {
        #[arg(long)]
        enable: Option<bool>,
        /// Comma-separated owner phone numbers (e.g. 6281234567890)
        #[arg(long)]
        owners: Option<String>,
        /// DM mode: all | selected | off
        #[arg(long)]
        dm_mode: Option<String>,
        /// Additional role / system prompt
        #[arg(long)]
        prompt: Option<String>,
        /// Natural typing delay in milliseconds
        #[arg(long)]
        typing_delay: Option<u64>,
    },
    /// Logout and clear WhatsApp session
    Logout,
}

#[derive(Subcommand)]
enum TgCommands {
    /// Configure & verify Telegram Bot token
    Setup {
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        enable: Option<bool>,
        /// Comma-separated allowed Telegram chat IDs
        #[arg(long)]
        chat_ids: Option<String>,
    },
    /// Show Telegram Bot status & config
    Status,
}

#[derive(Subcommand)]
enum LlmCommands {
    /// Show configured LLM providers & MCP Server settings
    Status,
    /// Enable/disable or change port of an LLM Bridge provider (e.g. agy, claude, codex, gemini, opencode)
    Provider {
        /// Provider ID (agy | claude | codex | gemini | opencode)
        id: String,
        #[arg(long)]
        enable: Option<bool>,
        #[arg(long)]
        port: Option<u16>,
    },
    /// Configure MCP Server (port, enabled, auth token)
    Mcp {
        #[arg(long)]
        enable: Option<bool>,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        token: Option<String>,
    },
}

#[derive(Subcommand)]
enum MonitorCommands {
    /// List configured uptime monitors
    List,
    /// Add a new HTTP uptime monitor
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        url: String,
        #[arg(long, default_value_t = 5)]
        interval_minutes: i64,
    },
}

#[derive(Subcommand)]
enum DbCommands {
    /// List saved database connections
    List,
    /// Add or update a database connection
    Add {
        #[arg(long)]
        name: String,
        /// Database type: mysql | postgres | sqlite
        #[arg(long, default_value = "mysql")]
        db_type: String,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long, default_value = "root")]
        user: String,
        #[arg(long, default_value = "")]
        password: String,
        #[arg(long, default_value = "")]
        database: String,
        #[arg(long)]
        backup_dir: Option<String>,
    },
    /// Add or update an automatic database backup schedule
    ScheduleAdd {
        /// Database connection ID
        #[arg(long)]
        connection_id: String,
        /// Backup interval in minutes (e.g. 60, 1440)
        #[arg(long, default_value_t = 1440)]
        interval_minutes: i64,
        /// Optional 5-field cron expression
        #[arg(long)]
        cron: Option<String>,
        /// Number of recent backups to retain
        #[arg(long, default_value_t = 7)]
        keep_last: i64,
        #[arg(long, default_value_t = true)]
        enabled: bool,
    },
    /// Check database connection health & latency
    Health {
        /// Database connection ID
        connection_id: String,
    },
    /// Run an immediate database backup
    Backup {
        /// Database connection ID
        connection_id: String,
    },
    /// Restore a database from a .sql or .sql.gz backup file (Safe Restore: requires empty DB)
    Restore {
        /// Database connection ID
        connection_id: String,
        /// Path to .sql or .sql.gz backup file
        file_path: String,
    },
    /// Show recent database backup history
    History,
    /// List scheduled database backups
    Schedules,
    /// Check detected database CLI tools (mysql, mysqldump, psql, pg_dump, sqlite3)
    Tools,
}

#[derive(Subcommand)]
enum PeerCommands {
    /// Print Peer Device ID, Alias, Local IP, and Ed25519 pubkey
    Info,
    /// List known peers & My Devices from local database
    List,
    /// Set device alias name
    Alias { name: String },
    /// Toggle P2P discoverability
    Discoverable { enabled: bool },
}

fn get_api_base_url(signaling_url: &str) -> String {
    let trimmed = if signaling_url.trim().is_empty() {
        "wss://stun.raydrop.web.id/ws"
    } else {
        signaling_url.trim()
    };
    let http_url = if let Some(rest) = trimmed.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        trimmed.to_string()
    };
    http_url
        .trim_end_matches('/')
        .strip_suffix("/ws")
        .unwrap_or(http_url.trim_end_matches('/'))
        .to_string()
}

fn prompt_line(label: &str) -> String {
    use std::io::Write;
    print!("{label}");
    let _ = std::io::stdout().flush();
    let mut buf = String::new();
    let _ = std::io::stdin().read_line(&mut buf);
    buf.trim().to_string()
}

fn prompt_password(label: &str) -> String {
    use std::io::Write;
    print!("{label}");
    let _ = std::io::stdout().flush();

    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let fd = std::io::stdin().as_raw_fd();
        unsafe {
            let mut term: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut term) == 0 {
                let old_lflag = term.c_lflag;
                term.c_lflag &= !libc::ECHO;
                let _ = libc::tcsetattr(fd, libc::TCSANOW, &term);
                let mut buf = String::new();
                let _ = std::io::stdin().read_line(&mut buf);
                term.c_lflag = old_lflag;
                let _ = libc::tcsetattr(fd, libc::TCSANOW, &term);
                println!();
                return buf.trim().to_string();
            }
        }
    }

    let mut buf = String::new();
    let _ = std::io::stdin().read_line(&mut buf);
    buf.trim().to_string()
}

fn resolve_resource_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("RAYDROP_RESOURCE_DIR") {
        let p = PathBuf::from(env_dir);
        if p.exists() {
            return p;
        }
    }
    let candidates = [
        PathBuf::from("/usr/local/share/raydrop"),
        PathBuf::from("/usr/share/raydrop"),
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(".")),
        PathBuf::from("."),
    ];
    for c in &candidates {
        if c.join("wa-bridge").exists() {
            return c.clone();
        }
    }
    resolve_app_data_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn render_qr_terminal(data: &str) {
    match QrCode::new(data.as_bytes()) {
        Ok(code) => {
            let width = code.width();
            let colors = code.to_colors();
            let is_dark = |x: isize, y: isize| -> bool {
                if x < 0 || y < 0 || x >= width as isize || y >= width as isize {
                    false
                } else {
                    colors[(y as usize) * width + (x as usize)] == Color::Dark
                }
            };
            println!();
            let border = 2isize;
            let mut y = -border;
            while y < (width as isize) + border {
                let mut line = String::new();
                for x in -border..((width as isize) + border) {
                    let top = is_dark(x, y);
                    let bottom = is_dark(x, y + 1);
                    let ch = match (top, bottom) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    };
                    line.push(ch);
                }
                println!("  {line}");
                y += 2;
            }
            println!();
        }
        Err(e) => {
            println!("(Gagal render QR ke terminal: {e})\nRaw QR: {data}");
        }
    }
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Some(ref dir) = cli.data_dir {
        std::env::set_var("RAYDROP_DATA_DIR", dir);
    }

    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    let state = match raydrop_lib::create_headless_app_state() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error initializing Raydrop state: {e}");
            std::process::exit(1);
        }
    };

    let data_dir = resolve_app_data_dir().unwrap_or_else(|_| PathBuf::from("."));
    let resource_dir = resolve_resource_dir();
    let app = HeadlessApp::new(data_dir.clone(), resource_dir.clone());
    app.manage(state.clone());

    match cli.command {
        Commands::Serve {
            no_p2p,
            no_llm,
            no_mcp,
            no_tg,
            no_wa,
            wa,
            no_devops,
            auto_accept,
            download_dir,
        } => {
            if let Some(ref dl) = download_dir {
                let _ = std::fs::create_dir_all(dl);
                let dl_str = dl.to_string_lossy().to_string();
                let _ = state.db.set_setting("download_dir", &dl_str);
                if let Ok(mut s) = state.settings.lock() {
                    s.download_dir = dl_str;
                }
            }
            info!(
                "Starting Raydrop Headless Server v{} (device_id={}, ip={}, auto_accept={})",
                env!("CARGO_PKG_VERSION"),
                state.identity.device_id,
                state.local_ip,
                auto_accept
            );

            if !no_p2p {
                start_transport_listeners(app.clone(), state.clone());
                start_mdns_daemon(app.clone(), state.clone());
                start_signaling_daemon(app.clone(), state.clone());

                let app_sync = app.clone();
                let state_sync = state.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    state_sync
                        .folder_sync_watcher
                        .init_all_auto_tasks(app_sync, state_sync.clone());
                });
            }

            let ai_cfg = load_ai_mcp_config(&state.db);
            if !no_mcp {
                raydrop_lib::mcp_server::restart_mcp_server(
                    app.clone(),
                    state.clone(),
                    ai_cfg.mcp_enabled,
                    ai_cfg.mcp_port,
                    ai_cfg.mcp_auth_token.clone(),
                );
            }

            if !no_llm {
                let app_llm = app.clone();
                let state_llm = state.clone();
                tokio::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        state_llm.llm_bridge.init_from_db(&app_llm, &state_llm.db);
                    })
                    .await;
                });
            }

            if !no_tg {
                raydrop_lib::telegram_bot::restart_telegram_bot(app.clone(), state.clone());
            }

            let wa_cfg = load_wa_config(&state.db);
            if !no_wa && (wa || wa_cfg.enabled) {
                let app_wa = app.clone();
                let state_wa = state.clone();
                tokio::spawn(async move {
                    if let Err(e) = connect_wa_bot(&app_wa, &state_wa).await {
                        warn!("WhatsApp Bot auto-connect failed: {e}");
                    }
                });
            }

            if !no_devops {
                let app_bg = app.clone();
                let state_bg = state.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    raydrop_lib::db_manager::start_db_backup_scheduler(
                        app_bg.clone(),
                        state_bg.clone(),
                    );
                    raydrop_lib::uptime_monitor::start_uptime_monitor_loop(app_bg, state_bg);
                });
            }

            let mut rx = app.subscribe();
            let state_ev = state.clone();
            tokio::spawn(async move {
                while let Ok((ev, val)) = rx.recv().await {
                    match ev.as_str() {
                        "incoming_transfer_request" => {
                            let sid = val.get("session_id").and_then(|s| s.as_str()).unwrap_or("");
                            let sender = val.get("sender_alias").and_then(|s| s.as_str()).unwrap_or("Unknown");
                            let files = val.get("total_files").and_then(|n| n.as_u64()).unwrap_or(0);
                            let bytes = val.get("total_size_bytes").and_then(|n| n.as_u64()).unwrap_or(0);
                            if auto_accept && !sid.is_empty() {
                                let dl = state_ev.settings.lock().unwrap().download_dir.clone();
                                if let Some(tx) = state_ev.pending_requests.lock().unwrap().remove(sid) {
                                    let _ = tx.send(raydrop_lib::state::IncomingRequestDecision {
                                        accepted: true,
                                        target_directory: Some(dl.clone()),
                                    });
                                    info!("[P2P] Auto-accepted transfer {sid} ({files} files, {bytes}B) from {sender} -> {dl}");
                                }
                            } else {
                                info!("[P2P] Incoming transfer {sid} ({files} files, {bytes}B) from {sender} awaiting approval (pass --auto-accept to accept non-own peers)");
                            }
                        }
                        "wa_bot_status" => {
                            if let Some(st) = val.get("status").and_then(|s| s.as_str()) {
                                info!("[WhatsApp] status={st}");
                                if st == "qr_ready" {
                                    if let Some(qr) = val.get("qr_data").and_then(|s| s.as_str()) {
                                        if !qr.is_empty() {
                                            info!("[WhatsApp] Scan QR below or run `raydrop wa login`:");
                                            render_qr_terminal(qr);
                                        }
                                    }
                                }
                            }
                        }
                        "devops_share_received" | "transfer_state_changed" | "uptime_monitor_updated" => {
                            info!("[event:{ev}] {val}");
                        }
                        _ => {}
                    }
                }
            });

            info!("Raydrop Server is running. Press Ctrl+C to stop.");
            wait_for_shutdown_signal().await;
            info!("Shutting down Raydrop Server...");
            state.whatsapp_bot.shutdown();
            if let Ok(mut guard) = state.signaling_tx.lock() {
                *guard = None;
            }
            state.signaling_connected.store(false, Ordering::Relaxed);
            state.db.checkpoint_wal();
            info!("Shutdown complete.");
        }

        Commands::Send { to, paths } => {
            let mut resolved_paths = Vec::new();
            for p in paths {
                if !p.exists() {
                    eprintln!("Path does not exist: {}", p.display());
                    std::process::exit(1);
                }
                let abs = std::fs::canonicalize(&p).unwrap_or(p);
                resolved_paths.push(abs.to_string_lossy().to_string());
            }

            start_transport_listeners(app.clone(), state.clone());
            start_mdns_daemon(app.clone(), state.clone());
            start_signaling_daemon(app.clone(), state.clone());

            println!("Discovering peers & waiting for P2P transport...");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            let mut target_id: Option<String> = None;
            while std::time::Instant::now() < deadline {
                let quic_ready = state.quic_endpoint.lock().unwrap().is_some();
                if target_id.is_none() {
                    let contacts = state.db.list_contacts().unwrap_or_default();
                    let to_lower = to.trim().to_lowercase();
                    if let Some(c) = contacts.into_iter().find(|c| {
                        c.device_id.eq_ignore_ascii_case(to.trim())
                            || c.device_id.to_lowercase().starts_with(&to_lower)
                            || c.alias_name.eq_ignore_ascii_case(to.trim())
                            || c.custom_name
                                .as_deref()
                                .map(|n| n.eq_ignore_ascii_case(to.trim()))
                                .unwrap_or(false)
                    }) {
                        target_id = Some(c.device_id);
                    }
                }
                if quic_ready && target_id.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }

            let target_device_id = target_id.unwrap_or_else(|| to.clone());
            println!("Sending {} path(s) to {target_device_id}...", resolved_paths.len());

            let mut rx = app.subscribe();
            let session_id = match raydrop_lib::network::transport::initiate_peer_transfer(
                app.clone(),
                state.clone(),
                target_device_id,
                resolved_paths,
            )
            .await
            {
                Ok(sid) => sid,
                Err(e) => {
                    eprintln!("Transfer failed to start: {e}");
                    std::process::exit(1);
                }
            };

            println!("Transfer started (session={session_id}). Waiting for completion...");
            let mut exit_code = 0;
            while let Ok((ev, val)) = rx.recv().await {
                if ev == "transfer_state_changed" {
                    let sid = val.get("id").and_then(|s| s.as_str()).unwrap_or("");
                    if sid == session_id {
                        let status = val.get("status").and_then(|s| s.as_str()).unwrap_or("");
                        let done = val.get("transferred_bytes").and_then(|n| n.as_u64()).unwrap_or(0);
                        let total = val.get("total_bytes").and_then(|n| n.as_u64()).unwrap_or(0);
                        let pct = if total > 0 { (done * 100) / total } else { 0 };
                        println!("  [{status}] {done}/{total} bytes ({pct}%)");
                        match status {
                            "completed" => {
                                println!("Transfer completed successfully!");
                                break;
                            }
                            "failed" | "rejected" | "cancelled" => {
                                let reason = val
                                    .get("error_reason")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or(status);
                                eprintln!("Transfer ended with status '{status}': {reason}");
                                exit_code = 1;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
            if let Ok(mut guard) = state.signaling_tx.lock() {
                *guard = None;
            }
            state.db.checkpoint_wal();
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
        }

        Commands::Transfers { limit } => {
            let list = state.db.list_transfers().unwrap_or_default();
            if list.is_empty() {
                println!("No transfer history yet.");
            } else {
                for t in list.into_iter().take(limit) {
                    println!(
                        "- [{}] {} {} ({} files, {}/{} B) peer={} ({}) target={}",
                        t.status,
                        t.direction,
                        t.id,
                        t.total_files,
                        t.transferred_bytes,
                        t.total_bytes,
                        t.peer_alias,
                        t.peer_device_id,
                        t.target_path.as_deref().unwrap_or("-")
                    );
                }
            }
        }

        Commands::Status => {
            let settings = state.settings.lock().unwrap().clone();
            let ai_cfg = load_ai_mcp_config(&state.db);
            let wa_cfg = load_wa_config(&state.db);
            let monitors = raydrop_lib::uptime_monitor::load_monitors(&state.db).unwrap_or_default();
            let providers = state.llm_bridge.load_providers_snapshot(&state.db);

            println!("=== Raydrop Headless Server v{} ===", env!("CARGO_PKG_VERSION"));
            println!("Device ID     : {}", state.identity.device_id);
            println!("Alias         : {}", settings.alias_name);
            println!(
                "Account       : {}",
                settings
                    .user_email
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("not logged in")
            );
            println!("Local IP      : {}", state.local_ip);
            println!("Discoverable  : {}", settings.discoverable);
            println!("Data Dir      : {}", data_dir.display());
            println!("Resource Dir  : {}", resource_dir.display());
            println!();
            println!(
                "MCP Server    : {} (port={}, auth_token={})",
                if ai_cfg.mcp_enabled { "ENABLED" } else { "disabled" },
                ai_cfg.mcp_port,
                if ai_cfg.mcp_auth_token.is_empty() { "none" } else { "set" }
            );
            println!("LLM Providers : {} configured", providers.len());
            for p in &providers {
                println!(
                    "  - {} [{}] port={} enabled={}",
                    p.name, p.cli_command, p.port, p.enabled
                );
            }
            println!(
                "Telegram Bot  : {} (token={})",
                if ai_cfg.telegram_enabled { "ENABLED" } else { "disabled" },
                if ai_cfg.telegram_bot_token.is_empty() { "not set" } else { "configured" }
            );
            println!(
                "WhatsApp Bot  : {} (dm_mode={}, owners={:?})",
                if wa_cfg.enabled { "ENABLED" } else { "disabled" },
                wa_cfg.dm_mode,
                wa_cfg.owner_numbers
            );
            println!("Uptime Checks : {} monitors", monitors.len());
        }

        Commands::Login => {
            let settings = state.settings.lock().unwrap().clone();
            let email = prompt_line("Raydrop Email: ");
            let password = prompt_password("Password: ");
            let device_input = prompt_line(&format!("Device Name [{}]: ", settings.alias_name));
            if email.is_empty() || password.is_empty() {
                eprintln!("Email and password are required.");
                std::process::exit(1);
            }
            let base_url = get_api_base_url(&settings.signaling_url);
            let final_device_name = if device_input.trim().is_empty() {
                settings.alias_name.clone()
            } else {
                device_input.trim().to_string()
            };

            let payload = serde_json::json!({
                "email": email,
                "password": password,
                "device_id": state.identity.device_id,
                "device_name": final_device_name,
                "os_type": std::env::consts::OS,
                "ed25519_pubkey": state.identity.public_hex(),
            });

            let client = reqwest::Client::new();
            let resp = match client
                .post(format!("{base_url}/api/auth/login"))
                .json(&payload)
                .timeout(std::time::Duration::from_secs(20))
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("Login request failed: {e}");
                    std::process::exit(1);
                }
            };

            let status = resp.status();
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            if !status.is_success() {
                let msg = body["error"].as_str().unwrap_or("Login failed");
                eprintln!("Login failed ({status}): {msg}");
                std::process::exit(1);
            }

            let user_id = body["user"]["id"].as_str().unwrap_or("").to_string();
            let user_email = body["user"]["email"].as_str().unwrap_or(&email).to_string();
            let user_name = body["user"]["name"].as_str().unwrap_or("").to_string();
            let token = body["token"].as_str().unwrap_or("").to_string();

            if user_id.is_empty() || token.is_empty() {
                eprintln!("Invalid login response from server.");
                std::process::exit(1);
            }

            if let Err(e) = state.db.switch_user_db(Some(&user_id)) {
                eprintln!("Failed to switch user database: {e}");
                std::process::exit(1);
            }
            let _ = state.db.set_setting("user_id", &user_id);
            let _ = state.db.set_setting("user_email", &user_email);
            let _ = state.db.set_setting("user_name", &user_name);
            let _ = state.db.set_setting("auth_token", &token);
            let _ = state.db.set_setting("alias_name", &final_device_name);

            let now = raydrop_lib::db::storage::now_unix_secs();
            let mut synced_count = 0usize;
            if let Some(devices) = body["my_devices"].as_array() {
                for d in devices {
                    let did = d["device_id"].as_str().unwrap_or("");
                    if did.is_empty() || did == state.identity.device_id {
                        continue;
                    }
                    let c = raydrop_lib::db::storage::Contact {
                        device_id: did.to_string(),
                        alias_name: d["device_name"].as_str().unwrap_or(did).to_string(),
                        custom_name: None,
                        user_email: Some(user_email.clone()),
                        user_name: Some(user_name.clone()),
                        os_type: d["os_type"].as_str().map(|s| s.to_string()),
                        is_own_device: true,
                        ed25519_pubkey: d["ed25519_pubkey"].as_str().map(|s| s.to_string()),
                        network_type: "wan".to_string(),
                        last_known_ip: None,
                        last_known_port: None,
                        trust_level: "trusted_auto_accept".to_string(),
                        is_online: false,
                        last_seen_at: now,
                        created_at: now,
                        avatar_hash: None,
                        rank_exp: 0,
                        mac_address: None,
                        mesh_status: "none".to_string(),
                        app_version: None,
                    };
                    if state.db.upsert_contact(&c).is_ok() {
                        synced_count += 1;
                    }
                }
            }

            println!("Logged in as {user_name} ({user_email})!");
            println!("Device ID      : {}", state.identity.device_id);
            println!("Device Name    : {final_device_name}");
            println!("Synced Devices : {synced_count}");
            println!("Note: Restart `raydrop serve` (or `systemctl restart raydrop`) if daemon is already running.");
        }

        Commands::Logout => {
            let _ = state.db.switch_user_db(None);
            let _ = state.db.set_setting("user_id", "");
            let _ = state.db.set_setting("user_email", "");
            let _ = state.db.set_setting("user_name", "");
            let _ = state.db.set_setting("auth_token", "");
            println!("Logged out from Raydrop account on this server.");
        }

        Commands::Wa { action } => match action {
            WaCommands::Login => {
                println!("Starting WhatsApp Bridge...");
                let mut rx = app.subscribe();
                if let Err(e) = connect_wa_bot(&app, &state).await {
                    eprintln!("Failed to start WhatsApp Bridge: {e}");
                    std::process::exit(1);
                }
                println!("Waiting for QR code or existing session (Ctrl+C to exit)...");
                let mut last_qr = String::new();
                loop {
                    tokio::select! {
                        _ = wait_for_shutdown_signal() => {
                            println!("\nStopping...");
                            break;
                        }
                        ev = rx.recv() => {
                            if let Ok((name, val)) = ev {
                                if name == "wa_bot_status" {
                                    let st = val.get("status").and_then(|s| s.as_str()).unwrap_or("");
                                    match st {
                                        "qr_ready" => {
                                            if let Some(qr) = val.get("qr_data").and_then(|s| s.as_str()) {
                                                if !qr.is_empty() && qr != last_qr {
                                                    last_qr = qr.to_string();
                                                    println!("\nScan QR Code berikut di WhatsApp -> Perangkat Tertaut:");
                                                    render_qr_terminal(qr);
                                                }
                                            }
                                        }
                                        "connected" => {
                                            let phone = val.get("phone_number").and_then(|s| s.as_str()).unwrap_or("-");
                                            let push = val.get("push_name").and_then(|s| s.as_str()).unwrap_or("-");
                                            println!("WhatsApp CONNECTED! ({push} / {phone})");
                                            let mut cfg = load_wa_config(&state.db);
                                            if !cfg.enabled {
                                                cfg.enabled = true;
                                                let _ = save_wa_config_db(&state.db, &cfg);
                                            }
                                            break;
                                        }
                                        "error" => {
                                            let err = val.get("last_error").and_then(|s| s.as_str()).unwrap_or("unknown");
                                            eprintln!("WhatsApp error: {err}");
                                        }
                                        _ => {
                                            println!("WhatsApp status: {st}");
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                state.whatsapp_bot.shutdown();
            }
            WaCommands::Status => {
                let cfg = load_wa_config(&state.db);
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            }
            WaCommands::Config {
                enable,
                owners,
                dm_mode,
                prompt,
                typing_delay,
            } => {
                let mut cfg = load_wa_config(&state.db);
                if let Some(e) = enable {
                    cfg.enabled = e;
                }
                if let Some(o) = owners {
                    cfg.owner_numbers = o
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                if let Some(m) = dm_mode {
                    cfg.dm_mode = m;
                }
                if let Some(p) = prompt {
                    cfg.bot_role_prompt = p;
                }
                if let Some(d) = typing_delay {
                    cfg.reply_delay_ms = d;
                }
                if let Err(e) = save_wa_config_db(&state.db, &cfg) {
                    eprintln!("Failed to save WA config: {e}");
                    std::process::exit(1);
                }
                println!("WhatsApp config saved:\n{}", serde_json::to_string_pretty(&cfg).unwrap());
            }
            WaCommands::Logout => {
                if let Err(e) = connect_wa_bot(&app, &state).await {
                    eprintln!("Could not start WA bridge for logout: {e}");
                    std::process::exit(1);
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                raydrop_lib::whatsapp_bot::send_worker_cmd(
                    &state,
                    serde_json::json!({ "action": "logout" }),
                );
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                state.whatsapp_bot.shutdown();
                println!("WhatsApp logged out.");
            }
        },

        Commands::Tg { action } => match action {
            TgCommands::Setup {
                token,
                enable,
                chat_ids,
            } => {
                let mut cfg = load_ai_mcp_config(&state.db);
                if let Some(t) = token {
                    match raydrop_lib::telegram_bot::verify_telegram_token(&t).await {
                        Ok(username) => println!("Verified Telegram Bot: {username}"),
                        Err(e) => {
                            eprintln!("Token verification failed: {e}");
                            std::process::exit(1);
                        }
                    }
                    cfg.telegram_bot_token = t;
                }
                if let Some(e) = enable {
                    cfg.telegram_enabled = e;
                }
                if let Some(ids) = chat_ids {
                    cfg.telegram_allowed_users = ids
                        .split(',')
                        .filter_map(|s| s.trim().parse::<i64>().ok())
                        .map(|user_id| raydrop_lib::ai_agent::TelegramAllowedUser {
                            user_id,
                            label: "CLI Owner".to_string(),
                        })
                        .collect();
                }
                if let Err(e) = save_ai_mcp_config(&state.db, &cfg) {
                    eprintln!("Failed to save Telegram config: {e}");
                    std::process::exit(1);
                }
                println!("Telegram config updated (enabled={}).", cfg.telegram_enabled);
            }
            TgCommands::Status => {
                let cfg = load_ai_mcp_config(&state.db);
                println!("Telegram Enabled : {}", cfg.telegram_enabled);
                println!(
                    "Bot Token        : {}",
                    if cfg.telegram_bot_token.is_empty() { "not set" } else { "configured" }
                );
                println!("Allowed Chat IDs : {:?}", cfg.telegram_allowed_users);
            }
        },

        Commands::Llm { action } => match action {
            LlmCommands::Status => {
                let cfg = load_ai_mcp_config(&state.db);
                let providers = state.llm_bridge.load_providers_snapshot(&state.db);
                println!(
                    "MCP Server: enabled={}, port={}, auth_token={}",
                    cfg.mcp_enabled,
                    cfg.mcp_port,
                    if cfg.mcp_auth_token.is_empty() { "none" } else { "set" }
                );
                println!("Providers ({}):", providers.len());
                for p in providers {
                    println!(
                        "  - {} ({}) [{}] port={} enabled={} cli_installed={}",
                        p.name, p.id, p.cli_command, p.port, p.enabled, p.cli_installed
                    );
                }
            }
            LlmCommands::Provider { id, enable, port } => {
                match state.llm_bridge.update_provider_in_db(&state.db, &id, enable, port) {
                    Ok(p) => {
                        println!(
                            "Updated provider '{}' ({}): enabled={}, port={}",
                            p.name, p.id, p.enabled, p.port
                        );
                    }
                    Err(e) => {
                        eprintln!("Failed to update provider: {e}");
                        std::process::exit(1);
                    }
                }
            }
            LlmCommands::Mcp {
                enable,
                port,
                token,
            } => {
                let mut cfg = load_ai_mcp_config(&state.db);
                if let Some(e) = enable {
                    cfg.mcp_enabled = e;
                }
                if let Some(p) = port {
                    cfg.mcp_port = p;
                }
                if let Some(t) = token {
                    cfg.mcp_auth_token = t;
                }
                if let Err(e) = save_ai_mcp_config(&state.db, &cfg) {
                    eprintln!("Failed to save MCP config: {e}");
                    std::process::exit(1);
                }
                println!(
                    "MCP config saved: enabled={}, port={}, auth={}",
                    cfg.mcp_enabled,
                    cfg.mcp_port,
                    if cfg.mcp_auth_token.is_empty() { "none" } else { "set" }
                );
            }
        },

        Commands::Monitor { action } => match action {
            MonitorCommands::List => {
                let monitors = raydrop_lib::uptime_monitor::load_monitors(&state.db).unwrap_or_default();
                if monitors.is_empty() {
                    println!("No uptime monitors configured.");
                } else {
                    for m in monitors {
                        println!(
                            "- {} [{}] {} ({}m) status={} latency={}ms enabled={}",
                            m.name,
                            m.monitor_type,
                            m.target,
                            m.interval_minutes,
                            m.current_status,
                            m.last_latency_ms,
                            m.enabled
                        );
                    }
                }
            }
            MonitorCommands::Add {
                name,
                url,
                interval_minutes,
            } => {
                match raydrop_lib::uptime_monitor::add_http_monitor(
                    &state.db,
                    &name,
                    &url,
                    interval_minutes,
                ) {
                    Ok(id) => println!("Added uptime monitor '{name}' ({url}) [id={id}]"),
                    Err(e) => {
                        error!("Failed to add uptime monitor: {e}");
                        std::process::exit(1);
                    }
                }
            }
        },

        Commands::Db { action } => match action {
            DbCommands::List => {
                let conns = raydrop_lib::db_manager::list_connections(&state.db).unwrap_or_default();
                if conns.is_empty() {
                    println!("No database connections configured. Run `raydrop db add` or share from Raydrop Desktop.");
                } else {
                    for c in conns {
                        println!(
                            "- {} [id={}] type={} {}:{}/{} (backup_dir={})",
                            c.name, c.id, c.db_type, c.host, c.port, c.database_name, c.backup_dir
                        );
                    }
                }
            }
            DbCommands::Add {
                name,
                db_type,
                host,
                port,
                user,
                password,
                database,
                backup_dir,
            } => {
                let input = raydrop_lib::db_manager::SaveDbConnInput {
                    id: None,
                    group_id: None,
                    name,
                    db_type,
                    host: Some(host),
                    port,
                    username: Some(user),
                    password: Some(password),
                    database_name: Some(database),
                    ssh_server_id: None,
                    admin_tool: None,
                    backup_dir,
                };
                match raydrop_lib::db_manager::save_connection_db(&state.db, input) {
                    Ok(c) => {
                        println!("Database connection saved:");
                        println!("  ID       : {}", c.id);
                        println!("  Name     : {}", c.name);
                        println!("  Target   : {}://{}:{}/{}", c.db_type, c.host, c.port, c.database_name);
                        println!("  Backup   : {}", c.backup_dir);
                    }
                    Err(e) => {
                        eprintln!("Failed to save DB connection: {e}");
                        std::process::exit(1);
                    }
                }
            }
            DbCommands::ScheduleAdd {
                connection_id,
                interval_minutes,
                cron,
                keep_last,
                enabled,
            } => {
                match raydrop_lib::db_manager::save_schedule_db(
                    &state.db,
                    None,
                    connection_id,
                    interval_minutes,
                    cron,
                    keep_last,
                    enabled,
                ) {
                    Ok(s) => {
                        println!("Backup schedule saved:");
                        println!("  ID         : {}", s.id);
                        println!("  Connection : {}", s.connection_id);
                        println!("  Interval   : {} minutes (cron='{}')", s.interval_minutes, s.cron_expr);
                        println!("  Keep Last  : {}", s.keep_last);
                        println!("  Enabled    : {}", s.enabled);
                    }
                    Err(e) => {
                        eprintln!("Failed to save backup schedule: {e}");
                        std::process::exit(1);
                    }
                }
            }
            DbCommands::Health { connection_id } => {
                match raydrop_lib::db_manager::check_connection_health_internal(
                    &state.db,
                    &state.db_manager,
                    &connection_id,
                )
                .await
                {
                    Ok(h) => println!("{}", serde_json::to_string_pretty(&h).unwrap()),
                    Err(e) => {
                        eprintln!("Health check failed: {e}");
                        std::process::exit(1);
                    }
                }
            }
            DbCommands::Backup { connection_id } => {
                let tools = raydrop_lib::db_manager::detect_tools_status(&state.db_manager);
                match raydrop_lib::db_manager::run_backup_for_connection(
                    &state.db,
                    &tools,
                    &connection_id,
                )
                .await
                {
                    Ok(rec) => {
                        println!("Backup completed:");
                        println!("  Status    : {}", rec.status);
                        println!("  File      : {}", rec.file_path);
                        println!("  Size      : {} bytes", rec.size_bytes);
                        if !rec.error_msg.is_empty() {
                            println!("  Note      : {}", rec.error_msg);
                        }
                    }
                    Err(e) => {
                        eprintln!("Backup failed: {e}");
                        std::process::exit(1);
                    }
                }
            }
            DbCommands::Restore {
                connection_id,
                file_path,
            } => {
                match raydrop_lib::db_manager::restore_backup_for_connection(
                    &state.db,
                    &state.db_manager,
                    &connection_id,
                    &file_path,
                )
                .await
                {
                    Ok(msg) => println!("{msg}"),
                    Err(e) => {
                        eprintln!("Restore failed: {e}");
                        std::process::exit(1);
                    }
                }
            }
            DbCommands::History => {
                let hist = raydrop_lib::db_manager::list_history(&state.db).unwrap_or_default();
                if hist.is_empty() {
                    println!("No database backup history yet.");
                } else {
                    for h in hist {
                        println!(
                            "- [{}] conn={} status={} size={}B file={}",
                            h.created_at, h.connection_id, h.status, h.size_bytes, h.file_path
                        );
                    }
                }
            }
            DbCommands::Schedules => {
                let scheds = raydrop_lib::db_manager::list_schedules(&state.db).unwrap_or_default();
                if scheds.is_empty() {
                    println!("No backup schedules configured.");
                } else {
                    for s in scheds {
                        println!(
                            "- [id={}] conn={} interval={}m cron='{}' keep_last={} enabled={} last_status={}",
                            s.id,
                            s.connection_id,
                            s.interval_minutes,
                            s.cron_expr,
                            s.keep_last,
                            s.enabled,
                            s.last_status
                        );
                    }
                }
            }
            DbCommands::Tools => {
                let tools = raydrop_lib::db_manager::detect_tools_status(&state.db_manager);
                println!("{}", serde_json::to_string_pretty(&tools).unwrap());
            }
        },

        Commands::Peer { action } => match action {
            PeerCommands::Info => {
                let settings = state.settings.lock().unwrap().clone();
                println!("Device ID      : {}", state.identity.device_id);
                println!("Alias          : {}", settings.alias_name);
                println!("Ed25519 Pubkey : {}", state.identity.public_hex());
                println!("Local IP       : {}", state.local_ip);
                println!("Discoverable   : {}", settings.discoverable);
            }
            PeerCommands::List => {
                let contacts = state.db.list_contacts().unwrap_or_default();
                if contacts.is_empty() {
                    println!("No known peers yet.");
                } else {
                    for c in contacts {
                        let name = c
                            .custom_name
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&c.alias_name);
                        println!(
                            "- {} [id={}] own={} online={} trust={} ip={}",
                            name,
                            c.device_id,
                            c.is_own_device,
                            c.is_online,
                            c.trust_level,
                            c.last_known_ip.as_deref().unwrap_or("-")
                        );
                    }
                }
            }
            PeerCommands::Alias { name } => {
                if let Err(e) = state.db.set_setting("alias_name", &name) {
                    eprintln!("Failed to update alias: {e}");
                    std::process::exit(1);
                }
                println!("Device alias updated to '{name}'.");
            }
            PeerCommands::Discoverable { enabled } => {
                if let Err(e) = state
                    .db
                    .set_setting("discoverable", if enabled { "true" } else { "false" })
                {
                    eprintln!("Failed to update discoverable: {e}");
                    std::process::exit(1);
                }
                println!("Discoverable set to {enabled}.");
            }
        },

        Commands::Update => {
            #[cfg(unix)]
            {
                println!("Updating Raydrop CLI from GitHub Releases...");
                let status = std::process::Command::new("bash")
                    .args([
                        "-c",
                        "curl -fsSL https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/install.sh | bash",
                    ])
                    .status();
                match status {
                    Ok(s) if s.success() => println!("Update complete."),
                    Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                    Err(e) => {
                        eprintln!("Failed to run updater: {e}");
                        std::process::exit(1);
                    }
                }
            }
            #[cfg(not(unix))]
            {
                println!("Run on Linux/macOS:\n  curl -fsSL https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/install.sh | bash");
            }
        }
    }
}
