# Windows input regression investigation, 1.3.10 candidate

The user reports that 1.3.9 cannot click on the real host. The cause of that
machine-specific failure has not yet been reproduced locally.

Confirmed defects/risks addressed:
- Successful button release/modifier resets could clear an earlier movement
  error. Only successful positioning/press operations may acknowledge recovery.
- The target monitor and virtual desktop used different geometry APIs/thread
  DPI contexts. Both now use monitor enumeration in a scoped physical-pixel DPI
  context. DPI state is restored after every operation, including Tauri callers.
- Primary capture dimensions use the same monitor geometry as input.
- Browser mouse event handling is extracted and tested with real Edge events.
  Both pointerup and compatibility mouseup are handled without duplicate release.
  Chorded buttons and abnormal capture loss have separate tests.

An experiment with the old bindings on local Edge produced normal down/up
ordering; it did NOT reproduce the reported complete loss of clicks. Pointer
capture should not be described as the proven cause of that host failure.

Local checks: nine native geometry/worker/DPI tests, five queue tests, and four
headless Edge input tests passed. The isolated Win32 cross-process delivery test
is intentionally excluded locally: it moves/clicks only in the CI VM desktop.
That test requires actual WM_LBUTTONDOWN/WM_LBUTTONUP delivery to another process
while a sibling window is shown, minimized, maximized, hidden, and restored.

This remains a candidate until the real host is verified. If clicks still fail,
the warning must remain visible so its geometry/desktop/session/DPI context can
be collected. No public release should be inferred from a candidate artifact.
