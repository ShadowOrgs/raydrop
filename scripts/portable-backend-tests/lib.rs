// Compile and test the same backend used by the desktop application.
#[path = "../../src-tauri/src/remote_portable.rs"]
pub mod backend;

#[cfg(test)]
mod integration {
    use super::backend;
    use enigo::Mouse;

    // Run under xvfb-run on Linux, or with desktop permissions on macOS.
    #[test]
    #[ignore = "requires a desktop display"]
    fn native_mouse_and_capture_round_trip() {
        let bounds = backend::primary_bounds().unwrap();
        backend::move_absolute(bounds, 0.25, 0.25).unwrap();
        let expected = backend::pointer_position(bounds, 0.25, 0.25).unwrap();
        let actual = backend::with(|e| e.location().map_err(|e| e.to_string())).unwrap();
        assert_eq!(actual, expected);
        backend::key("Shift", "ShiftLeft", "down").unwrap();
        backend::key("A", "KeyA", "down").unwrap();
        backend::reset().unwrap();
        let held = backend::with(|e| Ok(e.held())).unwrap();
        assert!(held.0.is_empty() && held.1.is_empty());
        let recording = backend::Recording::start(Some(bounds)).unwrap();
        let frame = recording.frames.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(frame.width > 0 && frame.height > 0);
        assert_eq!(frame.raw.len(), frame.width as usize * frame.height as usize * 4);
        drop(recording);
        let recording = backend::Recording::start(Some(bounds)).unwrap();
        assert!(recording.frames.recv_timeout(std::time::Duration::from_secs(10)).is_ok());
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run inside dbus-run-session without a desktop portal"]
    fn wayland_denial_never_falls_back_to_x11_input() {
        assert!(backend::wayland::active());
        assert!(backend::wayland::recording().is_err());
        assert!(backend::wayland::move_absolute(0.5, 0.5).is_err());
        assert!(backend::wayland::key("a", "KeyA", "down").is_err());
        backend::wayland::reset().unwrap();
        backend::wayland::close();
    }
}
