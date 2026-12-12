#[cfg(target_os = "linux")]
#[path = "remote_wayland.rs"]
pub mod wayland;
// Native host backend shared by macOS and Linux. No WebView state is stored here.
use enigo::{Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct Display {
    pub id: String,
    pub name: String,
    pub bounds: (i32, i32, i32, i32),
    pub primary: bool,
}

pub fn displays() -> Result<Vec<Display>, String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::display().map(|d| vec![d]); }
    xcap::Monitor::all().map_err(|e| e.to_string())?.into_iter().map(|m| {
        Ok(Display {
            id: m.id().map_err(|e| e.to_string())?.to_string(),
            name: m.friendly_name().map_err(|e| e.to_string())?,
            bounds: (m.x().map_err(|e| e.to_string())?, m.y().map_err(|e| e.to_string())?,
                m.width().map_err(|e| e.to_string())? as i32, m.height().map_err(|e| e.to_string())? as i32),
            primary: m.is_primary().map_err(|e| e.to_string())?,
        })
    }).collect()
}

pub fn primary_bounds() -> Result<(i32, i32, i32, i32), String> {
    let displays = displays()?;
    displays.iter().find(|m| m.primary).or(displays.first()).map(|m| m.bounds)
        .ok_or_else(|| "No desktop display is available".into())
}

pub fn pointer_position(bounds: (i32, i32, i32, i32), x: f32, y: f32) -> Result<(i32, i32), String> {
    let (ox, oy, w, h) = bounds;
    if !x.is_finite() || !y.is_finite() || w <= 0 || h <= 0 { return Err("Invalid remote pointer geometry".into()); }
    Ok((ox + (x.clamp(0., 1.) * (w - 1) as f32).round() as i32,
        oy + (y.clamp(0., 1.) * (h - 1) as f32).round() as i32))
}

pub fn with<T>(f: impl FnOnce(&mut Enigo) -> Result<T, String>) -> Result<T, String> {
    static ENGINE: OnceLock<Mutex<Option<Enigo>>> = OnceLock::new();
    let mut slot = ENGINE.get_or_init(|| Mutex::new(None)).lock().map_err(|e| e.to_string())?;
    if slot.is_none() {
        let settings = Settings { linux_delay: 0, ..Settings::default() };
        *slot = Some(Enigo::new(&settings).map_err(|e| format!("Native input unavailable. Allow Accessibility access on macOS or check the desktop input session: {e}"))?);
    }
    f(slot.as_mut().unwrap())
}

fn direction(action: &str) -> Result<Direction, String> {
    match action { "down" => Ok(Direction::Press), "up" => Ok(Direction::Release),
        "click" | "press" => Ok(Direction::Click), _ => Err("Invalid input action".into()) }
}

pub fn move_absolute(bounds: (i32, i32, i32, i32), x: f32, y: f32) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::move_absolute(x, y); }
    let (x, y) = pointer_position(bounds, x, y)?;
    with(|e| e.move_mouse(x, y, Coordinate::Abs).map_err(|e| e.to_string()))
}

pub fn button(button: &str, action: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::button(button, action); }
    let b = match button { "left" | "0" => Button::Left, "right" | "2" => Button::Right,
        "middle" | "1" => Button::Middle, _ => return Err("Unsupported mouse button".into()) };
    let d = direction(action)?;
    with(|e| e.button(b, d).map_err(|e| e.to_string()))
}

fn key_value(key: &str, code: &str) -> Result<Key, String> {
    // Physical letters keep shortcut press/release pairs stable across Shift changes.
    if code.len() == 4 && code.starts_with("Key") && code.as_bytes()[3].is_ascii_uppercase() {
        return Ok(Key::Unicode((code.as_bytes()[3] as char).to_ascii_lowercase()));
    }
    if code.len() == 6 && code.starts_with("Digit") && code.as_bytes()[5].is_ascii_digit() {
        return Ok(Key::Unicode(code.as_bytes()[5] as char));
    }
    Ok(match key {
        "Control" => Key::Control, "Shift" => Key::Shift, "Alt" => Key::Alt, "Meta" => Key::Meta,
        "Enter" => Key::Return, "Tab" => Key::Tab, "Escape" => Key::Escape, "Backspace" => Key::Backspace, "Delete" => Key::Delete,
        "ArrowLeft" => Key::LeftArrow, "ArrowRight" => Key::RightArrow, "ArrowUp" => Key::UpArrow, "ArrowDown" => Key::DownArrow,
        "Home" => Key::Home, "End" => Key::End, "PageUp" => Key::PageUp, "PageDown" => Key::PageDown,
        "F1" => Key::F1, "F2" => Key::F2, "F3" => Key::F3, "F4" => Key::F4, "F5" => Key::F5, "F6" => Key::F6,
        "F7" => Key::F7, "F8" => Key::F8, "F9" => Key::F9, "F10" => Key::F10, "F11" => Key::F11, "F12" => Key::F12,
        s if s.chars().count() == 1 => Key::Unicode(s.chars().next().unwrap()),
        _ => return Err(format!("Unsupported remote key: {key}")),
    })
}

pub fn key(key: &str, code: &str, action: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::key(key, code, action); }
    let k = key_value(key, code)?;
    let d = direction(action)?;
    with(|e| e.key(k, d).map_err(|e| e.to_string()))
}

pub fn reset() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::reset(); }
    with(|e| {
        // Release every remotely held key, not only modifiers (e.g. held W in games).
        let (keys, raw) = e.held();
        let mut failure = None;
        for k in keys { if let Err(e) = e.key(k, Direction::Release) { failure = Some(e.to_string()); } }
        for k in raw { if let Err(e) = e.raw(k, Direction::Release) { failure = Some(e.to_string()); } }
        for b in [Button::Left, Button::Right, Button::Middle] {
            if let Err(e) = e.button(b, Direction::Release) { failure = Some(e.to_string()); }
        }
        failure.map_or(Ok(()), Err)
    })
}

pub fn shortcut(shortcut: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() {
        let keys = match shortcut { "copy" | "ctrl_c" => ["Control", "c"], "paste" | "ctrl_v" => ["Control", "v"],
            "select_all" | "ctrl_a" => ["Control", "a"], "alt_tab" => ["Alt", "Tab"], "win_d" => ["Meta", "d"],
            _ => return Err(format!("Unsupported Wayland shortcut: {shortcut}")) };
        let result = (|| { for k in keys { wayland::key(k, "", "down")?; } Ok(()) })();
        for k in keys.into_iter().rev() { let _ = wayland::key(k, "", "up"); }
        return result;
    }
    #[cfg(target_os = "macos")]
    let command = Key::Meta;
    #[cfg(not(target_os = "macos"))]
    let command = Key::Control;
    let keys = match shortcut {
        "copy" | "ctrl_c" => vec![command, Key::Unicode('c')],
        "paste" | "ctrl_v" => vec![command, Key::Unicode('v')],
        "select_all" | "ctrl_a" => vec![command, Key::Unicode('a')],
        "alt_tab" => vec![Key::Alt, Key::Tab],
        "win_d" => vec![Key::Meta, Key::Unicode('d')],
        _ => return Err(format!("Unsupported shortcut on this host: {shortcut}")),
    };
    with(|e| {
        let mut error = None;
        for &k in &keys { if let Err(e) = e.key(k, Direction::Press) { error = Some(e.to_string()); break; } }
        for &k in keys.iter().rev() { if let Err(e) = e.key(k, Direction::Release) { error = Some(e.to_string()); } }
        error.map_or(Ok(()), Err)
    })
}

pub struct Recording {
    recorder: Option<xcap::VideoRecorder>,
    #[cfg(target_os = "linux")]
    _wayland: Option<wayland::Capture>,
    #[cfg(target_os = "linux")]
    _x11: Option<X11Capture>,
    pub frames: std::sync::mpsc::Receiver<xcap::Frame>,
}

impl Recording {
    pub fn start(bounds: Option<(i32, i32, i32, i32)>) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        if wayland::active() {
            let (capture, frames) = wayland::recording()?;
            return Ok(Self { recorder: None, _wayland: Some(capture), _x11: None, frames });
        }
        // Request native input permission before accepting a video-only session
        // that the remote user would be unable to control.
        with(|_| Ok(()))?;
        let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
        let monitor = if let Some((x, y, _, _)) = bounds {
            monitors.iter().find(|m| m.x().ok() == Some(x) && m.y().ok() == Some(y))
        } else { monitors.iter().find(|m| m.is_primary().unwrap_or(false)).or(monitors.first()) }
            .ok_or("The selected display is no longer available")?;
        #[cfg(target_os = "macos")]
        let (recorder, frames) = monitor.video_recorder_with_options(xcap::VideoRecorderOptions::default()
            .fps(30).excludes_own_windows(false)).map_err(|e| e.to_string())?;
        #[cfg(target_os = "linux")]
        {
            let monitor = monitor.clone();
            let (frames, receiver) = std::sync::mpsc::sync_channel(2);
            let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let active = running.clone();
            let thread = std::thread::spawn(move || {
                while active.load(std::sync::atomic::Ordering::Acquire) {
                    let started = std::time::Instant::now();
                    match monitor.capture_image() {
                        Ok(image) => { let _ = frames.try_send(xcap::Frame::new(image.width(), image.height(), image.into_raw())); }
                        Err(_) => break,
                    }
                    std::thread::sleep(std::time::Duration::from_millis(33).saturating_sub(started.elapsed()));
                }
            });
            return Ok(Self { recorder: None, frames: receiver, _wayland: None,
                _x11: Some(X11Capture { running, thread: Some(thread) }) });
        }
        #[cfg(target_os = "macos")]
        {
            recorder.start().map_err(|e| e.to_string())?;
            Ok(Self { recorder: Some(recorder), frames })
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) { if let Some(recorder) = &self.recorder { let _ = recorder.stop(); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_handles_negative_monitor_origins_and_edges() {
        assert_eq!(pointer_position((-1920, -200, 1920, 1080), 0., 0.).unwrap(), (-1920, -200));
        assert_eq!(pointer_position((-1920, -200, 1920, 1080), 1., 1.).unwrap(), (-1, 879));
        assert!(pointer_position((0, 0, 0, 1), 0., 0.).is_err());
        assert!(pointer_position((0, 0, 1, 1), f32::NAN, 0.).is_err());
    }
    #[test]
    fn shifted_key_releases_use_the_same_identity() {
        assert_eq!(key_value("A", "KeyA").unwrap(), key_value("a", "KeyA").unwrap());
        assert_eq!(key_value("!", "Digit1").unwrap(), key_value("1", "Digit1").unwrap());
        assert!(key_value("F12", "F12").is_ok());
    }
}

pub fn move_relative(dx: i32, dy: i32) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::move_relative(dx, dy); }
    with(|e| e.move_mouse(dx, dy, Coordinate::Rel).map_err(|e| e.to_string()))
}
pub fn wheel(delta: i32) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if wayland::active() { return wayland::wheel(delta); }
    with(|e| e.scroll(delta.signum(), enigo::Axis::Vertical).map_err(|e| e.to_string()))
}

#[cfg(target_os = "linux")]
struct X11Capture {
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
#[cfg(target_os = "linux")]
impl Drop for X11Capture {
    fn drop(&mut self) {
        self.running.store(false, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}
