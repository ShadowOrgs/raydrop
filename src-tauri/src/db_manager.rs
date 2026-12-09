use crate::db::storage::{now_unix_secs, Database};
use crate::state::AppState;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use crate::runtime::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbGroup {
    pub id: String,
    pub name: String,
    pub color: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbConnection {
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    pub name: String,
    pub db_type: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub database_name: String,
    pub ssh_server_id: String,
    pub admin_tool: String,
    pub backup_dir: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbBackupSchedule {
    pub id: String,
    pub connection_id: String,
    pub interval_minutes: i64,
    #[serde(default)]
    pub cron_expr: String,
    pub keep_last: i64,
    pub enabled: bool,
    pub last_run_at: i64,
    pub last_status: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbBackupRecord {
    pub id: String,
    pub connection_id: String,
    pub file_path: String,
    pub size_bytes: u64,
    pub status: String,
    pub error_msg: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbToolsStatus {
    pub tools_dir: String,
    pub mysql_client: Option<String>,
    pub mysqldump_client: Option<String>,
    pub psql_client: Option<String>,
    pub pg_dump_client: Option<String>,
    pub sqlite_client: Option<String>,
    pub php_bin: Option<String>,
    pub adminer_installed: bool,
    pub phpmyadmin_installed: bool,
    pub pgweb_bin: Option<String>,
    pub mysql_server_installed: bool,
    pub postgres_server_installed: bool,
    pub mysql_server_running: bool,
    pub postgres_server_running: bool,
    pub mysql_server_port: u16,
    pub postgres_server_port: u16,
    pub running_admins: Vec<RunningDbAdmin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningDbAdmin {
    pub connection_id: String,
    pub tool: String,
    pub port: u16,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbOverview {
    pub groups: Vec<DbGroup>,
    pub connections: Vec<DbConnection>,
    pub schedules: Vec<DbBackupSchedule>,
    pub history: Vec<DbBackupRecord>,
    pub tools: DbToolsStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbHealthStatus {
    pub connection_id: String,
    pub ok: bool,
    pub latency_ms: u64,
    pub version: String,
    pub uptime_secs: u64,
    pub active_connections: u64,
    pub table_count: u64,
    pub size_mb: f64,
    pub message: String,
    pub checked_at: u64,
}

pub struct AdminProc {
    pub info: RunningDbAdmin,
    pub child: Child,
    pub tunnel_handle: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbPhpSettings {
    pub upload_max_filesize: String,
    pub post_max_size: String,
    pub memory_limit: String,
    pub max_execution_time: u32,
    pub max_input_time: u32,
    pub display_errors: bool,
}

impl Default for DbPhpSettings {
    fn default() -> Self {
        Self {
            upload_max_filesize: "2048M".to_string(),
            post_max_size: "2048M".to_string(),
            memory_limit: "2048M".to_string(),
            max_execution_time: 600,
            max_input_time: 600,
            display_errors: false,
        }
    }
}

fn load_php_settings(db: &Database) -> DbPhpSettings {
    db.get_setting("dbm_php_settings")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<DbPhpSettings>(&s).ok())
        .unwrap_or_default()
}

fn write_managed_php_ini(settings: &DbPhpSettings) {
    let dir = devops_tools_dir().join("php");
    if !dir.is_dir() {
        return;
    }
    let ini = format!(
        "extension_dir = \"ext\"\nextension=mysqli\nextension=pdo_mysql\nextension=pdo_pgsql\nextension=pgsql\nextension=pdo_sqlite\nextension=sqlite3\nextension=mbstring\nextension=openssl\nupload_max_filesize = {}\npost_max_size = {}\nmemory_limit = {}\nmax_execution_time = {}\nmax_input_time = {}\ndisplay_errors = {}\n",
        settings.upload_max_filesize,
        settings.post_max_size,
        settings.memory_limit,
        settings.max_execution_time,
        settings.max_input_time,
        if settings.display_errors { "On" } else { "Off" }
    );
    let _ = std::fs::write(dir.join("php.ini"), ini.as_bytes());
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_get_php_settings(state: State<'_, Arc<AppState>>) -> DbPhpSettings {
    load_php_settings(&state.db)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_save_php_settings(
    state: State<'_, Arc<AppState>>,
    settings: DbPhpSettings,
) -> Result<DbPhpSettings, String> {
    let clean = DbPhpSettings {
        upload_max_filesize: if settings.upload_max_filesize.trim().is_empty() {
            "2048M".to_string()
        } else {
            settings.upload_max_filesize.trim().to_string()
        },
        post_max_size: if settings.post_max_size.trim().is_empty() {
            "2048M".to_string()
        } else {
            settings.post_max_size.trim().to_string()
        },
        memory_limit: if settings.memory_limit.trim().is_empty() {
            "2048M".to_string()
        } else {
            settings.memory_limit.trim().to_string()
        },
        max_execution_time: settings.max_execution_time.clamp(30, 3600),
        max_input_time: settings.max_input_time.clamp(30, 3600),
        display_errors: settings.display_errors,
    };
    let json = serde_json::to_string(&clean).map_err(|e| e.to_string())?;
    state.db.set_setting("dbm_php_settings", &json)?;
    write_managed_php_ini(&clean);
    Ok(clean)
}

pub struct LocalDbServerProc {
    pub port: u16,
    pub child: Option<Child>,
}

#[derive(Default)]
pub struct DbManagerState {
    pub admins: Mutex<HashMap<String, AdminProc>>,
    pub local_servers: Mutex<HashMap<String, LocalDbServerProc>>,
}

pub fn devops_tools_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|b| b.data_local_dir().join("Raydrop").join("devops-tools"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-tools"))
}

pub fn default_backup_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|b| b.data_local_dir().join("Raydrop").join("db-backups"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-backups"))
}

pub fn default_backup_dir_for_db(db: &Database) -> PathBuf {
    if let Ok(Some(dl_raw)) = db.get_setting("download_dir") {
        let dl = dl_raw.trim();
        if !dl.is_empty() {
            return PathBuf::from(dl).join("db-backups");
        }
    }
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|p| p.join("RAYDROP").join("db-backups")))
        .unwrap_or_else(default_backup_dir)
}

fn sanitize_fs_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn local_date_ymd(db: &Database) -> String {
    if let Ok(conn) = db.conn.lock() {
        if let Ok(date_str) =
            conn.query_row("SELECT strftime('%Y-%m-%d', 'now', 'localtime')", [], |r| {
                r.get::<_, String>(0)
            })
        {
            return date_str;
        }
    }
    "unknown-date".to_string()
}

fn find_binary_in_dirs(names: &[&str], extra_dirs: &[PathBuf]) -> Option<String> {
    for dir in extra_dirs {
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand.to_string_lossy().to_string());
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        for name in names {
            if let Ok(out) = Command::new("where")
                .arg(name)
                .creation_flags(0x0800_0000)
                .output()
            {
                if out.status.success() {
                    if let Some(first) = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                    {
                        return Some(first.to_string());
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        for name in names {
            if let Ok(out) = Command::new("which").arg(name).output() {
                if out.status.success() {
                    let first = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !first.is_empty() {
                        return Some(first);
                    }
                }
            }
        }
    }
    None
}

fn collect_client_search_dirs() -> Vec<PathBuf> {
    let root = devops_tools_dir();
    let mut dirs = vec![
        root.join("clients"),
        root.join("php"),
        root.join("pgweb"),
        root.join("mysql").join("bin"),
        root.join("postgres").join("bin"),
        root.join("sqlite"),
    ];
    #[cfg(target_os = "windows")]
    {
        for base in [
            "C:\\wamp64\\bin\\mysql",
            "C:\\wamp64\\bin\\mariadb",
            "C:\\wamp64\\bin\\php",
            "C:\\xampp\\mysql\\bin",
            "C:\\xampp\\php",
            "C:\\laragon\\bin\\mysql",
            "C:\\laragon\\bin\\php",
            "C:\\Program Files\\MySQL",
            "C:\\Program Files\\PostgreSQL",
        ] {
            let p = Path::new(base);
            if p.is_dir() {
                dirs.push(p.to_path_buf());
                if let Ok(entries) = std::fs::read_dir(p) {
                    for e in entries.flatten() {
                        let sub = e.path();
                        if sub.is_dir() {
                            dirs.push(sub.join("bin"));
                            dirs.push(sub);
                        }
                    }
                }
            }
        }
    }
    dirs
}

pub fn detect_tools_status(state: &DbManagerState) -> DbToolsStatus {
    let root = devops_tools_dir();
    let dirs = collect_client_search_dirs();

    let mysql_names = if cfg!(target_os = "windows") { &["mysql.exe"][..] } else { &["mysql"][..] };
    let mysqldump_names = if cfg!(target_os = "windows") { &["mysqldump.exe"][..] } else { &["mysqldump"][..] };
    let psql_names = if cfg!(target_os = "windows") { &["psql.exe"][..] } else { &["psql"][..] };
    let pgdump_names = if cfg!(target_os = "windows") { &["pg_dump.exe"][..] } else { &["pg_dump"][..] };
    let sqlite_names = if cfg!(target_os = "windows") { &["sqlite3.exe"][..] } else { &["sqlite3"][..] };
    let php_names = if cfg!(target_os = "windows") { &["php.exe"][..] } else { &["php"][..] };
    let pgweb_names = if cfg!(target_os = "windows") { &["pgweb.exe"][..] } else { &["pgweb"][..] };

    let running_admins = state
        .admins
        .lock()
        .map(|g| g.values().map(|a| a.info.clone()).collect())
        .unwrap_or_default();

    let mysql_bin_dir = root.join("mysql").join("bin");
    let postgres_bin_dir = root.join("postgres").join("bin");
    let mysql_server_installed = mysql_bin_dir.join(if cfg!(target_os = "windows") { "mariadbd.exe" } else { "mariadbd" }).is_file()
        || mysql_bin_dir.join(if cfg!(target_os = "windows") { "mysqld.exe" } else { "mysqld" }).is_file();
    let postgres_server_installed = postgres_bin_dir.join(if cfg!(target_os = "windows") { "postgres.exe" } else { "postgres" }).is_file()
        && postgres_bin_dir.join(if cfg!(target_os = "windows") { "pg_ctl.exe" } else { "pg_ctl" }).is_file();

    let (mysql_port, postgres_port) = state
        .local_servers
        .lock()
        .map(|g| {
            (
                g.get("mysql").map(|s| s.port).unwrap_or(3306),
                g.get("postgres").map(|s| s.port).unwrap_or(5432),
            )
        })
        .unwrap_or((3306, 5432));

    let mysql_server_running = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], mysql_port)),
        std::time::Duration::from_millis(120),
    )
    .is_ok();
    let postgres_server_running = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], postgres_port)),
        std::time::Duration::from_millis(120),
    )
    .is_ok();

    DbToolsStatus {
        tools_dir: root.to_string_lossy().to_string(),
        mysql_client: find_binary_in_dirs(mysql_names, &dirs),
        mysqldump_client: find_binary_in_dirs(mysqldump_names, &dirs),
        psql_client: find_binary_in_dirs(psql_names, &dirs),
        pg_dump_client: find_binary_in_dirs(pgdump_names, &dirs),
        sqlite_client: find_binary_in_dirs(sqlite_names, &dirs),
        php_bin: find_binary_in_dirs(php_names, &dirs),
        adminer_installed: root.join("adminer").join("adminer.php").is_file(),
        phpmyadmin_installed: root.join("phpmyadmin").join("index.php").is_file(),
        pgweb_bin: find_binary_in_dirs(pgweb_names, &dirs),
        mysql_server_installed,
        postgres_server_installed,
        mysql_server_running,
        postgres_server_running,
        mysql_server_port: mysql_port,
        postgres_server_port: postgres_port,
        running_admins,
    }
}

fn find_free_admin_port() -> Result<u16, String> {
    // Uncommon high ports (48910..=48999) so it never conflicts with WAMP/XAMPP/Laragon/Docker
    for port in 48910..=48999u16 {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return Ok(port);
        }
    }
    let l = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

fn hidden_cmd(bin: &str) -> Command {
    let mut cmd = Command::new(bin);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn get_connection_by_id(db: &Database, id: &str) -> Result<DbConnection, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT id, COALESCE(group_id, ''), name, db_type, host, port, username, password, database_name, ssh_server_id, admin_tool, backup_dir, created_at
         FROM db_connections WHERE id = ?1",
        params![id],
        |r| {
            Ok(DbConnection {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                db_type: r.get(3)?,
                host: r.get(4)?,
                port: r.get::<_, i64>(5)? as u16,
                username: r.get(6)?,
                password: r.get(7)?,
                database_name: r.get(8)?,
                ssh_server_id: r.get(9)?,
                admin_tool: r.get(10)?,
                backup_dir: r.get(11)?,
                created_at: r.get(12)?,
            })
        },
    )
    .map_err(|e| format!("Database connection '{}' not found: {}", id, e))
}

fn list_groups(db: &Database) -> Result<Vec<DbGroup>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, name, color, created_at FROM db_groups ORDER BY name ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DbGroup {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_connections(db: &Database) -> Result<Vec<DbConnection>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, COALESCE(group_id, ''), name, db_type, host, port, username, password, database_name, ssh_server_id, admin_tool, backup_dir, created_at
             FROM db_connections ORDER BY name ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DbConnection {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                db_type: r.get(3)?,
                host: r.get(4)?,
                port: r.get::<_, i64>(5)? as u16,
                username: r.get(6)?,
                password: r.get(7)?,
                database_name: r.get(8)?,
                ssh_server_id: r.get(9)?,
                admin_tool: r.get(10)?,
                backup_dir: r.get(11)?,
                created_at: r.get(12)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_schedules(db: &Database) -> Result<Vec<DbBackupSchedule>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, connection_id, interval_minutes, COALESCE(cron_expr, ''), keep_last, enabled, last_run_at, last_status, created_at
             FROM db_backup_schedules ORDER BY created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DbBackupSchedule {
                id: r.get(0)?,
                connection_id: r.get(1)?,
                interval_minutes: r.get(2)?,
                cron_expr: r.get(3)?,
                keep_last: r.get(4)?,
                enabled: r.get::<_, i64>(5)? != 0,
                last_run_at: r.get(6)?,
                last_status: r.get(7)?,
                created_at: r.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_history(db: &Database) -> Result<Vec<DbBackupRecord>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, connection_id, file_path, size_bytes, status, error_msg, created_at
             FROM db_backup_history ORDER BY created_at DESC LIMIT 80",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DbBackupRecord {
                id: r.get(0)?,
                connection_id: r.get(1)?,
                file_path: r.get(2)?,
                size_bytes: r.get::<_, i64>(3)? as u64,
                status: r.get(4)?,
                error_msg: r.get(5)?,
                created_at: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_list_overview(state: State<'_, Arc<AppState>>) -> Result<DbOverview, String> {
    Ok(DbOverview {
        groups: list_groups(&state.db)?,
        connections: list_connections(&state.db)?,
        schedules: list_schedules(&state.db)?,
        history: list_history(&state.db)?,
        tools: detect_tools_status(&state.db_manager),
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_save_group(
    state: State<'_, Arc<AppState>>,
    id: Option<String>,
    name: String,
    color: Option<String>,
) -> Result<DbGroup, String> {
    if name.trim().is_empty() {
        return Err("Group name is required".to_string());
    }
    let gid = id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("dbg_{}", uuid::Uuid::new_v4().simple()));
    let col = color.unwrap_or_else(|| "#10b981".to_string());
    let now = now_unix_secs() as i64;
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO db_groups (id, name, color, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
        params![gid, name.trim(), col, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(DbGroup {
        id: gid,
        name: name.trim().to_string(),
        color: col,
        created_at: now,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_delete_group(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM db_connections WHERE group_id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if count > 0 {
        return Err(format!(
            "Group masih memiliki {} database. Hapus atau pindahkan database terlebih dahulu.",
            count
        ));
    }
    conn.execute("DELETE FROM db_groups WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct SaveDbConnInput {
    pub id: Option<String>,
    pub group_id: Option<String>,
    pub name: String,
    pub db_type: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub database_name: Option<String>,
    pub ssh_server_id: Option<String>,
    pub admin_tool: Option<String>,
    pub backup_dir: Option<String>,
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_save_connection(
    state: State<'_, Arc<AppState>>,
    input: SaveDbConnInput,
) -> Result<DbConnection, String> {
    save_connection_db(&state.db, input)
}

pub fn save_connection_db(db: &Database, input: SaveDbConnInput) -> Result<DbConnection, String> {
    if input.name.trim().is_empty() {
        return Err("Connection name is required".to_string());
    }
    let cid = input
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("dbc_{}", uuid::Uuid::new_v4().simple()));
    let now = now_unix_secs() as i64;
    let db_type = input.db_type.trim().to_lowercase();
    let default_port = match db_type.as_str() {
        "postgres" | "postgresql" => 5432,
        "sqlite" => 0,
        _ => 3306,
    };
    let group_id = input.group_id.unwrap_or_default();
    let host = input.host.unwrap_or_else(|| "127.0.0.1".to_string());
    let port = input.port.filter(|p| *p > 0).unwrap_or(default_port);
    let default_user = match db_type.as_str() {
        "postgres" | "postgresql" => "postgres",
        "sqlite" => "",
        _ => "root",
    };
    let username = input
        .username
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_user.to_string());
    let password = input.password.unwrap_or_default();
    let database_name = input.database_name.unwrap_or_default();
    let ssh_server_id = input.ssh_server_id.unwrap_or_default();
    let admin_tool = input.admin_tool.unwrap_or_else(|| "adminer".to_string());
    let backup_dir = input
        .backup_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_backup_dir_for_db(db).to_string_lossy().to_string());

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO db_connections (id, group_id, name, db_type, host, port, username, password, database_name, ssh_server_id, admin_tool, backup_dir, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
           group_id = excluded.group_id,
           name = excluded.name,
           db_type = excluded.db_type,
           host = excluded.host,
           port = excluded.port,
           username = excluded.username,
           password = excluded.password,
           database_name = excluded.database_name,
           ssh_server_id = excluded.ssh_server_id,
           admin_tool = excluded.admin_tool,
           backup_dir = excluded.backup_dir",
        params![
            cid,
            group_id.trim(),
            input.name.trim(),
            db_type,
            host.trim(),
            port as i64,
            username.trim(),
            password,
            database_name.trim(),
            ssh_server_id.trim(),
            admin_tool.trim(),
            backup_dir.trim(),
            now
        ],
    )
    .map_err(|e| e.to_string())?;

    drop(conn);
    get_connection_by_id(db, &cid)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_delete_connection(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM db_backup_schedules WHERE connection_id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM db_connections WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(30))
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("Raydrop-DevOps/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} downloading {}", resp.status(), url));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

fn extract_zip_bytes(bytes: &[u8], dest_dir: &Path, strip_top_dir: bool) -> Result<(), String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid zip: {}", e))?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw_name = file.name().replace('\\', "/");
        let rel = if strip_top_dir {
            raw_name
                .split_once('/')
                .map(|(_, rest)| rest)
                .unwrap_or(&raw_name)
                .to_string()
        } else {
            raw_name
        };
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        let out_path = dest_dir.join(rel);
        if file.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
        } else {
            if let Some(p) = out_path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn extract_zip_filtered_dirs(
    bytes: &[u8],
    dest_dir: &Path,
    allowed_prefixes: &[&str],
) -> Result<usize, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid zip: {}", e))?;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw_name = file.name().replace('\\', "/");
        let rel = raw_name
            .split_once('/')
            .map(|(_, rest)| rest)
            .unwrap_or(&raw_name);
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        if !allowed_prefixes.iter().any(|p| rel.starts_with(p)) {
            continue;
        }
        let out_path = dest_dir.join(rel);
        if file.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
        } else {
            if let Some(p) = out_path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut out).map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    Ok(count)
}

fn ensure_dir_in_user_path(dir: &Path) {
    let dir_str = dir.to_string_lossy().to_string();
    if dir_str.trim().is_empty() {
        return;
    }

    // 1. Update current process PATH immediately
    if let Ok(cur_path) = std::env::var("PATH") {
        let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
        let already = cur_path.split(sep).any(|p| {
            if cfg!(target_os = "windows") {
                p.trim().eq_ignore_ascii_case(&dir_str)
            } else {
                p.trim() == dir_str
            }
        });
        if !already {
            let next = if cur_path.is_empty() {
                dir_str.clone()
            } else {
                format!("{dir_str}{sep}{cur_path}")
            };
            std::env::set_var("PATH", next);
        }
    }

    // 2. Persist in Windows User PATH (HKCU\Environment) & broadcast WM_SETTINGCHANGE
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let escaped = dir_str.replace('\'', "''");
        let ps_script = format!(
            "$d = '{escaped}'; $u = [Environment]::GetEnvironmentVariable('Path', 'User'); \
             $parts = @(); if ($u) {{ $parts = $u -split ';' | Where-Object {{ $_ -and $_.Trim() -ne '' }} }}; \
             if (-not ($parts | Where-Object {{ $_.Trim().ToLowerInvariant() -eq $d.ToLowerInvariant() }})) {{ \
               $newPath = (@($d) + $parts) -join ';'; \
               [Environment]::SetEnvironmentVariable('Path', $newPath, 'User') \
             }}"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps_script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

const ADMINER_INDEX_PHP: &str = r#"<?php
$connId = preg_replace('/[^a-zA-Z0-9]/', '', getenv('RAYDROP_CONN_ID') ?: '');
if ($connId !== '') {
    ini_set('session.name', 'ADM_' . $connId);
}
function adminer_object() {
    if (class_exists('Adminer\\Adminer')) {
        eval('class RaydropAdminer extends \\Adminer\\Adminer { function login($login, $password) { return true; } }');
        return new RaydropAdminer();
    }
    if (class_exists('Adminer')) {
        eval('class RaydropAdminer extends \\Adminer { function login($login, $password) { return true; } }');
        return new RaydropAdminer();
    }
    return null;
}
include __DIR__ . '/adminer.php';
"#;

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_install_tool(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tool_id: String,
) -> Result<DbToolsStatus, String> {
    let root = devops_tools_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let _ = app.emit(
        "dbm_tool_progress",
        serde_json::json!({ "tool_id": tool_id, "status": "downloading" }),
    );

    match tool_id.as_str() {
        "adminer" => {
            let dir = root.join("adminer");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let bytes = match download_bytes("https://www.adminer.org/latest.php").await {
                Ok(b) => b,
                Err(_) => download_bytes("https://github.com/vrana/adminer/releases/latest/download/adminer.php").await?,
            };
            std::fs::write(dir.join("adminer.php"), &bytes).map_err(|e| e.to_string())?;
            let _ = std::fs::write(dir.join("index.php"), ADMINER_INDEX_PHP.as_bytes());
        }
        "phpmyadmin" => {
            let dir = root.join("phpmyadmin");
            let bytes = download_bytes("https://www.phpmyadmin.net/downloads/phpMyAdmin-latest-all-languages.zip").await?;
            extract_zip_bytes(&bytes, &dir, true)?;
            let cfg = "<?php\n$cfg['blowfish_secret'] = 'RaydropPhpMyAdminSecretKey32Chars!';\n$cfg['AllowArbitraryServer'] = true;\n$i = 1;\n$cfg['Servers'][$i]['auth_type'] = 'cookie';\n$cfg['Servers'][$i]['AllowNoPassword'] = true;\n";
            let _ = std::fs::write(dir.join("config.inc.php"), cfg.as_bytes());
        }
        "pgweb" => {
            let dir = root.join("pgweb");
            let url = if cfg!(target_os = "windows") {
                "https://github.com/sosedoff/pgweb/releases/latest/download/pgweb_windows_amd64.zip"
            } else if cfg!(target_os = "macos") {
                if cfg!(target_arch = "aarch64") {
                    "https://github.com/sosedoff/pgweb/releases/latest/download/pgweb_darwin_arm64.zip"
                } else {
                    "https://github.com/sosedoff/pgweb/releases/latest/download/pgweb_darwin_amd64.zip"
                }
            } else if cfg!(target_arch = "aarch64") {
                "https://github.com/sosedoff/pgweb/releases/latest/download/pgweb_linux_arm64.zip"
            } else {
                "https://github.com/sosedoff/pgweb/releases/latest/download/pgweb_linux_amd64.zip"
            };
            let bytes = download_bytes(url).await?;
            extract_zip_bytes(&bytes, &dir, false)?;

            // pgweb release zips contain `pgweb_windows_amd64` (no .exe) / `pgweb_linux_amd64` / `pgweb_darwin_arm64`.
            // Rename the extracted binary to `pgweb.exe` (Windows) or `pgweb` (Unix) so detection & execution succeed.
            let target_bin = dir.join(if cfg!(target_os = "windows") { "pgweb.exe" } else { "pgweb" });
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let path = e.path();
                    if path.is_file() && path != target_bin {
                        if let Some(n) = e.file_name().to_str() {
                            if n.starts_with("pgweb") {
                                if target_bin.exists() {
                                    let _ = std::fs::remove_file(&target_bin);
                                }
                                std::fs::rename(&path, &target_bin).map_err(|err| err.to_string())?;
                                break;
                            }
                        }
                    }
                }
            }
            if !target_bin.is_file() {
                return Err("pgweb binary was not found after extracting archive.".to_string());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target_bin, std::fs::Permissions::from_mode(0o755));
            }
        }
        "mysql_client" => {
            let base_dir = root.join("mysql");
            let bin_dir = base_dir.join("bin");
            #[cfg(target_os = "windows")]
            {
                let url = "https://archive.mariadb.org/mariadb-11.4.4/winx64-packages/mariadb-11.4.4-winx64.zip";
                let bytes = download_bytes(url).await?;
                let base_c = base_dir.clone();
                let bin_c = bin_dir.clone();
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let extracted = extract_zip_filtered_dirs(&bytes, &base_c, &["bin/", "share/"])?;
                    if extracted == 0 || !bin_c.join("mysqldump.exe").is_file() {
                        return Err("MySQL/MariaDB server & client binaries not found in downloaded archive.".to_string());
                    }
                    ensure_dir_in_user_path(&bin_c);
                    Ok(())
                })
                .await
                .map_err(|e| format!("Extract task error: {e}"))??;
            }
            #[cfg(target_os = "macos")]
            {
                let out = Command::new("brew")
                    .args(["install", "mysql-client"])
                    .output()
                    .map_err(|e| format!("Failed to run brew: {e}"))?;
                if !out.status.success() {
                    return Err(format!("brew install mysql-client failed: {}", String::from_utf8_lossy(&out.stderr)));
                }
                let _ = Command::new("brew").args(["link", "--force", "mysql-client"]).output();
                for p in ["/opt/homebrew/opt/mysql-client/bin", "/usr/local/opt/mysql-client/bin"] {
                    if Path::new(p).is_dir() {
                        ensure_dir_in_user_path(Path::new(p));
                    }
                }
            }
            #[cfg(target_os = "linux")]
            {
                let out = Command::new("pkexec")
                    .args(["apt-get", "install", "-y", "default-mysql-client"])
                    .output()
                    .or_else(|_| Command::new("sudo").args(["-n", "apt-get", "install", "-y", "default-mysql-client"]).output())
                    .map_err(|_| "Install MySQL client via terminal: sudo apt install default-mysql-client".to_string())?;
                if !out.status.success() {
                    return Err("Install MySQL client via terminal: sudo apt install default-mysql-client".to_string());
                }
            }
        }
        "postgres_client" => {
            let base_dir = root.join("postgres");
            let bin_dir = base_dir.join("bin");
            #[cfg(target_os = "windows")]
            {
                let bytes = match download_bytes("https://get.enterprisedb.com/postgresql/postgresql-17.2-1-windows-x64-binaries.zip").await {
                    Ok(b) => b,
                    Err(_) => download_bytes("https://get.enterprisedb.com/postgresql/postgresql-16.6-1-windows-x64-binaries.zip").await?,
                };
                let base_c = base_dir.clone();
                let bin_c = bin_dir.clone();
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let extracted = extract_zip_filtered_dirs(&bytes, &base_c, &["bin/", "lib/", "share/"])?;
                    if extracted == 0 || !bin_c.join("pg_dump.exe").is_file() {
                        return Err("PostgreSQL server & client binaries not found in downloaded archive.".to_string());
                    }
                    ensure_dir_in_user_path(&bin_c);
                    Ok(())
                })
                .await
                .map_err(|e| format!("Extract task error: {e}"))??;
            }
            #[cfg(target_os = "macos")]
            {
                let out = Command::new("brew")
                    .args(["install", "libpq"])
                    .output()
                    .map_err(|e| format!("Failed to run brew: {e}"))?;
                if !out.status.success() {
                    return Err(format!("brew install libpq failed: {}", String::from_utf8_lossy(&out.stderr)));
                }
                let _ = Command::new("brew").args(["link", "--force", "libpq"]).output();
                for p in ["/opt/homebrew/opt/libpq/bin", "/usr/local/opt/libpq/bin"] {
                    if Path::new(p).is_dir() {
                        ensure_dir_in_user_path(Path::new(p));
                    }
                }
            }
            #[cfg(target_os = "linux")]
            {
                let out = Command::new("pkexec")
                    .args(["apt-get", "install", "-y", "postgresql-client"])
                    .output()
                    .or_else(|_| Command::new("sudo").args(["-n", "apt-get", "install", "-y", "postgresql-client"]).output())
                    .map_err(|_| "Install Postgres client via terminal: sudo apt install postgresql-client".to_string())?;
                if !out.status.success() {
                    return Err("Install Postgres client via terminal: sudo apt install postgresql-client".to_string());
                }
            }
        }
        "sqlite_client" => {
            let dir = root.join("clients");
            let url = if cfg!(target_os = "windows") {
                "https://www.sqlite.org/2024/sqlite-tools-win-x64-3470200.zip"
            } else {
                return Err("Please install sqlite3 via your OS package manager (apt/brew install sqlite3).".to_string());
            };
            let bytes = download_bytes(url).await?;
            extract_zip_bytes(&bytes, &dir, false)?;
            ensure_dir_in_user_path(&dir);
        }
        "php" => {
            if !cfg!(target_os = "windows") {
                return Err("Please install PHP CLI via apt/brew (`sudo apt install php-cli php-mysqli php-pgsql` or `brew install php`).".to_string());
            }
            let dir = root.join("php");
            let bytes = match download_bytes("https://windows.php.net/downloads/releases/archives/php-8.3.14-nts-Win32-vs16-x64.zip").await {
                Ok(b) => b,
                Err(_) => download_bytes("https://windows.php.net/downloads/releases/latest/php-8.3-nts-Win32-vs16-x64.zip").await?,
            };
            extract_zip_bytes(&bytes, &dir, false)?;
            let settings = load_php_settings(&state.db);
            write_managed_php_ini(&settings);
        }
        _ => {
            return Err(format!(
                "Auto-installer for '{}' is not configured; install the official CLI package and Raydrop will auto-detect it.",
                tool_id
            ));
        }
    }

    let status = detect_tools_status(&state.db_manager);
    let _ = app.emit(
        "dbm_tool_progress",
        serde_json::json!({ "tool_id": tool_id, "status": "installed" }),
    );
    Ok(status)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_launch_admin(
    state: State<'_, Arc<AppState>>,
    connection_id: String,
) -> Result<RunningDbAdmin, String> {
    let conn = get_connection_by_id(&state.db, &connection_id)?;
    {
        let mut admins = state.db_manager.admins.lock().map_err(|e| e.to_string())?;
        if let Some(existing) = admins.get_mut(&connection_id) {
            if let Ok(None) = existing.child.try_wait() {
                return Ok(existing.info.clone());
            }
            if let Some(removed) = admins.remove(&connection_id) {
                if let Some(h) = removed.tunnel_handle {
                    h.abort();
                }
            }
        }
    }

    let (effective_host, effective_port, tunnel_handle) =
        maybe_open_ssh_tunnel(&state.db, &conn).await?;

    let tools = detect_tools_status(&state.db_manager);
    let root = devops_tools_dir();
    let port = find_free_admin_port()?;
    let tool = conn.admin_tool.to_lowercase();

    let (child, url) = if tool == "pgweb" {
        let bin = tools
            .pgweb_bin
            .ok_or_else(|| "pgweb is not installed yet. Click 'Install pgweb' first.".to_string())?;
        let pg_url = format!(
            "postgres://{}:{}@{}:{}/{}?sslmode=disable",
            conn.username, conn.password, effective_host, effective_port, conn.database_name
        );
        let child = hidden_cmd(&bin)
            .args([
                "--bind=127.0.0.1",
                &format!("--listen={}", port),
                &format!("--url={}", pg_url),
                "--skip-open",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start pgweb: {}", e))?;
        (child, format!("http://127.0.0.1:{}/", port))
    } else {
        let php = tools
            .php_bin
            .ok_or_else(|| "PHP CLI is required to run Adminer/phpMyAdmin. Click 'Install PHP' first.".to_string())?;
        let php_cfg = load_php_settings(&state.db);
        let (doc_root, env_driver, env_server) = if tool == "phpmyadmin" {
            if !tools.phpmyadmin_installed {
                return Err("phpMyAdmin is not installed yet. Click 'Install phpMyAdmin' first.".to_string());
            }
            let pma_dir = root.join("phpmyadmin");
            // Read per-process env vars and isolate PHP session name per connection so multiple ports never collide
            let pma_cfg = "<?php\n$connId = preg_replace('/[^a-zA-Z0-9]/', '', getenv('RAYDROP_CONN_ID') ?: '1');\nini_set('session.name', 'PMA_' . $connId);\n$cfg['blowfish_secret'] = 'raydrop_pma_autologin_secret_key_32b';\n$i = 0;\n$i++;\n$cfg['Servers'][$i]['auth_type'] = 'config';\n$cfg['Servers'][$i]['host'] = getenv('RAYDROP_DB_HOST') ?: '127.0.0.1';\n$cfg['Servers'][$i]['port'] = getenv('RAYDROP_DB_PORT') ?: '3306';\n$cfg['Servers'][$i]['user'] = getenv('RAYDROP_DB_USER') ?: 'root';\n$cfg['Servers'][$i]['password'] = getenv('RAYDROP_DB_PASS') !== false ? getenv('RAYDROP_DB_PASS') : '';\n$cfg['Servers'][$i]['AllowNoPassword'] = true;\n$cfg['Servers'][$i]['compress'] = false;\n";
            let _ = std::fs::write(pma_dir.join("config.inc.php"), pma_cfg);
            (pma_dir, "server".to_string(), format!("{}:{}", effective_host, effective_port))
        } else {
            if !tools.adminer_installed {
                return Err("Adminer is not installed yet. Click 'Install Adminer' first.".to_string());
            }
            let adm_dir = root.join("adminer");
            let driver = if conn.db_type.contains("pg") || conn.db_type.contains("post") {
                "pgsql"
            } else if conn.db_type.contains("sqlite") {
                "sqlite"
            } else {
                "server"
            };
            let server_str = if driver == "sqlite" {
                String::new()
            } else {
                format!("{}:{}", effective_host, effective_port)
            };
            let autologin_php = "<?php\n$connId = preg_replace('/[^a-zA-Z0-9]/', '', getenv('RAYDROP_CONN_ID') ?: '1');\nini_set('session.name', 'ADM_' . $connId);\nheader('Content-Type: text/html; charset=utf-8');\n$e = fn($v) => htmlspecialchars((string)$v, ENT_QUOTES, 'UTF-8');\n?>\n<!DOCTYPE html><html><body style=\"background:#020617;color:#e2e8f0;font-family:system-ui;padding:24px\">\n<p>Logging in to Adminer...</p>\n<form id=\"f\" method=\"post\" action=\"index.php\">\n<input type=\"hidden\" name=\"auth[driver]\" value=\"<?= $e(getenv('RAYDROP_DB_DRIVER')) ?>\">\n<input type=\"hidden\" name=\"auth[server]\" value=\"<?= $e(getenv('RAYDROP_DB_SERVER')) ?>\">\n<input type=\"hidden\" name=\"auth[username]\" value=\"<?= $e(getenv('RAYDROP_DB_USER')) ?>\">\n<input type=\"hidden\" name=\"auth[password]\" value=\"<?= $e(getenv('RAYDROP_DB_PASS')) ?>\">\n<input type=\"hidden\" name=\"auth[db]\" value=\"<?= $e(getenv('RAYDROP_DB_NAME')) ?>\">\n</form>\n<script>document.getElementById('f').submit();</script>\n</body></html>";
            let _ = std::fs::write(adm_dir.join("index.php"), ADMINER_INDEX_PHP.as_bytes());
            let _ = std::fs::write(adm_dir.join("_raydrop_autologin.php"), autologin_php);
            (adm_dir, driver.to_string(), server_str)
        };
        let child = hidden_cmd(&php)
            .args([
                "-d",
                &format!("upload_max_filesize={}", php_cfg.upload_max_filesize),
                "-d",
                &format!("post_max_size={}", php_cfg.post_max_size),
                "-d",
                &format!("memory_limit={}", php_cfg.memory_limit),
                "-d",
                &format!("max_execution_time={}", php_cfg.max_execution_time),
                "-d",
                &format!("max_input_time={}", php_cfg.max_input_time),
                "-d",
                &format!("display_errors={}", if php_cfg.display_errors { "1" } else { "0" }),
                "-S",
                &format!("127.0.0.1:{}", port),
                "-t",
                &doc_root.to_string_lossy(),
            ])
            .env("RAYDROP_CONN_ID", &conn.id)
            .env("RAYDROP_DB_HOST", &effective_host)
            .env("RAYDROP_DB_PORT", effective_port.to_string())
            .env("RAYDROP_DB_USER", &conn.username)
            .env("RAYDROP_DB_PASS", &conn.password)
            .env("RAYDROP_DB_NAME", &conn.database_name)
            .env("RAYDROP_DB_DRIVER", &env_driver)
            .env("RAYDROP_DB_SERVER", &env_server)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start PHP server: {}", e))?;

        let entry_path = if tool == "adminer" {
            "_raydrop_autologin.php".to_string()
        } else if !conn.database_name.trim().is_empty() {
            format!("index.php?route=/database/structure&db={}", urlencoding_simple(&conn.database_name))
        } else {
            "index.php".to_string()
        };
        (child, format!("http://127.0.0.1:{}/{}", port, entry_path))
    };

    // Wait until the local DB Admin HTTP server is listening and responding (prevents 404 / connection refused on auto-open)
    let probe_url = format!("http://127.0.0.1:{}/", port);
    if let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(400))
        .build()
    {
        for _ in 0..40 {
            if let Ok(resp) = client.get(&probe_url).send().await {
                let code = resp.status().as_u16();
                if code < 500 && code != 404 {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        }
    }

    let info = RunningDbAdmin {
        connection_id: connection_id.clone(),
        tool,
        port,
        url: url.clone(),
    };
    let mut admins = state.db_manager.admins.lock().map_err(|e| e.to_string())?;
    admins.insert(
        connection_id,
        AdminProc {
            info: info.clone(),
            child,
            tunnel_handle,
        },
    );
    Ok(info)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_stop_admin(state: State<'_, Arc<AppState>>, connection_id: String) -> Result<(), String> {
    let mut admins = state.db_manager.admins.lock().map_err(|e| e.to_string())?;
    if let Some(mut proc) = admins.remove(&connection_id) {
        let _ = proc.child.kill();
        if let Some(h) = proc.tunnel_handle {
            h.abort();
        }
    }
    Ok(())
}

fn urlencoding_simple(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{:02X}", b),
        })
        .collect()
}

/// Opens a temporary local TCP tunnel over SSH if `ssh_server_id` is configured.
async fn maybe_open_ssh_tunnel(
    db: &Database,
    conn: &DbConnection,
) -> Result<(String, u16, Option<tokio::task::JoinHandle<()>>), String> {
    if conn.ssh_server_id.trim().is_empty() {
        return Ok((conn.host.clone(), conn.port, None));
    }
    let server = crate::ssh_manager::get_server_by_id(db, &conn.ssh_server_id)?;
    let session = Arc::new(crate::ssh_manager::open_authenticated_session(&server).await?);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Tunnel bind error: {}", e))?;
    let local_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let target_host = conn.host.clone();
    let target_port = conn.port as u32;

    let handle = tokio::spawn(async move {
        while let Ok((mut local_stream, _)) = listener.accept().await {
            let sess = session.clone();
            let th = target_host.clone();
            tokio::spawn(async move {
                if let Ok(channel) = sess
                    .channel_open_direct_tcpip(&th, target_port, "127.0.0.1", 0)
                    .await
                {
                    let mut ssh_stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut local_stream, &mut ssh_stream).await;
                }
            });
        }
    });
    Ok(("127.0.0.1".to_string(), local_port, Some(handle)))
}

pub async fn run_backup_for_connection(
    db: &Database,
    tools: &DbToolsStatus,
    connection_id: &str,
) -> Result<DbBackupRecord, String> {
    let conn = get_connection_by_id(db, connection_id)?;
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(db, &conn).await?;

    let legacy_default = default_backup_dir();
    let root_backup_dir = if conn.backup_dir.trim().is_empty()
        || PathBuf::from(conn.backup_dir.trim()) == legacy_default
    {
        default_backup_dir_for_db(db)
    } else {
        PathBuf::from(conn.backup_dir.trim())
    };
    let safe_name = sanitize_fs_segment(&conn.name, "database");
    let db_label = if conn.database_name.trim().is_empty() {
        safe_name.clone()
    } else {
        let raw_db = PathBuf::from(conn.database_name.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(conn.database_name.trim())
            .to_string();
        let safe_db = sanitize_fs_segment(&raw_db, &safe_name);
        if safe_db.eq_ignore_ascii_case(&safe_name) {
            safe_name.clone()
        } else {
            format!("{}_{}", safe_name, safe_db)
        }
    };
    let date_folder = local_date_ymd(db);
    let backup_dir = root_backup_dir.join(&db_label).join(&date_folder);
    std::fs::create_dir_all(&backup_dir).map_err(|e| e.to_string())?;
    let file_path = backup_dir.join(format!("{}_{}.sql.gz", safe_name, now_unix_secs()));

    let dump_bytes: Vec<u8> = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools
                .mysqldump_client
                .as_deref()
                .ok_or("mysqldump client not found. Install MySQL/MariaDB client first.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args([
                "-h",
                &eff_host,
                "-P",
                &eff_port.to_string(),
                "-u",
                &conn.username,
                "--single-transaction",
                "--routines",
                "--triggers",
            ]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            if !conn.database_name.is_empty() {
                cmd.arg(&conn.database_name);
            } else {
                cmd.arg("--all-databases");
            }
            let out = cmd.output().map_err(|e| format!("Failed to run mysqldump: {}", e))?;
            if !out.status.success() {
                if let Some(h) = tunnel_handle {
                    h.abort();
                }
                return Err(String::from_utf8_lossy(&out.stderr).to_string());
            }
            out.stdout
        }
        "postgres" | "postgresql" => {
            let bin = tools
                .pg_dump_client
                .as_deref()
                .ok_or("pg_dump client not found. Install PostgreSQL client first.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-p", &eff_port.to_string(), "-U", &conn.username]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            if !conn.database_name.is_empty() {
                cmd.arg(&conn.database_name);
            }
            let out = cmd.output().map_err(|e| format!("Failed to run pg_dump: {}", e))?;
            if !out.status.success() {
                if let Some(h) = tunnel_handle {
                    h.abort();
                }
                return Err(String::from_utf8_lossy(&out.stderr).to_string());
            }
            out.stdout
        }
        "sqlite" => {
            let bin = tools
                .sqlite_client
                .as_deref()
                .ok_or("sqlite3 client not found. Click 'Install SQLite' first.")?;
            let out = hidden_cmd(bin)
                .args([&conn.database_name, ".dump"])
                .output()
                .map_err(|e| format!("Failed to run sqlite3: {}", e))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).to_string());
            }
            out.stdout
        }
        other => {
            if let Some(h) = tunnel_handle {
                h.abort();
            }
            return Err(format!("Unsupported db_type '{}'", other));
        }
    };

    if let Some(h) = tunnel_handle {
        h.abort();
    }

    let out_file = std::fs::File::create(&file_path).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(out_file, Compression::default());
    encoder.write_all(&dump_bytes).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())?;

    let size_bytes = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
    let rec = DbBackupRecord {
        id: format!("dbb_{}", uuid::Uuid::new_v4().simple()),
        connection_id: connection_id.to_string(),
        file_path: file_path.to_string_lossy().to_string(),
        size_bytes,
        status: "success".to_string(),
        error_msg: String::new(),
        created_at: now_unix_secs() as i64,
    };

    {
        let db_conn = db.conn.lock().map_err(|e| e.to_string())?;
        db_conn
            .execute(
                "INSERT INTO db_backup_history (id, connection_id, file_path, size_bytes, status, error_msg, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    rec.id,
                    rec.connection_id,
                    rec.file_path,
                    rec.size_bytes as i64,
                    rec.status,
                    rec.error_msg,
                    rec.created_at
                ],
            )
            .map_err(|e| e.to_string())?;
    }

    Ok(rec)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_backup_now(
    state: State<'_, Arc<AppState>>,
    connection_id: String,
) -> Result<DbBackupRecord, String> {
    let tools = detect_tools_status(&state.db_manager);
    run_backup_for_connection(&state.db, &tools, &connection_id).await
}

fn count_existing_tables(
    conn: &DbConnection,
    eff_host: &str,
    eff_port: u16,
    tools: &DbToolsStatus,
) -> Result<u64, String> {
    match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools
                .mysql_client
                .as_deref()
                .ok_or("mysql client not found. Install MySQL/MariaDB client first.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args([
                "-h",
                eff_host,
                "-P",
                &eff_port.to_string(),
                "-u",
                &conn.username,
                "-N",
                "-B",
                "-e",
                &format!(
                    "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = '{}';",
                    conn.database_name.replace('\'', "''")
                ),
            ]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).to_string());
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0))
        }
        "postgres" | "postgresql" => {
            let bin = tools
                .psql_client
                .as_deref()
                .ok_or("psql client not found. Install PostgreSQL client first.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args([
                "-h",
                eff_host,
                "-p",
                &eff_port.to_string(),
                "-U",
                &conn.username,
                "-d",
                &conn.database_name,
                "-t",
                "-A",
                "-c",
                "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public';",
            ]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).to_string());
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0))
        }
        "sqlite" => {
            let bin = tools
                .sqlite_client
                .as_deref()
                .ok_or("sqlite3 client not found.")?;
            let out = hidden_cmd(bin)
                .args([
                    &conn.database_name,
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%';",
                ])
                .output()
                .map_err(|e| e.to_string())?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0))
        }
        _ => Ok(0),
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_restore_backup(
    state: State<'_, Arc<AppState>>,
    connection_id: String,
    file_path: String,
    _allow_non_empty: Option<bool>,
) -> Result<String, String> {
    restore_backup_for_connection(&state.db, &state.db_manager, &connection_id, &file_path).await
}

pub async fn restore_backup_for_connection(
    db: &Database,
    db_mgr: &DbManagerState,
    connection_id: &str,
    file_path: &str,
) -> Result<String, String> {
    let conn = get_connection_by_id(db, connection_id)?;
    let tools = detect_tools_status(db_mgr);
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(db, &conn).await?;

    let existing_tables = count_existing_tables(&conn, &eff_host, eff_port, &tools)?;
    if existing_tables > 0 {
        if let Some(h) = tunnel_handle {
            h.abort();
        }
        return Err(format!(
            "SAFE_RESTORE_BLOCKED: Database '{}' masih memiliki {} tabel. Safe Restore dibatalkan — kosongkan database terlebih dahulu.",
            conn.database_name, existing_tables
        ));
    }

    let raw_bytes = std::fs::read(&file_path).map_err(|e| format!("Failed to read backup file: {}", e))?;
    let sql_bytes = if file_path.to_lowercase().ends_with(".gz") {
        let mut decoder = GzDecoder::new(&raw_bytes[..]);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| format!("Failed to decompress .sql.gz: {}", e))?;
        out
    } else {
        raw_bytes
    };

    let res = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools.mysql_client.as_deref().ok_or("mysql client not found")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-P", &eff_port.to_string(), "-u", &conn.username, &conn.database_name]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd.spawn().map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&sql_bytes).map_err(|e| e.to_string())?;
            }
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).to_string())
            } else {
                Ok(format!("Restored {} bytes into '{}'", sql_bytes.len(), conn.database_name))
            }
        }
        "postgres" | "postgresql" => {
            let bin = tools.psql_client.as_deref().ok_or("psql client not found")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-p", &eff_port.to_string(), "-U", &conn.username, "-d", &conn.database_name]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd.spawn().map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&sql_bytes).map_err(|e| e.to_string())?;
            }
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).to_string())
            } else {
                Ok(format!("Restored {} bytes into '{}'", sql_bytes.len(), conn.database_name))
            }
        }
        "sqlite" => {
            let bin = tools.sqlite_client.as_deref().ok_or("sqlite3 client not found")?;
            let mut cmd = hidden_cmd(bin);
            cmd.arg(&conn.database_name)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cmd.spawn().map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&sql_bytes).map_err(|e| e.to_string())?;
            }
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).to_string())
            } else {
                Ok(format!("Restored {} bytes into '{}'", sql_bytes.len(), conn.database_name))
            }
        }
        other => Err(format!("Unsupported db_type '{}'", other)),
    };

    if let Some(h) = tunnel_handle {
        h.abort();
    }
    res
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_save_schedule(
    state: State<'_, Arc<AppState>>,
    id: Option<String>,
    connection_id: String,
    interval_minutes: i64,
    cron_expr: Option<String>,
    keep_last: i64,
    enabled: bool,
) -> Result<DbBackupSchedule, String> {
    save_schedule_db(
        &state.db,
        id,
        connection_id,
        interval_minutes,
        cron_expr,
        keep_last,
        enabled,
    )
}

pub fn save_schedule_db(
    db: &Database,
    id: Option<String>,
    connection_id: String,
    interval_minutes: i64,
    cron_expr: Option<String>,
    keep_last: i64,
    enabled: bool,
) -> Result<DbBackupSchedule, String> {
    let sid = id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("dbs_{}", uuid::Uuid::new_v4().simple()));
    let cron = cron_expr.unwrap_or_default().trim().to_string();
    let now = now_unix_secs() as i64;
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO db_backup_schedules (id, connection_id, interval_minutes, cron_expr, keep_last, enabled, last_run_at, last_status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, '', ?7)
         ON CONFLICT(id) DO UPDATE SET
           connection_id = excluded.connection_id,
           interval_minutes = excluded.interval_minutes,
           cron_expr = excluded.cron_expr,
           keep_last = excluded.keep_last,
           enabled = excluded.enabled",
        params![sid, connection_id, interval_minutes.max(1), cron, keep_last.max(1), if enabled { 1 } else { 0 }, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(DbBackupSchedule {
        id: sid,
        connection_id,
        interval_minutes: interval_minutes.max(1),
        cron_expr: cron,
        keep_last: keep_last.max(1),
        enabled,
        last_run_at: 0,
        last_status: String::new(),
        created_at: now,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn dbm_delete_schedule(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let conn = state.db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM db_backup_schedules WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn validate_readonly_sql(sql: &str) -> Result<String, String> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err("SQL query is empty".to_string());
    }
    if trimmed.contains("--") || trimmed.contains("/*") || trimmed.contains("*/") {
        return Err("SQL comments (-- or /* */) are blocked in read-only mode".to_string());
    }

    // Check for semicolons outside single-quoted string literals (prevents multi-statement injection)
    let mut in_sq = false;
    let mut prev_bs = false;
    let mut stripped = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if in_sq {
            if ch == '\\' && !prev_bs {
                prev_bs = true;
                continue;
            }
            if ch == '\'' && !prev_bs {
                in_sq = false;
            }
            prev_bs = false;
            stripped.push(' ');
        } else {
            if ch == '\'' {
                in_sq = true;
                stripped.push(' ');
            } else if ch == ';' {
                return Err("Multiple SQL statements are blocked in read-only mode".to_string());
            } else {
                stripped.push(ch);
            }
        }
    }

    let tokens: Vec<String> = stripped
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .collect();

    let first = tokens.first().map(|s| s.as_str()).unwrap_or("");
    if !matches!(first, "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH" | "PRAGMA") {
        return Err(format!(
            "READ_ONLY_BLOCKED: Statement '{first}' is not allowed. Only SELECT/SHOW/DESCRIBE/EXPLAIN/PRAGMA queries are permitted."
        ));
    }
    if first == "PRAGMA" && trimmed.contains('=') {
        return Err("READ_ONLY_BLOCKED: Mutating PRAGMA assignments are not allowed.".to_string());
    }

    const FORBIDDEN: &[&str] = &[
        "DROP", "DELETE", "TRUNCATE", "ALTER", "INSERT", "UPDATE", "CREATE", "REPLACE",
        "GRANT", "REVOKE", "ATTACH", "DETACH", "VACUUM", "RENAME", "CALL", "EXEC",
        "EXECUTE", "INTO", "OUTFILE", "DUMPFILE", "LOAD", "COPY", "SET", "LOCK",
        "UNLOCK", "MERGE", "UPSERT",
    ];
    for tok in &tokens {
        if FORBIDDEN.contains(&tok.as_str()) {
            return Err(format!(
                "READ_ONLY_BLOCKED: Keyword '{tok}' is strictly forbidden. Only read-only queries are allowed."
            ));
        }
    }

    Ok(trimmed.to_string())
}

pub async fn run_readonly_query_for_connection(
    db: &Database,
    db_manager: &DbManagerState,
    connection_id: &str,
    sql: &str,
) -> Result<String, String> {
    let clean_sql = validate_readonly_sql(sql)?;
    let conn = get_connection_by_id(db, connection_id)?;
    let tools = detect_tools_status(db_manager);
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(db, &conn).await?;

    let result: Result<String, String> = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools
                .mysql_client
                .as_deref()
                .ok_or("mysql client not found.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-P", &eff_port.to_string(), "-u", &conn.username, "-B"]);
            if !conn.database_name.is_empty() {
                cmd.arg(&conn.database_name);
            }
            cmd.args(["-e", &clean_sql]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            let out = cmd.output().map_err(|e| format!("mysql query failed: {e}"))?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            } else {
                Ok(String::from_utf8_lossy(&out.stdout).to_string())
            }
        }
        "postgres" | "postgresql" => {
            let bin = tools
                .psql_client
                .as_deref()
                .ok_or("psql client not found.")?;
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-p", &eff_port.to_string(), "-U", &conn.username]);
            if !conn.database_name.is_empty() {
                cmd.args(["-d", &conn.database_name]);
            }
            cmd.args(["-c", &clean_sql]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            let out = cmd.output().map_err(|e| format!("psql query failed: {e}"))?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            } else {
                Ok(String::from_utf8_lossy(&out.stdout).to_string())
            }
        }
        "sqlite" => {
            let db_path = conn.database_name.clone();
            tokio::task::spawn_blocking(move || -> Result<String, String> {
                let sconn = rusqlite::Connection::open_with_flags(
                    &db_path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .map_err(|e| format!("Failed to open SQLite file read-only: {e}"))?;
                let mut stmt = sconn.prepare(&clean_sql).map_err(|e| e.to_string())?;
                let col_names: Vec<String> = stmt
                    .column_names()
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                let col_count = col_names.len();
                let mut rows_json = Vec::new();
                let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
                while let Some(r) = rows.next().map_err(|e| e.to_string())? {
                    let mut obj = serde_json::Map::new();
                    for idx in 0..col_count {
                        let v = match r.get_ref(idx) {
                            Ok(rusqlite::types::ValueRef::Null) => serde_json::Value::Null,
                            Ok(rusqlite::types::ValueRef::Integer(i)) => serde_json::json!(i),
                            Ok(rusqlite::types::ValueRef::Real(f)) => serde_json::json!(f),
                            Ok(rusqlite::types::ValueRef::Text(t)) => {
                                serde_json::json!(String::from_utf8_lossy(t).to_string())
                            }
                            Ok(rusqlite::types::ValueRef::Blob(b)) => {
                                serde_json::json!(format!("<blob {} bytes>", b.len()))
                            }
                            Err(_) => serde_json::Value::Null,
                        };
                        obj.insert(col_names[idx].clone(), v);
                    }
                    rows_json.push(serde_json::Value::Object(obj));
                    if rows_json.len() >= 200 {
                        break;
                    }
                }
                serde_json::to_string_pretty(&rows_json).map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| format!("SQLite query task error: {e}"))?
        }
        other => Err(format!("Unsupported db_type '{other}' for query")),
    };

    if let Some(h) = tunnel_handle {
        h.abort();
    }

    result.map(|s| {
        if s.len() > 16000 {
            format!("{}...\n[Truncated at 16000 chars]", &s[..16000])
        } else {
            s
        }
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_check_health(
    state: State<'_, Arc<AppState>>,
    connection_id: String,
) -> Result<DbHealthStatus, String> {
    check_connection_health_internal(&state.db, &state.db_manager, &connection_id).await
}

pub async fn check_connection_health_internal(
    db: &Database,
    db_manager: &DbManagerState,
    connection_id: &str,
) -> Result<DbHealthStatus, String> {
    let conn = get_connection_by_id(db, connection_id)?;
    let tools = detect_tools_status(db_manager);
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(db, &conn).await?;
    let start = std::time::Instant::now();

    let mut version = String::new();
    let mut uptime_secs = 0u64;
    let mut active_connections = 0u64;
    let mut table_count = 0u64;
    let mut size_mb = 0.0f64;

    let res: Result<(), String> = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools
                .mysql_client
                .as_deref()
                .ok_or("mysql client not found. Install MySQL/MariaDB client first.")?;
            let q = format!(
                "SELECT VERSION(); SHOW GLOBAL STATUS WHERE Variable_name IN ('Uptime','Threads_connected'); SELECT COUNT(*), ROUND(COALESCE(SUM(data_length + index_length), 0) / 1048576, 2) FROM information_schema.tables WHERE table_schema = '{}';",
                conn.database_name.replace('\'', "''")
            );
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-P", &eff_port.to_string(), "-u", &conn.username, "-N", "-B", "-e", &q]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).to_string())
            } else {
                let text = String::from_utf8_lossy(&out.stdout);
                let lines: Vec<&str> = text.lines().collect();
                if let Some(v) = lines.first() {
                    version = v.trim().to_string();
                }
                for l in &lines {
                    let parts: Vec<&str> = l.split('\t').collect();
                    if parts.len() == 2 {
                        match parts[0] {
                            "Uptime" => uptime_secs = parts[1].trim().parse().unwrap_or(0),
                            "Threads_connected" => active_connections = parts[1].trim().parse().unwrap_or(0),
                            _ => {
                                if let Ok(tc) = parts[0].trim().parse::<u64>() {
                                    table_count = tc;
                                    size_mb = parts[1].trim().parse().unwrap_or(0.0);
                                }
                            }
                        }
                    }
                }
                Ok(())
            }
        }
        "postgres" | "postgresql" => {
            let bin = tools
                .psql_client
                .as_deref()
                .ok_or("psql client not found. Install PostgreSQL client first.")?;
            let q = "SELECT version(), (SELECT count(*) FROM pg_stat_activity), (SELECT count(*) FROM information_schema.tables WHERE table_schema='public'), ROUND(pg_database_size(current_database())/1048576.0, 2);";
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-p", &eff_port.to_string(), "-U", &conn.username, "-d", &conn.database_name, "-t", "-A", "-F", "|", "-c", q]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).to_string())
            } else {
                let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let parts: Vec<&str> = line.split('|').collect();
                if let Some(v) = parts.first() {
                    version = v.split(',').next().unwrap_or(v).trim().to_string();
                }
                if let Some(a) = parts.get(1) {
                    active_connections = a.trim().parse().unwrap_or(0);
                }
                if let Some(t) = parts.get(2) {
                    table_count = t.trim().parse().unwrap_or(0);
                }
                if let Some(s) = parts.get(3) {
                    size_mb = s.trim().parse().unwrap_or(0.0);
                }
                Ok(())
            }
        }
        "sqlite" => {
            let bin = tools.sqlite_client.as_deref().ok_or("sqlite3 client not found")?;
            let out = hidden_cmd(bin)
                .args([&conn.database_name, "SELECT sqlite_version(), (SELECT count(*) FROM sqlite_master WHERE type='table');"])
                .output()
                .map_err(|e| e.to_string())?;
            let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let parts: Vec<&str> = line.split('|').collect();
            if let Some(v) = parts.first() {
                version = format!("SQLite {}", v.trim());
            }
            if let Some(t) = parts.get(1) {
                table_count = t.trim().parse().unwrap_or(0);
            }
            size_mb = std::fs::metadata(&conn.database_name)
                .map(|m| (m.len() as f64) / 1_048_576.0)
                .unwrap_or(0.0);
            Ok(())
        }
        other => Err(format!("Unsupported db_type '{}'", other)),
    };

    if let Some(h) = tunnel_handle {
        h.abort();
    }

    let latency_ms = start.elapsed().as_millis() as u64;
    match res {
        Ok(()) => Ok(DbHealthStatus {
            connection_id: connection_id.to_string(),
            ok: true,
            latency_ms,
            version,
            uptime_secs,
            active_connections,
            table_count,
            size_mb,
            message: "Database healthy".to_string(),
            checked_at: now_unix_secs(),
        }),
        Err(e) => Ok(DbHealthStatus {
            connection_id: connection_id.to_string(),
            ok: false,
            latency_ms,
            version,
            uptime_secs,
            active_connections,
            table_count,
            size_mb,
            message: e,
            checked_at: now_unix_secs(),
        }),
    }
}

fn cron_field_matches(field: &str, value: i64, is_dow: bool) -> bool {
    let val = if is_dow && value == 7 { 0 } else { value };
    for part in field.split(',') {
        let p = part.trim();
        if p == "*" {
            return true;
        }
        if let Some((range_part, step_str)) = p.split_once('/') {
            if let Ok(step) = step_str.trim().parse::<i64>() {
                if step <= 0 {
                    continue;
                }
                if range_part.trim() == "*" {
                    if val % step == 0 {
                        return true;
                    }
                } else if let Some((a_str, b_str)) = range_part.split_once('-') {
                    if let (Ok(a), Ok(b)) = (a_str.trim().parse::<i64>(), b_str.trim().parse::<i64>()) {
                        if val >= a && val <= b && (val - a) % step == 0 {
                            return true;
                        }
                    }
                }
            }
        } else if let Some((a_str, b_str)) = p.split_once('-') {
            if let (Ok(mut a), Ok(mut b)) = (a_str.trim().parse::<i64>(), b_str.trim().parse::<i64>()) {
                if is_dow && a == 7 { a = 0; }
                if is_dow && b == 7 { b = 0; }
                if val >= a && val <= b {
                    return true;
                }
            }
        } else if let Ok(mut exact) = p.parse::<i64>() {
            if is_dow && exact == 7 {
                exact = 0;
            }
            if val == exact {
                return true;
            }
        }
    }
    false
}

/// Howard Hinnant's civil_from_days: converts days since 1970-01-01 to (year, month 1..12, day 1..31).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d)
}

fn local_utc_offset_secs(db: &Database) -> i64 {
    let Ok(conn) = db.conn.lock() else {
        return 0;
    };
    conn.query_row(
        "SELECT CAST(strftime('%s','now','localtime') AS INTEGER) - CAST(strftime('%s','now') AS INTEGER)",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
}

fn cron_matches_local_ts(utc_ts: i64, local_offset_secs: i64, expr: &str) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    // Support both standard 5-field (min hour dom mon dow) and 6-field (sec min hour dom mon dow)
    let fields = if parts.len() == 5 {
        &parts[0..5]
    } else if parts.len() == 6 {
        &parts[1..6]
    } else {
        return false;
    };
    let local_ts = utc_ts + local_offset_secs;
    let sec_of_day = local_ts.rem_euclid(86400);
    let hour = (sec_of_day / 3600) % 24;
    let min = (sec_of_day % 3600) / 60;
    let days = local_ts.div_euclid(86400);
    let dow = (days + 4).rem_euclid(7); // 1970-01-01 was Thursday (4)
    let (_year, month, dom) = civil_from_days(days);

    cron_field_matches(fields[0], min, false)
        && cron_field_matches(fields[1], hour, false)
        && cron_field_matches(fields[2], dom, false)
        && cron_field_matches(fields[3], month, false)
        && cron_field_matches(fields[4], dow, true)
}

fn latest_cron_occurrence(now_utc: i64, local_offset_secs: i64, expr: &str) -> Option<i64> {
    let now_min_start = now_utc - now_utc.rem_euclid(60);
    // Scan back up to 24 hours (1440 minutes) to catch skipped ticks or sleep/wake
    for mins_ago in 0..1440 {
        let cand = now_min_start - mins_ago * 60;
        if cron_matches_local_ts(cand, local_offset_secs, expr) {
            return Some(cand);
        }
    }
    None
}

pub fn start_db_backup_scheduler(app: AppHandle, state: Arc<AppState>) {
    crate::runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(20));
        loop {
            interval.tick().await;
            let schedules = list_schedules(&state.db).unwrap_or_default();
            let now = now_unix_secs() as i64;
            let offset_secs = local_utc_offset_secs(&state.db);
            for sched in schedules {
                if !sched.enabled {
                    continue;
                }
                let due = if !sched.cron_expr.trim().is_empty() {
                    if let Some(latest_occ) = latest_cron_occurrence(now, offset_secs, &sched.cron_expr) {
                        latest_occ > sched.last_run_at
                            && (now - latest_occ <= 180 || sched.last_run_at > 0)
                    } else {
                        false
                    }
                } else {
                    now - sched.last_run_at >= sched.interval_minutes * 60
                };
                if !due {
                    continue;
                }
                // Mark last_run_at immediately before spawning so the next 20s tick doesn't double-trigger
                if let Ok(conn) = state.db.conn.lock() {
                    let _ = conn.execute(
                        "UPDATE db_backup_schedules SET last_run_at = ?1, last_status = 'running' WHERE id = ?2",
                        params![now, sched.id],
                    );
                }
                let app_clone = app.clone();
                let state_clone = state.clone();
                let sched_id = sched.id.clone();
                let conn_id = sched.connection_id.clone();
                crate::runtime::spawn(async move {
                    let tools = detect_tools_status(&state_clone.db_manager);
                    let res = run_backup_for_connection(&state_clone.db, &tools, &conn_id).await;
                    let status_str = match &res {
                        Ok(_) => "ok".to_string(),
                        Err(e) => format!("err: {}", e.chars().take(120).collect::<String>()),
                    };
                    let finished_at = now_unix_secs() as i64;
                    if let Ok(conn) = state_clone.db.conn.lock() {
                        let _ = conn.execute(
                            "UPDATE db_backup_schedules SET last_run_at = ?1, last_status = ?2 WHERE id = ?3",
                            params![finished_at, status_str, sched_id],
                        );
                    }
                    let _ = app_clone.emit("dbm_backup_completed", serde_json::json!({
                        "connection_id": conn_id,
                        "ok": res.is_ok(),
                        "status": status_str,
                    }));
                });
            }
        }
    });
}

fn wait_for_local_port(port: u16, timeout_ms: u64) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    while std::time::Instant::now() < deadline {
        if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(150)).is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    false
}

fn ensure_local_db_connection(
    db: &Database,
    db_type: &str,
    name: &str,
    port: u16,
    username: &str,
    database_name: &str,
) {
    let Ok(conn) = db.conn.lock() else { return };
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM db_connections WHERE db_type = ?1 AND host = '127.0.0.1' AND port = ?2",
            params![db_type, port as i64],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        let now = now_unix_secs() as i64;
        let id = format!("local_{db_type}_{port}");
        let _ = conn.execute(
            "INSERT OR IGNORE INTO db_connections (id, group_id, name, db_type, host, port, username, password, database_name, ssl_mode, created_at)
             VALUES (?1, '', ?2, ?3, '127.0.0.1', ?4, ?5, '', ?6, 'disable', ?7)",
            params![id, name, db_type, port as i64, username, database_name, now],
        );
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_start_local_server(
    state: State<'_, Arc<AppState>>,
    engine: String,
    port: Option<u16>,
) -> Result<DbToolsStatus, String> {
    let root = devops_tools_dir();
    match engine.as_str() {
        "mysql" => {
            let p = port.unwrap_or(3306);
            if wait_for_local_port(p, 150) {
                ensure_local_db_connection(&state.db, "mysql", "Local MySQL (Raydrop)", p, "root", "");
                return Ok(detect_tools_status(&state.db_manager));
            }
            let base_dir = root.join("mysql");
            let bin_dir = base_dir.join("bin");
            let data_dir = base_dir.join("data");
            let daemon_bin = ["mariadbd.exe", "mysqld.exe", "mariadbd", "mysqld"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
                .ok_or("MySQL/MariaDB server belum terinstall. Klik Install + PATH terlebih dahulu.")?;

            if !data_dir.join("mysql").is_dir() {
                std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
                if let Some(init_bin) = ["mariadb-install-db.exe", "mysql_install_db.exe", "mariadb-install-db"]
                    .iter()
                    .map(|n| bin_dir.join(n))
                    .find(|x| x.is_file())
                {
                    let mut cmd = Command::new(&init_bin);
                    cmd.arg(format!("--datadir={}", data_dir.to_string_lossy()));
                    #[cfg(target_os = "windows")]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x08000000);
                    }
                    let out = cmd.output().map_err(|e| format!("Init MySQL datadir failed: {e}"))?;
                    if !out.status.success() && !data_dir.join("mysql").is_dir() {
                        return Err(format!(
                            "Init MySQL data failed: {}",
                            String::from_utf8_lossy(&out.stderr)
                        ));
                    }
                }
            }

            let log_path = base_dir.join("mysql.log");
            let log_file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .ok();
            let stdout_cfg = log_file
                .as_ref()
                .and_then(|f| f.try_clone().ok())
                .map(std::process::Stdio::from)
                .unwrap_or_else(std::process::Stdio::null);
            let stderr_cfg = log_file
                .map(std::process::Stdio::from)
                .unwrap_or_else(std::process::Stdio::null);

            let mut cmd = Command::new(&daemon_bin);
            cmd.arg(format!("--datadir={}", data_dir.to_string_lossy()))
                .arg(format!("--port={p}"))
                .arg("--bind-address=127.0.0.1")
                .arg("--console")
                .stdout(stdout_cfg)
                .stderr(stderr_cfg);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let child = cmd.spawn().map_err(|e| format!("Failed to start MySQL server: {e}"))?;
            if let Ok(mut guard) = state.db_manager.local_servers.lock() {
                guard.insert("mysql".to_string(), LocalDbServerProc { port: p, child: Some(child) });
            }
            if !wait_for_local_port(p, 8000) {
                return Err(format!("MySQL server started but port {p} did not respond in time."));
            }
            ensure_local_db_connection(&state.db, "mysql", "Local MySQL (Raydrop)", p, "root", "");
        }
        "postgres" => {
            let p = port.unwrap_or(5432);
            if wait_for_local_port(p, 150) {
                ensure_local_db_connection(&state.db, "postgres", "Local Postgres (Raydrop)", p, "postgres", "postgres");
                return Ok(detect_tools_status(&state.db_manager));
            }
            let base_dir = root.join("postgres");
            let bin_dir = base_dir.join("bin");
            let data_dir = base_dir.join("data");
            let pg_ctl = ["pg_ctl.exe", "pg_ctl"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
                .ok_or("PostgreSQL server belum terinstall. Klik Install + PATH terlebih dahulu.")?;

            if !data_dir.join("PG_VERSION").is_file() {
                std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
                let initdb = ["initdb.exe", "initdb"]
                    .iter()
                    .map(|n| bin_dir.join(n))
                    .find(|x| x.is_file())
                    .ok_or("initdb binary not found in postgres/bin.")?;
                let mut cmd = Command::new(&initdb);
                cmd.args([
                    "-D",
                    &data_dir.to_string_lossy(),
                    "-U",
                    "postgres",
                    "-A",
                    "trust",
                    "-E",
                    "UTF8",
                ]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let out = cmd.output().map_err(|e| format!("initdb failed: {e}"))?;
                if !out.status.success() && !data_dir.join("PG_VERSION").is_file() {
                    return Err(format!(
                        "initdb failed: {}",
                        String::from_utf8_lossy(&out.stderr)
                    ));
                }
            }

            let log_file = base_dir.join("postgres.log");
            let mut cmd = Command::new(&pg_ctl);
            cmd.args([
                "-D",
                &data_dir.to_string_lossy(),
                "-l",
                &log_file.to_string_lossy(),
                "-o",
                &format!("-p {p} -h 127.0.0.1"),
                "start",
            ])
            // Null stdio so background postgres.exe doesn't hold pipe handles open and hang pg_ctl!
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let status = cmd.status().map_err(|e| format!("Failed to start Postgres server: {e}"))?;
            if !status.success() && !wait_for_local_port(p, 500) {
                let log_tail = std::fs::read_to_string(&log_file).unwrap_or_default();
                let tail: String = log_tail.chars().rev().take(300).collect::<String>().chars().rev().collect();
                return Err(format!("pg_ctl start failed: {tail}"));
            }
            if let Ok(mut guard) = state.db_manager.local_servers.lock() {
                guard.insert("postgres".to_string(), LocalDbServerProc { port: p, child: None });
            }
            if !wait_for_local_port(p, 8000) {
                return Err(format!("Postgres server started but port {p} did not respond in time."));
            }
            ensure_local_db_connection(&state.db, "postgres", "Local Postgres (Raydrop)", p, "postgres", "postgres");
        }
        _ => return Err(format!("Unsupported local DB engine: {engine}")),
    }

    Ok(detect_tools_status(&state.db_manager))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_stop_local_server(
    state: State<'_, Arc<AppState>>,
    engine: String,
) -> Result<DbToolsStatus, String> {
    let root = devops_tools_dir();
    match engine.as_str() {
        "mysql" => {
            let bin_dir = root.join("mysql").join("bin");
            let port = state
                .db_manager
                .local_servers
                .lock()
                .ok()
                .and_then(|g| g.get("mysql").map(|s| s.port))
                .unwrap_or(3306);
            if let Some(admin_bin) = ["mysqladmin.exe", "mariadb-admin.exe", "mysqladmin"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
            {
                let mut cmd = Command::new(&admin_bin);
                cmd.args(["-h", "127.0.0.1", "-P", &port.to_string(), "-u", "root", "shutdown"]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.output();
            }
            if let Ok(mut guard) = state.db_manager.local_servers.lock() {
                if let Some(mut proc) = guard.remove("mysql") {
                    if let Some(ref mut ch) = proc.child {
                        let _ = ch.kill();
                    }
                }
            }
        }
        "postgres" => {
            let base_dir = root.join("postgres");
            let bin_dir = base_dir.join("bin");
            let data_dir = base_dir.join("data");
            if let Some(pg_ctl) = ["pg_ctl.exe", "pg_ctl"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
            {
                let mut cmd = Command::new(&pg_ctl);
                cmd.args(["-D", &data_dir.to_string_lossy(), "stop", "-m", "fast"]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.output();
            }
            if let Ok(mut guard) = state.db_manager.local_servers.lock() {
                guard.remove("postgres");
            }
        }
        _ => return Err(format!("Unsupported local DB engine: {engine}")),
    }
    Ok(detect_tools_status(&state.db_manager))
}

pub fn shutdown_local_db_servers(state: &DbManagerState) {
    let root = devops_tools_dir();
    if let Ok(mut guard) = state.local_servers.lock() {
        if let Some(mut mysql_proc) = guard.remove("mysql") {
            let bin_dir = root.join("mysql").join("bin");
            if let Some(admin_bin) = ["mysqladmin.exe", "mariadb-admin.exe", "mysqladmin"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
            {
                let mut cmd = Command::new(&admin_bin);
                cmd.args(["-h", "127.0.0.1", "-P", &mysql_proc.port.to_string(), "-u", "root", "shutdown"]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.output();
            }
            if let Some(ref mut ch) = mysql_proc.child {
                let _ = ch.kill();
            }
        }
        if guard.remove("postgres").is_some() {
            let base_dir = root.join("postgres");
            let bin_dir = base_dir.join("bin");
            let data_dir = base_dir.join("data");
            if let Some(pg_ctl) = ["pg_ctl.exe", "pg_ctl"]
                .iter()
                .map(|n| bin_dir.join(n))
                .find(|x| x.is_file())
            {
                let mut cmd = Command::new(&pg_ctl);
                cmd.args(["-D", &data_dir.to_string_lossy(), "stop", "-m", "fast"]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.output();
            }
        }
    }
}

fn build_temp_conn_from_input(input: SaveDbConnInput) -> DbConnection {
    let db_type = input.db_type.trim().to_lowercase();
    let default_port = match db_type.as_str() {
        "postgres" | "postgresql" => 5432,
        "sqlite" => 0,
        _ => 3306,
    };
    let default_user = match db_type.as_str() {
        "postgres" | "postgresql" => "postgres",
        "sqlite" => "",
        _ => "root",
    };
    DbConnection {
        id: input.id.unwrap_or_default(),
        group_id: input.group_id.unwrap_or_default(),
        name: input.name,
        db_type,
        host: input
            .host
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "127.0.0.1".to_string()),
        port: input.port.filter(|p| *p > 0).unwrap_or(default_port),
        username: input
            .username
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_user.to_string()),
        password: input.password.unwrap_or_default(),
        database_name: input.database_name.unwrap_or_default().trim().to_string(),
        ssh_server_id: input.ssh_server_id.unwrap_or_default(),
        admin_tool: input.admin_tool.unwrap_or_else(|| "adminer".to_string()),
        backup_dir: input.backup_dir.unwrap_or_default(),
        created_at: 0,
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_test_connection(
    state: State<'_, Arc<AppState>>,
    input: SaveDbConnInput,
) -> Result<serde_json::Value, String> {
    let conn = build_temp_conn_from_input(input);
    let tools = detect_tools_status(&state.db_manager);
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(&state.db, &conn).await?;
    let start = std::time::Instant::now();

    let result: Result<serde_json::Value, String> = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            let bin = tools
                .mysql_client
                .as_deref()
                .ok_or("mysql client belum terpasang. Install MySQL client/server terlebih dahulu.")?;
            let db_esc = conn.database_name.replace('\'', "''");
            let q = if conn.database_name.is_empty() {
                "SELECT VERSION(), 1;".to_string()
            } else {
                format!(
                    "SELECT VERSION(), (SELECT COUNT(*) FROM information_schema.schemata WHERE schema_name = '{db_esc}');"
                )
            };
            let mut cmd = hidden_cmd(bin);
            cmd.args([
                "-h",
                &eff_host,
                "-P",
                &eff_port.to_string(),
                "-u",
                &conn.username,
                "-N",
                "-B",
                "-e",
                &q,
            ]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            } else {
                let text = String::from_utf8_lossy(&out.stdout);
                let parts: Vec<&str> = text.trim().split('\t').collect();
                let ver = parts.first().copied().unwrap_or("MySQL").trim().to_string();
                let db_exists = parts.get(1).and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0) > 0;
                let latency_ms = start.elapsed().as_millis() as u64;
                let msg = if conn.database_name.is_empty() || db_exists {
                    format!("Koneksi berhasil! ({ver} • {latency_ms}ms)")
                } else {
                    format!(
                        "Terhubung ke {ver} ({latency_ms}ms), tapi database '{}' belum ada. Klik Create DB!",
                        conn.database_name
                    )
                };
                Ok(serde_json::json!({
                    "ok": conn.database_name.is_empty() || db_exists,
                    "server_ok": true,
                    "db_exists": db_exists,
                    "version": ver,
                    "latency_ms": latency_ms,
                    "message": msg,
                }))
            }
        }
        "postgres" | "postgresql" => {
            let bin = tools
                .psql_client
                .as_deref()
                .ok_or("psql client belum terpasang. Install PostgreSQL client/server terlebih dahulu.")?;
            let db_esc = conn.database_name.replace('\'', "''");
            let q = if conn.database_name.is_empty() {
                "SELECT version(), 1;".to_string()
            } else {
                format!(
                    "SELECT version(), (SELECT COUNT(*) FROM pg_database WHERE datname = '{db_esc}');"
                )
            };
            let mut cmd = hidden_cmd(bin);
            cmd.args([
                "-h",
                &eff_host,
                "-p",
                &eff_port.to_string(),
                "-U",
                &conn.username,
                "-d",
                "postgres",
                "-t",
                "-A",
                "-F",
                "|",
                "-c",
                &q,
            ]);
            if !conn.password.is_empty() {
                cmd.env("PGPASSWORD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            } else {
                let text = String::from_utf8_lossy(&out.stdout);
                let parts: Vec<&str> = text.trim().split('|').collect();
                let ver = parts
                    .first()
                    .map(|v| v.split(',').next().unwrap_or(v).trim().to_string())
                    .unwrap_or_else(|| "PostgreSQL".to_string());
                let db_exists = parts.get(1).and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0) > 0;
                let latency_ms = start.elapsed().as_millis() as u64;
                let msg = if conn.database_name.is_empty() || db_exists {
                    format!("Koneksi berhasil! ({ver} • {latency_ms}ms)")
                } else {
                    format!(
                        "Terhubung ke {ver} ({latency_ms}ms), tapi database '{}' belum ada. Klik Create DB!",
                        conn.database_name
                    )
                };
                Ok(serde_json::json!({
                    "ok": conn.database_name.is_empty() || db_exists,
                    "server_ok": true,
                    "db_exists": db_exists,
                    "version": ver,
                    "latency_ms": latency_ms,
                    "message": msg,
                }))
            }
        }
        "sqlite" => {
            if conn.database_name.is_empty() {
                Err("Path file SQLite wajib diisi".to_string())
            } else {
                let p = std::path::PathBuf::from(&conn.database_name);
                let exists = p.is_file();
                let latency_ms = start.elapsed().as_millis() as u64;
                let msg = if exists {
                    format!("File SQLite ditemukan ({latency_ms}ms)")
                } else {
                    format!(
                        "File SQLite '{}' belum ada. Klik Create DB untuk membuatnya!",
                        conn.database_name
                    )
                };
                Ok(serde_json::json!({
                    "ok": exists,
                    "server_ok": true,
                    "db_exists": exists,
                    "version": "SQLite",
                    "latency_ms": latency_ms,
                    "message": msg,
                }))
            }
        }
        other => Err(format!("Engine database tidak didukung: {other}")),
    };

    drop(tunnel_handle);
    result
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn dbm_create_database(
    state: State<'_, Arc<AppState>>,
    input: SaveDbConnInput,
) -> Result<String, String> {
    let conn = build_temp_conn_from_input(input);
    if conn.database_name.is_empty() {
        return Err("Nama database wajib diisi terlebih dahulu.".to_string());
    }
    let tools = detect_tools_status(&state.db_manager);
    let (eff_host, eff_port, tunnel_handle) = maybe_open_ssh_tunnel(&state.db, &conn).await?;

    let result: Result<String, String> = match conn.db_type.as_str() {
        "mysql" | "mariadb" => {
            if conn.database_name.contains('`') || conn.database_name.contains(';') {
                return Err("Nama database mengandung karakter tidak valid.".to_string());
            }
            let bin = tools
                .mysql_client
                .as_deref()
                .ok_or("mysql client belum terpasang. Install MySQL client/server terlebih dahulu.")?;
            let sql = format!(
                "CREATE DATABASE IF NOT EXISTS `{}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;",
                conn.database_name
            );
            let mut cmd = hidden_cmd(bin);
            cmd.args(["-h", &eff_host, "-P", &eff_port.to_string(), "-u", &conn.username, "-e", &sql]);
            if !conn.password.is_empty() {
                cmd.env("MYSQL_PWD", &conn.password);
            }
            let out = cmd.output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            } else {
                Ok(format!("Database MySQL '{}' berhasil dibuat / siap digunakan!", conn.database_name))
            }
        }
        "postgres" | "postgresql" => {
            if conn.database_name.contains('"') || conn.database_name.contains(';') {
                return Err("Nama database mengandung karakter tidak valid.".to_string());
            }
            let bin = tools
                .psql_client
                .as_deref()
                .ok_or("psql client belum terpasang. Install PostgreSQL client/server terlebih dahulu.")?;
            let db_esc = conn.database_name.replace('\'', "''");
            let check_sql = format!("SELECT 1 FROM pg_database WHERE datname = '{db_esc}';");
            let mut chk = hidden_cmd(bin);
            chk.args([
                "-h",
                &eff_host,
                "-p",
                &eff_port.to_string(),
                "-U",
                &conn.username,
                "-d",
                "postgres",
                "-t",
                "-A",
                "-c",
                &check_sql,
            ]);
            if !conn.password.is_empty() {
                chk.env("PGPASSWORD", &conn.password);
            }
            let chk_out = chk.output().map_err(|e| e.to_string())?;
            if !chk_out.status.success() {
                Err(String::from_utf8_lossy(&chk_out.stderr).trim().to_string())
            } else if String::from_utf8_lossy(&chk_out.stdout).trim() == "1" {
                Ok(format!("Database PostgreSQL '{}' sudah ada dan siap digunakan!", conn.database_name))
            } else {
                let create_sql = format!("CREATE DATABASE \"{}\";", conn.database_name);
                let mut cmd = hidden_cmd(bin);
                cmd.args([
                    "-h",
                    &eff_host,
                    "-p",
                    &eff_port.to_string(),
                    "-U",
                    &conn.username,
                    "-d",
                    "postgres",
                    "-c",
                    &create_sql,
                ]);
                if !conn.password.is_empty() {
                    cmd.env("PGPASSWORD", &conn.password);
                }
                let out = cmd.output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
                } else {
                    Ok(format!("Database PostgreSQL '{}' berhasil dibuat!", conn.database_name))
                }
            }
        }
        "sqlite" => {
            let p = std::path::PathBuf::from(&conn.database_name);
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            if !p.exists() {
                std::fs::File::create(&p).map_err(|e| format!("Gagal membuat file SQLite: {e}"))?;
            }
            Ok(format!("Database SQLite '{}' berhasil dibuat!", conn.database_name))
        }
        other => Err(format!("Engine database tidak didukung: {other}")),
    };

    drop(tunnel_handle);
    result
}
