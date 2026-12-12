# Remote input recovery

Changes:
- Capture mouse releases on the viewer window, including outside the video.
- Reset mouse buttons and keyboard modifiers on blur, hidden document, pointer-lock exit, viewer teardown, and existing session cleanup paths.
- Serialize focus-loss resets behind mouse transitions so a pending down cannot overtake its reset.
- Inject Windows mouse transitions with checked SendInput batches; surface rejected injection through the existing input warning channel.
- Report SetCursorPos failures instead of silently accepting them.
- Version 1.3.7: all native input runs on one dedicated worker that binds to the active input desktop for every operation, including the normal desktop. Removed the normal-desktop fast path through reused Tauri threads.
- Fullscreen entry and exit reset remote buttons; rejected click positioning stops the press while still allowing releases.

Automated checks:
```
node --test scripts/remote-input.test.mjs
rustc --edition=2021 --test scripts/native-input-tests.rs -o artifacts/native-input-tests.exe
./artifacts/native-input-tests.exe native_input_tests
cargo check --manifest-path src-tauri/Cargo.toml --lib --offline
npm run build
```

The standalone harness imports the production win_service module. Its three native tests passed: concurrent callers use one dedicated thread, each operation binds to the active desktop, and an operation panic does not kill the worker. The full Tauri test executable compiled but failed to load with Windows STATUS_ENTRYPOINT_NOT_FOUND, so it did not execute tests.

Two-PC acceptance checks (still require a connected host and viewer):
1. Click, double-click, right-click, scroll, and drag in Explorer.
2. Press in the video and release over the toolbar or outside the viewer. Return and click another window: no continuing drag or blocked click.
3. Hold a mouse button, Alt-Tab away from the viewer, release, and return. Repeat with Ctrl/Shift and game pointer lock.
4. From the remote viewer, repeatedly minimize, maximize, restore, and close the host Raydrop window. After every transition, click Start and Explorer without touching the host physically. Closing should follow the existing tray behavior.
5. Repeat while dragging a host window and under network delay. Disconnect during a drag and reconnect; no old queued clicks should execute.
6. Check that a held drag still works for several seconds (there is no arbitrary button-release timeout).
7. Verify lock/unlock and permission errors separately: SendInput cannot bypass Windows integrity restrictions.

These changes address confirmed input-state gaps found in code. The original two-PC symptom has not been reproduced or verified on hardware in this session. Installers are built locally for user testing; none have been published or installed by the agent.
