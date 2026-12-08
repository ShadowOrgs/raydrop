use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

#[cfg(feature = "desktop")]
pub type AppRuntime = tauri::AppHandle;
#[cfg(feature = "desktop")]
pub type AppHandle = tauri::AppHandle;
#[cfg(feature = "desktop")]
pub type State<'a, T> = tauri::State<'a, T>;
#[cfg(feature = "desktop")]
pub use tauri::{Emitter, Manager};
#[cfg(feature = "desktop")]
pub use tauri::async_runtime::spawn;

#[cfg(not(feature = "desktop"))]
pub type AppRuntime = HeadlessApp;
#[cfg(not(feature = "desktop"))]
pub type AppHandle = HeadlessApp;
#[cfg(not(feature = "desktop"))]
pub type State<'a, T> = HeadlessState<T>;
#[cfg(not(feature = "desktop"))]
pub use tokio::spawn;

#[cfg(not(feature = "desktop"))]
pub trait Emitter {}
#[cfg(not(feature = "desktop"))]
impl Emitter for HeadlessApp {}

#[cfg(not(feature = "desktop"))]
pub trait Manager {}
#[cfg(not(feature = "desktop"))]
impl Manager for HeadlessApp {}

#[derive(Clone)]
pub struct HeadlessState<T>(Arc<T>);

impl<T> HeadlessState<T> {
    pub fn inner(&self) -> &T {
        &self.0
    }
}

impl<T> Deref for HeadlessState<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone)]
pub struct HeadlessPaths {
    data_dir: PathBuf,
    resource_dir: PathBuf,
}

impl HeadlessPaths {
    pub fn app_data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.data_dir.clone())
    }

    pub fn resource_dir(&self) -> Result<PathBuf, String> {
        Ok(self.resource_dir.clone())
    }
}

#[derive(Clone)]
pub struct HeadlessApp {
    states: Arc<RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>>,
    events_tx: tokio::sync::broadcast::Sender<(String, serde_json::Value)>,
    paths: HeadlessPaths,
}

impl HeadlessApp {
    pub fn new(data_dir: PathBuf, resource_dir: PathBuf) -> Self {
        let (events_tx, _) = tokio::sync::broadcast::channel(512);
        Self {
            states: Arc::new(RwLock::new(HashMap::new())),
            events_tx,
            paths: HeadlessPaths {
                data_dir,
                resource_dir,
            },
        }
    }

    pub fn manage<T: Send + Sync + 'static>(&self, state: T) {
        if let Ok(mut map) = self.states.write() {
            map.insert(TypeId::of::<T>(), Arc::new(state));
        }
    }

    pub fn try_state<T: Send + Sync + 'static>(&self) -> Option<HeadlessState<T>> {
        let map = self.states.read().ok()?;
        let raw = map.get(&TypeId::of::<T>())?.clone();
        let downcasted = Arc::downcast::<T>(raw).ok()?;
        Some(HeadlessState(downcasted))
    }

    pub fn emit<S: serde::Serialize>(&self, event: &str, payload: S) -> Result<(), String> {
        let val = serde_json::to_value(payload).unwrap_or(serde_json::Value::Null);
        let _ = self.events_tx.send((event.to_string(), val));
        Ok(())
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<(String, serde_json::Value)> {
        self.events_tx.subscribe()
    }

    pub fn path(&self) -> &HeadlessPaths {
        &self.paths
    }

    pub fn run_on_main_thread<F>(&self, f: F) -> Result<(), String>
    where
        F: FnOnce() + Send + 'static,
    {
        f();
        Ok(())
    }
}

#[cfg(not(feature = "desktop"))]
pub mod commands_compat {
    use crate::runtime::AppHandle;
    use crate::state::AppState;
    use std::sync::Arc;

    pub fn get_local_mac_address(_local_ip: &str) -> Option<String> {
        None
    }

    pub fn flush_all_pending_outbox(_state: &Arc<AppState>) {}

    pub fn probe_queued_transfer_peers_presence(_state: &Arc<AppState>) {}

    pub fn flush_pending_for_peer(_app: &AppHandle, _state: &Arc<AppState>, _device_id: &str) {}

    pub async fn send_wake_on_lan(
        _mac: String,
        _broadcast_ip: Option<String>,
        _port: Option<u16>,
    ) -> Result<String, String> {
        Ok("WOL skipped in CLI mode".to_string())
    }

    pub async fn send_wake_on_lan_auto_inner(
        _state: &Arc<AppState>,
        _target_device_id: Option<String>,
        _mac_address: String,
        _target_host: Option<String>,
        _port: Option<u16>,
    ) -> Result<String, String> {
        Ok("WOL skipped in CLI mode".to_string())
    }

    pub fn save_peer_avatar_internal(
        _app: &AppHandle,
        _state: &Arc<AppState>,
        _device_id: &str,
        _data_url: &str,
        _hash: Option<&str>,
    ) -> Result<(), String> {
        Ok(())
    }

    pub fn auto_add_contact_from_chat(
        _state: &Arc<AppState>,
        _app: &AppHandle,
        _device_id: &str,
        _alias: Option<&str>,
    ) {
    }

    pub fn request_peer_avatar_internal(_state: &Arc<AppState>, _device_id: &str) {}

    pub fn get_my_avatar_internal() -> Option<String> {
        None
    }

    pub fn send_avatar_update_to_peer(
        _state: &Arc<AppState>,
        _device_id: &str,
        _data_url: &str,
        _hash: &str,
    ) {
    }

    pub fn write_clipboard_content(_content: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn send_transfer_control(
        _state: &Arc<AppState>,
        _session_id: &str,
        _peer_device_id: &str,
        _control_type: &str,
        _reason: Option<&str>,
    ) {
    }
}
