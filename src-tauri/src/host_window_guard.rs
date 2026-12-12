use tauri::WebviewWindow;
use std::sync::atomic::{AtomicBool, Ordering};

pub const REMOTE_ENGINE_LABEL: &str = "remote-engine";
static ENGINE_READY: AtomicBool = AtomicBool::new(false);

pub fn engine_is_ready() -> bool { ENGINE_READY.load(Ordering::Acquire) }

pub fn mark_engine_ready() { ENGINE_READY.store(true, Ordering::Release); }

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn start_remote_engine(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
    if app.get_webview_window(REMOTE_ENGINE_LABEL).is_some() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    let profile = app.path().app_local_data_dir()?.join("remote-host-webview");
    let builder = WebviewWindowBuilder::new(
        app,
        REMOTE_ENGINE_LABEL,
        WebviewUrl::App("index.html?remote-host-engine=1".into()),
    )
    .title("Raydrop Remote Host")
    ;
    #[cfg(target_os = "windows")]
    let builder = builder.data_directory(profile).additional_browser_args("--disable-background-timer-throttling --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-features=WebRtcHideLocalIpsWithMdns,CalculateNativeWinOcclusion,IntensiveWakeUpThrottling");
    let engine = builder
    .decorations(false)
    .resizable(false)
    .focusable(false)
    .focused(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()?;
    // Wayland compositors may refuse cursor passthrough or absolute placement.
    // These cosmetic operations must not prevent the engine from becoming ready.
    let _ = engine.set_ignore_cursor_events(true);
    if let Some(monitor) = engine.primary_monitor().ok().flatten() {
        let origin = monitor.position();
        let size = monitor.size();
        let _ = engine.set_position(tauri::PhysicalPosition::new(
            origin.x + size.width as i32 - 2,
            origin.y + size.height as i32 - 2,
        ));
    }
    engine.set_size(tauri::PhysicalSize::new(2, 2))?;
    let handle = app.clone();
    engine.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if ENGINE_READY.swap(false, Ordering::AcqRel) {
                crate::remote_capture::set_remote_host_session_active(false);
                crate::remote_capture::stop_native_screen_capture();
                crate::remote_audio::stop_host_audio_loopback();
                set_host_power_request(false);
                if let Some(main) = handle.get_webview_window("main") { reconcile(&main); }
                let _ = handle.emit("remote_host_engine_unavailable", ());
            }
        }
    });
    engine.show()?;
    Ok(())
}

#[cfg(target_os = "windows")]
mod windows {
    use super::WebviewWindow;
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::Emitter;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, IsIconic, IsWindowVisible, IsZoomed, PostMessageW, SetWindowPlacement,
        SetWindowPos, ShowWindow, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SIZE_MINIMIZED, SW_HIDE,
        SW_MAXIMIZE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        SWP_SHOWWINDOW, WM_APP, WM_NCDESTROY, WM_SHOWWINDOW, WM_SIZE, WM_SYSCOMMAND,
        WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
    };

    const SUBCLASS_ID: usize = 1;
    const CHECK_WINDOW: u32 = WM_APP + 0x52;
    const NOTIFY_LAYOUT: u32 = WM_APP + 0x53;
    const HIDE_HOST_WINDOW: u32 = WM_APP + 0x54;
    static ALLOW_REMOTE_ACCESS: AtomicBool = AtomicBool::new(false);
    const ES_CONTINUOUS: u32 = 0x80000000;
    const ES_SYSTEM_REQUIRED: u32 = 0x00000001;
    const ES_DISPLAY_REQUIRED: u32 = 0x00000002;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    #[derive(Clone, Copy)]
    enum ParkReason {
        Close,
        Minimize,
    }

    #[derive(Clone, Copy)]
    struct ParkedWindow {
        placement: WINDOWPLACEMENT,
        reason: ParkReason,
    }

    thread_local! {
        static WINDOW: RefCell<Option<WebviewWindow>> = const { RefCell::new(None) };
        static PARKED: Cell<Option<ParkedWindow>> = const { Cell::new(None) };
        static LAST_MAXIMIZED: Cell<bool> = const { Cell::new(false) };
        static HOST_POWER_REQUEST: Cell<bool> = const { Cell::new(false) };
    }

    fn should_keep_live() -> bool {
        !super::engine_is_ready()
            && (ALLOW_REMOTE_ACCESS.load(Ordering::Acquire)
                || crate::remote_capture::is_remote_host_session_active())
    }

    fn notify_capture_layout(win: &WebviewWindow) {
        // The engine owns desktop capture. Main-window layout is not a source
        // transition and must never restart its stream or encoder.
        if super::engine_is_ready() {
            return;
        }
        if should_keep_live() {
            keep_webview_visible(win);
        }
        if crate::remote_capture::is_remote_host_session_active() {
            crate::remote_capture::refresh_native_screen_frame();
            let target = if super::engine_is_ready() { super::REMOTE_ENGINE_LABEL } else { win.label() };
            let _ = win.emit_to(target, "remote_host_window_layout_changed", ());
        }
    }

    fn keep_webview_visible(win: &WebviewWindow) {
        let _ = win.with_webview(|webview| unsafe {
            let _ = webview.controller().SetIsVisible(true);
        });
    }

    pub fn set_host_power_request(active: bool) {
        HOST_POWER_REQUEST.with(|request| {
            if request.get() == active { return; }
            let flags = if active {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            if unsafe { SetThreadExecutionState(flags) } != 0 {
                request.set(active);
            } else {
                tracing::warn!(active, "Could not change Remote Desktop host power request");
            }
        });
    }

    pub fn set_remote_access_enabled(enabled: bool) {
        ALLOW_REMOTE_ACCESS.store(enabled, Ordering::Release);
    }

    pub fn install(win: &WebviewWindow) {
        let Ok(hwnd) = win.hwnd() else { return };
        if unsafe { SetWindowSubclass(hwnd.0, Some(window_proc), SUBCLASS_ID, 0) } == 0 {
            tracing::warn!("Could not install Remote Desktop host window guard");
            return;
        }
        WINDOW.with(|slot| *slot.borrow_mut() = Some(win.clone()));
    }

    fn park(win: &WebviewWindow, reason: ParkReason) -> bool {
        if !should_keep_live() {
            return false;
        }
        if PARKED.with(|slot| slot.get().is_some()) {
            return true;
        }
        let Ok(hwnd) = win.hwnd() else { return false };
        let hwnd = hwnd.0;
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return false;
            }
            placement.showCmd = if IsZoomed(hwnd) != 0 || placement.flags & WPF_RESTORETOMAXIMIZED != 0 {
                SW_MAXIMIZE as u32
            } else {
                SW_SHOWNOACTIVATE as u32
            };
            PARKED.with(|slot| slot.set(Some(ParkedWindow { placement, reason })));
            // Normalize a maximized/minimized HWND before moving it. Keep WebView2 visible.
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                -32000,
                -32000,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
            ) == 0 {
                PARKED.with(|slot| slot.set(None));
                SetWindowPlacement(hwnd, &placement);
                return false;
            }
        }
        let _ = win.set_skip_taskbar(true);
        notify_capture_layout(win);
        true
    }

    pub fn on_close_requested(win: &WebviewWindow) -> bool {
        park(win, ParkReason::Close)
    }

    pub fn minimize(win: &WebviewWindow) {
        if !park(win, ParkReason::Minimize) {
            let _ = win.minimize();
        }
    }

    fn restore_placement(win: &WebviewWindow, show: bool) -> bool {
        let Some(saved) = PARKED.with(Cell::take) else { return false };
        let Ok(hwnd) = win.hwnd() else { return false };
        let mut placement = saved.placement;
        if !show {
            placement.showCmd = match saved.reason {
                ParkReason::Close => SW_HIDE as u32,
                ParkReason::Minimize => SW_SHOWMINNOACTIVE as u32,
            };
        }
        let _ = win.set_skip_taskbar(false);
        unsafe { SetWindowPlacement(hwnd.0, &placement) };
        notify_capture_layout(win);
        true
    }

    pub fn restore(win: &WebviewWindow) {
        if !restore_placement(win, true) {
            let _ = win.set_skip_taskbar(false);
            let _ = win.unminimize();
            let _ = win.show();
        }
        let _ = win.set_focus();
    }

    pub fn reconcile(win: &WebviewWindow) {
        if !should_keep_live() {
            restore_placement(win, false);
            return;
        }
        keep_webview_visible(win);
        let Ok(hwnd) = win.hwnd() else { return };
        unsafe {
            if IsIconic(hwnd.0) != 0 {
                park(win, ParkReason::Minimize);
            } else if IsWindowVisible(hwnd.0) == 0 {
                park(win, ParkReason::Close);
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        subclass_id: usize,
        _data: usize,
    ) -> LRESULT {
        match message {
            WM_SYSCOMMAND => {
                let command = wparam as u32 & 0xfff0;
                let window = WINDOW.with(|slot| slot.borrow().clone());
                if let Some(win) = window {
                    if command == SC_MINIMIZE {
                        if super::engine_is_ready()
                            && crate::remote_capture::is_remote_host_session_active()
                            && PostMessageW(hwnd, HIDE_HOST_WINDOW, 0, 0) != 0
                        {
                            return 0;
                        }
                        if park(&win, ParkReason::Minimize) {
                            return 0;
                        }
                    }
                    if matches!(command, SC_MAXIMIZE | SC_RESTORE) {
                        restore_placement(&win, true);
                    }
                }
            }
            WM_SIZE if wparam == SIZE_MINIMIZED as usize && should_keep_live() => {
                PostMessageW(hwnd, CHECK_WINDOW, 0, 0);
            }
            WM_SIZE => {
                let maximized = IsZoomed(hwnd) != 0;
                if LAST_MAXIMIZED.with(|slot| slot.replace(maximized)) != maximized
                    && crate::remote_capture::is_remote_host_session_active()
                {
                    PostMessageW(hwnd, NOTIFY_LAYOUT, 0, 0);
                }
            }
            WM_SHOWWINDOW if wparam == 0 && should_keep_live() => {
                PostMessageW(hwnd, CHECK_WINDOW, 0, 0);
            }
            WM_SHOWWINDOW if crate::remote_capture::is_remote_host_session_active() => {
                PostMessageW(hwnd, NOTIFY_LAYOUT, 0, 0);
            }
            HIDE_HOST_WINDOW => {
                let window = WINDOW.with(|slot| slot.borrow().clone());
                if let Some(win) = window {
                    let _ = win.hide();
                }
                return 0;
            }
            CHECK_WINDOW => {
                let window = WINDOW.with(|slot| slot.borrow().clone());
                if let Some(win) = window {
                    reconcile(&win);
                }
                return 0;
            }
            NOTIFY_LAYOUT => {
                let window = WINDOW.with(|slot| slot.borrow().clone());
                if let Some(win) = window {
                    notify_capture_layout(&win);
                }
                return 0;
            }
            WM_NCDESTROY => {
                set_host_power_request(false);
                RemoveWindowSubclass(hwnd, Some(window_proc), subclass_id);
                WINDOW.with(|slot| slot.borrow_mut().take());
                PARKED.with(|slot| slot.set(None));
                LAST_MAXIMIZED.with(|slot| slot.set(false));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

#[cfg(target_os = "windows")]
pub use windows::{install, minimize, on_close_requested, reconcile, restore, set_host_power_request, set_remote_access_enabled};

#[cfg(not(target_os = "windows"))]
pub fn install(_win: &WebviewWindow) {}

#[cfg(not(target_os = "windows"))]
pub fn on_close_requested(_win: &WebviewWindow) -> bool {
    false
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn minimize(win: &WebviewWindow) {
    let _ = win.minimize();
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn restore(win: &WebviewWindow) {
    let _ = win.set_skip_taskbar(false);
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn minimize(_win: &WebviewWindow) {}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn restore(win: &WebviewWindow) {
    let _ = win.show();
    let _ = win.set_focus();
}

#[cfg(not(target_os = "windows"))]
pub fn set_host_power_request(_active: bool) {}
#[cfg(not(target_os = "windows"))]
pub fn reconcile(_window: &WebviewWindow) {}
#[cfg(not(target_os = "windows"))]
pub fn set_remote_access_enabled(_enabled: bool) {}
