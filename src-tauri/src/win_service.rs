//! Windows System Service (`RaydropService`) + Session 0 -> Console Session Spawner
//! + Winlogon Secure Desktop Switching (`OpenInputDesktop` / `SetThreadDesktop`).
//! Allows Raydrop Remote Desktop to run at Windows boot before user login,
//! capture the Windows PIN/Lock screen, and inject PIN keystrokes directly.

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    pub type Handle = isize;
    pub type Hdesk = isize;
    pub type Dword = u32;
    pub type Bool = i32;

    pub const SERVICE_WIN32_OWN_PROCESS: Dword = 0x00000010;
    pub const SERVICE_START_PENDING: Dword = 0x00000002;
    pub const SERVICE_RUNNING: Dword = 0x00000004;
    pub const SERVICE_STOP_PENDING: Dword = 0x00000003;
    pub const SERVICE_STOPPED: Dword = 0x00000001;
    pub const SERVICE_ACCEPT_STOP: Dword = 0x00000001;
    pub const SERVICE_ACCEPT_SHUTDOWN: Dword = 0x00000004;
    pub const SERVICE_CONTROL_STOP: Dword = 0x00000001;
    pub const SERVICE_CONTROL_SHUTDOWN: Dword = 0x00000005;

    pub const TOKEN_ALL_ACCESS: Dword = 0x000F01FF;
    pub const SECURITY_IMPERSONATION: i32 = 2;
    pub const TOKEN_PRIMARY: i32 = 1;
    pub const TOKEN_SESSION_ID: i32 = 12;
    pub const CREATE_UNICODE_ENVIRONMENT: Dword = 0x00000400;
    pub const CREATE_NO_WINDOW: Dword = 0x08000000;
    pub const DESKTOP_ALL_ACCESS: Dword = 0x01FF;

    #[repr(C)]
    pub struct SERVICE_TABLE_ENTRYW {
        pub lp_service_name: *const u16,
        pub lp_service_proc: Option<unsafe extern "system" fn(Dword, *mut *mut u16)>,
    }

    #[repr(C)]
    pub struct SERVICE_STATUS {
        pub dw_service_type: Dword,
        pub dw_current_state: Dword,
        pub dw_controls_accepted: Dword,
        pub dw_win32_exit_code: Dword,
        pub dw_service_specific_exit_code: Dword,
        pub dw_check_point: Dword,
        pub dw_wait_hint: Dword,
    }

    #[repr(C)]
    pub struct STARTUPINFOW {
        pub cb: Dword,
        pub lp_reserved: *mut u16,
        pub lp_desktop: *mut u16,
        pub lp_title: *mut u16,
        pub dw_x: Dword,
        pub dw_y: Dword,
        pub dw_x_size: Dword,
        pub dw_y_size: Dword,
        pub dw_x_count_chars: Dword,
        pub dw_y_count_chars: Dword,
        pub dw_fill_attribute: Dword,
        pub dw_flags: Dword,
        pub w_show_window: u16,
        pub cb_reserved2: u16,
        pub lp_reserved2: *mut u8,
        pub h_std_input: Handle,
        pub h_std_output: Handle,
        pub h_std_error: Handle,
    }

    #[repr(C)]
    pub struct PROCESS_INFORMATION {
        pub h_process: Handle,
        pub h_thread: Handle,
        pub dw_process_id: Dword,
        pub dw_thread_id: Dword,
    }

    pub type HandlerProc = unsafe extern "system" fn(Dword);

    #[link(name = "advapi32")]
    extern "system" {
        pub fn StartServiceCtrlDispatcherW(lp_service_start_table: *const SERVICE_TABLE_ENTRYW) -> Bool;
        pub fn RegisterServiceCtrlHandlerW(lp_service_name: *const u16, lp_handler_proc: HandlerProc) -> Handle;
        pub fn SetServiceStatus(h_service_status: Handle, lp_service_status: *const SERVICE_STATUS) -> Bool;
        pub fn OpenProcessToken(process_handle: Handle, desired_access: Dword, token_handle: *mut Handle) -> Bool;
        pub fn DuplicateTokenEx(
            h_existing_token: Handle,
            dw_desired_access: Dword,
            lp_token_attributes: *const c_void,
            impersonation_level: i32,
            token_type: i32,
            ph_new_token: *mut Handle,
        ) -> Bool;
        pub fn SetTokenInformation(
            token_handle: Handle,
            token_information_class: i32,
            token_information: *const c_void,
            token_information_length: Dword,
        ) -> Bool;
        pub fn CreateProcessAsUserW(
            h_token: Handle,
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *const c_void,
            lp_thread_attributes: *const c_void,
            b_inherit_handles: Bool,
            dw_creation_flags: Dword,
            lp_environment: *const c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *const STARTUPINFOW,
            lp_process_information: *mut PROCESS_INFORMATION,
        ) -> Bool;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn WTSGetActiveConsoleSessionId() -> Dword;
        pub fn GetCurrentProcess() -> Handle;
        pub fn GetCurrentThreadId() -> Dword;
        pub fn GetCurrentProcessId() -> Dword;
        pub fn ProcessIdToSessionId(process_id: Dword, session_id: *mut Dword) -> Bool;
        pub fn CloseHandle(h_object: Handle) -> Bool;
        pub fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: Dword) -> Dword;
        pub fn TerminateProcess(h_process: Handle, u_exit_code: u32) -> Bool;
        pub fn GetExitCodeProcess(h_process: Handle, lp_exit_code: *mut Dword) -> Bool;
        pub fn CreateMutexW(lp_mutex_attributes: *const c_void, b_initial_owner: Bool, lp_name: *const u16) -> Handle;
        pub fn OpenMutexW(dw_desired_access: Dword, b_inherit_handle: Bool, lp_name: *const u16) -> Handle;
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn OpenInputDesktop(dw_flags: Dword, f_inherit: Bool, dw_desired_access: Dword) -> Hdesk;
        pub fn SetThreadDesktop(h_desktop: Hdesk) -> Bool;
        pub fn CloseDesktop(h_desktop: Hdesk) -> Bool;
        pub fn GetThreadDesktop(dw_thread_id: Dword) -> Hdesk;
        pub fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        pub fn GetThreadDpiAwarenessContext() -> isize;
        pub fn GetAwarenessFromDpiAwarenessContext(context: isize) -> i32;
        pub fn AreDpiAwarenessContextsEqual(first: isize, second: isize) -> i32;
        pub fn GetProcessWindowStation() -> Handle;
        pub fn GetForegroundWindow() -> Handle;
        pub fn GetWindowThreadProcessId(window: Handle, process_id: *mut Dword) -> Dword;
        pub fn GetUserObjectInformationW(
            h_obj: Hdesk,
            n_index: i32,
            pv_info: *mut c_void,
            n_length: Dword,
            lpn_length_needed: *mut Dword,
        ) -> Bool;
    }
}

/// Returns true if Windows is currently showing the secure `Winlogon` desktop (Lock / PIN / UAC).
pub fn is_winlogon_desktop_active() -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        let h_desk = win32::OpenInputDesktop(0, 0, 0x0001); // DESKTOP_READOBJECTS
        if h_desk != 0 {
            let mut buf = [0u16; 64];
            let mut needed: win32::Dword = 0;
            let ok = win32::GetUserObjectInformationW(
                h_desk,
                2, // UOI_NAME
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                (buf.len() * 2) as win32::Dword,
                &mut needed,
            );
            let _ = win32::CloseDesktop(h_desk);
            if ok != 0 {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let name = String::from_utf16_lossy(&buf[..len]);
                return name.eq_ignore_ascii_case("Winlogon");
            }
        } else {
            // OpenInputDesktop fails with ACCESS_DENIED when Windows is on the secure Winlogon / UAC desktop
            return true;
        }
    }
    false
}

/// Marks the current User Desktop session as active via a named kernel Mutex.
/// Automatically released by Windows if the process exits or is terminated.
pub fn mark_user_desktop_active() {
    #[cfg(target_os = "windows")]
    unsafe {
        let name = to_wide("Local\\RaydropUserDesktopActive");
        let h = win32::CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h != 0 {
            std::mem::forget(h);
        }
    }
}

/// Returns true if the interactive User Desktop Raydrop instance is currently running.
pub fn is_user_desktop_active() -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        const SYNCHRONIZE: win32::Dword = 0x0010_0000;
        let name = to_wide("Local\\RaydropUserDesktopActive");
        let h = win32::OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if h != 0 {
            let _ = win32::CloseHandle(h);
            return true;
        }
    }
    false
}

/// Returns true if the current process is `--system-agent` OR if Windows is currently
/// showing the secure `Winlogon` desktop (Lock / PIN / UAC screen), where browser
/// `getDisplayMedia()` only produces black frames.
pub fn is_winlogon_or_system_agent() -> bool {
    if std::env::args().any(|a| a == "--system-agent") {
        return true;
    }
    is_winlogon_desktop_active()
}

/// Switches a dedicated thread to the currently active input desktop.
/// The caller must not use a thread that owns windows or hooks.
pub fn switch_to_active_input_desktop() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    unsafe {
        let mut h_desk = win32::OpenInputDesktop(0, 0, win32::DESKTOP_ALL_ACCESS);
        if h_desk == 0 {
            h_desk = win32::OpenInputDesktop(0, 0, 0x0101 | 0x0002);
        }
        if h_desk == 0 {
            return Err(format!(
                "Could not open the active Windows input desktop: {}",
                std::io::Error::last_os_error()
            ));
        }
        let current_thread_desktop = win32::GetThreadDesktop(win32::GetCurrentThreadId());
        if current_thread_desktop == 0 {
            let _ = win32::CloseDesktop(h_desk);
            return Err(format!(
                "Could not read the current thread desktop: {}",
                std::io::Error::last_os_error()
            ));
        }
        if win32::SetThreadDesktop(h_desk) == 0 {
            let error = std::io::Error::last_os_error();
            let _ = win32::CloseDesktop(h_desk);
            return Err(format!("Could not switch to the Windows input desktop: {error}"));
        }

        OWNED_INPUT_DESKTOP.with(|owned| {
            let (previous, original) = owned.get();
            let original = if original == 0 {
                current_thread_desktop
            } else {
                original
            };
            owned.set((h_desk, original));
            if previous != 0 {
                let _ = win32::CloseDesktop(previous);
            }
        });
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
thread_local! {
    static OWNED_INPUT_DESKTOP: std::cell::Cell<(win32::Hdesk, win32::Hdesk)> =
        std::cell::Cell::new((0, 0));
}

pub struct InputDesktopRestoreGuard;

/// Monitor rectangles and injection coordinates must share physical-pixel units.
/// Never change the process-wide DPI mode or leave a Tauri caller in a new mode.
#[cfg(target_os = "windows")]
pub struct PhysicalDpiGuard(isize);
#[cfg(target_os = "windows")]
impl PhysicalDpiGuard {
    pub fn new() -> Self {
        unsafe {
            let mut previous = win32::SetThreadDpiAwarenessContext(-4); // per-monitor V2
            if previous == 0 { previous = win32::SetThreadDpiAwarenessContext(-3); }
            Self(previous)
        }
    }
}
#[cfg(target_os = "windows")]
impl Drop for PhysicalDpiGuard {
    fn drop(&mut self) { if self.0 != 0 { unsafe { win32::SetThreadDpiAwarenessContext(self.0); } } }
}

/// Diagnostic metadata only: no window titles, typed keys, or PINs are collected.
#[cfg(target_os = "windows")]
pub fn input_desktop_diagnostics() -> String {
    unsafe fn name(handle: win32::Hdesk) -> String {
        let mut text = [0u16; 256];
        let mut needed = 0;
        if handle == 0 || win32::GetUserObjectInformationW(handle, 2, text.as_mut_ptr().cast(), 512, &mut needed) == 0 {
            return "unavailable".into();
        }
        String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())])
    }
    unsafe {
        let thread = name(win32::GetThreadDesktop(win32::GetCurrentThreadId()));
        let input = win32::OpenInputDesktop(0, 0, 1);
        let input_name = name(input);
        if input != 0 { win32::CloseDesktop(input); }
        let mut session = u32::MAX;
        win32::ProcessIdToSessionId(win32::GetCurrentProcessId(), &mut session);
        let mut foreground_pid = 0;
        win32::GetWindowThreadProcessId(win32::GetForegroundWindow(), &mut foreground_pid);
        let station = name(win32::GetProcessWindowStation());
        let dpi = win32::GetAwarenessFromDpiAwarenessContext(win32::GetThreadDpiAwarenessContext());
        format!("thread={thread}; input={input_name}; station={station}; session={session}; dpi={dpi}; foreground_pid={foreground_pid}")
    }
}

impl InputDesktopRestoreGuard {
    pub fn new() -> Self {
        Self
    }
}

impl Drop for InputDesktopRestoreGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        unsafe {
            OWNED_INPUT_DESKTOP.with(|owned| {
                let (current, original) = owned.get();
                if current != 0 && original != 0 {
                    if win32::SetThreadDesktop(original) == 0 {
                        tracing::warn!(
                            "Failed to restore the screen-capture thread desktop: {}",
                            std::io::Error::last_os_error()
                        );
                    } else {
                        let _ = win32::CloseDesktop(current);
                        owned.set((0, 0));
                    }
                }
            });
        }
    }
}

/// Serialize native input on a thread that never owns a window or hook.
/// Always bind to the active input desktop, including the normal user desktop;
/// Tauri's reusable workers may have desktop state left by unrelated operations.
pub fn with_active_input_desktop<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    #[cfg(target_os = "windows")]
    {
        type Job = Box<dyn FnOnce() + Send>;
        static WORKER: std::sync::OnceLock<Result<std::sync::mpsc::SyncSender<Job>, String>> =
            std::sync::OnceLock::new();
        let worker = WORKER.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(256);
            std::thread::Builder::new()
                .name("raydrop-native-input".to_string())
                .spawn(move || {
                    for job in rx {
                        job();
                    }
                })
                .map_err(|error| format!("Could not start native input worker: {error}"))?;
            Ok(tx)
        }).as_ref().map_err(Clone::clone)?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        worker.send(Box::new(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Restore and close the owned handle even on error or panic.
                let _desktop = InputDesktopRestoreGuard::new();
                let _dpi = PhysicalDpiGuard::new();
                switch_to_active_input_desktop()?;
                Ok(operation())
            })).unwrap_or_else(|_| Err("Native input operation panicked".to_string()));
            let _ = tx.send(result);
        })).map_err(|_| "Native input worker is unavailable".to_string())?;
        rx.recv().map_err(|_| "Native input worker dropped its response".to_string())?
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(operation())
    }
}

#[cfg(target_os = "windows")]
static mut SERVICE_STATUS_HANDLE: win32::Handle = 0;

#[cfg(all(test, target_os = "windows"))]
mod native_input_tests {
    use super::*;

    #[test]
    fn dpi_scope_restores_the_callers_original_context() {
        unsafe {
            let before = win32::GetThreadDpiAwarenessContext();
            {
                let _dpi = PhysicalDpiGuard::new();
                assert_eq!(win32::GetAwarenessFromDpiAwarenessContext(win32::GetThreadDpiAwarenessContext()), 2);
            }
            assert_ne!(win32::AreDpiAwarenessContextsEqual(before, win32::GetThreadDpiAwarenessContext()), 0);
        }
    }

    #[test]
    fn input_worker_uses_physical_pixel_context() {
        let awareness = with_active_input_desktop(|| unsafe {
            win32::GetAwarenessFromDpiAwarenessContext(win32::GetThreadDpiAwarenessContext())
        }).unwrap();
        assert_eq!(awareness, 2);
    }

    #[test]
    fn input_uses_one_dedicated_thread_for_concurrent_callers() {
        let caller = std::thread::current().id();
        let jobs: Vec<_> = (0..8).map(|_| std::thread::spawn(|| {
            with_active_input_desktop(|| std::thread::current().id()).unwrap()
        })).collect();
        let ids: Vec<_> = jobs.into_iter().map(|job| job.join().unwrap()).collect();
        assert_ne!(ids[0], caller);
        assert!(ids.iter().all(|id| *id == ids[0]));
    }

    #[test]
    fn input_worker_survives_operation_panic() {
        assert!(with_active_input_desktop(|| panic!("test injection panic")).is_err());
        assert_eq!(with_active_input_desktop(|| 42).unwrap(), 42);
    }

    #[test]
    fn input_rebinds_to_the_active_desktop_on_every_operation() {
        for _ in 0..3 {
            let (current, active) = with_active_input_desktop(|| unsafe {
                fn name(desktop: win32::Hdesk) -> Vec<u16> {
                    let mut text = [0u16; 256];
                    let mut needed = 0;
                    let ok = unsafe { win32::GetUserObjectInformationW(
                        desktop, 2, text.as_mut_ptr().cast(), 512, &mut needed,
                    ) };
                    assert_ne!(ok, 0);
                    text.into_iter().take_while(|c| *c != 0).collect()
                }
                let active = win32::OpenInputDesktop(0, 0, 1);
                assert_ne!(active, 0);
                let names = (name(win32::GetThreadDesktop(win32::GetCurrentThreadId())), name(active));
                win32::CloseDesktop(active);
                names
            }).unwrap();
            assert_eq!(current, active);
        }
    }
}
#[cfg(target_os = "windows")]
static SERVICE_STOP_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

#[cfg(target_os = "windows")]
unsafe fn report_status(state: u32, controls: u32, wait_hint: u32) {
    if SERVICE_STATUS_HANDLE == 0 {
        return;
    }
    let status = win32::SERVICE_STATUS {
        dw_service_type: win32::SERVICE_WIN32_OWN_PROCESS,
        dw_current_state: state,
        dw_controls_accepted: controls,
        dw_win32_exit_code: 0,
        dw_service_specific_exit_code: 0,
        dw_check_point: 0,
        dw_wait_hint: wait_hint,
    };
    win32::SetServiceStatus(SERVICE_STATUS_HANDLE, &status);
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn service_ctrl_handler(ctrl: win32::Dword) {
    match ctrl {
        win32::SERVICE_CONTROL_STOP | win32::SERVICE_CONTROL_SHUTDOWN => {
            SERVICE_STOP_FLAG.store(true, std::sync::atomic::Ordering::SeqCst);
            report_status(win32::SERVICE_STOP_PENDING, 0, 3000);
        }
        _ => {}
    }
}

#[cfg(target_os = "windows")]
unsafe fn spawn_agent_in_session(session_id: u32) -> Option<win32::Handle> {
    let exe = std::env::current_exe().ok()?;
    let exe_str = exe.to_string_lossy().to_string();

    let mut h_token: win32::Handle = 0;
    if win32::OpenProcessToken(
        win32::GetCurrentProcess(),
        win32::TOKEN_ALL_ACCESS,
        &mut h_token,
    ) == 0
    {
        return None;
    }

    let mut h_dup_token: win32::Handle = 0;
    let dup_ok = win32::DuplicateTokenEx(
        h_token,
        win32::TOKEN_ALL_ACCESS,
        std::ptr::null(),
        win32::SECURITY_IMPERSONATION,
        win32::TOKEN_PRIMARY,
        &mut h_dup_token,
    );
    win32::CloseHandle(h_token);
    if dup_ok == 0 || h_dup_token == 0 {
        return None;
    }

    let sid_val = session_id;
    let set_ok = win32::SetTokenInformation(
        h_dup_token,
        win32::TOKEN_SESSION_ID,
        &sid_val as *const u32 as *const std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    if set_ok == 0 {
        win32::CloseHandle(h_dup_token);
        return None;
    }

    let mut cmd_line = to_wide(&format!("\"{}\" --system-agent", exe_str));
    let mut desktop = to_wide("winsta0\\default");

    let si = win32::STARTUPINFOW {
        cb: std::mem::size_of::<win32::STARTUPINFOW>() as u32,
        lp_reserved: std::ptr::null_mut(),
        lp_desktop: desktop.as_mut_ptr(),
        lp_title: std::ptr::null_mut(),
        dw_x: 0,
        dw_y: 0,
        dw_x_size: 0,
        dw_y_size: 0,
        dw_x_count_chars: 0,
        dw_y_count_chars: 0,
        dw_fill_attribute: 0,
        dw_flags: 0,
        w_show_window: 0,
        cb_reserved2: 0,
        lp_reserved2: std::ptr::null_mut(),
        h_std_input: 0,
        h_std_output: 0,
        h_std_error: 0,
    };

    let mut pi = win32::PROCESS_INFORMATION {
        h_process: 0,
        h_thread: 0,
        dw_process_id: 0,
        dw_thread_id: 0,
    };

    let created = win32::CreateProcessAsUserW(
        h_dup_token,
        std::ptr::null(),
        cmd_line.as_mut_ptr(),
        std::ptr::null(),
        std::ptr::null(),
        0,
        win32::CREATE_NO_WINDOW | win32::CREATE_UNICODE_ENVIRONMENT,
        std::ptr::null(),
        std::ptr::null(),
        &si,
        &mut pi,
    );
    win32::CloseHandle(h_dup_token);

    if created == 0 {
        return None;
    }
    if pi.h_thread != 0 {
        win32::CloseHandle(pi.h_thread);
    }
    Some(pi.h_process)
}

#[cfg(target_os = "windows")]
fn is_msiexec_running() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq msiexec.exe", "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            text.lines().any(|line| {
                let lower = line.to_ascii_lowercase();
                if !lower.contains("msiexec.exe") {
                    return false;
                }
                // Ignore the idle Windows Installer service (msiserver) running in Session 0 ("Services").
                // Only pause the agent when an actual installer instance runs in a user session (> 0).
                let cols: Vec<&str> = line.split(',').map(|c| c.trim_matches('"').trim()).collect();
                if cols.len() >= 4 {
                    let sess_name = cols[2];
                    let sess_num = cols[3];
                    !sess_name.eq_ignore_ascii_case("Services") && sess_num != "0"
                } else {
                    false
                }
            })
        })
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn service_main(_argc: win32::Dword, _argv: *mut *mut u16) {
    let svc_name = to_wide("RaydropService");
    SERVICE_STATUS_HANDLE = win32::RegisterServiceCtrlHandlerW(svc_name.as_ptr(), service_ctrl_handler);
    if SERVICE_STATUS_HANDLE == 0 {
        return;
    }

    report_status(win32::SERVICE_START_PENDING, 0, 3000);
    report_status(
        win32::SERVICE_RUNNING,
        win32::SERVICE_ACCEPT_STOP | win32::SERVICE_ACCEPT_SHUTDOWN,
        0,
    );

    let mut current_agent: Option<(u32, win32::Handle, std::time::Instant)> = None;
    let exe_path = std::env::current_exe().ok();
    let mut last_exe_mtime = exe_path
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok());
    let mut rapid_exits: u32 = 0;

    while !SERVICE_STOP_FLAG.load(std::sync::atomic::Ordering::SeqCst) {
        if is_msiexec_running() {
            if let Some((_, h_proc, _)) = current_agent.take() {
                let _ = win32::TerminateProcess(h_proc, 0);
                let _ = win32::CloseHandle(h_proc);
            }
            std::thread::sleep(std::time::Duration::from_millis(3000));
            continue;
        }

        // Detect if raydrop.exe on disk was updated (e.g. MSI upgrade) and restart --system-agent cleanly
        let current_mtime = exe_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        let exe_updated = current_mtime.is_some() && current_mtime != last_exe_mtime;

        let active_session = win32::WTSGetActiveConsoleSessionId();
        if active_session != 0xFFFFFFFF {
            let need_spawn = match current_agent {
                None => true,
                Some((sid, h_proc, spawned_at)) => {
                    if sid != active_session || exe_updated {
                        let _ = win32::TerminateProcess(h_proc, 0);
                        let _ = win32::CloseHandle(h_proc);
                        current_agent = None;
                        last_exe_mtime = current_mtime;
                        rapid_exits = 0;
                        true
                    } else {
                        let mut code: win32::Dword = 0;
                        let _ = win32::GetExitCodeProcess(h_proc, &mut code);
                        if code != 259 {
                            // STILL_ACTIVE == 259
                            let _ = win32::CloseHandle(h_proc);
                            current_agent = None;
                            if spawned_at.elapsed() < std::time::Duration::from_secs(5) {
                                rapid_exits += 1;
                            } else {
                                rapid_exits = 0;
                            }
                            true
                        } else {
                            rapid_exits = 0;
                            false
                        }
                    }
                }
            };

            if need_spawn {
                if rapid_exits >= 3 {
                    std::thread::sleep(std::time::Duration::from_secs(15));
                    rapid_exits = 0;
                }
                if let Some(h_proc) = spawn_agent_in_session(active_session) {
                    current_agent = Some((active_session, h_proc, std::time::Instant::now()));
                }
            }
        }

        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

    if let Some((_, h_proc, _)) = current_agent {
        let _ = win32::TerminateProcess(h_proc, 0);
        let _ = win32::CloseHandle(h_proc);
    }

    report_status(win32::SERVICE_STOPPED, 0, 0);
}

/// Entrypoint when launched with `--service` by Windows SCM
pub fn run_windows_service() {
    #[cfg(target_os = "windows")]
    unsafe {
        let svc_name = to_wide("RaydropService");
        let table = [
            win32::SERVICE_TABLE_ENTRYW {
                lp_service_name: svc_name.as_ptr(),
                lp_service_proc: Some(service_main),
            },
            win32::SERVICE_TABLE_ENTRYW {
                lp_service_name: std::ptr::null(),
                lp_service_proc: None,
            },
        ];
        let _ = win32::StartServiceCtrlDispatcherW(table.as_ptr());
    }
}

/// Copies the user's current Raydrop database (`storage.db`) to `C:\ProgramData\Raydrop\Data`
/// so the SYSTEM service shares the exact same Device ID, Cloud Account, Contacts, and Remote PIN.
pub fn sync_config_to_system_service_dir() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if std::env::args().any(|a| a == "--system-agent") {
            return Ok(());
        }
        let user_dir = crate::db::storage::resolve_app_data_dir()?;
        let svc_data_dir = std::path::PathBuf::from(r"C:\ProgramData\Raydrop\Data");
        let svc_wv_dir = std::path::PathBuf::from(r"C:\ProgramData\Raydrop\WebView2");
        std::fs::create_dir_all(&svc_data_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&svc_wv_dir).map_err(|e| e.to_string())?;

        if let Ok(entries) = std::fs::read_dir(&user_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "storage.db" || (name.starts_with("storage_user_") && name.ends_with(".db")) {
                    let dst = svc_data_dir.join(&name);
                    let _ = std::fs::copy(entry.path(), &dst);
                }
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(())
    }
}

pub fn check_service_status() -> String {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if let Ok(out) = std::process::Command::new("sc")
            .args(["query", "RaydropService"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("RUNNING") {
                return "running".to_string();
            } else if out.status.success() {
                return "stopped".to_string();
            }
        }
        "not_installed".to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "unsupported".to_string()
    }
}

pub fn install_service_elevated() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let _ = sync_config_to_system_service_dir();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_escaped = exe.to_string_lossy().replace('\'', "''");
        let user_dir = crate::db::storage::resolve_app_data_dir().unwrap_or_default();
        let user_dir_escaped = user_dir.to_string_lossy().replace('\'', "''");

        let script_content = format!(
            "$ErrorActionPreference = 'Stop'\r\n\
             New-Item -ItemType Directory -Force -Path 'C:\\ProgramData\\Raydrop\\Data' | Out-Null\r\n\
             New-Item -ItemType Directory -Force -Path 'C:\\ProgramData\\Raydrop\\WebView2' | Out-Null\r\n\
             & icacls 'C:\\ProgramData\\Raydrop\\Data' /grant '*S-1-5-32-545:(OI)(CI)F' /T | Out-Null\r\n\
             if ($LASTEXITCODE -ne 0) {{ throw 'Failed to configure Raydrop service data permissions' }}\r\n\
             if (Test-Path '{user_dir}') {{\r\n\
               Get-ChildItem -Path '{user_dir}' -Filter 'storage*.db' | ForEach-Object {{\r\n\
                 Copy-Item -Force $_.FullName (Join-Path 'C:\\ProgramData\\Raydrop\\Data' $_.Name)\r\n\
               }}\r\n\
             }}\r\n\
             $existing = Get-Service -Name 'RaydropService' -ErrorAction SilentlyContinue\r\n\
             if ($existing) {{\r\n\
               if ($existing.Status -ne 'Stopped') {{ Stop-Service -Name 'RaydropService' -Force; $existing = Get-Service -Name 'RaydropService'; $existing.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20)) }}\r\n\
               $existing.Close()\r\n\
               & sc.exe delete RaydropService | Out-Null\r\n\
               if ($LASTEXITCODE -ne 0) {{ throw 'Failed to remove the previous RaydropService' }}\r\n\
               $removed = $false\r\n\
               for ($i = 0; $i -lt 40; $i++) {{\r\n\
                 $remaining = Get-Service -Name 'RaydropService' -ErrorAction SilentlyContinue\r\n\
                 if (-not $remaining) {{ $removed = $true; break }}\r\n\
                 $remaining.Close()\r\n\
                 Start-Sleep -Milliseconds 250\r\n\
               }}\r\n\
               if (-not $removed) {{ throw 'The previous RaydropService is still being removed' }}\r\n\
             }}\r\n\
             $binPath = '\"{exe}\" --service'\r\n\
             New-Service -Name 'RaydropService' -BinaryPathName $binPath -DisplayName 'Raydrop Unattended Remote Service' -StartupType Automatic -Description 'Enables pre-login Windows Lock/PIN screen remote desktop access for Raydrop.' | Out-Null\r\n\
             Start-Service -Name 'RaydropService'\r\n\
             $installed = Get-Service -Name 'RaydropService'\r\n\
             $installed.WaitForStatus('Running', [TimeSpan]::FromSeconds(20))\r\n",
            user_dir = user_dir_escaped,
            exe = exe_escaped
        );

        let script_path = std::env::temp_dir().join("raydrop_install_service.ps1");
        std::fs::write(&script_path, script_content)
            .map_err(|e| format!("Failed to write service installer script: {e}"))?;
        let script_escaped = script_path.to_string_lossy().replace('\'', "''");

        let ps_launcher = format!(
            "$p = Start-Process powershell -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','{}') -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            script_escaped
        );

        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to elevate service installer: {e}"))?;

        let _ = std::fs::remove_file(&script_path);

        if out.status.success() && check_service_status() == "running" {
            Ok("Raydrop Windows Service installed and started! Pre-login PIN screen remote access is now active.".to_string())
        } else if out.status.success() && check_service_status() != "not_installed" {
            Ok("Raydrop Windows Service installed! Pre-login PIN screen remote access is configured.".to_string())
        } else {
            let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err_txt.is_empty() {
                Err("Service installation was cancelled or did not complete.".to_string())
            } else {
                Err(format!("Service installation failed: {err_txt}"))
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows Service is only supported on Windows.".to_string())
    }
}

pub fn uninstall_service_elevated() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let script_content = "$ErrorActionPreference = 'Stop'\r\n\
            $service = Get-Service -Name 'RaydropService' -ErrorAction SilentlyContinue\r\n\
            if ($service) {\r\n\
              if ($service.Status -ne 'Stopped') {\r\n\
                Stop-Service -Name 'RaydropService' -Force\r\n\
                $service = Get-Service -Name 'RaydropService'\r\n\
                $service.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))\r\n\
              }\r\n\
              $service.Close()\r\n\
              & sc.exe delete RaydropService | Out-Null\r\n\
              if ($LASTEXITCODE -ne 0) { throw 'Failed to remove RaydropService' }\r\n\
            }\r\n\
            exit 0\r\n";

        let script_path = std::env::temp_dir().join("raydrop_uninstall_service.ps1");
        std::fs::write(&script_path, script_content)
            .map_err(|e| format!("Failed to write service uninstaller script: {e}"))?;
        let script_escaped = script_path.to_string_lossy().replace('\'', "''");

        let ps_launcher = format!(
            "$p = Start-Process powershell -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','{}') -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            script_escaped
        );

        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to uninstall service: {e}"))?;

        let _ = std::fs::remove_file(&script_path);

        if out.status.success() && check_service_status() == "not_installed" {
            Ok("Raydrop Windows Service stopped and uninstalled.".to_string())
        } else {
            Err("Service uninstallation did not complete; RaydropService is still registered or elevated access was cancelled.".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows Service is only supported on Windows.".to_string())
    }
}
