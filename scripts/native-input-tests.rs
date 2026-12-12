// Standalone harness for the production Windows input worker. Avoids loading
// the full Tauri app's DLL graph; service installation is never invoked.
// rustc --edition=2021 --test scripts/native-input-tests.rs -o artifacts/native-input-tests.exe
extern crate self as tracing;

#[macro_export]
macro_rules! warn {
    ($($args:tt)*) => { eprintln!($($args)*) };
}

mod db {
    pub mod storage {
        pub fn resolve_app_data_dir() -> Result<std::path::PathBuf, String> {
            Err("Service operations are disabled in the input-worker harness".into())
        }
    }
}

#[allow(dead_code)]
#[path = "../src-tauri/src/win_service.rs"]
mod win_service;

#[path = "../src-tauri/src/remote_mouse_packet.rs"]
mod remote_mouse_packet;

#[path = "native-input-delivery.rs"]
mod native_delivery;
