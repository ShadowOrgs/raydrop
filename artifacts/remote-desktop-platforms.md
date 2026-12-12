# Remote desktop host changes (1.3.8)

## Ownership

Windows, macOS and Linux desktop sessions are assigned to the `remote-engine`
WebView. The main window displays mirrored session state. Startup authentication
waits for the engine; it cannot silently establish a host session in the UI.
Only the engine window may start or stop the native capture command. Main-window
layout changes do not restart the host encoder. Quit still ends the process.

Native capture and input stay in Rust. The separate engine WebView owns WebRTC;
it is **not** an independent service process. Renderer/process crashes still
require reconnecting.

## Platform backends

| Platform | Capture | Input | Consent / restrictions |
|---|---|---|---|
| Windows | Existing GDI desktop capture | Dedicated native input worker | Service/system-agent required for pre-login/Winlogon access; existing authentication retained |
| macOS 12.3+ | ScreenCaptureKit via XCap | CoreGraphics via Enigo | Local Screen Recording and Accessibility permissions required; login/FileVault control is not implemented |
| Linux X11 | Native display screenshots on a bounded worker | X11 via Enigo | Access to the logged-in user's X server required |
| Linux Wayland | PipeWire from ScreenCast portal | RemoteDesktop portal | One locally approved session owns both the shared monitor and input; no XWayland fallback; remote control of the login/lock screen is not promised |

Wayland shares one monitor selected by the host in the portal. Only that granted
display is exposed to the viewer. Selecting another display requires ending the
sharing session and granting a new one. PipeWire decoding respects row stride,
offset, and RGBA/BGR channel order. Frame queues are bounded and workers stop on
teardown. Pending permission must not activate a session that has already ended.

Desktop text quality preserves resolution (Windows up to 4K), increases native
JPEG quality, and prioritizes resolution over frame rate in desktop mode. This
costs more CPU/bandwidth. Canvas fallback explicitly requests captured frames.

## Checks

- Windows frontend build and Rust desktop check.
- Production native input worker tests: `scripts/native-input-tests.rs`.
- JS input queue regression tests: `scripts/remote-input.test.mjs`.
- Portable backend unit tests compile the production modules directly.
- Linux Xvfb integration: move pointer, release held keys, read a captured frame,
  stop capture and start another one.
- Isolated D-Bus denial test: missing Wayland portal fails without X11 injection.
- Backend cross-compilation for Apple Silicon and Intel macOS.
- CI workflow: `.github/workflows/remote-desktop-checks.yml`, including a complete
  application check on an actual macOS runner. Workflow creation does not mean
  it has been run.

## Manual acceptance still required

1. Two Windows PCs: repeated host minimize/maximize/close-to-tray and viewer
   fullscreen transitions, including a held mouse drag.
2. Windows service: reboot to PIN screen, connect, enter PIN, lock/unlock, and
   reconnect. Do not regard desktop-worker unit tests as proof of PIN login.
3. Actual Mac: grant/revoke both permissions, test Retina and secondary displays,
   hide/minimize/close the main app, reconnect, type and use Command shortcuts.
4. GNOME/KDE Wayland: approve/deny/revoke the portal, verify the selected monitor,
   input, padded PipeWire frames, and reconnect without duplicate sessions.
5. Low bandwidth: confirm readable desktop text and acceptable input latency.

No macOS or Wayland hardware session has been verified from this Windows chat.

## Results from this session

- Windows: production frontend and release build succeeded; MSI ProductVersion
  verified as 1.3.8. MSI SHA256:
  `7D3406E3CB29FD59AF8B03C7FDF3B0424983841DB232592BC09AB9D5E347281E`.
- Linux: complete desktop library `cargo check` succeeded under Ubuntu 26.04 WSL.
  Existing unused/dead-code warnings remain. See `linux-desktop-check.log`.
- Linux production backend: four unit tests passed; native X11 capture/input
  integration and isolated Wayland denial integration both passed separately.
  The two integration tests are intentionally ignored by the default test run
  and explicitly selected in their dedicated runs.
- macOS: production backend checks succeeded for `aarch64-apple-darwin` and
  `x86_64-apple-darwin` using cross-compilation. This does not verify runtime
  permissions, the entire application, or a DMG installer.
- Input queue regression: three JavaScript tests passed.
- At local validation time, no macOS/Linux installer had been produced.
  GitHub Actions builds those packages after the release tag is pushed.
