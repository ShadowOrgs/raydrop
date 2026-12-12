// Preserve mouse transitions while coalescing consecutive absolute moves.
// A reset is a transition too: it must never overtake an in-flight down.
export function createRemotePointerQueue(
  isActive: () => boolean,
  reportError: (error: unknown) => void,
  onApplied: () => void = () => {},
) {
  const queue: { move: boolean; run: () => Promise<void> }[] = [];
  let busy = false;
  return async (move: boolean, run: () => Promise<void>) => {
    const last = queue.at(-1);
    if (move && last?.move) last.run = run;
    else queue.push({ move, run });
    if (busy) return;
    busy = true;
    try {
      while (queue.length && isActive()) {
        await queue.shift()!.run().then(onApplied).catch(reportError);
      }
    } finally {
      busy = false;
      if (!isActive()) queue.length = 0;
    }
  };
}
