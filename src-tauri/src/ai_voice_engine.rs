use directories::BaseDirs;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
#[cfg(feature = "desktop")]
use tauri::Emitter;

static SIDECAR_PROC: Mutex<Option<Child>> = Mutex::new(None);
static ACTIVE_MODEL_ID: Mutex<Option<String>> = Mutex::new(None);

struct TtsWorkerState {
    model_id: String,
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: std::io::BufReader<std::process::ChildStdout>,
}
static TTS_WORKER: Mutex<Option<TtsWorkerState>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiVoiceModelEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub category: String,
    pub format: String, // "onnx" | "pth"
    pub license: String,
    pub recommended_pitch: i32,
    pub model_path: String,
    pub index_path: Option<String>,
    pub download_url: Option<String>,
    pub size_mb: Option<u32>,
    pub installed: bool,
    pub is_custom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiVoiceEngineStatus {
    pub gpu_provider: String, // "cuda" | "directml" | "coreml" | "cpu"
    pub gpu_name: String,
    pub runtime_installed: bool,
    pub runtime_dir: String,
    pub models_dir: String,
    pub sidecar_running: bool,
    pub active_model_id: Option<String>,
    pub models: Vec<AiVoiceModelEntry>,
}

fn ai_voice_root() -> PathBuf {
    BaseDirs::new()
        .map(|b| b.data_local_dir().join("raydrop").join("ai-voice"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-ai-voice"))
}

fn models_dir() -> PathBuf {
    ai_voice_root().join("models")
}

fn runtime_dir() -> PathBuf {
    ai_voice_root().join("runtime")
}

fn venv_dir() -> PathBuf {
    runtime_dir().join("venv")
}

fn venv_python_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        venv_dir().join("Scripts").join("python.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        venv_dir().join("bin").join("python")
    }
}

fn local_uv_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        runtime_dir().join("uv").join("uv.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        runtime_dir().join("uv").join("uv")
    }
}

fn emit_setup_progress(
    #[cfg(feature = "desktop")] app: &tauri::AppHandle,
    _step: &str,
) {
    #[cfg(feature = "desktop")]
    let _ = app.emit("ai-voice-setup-progress", _step.to_string());
}

fn cleanup_python_junction_and_find_real(py_dir: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let junction = py_dir.join("cpython-3.10-windows-x86_64-none");
        if let Ok(meta) = std::fs::symlink_metadata(&junction) {
            if meta.file_type().is_symlink() || meta.is_dir() {
                // On Windows, remove_dir removes a junction without deleting its target.
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                    let _ = std::fs::remove_dir(&junction);
                }
            }
        }
    }

    let entries = std::fs::read_dir(py_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("cpython-3.10.") {
            let p = entry.path();
            #[cfg(target_os = "windows")]
            let exe = p.join("python.exe");
            #[cfg(not(target_os = "windows"))]
            let exe = p.join("bin").join("python3");
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

async fn ensure_uv_binary(
    #[cfg(feature = "desktop")] app: &tauri::AppHandle,
) -> Result<PathBuf, String> {
    // Prefer system uv if installed
    let mut sys_check = Command::new("uv");
    sys_check.arg("--version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        sys_check.creation_flags(0x08000000);
    }
    if let Ok(out) = sys_check.output() {
        if out.status.success() {
            return Ok(PathBuf::from("uv"));
        }
    }

    let target_uv = local_uv_path();
    if target_uv.is_file() {
        return Ok(target_uv);
    }

    emit_setup_progress(
        #[cfg(feature = "desktop")]
        app,
        "Mengunduh portable package manager (uv)...",
    );

    #[cfg(target_os = "windows")]
    let url = "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip";
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let url = "https://github.com/astral-sh/uv/releases/latest/download/uv-aarch64-apple-darwin.tar.gz";
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    let url = "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-apple-darwin.tar.gz";
    #[cfg(all(unix, not(target_os = "macos")))]
    let url = "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-unknown-linux-gnu.tar.gz";

    let uv_dir = runtime_dir().join("uv");
    std::fs::create_dir_all(&uv_dir).map_err(|e| e.to_string())?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh uv: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Gagal mengunduh uv: HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Gagal membaca arsip uv: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        let cursor = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor).map_err(|e| e.to_string())?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
            let fname = file.name().to_string();
            if fname.ends_with("uv.exe") {
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut file, &mut buf).map_err(|e| e.to_string())?;
                std::fs::write(&target_uv, buf).map_err(|e| e.to_string())?;
                break;
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let tar_path = uv_dir.join("uv.tar.gz");
        std::fs::write(&tar_path, &bytes).map_err(|e| e.to_string())?;
        let status = Command::new("tar")
            .args([
                "-xzf",
                tar_path.to_string_lossy().as_ref(),
                "-C",
                uv_dir.to_string_lossy().as_ref(),
                "--strip-components=1",
            ])
            .status()
            .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&tar_path);
        if !status.success() {
            return Err("Gagal mengekstrak arsip uv.".to_string());
        }
    }

    if !target_uv.is_file() {
        return Err("uv binary tidak ditemukan setelah ekstraksi.".to_string());
    }
    Ok(target_uv)
}

fn manifest_path() -> PathBuf {
    models_dir().join("models.json")
}

fn detect_gpu_info() -> (String, String) {
    #[cfg(target_os = "macos")]
    {
        return ("coreml".to_string(), "Apple Metal / CoreML".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        if let Ok(out) = Command::new("nvidia-smi")
            .args(["--query-gpu=name", "--format=csv,noheader"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("NVIDIA GPU")
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    return ("cuda".to_string(), name);
                }
            }
        }

        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name) -join '|'",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
                for gpu in raw.split('|') {
                    let g = gpu.trim();
                    let lower = g.to_lowercase();
                    if lower.contains("nvidia") {
                        return ("cuda".to_string(), g.to_string());
                    }
                    if lower.contains("radeon") || lower.contains("amd") || lower.contains("arc") {
                        return ("directml".to_string(), g.to_string());
                    }
                }
                if let Some(first) = raw.split('|').next().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    return ("directml".to_string(), first.to_string());
                }
            }
        }
        ("cpu".to_string(), "CPU Fallback".to_string())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(out) = Command::new("nvidia-smi")
            .args(["--query-gpu=name", "--format=csv,noheader"])
            .output()
        {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !name.is_empty() {
                    return ("cuda".to_string(), name);
                }
            }
        }
        ("cpu".to_string(), "CPU Fallback".to_string())
    }
}

fn load_custom_models() -> Vec<AiVoiceModelEntry> {
    let path = manifest_path();
    if !path.exists() {
        return Vec::new();
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut list: Vec<AiVoiceModelEntry> = serde_json::from_str(&raw).unwrap_or_default();
    for m in &mut list {
        m.installed = Path::new(&m.model_path).exists();
    }
    list
}

fn save_custom_models(models: &[AiVoiceModelEntry]) -> Result<(), String> {
    let dir = models_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(models).map_err(|e| e.to_string())?;
    std::fs::write(manifest_path(), json).map_err(|e| e.to_string())
}

fn curated_open_models() -> Vec<AiVoiceModelEntry> {
    vec![
        AiVoiceModelEntry {
            id: "ai_tsukuyomi_female".to_string(),
            name: "Tsukuyomi-chan (AI Female)".to_string(),
            subtitle: "Suara cewek anime jernih & natural (48kHz RVC)".to_string(),
            category: "female".to_string(),
            format: "pth".to_string(),
            license: "Open Voice (Tsukuyomi-chan)".to_string(),
            recommended_pitch: 7,
            model_path: models_dir().join("tsukuyomi48k.pth").to_string_lossy().to_string(),
            index_path: None,
            download_url: Some("https://huggingface.co/wok000/vcclient_model/resolve/main/rvc/tsukuyomi_contentvec_256/tsukuyomi48k.pth".to_string()),
            size_mb: Some(53),
            installed: models_dir().join("tsukuyomi48k.pth").exists(),
            is_custom: false,
        },
        AiVoiceModelEntry {
            id: "ai_amitaro_female".to_string(),
            name: "Amitaro (AI Cute Female)".to_string(),
            subtitle: "Suara cewek manis & ceria (48kHz RVC)".to_string(),
            category: "female".to_string(),
            format: "pth".to_string(),
            license: "Open Voice (Amitaro)".to_string(),
            recommended_pitch: 8,
            model_path: models_dir().join("amitaro48k.pth").to_string_lossy().to_string(),
            index_path: None,
            download_url: Some("https://huggingface.co/wok000/vcclient_model/resolve/main/rvc/amitaro_contentvec_256/amitaro48k.pth".to_string()),
            size_mb: Some(53),
            installed: models_dir().join("amitaro48k.pth").exists(),
            is_custom: false,
        },
        AiVoiceModelEntry {
            id: "ai_kikoto_mahiro_female".to_string(),
            name: "Kikoto Mahiro (AI Female)".to_string(),
            subtitle: "Suara cewek lembut & halus (48kHz RVC)".to_string(),
            category: "female".to_string(),
            format: "pth".to_string(),
            license: "Open Voice (Kikoto Mahiro)".to_string(),
            recommended_pitch: 7,
            model_path: models_dir().join("kikoto_mahiro48k.pth").to_string_lossy().to_string(),
            index_path: None,
            download_url: Some("https://huggingface.co/wok000/vcclient_model/resolve/main/rvc/kikoto_mahiro_48k_256/kikoto_mahiro.pth".to_string()),
            size_mb: Some(53),
            installed: models_dir().join("kikoto_mahiro48k.pth").exists(),
            is_custom: false,
        },
        AiVoiceModelEntry {
            id: "ai_nanzhu_male".to_string(),
            name: "Nanzhu (AI Male)".to_string(),
            subtitle: "Suara cowok hangat, natural & jelas (RVC v2)".to_string(),
            category: "male".to_string(),
            format: "pth".to_string(),
            license: "Open Voice (Richopera)".to_string(),
            recommended_pitch: -2,
            model_path: models_dir().join("nanzhu_200e_77800s.pth").to_string_lossy().to_string(),
            index_path: None,
            download_url: Some("https://huggingface.co/Richopera/nanpiao-rvc-v2/resolve/main/nanzhu_200e_77800s.pth".to_string()),
            size_mb: Some(53),
            installed: models_dir().join("nanzhu_200e_77800s.pth").exists(),
            is_custom: false,
        },
    ]
}

fn is_sidecar_running() -> bool {
    let Ok(mut guard) = SIDECAR_PROC.lock() else {
        return false;
    };
    if let Some(child) = guard.as_mut() {
        match child.try_wait() {
            Ok(None) => return true,
            _ => {
                *guard = None;
                return false;
            }
        }
    }
    false
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_get_status() -> Result<AiVoiceEngineStatus, String> {
    let (gpu_provider, gpu_name) = detect_gpu_info();
    let r_dir = runtime_dir();
    let m_dir = models_dir();
    let bridge_script = r_dir.join("ai_voice_bridge.py");
    let v_dir = venv_dir();
    let ready_marker = r_dir.join(".runtime_ready").is_file();
    let has_site_pkgs = v_dir.join("Lib").join("site-packages").join("av").is_dir()
        || v_dir.join("lib").join("python3.10").join("site-packages").join("av").is_dir();
    let runtime_installed =
        bridge_script.exists() && venv_python_path().is_file() && (ready_marker || has_site_pkgs);

    let mut models = curated_open_models();
    models.extend(load_custom_models());

    let active_model_id = ACTIVE_MODEL_ID.lock().ok().and_then(|g| g.clone());

    Ok(AiVoiceEngineStatus {
        gpu_provider,
        gpu_name,
        runtime_installed,
        runtime_dir: r_dir.to_string_lossy().to_string(),
        models_dir: m_dir.to_string_lossy().to_string(),
        sidecar_running: is_sidecar_running(),
        active_model_id,
        models,
    })
}

fn write_bridge_script(r_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(r_dir).map_err(|e| e.to_string())?;
    let bridge_script = r_dir.join("ai_voice_bridge.py");
    let script_content = r#"#!/usr/bin/env python3
"""
Raydrop Local AI Voice Bridge (RVC .pth / ONNX Runtime: DirectML / CUDA / CPU).
Captures microphone audio via sounddevice, runs real-time RVC inference, and routes to VB-Audio Virtual Cable.
"""
import argparse
import os
import sys
import time

def find_device(sd, kind, keywords):
    devs = sd.query_devices()
    ch_key = "max_input_channels" if kind == "input" else "max_output_channels"
    for idx, d in enumerate(devs):
        if d.get(ch_key, 0) > 0:
            name = (d.get("name") or "").lower()
            if any(k in name for k in keywords):
                return idx
    return None

def detect_rvc_version(torch, model_path):
    try:
        ckpt = torch.load(model_path, map_location="cpu", weights_only=False)
        ver = ckpt.get("version")
        if ver in ("v1", "v2"):
            return ver
        emb = ckpt.get("weight", {}).get("enc_p.emb_phone.weight")
        if emb is not None and len(emb.shape) == 2 and emb.shape[1] == 768:
            return "v2"
    except Exception:
        pass
    return "v1"

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--provider", default="directml")
    parser.add_argument("--pitch", type=int, default=10)
    parser.add_argument("--filter-radius", type=int, default=5)
    parser.add_argument("--protect", type=float, default=0.45)
    parser.add_argument("--rms-mix", type=float, default=0.15)
    parser.add_argument("--noise-gate", type=float, default=0.022)
    parser.add_argument("--monitor", action="store_true")
    parser.add_argument("--monitor-flag", default="")
    args = parser.parse_args()

    def is_monitor_on():
        if args.monitor_flag:
            try:
                with open(args.monitor_flag, "r", encoding="utf-8") as mf:
                    return mf.read().strip() == "1"
            except Exception:
                pass
        return bool(args.monitor)

    try:
        import numpy as np
        import sounddevice as sd
    except ImportError as e:
        print(f"MISSING_DEP: {e}. Jalankan `pip install sounddevice numpy` atau klik Setup AI Runtime.", file=sys.stderr)
        sys.exit(2)

    ext = os.path.splitext(args.model)[1].lower()
    if ext == ".pth":
        try:
            import torch
            from rvc_python.infer import RVCInference
            from rvc_python.modules.vc.modules import load_hubert
        except ImportError:
            print("MISSING_DEP: Model .pth membutuhkan PyTorch & rvc-python (`pip install rvc-python`).", file=sys.stderr)
            sys.exit(2)

        orig_load = torch.load
        def patched_load(*a, **kw):
            kw.setdefault("weights_only", False)
            d = orig_load(*a, **kw)
            if isinstance(d, dict) and "config" in d and isinstance(d["config"], list) and len(d["config"]) == 19:
                d["config"] = d["config"][:-2] + [d["config"][-1]]
            return d
        torch.load = patched_load

        print("STAGE Memuat model RVC ke GPU...", flush=True)
        device = "cuda:0" if args.provider == "cuda" and torch.cuda.is_available() else "cpu:0"
        ver = detect_rvc_version(torch, args.model)
        rvc = RVCInference(device=device)
        rvc.load_model(args.model, version=ver)
        rvc.set_params(f0up_key=args.pitch, f0method="rmvpe")
        if rvc.vc.hubert_model is None:
            print("STAGE Memuat HuBERT & RMVPE...", flush=True)
            rvc.vc.hubert_model = load_hubert(rvc.vc.config, rvc.vc.lib_dir)

        out_sr = int(rvc.vc.tgt_sr) if getattr(rvc.vc, "tgt_sr", 0) else 48000
        hop_16k = 8000   # 0.50s hop at 16kHz
        ctx_16k = 12000  # 0.75s rolling context at 16kHz
        hop_out = int(out_sr * 0.5)

        # Warmup once so RMVPE + CUDA kernels are ready before live audio
        print("STAGE Warmup kernel GPU...", flush=True)
        try:
            warm = np.zeros(ctx_16k, dtype=np.float32)
            rvc.vc.pipeline.pipeline(
                rvc.vc.hubert_model, rvc.vc.net_g, 0, warm, "", [0, 0, 0],
                args.pitch, "rmvpe", "", 0.0, rvc.vc.if_f0, args.filter_radius,
                rvc.vc.tgt_sr, 0, args.rms_mix, rvc.vc.version, args.protect, ""
            )
        except Exception as e:
            print(f"WARMUP_WARN: {e}", file=sys.stderr, flush=True)

        in_dev = sd.default.device[0]
        out_dev = find_device(sd, "output", ["cable input", "vb-audio", "voicemeeter"])
        mon_dev = sd.default.device[1]
        if mon_dev == out_dev or mon_dev is None:
            # Find real speakers/headphones if default output was set to CABLE Input
            mon_dev = None
            try:
                for idx, d in enumerate(sd.query_devices()):
                    if d.get("max_output_channels", 0) > 0 and idx != out_dev:
                        nm = str(d.get("name", "")).lower()
                        if not any(x in nm for x in ["cable", "vb-audio", "voicemeeter"]):
                            mon_dev = idx
                            break
            except Exception:
                mon_dev = None

        print(f"READY rvc_pth ver={ver} device={device} pitch={args.pitch} sr={out_sr} out={out_dev} mon={mon_dev}", flush=True)

        ctx_buf = np.zeros(ctx_16k, dtype=np.float32)
        silence_out = np.zeros((hop_out, 1), dtype=np.float32)
        fade_len = int(out_sr * 0.02)
        prev_tail = np.zeros(fade_len, dtype=np.float32)
        hp_alpha = 0.958
        hp_prev_in = 0.0
        hp_prev_out = 0.0
        gate_hold = 0

        in_stream = sd.InputStream(samplerate=16000, blocksize=hop_16k, channels=1, dtype="float32", device=in_dev)
        out_stream = sd.OutputStream(samplerate=out_sr, blocksize=hop_out, channels=1, dtype="float32", device=out_dev) if out_dev is not None else None
        mon_stream = None
        if mon_dev is not None:
            try:
                mon_stream = sd.OutputStream(samplerate=out_sr, blocksize=hop_out, channels=1, dtype="float32", device=mon_dev)
            except Exception as me:
                print(f"MON_OPEN_WARN: {me}", file=sys.stderr, flush=True)
                mon_stream = None

        with in_stream:
            if out_stream is not None:
                out_stream.start()
            if mon_stream is not None:
                mon_stream.start()
            try:
                while True:
                    indata, _ = in_stream.read(hop_16k)
                    raw_chunk = indata[:, 0]
                    # 110Hz high-pass to strip room rumble / PC fan / speaker bass
                    hp_chunk = np.empty_like(raw_chunk)
                    x_p = hp_prev_in
                    y_p = hp_prev_out
                    for i in range(len(raw_chunk)):
                        xi = float(raw_chunk[i])
                        yi = hp_alpha * (y_p + xi - x_p)
                        hp_chunk[i] = yi
                        x_p = xi
                        y_p = yi
                    hp_prev_in = x_p
                    hp_prev_out = y_p

                    chunk_peak = float(np.max(np.abs(hp_chunk)))
                    chunk_rms = float(np.sqrt(np.mean(hp_chunk * hp_chunk)))
                    if chunk_peak >= args.noise_gate or chunk_rms >= args.noise_gate * 0.35:
                        gate_hold = 1
                    elif gate_hold > 0:
                        gate_hold -= 1

                    ctx_buf = np.concatenate([ctx_buf[hop_16k:], hp_chunk])
                    if gate_hold <= 0:
                        prev_tail.fill(0.0)
                        if out_stream is not None:
                            out_stream.write(silence_out)
                        if mon_stream is not None:
                            mon_stream.write(silence_out)
                        continue
                    try:
                        audio_in = ctx_buf.copy()
                        in_peak = float(np.abs(audio_in).max())
                        if in_peak > 0.01:
                            # Auto-level mic input so HuBERT/RMVPE receives a strong, clear vocal signal
                            in_gain = min(3.5, 0.78 / in_peak)
                            audio_in = np.clip(audio_in * in_gain, -0.98, 0.98)
                        y = rvc.vc.pipeline.pipeline(
                            rvc.vc.hubert_model, rvc.vc.net_g, 0, audio_in, "", [0, 0, 0],
                            args.pitch, "rmvpe", "", 0.0, rvc.vc.if_f0, args.filter_radius,
                            rvc.vc.tgt_sr, 0, args.rms_mix, rvc.vc.version, args.protect, ""
                        )
                        if y is not None and len(y) > 0:
                            yf = y.astype(np.float32) / 32768.0 if y.dtype == np.int16 else y.astype(np.float32)
                            if len(yf) >= hop_out:
                                out_1d = yf[-hop_out:].copy()
                            else:
                                out_1d = np.pad(yf, (hop_out - len(yf), 0))
                            # Light de-harshing while keeping consonant clarity crisp for Discord
                            if len(out_1d) > 3:
                                out_1d[1:-1] = 0.05 * out_1d[:-2] + 0.90 * out_1d[1:-1] + 0.05 * out_1d[2:]
                            # Output loudness boost + soft limiter so Discord receives clear, full volume
                            out_peak = float(np.abs(out_1d).max())
                            if out_peak > 0.01:
                                out_gain = min(3.8, 0.85 / out_peak)
                                out_1d = np.tanh(out_1d * out_gain * 1.1)
                            if fade_len > 0 and len(out_1d) > fade_len:
                                w = np.linspace(0.0, 1.0, fade_len, dtype=np.float32)
                                out_1d[:fade_len] = prev_tail * (1.0 - w) + out_1d[:fade_len] * w
                                prev_tail = out_1d[-fade_len:].copy()
                            out_chunk = np.clip(out_1d, -0.98, 0.98).reshape(hop_out, 1)
                            if out_stream is not None:
                                out_stream.write(out_chunk)
                            if mon_stream is not None:
                                mon_stream.write(out_chunk if is_monitor_on() else silence_out)
                        else:
                            if out_stream is not None:
                                out_stream.write(silence_out)
                            if mon_stream is not None:
                                mon_stream.write(silence_out)
                    except Exception as e:
                        print(f"INFER_ERR: {e}", file=sys.stderr, flush=True)
                        if out_stream is not None:
                            out_stream.write(silence_out)
                        if mon_stream is not None:
                            mon_stream.write(silence_out)
            finally:
                for st_obj in (out_stream, mon_stream):
                    if st_obj is not None:
                        try:
                            st_obj.stop()
                            st_obj.close()
                        except Exception:
                            pass
    else:
        try:
            import onnxruntime as ort
        except ImportError:
            print("MISSING_DEP: onnxruntime (install onnxruntime-directml atau onnxruntime-gpu)", file=sys.stderr)
            sys.exit(2)
        providers = ["CPUExecutionProvider"]
        avail = ort.get_available_providers()
        if args.provider == "cuda" and "CUDAExecutionProvider" in avail:
            providers = ["CUDAExecutionProvider", "CPUExecutionProvider"]
        elif args.provider == "directml" and "DmlExecutionProvider" in avail:
            providers = ["DmlExecutionProvider", "CPUExecutionProvider"]
        sess = ort.InferenceSession(args.model, providers=providers)
        print(f"READY onnx provider={sess.get_providers()[0]} pitch={args.pitch}", flush=True)
        while True:
            time.sleep(0.5)

if __name__ == "__main__":
    main()
"#;
    std::fs::write(&bridge_script, script_content).map_err(|e| e.to_string())?;
    Ok(bridge_script)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_setup_runtime(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
) -> Result<String, String> {
    let r_dir = runtime_dir();
    let m_dir = models_dir();
    std::fs::create_dir_all(&r_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&m_dir).map_err(|e| e.to_string())?;

    let _ = write_bridge_script(&r_dir)?;

    let (provider, _) = detect_gpu_info();
    let ort_pkg = match provider.as_str() {
        "cuda" => "onnxruntime-gpu",
        "directml" => "onnxruntime-directml",
        _ => "onnxruntime",
    };

    let uv_bin = ensure_uv_binary(
        #[cfg(feature = "desktop")]
        &app,
    )
    .await?;

    let cache_dir = runtime_dir().join("cache");
    if cache_dir.exists() {
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    let apply_uv_env = |c: &mut Command| {
        c.env("UV_PYTHON_INSTALL_DIR", runtime_dir().join("py"));
        c.env("UV_CACHE_DIR", runtime_dir().join("cache"));
        c.env("UV_LINK_MODE", "copy");
        c.env("VIRTUAL_ENV", venv_dir());
    };

    let format_uv_error = |raw: &str| -> String {
        let lower = raw.to_lowercase();
        if lower.contains("os error 112") || lower.contains("not enough space on the disk") {
            return "Disk penuh (os error 112): ruang penyimpanan tidak cukup. Kosongkan ruang disk lalu coba lagi.".to_string();
        }
        let important: Vec<&str> = raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("hint:"))
            .collect();
        if important.is_empty() {
            raw.trim().to_string()
        } else {
            important.into_iter().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ")
        }
    };

    let py_dir = runtime_dir().join("py");
    let real_py_exe = cleanup_python_junction_and_find_real(&py_dir);

    let v_py = venv_python_path();
    let v_cfg = venv_dir().join("pyvenv.cfg");
    if v_cfg.is_file() {
        if let (Some(ref real_exe), Ok(cfg_text)) = (&real_py_exe, std::fs::read_to_string(&v_cfg))
        {
            if cfg_text.contains("cpython-3.10-windows-x86_64-none") {
                if let Some(real_dir_name) = real_exe
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                {
                    let fixed = cfg_text.replace("cpython-3.10-windows-x86_64-none", real_dir_name);
                    let _ = std::fs::write(&v_cfg, fixed);
                }
            }
        }
    }

    let venv_healthy = if v_py.is_file() && v_cfg.is_file() {
        let uv_clone = uv_bin.clone();
        let py_str = v_py.to_string_lossy().to_string();
        tokio::task::spawn_blocking(move || {
            let mut chk = Command::new(&uv_clone);
            chk.args(["pip", "list", "--python", &py_str]);
            apply_uv_env(&mut chk);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                chk.creation_flags(0x08000000);
            }
            chk.output().map(|o| o.status.success()).unwrap_or(false)
        })
        .await
        .unwrap_or(false)
    } else {
        false
    };

    if !venv_healthy {
        emit_setup_progress(
            #[cfg(feature = "desktop")]
            &app,
            "Mengunduh & menyiapkan Python 3.10 terisolasi (tanpa perlu install Python)...",
        );
        let uv_clone = uv_bin.clone();
        let v_dir = venv_dir();
        let py_dir_clone = py_dir.clone();
        let out = tokio::task::spawn_blocking(move || {
            let mut resolved_py = cleanup_python_junction_and_find_real(&py_dir_clone);
            if resolved_py.is_none() {
                let mut py_inst = Command::new(&uv_clone);
                py_inst.args(["python", "install", "3.10", "--no-bin"]);
                apply_uv_env(&mut py_inst);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    py_inst.creation_flags(0x08000000);
                }
                let _ = py_inst.output();
                resolved_py = cleanup_python_junction_and_find_real(&py_dir_clone);
            }

            let py_arg = resolved_py
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "3.10".to_string());

            let mut c = Command::new(&uv_clone);
            c.args([
                "venv",
                "--seed",
                "--clear",
                v_dir.to_string_lossy().as_ref(),
                "--python",
                &py_arg,
                "--link-mode",
                "copy",
            ]);
            apply_uv_env(&mut c);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x08000000);
            }
            c.output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Gagal membuat Python venv: {}", e))?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Gagal menyiapkan Python 3.10: {}", err.trim()));
        }
    }

    let ready_marker = runtime_dir().join(".runtime_ready");
    if ready_marker.exists() {
        let _ = std::fs::remove_file(&ready_marker);
    }

    emit_setup_progress(
        #[cfg(feature = "desktop")]
        &app,
        "Menyiapkan build tools & paket dasar (setuptools, antlr4, omegaconf)...",
    );
    let uv_clone = uv_bin.clone();
    let py_str = v_py.to_string_lossy().to_string();
    let prep_out = tokio::task::spawn_blocking(move || {
        let mut s1 = Command::new(&uv_clone);
        s1.args([
            "pip",
            "install",
            "--no-cache",
            "--python",
            &py_str,
            "--link-mode",
            "copy",
            "pip",
            "setuptools==69.5.1",
            "wheel",
            "pyyaml",
        ]);
        apply_uv_env(&mut s1);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            s1.creation_flags(0x08000000);
        }
        let r1 = s1.output()?;
        if !r1.status.success() {
            return Ok(r1);
        }

        // Use isolated venv's pip for omegaconf==2.0.6 because uv strictly rejects its PyYAML (>=5.1.*) metadata
        let mut s2 = Command::new(&py_str);
        s2.args([
            "-m",
            "pip",
            "install",
            "--no-cache-dir",
            "--no-build-isolation",
            "--no-deps",
            "antlr4-python3-runtime==4.8",
            "omegaconf==2.0.6",
            "hydra-core==1.0.7",
        ]);
        apply_uv_env(&mut s2);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            s2.creation_flags(0x08000000);
        }
        s2.output()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Gagal menyiapkan build tools AI Voice: {}", e))?;

    if !prep_out.status.success() {
        let err = String::from_utf8_lossy(&prep_out.stderr);
        return Err(format!(
            "Gagal menyiapkan paket dasar AI Voice: {}",
            format_uv_error(&err)
        ));
    }

    emit_setup_progress(
        #[cfg(feature = "desktop")]
        &app,
        if provider == "cuda" {
            "Menginstal PyTorch CUDA, PyAV, sounddevice, edge-tts & ONNX Runtime..."
        } else {
            "Menginstal PyAV, sounddevice, numpy, edge-tts & ONNX Runtime..."
        },
    );
    let uv_clone = uv_bin.clone();
    let py_str = v_py.to_string_lossy().to_string();
    let ort_owned = ort_pkg.to_string();
    let is_cuda = provider == "cuda";
    let pkg_out = tokio::task::spawn_blocking(move || {
        let mut c = Command::new(&uv_clone);
        let mut args = vec![
            "pip".to_string(),
            "install".to_string(),
            "--no-cache".to_string(),
            "--python".to_string(),
            py_str,
            "--link-mode".to_string(),
            "copy".to_string(),
        ];
        if is_cuda {
            args.extend([
                "--extra-index-url".to_string(),
                "https://download.pytorch.org/whl/cu121".to_string(),
                "--index-strategy".to_string(),
                "unsafe-best-match".to_string(),
                "torch==2.5.1+cu121".to_string(),
                "torchaudio==2.5.1+cu121".to_string(),
            ]);
        }
        args.extend([
            "sounddevice".to_string(),
            "soundfile".to_string(),
            "av".to_string(),
            "edge-tts".to_string(),
            "faster-whisper".to_string(),
            "numpy==1.23.5".to_string(),
            ort_owned,
        ]);
        c.args(&args);
        apply_uv_env(&mut c);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x08000000);
        }
        c.output()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Gagal menginstal paket AI Voice: {}", e))?;

    if !pkg_out.status.success() {
        let err = String::from_utf8_lossy(&pkg_out.stderr);
        if cache_dir.exists() {
            let _ = std::fs::remove_dir_all(&cache_dir);
        }
        return Err(format!(
            "Gagal menginstal dependensi AI Voice: {}",
            format_uv_error(&err)
        ));
    }

    emit_setup_progress(
        #[cfg(feature = "desktop")]
        &app,
        "Menginstal rvc-python & fairseq...",
    );
    let py_str_rvc = v_py.to_string_lossy().to_string();
    let rvc_out = tokio::task::spawn_blocking(move || {
        let mut c = Command::new(&py_str_rvc);
        let mut args = vec![
            "-m".to_string(),
            "pip".to_string(),
            "install".to_string(),
            "--no-cache-dir".to_string(),
        ];
        #[cfg(target_os = "windows")]
        args.push("https://huggingface.co/Jmica/rvc/resolve/01b388e059df1218a5a7b48b91305b2e06fed030/fairseq-0.12.2-cp310-cp310-win_amd64.whl".to_string());
        args.push("rvc-python".to_string());
        c.args(&args);
        apply_uv_env(&mut c);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x08000000);
        }
        c.output()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Gagal menginstal rvc-python: {}", e))?;

    if cache_dir.exists() {
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    if !rvc_out.status.success() {
        let err = String::from_utf8_lossy(&rvc_out.stderr);
        return Err(format!(
            "Gagal menginstal rvc-python: {}",
            format_uv_error(&err)
        ));
    }

    let py_verify = v_py.to_string_lossy().to_string();
    let verify_out = tokio::task::spawn_blocking(move || {
        let mut c = Command::new(&py_verify);
        c.args([
            "-c",
            "import av, numpy, sounddevice, soundfile, edge_tts, rvc_python",
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x08000000);
        }
        c.output()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Verifikasi runtime gagal: {}", e))?;

    if !verify_out.status.success() {
        let err = String::from_utf8_lossy(&verify_out.stderr);
        return Err(format!("Verifikasi modul AI Voice gagal: {}", err.trim()));
    }

    let _ = std::fs::write(&ready_marker, "ok");

    Ok(format!(
        "AI Voice Runtime siap (Python 3.10 terisolasi + {} + rvc-python + PyAV)!",
        provider.to_uppercase()
    ))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_download_model(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
    model_id: String,
) -> Result<AiVoiceModelEntry, String> {
    let model = curated_open_models()
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| "Model bawaan tidak ditemukan.".to_string())?;

    let url = model
        .download_url
        .clone()
        .ok_or_else(|| "Model ini tidak memiliki URL download otomatis.".to_string())?;

    let m_dir = models_dir();
    std::fs::create_dir_all(&m_dir).map_err(|e| e.to_string())?;

    let dest = PathBuf::from(&model.model_path);
    let tmp = PathBuf::from(format!("{}.tmp", model.model_path));

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh model: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Server mengembalikan HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut last_pct: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Download terputus: {}", e))?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if total_bytes > 0 {
            let pct = (downloaded * 100) / total_bytes;
            if pct != last_pct && (pct % 5 == 0 || pct == 100) {
                last_pct = pct;
                #[cfg(feature = "desktop")]
                let _ = app.emit(
                    "ai-voice-download-progress",
                    serde_json::json!({
                        "model_id": model.id,
                        "downloaded": downloaded,
                        "total": total_bytes,
                        "percent": pct,
                    }),
                );
            }
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&tmp, &dest).map_err(|e| format!("Gagal menyimpan model: {}", e))?;

    let mut updated = model;
    updated.installed = true;
    Ok(updated)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_import_model(
    model_path: String,
    index_path: Option<String>,
    name: String,
    category: Option<String>,
    recommended_pitch: Option<i32>,
) -> Result<AiVoiceModelEntry, String> {
    let src = PathBuf::from(model_path.trim());
    if !src.is_file() {
        return Err("File model (.onnx / .pth) tidak ditemukan.".to_string());
    }
    let ext = src
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext != "onnx" && ext != "pth" {
        return Err("Format model harus .onnx atau .pth".to_string());
    }

    let m_dir = models_dir();
    std::fs::create_dir_all(&m_dir).map_err(|e| e.to_string())?;

    let id = format!(
        "ai_custom_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let file_name = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.onnx");
    let dest_model = m_dir.join(format!("{}_{}", id, file_name));
    std::fs::copy(&src, &dest_model).map_err(|e| format!("Gagal menyalin model: {}", e))?;

    let dest_index = if let Some(idx_str) = index_path.filter(|s| !s.trim().is_empty()) {
        let idx_src = PathBuf::from(idx_str.trim());
        if idx_src.is_file() {
            let idx_name = idx_src
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("model.index");
            let dest_idx = m_dir.join(format!("{}_{}", id, idx_name));
            let _ = std::fs::copy(&idx_src, &dest_idx);
            Some(dest_idx.to_string_lossy().to_string())
        } else {
            None
        }
    } else {
        None
    };

    let entry = AiVoiceModelEntry {
        id,
        name: if name.trim().is_empty() {
            file_name.to_string()
        } else {
            name.trim().to_string()
        },
        subtitle: format!("Imported {} model", ext.to_uppercase()),
        category: category.unwrap_or_else(|| "female".to_string()),
        format: ext,
        license: "User Imported".to_string(),
        recommended_pitch: recommended_pitch.unwrap_or(12),
        model_path: dest_model.to_string_lossy().to_string(),
        index_path: dest_index,
        download_url: None,
        size_mb: None,
        installed: true,
        is_custom: true,
    };

    let mut list = load_custom_models();
    list.push(entry.clone());
    save_custom_models(&list)?;
    Ok(entry)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_delete_model(model_id: String) -> Result<(), String> {
    let mut list = load_custom_models();
    if let Some(pos) = list.iter().position(|m| m.id == model_id) {
        let removed = list.remove(pos);
        let _ = std::fs::remove_file(&removed.model_path);
        if let Some(idx) = removed.index_path {
            let _ = std::fs::remove_file(idx);
        }
        save_custom_models(&list)?;
    }
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_set_monitor(enabled: bool) -> Result<(), String> {
    let r_dir = runtime_dir();
    std::fs::create_dir_all(&r_dir).map_err(|e| e.to_string())?;
    let flag_path = r_dir.join(".monitor_enabled");
    std::fs::write(&flag_path, if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_stop_sidecar() -> Result<(), String> {
    if let Ok(mut guard) = SIDECAR_PROC.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    if let Ok(mut act) = ACTIVE_MODEL_ID.lock() {
        *act = None;
    }
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_start_sidecar(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
    model_id: String,
    pitch_shift: Option<i32>,
    filter_radius: Option<i32>,
    protect: Option<f32>,
    rms_mix: Option<f32>,
    noise_gate: Option<f32>,
    monitor: Option<bool>,
) -> Result<String, String> {
    ai_voice_stop_sidecar().await?;

    let mut all = curated_open_models();
    all.extend(load_custom_models());
    let model = all
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| "Model AI Voice tidak ditemukan.".to_string())?;

    if !Path::new(&model.model_path).exists() {
        return Err(format!(
            "File model belum tersedia di {}. Silakan download atau import file .onnx/.pth terlebih dahulu.",
            model.model_path
        ));
    }

    let r_dir = runtime_dir();
    let bridge_script = write_bridge_script(&r_dir)?;
    let v_py = venv_python_path();
    if !v_py.is_file() {
        ai_voice_setup_runtime(
            #[cfg(feature = "desktop")]
            app.clone(),
        )
        .await?;
    }

    let (provider, _) = detect_gpu_info();
    let pitch = pitch_shift.unwrap_or(model.recommended_pitch);
    let f_rad = filter_radius.unwrap_or(5).clamp(1, 7);
    let prot = protect.unwrap_or(0.45).clamp(0.0, 0.5);
    let rms = rms_mix.unwrap_or(0.15).clamp(0.0, 1.0);
    let gate = noise_gate.unwrap_or(0.022).clamp(0.003, 0.12);

    let python_exe = if v_py.is_file() {
        v_py.to_string_lossy().to_string()
    } else {
        "python".to_string()
    };

    let monitor_flag_path = r_dir.join(".monitor_enabled");
    let _ = std::fs::write(
        &monitor_flag_path,
        if monitor.unwrap_or(false) { "1" } else { "0" },
    );

    let mut cmd = Command::new(&python_exe);
    cmd.current_dir(&r_dir);
    let mut args = vec![
        bridge_script.to_string_lossy().to_string(),
        "--model".to_string(),
        model.model_path.clone(),
        "--provider".to_string(),
        provider.clone(),
        "--pitch".to_string(),
        pitch.to_string(),
        "--filter-radius".to_string(),
        f_rad.to_string(),
        "--protect".to_string(),
        format!("{:.2}", prot),
        "--rms-mix".to_string(),
        format!("{:.2}", rms),
        "--noise-gate".to_string(),
        format!("{:.4}", gate),
        "--monitor-flag".to_string(),
        monitor_flag_path.to_string_lossy().to_string(),
    ];
    if monitor.unwrap_or(false) {
        args.push("--monitor".to_string());
    }
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    emit_setup_progress(
        #[cfg(feature = "desktop")]
        &app,
        &format!("Memulai AI Voice Engine ({})...", model.name),
    );

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan Python AI Voice Bridge (pastikan Python terinstall): {}", e))?;

    let stdout_opt = child.stdout.take();
    #[cfg(feature = "desktop")]
    let app_clone = app.clone();
    let ready_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        use std::io::{BufRead, BufReader};
        if let Some(stdout) = stdout_opt {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let start = std::time::Instant::now();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("EOF".to_string());
                }
                let trimmed = line.trim();
                if let Some(stage) = trimmed.strip_prefix("STAGE ") {
                    emit_setup_progress(
                        #[cfg(feature = "desktop")]
                        &app_clone,
                        stage,
                    );
                } else if trimmed.starts_with("READY ") {
                    // Drain remaining stdout in background so pipe never blocks
                    std::thread::spawn(move || {
                        let mut sink = std::io::sink();
                        let _ = std::io::copy(&mut reader, &mut sink);
                    });
                    return Ok(());
                }
                if start.elapsed() > std::time::Duration::from_secs(90) {
                    return Err("Timeout menunggu model AI Voice siap.".to_string());
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Err(reason) = ready_res {
        if let Ok(Some(status)) = child.try_wait() {
            let mut err_msg = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                use std::io::Read;
                let _ = stderr.read_to_string(&mut err_msg);
            }
            let clean_err = err_msg.trim();
            return Err(if clean_err.is_empty() {
                format!("AI Voice Bridge berhenti (exit code {:?}).", status.code())
            } else {
                clean_err.lines().last().unwrap_or(clean_err).to_string()
            });
        }
        if reason != "EOF" {
            let _ = child.kill();
            return Err(reason);
        }
    }

    if let Ok(mut guard) = SIDECAR_PROC.lock() {
        *guard = Some(child);
    }
    if let Ok(mut act) = ACTIVE_MODEL_ID.lock() {
        *act = Some(model.id);
    }

    Ok(format!("AI Voice Engine aktif ({} • {})", model.name, provider.to_uppercase()))
}

fn write_tts_worker_script(r_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(r_dir).map_err(|e| e.to_string())?;
    let worker_script = r_dir.join("ai_voice_tts_worker.py");
    let script_content = r#"#!/usr/bin/env python3
"""
Raydrop Keep-Warm RVC TTS Worker.
Keeps RVC + HuBERT + RMVPE loaded in GPU/CPU memory and converts TTS audio chunks via stdin/stdout JSON lines.
"""
import argparse
import base64
import io
import json
import sys

def detect_rvc_version(torch, model_path):
    try:
        ckpt = torch.load(model_path, map_location="cpu", weights_only=False)
        ver = ckpt.get("version")
        if ver in ("v1", "v2"):
            return ver
        emb = ckpt.get("weight", {}).get("enc_p.emb_phone.weight")
        if emb is not None and len(emb.shape) == 2 and emb.shape[1] == 768:
            return "v2"
    except Exception:
        pass
    return "v1"

def decode_audio_16k(av, np, raw_bytes):
    buf = io.BytesIO(raw_bytes)
    container = av.open(buf)
    resampler = av.AudioResampler(format="flt", layout="mono", rate=16000)
    chunks = []
    for packet in container.demux(audio=0):
        for frame in packet.decode():
            for rf in resampler.resample(frame):
                chunks.append(rf.to_ndarray().reshape(-1))
    for rf in resampler.resample(None):
        chunks.append(rf.to_ndarray().reshape(-1))
    if not chunks:
        return np.zeros(0, dtype=np.float32)
    return np.concatenate(chunks).astype(np.float32)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--provider", default="directml")
    args = parser.parse_args()

    import av
    import numpy as np
    import soundfile as sf
    import torch
    from rvc_python.infer import RVCInference
    from rvc_python.modules.vc.modules import load_hubert

    orig_load = torch.load
    def patched_load(*a, **kw):
        kw.setdefault("weights_only", False)
        d = orig_load(*a, **kw)
        if isinstance(d, dict) and "config" in d and isinstance(d["config"], list) and len(d["config"]) == 19:
            d["config"] = d["config"][:-2] + [d["config"][-1]]
        return d
    torch.load = patched_load

    device = "cuda:0" if args.provider == "cuda" and torch.cuda.is_available() else "cpu:0"
    ver = detect_rvc_version(torch, args.model)
    rvc = RVCInference(device=device)
    rvc.load_model(args.model, version=ver)
    rvc.set_params(f0up_key=0, f0method="rmvpe")
    if rvc.vc.hubert_model is None:
        rvc.vc.hubert_model = load_hubert(rvc.vc.config, rvc.vc.lib_dir)

    out_sr = int(rvc.vc.tgt_sr) if getattr(rvc.vc, "tgt_sr", 0) else 48000

    # Warmup RMVPE + CUDA kernels once
    try:
        warm = np.zeros(8000, dtype=np.float32)
        rvc.vc.pipeline.pipeline(
            rvc.vc.hubert_model, rvc.vc.net_g, 0, warm, "", [0, 0, 0],
            0, "rmvpe", "", 0.0, rvc.vc.if_f0, 5,
            out_sr, 0, 0.15, rvc.vc.version, 0.45, ""
        )
    except Exception:
        pass

    print(f"READY ver={ver} device={device} sr={out_sr}", flush=True)

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            raw = base64.b64decode(req["audio_b64"])
            pitch = int(req.get("pitch", 0))
            filter_radius = int(req.get("filter_radius", 5))
            protect = float(req.get("protect", 0.45))
            rms_mix = float(req.get("rms_mix", 0.15))

            audio = decode_audio_16k(av, np, raw)
            if len(audio) == 0:
                print(json.dumps({"ok": False, "error": "Empty audio"}), flush=True)
                continue
            peak = float(np.abs(audio).max()) / 0.95
            if peak > 1.0:
                audio = audio / peak

            y = rvc.vc.pipeline.pipeline(
                rvc.vc.hubert_model, rvc.vc.net_g, 0, audio, "", [0, 0, 0],
                pitch, "rmvpe", "", 0.0, rvc.vc.if_f0, filter_radius,
                out_sr, 0, rms_mix, rvc.vc.version, protect, ""
            )
            yf = y.astype(np.float32) / 32768.0 if y.dtype == np.int16 else y.astype(np.float32)
            if len(yf) > 3:
                yf[1:-1] = 0.12 * yf[:-2] + 0.76 * yf[1:-1] + 0.12 * yf[2:]
            out_buf = io.BytesIO()
            sf.write(out_buf, np.clip(yf, -1.0, 1.0), out_sr, format="WAV", subtype="PCM_16")
            out_b64 = base64.b64encode(out_buf.getvalue()).decode("ascii")
            print(json.dumps({"ok": True, "audio_b64": out_b64}), flush=True)
        except Exception as e:
            print(json.dumps({"ok": False, "error": str(e)}), flush=True)

if __name__ == "__main__":
    main()
"#;
    std::fs::write(&worker_script, script_content).map_err(|e| e.to_string())?;
    Ok(worker_script)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_tts_stop() -> Result<(), String> {
    if let Ok(mut guard) = TTS_WORKER.lock() {
        if let Some(mut w) = guard.take() {
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
    }
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_tts_warmup(model_id: String) -> Result<String, String> {
    // Fast check if already warm with this model
    {
        if let Ok(mut guard) = TTS_WORKER.lock() {
            if let Some(w) = guard.as_mut() {
                if w.model_id == model_id {
                    if let Ok(None) = w.child.try_wait() {
                        return Ok("AI Voice TTS worker sudah siap (keep-warm).".to_string());
                    }
                }
                if let Some(mut old) = guard.take() {
                    let _ = old.child.kill();
                    let _ = old.child.wait();
                }
            }
        }
    }

    let mut all = curated_open_models();
    all.extend(load_custom_models());
    let model = all
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| "Model AI Voice tidak ditemukan.".to_string())?;

    if model.format != "pth" {
        return Err("AI Voice TTS hanya mendukung model RVC (.pth).".to_string());
    }
    if !Path::new(&model.model_path).exists() {
        return Err(format!("Model '{}' belum di-download.", model.name));
    }

    let v_py = venv_python_path();
    if !v_py.is_file() {
        return Err("AI Voice Runtime belum disiapkan. Buka Soundboard -> AI Voices -> Setup AI Runtime terlebih dahulu.".to_string());
    }

    let r_dir = runtime_dir();
    let worker_script = write_tts_worker_script(&r_dir)?;
    let (provider, _) = detect_gpu_info();
    let py_exe = v_py.to_string_lossy().to_string();
    let model_path = model.model_path.clone();
    let m_id = model.id.clone();
    let m_name = model.name.clone();

    let worker = tokio::task::spawn_blocking(move || -> Result<TtsWorkerState, String> {
        use std::io::{BufRead, BufReader};
        let mut cmd = Command::new(&py_exe);
        cmd.current_dir(&r_dir)
            .args([
                worker_script.to_string_lossy().as_ref(),
                "--model",
                &model_path,
                "--provider",
                &provider,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Gagal menjalankan TTS AI Worker: {}", e))?;
        let stdin = child.stdin.take().ok_or("No stdin")?;
        let stdout = child.stdout.take().ok_or("No stdout")?;
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let start = std::time::Instant::now();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
            if n == 0 {
                let mut err_msg = String::new();
                if let Some(mut se) = child.stderr.take() {
                    use std::io::Read;
                    let _ = se.read_to_string(&mut err_msg);
                }
                let _ = child.kill();
                return Err(format!(
                    "TTS AI Worker berhenti sebelum siap: {}",
                    err_msg.lines().last().unwrap_or(err_msg.trim())
                ));
            }
            if line.trim().starts_with("READY ") {
                break;
            }
            if start.elapsed() > std::time::Duration::from_secs(90) {
                let _ = child.kill();
                return Err("Timeout warmup TTS AI Worker.".to_string());
            }
        }
        Ok(TtsWorkerState {
            model_id: m_id,
            child,
            stdin,
            stdout: reader,
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut guard) = TTS_WORKER.lock() {
        *guard = Some(worker);
    }
    Ok(format!("AI Voice TTS aktif & siap ({})", m_name))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_tts_convert(
    audio_data_url: String,
    model_id: String,
    pitch_shift: Option<i32>,
) -> Result<String, String> {
    ai_voice_tts_convert_with_params(audio_data_url, model_id, pitch_shift, None, None, None).await
}

pub async fn ai_voice_tts_convert_with_params(
    audio_data_url: String,
    model_id: String,
    pitch_shift: Option<i32>,
    filter_radius: Option<i32>,
    protect: Option<f32>,
    rms_mix: Option<f32>,
) -> Result<String, String> {
    ai_voice_tts_warmup(model_id.clone()).await?;

    let b64_raw = audio_data_url
        .split_once("base64,")
        .map(|(_, b)| b.trim())
        .unwrap_or_else(|| audio_data_url.trim())
        .to_string();

    let pitch = pitch_shift.unwrap_or(0);
    let f_rad = filter_radius.unwrap_or(5).clamp(1, 7);
    let prot = protect.unwrap_or(0.45).clamp(0.05, 0.5);
    let rms = rms_mix.unwrap_or(0.15).clamp(0.0, 1.0);
    let payload = serde_json::json!({
        "audio_b64": b64_raw,
        "pitch": pitch,
        "filter_radius": f_rad,
        "protect": prot,
        "rms_mix": rms,
    })
    .to_string();

    let out_b64 = tokio::task::spawn_blocking(move || -> Result<String, String> {
        use std::io::BufRead;
        let mut guard = TTS_WORKER.lock().map_err(|e| e.to_string())?;
        let w = guard
            .as_mut()
            .ok_or_else(|| "TTS AI Worker tidak aktif.".to_string())?;
        w.stdin
            .write_all(payload.as_bytes())
            .and_then(|_| w.stdin.write_all(b"\n"))
            .and_then(|_| w.stdin.flush())
            .map_err(|e| format!("Gagal mengirim audio ke TTS worker: {}", e))?;

        let mut resp_line = String::new();
        let n = w
            .stdout
            .read_line(&mut resp_line)
            .map_err(|e| format!("Gagal membaca respon TTS worker: {}", e))?;
        if n == 0 {
            return Err("TTS AI Worker terputus.".to_string());
        }
        let v: serde_json::Value =
            serde_json::from_str(resp_line.trim()).map_err(|e| e.to_string())?;
        if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
            v.get("audio_b64")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| "Respon audio_b64 kosong.".to_string())
        } else {
            Err(v
                .get("error")
                .and_then(|x| x.as_str())
                .unwrap_or("Gagal konversi TTS AI")
                .to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(format!("data:audio/wav;base64,{}", out_b64))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_tts_convert_studio(
    audio_data_url: String,
    model_id: String,
    pitch_shift: Option<i32>,
    filter_radius: Option<i32>,
    protect: Option<f32>,
    rms_mix: Option<f32>,
) -> Result<String, String> {
    ai_voice_tts_convert_with_params(
        audio_data_url,
        model_id,
        pitch_shift,
        filter_radius,
        protect,
        rms_mix,
    )
    .await
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_dub_media_file(
    media_path: String,
    model_id: String,
    pitch_shift: Option<i32>,
    filter_radius: Option<i32>,
    protect: Option<f32>,
    rms_mix: Option<f32>,
) -> Result<String, String> {
    use base64::Engine as _;
    let bytes = std::fs::read(&media_path).map_err(|e| format!("Gagal membaca file media: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    ai_voice_tts_convert_with_params(
        format!("data:application/octet-stream;base64,{}", b64),
        model_id,
        pitch_shift,
        filter_radius,
        protect,
        rms_mix,
    )
    .await
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_transcribe_to_srt(
    state: crate::runtime::State<'_, std::sync::Arc<crate::state::AppState>>,
    media_path: String,
    language: Option<String>,
) -> Result<String, String> {
    let src = PathBuf::from(media_path.trim());
    if !src.is_file() {
        return Err("File audio/video tidak ditemukan.".to_string());
    }
    let v_py = venv_python_path();
    if !v_py.is_file() {
        return Err("AI Voice Runtime belum disiapkan (butuh PyAV untuk ekstrak audio dari video/mp3).".to_string());
    }

    let tmp_wav = std::env::temp_dir().join(format!("raydrop_srt_{}.wav", uuid::Uuid::new_v4().simple()));
    let src_str = src.to_string_lossy().to_string();
    let wav_str = tmp_wav.to_string_lossy().to_string();
    let py_exe = v_py.to_string_lossy().to_string();

    let extract_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let script = r#"import sys, av, numpy as np, soundfile as sf
src, dst = sys.argv[1], sys.argv[2]
c = av.open(src)
r = av.AudioResampler(format='flt', layout='mono', rate=16000)
chunks = []
for pkt in c.demux(audio=0):
    for fr in pkt.decode():
        for rf in r.resample(fr):
            chunks.append(rf.to_ndarray().reshape(-1))
for rf in r.resample(None):
    chunks.append(rf.to_ndarray().reshape(-1))
if not chunks:
    raise RuntimeError('Tidak ada track audio di file ini')
sf.write(dst, np.concatenate(chunks), 16000, format='WAV', subtype='PCM_16')
"#;
        let mut cmd = Command::new(&py_exe);
        cmd.args(["-c", script, &src_str, &wav_str]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd.output().map_err(|e| format!("Gagal menjalankan ekstraktor PyAV: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Gagal ekstrak audio: {}", err.lines().last().unwrap_or(err.trim())));
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Err(e) = extract_res {
        let _ = std::fs::remove_file(&tmp_wav);
        return Err(e);
    }

    let cfg = crate::ai_agent::load_ai_mcp_config(&state.db);
    let res = if !cfg.llm_api_key.trim().is_empty() && !cfg.llm_base_url.trim().is_empty() {
        crate::ai_agent::transcribe_audio_to_srt(
            &cfg,
            tmp_wav.to_string_lossy().as_ref(),
            language.as_deref(),
        )
        .await
    } else {
        let wav_path_off = tmp_wav.to_string_lossy().to_string();
        let py_exe_off = venv_python_path().to_string_lossy().to_string();
        let lang_off = language.unwrap_or_else(|| "auto".to_string());
        let uv_cmd = if local_uv_path().is_file() {
            local_uv_path().to_string_lossy().to_string()
        } else {
            "uv".to_string()
        };
        tokio::task::spawn_blocking(move || -> Result<String, String> {
            // Ensure faster-whisper is installed in isolated venv
            let mut chk = Command::new(&py_exe_off);
            chk.args(["-c", "import faster_whisper"]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                chk.creation_flags(0x08000000);
            }
            if !chk.output().map(|o| o.status.success()).unwrap_or(false) {
                let mut inst = Command::new(&uv_cmd);
                inst.args([
                    "pip",
                    "install",
                    "--no-cache",
                    "--python",
                    &py_exe_off,
                    "--link-mode",
                    "copy",
                    "faster-whisper",
                ]);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    inst.creation_flags(0x08000000);
                }
                let out = inst.output().map_err(|e| format!("Gagal install faster-whisper: {e}"))?;
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("Gagal install faster-whisper: {}", err.lines().last().unwrap_or(err.trim())));
                }
            }

            let script = r#"import sys
from faster_whisper import WhisperModel
wav_path, lang = sys.argv[1], sys.argv[2]
def fmt_ts(sec):
    ms = int(round(sec * 1000))
    h, rem = divmod(ms, 3600000)
    m, rem = divmod(rem, 60000)
    s, ms = divmod(rem, 1000)
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"
try:
    model = WhisperModel("small", device="auto", compute_type="int8")
except Exception:
    model = WhisperModel("small", device="cpu", compute_type="int8")
kw = {} if lang == "auto" else {"language": lang}
segments, _ = model.transcribe(wav_path, **kw)
lines = []
for i, seg in enumerate(segments, 1):
    lines.append(f"{i}\n{fmt_ts(seg.start)} --> {fmt_ts(seg.end)}\n{seg.text.strip()}\n")
print("\n".join(lines))
"#;
            let mut run = Command::new(&py_exe_off);
            run.args(["-c", script, &wav_path_off, &lang_off]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                run.creation_flags(0x08000000);
            }
            let out = run.output().map_err(|e| format!("Gagal menjalankan faster-whisper: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(format!("Gagal transkripsi offline: {}", err.lines().last().unwrap_or(err.trim())));
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let _ = std::fs::remove_file(&tmp_wav);
    res
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_design_from_prompt(
    state: crate::runtime::State<'_, std::sync::Arc<crate::state::AppState>>,
    prompt: String,
) -> Result<String, String> {
    let cfg = crate::ai_agent::load_ai_mcp_config(&state.db);
    let mut all = curated_open_models();
    all.extend(load_custom_models());
    let summary = all
        .iter()
        .map(|m| format!("- id: {}, name: {}, gender: {}, installed: {}", m.id, m.name, m.category, m.installed))
        .collect::<Vec<_>>()
        .join("\n");
    crate::ai_agent::generate_voice_design_json(&cfg, &prompt, &summary).await
}

pub fn shutdown_all() {
    if let Ok(mut guard) = SIDECAR_PROC.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    if let Ok(mut act) = ACTIVE_MODEL_ID.lock() {
        *act = None;
    }
    if let Ok(mut guard) = TTS_WORKER.lock() {
        if let Some(mut w) = guard.take() {
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_write_binary_file(path: String, data_url: String) -> Result<(), String> {
    use base64::Engine as _;
    let b64 = data_url
        .split_once("base64,")
        .map(|(_, b)| b.trim())
        .unwrap_or_else(|| data_url.trim());
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("Gagal decode file audio: {e}"))?;
    std::fs::write(&path, bytes).map_err(|e| format!("Gagal menulis file: {e}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceGalleryItem {
    pub id: String,
    pub kind: String, // "tts" | "podcast" | "dubbing" | "srt"
    pub title: String,
    pub profile_name: String,
    pub file_path: String,
    pub created_at: u64,
}

fn gallery_dir() -> PathBuf {
    ai_voice_root().join("gallery")
}

fn gallery_manifest_path() -> PathBuf {
    gallery_dir().join("gallery.json")
}

fn load_gallery_items() -> Vec<VoiceGalleryItem> {
    let p = gallery_manifest_path();
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return Vec::new();
    };
    let mut list: Vec<VoiceGalleryItem> = serde_json::from_str(&raw).unwrap_or_default();
    list.retain(|item| Path::new(&item.file_path).is_file());
    list
}

fn save_gallery_items(items: &[VoiceGalleryItem]) -> Result<(), String> {
    let dir = gallery_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    std::fs::write(gallery_manifest_path(), json).map_err(|e| e.to_string())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_gallery_list() -> Result<Vec<VoiceGalleryItem>, String> {
    Ok(load_gallery_items())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_gallery_save(
    kind: String,
    title: String,
    profile_name: String,
    content_or_data_url: String,
) -> Result<VoiceGalleryItem, String> {
    use base64::Engine as _;
    let dir = gallery_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let id = format!("vg_{}", now_ms);
    let is_srt = kind.eq_ignore_ascii_case("srt");
    let ext = if is_srt { "srt" } else { "wav" };
    let file_path = dir.join(format!("{}_{}.{}", kind, now_ms, ext));

    if is_srt {
        std::fs::write(&file_path, content_or_data_url.as_bytes()).map_err(|e| e.to_string())?;
    } else {
        let b64 = content_or_data_url
            .split_once("base64,")
            .map(|(_, b)| b.trim())
            .unwrap_or_else(|| content_or_data_url.trim());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("Gagal decode audio gallery: {e}"))?;
        std::fs::write(&file_path, bytes).map_err(|e| e.to_string())?;
    }

    let item = VoiceGalleryItem {
        id,
        kind,
        title: if title.trim().is_empty() {
            format!("Voice Output {}", now_ms)
        } else {
            title.trim().chars().take(80).collect()
        },
        profile_name,
        file_path: file_path.to_string_lossy().to_string(),
        created_at: now_ms,
    };

    let mut list = load_gallery_items();
    list.insert(0, item.clone());
    if list.len() > 100 {
        for removed in list.drain(100..) {
            let _ = std::fs::remove_file(removed.file_path);
        }
    }
    save_gallery_items(&list)?;
    Ok(item)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_gallery_delete(id: String) -> Result<(), String> {
    let mut list = load_gallery_items();
    if let Some(pos) = list.iter().position(|x| x.id == id) {
        let removed = list.remove(pos);
        let _ = std::fs::remove_file(removed.file_path);
        save_gallery_items(&list)?;
    }
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn ai_voice_gallery_read_data_url(file_path: String) -> Result<String, String> {
    use base64::Engine as _;
    let p = Path::new(&file_path);
    if !p.is_file() {
        return Err("File gallery tidak ditemukan.".to_string());
    }
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "srt" || ext == "json" {
        return std::fs::read_to_string(p).map_err(|e| e.to_string());
    }
    let mime = match ext.as_str() {
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        _ => "audio/wav",
    };
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", mime, b64))
}
