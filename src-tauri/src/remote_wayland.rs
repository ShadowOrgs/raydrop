//! One consented RemoteDesktop + ScreenCast portal session owns both pixels and input.
//! No XWayland injection and no root/uinput device is used.
use ashpd::desktop::{
    remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions},
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
    Session,
};
use std::{collections::HashSet, sync::{Arc, Mutex, OnceLock}, time::Duration};
static SESSION_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Portal {
    runtime: tokio::runtime::Runtime,
    desktop: RemoteDesktop,
    session: Session<RemoteDesktop>,
    node: u32,
    size: (i32, i32),
    held: Mutex<(HashSet<i32>, HashSet<i32>)>,
}

fn slot() -> &'static Mutex<Option<Arc<Portal>>> {
    static SESSION: OnceLock<Mutex<Option<Arc<Portal>>>> = OnceLock::new();
    SESSION.get_or_init(|| Mutex::new(None))
}

pub fn active() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
}

impl Portal {
    fn run<T>(&self, future: impl std::future::Future<Output = Result<T, ashpd::Error>>) -> Result<T, String> {
        let _runtime = self.runtime.enter();
        pollster::block_on(async { tokio::time::timeout(Duration::from_secs(5), future).await })
            .map_err(|_| "Wayland portal input timed out".to_string())?.map_err(|e| e.to_string())
    }
}

fn current() -> Result<Arc<Portal>, String> {
    slot().lock().map_err(|e| e.to_string())?.clone()
        .ok_or("Allow screen sharing and remote control in the host's Wayland permission dialog first".into())
}

fn open() -> Result<Arc<Portal>, String> {
    if let Some(portal) = slot().lock().map_err(|e| e.to_string())?.as_ref() { return Ok(portal.clone()); }
    let epoch = SESSION_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all()
        .build().map_err(|e| e.to_string())?;
    let (desktop, session, node, size) = {
        let _enter = runtime.enter();
        pollster::block_on(async {
            let desktop = RemoteDesktop::new().await?;
            let cast = Screencast::new().await?;
            let session = desktop.create_session(Default::default()).await?;
            desktop.select_devices(&session, SelectDevicesOptions::default()
                .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)).await?.response()?;
            cast.select_sources(&session, SelectSourcesOptions::default()
                .set_sources(SourceType::MONITOR).set_multiple(false)
                .set_cursor_mode(CursorMode::EMBEDDED)).await?.response()?;
            let response = desktop.start(&session, None, Default::default()).await?.response()?;
            if !response.devices().contains(DeviceType::KEYBOARD | DeviceType::POINTER) {
                let _ = session.close().await;
                return Err(ashpd::Error::NoResponse);
            }
            let stream = response.streams().first().ok_or(ashpd::Error::NoResponse)?;
            let node = stream.pipe_wire_node_id();
            let size = stream.size().filter(|(w,h)| *w > 0 && *h > 0).ok_or(ashpd::Error::NoResponse)?;
            Ok::<_, ashpd::Error>((desktop, session, node, size))
        }).map_err(|e| format!("Wayland remote desktop permission was denied or is unavailable: {e}"))?
    };
    let portal = Arc::new(Portal { runtime, desktop, session, node, size, held: Mutex::new(Default::default()) });
    let mut slot = slot().lock().map_err(|e| e.to_string())?;
    if SESSION_EPOCH.load(std::sync::atomic::Ordering::Acquire) != epoch {
        let _ = portal.run(portal.session.close());
        return Err("The remote session ended while desktop permission was pending".into());
    }
    *slot = Some(portal.clone());
    Ok(portal)
}

pub fn close() {
    SESSION_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    if let Ok(mut slot) = slot().lock() {
        if let Some(portal) = slot.take() {
            let _ = portal.run(portal.session.close());
            // Runtime drop must not block a Tauri async worker.
            std::thread::spawn(move || drop(portal));
        }
    }
}

pub fn display() -> Result<super::Display, String> {
    let p = current()?;
    Ok(super::Display { id: p.node.to_string(), name: "Shared Wayland display".into(),
        bounds: (0, 0, p.size.0, p.size.1), primary: true })
}

pub fn move_absolute(x: f32, y: f32) -> Result<(), String> {
    if !x.is_finite() || !y.is_finite() { return Err("Invalid pointer coordinates".into()); }
    let p = current()?;
    p.run(p.desktop.notify_pointer_motion_absolute(&p.session, p.node,
        x.clamp(0.,1.) as f64 * (p.size.0 - 1) as f64,
        y.clamp(0.,1.) as f64 * (p.size.1 - 1) as f64, Default::default()))
}

pub fn move_relative(dx: i32, dy: i32) -> Result<(), String> {
    let p = current()?;
    p.run(p.desktop.notify_pointer_motion(&p.session, dx as f64, dy as f64, Default::default()))
}

fn states(action: &str) -> Result<&'static [KeyState], String> {
    match action {
        "down" => Ok(&[KeyState::Pressed]), "up" => Ok(&[KeyState::Released]),
        "press" | "click" => Ok(&[KeyState::Pressed, KeyState::Released]),
        _ => Err("Invalid remote input action".into()),
    }
}

pub fn button(button: &str, action: &str) -> Result<(), String> {
    let code = match button { "left" | "0" => 272, "right" | "2" => 273,
        "middle" | "1" => 274, _ => return Err("Unsupported pointer button".into()) };
    let p = current()?;
    for state in states(action)? {
        p.run(p.desktop.notify_pointer_button(&p.session, code, *state, Default::default()))?;
        let mut held = p.held.lock().map_err(|e| e.to_string())?;
        if *state == KeyState::Pressed { held.1.insert(code); } else { held.1.remove(&code); }
    }
    Ok(())
}

pub fn wheel(delta: i32) -> Result<(), String> {
    let p = current()?;
    p.run(p.desktop.notify_pointer_axis_discrete(&p.session, Axis::Vertical, delta.signum(), Default::default()))
}

fn keysym(key: &str, code: &str) -> Result<i32, String> {
    if code.len() == 4 && code.starts_with("Key") && code.as_bytes()[3].is_ascii_uppercase() {
        return Ok(code.as_bytes()[3].to_ascii_lowercase() as i32);
    }
    if code.len() == 6 && code.starts_with("Digit") && code.as_bytes()[5].is_ascii_digit() {
        return Ok(code.as_bytes()[5] as i32);
    }
    Ok(match key {
        "Control" => 0xffe3, "Shift" => 0xffe1, "Alt" => 0xffe9, "Meta" => 0xffeb,
        "Enter" => 0xff0d, "Tab" => 0xff09, "Escape" => 0xff1b, "Backspace" => 0xff08, "Delete" => 0xffff,
        "ArrowLeft" => 0xff51, "ArrowUp" => 0xff52, "ArrowRight" => 0xff53, "ArrowDown" => 0xff54,
        "Home" => 0xff50, "End" => 0xff57, "PageUp" => 0xff55, "PageDown" => 0xff56,
        k if k.starts_with('F') && k[1..].parse::<u32>().is_ok_and(|n| (1..=12).contains(&n)) => 0xffbd + k[1..].parse::<i32>().unwrap(),
        k if k.chars().count() == 1 => { let n = k.chars().next().unwrap() as i32; if n <= 255 { n } else { 0x01000000 | n } },
        _ => return Err(format!("Unsupported Wayland key: {key}")),
    })
}

pub fn key(key: &str, code: &str, action: &str) -> Result<(), String> {
    let sym = keysym(key, code)?;
    let p = current()?;
    for state in states(action)? {
        p.run(p.desktop.notify_keyboard_keysym(&p.session, sym, *state, Default::default()))?;
        let mut held = p.held.lock().map_err(|e| e.to_string())?;
        if *state == KeyState::Pressed { held.0.insert(sym); } else { held.0.remove(&sym); }
    }
    Ok(())
}

pub fn reset() -> Result<(), String> {
    let p = match current() { Ok(p) => p, Err(_) => return Ok(()) };
    let (keys, buttons) = p.held.lock().map_err(|e| e.to_string())?.clone();
    let mut failure = None;
    for key in keys { if let Err(e) = p.run(p.desktop.notify_keyboard_keysym(&p.session, key, KeyState::Released, Default::default())) { failure = Some(e); } }
    for button in buttons { if let Err(e) = p.run(p.desktop.notify_pointer_button(&p.session, button, KeyState::Released, Default::default())) { failure = Some(e); } }
    if failure.is_none() { *p.held.lock().map_err(|e| e.to_string())? = Default::default(); }
    failure.map_or(Ok(()), Err)
}

/// Convert a padded PipeWire frame without reading beyond the supplied buffer.
fn rgba_rows(data: &[u8], offset: usize, stride: usize, w: u32, h: u32, bgr: bool) -> Option<Vec<u8>> {
    let row = (w as usize).checked_mul(4)?;
    if w == 0 || h == 0 || stride < row { return None; }
    let end = offset.checked_add(stride.checked_mul(h as usize - 1)?)?.checked_add(row)?;
    if end > data.len() { return None; }
    let mut result = Vec::with_capacity(row.checked_mul(h as usize)?);
    for y in 0..h as usize { result.extend_from_slice(&data[offset+y*stride..offset+y*stride+row]); }
    for pixel in result.chunks_exact_mut(4) { if bgr { pixel.swap(0,2); } pixel[3] = 255; }
    Some(result)
}

pub struct Capture {
    stop: pipewire::channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

pub fn recording() -> Result<(Capture, std::sync::mpsc::Receiver<xcap::Frame>), String> {
    let portal = open()?;
    let fd = portal.run(async { Screencast::new().await?.open_pipe_wire_remote(&portal.session, Default::default()).await })?;
    let node = portal.node;
    let (frames, receiver) = std::sync::mpsc::sync_channel(2);
    let (ready, started) = std::sync::mpsc::sync_channel(1);
    let (stop, stopped) = pipewire::channel::channel();
    let thread = std::thread::spawn(move || {
        let result = pipewire_frames(fd, node, frames, ready.clone(), stopped);
        if let Err(e) = result { let _ = ready.send(Err(e)); }
    });
    match started.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok((Capture { stop, thread: Some(thread) }, receiver)),
        result => { let _ = stop.send(()); Err(match result { Ok(Err(e)) => e, _ => "PipeWire stream startup timed out".into() }) }
    }
}

fn pipewire_frames(fd: std::os::fd::OwnedFd, node: u32,
    frames: std::sync::mpsc::SyncSender<xcap::Frame>,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
    stopped: pipewire::channel::Receiver<()>) -> Result<(), String> {
    use pipewire::{context::ContextRc, main_loop::MainLoopRc, properties,
        spa::{param::{ParamType, format::{FormatProperties, MediaType, MediaSubtype}, video::{VideoFormat, VideoInfoRaw}},
            pod::{self, Pod, serialize::PodSerializer}, utils::{Direction, SpaTypes}},
        stream::{StreamFlags, StreamRc}};
    pipewire::init();
    let main_loop = MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = ContextRc::new(&main_loop, None).map_err(|e| e.to_string())?;
    let core = context.connect_fd_rc(fd, None).map_err(|e| e.to_string())?;
    let stream = StreamRc::new(core, "Raydrop Remote Desktop", properties::properties! {
        "media.type" => "Video", "media.category" => "Capture", "media.role" => "Screen",
    }).map_err(|e| e.to_string())?;
    let _listener = stream.add_local_listener_with_user_data(VideoInfoRaw::default())
        .param_changed(|_, format, id, param| {
            if id == ParamType::Format.as_raw() { if let Some(param) = param { let _ = format.parse(param); } }
        })
        .process(move |stream, format| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return; };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else { return; };
            let offset = data.chunk().offset() as usize;
            let stride = data.chunk().stride();
            if stride <= 0 { return; }
            let Some(bytes) = data.data() else { return; };
            let size = format.size();
            let bgr = match format.format() { VideoFormat::RGBA | VideoFormat::RGBx => false,
                VideoFormat::BGRx | VideoFormat::BGRA => true, _ => return };
            if let Some(raw) = rgba_rows(bytes, offset, stride as usize, size.width, size.height, bgr) {
                let _ = frames.try_send(xcap::Frame::new(size.width, size.height, raw));
            }
        }).register().map_err(|e| e.to_string())?;
    let object = pod::object!(SpaTypes::ObjectParamFormat, ParamType::EnumFormat,
        pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(FormatProperties::VideoFormat, Choice, Enum, Id,
            VideoFormat::RGBA, VideoFormat::RGBA, VideoFormat::RGBx, VideoFormat::BGRx, VideoFormat::BGRA));
    let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &pod::Value::Object(object))
        .map_err(|e| e.to_string())?.0.into_inner();
    let mut params = [Pod::from_bytes(&bytes).ok_or("Invalid PipeWire format")?];
    stream.connect(Direction::Input, Some(node), StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS, &mut params)
        .map_err(|e| e.to_string())?;
    let quit = main_loop.clone();
    let _control = stopped.attach(main_loop.loop_(), move |_| quit.quit());
    let _ = ready.send(Ok(()));
    main_loop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pipewire_stride_padding_and_bgr_are_handled() {
        let bytes = [99, 3,2,1,0, 9,9,9,9, 6,5,4,0];
        assert_eq!(rgba_rows(&bytes, 1, 8, 1, 2, true).unwrap(), [1,2,3,255,4,5,6,255]);
        assert!(rgba_rows(&bytes, 1, 8, 2, 2, true).is_none());
        assert!(rgba_rows(&bytes, 0, 1, 1, 1, false).is_none());
    }
    #[test]
    fn portal_key_identity_survives_modifier_release() {
        assert_eq!(keysym("A", "KeyA").unwrap(), keysym("a", "KeyA").unwrap());
        assert_eq!(keysym("!", "Digit1").unwrap(), keysym("1", "Digit1").unwrap());
    }
}
