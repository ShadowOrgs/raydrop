//! Real Win32 delivery test. Run only in the isolated CI desktop, not on a user's PC.
use crate::{remote_mouse_packet, win_service};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

#[repr(C)]
struct Point { x: i32, y: i32 }
#[repr(C)]
struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)]
struct Message { hwnd: isize, message: u32, wparam: usize, lparam: isize, time: u32, pt: Point, private: u32 }
#[repr(C)]
struct WindowClass {
    style: u32, proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
    class_extra: i32, window_extra: i32, instance: isize, icon: isize,
    cursor: isize, background: isize, menu: *const u16, name: *const u16,
}
#[repr(C)]
struct MouseInput { dx: i32, dy: i32, data: u32, flags: u32, time: u32, extra: usize }
#[repr(C)]
struct Input { kind: u32, mouse: MouseInput }

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn UnregisterClassW(name: *const u16, instance: isize) -> i32;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, instance: isize, param: isize) -> isize;
    fn DestroyWindow(window: isize) -> i32;
    fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    fn PeekMessageW(message: *mut Message, window: isize, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetClientRect(window: isize, rect: *mut Rect) -> i32;
    fn ClientToScreen(window: isize, point: *mut Point) -> i32;
    fn SetForegroundWindow(window: isize) -> i32;
    fn SetWindowPos(window: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn ShowWindow(window: isize, command: i32) -> i32;
    fn EnumDisplayMonitors(dc: isize, clip: *const Rect,
        callback: unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32, data: isize) -> i32;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
}
#[link(name = "kernel32")]
extern "system" { fn GetModuleHandleW(name: *const u16) -> isize; }

static DOWNS: AtomicU32 = AtomicU32::new(0);
static UPS: AtomicU32 = AtomicU32::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
unsafe extern "system" fn monitor_rect(_monitor: isize, _dc: isize, rect: *mut Rect, data: isize) -> i32 {
    let out = &mut *(data as *mut Vec<(i32, i32, i32, i32)>);
    let rect = &*rect;
    out.push((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top));
    1
}
unsafe extern "system" fn window_proc(window: isize, message: u32, w: usize, l: isize) -> isize {
    if window == TARGET.load(Ordering::SeqCst) {
        if message == 0x0201 { DOWNS.fetch_add(1, Ordering::SeqCst); }
        if message == 0x0202 {
            let up = UPS.fetch_add(1, Ordering::SeqCst) + 1;
            println!("DELIVERED:{},{}", DOWNS.load(Ordering::SeqCst), up);
        }
    }
    DefWindowProcW(window, message, w, l)
}
fn pump(duration: std::time::Duration) {
    let until = std::time::Instant::now() + duration;
    while std::time::Instant::now() < until {
        unsafe {
            let mut msg: Message = std::mem::zeroed();
            while PeekMessageW(&mut msg, 0, 0, 0, 1) != 0 { TranslateMessage(&msg); DispatchMessageW(&msg); }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
struct TestWindows { target: isize, main: isize, instance: isize, name: Vec<u16> }
impl Drop for TestWindows {
    fn drop(&mut self) { unsafe {
        DestroyWindow(self.target); DestroyWindow(self.main);
        UnregisterClassW(self.name.as_ptr(), self.instance);
    } }
}

fn create_target_windows() -> TestWindows {
    let _dpi = win_service::PhysicalDpiGuard::new();
    let name: Vec<u16> = "RaydropIsolatedInputTest\0".encode_utf16().collect();
    let windows = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WindowClass { style: 0, proc: window_proc, class_extra: 0, window_extra: 0,
            instance, icon: 0, cursor: 0, background: 6, menu: std::ptr::null(), name: name.as_ptr() };
        assert_ne!(RegisterClassW(&class), 0);
        let target = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0x10cf0000, 40, 40, 320, 240, 0, 0, instance, 0);
        let main = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0x10cf0000, 450, 40, 320, 240, 0, 0, instance, 0);
        assert_ne!(target, 0); assert_ne!(main, 0);
        TARGET.store(target, Ordering::SeqCst);
        TestWindows { target, main, instance, name }
    };
    windows
}

#[test]
#[ignore = "internal child-process fixture; use only through the isolated delivery test"]
fn target_window_server() {
    let windows = create_target_windows();
    println!("READY:{},{}", windows.target, windows.main);
    pump(std::time::Duration::from_secs(30));
}

struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

#[test]
#[ignore = "moves and clicks the isolated CI desktop; do not run on a user's desktop"]
fn click_messages_survive_host_window_state_changes() {
    use std::io::BufRead;
    assert_eq!(std::mem::size_of::<Input>(), 40);
    let mut child = ChildGuard(std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "native_delivery::target_window_server", "--ignored", "--nocapture"])
        .stdout(std::process::Stdio::piped()).spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { for line in std::io::BufReader::new(stdout).lines() {
        if tx.send(line.unwrap()).is_err() { break; }
    } });
    let ready = loop {
        let line = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("child window did not become ready");
        if let Some((_, ready)) = line.split_once("READY:") { break ready.to_string(); }
    };
    let (target, main) = ready.split_once(',').unwrap();
    let target: isize = target.parse().unwrap();
    let main: isize = main.parse().unwrap();
    let mut expected_count = 0;
    for state in [1, 6, 3, 0, 1] { // shown, minimized, maximized, hidden, restored
        unsafe {
            ShowWindow(main, state);
            SetWindowPos(target, -1, 40, 40, 320, 240, 0x40);
            SetForegroundWindow(target);
        }
        pump(std::time::Duration::from_millis(100));
        let _dpi = win_service::PhysicalDpiGuard::new();
        let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        let mut origin = Point { x: 0, y: 0 };
        unsafe { assert_ne!(GetClientRect(target, &mut rect), 0); assert_ne!(ClientToScreen(target, &mut origin), 0); }
        let bounds = (origin.x, origin.y, rect.right, rect.bottom);
        let sent = win_service::with_active_input_desktop(move || unsafe {
            let mut rectangles = Vec::new();
            assert_ne!(EnumDisplayMonitors(0, std::ptr::null(), monitor_rect, &mut rectangles as *mut Vec<_> as isize), 0);
            let desktop = remote_mouse_packet::desktop_bounds(&rectangles).unwrap();
            let position = remote_mouse_packet::absolute_move(bounds, desktop, 0.5, 0.5).unwrap();
            let packets = remote_mouse_packet::button_packets("left", "click", Some(Ok(position))).unwrap();
            let inputs: Vec<Input> = packets.iter().map(|p| Input { kind: 0,
                mouse: MouseInput { dx: p.x, dy: p.y, data: p.data, flags: p.flags, time: 0, extra: 0 } }).collect();
            for vk in [0x12, 0x11, 0x10, 0x5b] { keybd_event(vk, 0, 2, 0); }
            SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<Input>() as i32)
        }).unwrap();
        assert_eq!(sent, 3, "native injection failed: {}", win_service::input_desktop_diagnostics());
        expected_count += 1;
        let delivered = loop {
            let line = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("target process did not receive the click");
            if let Some((_, counts)) = line.split_once("DELIVERED:") { break counts.to_string(); }
        };
        assert_eq!(delivered, format!("{expected_count},{expected_count}"), "state {state}: missing cross-process button transition");
    }
}
