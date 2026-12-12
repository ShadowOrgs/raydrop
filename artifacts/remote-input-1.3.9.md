# Windows mouse injection candidate 1.3.9

The reported 1.3.8 failure occurs in SetCursorPos on the ordinary Windows desktop.
The desktop worker and input reset changes did not resolve this hardware case.

Changes in this candidate:
- Absolute movement uses checked SendInput MOVE/ABSOLUTE/VIRTUALDESK events.
- A click with coordinates is delivered as one native batch (position followed by
  the button transition), without a separate cursor-positioning IPC call.
- Invalid/stale monitor geometry rejects presses but does not suppress releases.
- Failures include accepted event count, OS code, worker/input desktop names,
  process session ID, and foreground PID. No titles, typed keys or PINs are logged.
- The viewer clears an input warning after the host acknowledges a successful
  queued input operation.

Validation: six standalone native worker/packet tests and four JS queue tests
passed. These tests do not inject into the user's physical desktop and therefore
do not establish that the two-PC failure is fixed.

Required two-PC test before another public release:
1. Install the candidate on the host and viewer and restart Raydrop.
2. Click Start and Explorer immediately after connecting.
3. Repeat viewer fullscreen/exit and host minimize/maximize/close-to-tray.
4. Drag a window, leave/re-enter the viewer, and release outside the video.
5. If input is rejected, preserve the new SendInput warning and host log context.
   Distinguish normal desktop failures from UAC/lock screen integrity restrictions.
