use crate::crypto::identity::DeviceIdentity;
use crate::db::storage::{AppSettings, Database};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    pub file_id: u32,
    pub relative_path: String,
    pub size_bytes: u64,
    pub modified_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingRequestDecision {
    pub accepted: bool,
    pub target_directory: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WanCandidateResponse {
    pub lan_candidates: Vec<String>,
    pub wan_candidate: Option<String>,
    pub peer_ed25519_pubkey: String,
}

pub struct AppState {
    pub db: Arc<Database>,
    pub identity: DeviceIdentity,
    pub settings: Mutex<AppSettings>,
    pub local_ip: String,
    pub listen_port: u16,
    pub wan_reflexive_addr: Mutex<Option<String>>,
    pub signaling_connected: AtomicBool,
    pub signaling_tx: Mutex<Option<mpsc::UnboundedSender<String>>>,
    pub quic_endpoint: Mutex<Option<quinn::Endpoint>>,
    pub mesh_connections: Mutex<HashMap<String, quinn::Connection>>,
    pub relay_streams: Mutex<HashMap<String, mpsc::UnboundedSender<Vec<u8>>>>,
    pub pending_requests: Mutex<HashMap<String, oneshot::Sender<IncomingRequestDecision>>>,
    pub active_cancellations: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub pending_wan_candidates: Mutex<HashMap<String, oneshot::Sender<WanCandidateResponse>>>,
    pub queued_cli_files: Mutex<Vec<String>>,
    pub queued_convert_files: Mutex<Vec<String>>,
    pub active_web_share: Mutex<Option<Arc<AtomicBool>>>,
    pub torrent_manager: Arc<crate::torrent::TorrentManager>,
    pub pending_magnet_link: Mutex<Option<String>>,
    pub http_downloader: Arc<crate::http_downloader::HttpDownloadManager>,
    pub folder_sync_watcher: Arc<crate::folder_sync::FolderSyncManager>,
    pub pending_fs_requests: Mutex<HashMap<String, oneshot::Sender<serde_json::Value>>>,
    pub pending_raybot_remote:
        Mutex<HashMap<String, oneshot::Sender<Result<(String, Vec<crate::ai_agent::RaybotAttachment>), String>>>>,
    #[cfg(feature = "desktop")]
    pub second_screen: Arc<crate::network::second_screen::SecondScreenState>,
    #[cfg(feature = "desktop")]
    pub media_player: Arc<Mutex<crate::media_player::MediaPlayerState>>,
    pub mcp_server: Arc<crate::mcp_server::McpServerManager>,
    pub telegram_bot: Arc<crate::telegram_bot::TelegramBotManager>,
    pub whatsapp_bot: Arc<crate::whatsapp_bot::WhatsAppBotManager>,
    pub llm_bridge: Arc<crate::llm_bridge::LlmBridgeManager>,
    pub ssh_manager: Arc<crate::ssh_manager::SshManager>,
    pub db_manager: Arc<crate::db_manager::DbManagerState>,
    pub devops_share: Arc<crate::devops_share::DevopsShareManager>,
    #[cfg(feature = "desktop")]
    pub android_mirror: Arc<crate::android_mirror::AndroidMirrorState>,
    #[cfg(feature = "desktop")]
    pub ios_mirror: Arc<crate::ios_mirror::IosMirrorState>,
    #[cfg(feature = "desktop")]
    pub soundboard: Arc<crate::soundboard::SoundboardState>,
}

impl AppState {
    pub fn is_discoverable(&self) -> bool {
        #[cfg(all(target_os = "windows", feature = "desktop"))]
        if std::env::args().any(|a| a == "--system-agent")
            && crate::win_service::is_user_desktop_active()
            && !crate::win_service::is_winlogon_desktop_active()
        {
            // Yield signaling/Remote Desktop to the active User Desktop instance
            // unless Windows switches to the Lock/Winlogon secure desktop.
            return false;
        }
        self.settings
            .lock()
            .map(|s| s.discoverable)
            .unwrap_or(false)
    }

    pub fn is_signaling_connected(&self) -> bool {
        self.signaling_connected.load(Ordering::Relaxed)
    }
}

