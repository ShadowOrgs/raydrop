// Preserve mouse transitions while coalescing consecutive absolute moves.
// A reset is a transition too: it must never overtake an in-flight down.
export function createRemotePointerQueue(
  isActive: () => boolean,
  reportError: (error: unknown) => void,
  onApplied: () => void = () => {},
) {
  const queue: { move: boolean; run: () => Promise<void>; acknowledge: boolean }[] = [];
  let busy = false;
  return async (move: boolean, run: () => Promise<void>, acknowledge = true) => {
    const last = queue.at(-1);
    if (move && last?.move) { last.run = run; last.acknowledge = acknowledge; }
    else queue.push({ move, run, acknowledge });
    if (busy) return;
    busy = true;
    try {
      while (queue.length && isActive()) {
        const operation = queue.shift()!;
        await operation.run().then(() => { if (operation.acknowledge) onApplied(); }).catch(reportError);
      }
    } finally {
      busy = false;
      if (!isActive()) queue.length = 0;
    }
  };
}
