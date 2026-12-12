// Pointer capture releases before compatibility mouseup in some browsers.
// Handle pointerup as well as mouseup so normal releases cannot look like loss.
export function installRemoteMouseEvents(element: HTMLElement, callbacks: {
  allow: (event: MouseEvent) => boolean;
  down: (event: MouseEvent) => void;
  up: (event: MouseEvent) => void;
  cancel: () => void;
}) {
  const held = new Set<number>();
  const valid = (button: number) => button >= 0 && button <= 2;
  const pointerDown = (event: PointerEvent) => {
    if (event.pointerType === 'touch' || !callbacks.allow(event) || !valid(event.button)) return;
    try { element.setPointerCapture(event.pointerId); } catch (_) { /* window mouseup is still available */ }
  };
  const down = (event: MouseEvent) => {
    if (!valid(event.button) || !callbacks.allow(event)) return;
    held.add(event.button);
    callbacks.down(event);
  };
  const up = (event: MouseEvent) => {
    if (!held.delete(event.button)) return;
    if (callbacks.allow(event)) callbacks.up(event);
  };
  const cancel = () => {
    if (!held.size) return;
    held.clear();
    callbacks.cancel();
  };
  element.addEventListener('pointerdown', pointerDown);
  element.addEventListener('mousedown', down);
  window.addEventListener('pointerup', up);
  window.addEventListener('mouseup', up);
  element.addEventListener('lostpointercapture', cancel);
  element.addEventListener('pointercancel', cancel);
  return {
    clear: () => held.clear(),
    destroy() {
      cancel();
      element.removeEventListener('pointerdown', pointerDown);
      element.removeEventListener('mousedown', down);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('mouseup', up);
      element.removeEventListener('lostpointercapture', cancel);
      element.removeEventListener('pointercancel', cancel);
    },
  };
}
