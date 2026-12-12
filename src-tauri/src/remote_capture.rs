//! Native Zero-Prompt Desktop Screen Capture (Windows GDI / StretchBlt)
//! Captures the host desktop silently in the background without triggering browser
//! `getDisplayMedia()` permission popups, enabling true unattended remote access after reboot.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::AppHandle;
#[cfg(target_os = "windows")]
use tauri::Emitter;

static CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAPTURE_GEN: AtomicU64 = AtomicU64::new(0);
static RESET_FRAME_HASH: AtomicBool = AtomicBool::new(false);
pub static DRAW_HOST_CURSOR: AtomicBool = AtomicBool::new(false);
static HOST_CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);
static CAPTURE_BOUNDS: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);

struct ScreenFrame {
    generation: u64,
    sequence: u32,
    jpeg: Vec<u8>,
}

type LatestScreenFrame = tokio::sync::watch::Sender<Option<Arc<ScreenFrame>>>;

fn screen_frames() -> &'static LatestScreenFrame {
    static LATEST: OnceLock<LatestScreenFrame> = OnceLock::new();
    LATEST.get_or_init(|| tokio::sync::watch::channel(None).0)
}

pub async fn next_native_screen_frame(generation: u64, after: u32) -> Vec<u8> {
    let mut frames = screen_frames().subscribe();
    tokio::time::timeout(std::time::Duration::from_millis(900), async {
        loop {
            if !CAPTURE_ACTIVE.load(Ordering::Acquire)
                || CAPTURE_GEN.load(Ordering::Acquire) != generation
            {
                return Vec::new();
            }
            let frame = frames.borrow_and_update().clone();
            if let Some(frame) = frame {
                if frame.generation == generation && frame.sequence > after {
                    let mut packet = Vec::with_capacity(4 + frame.jpeg.len());
                    packet.extend_from_slice(&frame.sequence.to_le_bytes());
                    packet.extend_from_slice(&frame.jpeg);
                    return packet;
                }
            }
            if frames.changed().await.is_err() {
                return Vec::new();
            }
        }
    })
    .await
    .unwrap_or_default()
}

pub fn refresh_native_screen_frame() {
    RESET_FRAME_HASH.store(true, Ordering::Release);
}

pub fn set_capture_bounds(bounds: Option<(i32, i32, i32, i32)>) {
    if let Ok(mut guard) = CAPTURE_BOUNDS.lock() {
        *guard = bounds;
    }
    RESET_FRAME_HASH.store(true, Ordering::Release);
    screen_frames().send_replace(None);
}

pub fn set_host_cursor_transparent(hidden: bool) {
    #[cfg(target_os = "windows")]
    {
        if hidden {
            if HOST_CURSOR_HIDDEN.swap(true, Ordering::AcqRel) {
                return;
            }
            const CURSOR_IDS: [u32; 13] = [
                32512, // OCR_NORMAL
                32513, // OCR_IBEAM
                32514, // OCR_WAIT
                32515, // OCR_CROSS
                32516, // OCR_UP
                32642, // OCR_SIZENWSE
                32643, // OCR_SIZENESW
                32644, // OCR_SIZEWE
                32645, // OCR_SIZENS
                32646, // OCR_SIZEALL
                32648, // OCR_NO
                32649, // OCR_HAND
                32650, // OCR_APPSTARTING
            ];
            let and_mask = [0xFFu8; 128]; // 32x32 1bpp all 1s (transparent)
            let xor_mask = [0x00u8; 128];
            unsafe {
                for id in CURSOR_IDS {
                    let hcur = win_gdi::CreateCursor(
                        0,
                        0,
                        0,
                        32,
                        32,
                        and_mask.as_ptr(),
                        xor_mask.as_ptr(),
                    );
                    if hcur != 0 {
                        if win_gdi::SetSystemCursor(hcur, id) == 0 {
                            win_gdi::DestroyCursor(hcur);
                        }
                    }
                }
            }
        } else if HOST_CURSOR_HIDDEN.swap(false, Ordering::AcqRel) {
            const SPI_SETCURSORS: u32 = 0x0057;
            unsafe {
                win_gdi::SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), 0);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = hidden;
}

pub fn is_native_capture_active() -> bool {
    CAPTURE_ACTIVE.load(Ordering::Relaxed)
}

/// Set from the frontend whenever this PC is acting as a Remote Desktop host
/// (works for both browser GPU capture and the native GDI capture path).
static REMOTE_HOST_SESSION: AtomicBool = AtomicBool::new(false);
static REMOTE_HOST_SESSION_SINCE_MS: AtomicU64 = AtomicU64::new(0);

pub fn set_remote_host_session_active(active: bool) {
    REMOTE_HOST_SESSION.store(active, Ordering::SeqCst);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    REMOTE_HOST_SESSION_SINCE_MS.store(if active { now } else { 0 }, Ordering::SeqCst);
}

/// True while a remote client is connected to this host (any capture backend).
pub fn is_remote_host_session_active() -> bool {
    REMOTE_HOST_SESSION.load(Ordering::Relaxed) || CAPTURE_ACTIVE.load(Ordering::Relaxed)
}

/// Captures a single PNG screenshot (base64) of the primary/active display for MCP AI tools.
pub fn capture_screenshot_png_base64() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use base64::Engine as _;
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        use image::{ExtendedColorType, ImageEncoder};

        const SRCCOPY: u32 = 0x00CC0020;
        const HALFTONE: i32 = 4;

        crate::win_service::with_active_input_desktop(|| unsafe {
            let (src_w, src_h) = crate::remote_input::get_screen_size();
            let (src_w, src_h) = (src_w as i32, src_h as i32);
            let scale = if src_w > 1920 { 1920.0 / src_w as f32 } else { 1.0 };
            let dst_w = ((src_w as f32 * scale).round() as i32).max(2) & !1;
            let dst_h = ((src_h as f32 * scale).round() as i32).max(2) & !1;

            let hdc_screen = win_gdi::GetDC(0);
            if hdc_screen == 0 {
                return Err("Failed to acquire screen DC".to_string());
            }
            let hdc_mem = win_gdi::CreateCompatibleDC(hdc_screen);
            let hbm = win_gdi::CreateCompatibleBitmap(hdc_screen, dst_w, dst_h);
            if hdc_mem == 0 || hbm == 0 {
                if hbm != 0 { win_gdi::DeleteObject(hbm); }
                if hdc_mem != 0 { win_gdi::DeleteDC(hdc_mem); }
                win_gdi::ReleaseDC(0, hdc_screen);
                return Err("Failed to create compatible bitmap".to_string());
            }

            let old_obj = win_gdi::SelectObject(hdc_mem, hbm);
            let ok = if dst_w == src_w && dst_h == src_h {
                win_gdi::BitBlt(hdc_mem, 0, 0, dst_w, dst_h, hdc_screen, 0, 0, SRCCOPY)
            } else {
                win_gdi::SetStretchBltMode(hdc_mem, HALFTONE);
                win_gdi::StretchBlt(hdc_mem, 0, 0, dst_w, dst_h, hdc_screen, 0, 0, src_w, src_h, SRCCOPY)
            };

            let mut result = Err("BitBlt failed".to_string());
            if ok != 0 {
                let mut bmi = win_gdi::BITMAPINFO {
                    bmi_header: win_gdi::BITMAPINFOHEADER {
                        bi_size: std::mem::size_of::<win_gdi::BITMAPINFOHEADER>() as u32,
                        bi_width: dst_w,
                        bi_height: -dst_h,
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: 0,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut bgra = vec![0u8; (dst_w * dst_h * 4) as usize];
                if win_gdi::GetDIBits(hdc_mem, hbm, 0, dst_h as u32, bgra.as_mut_ptr(), &mut bmi, 0) > 0 {
                    let mut rgb = Vec::with_capacity((dst_w * dst_h * 3) as usize);
                    for px in bgra.chunks_exact(4) {
                        rgb.push(px[2]);
                        rgb.push(px[1]);
                        rgb.push(px[0]);
                    }
                    let mut png_buf = Vec::with_capacity(128 * 1024);
                    let enc = PngEncoder::new_with_quality(&mut png_buf, CompressionType::Fast, FilterType::NoFilter);
                    if enc.write_image(&rgb, dst_w as u32, dst_h as u32, ExtendedColorType::Rgb8).is_ok() {
                        result = Ok(base64::engine::general_purpose::STANDARD.encode(&png_buf));
                    }
                }
            }

            win_gdi::SelectObject(hdc_mem, old_obj);
            win_gdi::DeleteObject(hbm);
            win_gdi::DeleteDC(hdc_mem);
            win_gdi::ReleaseDC(0, hdc_screen);
            result
        })?
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("Screenshot capture via MCP is currently supported on Windows hosts".to_string())
    }
}

pub fn start_native_screen_capture(app: AppHandle) -> Result<u64, String> {
    RESET_FRAME_HASH.store(true, Ordering::Release);
    let my_gen = CAPTURE_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    screen_frames().send_replace(None);
    CAPTURE_ACTIVE.store(true, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    {
        std::thread::spawn(move || {
            if let Err(e) = run_windows_capture_loop(app, my_gen) {
                tracing::warn!("Native screen capture stopped: {}", e);
            }
            if CAPTURE_GEN.load(Ordering::SeqCst) == my_gen {
                CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
                screen_frames().send_replace(None);
            }
        });
        Ok(my_gen)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let _ = app;
        let (ready, started) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new().name("raydrop-native-capture".into()).spawn(move || {
            if let Err(error) = run_portable_capture_loop(my_gen, ready) {
                tracing::warn!(%error, "Native desktop capture stopped");
            }
            if CAPTURE_GEN.load(Ordering::Acquire) == my_gen {
                CAPTURE_ACTIVE.store(false, Ordering::Release);
                screen_frames().send_replace(None);
            }
        }).map_err(|e| e.to_string())?;
        match started.recv_timeout(std::time::Duration::from_secs(60)) {
            Ok(Ok(())) => Ok(my_gen),
            result => {
                if CAPTURE_GEN.load(Ordering::Acquire) == my_gen { stop_native_screen_capture(); }
                Err(match result { Ok(Err(e)) => e, _ => "Desktop sharing permission or capture startup timed out".into() })
            }
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (app, my_gen);
        CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
        Err("Native zero-prompt screen capture is currently supported on Windows hosts".to_string())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run_portable_capture_loop(generation: u64, ready: std::sync::mpsc::SyncSender<Result<(), String>>) -> Result<(), String> {
    use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
    use std::time::Duration;
    let mut bounds = CAPTURE_BOUNDS.lock().map_err(|e| e.to_string())?.to_owned();
    let mut recording = match crate::remote_portable::Recording::start(bounds) {
        Ok(recording) => recording,
        Err(e) => { let _ = ready.send(Err(e.clone())); return Err(e); }
    };
    let _ = ready.send(Ok(()));
    let mut sequence = 0u32;
    let mut previous_hash = None;
    let mut last_publish = std::time::Instant::now() - Duration::from_secs(2);
    while CAPTURE_ACTIVE.load(Ordering::Acquire) && CAPTURE_GEN.load(Ordering::Acquire) == generation {
        let target = *CAPTURE_BOUNDS.lock().map_err(|e| e.to_string())?;
        if target != bounds {
            drop(recording);
            recording = crate::remote_portable::Recording::start(target)?;
            bounds = target;
            previous_hash = None;
        }
        let mut frame = match recording.frames.recv_timeout(Duration::from_millis(200)) {
            Ok(frame) => frame,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(e) => return Err(e.to_string()),
        };
        // Prefer the newest image when compression is slower than capture.
        while let Ok(newer) = recording.frames.try_recv() { frame = newer; }
        let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.raw)
            .ok_or("Invalid native frame dimensions")?;
        let rgb = image::DynamicImage::ImageRgba8(image).to_rgb8();
        let hash = blake3::hash(rgb.as_raw());
        let force = RESET_FRAME_HASH.swap(false, Ordering::AcqRel);
        if previous_hash == Some(hash) && !force && last_publish.elapsed() < Duration::from_secs(1) {
            continue;
        }
        previous_hash = Some(hash);
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 92).encode(&rgb, frame.width, frame.height, ExtendedColorType::Rgb8)
            .map_err(|e| e.to_string())?;
        if CAPTURE_GEN.load(Ordering::Acquire) != generation { break; }
        sequence = sequence.wrapping_add(1);
        screen_frames().send_replace(Some(Arc::new(ScreenFrame { generation, sequence, jpeg })));
        last_publish = std::time::Instant::now();
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub fn stop_native_screen_capture() {
    #[cfg(target_os = "linux")]
    crate::remote_portable::wayland::close();
    CAPTURE_GEN.fetch_add(1, Ordering::SeqCst);
    CAPTURE_ACTIVE.store(false, Ordering::SeqCst);
    set_capture_bounds(None);
    set_host_cursor_transparent(false);
}

#[cfg(target_os = "windows")]
mod win_gdi {
    #[repr(C)]
    pub struct BITMAPINFOHEADER {
        pub bi_size: u32,
        pub bi_width: i32,
        pub bi_height: i32,
        pub bi_planes: u16,
        pub bi_bit_count: u16,
        pub bi_compression: u32,
        pub bi_size_image: u32,
        pub bi_x_pels_per_meter: i32,
        pub bi_y_pels_per_meter: i32,
        pub bi_clr_used: u32,
        pub bi_clr_important: u32,
    }

    #[repr(C)]
    pub struct BITMAPINFO {
        pub bmi_header: BITMAPINFOHEADER,
        pub bmi_colors: [u32; 1],
    }

    #[repr(C)]
    pub struct POINT {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    pub struct CURSORINFO {
        pub cb_size: u32,
        pub flags: u32,
        pub h_cursor: isize,
        pub pt_screen_pos: POINT,
    }

    #[repr(C)]
    pub struct ICONINFO {
        pub f_icon: i32,
        pub x_hotspot: u32,
        pub y_hotspot: u32,
        pub hbm_mask: isize,
        pub hbm_color: isize,
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn GetDC(hwnd: isize) -> isize;
        pub fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
        pub fn GetSystemMetrics(n_index: i32) -> i32;
        pub fn GetCursorInfo(pci: *mut CURSORINFO) -> i32;
        pub fn LoadCursorW(h_instance: isize, lp_cursor_name: usize) -> isize;
        pub fn CreateCursor(
            h_inst: isize,
            x_hotspot: i32,
            y_hotspot: i32,
            n_width: i32,
            n_height: i32,
            pv_and_plane: *const u8,
            pv_xor_plane: *const u8,
        ) -> isize;
        pub fn SetSystemCursor(hcur: isize, id: u32) -> i32;
        pub fn DestroyCursor(hcur: isize) -> i32;
        pub fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut core::ffi::c_void,
            f_win_ini: u32,
        ) -> i32;
        pub fn GetIconInfo(h_icon: isize, piconinfo: *mut ICONINFO) -> i32;
        pub fn DrawIconEx(
            hdc: isize,
            x_left: i32,
            y_top: i32,
            h_icon: isize,
            cx_width: i32,
            cy_width: i32,
            istep_if_ani_cur: u32,
            hbr_flicker_free_draw: isize,
            di_flags: u32,
        ) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        pub fn CreateCompatibleDC(hdc: isize) -> isize;
        pub fn CreateCompatibleBitmap(hdc: isize, cx: i32, cy: i32) -> isize;
        pub fn SelectObject(hdc: isize, h: isize) -> isize;
        pub fn SetStretchBltMode(hdc: isize, mode: i32) -> i32;
        pub fn BitBlt(
            hdc_dest: isize,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: isize,
            x_src: i32,
            y_src: i32,
            rop: u32,
        ) -> i32;
        pub fn StretchBlt(
            hdc_dest: isize,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: isize,
            x_src: i32,
            y_src: i32,
            w_src: i32,
            h_src: i32,
            rop: u32,
        ) -> i32;
        pub fn GetDIBits(
            hdc: isize,
            hbm: isize,
            start: u32,
            c_lines: u32,
            lpv_bits: *mut u8,
            lpbmi: *mut BITMAPINFO,
            usage: u32,
        ) -> i32;
        pub fn DeleteObject(ho: isize) -> i32;
        pub fn DeleteDC(hdc: isize) -> i32;
    }
}

#[cfg(target_os = "windows")]
fn detect_cursor_css_shape() -> &'static str {
    const CURSOR_SHOWING: u32 = 0x0000_0001;
    let mut ci = win_gdi::CURSORINFO {
        cb_size: std::mem::size_of::<win_gdi::CURSORINFO>() as u32,
        flags: 0,
        h_cursor: 0,
        pt_screen_pos: win_gdi::POINT { x: 0, y: 0 },
    };
    unsafe {
        if win_gdi::GetCursorInfo(&mut ci) == 0 || (ci.flags & CURSOR_SHOWING) == 0 || ci.h_cursor == 0 {
            return "default";
        }
        let h = ci.h_cursor;
        let table: &[(usize, &str)] = &[
            (32513, "text"),        // IDC_IBEAM
            (32649, "pointer"),     // IDC_HAND
            (32644, "ew-resize"),   // IDC_SIZEWE
            (32645, "ns-resize"),   // IDC_SIZENS
            (32642, "nwse-resize"), // IDC_SIZENWSE
            (32643, "nesw-resize"), // IDC_SIZENESW
            (32646, "move"),        // IDC_SIZEALL
            (32514, "wait"),        // IDC_WAIT
            (32650, "progress"),    // IDC_APPSTARTING
            (32515, "crosshair"),   // IDC_CROSS
            (32648, "not-allowed"), // IDC_NO
            (32651, "help"),        // IDC_HELP
        ];
        for &(idc, css) in table {
            if win_gdi::LoadCursorW(0, idc) == h {
                return css;
            }
        }
    }
    "default"
}

#[cfg(target_os = "windows")]
fn run_windows_capture_loop(app: AppHandle, my_gen: u64) -> Result<(), String> {
    use image::codecs::jpeg::JpegEncoder;
    use image::ExtendedColorType;

    let _desktop_restore = crate::win_service::InputDesktopRestoreGuard::new();
    let _dpi = crate::win_service::PhysicalDpiGuard::new();
    const SRCCOPY: u32 = 0x00CC0020;

    let mut bgra: Vec<u8> = Vec::new();
    let mut rgb: Vec<u8> = Vec::new();
    let mut jpeg_buf: Vec<u8> = Vec::with_capacity(65536);
    let mut last_frame_hash: u64 = 0;
    let mut still_sharpened = false;
    let mut last_force_emit = std::time::Instant::now() - std::time::Duration::from_secs(2);
    let mut last_desktop_switch = std::time::Instant::now() - std::time::Duration::from_secs(2);
    let mut last_cursor_shape = "";
    let mut sequence = 0u32;

    while CAPTURE_ACTIVE.load(Ordering::Acquire) && CAPTURE_GEN.load(Ordering::Acquire) == my_gen {
        let loop_start = std::time::Instant::now();
        if RESET_FRAME_HASH.swap(false, Ordering::AcqRel) {
            last_frame_hash = 0;
        }

        let cursor_shape = detect_cursor_css_shape();
        if cursor_shape != last_cursor_shape {
            last_cursor_shape = cursor_shape;
            let _ = app.emit("host_cursor_shape", cursor_shape);
        }

        // Switch thread desktop periodically (or on capture failure) for Winlogon / UAC support
        if last_desktop_switch.elapsed() >= std::time::Duration::from_millis(500) {
            let _ = crate::win_service::switch_to_active_input_desktop();
            last_desktop_switch = std::time::Instant::now();
        }

        let custom_bounds = CAPTURE_BOUNDS.lock().ok().and_then(|g| *g);
        let (src_x, src_y, src_w, src_h) = match custom_bounds {
            Some((x, y, w, h)) if w > 0 && h > 0 => (x, y, w, h),
            _ => unsafe {
                let (w, h) = crate::remote_input::get_screen_size();
                let (w, h) = (w as i32, h as i32);
                (0, 0, w, h)
            },
        };

        // Preserve desktop pixels up to 4K; let WebRTC adapt frame rate to bandwidth
        let scale = if src_w > 3840 {
            3840.0 / src_w as f32
        } else {
            1.0
        };
        let dst_w = ((src_w as f32 * scale).round() as i32).max(2) & !1;
        let dst_h = ((src_h as f32 * scale).round() as i32).max(2) & !1;

        unsafe {
            let hdc_screen = win_gdi::GetDC(0);
            if hdc_screen == 0 {
                // During a desktop transition, retry instead of terminating the capture thread.
                last_desktop_switch = std::time::Instant::now() - std::time::Duration::from_millis(500);
                last_frame_hash = 0;
            } else {
                let hdc_mem = win_gdi::CreateCompatibleDC(hdc_screen);
                let hbm = win_gdi::CreateCompatibleBitmap(hdc_screen, dst_w, dst_h);

                if hdc_mem != 0 && hbm != 0 {
                    let old_obj = win_gdi::SelectObject(hdc_mem, hbm);
                    let ok = if dst_w == src_w && dst_h == src_h {
                        win_gdi::BitBlt(
                            hdc_mem,
                            0,
                            0,
                            dst_w,
                            dst_h,
                            hdc_screen,
                            src_x,
                            src_y,
                            SRCCOPY,
                        )
                    } else {
                        win_gdi::SetStretchBltMode(hdc_mem, 3); // COLORONCOLOR: 3-4x faster than HALFTONE
                        win_gdi::StretchBlt(
                            hdc_mem,
                            0,
                            0,
                            dst_w,
                            dst_h,
                            hdc_screen,
                            src_x,
                            src_y,
                            src_w,
                            src_h,
                            SRCCOPY,
                        )
                    };

                    if ok != 0 {
                        if DRAW_HOST_CURSOR.load(Ordering::Acquire) {
                            let mut ci = win_gdi::CURSORINFO {
                                cb_size: std::mem::size_of::<win_gdi::CURSORINFO>() as u32,
                                flags: 0,
                                h_cursor: 0,
                                pt_screen_pos: win_gdi::POINT { x: 0, y: 0 },
                            };
                            if win_gdi::GetCursorInfo(&mut ci) != 0
                                && (ci.flags & 0x0000_0001) != 0
                                && ci.h_cursor != 0
                            {
                                let cx = ci.pt_screen_pos.x;
                                let cy = ci.pt_screen_pos.y;
                                if cx >= src_x
                                    && cx < src_x + src_w
                                    && cy >= src_y
                                    && cy < src_y + src_h
                                {
                                    let mut ii = win_gdi::ICONINFO {
                                        f_icon: 0,
                                        x_hotspot: 0,
                                        y_hotspot: 0,
                                        hbm_mask: 0,
                                        hbm_color: 0,
                                    };
                                    let (hx, hy) = if win_gdi::GetIconInfo(ci.h_cursor, &mut ii) != 0 {
                                        if ii.hbm_mask != 0 {
                                            win_gdi::DeleteObject(ii.hbm_mask);
                                        }
                                        if ii.hbm_color != 0 {
                                            win_gdi::DeleteObject(ii.hbm_color);
                                        }
                                        (ii.x_hotspot as i32, ii.y_hotspot as i32)
                                    } else {
                                        (0, 0)
                                    };
                                    let draw_x = ((cx - hx - src_x) * dst_w) / src_w.max(1);
                                    let draw_y = ((cy - hy - src_y) * dst_h) / src_h.max(1);
                                    win_gdi::DrawIconEx(
                                        hdc_mem,
                                        draw_x,
                                        draw_y,
                                        ci.h_cursor,
                                        0,
                                        0,
                                        0,
                                        0,
                                        0x0003,
                                    );
                                }
                            }
                        }

                        let mut bmi = win_gdi::BITMAPINFO {
                            bmi_header: win_gdi::BITMAPINFOHEADER {
                                bi_size: std::mem::size_of::<win_gdi::BITMAPINFOHEADER>() as u32,
                                bi_width: dst_w,
                                bi_height: -dst_h, // Top-down
                                bi_planes: 1,
                                bi_bit_count: 32,
                                bi_compression: 0, // BI_RGB
                                bi_size_image: 0,
                                bi_x_pels_per_meter: 0,
                                bi_y_pels_per_meter: 0,
                                bi_clr_used: 0,
                                bi_clr_important: 0,
                            },
                            bmi_colors: [0],
                        };

                        let needed_bgra = (dst_w * dst_h * 4) as usize;
                        if bgra.len() != needed_bgra {
                            bgra.resize(needed_bgra, 0);
                        }
                        // GetDIBits requires a bitmap that is not selected into a DC.
                        win_gdi::SelectObject(hdc_mem, old_obj);
                        let lines = win_gdi::GetDIBits(
                            hdc_screen,
                            hbm,
                            0,
                            dst_h as u32,
                            bgra.as_mut_ptr(),
                            &mut bmi,
                            0,
                        );

                        if lines == dst_h {
                            // Fast sampled FNV-1a hash to skip unchanged idle frames (saves 100% encode/IPC CPU)
                            let mut h: u64 = 0xcbf29ce484222325;
                            for pixel in bgra.chunks_exact(4).step_by(16) {
                                h ^= u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]) as u64;
                                h = h.wrapping_mul(0x100000001b3);
                            }

                            let frame_changed = h != last_frame_hash;
                            let need_still_sharpen = !frame_changed
                                && !still_sharpened
                                && last_force_emit.elapsed() >= std::time::Duration::from_millis(250);
                            let need_keepalive = last_force_emit.elapsed() >= std::time::Duration::from_millis(500);

                            if frame_changed || need_still_sharpen || need_keepalive {
                                last_frame_hash = h;
                                still_sharpened = !frame_changed && (need_still_sharpen || need_keepalive);
                                last_force_emit = std::time::Instant::now();

                                let needed_rgb = (dst_w * dst_h * 3) as usize;
                                if rgb.len() != needed_rgb {
                                    rgb.resize(needed_rgb, 0);
                                }
                                for (px, dst_px) in bgra.chunks_exact(4).zip(rgb.chunks_exact_mut(3)) {
                                    dst_px[0] = px[2]; // R
                                    dst_px[1] = px[1]; // G
                                    dst_px[2] = px[0]; // B
                                }

                                let jpeg_q = if frame_changed { 90 } else { 95 };
                                jpeg_buf.clear();
                                let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_q);
                                if encoder
                                    .encode(&rgb, dst_w as u32, dst_h as u32, ExtendedColorType::Rgb8)
                                    .is_ok()
                                {
                                    sequence += 1;
                                    screen_frames().send_if_modified(|latest| {
                                        if CAPTURE_GEN.load(Ordering::Acquire) != my_gen {
                                            return false;
                                        }
                                        *latest = Some(Arc::new(ScreenFrame {
                                            generation: my_gen,
                                            sequence,
                                            jpeg: jpeg_buf.clone(),
                                        }));
                                        true
                                    });
                                }
                            }
                        }
                    } else {
                        // Leave GDI objects selected on the old desktop until they are released.
                        // Retry the desktop switch at the beginning of the next frame.
                        last_desktop_switch = std::time::Instant::now() - std::time::Duration::from_millis(500);
                        last_frame_hash = 0;
                        win_gdi::SelectObject(hdc_mem, old_obj);
                    }
                }

                if hbm != 0 {
                    win_gdi::DeleteObject(hbm);
                }
                if hdc_mem != 0 {
                    win_gdi::DeleteDC(hdc_mem);
                }
                win_gdi::ReleaseDC(0, hdc_screen);
            }
        }

        // Target ~30 fps (33ms per frame) matching Chrome Remote Desktop's smooth low-lag cadence
        let elapsed = loop_start.elapsed();
        if elapsed < std::time::Duration::from_millis(33) {
            std::thread::sleep(std::time::Duration::from_millis(33) - elapsed);
        }
    }

    Ok(())
}

/// Captures a specific monitor index directly via Windows GDI (`GetDC(0)` + `StretchBlt`)
/// and pushes JPEG bytes to the Second Screen `watch::Sender`.
/// Avoids Chromium/WebView2 `getDisplayMedia()` WGC black-screen issues on virtual displays (e.g. MttVDD).
pub fn spawn_second_screen_gdi_capture(
    active_flag: Arc<AtomicBool>,
    enabled_flag: Arc<AtomicBool>,
    monitor_index: Arc<AtomicI32>,
    frame_tx: tokio::sync::watch::Sender<Vec<u8>>,
) {
    #[cfg(target_os = "windows")]
    {
        std::thread::spawn(move || {
            use image::codecs::jpeg::JpegEncoder;
            use image::ExtendedColorType;

            const SRCCOPY: u32 = 0x00CC0020;
            const HALFTONE: i32 = 4;

            let mut bgra: Vec<u8> = Vec::new();
            let mut rgb: Vec<u8> = Vec::new();
            let mut jpeg_buf: Vec<u8> = Vec::with_capacity(65536);
            let mut last_frame_hash: u64 = 0;
            let mut last_monitor_idx: i32 = -999;
            let mut last_force_emit =
                std::time::Instant::now() - std::time::Duration::from_secs(2);

            while active_flag.load(Ordering::Relaxed) {
                if !enabled_flag.load(Ordering::Relaxed) {
                    last_frame_hash = 0;
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    continue;
                }

                let loop_start = std::time::Instant::now();
        if RESET_FRAME_HASH.swap(false, Ordering::AcqRel) {
            last_frame_hash = 0;
        }
                let idx = monitor_index.load(Ordering::Relaxed);
                if idx != last_monitor_idx {
                    last_monitor_idx = idx;
                    last_frame_hash = 0;
                }

                let monitors = crate::remote_input::list_monitors();
                let target_mon = if idx >= 0 {
                    monitors.get(idx as usize).or_else(|| monitors.first())
                } else {
                    monitors.first()
                };

                let (src_x, src_y, src_w, src_h) = match target_mon {
                    Some(m) if m.width > 0 && m.height > 0 => (m.x, m.y, m.width, m.height),
                    _ => unsafe {
                        let (w, h) = crate::remote_input::get_screen_size();
                        let (w, h) = (w as i32, h as i32);
                        (0, 0, w, h)
                    },
                };

                let scale = if src_w > 3840 {
                    3840.0 / src_w as f32
                } else {
                    1.0
                };
                let dst_w = ((src_w as f32 * scale).round() as i32).max(2) & !1;
                let dst_h = ((src_h as f32 * scale).round() as i32).max(2) & !1;

                unsafe {
                    let hdc_screen = win_gdi::GetDC(0);
                    if hdc_screen != 0 {
                        let hdc_mem = win_gdi::CreateCompatibleDC(hdc_screen);
                        let hbm = win_gdi::CreateCompatibleBitmap(hdc_screen, dst_w, dst_h);

                        if hdc_mem != 0 && hbm != 0 {
                            let old_obj = win_gdi::SelectObject(hdc_mem, hbm);
                            win_gdi::SetStretchBltMode(hdc_mem, 3); // COLORONCOLOR: 3-4x faster than HALFTONE
                            let ok = win_gdi::StretchBlt(
                                hdc_mem,
                                0,
                                0,
                                dst_w,
                                dst_h,
                                hdc_screen,
                                src_x,
                                src_y,
                                src_w,
                                src_h,
                                SRCCOPY,
                            );

                            if ok != 0 {
                                // Overlay the real Windows cursor onto Display 2 capture so it behaves like a normal 2nd monitor
                                let mut ci = win_gdi::CURSORINFO {
                                    cb_size: std::mem::size_of::<win_gdi::CURSORINFO>() as u32,
                                    flags: 0,
                                    h_cursor: 0,
                                    pt_screen_pos: win_gdi::POINT { x: 0, y: 0 },
                                };
                                if win_gdi::GetCursorInfo(&mut ci) != 0
                                    && (ci.flags & 1) != 0
                                    && ci.h_cursor != 0
                                {
                                    let cx = ci.pt_screen_pos.x;
                                    let cy = ci.pt_screen_pos.y;
                                    if cx >= src_x - 32
                                        && cx < src_x + src_w + 32
                                        && cy >= src_y - 32
                                        && cy < src_y + src_h + 32
                                    {
                                        let mut ii = win_gdi::ICONINFO {
                                            f_icon: 0,
                                            x_hotspot: 0,
                                            y_hotspot: 0,
                                            hbm_mask: 0,
                                            hbm_color: 0,
                                        };
                                        let (hx, hy) = if win_gdi::GetIconInfo(ci.h_cursor, &mut ii) != 0 {
                                            if ii.hbm_mask != 0 {
                                                win_gdi::DeleteObject(ii.hbm_mask);
                                            }
                                            if ii.hbm_color != 0 {
                                                win_gdi::DeleteObject(ii.hbm_color);
                                            }
                                            (ii.x_hotspot as i32, ii.y_hotspot as i32)
                                        } else {
                                            (0, 0)
                                        };
                                        let draw_x = ((cx - src_x - hx) as f32 * scale).round() as i32;
                                        let draw_y = ((cy - src_y - hy) as f32 * scale).round() as i32;
                                        win_gdi::DrawIconEx(
                                            hdc_mem,
                                            draw_x,
                                            draw_y,
                                            ci.h_cursor,
                                            0,
                                            0,
                                            0,
                                            0,
                                            0x0003, // DI_NORMAL
                                        );
                                    }
                                }

                                let mut bmi = win_gdi::BITMAPINFO {
                                    bmi_header: win_gdi::BITMAPINFOHEADER {
                                        bi_size: std::mem::size_of::<win_gdi::BITMAPINFOHEADER>()
                                            as u32,
                                        bi_width: dst_w,
                                        bi_height: -dst_h,
                                        bi_planes: 1,
                                        bi_bit_count: 32,
                                        bi_compression: 0,
                                        bi_size_image: 0,
                                        bi_x_pels_per_meter: 0,
                                        bi_y_pels_per_meter: 0,
                                        bi_clr_used: 0,
                                        bi_clr_important: 0,
                                    },
                                    bmi_colors: [0],
                                };

                                let needed_bgra = (dst_w * dst_h * 4) as usize;
                                if bgra.len() != needed_bgra {
                                    bgra.resize(needed_bgra, 0);
                                }
                                let lines = win_gdi::GetDIBits(
                                    hdc_mem,
                                    hbm,
                                    0,
                                    dst_h as u32,
                                    bgra.as_mut_ptr(),
                                    &mut bmi,
                                    0,
                                );

                                if lines > 0 {
                                    let mut h: u64 = 0xcbf29ce484222325;
                                    for &b in bgra.iter().step_by(64) {
                                        h ^= b as u64;
                                        h = h.wrapping_mul(0x100000001b3);
                                    }

                                    if h != last_frame_hash
                                        || last_force_emit.elapsed()
                                            >= std::time::Duration::from_millis(1000)
                                    {
                                        last_frame_hash = h;
                                        last_force_emit = std::time::Instant::now();

                                        rgb.clear();
                                        let needed_rgb = (dst_w * dst_h * 3) as usize;
                                        if rgb.capacity() < needed_rgb {
                                            rgb.reserve(needed_rgb - rgb.capacity());
                                        }
                                        for px in bgra.chunks_exact(4) {
                                            rgb.push(px[2]);
                                            rgb.push(px[1]);
                                            rgb.push(px[0]);
                                        }

                                        jpeg_buf.clear();
                                        let mut encoder =
                                            JpegEncoder::new_with_quality(&mut jpeg_buf, 90);
                                        if encoder
                                            .encode(
                                                &rgb,
                                                dst_w as u32,
                                                dst_h as u32,
                                                ExtendedColorType::Rgb8,
                                            )
                                            .is_ok()
                                        {
                                            let _ = frame_tx.send(jpeg_buf.clone());
                                        }
                                    }
                                }
                            }

                            win_gdi::SelectObject(hdc_mem, old_obj);
                        }

                        if hbm != 0 {
                            win_gdi::DeleteObject(hbm);
                        }
                        if hdc_mem != 0 {
                            win_gdi::DeleteDC(hdc_mem);
                        }
                        win_gdi::ReleaseDC(0, hdc_screen);
                    }
                }

                let elapsed = loop_start.elapsed();
                if elapsed < std::time::Duration::from_millis(42) {
                    std::thread::sleep(std::time::Duration::from_millis(42) - elapsed);
                }
            }
        });
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (active_flag, enabled_flag, monitor_index, frame_tx);
    }
}
