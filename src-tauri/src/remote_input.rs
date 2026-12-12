#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::remote_portable as portable;
// Raydrop Remote Desktop Input Simulation Engine
// Provides native low-overhead mouse and keyboard injection for remote control.

use std::sync::Mutex;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub device_name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ExtendPlatformInfo {
    pub platform: String,
    pub session_type: String,
    pub has_xrandr: bool,
    pub has_nvidia: bool,
    pub virtual_active: bool,
    pub virtual_output: Option<String>,
}

static TARGET_MONITOR_BOUNDS: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);

/// Send mouse transitions as one native batch. Unlike mouse_event, SendInput
/// reports rejected injection (for example, an elevated foreground window).
#[cfg(target_os = "windows")]
unsafe fn send_mouse_inputs(flags: &[u32], data: u32) -> Result<(), String> {
    let packets: Vec<_> = flags.iter().map(|&flags| crate::remote_mouse_packet::MousePacket { x: 0, y: 0, flags, data }).collect();
    send_mouse_packets(&packets)
}

#[cfg(target_os = "windows")]
unsafe fn send_mouse_packets(packets: &[crate::remote_mouse_packet::MousePacket]) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT};
    let inputs: Vec<INPUT> = packets.iter().map(|p| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: p.x, dy: p.y, mouseData: p.data,
            dwFlags: p.flags, time: 0, dwExtraInfo: 0 } },
    }).collect();
    windows_sys::Win32::Foundation::SetLastError(0);
    let sent = SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    if sent != inputs.len() as u32 {
        let error = std::io::Error::last_os_error();
        let context = crate::win_service::input_desktop_diagnostics();
        tracing::warn!(sent, expected = inputs.len(), %error, %context, "Native mouse injection rejected");
        return Err(format!("SendInput accepted {sent}/{} mouse events; OS code {:?}; {context}. Windows may block input across integrity levels or a desktop transition.", inputs.len(), error.raw_os_error()));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
unsafe fn absolute_mouse_packet(bounds: (i32, i32, i32, i32), x: f32, y: f32) -> Result<crate::remote_mouse_packet::MousePacket, String> {
    let rectangles: Vec<_> = list_monitors().into_iter().map(|m| (m.x, m.y, m.width, m.height)).collect();
    let desktop = crate::remote_mouse_packet::desktop_bounds(&rectangles)?;
    crate::remote_mouse_packet::absolute_move(bounds, desktop, x, y)
}

#[cfg(target_os = "linux")]
static LINUX_VIRTUAL_OUTPUT: Mutex<Option<(String, String)>> = Mutex::new(None);

#[cfg(target_os = "windows")]
mod win_user32 {
    #[repr(C)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    pub struct MONITORINFOEXW {
        pub cb_size: u32,
        pub rc_monitor: RECT,
        pub rc_work: RECT,
        pub dw_flags: u32,
        pub sz_device: [u16; 32],
    }

    pub type MonitorEnumProc = unsafe extern "system" fn(isize, isize, *mut RECT, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        pub fn mouse_event(dw_flags: u32, dx: u32, dy: u32, dw_data: u32, dw_extra_info: usize);
        pub fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
        pub fn MapVirtualKeyA(u_code: u32, u_map_type: u32) -> u32;
        pub fn GetSystemMetrics(n_index: i32) -> i32;
        pub fn LockWorkStation() -> i32;
        pub fn EnumDisplayMonitors(
            hdc: isize,
            lprc_clip: *const RECT,
            lpfn_enum: MonitorEnumProc,
            dw_data: isize,
        ) -> i32;
        pub fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MONITORINFOEXW) -> i32;
        pub fn CreateCursor(
            h_inst: usize,
            x_hot_spot: i32,
            y_hot_spot: i32,
            n_width: i32,
            n_height: i32,
            pv_and_plane: *const u8,
            pv_xor_plane: *const u8,
        ) -> usize;
        pub fn SetSystemCursor(hcur: usize, id: u32) -> i32;
        pub fn SystemParametersInfoA(ui_action: u32, ui_param: u32, pv_param: usize, f_win_ini: u32) -> i32;
        pub fn EnumDisplaySettingsW(
            lpsz_device_name: *const u16,
            i_mode_num: u32,
            lp_dev_mode: *mut DEVMODEW,
        ) -> i32;
        pub fn ChangeDisplaySettingsExW(
            lpsz_device_name: *const u16,
            lp_dev_mode: *mut DEVMODEW,
            hwnd: isize,
            dwflags: u32,
            l_param: *const u8,
        ) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DEVMODEW {
        pub dm_device_name: [u16; 32],
        pub dm_spec_version: u16,
        pub dm_driver_version: u16,
        pub dm_size: u16,
        pub dm_driver_extra: u16,
        pub dm_fields: u32,
        pub dm_union: [u8; 16],
        pub dm_color: i16,
        pub dm_duplex: i16,
        pub dm_y_resolution: i16,
        pub dm_tt_option: i16,
        pub dm_collate: i16,
        pub dm_form_name: [u16; 32],
        pub dm_log_pixels: u16,
        pub dm_bits_per_pel: u32,
        pub dm_pels_width: u32,
        pub dm_pels_height: u32,
        pub dm_display_flags: u32,
        pub dm_display_frequency: u32,
        pub dm_icm_method: u32,
        pub dm_icm_intent: u32,
        pub dm_media_type: u32,
        pub dm_dither_type: u32,
        pub dm_reserved1: u32,
        pub dm_reserved2: u32,
        pub dm_panning_width: u32,
        pub dm_panning_height: u32,
    }

    const _: () = assert!(std::mem::size_of::<DEVMODEW>() == 220);
}

#[cfg(target_os = "windows")]
mod client_kbd_hook {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Emitter};

    const WH_KEYBOARD_LL: i32 = 13;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;
    const WM_QUIT: u32 = 0x0012;
    const LLKHF_ALTDOWN: u32 = 0x20;

    #[repr(C)]
    struct KBDLLHOOKSTRUCT {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    struct MSG {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowsHookExW(id_hook: i32, lpfn: unsafe extern "system" fn(i32, usize, isize) -> isize, hmod: isize, dw_thread_id: u32) -> isize;
        fn UnhookWindowsHookEx(hhk: isize) -> i32;
        fn CallNextHookEx(hhk: isize, n_code: i32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(lp_msg: *mut MSG, hwnd: isize, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
        fn PostThreadMessageW(id_thread: u32, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GetCurrentProcessId() -> u32;
    }

    static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
    static HOOK_APP: OnceLock<Mutex<Option<AppHandle>>> = OnceLock::new();

    unsafe extern "system" fn low_level_keyboard_proc(code: i32, w_param: usize, l_param: isize) -> isize {
        if code >= 0 && l_param != 0 {
            let fg = GetForegroundWindow();
            let mut fg_pid: u32 = 0;
            if fg != 0 {
                GetWindowThreadProcessId(fg, &mut fg_pid);
            }
            if fg_pid != 0 && fg_pid == GetCurrentProcessId() {
                let kb = &*(l_param as *const KBDLLHOOKSTRUCT);
                let is_down = w_param == WM_KEYDOWN || w_param == WM_SYSKEYDOWN;
                let is_up = w_param == WM_KEYUP || w_param == WM_SYSKEYUP;
                if is_down || is_up {
                    let alt_down = (kb.flags & LLKHF_ALTDOWN) != 0;
                    let ctrl_down = GetAsyncKeyState(0x11) < 0;
                    let mapped: Option<(&str, &str)> = match kb.vk_code {
                        0x5B => Some(("Meta", "MetaLeft")),
                        0x5C => Some(("Meta", "MetaRight")),
                        0x09 if alt_down => Some(("Tab", "Tab")),
                        0x1B if alt_down || ctrl_down => Some(("Escape", "Escape")),
                        0x73 if alt_down => Some(("F4", "F4")),
                        0x2C => Some(("PrintScreen", "PrintScreen")),
                        _ => None,
                    };
                    if let Some((k, c)) = mapped {
                        if let Some(app_lock) = HOOK_APP.get() {
                            if let Ok(guard) = app_lock.lock() {
                                if let Some(ref app) = *guard {
                                    let _ = app.emit(
                                        "client_locked_key",
                                        serde_json::json!({
                                            "k": k,
                                            "c": c,
                                            "a": if is_down { "down" } else { "up" },
                                        }),
                                    );
                                }
                            }
                        }
                        return 1;
                    }
                }
            }
        }
        CallNextHookEx(0, code, w_param, l_param)
    }

    pub fn set_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
        let app_store = HOOK_APP.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = app_store.lock() {
            *guard = if enabled { Some(app) } else { None };
        }

        if enabled {
            if HOOK_THREAD_ID.load(Ordering::Acquire) != 0 {
                return Ok(());
            }
            std::thread::spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                HOOK_THREAD_ID.store(tid, Ordering::Release);
                let hhk = SetWindowsHookExW(WH_KEYBOARD_LL, low_level_keyboard_proc, 0, 0);
                if hhk != 0 {
                    let mut msg = std::mem::zeroed::<MSG>();
                    while GetMessageW(&mut msg, 0, 0, 0) > 0 {}
                    UnhookWindowsHookEx(hhk);
                }
                HOOK_THREAD_ID.store(0, Ordering::Release);
            });
        } else {
            let tid = HOOK_THREAD_ID.swap(0, Ordering::AcqRel);
            if tid != 0 {
                unsafe {
                    PostThreadMessageW(tid, WM_QUIT, 0, 0);
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod client_gamebar_guard {
    use std::sync::Mutex;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    static PREV_USE_NEXUS: Mutex<Option<Option<u32>>> = Mutex::new(None);

    pub fn set_suppressed(suppress: bool) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if suppress {
            if let Ok(mut guard) = PREV_USE_NEXUS.lock() {
                if guard.is_none() {
                    let prev_val = hkcu
                        .open_subkey_with_flags("Software\\Microsoft\\GameBar", KEY_READ)
                        .ok()
                        .and_then(|k| k.get_value::<u32, _>("UseNexusForGameBarEnabled").ok());
                    *guard = Some(prev_val);
                }
            }
            if let Ok((key, _)) = hkcu.create_subkey_with_flags("Software\\Microsoft\\GameBar", KEY_WRITE) {
                let _ = key.set_value("UseNexusForGameBarEnabled", &0u32);
            }
        } else {
            restore();
        }
    }

    pub fn restore() {
        if let Ok(mut guard) = PREV_USE_NEXUS.lock() {
            if let Some(prev_opt) = guard.take() {
                if let Ok(key) = hkcu_gamebar_write() {
                    match prev_opt {
                        Some(v) => {
                            let _ = key.set_value("UseNexusForGameBarEnabled", &v);
                        }
                        None => {
                            let _ = key.delete_value("UseNexusForGameBarEnabled");
                        }
                    }
                }
            }
        }
    }

    fn hkcu_gamebar_write() -> std::io::Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Software\\Microsoft\\GameBar", KEY_WRITE)
    }
}

pub fn restore_client_gamebar_setting() {
    #[cfg(target_os = "windows")]
    client_gamebar_guard::restore();
}

pub fn set_client_keyboard_lock(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        client_gamebar_guard::set_suppressed(enabled);
        client_kbd_hook::set_enabled(app, enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn monitor_enum_callback(
    hmonitor: isize,
    _hdc: isize,
    _lprc: *mut win_user32::RECT,
    dw_data: isize,
) -> i32 {
    let list = &mut *(dw_data as *mut Vec<MonitorInfo>);
    let mut info = win_user32::MONITORINFOEXW {
        cb_size: std::mem::size_of::<win_user32::MONITORINFOEXW>() as u32,
        rc_monitor: win_user32::RECT { left: 0, top: 0, right: 0, bottom: 0 },
        rc_work: win_user32::RECT { left: 0, top: 0, right: 0, bottom: 0 },
        dw_flags: 0,
        sz_device: [0u16; 32],
    };
    if win_user32::GetMonitorInfoW(hmonitor, &mut info) != 0 {
        let len = info.sz_device.iter().position(|&c| c == 0).unwrap_or(32);
        let raw_name = String::from_utf16_lossy(&info.sz_device[..len]);
        let idx = list.len();
        let is_primary = (info.dw_flags & 1) != 0;
        let label = if is_primary {
            format!("Display {} (Primary)", idx + 1)
        } else {
            format!("Display {}", idx + 1)
        };
        let clean_dev = raw_name.trim_start_matches("\\\\.\\");
        list.push(MonitorInfo {
            index: idx,
            name: if clean_dev.is_empty() { label } else { format!("{label} ({clean_dev})") },
            device_name: raw_name,
            x: info.rc_monitor.left,
            y: info.rc_monitor.top,
            width: info.rc_monitor.right - info.rc_monitor.left,
            height: info.rc_monitor.bottom - info.rc_monitor.top,
            is_primary,
        });
    }
    1
}

/// Lists all active display monitors on the host
pub fn list_monitors() -> Vec<MonitorInfo> {
    #[cfg(target_os = "windows")]
    {
        let _dpi = crate::win_service::PhysicalDpiGuard::new();
        let mut monitors: Vec<MonitorInfo> = Vec::new();
        unsafe {
            win_user32::EnumDisplayMonitors(
                0,
                std::ptr::null(),
                monitor_enum_callback,
                &mut monitors as *mut Vec<MonitorInfo> as isize,
            );
        }
        if monitors.is_empty() {
            let w = unsafe { win_user32::GetSystemMetrics(0).max(1) } as u32;
            let h = unsafe { win_user32::GetSystemMetrics(1).max(1) } as u32;
            monitors.push(MonitorInfo {
                index: 0,
                name: "Display 1 (Primary)".to_string(),
                device_name: String::new(),
                x: 0,
                y: 0,
                width: w as i32,
                height: h as i32,
                is_primary: true,
            });
        }
        monitors
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::displays().unwrap_or_default().into_iter().enumerate().map(|(index, m)| MonitorInfo {
            index, name: m.name, device_name: m.id,
            x: m.bounds.0, y: m.bounds.1, width: m.bounds.2, height: m.bounds.3, is_primary: m.primary,
        }).collect()
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Vec::new() }

}

#[cfg(target_os = "linux")]
fn parse_xrandr_geometry(token: &str) -> Option<(i32, i32, i32, i32)> {
    // Format: 1920x1080+0+0
    let (wh, xy) = token.split_once('+')?;
    let (w_s, h_s) = wh.split_once('x')?;
    let (x_s, y_s) = xy.split_once('+')?;
    let w = w_s.parse::<i32>().ok()?;
    let h = h_s.parse::<i32>().ok()?;
    let x = x_s.parse::<i32>().ok()?;
    let y = y_s.parse::<i32>().ok()?;
    if w > 0 && h > 0 {
        Some((x, y, w, h))
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn list_xrandr_monitors() -> Vec<MonitorInfo> {
    let Ok(out) = std::process::Command::new("xrandr").arg("--query").output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut monitors = Vec::new();
    for line in text.lines() {
        if !line.contains(" connected") {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let dev = parts[0].to_string();
        let is_primary = parts.iter().any(|&p| p == "primary");
        let geom = parts.iter().find_map(|p| parse_xrandr_geometry(p));
        let Some((x, y, width, height)) = geom else {
            continue;
        };
        let idx = monitors.len();
        let label = if is_primary {
            format!("Display {} (Primary) ({})", idx + 1, dev)
        } else {
            format!("Display {} ({})", idx + 1, dev)
        };
        monitors.push(MonitorInfo {
            index: idx,
            name: label,
            device_name: dev,
            x,
            y,
            width,
            height,
            is_primary,
        });
    }
    monitors
}

#[cfg(target_os = "linux")]
fn generate_linux_modeline(width: u32, height: u32) -> (String, Vec<String>) {
    let mode_name = format!("RAYDROP_{width}x{height}");
    if let Ok(out) = std::process::Command::new("cvt")
        .args([&width.to_string(), &height.to_string(), "60"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(rest) = line.trim().strip_prefix("Modeline ") {
                    let tokens: Vec<String> = rest
                        .split_whitespace()
                        .skip(1)
                        .map(|s| s.to_string())
                        .collect();
                    if tokens.len() >= 9 {
                        return (mode_name, tokens);
                    }
                }
            }
        }
    }
    // Fallback standard 60Hz modeline for 1280x720
    (
        "RAYDROP_1280x720".to_string(),
        vec![
            "74.50", "1280", "1344", "1472", "1664", "720", "723", "728", "748", "-hsync",
            "+vsync",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    )
}

pub fn get_extend_platform_info() -> ExtendPlatformInfo {
    #[cfg(target_os = "windows")]
    {
        ExtendPlatformInfo {
            platform: "windows".to_string(),
            session_type: "win32".to_string(),
            has_xrandr: false,
            has_nvidia: false,
            virtual_active: false,
            virtual_output: None,
        }
    }
    #[cfg(target_os = "macos")]
    {
        ExtendPlatformInfo {
            platform: "macos".to_string(),
            session_type: "quartz".to_string(),
            has_xrandr: false,
            has_nvidia: false,
            virtual_active: false,
            virtual_output: None,
        }
    }
    #[cfg(target_os = "linux")]
    {
        let xdg = std::env::var("XDG_SESSION_TYPE")
            .unwrap_or_default()
            .to_lowercase();
        let has_wayland = std::env::var("WAYLAND_DISPLAY").is_ok();
        let session_type = if xdg == "wayland" || (xdg.is_empty() && has_wayland) {
            "wayland".to_string()
        } else if xdg == "x11" || std::env::var("DISPLAY").is_ok() {
            "x11".to_string()
        } else {
            "unknown".to_string()
        };
        let has_xrandr = std::process::Command::new("xrandr")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let has_nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
        let virtual_output = LINUX_VIRTUAL_OUTPUT
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(o, _)| o.clone()));
        ExtendPlatformInfo {
            platform: "linux".to_string(),
            session_type,
            has_xrandr,
            has_nvidia,
            virtual_active: virtual_output.is_some(),
            virtual_output,
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        ExtendPlatformInfo {
            platform: std::env::consts::OS.to_string(),
            session_type: "mobile".to_string(),
            has_xrandr: false,
            has_nvidia: false,
            virtual_active: false,
            virtual_output: None,
        }
    }
}

pub fn enable_linux_virtual_display(width: u32, height: u32) -> Result<MonitorInfo, String> {
    #[cfg(target_os = "linux")]
    {
        let info = get_extend_platform_info();
        if info.session_type == "wayland" {
            return Err("Wayland session detected. Automatic virtual display requires an X11 (Xorg) session.".to_string());
        }
        if !info.has_xrandr {
            return Err("xrandr is not available on this Linux system.".to_string());
        }

        let out = std::process::Command::new("xrandr")
            .arg("--query")
            .output()
            .map_err(|e| format!("Failed to run xrandr: {e}"))?;
        if !out.status.success() {
            return Err("xrandr --query failed. Ensure an active X11 display is running.".to_string());
        }
        let text = String::from_utf8_lossy(&out.stdout);

        let mut primary_out: Option<String> = None;
        let mut disconnected_out: Option<String> = None;

        for line in text.lines() {
            let first = line.split_whitespace().next().unwrap_or("");
            if line.contains(" connected") && primary_out.is_none() {
                if line.contains(" primary") || primary_out.is_none() {
                    primary_out = Some(first.to_string());
                }
            } else if line.contains(" disconnected") && disconnected_out.is_none() {
                disconnected_out = Some(first.to_string());
            }
        }

        let target_out = disconnected_out.ok_or_else(|| {
            "No unused disconnected display output found in xrandr.".to_string()
        })?;
        let primary = primary_out.ok_or_else(|| "No active primary display found.".to_string())?;

        let (mode_name, mode_args) = generate_linux_modeline(width, height);
        let mut newmode_args = vec![mode_name.clone()];
        newmode_args.extend(mode_args);

        let _ = std::process::Command::new("xrandr")
            .arg("--newmode")
            .args(&newmode_args)
            .output();

        let addmode = std::process::Command::new("xrandr")
            .args(["--addmode", &target_out, &mode_name])
            .output()
            .map_err(|e| format!("Failed to add xrandr mode: {e}"))?;
        if !addmode.status.success() {
            let err_txt = String::from_utf8_lossy(&addmode.stderr);
            if info.has_nvidia {
                return Err("NVIDIA proprietary driver blocked runtime virtual output. Configure a virtual EDID in /etc/X11/xorg.conf.d/ and re-login.".to_string());
            }
            return Err(format!("xrandr --addmode failed: {}", err_txt.trim()));
        }

        let activate = std::process::Command::new("xrandr")
            .args([
                "--output",
                &target_out,
                "--mode",
                &mode_name,
                "--right-of",
                &primary,
            ])
            .output()
            .map_err(|e| format!("Failed to activate virtual output: {e}"))?;
        if !activate.status.success() {
            let err_txt = String::from_utf8_lossy(&activate.stderr);
            return Err(format!("xrandr --output failed: {}", err_txt.trim()));
        }

        if let Ok(mut guard) = LINUX_VIRTUAL_OUTPUT.lock() {
            *guard = Some((target_out.clone(), mode_name));
        }

        let monitors = list_monitors();
        monitors
            .into_iter()
            .find(|m| m.device_name == target_out)
            .ok_or_else(|| "Virtual display enabled, click Refresh to load it.".to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (width, height);
        Err("Linux virtual display is only applicable on Linux X11".to_string())
    }
}

pub fn disable_linux_virtual_display() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let prev = LINUX_VIRTUAL_OUTPUT
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some((out_name, mode_name)) = prev {
            let _ = std::process::Command::new("xrandr")
                .args(["--output", &out_name, "--off"])
                .output();
            let _ = std::process::Command::new("xrandr")
                .args(["--delmode", &out_name, &mode_name])
                .output();
            let _ = std::process::Command::new("xrandr")
                .args(["--rmmode", &mode_name])
                .output();
        }
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

/// Lists supported resolutions `(width, height)` for a given monitor index
pub fn list_monitor_resolutions(monitor_index: i32) -> Vec<(u32, u32)> {
    #[cfg(target_os = "windows")]
    {
        let monitors = list_monitors();
        let Some(mon) = monitors.get(monitor_index.max(0) as usize) else {
            return Vec::new();
        };
        if mon.device_name.is_empty() {
            return Vec::new();
        }

        let dev_w: Vec<u16> = mon.device_name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut modes: Vec<(u32, u32)> = Vec::new();
        let mut mode_num: u32 = 0;

        loop {
            let mut dm: win_user32::DEVMODEW = unsafe { std::mem::zeroed() };
            dm.dm_size = std::mem::size_of::<win_user32::DEVMODEW>() as u16;
            let ok = unsafe { win_user32::EnumDisplaySettingsW(dev_w.as_ptr(), mode_num, &mut dm) };
            if ok == 0 {
                break;
            }
            if dm.dm_pels_width >= 800 && dm.dm_pels_height >= 600 {
                let res = (dm.dm_pels_width, dm.dm_pels_height);
                if !modes.contains(&res) {
                    modes.push(res);
                }
            }
            mode_num += 1;
            if mode_num > 512 {
                break;
            }
        }

        modes.sort_by_key(|&(w, h)| (w as u64) * (h as u64));
        modes
    }
    #[cfg(target_os = "linux")]
    {
        let _ = monitor_index;
        vec![
            (800, 600),
            (1280, 720),
            (1366, 768),
            (1600, 900),
            (1920, 1080),
            (2560, 1440),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = monitor_index;
        Vec::new()
    }
}

/// Upgrades legacy 800x600 virtual display defaults to 1366x768 once per session on Windows
pub fn ensure_default_secondary_resolution() {
    #[cfg(target_os = "windows")]
    {
        static APPLIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if APPLIED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let monitors = list_monitors();
        if monitors.len() <= 1 {
            return;
        }
        for mon in &monitors {
            if !mon.is_primary && mon.width <= 800 && mon.height <= 600 {
                let idx = mon.index as i32;
                let modes = list_monitor_resolutions(idx);
                let target = modes
                    .iter()
                    .find(|&&(w, h)| w == 1366 && h == 768)
                    .or_else(|| modes.iter().find(|&&(w, h)| w == 1360 && h == 768))
                    .copied();
                if let Some((tw, th)) = target {
                    let _ = set_monitor_resolution(idx, tw, th);
                }
            }
        }
    }
}

/// Changes resolution `(width, height)` for a given monitor index
pub fn set_monitor_resolution(monitor_index: i32, width: u32, height: u32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
        const DM_PELSWIDTH: u32 = 0x0008_0000;
        const DM_PELSHEIGHT: u32 = 0x0010_0000;
        const CDS_UPDATEREGISTRY: u32 = 0x0000_0001;
        const CDS_GLOBAL: u32 = 0x0000_0008;
        const DISP_CHANGE_SUCCESSFUL: i32 = 0;
        const DISP_CHANGE_RESTART: i32 = 1;

        let monitors = list_monitors();
        let mon = monitors
            .get(monitor_index.max(0) as usize)
            .ok_or_else(|| "Monitor not found".to_string())?;
        if mon.device_name.is_empty() {
            return Err("Monitor device name unavailable".to_string());
        }

        let dev_w: Vec<u16> = mon.device_name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut dm: win_user32::DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dm_size = std::mem::size_of::<win_user32::DEVMODEW>() as u16;

        let ok = unsafe {
            win_user32::EnumDisplaySettingsW(dev_w.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm)
        };
        if ok == 0 {
            return Err("Failed to read current display settings".to_string());
        }

        dm.dm_pels_width = width;
        dm.dm_pels_height = height;
        dm.dm_fields = DM_PELSWIDTH | DM_PELSHEIGHT;

        let res = unsafe {
            win_user32::ChangeDisplaySettingsExW(
                dev_w.as_ptr(),
                &mut dm,
                0,
                CDS_UPDATEREGISTRY | CDS_GLOBAL,
                std::ptr::null(),
            )
        };
        if res == DISP_CHANGE_SUCCESSFUL || res == DISP_CHANGE_RESTART {
            let _ = set_target_monitor(Some(monitor_index));
            Ok(())
        } else {
            Err(format!("Windows rejected resolution {width}x{height} (code {res})"))
        }
    }
    #[cfg(target_os = "linux")]
    {
        let monitors = list_monitors();
        let mon = monitors
            .get(monitor_index.max(0) as usize)
            .ok_or_else(|| "Monitor not found".to_string())?;
        if mon.device_name.is_empty() {
            return Err("Monitor device name unavailable".to_string());
        }
        let is_virtual = LINUX_VIRTUAL_OUTPUT
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(o, _)| o == &mon.device_name))
            .unwrap_or(false);

        if is_virtual {
            let primary = monitors
                .iter()
                .find(|m| m.is_primary && m.device_name != mon.device_name)
                .map(|m| m.device_name.clone())
                .unwrap_or_default();
            let (mode_name, mode_args) = generate_linux_modeline(width, height);
            let mut newmode_args = vec![mode_name.clone()];
            newmode_args.extend(mode_args);
            let _ = std::process::Command::new("xrandr")
                .arg("--newmode")
                .args(&newmode_args)
                .output();
            let _ = std::process::Command::new("xrandr")
                .args(["--addmode", &mon.device_name, &mode_name])
                .output();
            let mut cmd = std::process::Command::new("xrandr");
            cmd.args(["--output", &mon.device_name, "--mode", &mode_name]);
            if !primary.is_empty() {
                cmd.args(["--right-of", &primary]);
            }
            let res = cmd
                .output()
                .map_err(|e| format!("Failed to change resolution: {e}"))?;
            if !res.status.success() {
                return Err(String::from_utf8_lossy(&res.stderr).trim().to_string());
            }
            if let Ok(mut guard) = LINUX_VIRTUAL_OUTPUT.lock() {
                *guard = Some((mon.device_name.clone(), mode_name));
            }
        } else {
            let mode_str = format!("{width}x{height}");
            let res = std::process::Command::new("xrandr")
                .args(["--output", &mon.device_name, "--mode", &mode_str])
                .output()
                .map_err(|e| format!("Failed to change resolution: {e}"))?;
            if !res.status.success() {
                return Err(String::from_utf8_lossy(&res.stderr).trim().to_string());
            }
        }
        let _ = set_target_monitor(Some(monitor_index));
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (monitor_index, width, height);
        Err("Resolution switching is not supported on this OS".to_string())
    }
}

/// Sets the active target monitor bounds for mouse coordinate mapping (-1 or None = virtual all screens)
pub fn set_target_monitor(monitor_index: Option<i32>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let bounds = match monitor_index {
            None | Some(-1) => {
                let vx = unsafe { win_user32::GetSystemMetrics(76) }; // SM_XVIRTUALSCREEN
                let vy = unsafe { win_user32::GetSystemMetrics(77) }; // SM_YVIRTUALSCREEN
                let vw = unsafe { win_user32::GetSystemMetrics(78) }; // SM_CXVIRTUALSCREEN
                let vh = unsafe { win_user32::GetSystemMetrics(79) }; // SM_CYVIRTUALSCREEN
                if vw > 0 && vh > 0 {
                    Some((vx, vy, vw, vh))
                } else {
                    None
                }
            }
            Some(idx) if idx >= 0 => {
                let monitors = list_monitors();
                monitors
                    .get(idx as usize)
                    .map(|m| (m.x, m.y, m.width, m.height))
            }
            _ => None,
        };
        if let Ok(mut guard) = TARGET_MONITOR_BOUNDS.lock() {
            *guard = bounds;
        }
        crate::remote_capture::set_capture_bounds(bounds);
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let bounds = match monitor_index {
            Some(idx) if idx >= 0 => list_monitors()
                .get(idx as usize)
                .map(|m| (m.x, m.y, m.width, m.height)),
            _ => None,
        };
        if let Ok(mut guard) = TARGET_MONITOR_BOUNDS.lock() {
            *guard = bounds;
        }
        crate::remote_capture::set_capture_bounds(bounds);
        Ok(())
    }
}

/// Retrieves primary display resolution
pub fn get_screen_size() -> (u32, u32) {
    #[cfg(target_os = "windows")]
    {
        let monitors = list_monitors();
        monitors.iter().find(|m| m.is_primary).or(monitors.first())
            .map(|m| (m.width as u32, m.height as u32)).unwrap_or((0, 0))
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    { portable::primary_bounds().map(|(_, _, w, h)| (w as u32, h as u32)).unwrap_or((0, 0)) }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { (0, 0) }
}

#[cfg(target_os = "windows")]
fn move_cursor_in_bounds(
    ox: i32,
    oy: i32,
    screen_w: i32,
    screen_h: i32,
    norm_x: f32,
    norm_y: f32,
) -> Result<(), String> {
    crate::win_service::with_active_input_desktop(move || unsafe {
        let packet = absolute_mouse_packet((ox, oy, screen_w, screen_h), norm_x, norm_y)?;
        send_mouse_packets(&[packet])
    })?

}

/// Moves cursor to normalized coordinates [0.0, 1.0] mapped strictly to a specific monitor index
pub fn simulate_mouse_move_on_monitor(
    monitor_index: i32,
    norm_x: f32,
    norm_y: f32,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let monitors = list_monitors();
        let target_mon = if monitor_index >= 0 {
            monitors.get(monitor_index as usize).or_else(|| monitors.first())
        } else {
            monitors.first()
        };
        let (ox, oy, screen_w, screen_h) = match target_mon {
            Some(m) if m.width > 0 && m.height > 0 => (m.x, m.y, m.width, m.height),
            _ => {
                let (w, h) = get_screen_size();
                (0, 0, w as i32, h as i32)
            }
        };
        move_cursor_in_bounds(ox, oy, screen_w, screen_h, norm_x, norm_y)
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let monitors = portable::displays()?;
        let display = monitors.get(monitor_index.max(0) as usize).ok_or("Invalid display index")?;
        portable::move_absolute(display.bounds, norm_x, norm_y)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Moves cursor to normalized coordinates [0.0, 1.0] mapped to active monitor bounds
pub fn simulate_mouse_move(norm_x: f32, norm_y: f32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let active_bounds = TARGET_MONITOR_BOUNDS.lock().ok().and_then(|g| *g);
        let (ox, oy, screen_w, screen_h) = match active_bounds {
            Some((x, y, w, h)) if w > 0 && h > 0 => (x, y, w, h),
            _ => {
                let (w, h) = get_screen_size();
                (0, 0, w as i32, h as i32)
            }
        };
        move_cursor_in_bounds(ox, oy, screen_w, screen_h, norm_x, norm_y)
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::move_absolute(TARGET_MONITOR_BOUNDS.lock().map_err(|e| e.to_string())?.unwrap_or(portable::primary_bounds()?), norm_x, norm_y)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Moves cursor relatively by `(dx, dy)` pixels (for Game Mode FPS/3D camera look)
pub fn simulate_mouse_move_relative(dx: i32, dy: i32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        crate::win_service::with_active_input_desktop(move || unsafe {
            win_user32::mouse_event(0x0001, dx as u32, dy as u32, 0, 0);
        })
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::move_relative(dx, dy)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

#[cfg(target_os = "windows")]
static VIGEM_TARGET: std::sync::OnceLock<
    std::sync::Mutex<Option<vigem_client::Xbox360Wired<vigem_client::Client>>>,
> = std::sync::OnceLock::new();

#[cfg(target_os = "windows")]
fn try_send_vigem_gamepad(
    buttons: u32,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    lt: f32,
    rt: f32,
) -> bool {
    let lock = VIGEM_TARGET.get_or_init(|| std::sync::Mutex::new(None));
    let Ok(mut guard) = lock.lock() else {
        return false;
    };
    if guard.is_none() {
        if let Ok(client) = vigem_client::Client::connect() {
            let mut target =
                vigem_client::Xbox360Wired::new(client, vigem_client::TargetId::XBOX360_WIRED);
            if target.plugin().is_ok() && target.wait_ready().is_ok() {
                *guard = Some(target);
            }
        }
    }
    let Some(target) = guard.as_mut() else {
        return false;
    };

    let mut xbtn: u16 = 0;
    if (buttons & (1 << 0)) != 0 { xbtn |= vigem_client::XButtons::A; }
    if (buttons & (1 << 1)) != 0 { xbtn |= vigem_client::XButtons::B; }
    if (buttons & (1 << 2)) != 0 { xbtn |= vigem_client::XButtons::X; }
    if (buttons & (1 << 3)) != 0 { xbtn |= vigem_client::XButtons::Y; }
    if (buttons & (1 << 4)) != 0 { xbtn |= vigem_client::XButtons::LB; }
    if (buttons & (1 << 5)) != 0 { xbtn |= vigem_client::XButtons::RB; }
    if (buttons & (1 << 8)) != 0 { xbtn |= vigem_client::XButtons::BACK; }
    if (buttons & (1 << 9)) != 0 { xbtn |= vigem_client::XButtons::START; }
    if (buttons & (1 << 10)) != 0 { xbtn |= vigem_client::XButtons::LTHUMB; }
    if (buttons & (1 << 11)) != 0 { xbtn |= vigem_client::XButtons::RTHUMB; }
    if (buttons & (1 << 12)) != 0 { xbtn |= vigem_client::XButtons::UP; }
    if (buttons & (1 << 13)) != 0 { xbtn |= vigem_client::XButtons::DOWN; }
    if (buttons & (1 << 14)) != 0 { xbtn |= vigem_client::XButtons::LEFT; }
    if (buttons & (1 << 15)) != 0 { xbtn |= vigem_client::XButtons::RIGHT; }
    if (buttons & (1 << 16)) != 0 { xbtn |= vigem_client::XButtons::GUIDE; }

    let l_trig = if (buttons & (1 << 6)) != 0 {
        255u8
    } else {
        (lt.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let r_trig = if (buttons & (1 << 7)) != 0 {
        255u8
    } else {
        (rt.clamp(0.0, 1.0) * 255.0).round() as u8
    };

    let gamepad = vigem_client::XGamepad {
        buttons: vigem_client::XButtons { raw: xbtn },
        left_trigger: l_trig,
        right_trigger: r_trig,
        thumb_lx: (lx.clamp(-1.0, 1.0) * 32767.0).round() as i16,
        thumb_ly: (-ly.clamp(-1.0, 1.0) * 32767.0).round() as i16,
        thumb_rx: (rx.clamp(-1.0, 1.0) * 32767.0).round() as i16,
        thumb_ry: (-ry.clamp(-1.0, 1.0) * 32767.0).round() as i16,
    };

    if target.update(&gamepad).is_err() {
        *guard = None;
        return false;
    }
    true
}

#[tauri::command]
pub fn check_vigem_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        vigem_client::Client::connect().is_ok()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[tauri::command]
pub async fn install_vigem_driver() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let url = "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe";
        let resp = reqwest::get(url)
            .await
            .map_err(|e| format!("Failed to download ViGEmBus driver: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("Download failed: HTTP {}", resp.status()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let exe_path = std::env::temp_dir().join("ViGEmBusSetup.exe");
        std::fs::write(&exe_path, &bytes).map_err(|e| e.to_string())?;
        let escaped = exe_path.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "$p = Start-Process -FilePath '{}' -ArgumentList '/passive','/norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            escaped
        );
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("Failed to run ViGEmBus installer: {}", e))?;
        let _ = std::fs::remove_file(&exe_path);
        if out.status.success() || check_vigem_installed() {
            Ok("ViGEmBus Xbox 360 Virtual Gamepad Driver installed!".to_string())
        } else {
            Err("ViGEmBus installation was cancelled or failed.".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("ViGEmBus is only required on Windows Host.".to_string())
    }
}

/// Maps Gamepad state (from Web Gamepad API) to real Virtual Xbox 360 Controller (ViGEmBus)
/// or falls back to native WASD + Mouse + Gaming keys if ViGEmBus is not installed.
pub fn simulate_gamepad_input(
    buttons: u32,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    lt: f32,
    rt: f32,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if try_send_vigem_gamepad(buttons, lx, ly, rx, ry, lt, rt) {
            return Ok(());
        }
        use std::sync::atomic::{AtomicU32, Ordering};
        static PREV_MASK: AtomicU32 = AtomicU32::new(0);

        // Build virtual bitmask combining digital buttons + analog stick directions + triggers
        let mut cur_mask: u32 = 0;
        let dz = 0.32f32;
        if lx < -dz { cur_mask |= 1 << 0; }  // A
        if lx > dz { cur_mask |= 1 << 1; }   // D
        if ly < -dz { cur_mask |= 1 << 2; }  // W
        if ly > dz { cur_mask |= 1 << 3; }   // S
        if (buttons & (1 << 0)) != 0 { cur_mask |= 1 << 4; }   // A -> Space
        if (buttons & (1 << 1)) != 0 { cur_mask |= 1 << 5; }   // B -> LCtrl
        if (buttons & (1 << 2)) != 0 { cur_mask |= 1 << 6; }   // X -> R
        if (buttons & (1 << 3)) != 0 { cur_mask |= 1 << 7; }   // Y -> E
        if (buttons & (1 << 4)) != 0 { cur_mask |= 1 << 8; }   // LB -> Q
        if (buttons & (1 << 5)) != 0 { cur_mask |= 1 << 9; }   // RB -> F
        if (buttons & (1 << 8)) != 0 { cur_mask |= 1 << 10; }  // Select -> Tab
        if (buttons & (1 << 9)) != 0 { cur_mask |= 1 << 11; }  // Start -> Esc
        if (buttons & (1 << 10)) != 0 { cur_mask |= 1 << 12; } // L3 -> LShift
        if (buttons & (1 << 12)) != 0 { cur_mask |= 1 << 13; } // DPad Up
        if (buttons & (1 << 13)) != 0 { cur_mask |= 1 << 14; } // DPad Down
        if (buttons & (1 << 14)) != 0 { cur_mask |= 1 << 15; } // DPad Left
        if (buttons & (1 << 15)) != 0 { cur_mask |= 1 << 16; } // DPad Right
        if rt > 0.35 || (buttons & (1 << 7)) != 0 { cur_mask |= 1 << 17; } // RT -> LMB
        if lt > 0.35 || (buttons & (1 << 6)) != 0 { cur_mask |= 1 << 18; } // LT -> RMB
        if (buttons & (1 << 16)) != 0 { cur_mask |= 1 << 19; } // Xbox / Guide Button -> Win + G

        let prev_mask = PREV_MASK.load(Ordering::Relaxed);
        let changed = cur_mask ^ prev_mask;

        const KEY_MAP: &[(u32, u8)] = &[
            (1 << 0, 0x41),  // A
            (1 << 1, 0x44),  // D
            (1 << 2, 0x57),  // W
            (1 << 3, 0x53),  // S
            (1 << 4, 0x20),  // Space
            (1 << 5, 0xA2),  // LCtrl
            (1 << 6, 0x52),  // R
            (1 << 7, 0x45),  // E
            (1 << 8, 0x51),  // Q
            (1 << 9, 0x46),  // F
            (1 << 10, 0x09), // Tab
            (1 << 11, 0x1B), // Esc
            (1 << 12, 0xA0), // LShift
            (1 << 13, 0x26), // Up
            (1 << 14, 0x28), // Down
            (1 << 15, 0x25), // Left
            (1 << 16, 0x27), // Right
        ];

        crate::win_service::with_active_input_desktop(move || unsafe {
            for &(bit, vk) in KEY_MAP {
                if (changed & bit) != 0 {
                    let is_down = (cur_mask & bit) != 0;
                    let flags = if is_down { 0 } else { 0x0002 };
                    let scan = win_user32::MapVirtualKeyA(vk as u32, 0) as u8;
                    win_user32::keybd_event(vk, scan, flags, 0);
                }
            }
            if (changed & (1 << 17)) != 0 {
                let flags = if (cur_mask & (1 << 17)) != 0 { 0x0002 } else { 0x0004 }; // LMB down/up
                win_user32::mouse_event(flags, 0, 0, 0, 0);
            }
            if (changed & (1 << 18)) != 0 {
                let flags = if (cur_mask & (1 << 18)) != 0 { 0x0008 } else { 0x0010 }; // RMB down/up
                win_user32::mouse_event(flags, 0, 0, 0, 0);
            }
            if (changed & (1 << 19)) != 0 && (cur_mask & (1 << 19)) != 0 {
                // Trigger Win + G on Host to open Xbox Game Bar
                let scan_win = win_user32::MapVirtualKeyA(0x5B, 0) as u8;
                let scan_g = win_user32::MapVirtualKeyA(0x47, 0) as u8;
                win_user32::keybd_event(0x5B, scan_win, 0, 0);
                win_user32::keybd_event(0x47, scan_g, 0, 0);
                win_user32::keybd_event(0x47, scan_g, 0x0002, 0);
                win_user32::keybd_event(0x5B, scan_win, 0x0002, 0);
            }

            // Right stick smooth camera look
            let r_dz = 0.16f32;
            let mdx = if rx.abs() > r_dz { (rx * 18.0).round() as i32 } else { 0 };
            let mdy = if ry.abs() > r_dz { (ry * 18.0).round() as i32 } else { 0 };
            if mdx != 0 || mdy != 0 {
                win_user32::mouse_event(0x0001, mdx as u32, mdy as u32, 0, 0);
            }
        })?;
        PREV_MASK.store(cur_mask, Ordering::Relaxed);
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (buttons, lx, ly, rx, ry, lt, rt);
        Ok(())
    }
}

/// Resets remote modifiers and mouse buttons on focus loss or disconnect.
/// Keep the command name for compatibility with older viewers.
pub fn release_all_modifiers() -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return portable::reset();
    #[cfg(target_os = "windows")]
    crate::win_service::with_active_input_desktop(|| unsafe {
        let mouse_reset = send_mouse_inputs(&[0x0004, 0x0010, 0x0040], 0);
        // Release VK_MENU (Alt 0x12), VK_CONTROL (0x11), VK_SHIFT (0x10), VK_LWIN (0x5B), VK_RWIN (0x5C)
        win_user32::keybd_event(0x12, 0, 0x0002, 0);
        win_user32::keybd_event(0x11, 0, 0x0002, 0);
        win_user32::keybd_event(0x10, 0, 0x0002, 0);
        win_user32::keybd_event(0x5B, 0, 0x0002, 0);
        win_user32::keybd_event(0x5C, 0, 0x0002, 0);
        mouse_reset
    })??;
    Ok(())
}

/// Sets whether the host system cursor is hidden (transparent) during remote desktop sessions,
/// completely preventing the host cursor from being baked into the screen capture video stream.
pub fn set_host_cursor_hidden(hidden: bool) {
    #[cfg(not(target_os = "windows"))]
    let _ = hidden;
    #[cfg(target_os = "windows")]
    {
        crate::remote_capture::DRAW_HOST_CURSOR.store(!hidden, std::sync::atomic::Ordering::Release);
    }
    #[cfg(target_os = "windows")]
    unsafe {
        if hidden {
            let and_mask = [0xFFu8; 128];
            let xor_mask = [0x00u8; 128];
            // Replace standard system cursors with a transparent 1x1 blank cursor:
            // 32512 = OCR_NORMAL, 32513 = OCR_IBEAM, 32514 = OCR_WAIT, 32515 = OCR_CROSS, 32649 = OCR_HAND
            for id in [32512, 32513, 32514, 32515, 32649] {
                let h_blank = win_user32::CreateCursor(
                    0,
                    0,
                    0,
                    32,
                    32,
                    and_mask.as_ptr(),
                    xor_mask.as_ptr(),
                );
                if h_blank != 0 {
                    let _ = win_user32::SetSystemCursor(h_blank, id);
                }
            }
        } else {
            // Restore default Windows cursor scheme from registry
            win_user32::SystemParametersInfoA(0x0057, 0, 0, 0); // SPI_SETCURSORS
        }
    }
}

/// Simulates mouse button clicks (left, right, middle) and actions (down, up, click)
pub fn simulate_mouse_click(
    button: &str,
    action: &str,
    alt: Option<bool>,
    ctrl: Option<bool>,
    shift: Option<bool>,
    meta: Option<bool>,
) -> Result<(), String> {
    simulate_mouse_click_at(button, action, alt, ctrl, shift, meta, None, None)
}

pub fn simulate_mouse_click_at(button: &str, action: &str, alt: Option<bool>, ctrl: Option<bool>,
    shift: Option<bool>, meta: Option<bool>, norm_x: Option<f32>, norm_y: Option<f32>) -> Result<(), String> {

    #[cfg(target_os = "windows")]
    {
        let action = action.to_lowercase();
        let button = button.to_lowercase();
        let bounds = TARGET_MONITOR_BOUNDS.lock().map_err(|e| e.to_string())?.to_owned()
            .unwrap_or_else(|| { let (w, h) = get_screen_size(); (0, 0, w as i32, h as i32) });
        crate::win_service::with_active_input_desktop(move || unsafe {
            // Synchronize modifier states with client to prevent phantom stuck keys (e.g. Alt + Click opening file properties)
            if alt == Some(false) {
                win_user32::keybd_event(0x12, 0, 0x0002, 0); // Alt up
            }
            if ctrl == Some(false) {
                win_user32::keybd_event(0x11, 0, 0x0002, 0); // Ctrl up
            }
            if shift == Some(false) {
                win_user32::keybd_event(0x10, 0, 0x0002, 0); // Shift up
            }
            if meta == Some(false) {
                win_user32::keybd_event(0x5B, 0, 0x0002, 0); // Win up
            }

            let position = match (norm_x, norm_y) {
                (Some(x), Some(y)) => Some(absolute_mouse_packet(bounds, x, y)),
                (None, None) => None,
                _ => Some(Err("Both pointer coordinates are required".into())),
            };
            let packets = crate::remote_mouse_packet::button_packets(&button, &action, position)?;
            send_mouse_packets(&packets)
        })??;
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let _ = (alt, ctrl, shift, meta);
        if let (Some(x), Some(y)) = (norm_x, norm_y) {
            let movement = simulate_mouse_move(x, y);
            if action != "up" { movement?; }
        }
        portable::button(button, action)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Simulates mouse vertical wheel scrolling
pub fn simulate_mouse_wheel(delta_y: i32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        // Windows wheel delta: 120 per notch, inverted delta from browser
        let win_delta = (delta_y * -1) as u32;
        crate::win_service::with_active_input_desktop(move || unsafe {
            send_mouse_inputs(&[0x0800], win_delta) // MOUSEEVENTF_WHEEL
        })??;
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::wheel(delta_y)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Maps common JavaScript key and code names to Windows Virtual Key codes (VK)
#[cfg(target_os = "windows")]
fn map_key_to_vk(key: &str, code: &str) -> Option<u8> {
    // 1. Check physical code first (immune to layout shifts)
    match code {
        "Backspace" => return Some(0x08),
        "Tab" => return Some(0x09),
        "Enter" | "NumpadEnter" => return Some(0x0D),
        "ShiftLeft" | "ShiftRight" => return Some(0x10),
        "ControlLeft" | "ControlRight" => return Some(0x11),
        "AltLeft" | "AltRight" => return Some(0x12),
        "Pause" => return Some(0x13),
        "CapsLock" => return Some(0x14),
        "Escape" => return Some(0x1B),
        "Space" => return Some(0x20),
        "PageUp" => return Some(0x21),
        "PageDown" => return Some(0x22),
        "End" => return Some(0x23),
        "Home" => return Some(0x24),
        "ArrowLeft" => return Some(0x25),
        "ArrowUp" => return Some(0x26),
        "ArrowRight" => return Some(0x27),
        "ArrowDown" => return Some(0x28),
        "Insert" => return Some(0x2D),
        "Delete" => return Some(0x2E),
        "PrintScreen" => return Some(0x2C),
        "ContextMenu" => return Some(0x5D),
        "ScrollLock" => return Some(0x91),
        "NumLock" => return Some(0x90),
        "MetaLeft" | "OSLeft" => return Some(0x5B),
        "MetaRight" | "OSRight" => return Some(0x5C),
        // OEM Punctuations & Symbols
        "Semicolon" => return Some(0xBA),
        "Equal" => return Some(0xBB),
        "Comma" => return Some(0xBC),
        "Minus" => return Some(0xBD),
        "Period" => return Some(0xBE),
        "Slash" => return Some(0xBF),
        "Backquote" => return Some(0xC0),
        "BracketLeft" => return Some(0xDB),
        "Backslash" => return Some(0xDC),
        "BracketRight" => return Some(0xDD),
        "Quote" => return Some(0xDE),
        // Numpad Keys
        "Numpad0" => return Some(0x60),
        "Numpad1" => return Some(0x61),
        "Numpad2" => return Some(0x62),
        "Numpad3" => return Some(0x63),
        "Numpad4" => return Some(0x64),
        "Numpad5" => return Some(0x65),
        "Numpad6" => return Some(0x66),
        "Numpad7" => return Some(0x67),
        "Numpad8" => return Some(0x68),
        "Numpad9" => return Some(0x69),
        "NumpadMultiply" => return Some(0x6A),
        "NumpadAdd" => return Some(0x6B),
        "NumpadSubtract" => return Some(0x6D),
        "NumpadDecimal" => return Some(0x6E),
        "NumpadDivide" => return Some(0x6F),
        _ => {}
    }

    // Alpha keys: "KeyA" -> 'A'
    if code.starts_with("Key") && code.len() == 4 {
        let ch = code.chars().nth(3).unwrap().to_ascii_uppercase();
        return Some(ch as u8);
    }
    // Number keys: "Digit1" -> '1'
    if code.starts_with("Digit") && code.len() == 6 {
        let ch = code.chars().nth(5).unwrap();
        return Some(ch as u8);
    }
    // Function keys: "F1" .. "F24"
    if code.starts_with('F') && code.len() >= 2 && code.len() <= 3 {
        if let Ok(num) = code[1..].parse::<u8>() {
            if (1..=24).contains(&num) {
                return Some(0x70 + (num - 1));
            }
        }
    }

    // 2. Fallback to key name/character
    match key.to_lowercase().as_str() {
        "backspace" => Some(0x08),
        "tab" => Some(0x09),
        "enter" => Some(0x0D),
        "shift" => Some(0x10),
        "control" | "ctrl" => Some(0x11),
        "alt" => Some(0x12),
        "pause" => Some(0x13),
        "capslock" => Some(0x14),
        "escape" | "esc" => Some(0x1B),
        " " | "space" => Some(0x20),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "arrowleft" => Some(0x25),
        "arrowup" => Some(0x26),
        "arrowright" => Some(0x27),
        "arrowdown" => Some(0x28),
        "insert" => Some(0x2D),
        "delete" => Some(0x2E),
        "printscreen" | "snapshot" | "prtscn" => Some(0x2C),
        "contextmenu" | "apps" => Some(0x5D),
        "scrolllock" => Some(0x91),
        "numlock" => Some(0x90),
        "meta" | "win" | "window" | "os" => Some(0x5B),
        ";" | ":" => Some(0xBA),
        "=" | "+" => Some(0xBB),
        "," | "<" => Some(0xBC),
        "-" | "_" => Some(0xBD),
        "." | ">" => Some(0xBE),
        "/" | "?" => Some(0xBF),
        "`" | "~" => Some(0xC0),
        "[" | "{" => Some(0xDB),
        "\\" | "|" => Some(0xDC),
        "]" | "}" => Some(0xDD),
        "'" | "\"" => Some(0xDE),
        _ => {
            if key.len() == 1 {
                let ch = key.chars().next().unwrap().to_ascii_uppercase();
                if ch.is_ascii_alphanumeric() {
                    return Some(ch as u8);
                }
            }
            None
        }
    }
}

/// Simulates a single keyboard key down, up, or press with scan code and extended key support
pub fn simulate_keyboard_key(key: &str, code: &str, action: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(vk) = map_key_to_vk(key, code) {
            let action = action.to_lowercase();
            crate::win_service::with_active_input_desktop(move || unsafe {
                let scan = (win_user32::MapVirtualKeyA(vk as u32, 0) & 0xFF) as u8;
                let mut flags = 0u32;
                // Extended key flag for navigation and system keys
                if matches!(vk, 0x21..=0x2E | 0x5B | 0x5C | 0x5D | 0x6F) {
                    flags |= 0x0001; // KEYEVENTF_EXTENDEDKEY
                }

                match action.as_str() {
                    "down" => win_user32::keybd_event(vk, scan, flags, 0),
                    "up" => win_user32::keybd_event(vk, scan, flags | 0x0002, 0), // KEYEVENTF_KEYUP
                    "press" => {
                        win_user32::keybd_event(vk, scan, flags, 0);
                        win_user32::keybd_event(vk, scan, flags | 0x0002, 0);
                    }
                    _ => {}
                }
            })?;
            Ok(())
        } else {
            Ok(())
        }
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::key(key, code, action)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Simulates common multi-key desktop shortcuts
pub fn simulate_shortcut(shortcut: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let shortcut = shortcut.to_lowercase();
        if !matches!(
            shortcut.as_str(),
            "win_d"
                | "ctrl_shift_esc"
                | "task_manager"
                | "alt_tab"
                | "win_l"
                | "lock_pc"
                | "paste"
                | "ctrl_v"
                | "copy"
                | "ctrl_c"
                | "select_all"
                | "ctrl_a"
        ) {
            return Err(format!("Unknown shortcut: {shortcut}"));
        }
        crate::win_service::with_active_input_desktop(move || unsafe {
            match shortcut.as_str() {
                // Show Desktop (Win + D)
                "win_d" => {
                    win_user32::keybd_event(0x5B, 0, 0, 0); // Win down
                    win_user32::keybd_event(0x44, 0, 0, 0); // D down
                    win_user32::keybd_event(0x44, 0, 0x0002, 0); // D up
                    win_user32::keybd_event(0x5B, 0, 0x0002, 0); // Win up
                }
                // Open Task Manager (Ctrl + Shift + Esc)
                "ctrl_shift_esc" | "task_manager" => {
                    win_user32::keybd_event(0x11, 0, 0, 0); // Ctrl down
                    win_user32::keybd_event(0x10, 0, 0, 0); // Shift down
                    win_user32::keybd_event(0x1B, 0, 0, 0); // Esc down
                    win_user32::keybd_event(0x1B, 0, 0x0002, 0); // Esc up
                    win_user32::keybd_event(0x10, 0, 0x0002, 0); // Shift up
                    win_user32::keybd_event(0x11, 0, 0x0002, 0); // Ctrl up
                }
                // Alt + Tab
                "alt_tab" => {
                    win_user32::keybd_event(0x12, 0, 0, 0); // Alt down
                    win_user32::keybd_event(0x09, 0, 0, 0); // Tab down
                    win_user32::keybd_event(0x09, 0, 0x0002, 0); // Tab up
                    win_user32::keybd_event(0x12, 0, 0x0002, 0); // Alt up
                }
                // Lock Workstation (Win + L)
                "win_l" | "lock_pc" => {
                    win_user32::LockWorkStation();
                }
                // Paste (Ctrl + V)
                "paste" | "ctrl_v" => {
                    win_user32::keybd_event(0x11, 0, 0, 0); // Ctrl down
                    win_user32::keybd_event(0x56, 0, 0, 0); // V down
                    win_user32::keybd_event(0x56, 0, 0x0002, 0); // V up
                    win_user32::keybd_event(0x11, 0, 0x0002, 0); // Ctrl up
                }
                // Copy (Ctrl + C)
                "copy" | "ctrl_c" => {
                    win_user32::keybd_event(0x11, 0, 0, 0); // Ctrl down
                    win_user32::keybd_event(0x43, 0, 0, 0); // C down
                    win_user32::keybd_event(0x43, 0, 0x0002, 0); // C up
                    win_user32::keybd_event(0x11, 0, 0x0002, 0); // Ctrl up
                }
                // Select All (Ctrl + A)
                "select_all" | "ctrl_a" => {
                    win_user32::keybd_event(0x11, 0, 0, 0); // Ctrl down
                    win_user32::keybd_event(0x41, 0, 0, 0); // A down
                    win_user32::keybd_event(0x41, 0, 0x0002, 0); // A up
                    win_user32::keybd_event(0x11, 0, 0x0002, 0); // Ctrl up
                }
                _ => {}
            }
        })?;
        Ok(())
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        portable::shortcut(shortcut)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    { Err("This device supports remote viewing, not desktop hosting".into()) }

}

/// Executes system power actions on the host machine (lock, sleep, restart, shutdown)
pub fn execute_power_action(action: &str) -> Result<(), String> {
    match action.to_lowercase().as_str() {
        "lock" => {
            #[cfg(target_os = "windows")]
            unsafe {
                win_user32::LockWorkStation();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("pmset").arg("displaysleepnow").spawn();
            }
            #[cfg(target_os = "linux")]
            {
                let _ = std::process::Command::new("loginctl").arg("lock-session").spawn();
            }
            Ok(())
        }
        "sleep" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .spawn()
                    .map_err(|e| format!("Failed to sleep host: {e}"))?;
            }
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("pmset")
                    .arg("sleepnow")
                    .spawn()
                    .map_err(|e| format!("Failed to sleep host: {e}"))?;
            }
            #[cfg(target_os = "linux")]
            {
                std::process::Command::new("systemctl")
                    .arg("suspend")
                    .spawn()
                    .map_err(|e| format!("Failed to sleep host: {e}"))?;
            }
            Ok(())
        }
        "restart" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("shutdown")
                    .args(["/r", "/t", "3", "/c", "Raydrop Remote Restart"])
                    .spawn()
                    .map_err(|e| format!("Failed to restart host: {e}"))?;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                std::process::Command::new("shutdown")
                    .args(["-r", "now"])
                    .spawn()
                    .map_err(|e| format!("Failed to restart host: {e}"))?;
            }
            Ok(())
        }
        "shutdown" => {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new("shutdown")
                    .args(["/s", "/t", "3", "/c", "Raydrop Remote Shutdown"])
                    .spawn()
                    .map_err(|e| format!("Failed to shutdown host: {e}"))?;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                std::process::Command::new("shutdown")
                    .args(["-h", "now"])
                    .spawn()
                    .map_err(|e| format!("Failed to shutdown host: {e}"))?;
            }
            Ok(())
        }
        _ => Err(format!("Unsupported power action: {action}")),
    }
}
