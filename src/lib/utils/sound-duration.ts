export function formatSoundDuration(seconds?: number): string {
  if (!seconds || !Number.isFinite(seconds) || seconds < 0) return '--:--';
  const total = Math.max(1, Math.round(seconds));
  return `${Math.floor(total / 60)}:${(total % 60).toString().padStart(2, '0')}`;
}

export function measureSoundDuration(
  src: string,
  signal?: AbortSignal,
  createAudio: () => HTMLAudioElement = () => new Audio(),
  timeoutMs = 15000,
): Promise<number | undefined> {
  if (signal?.aborted) return Promise.resolve(undefined);
  return new Promise(resolve => {
    const audio = createAudio();
    let finished = false;
    const finish = (duration?: number) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      audio.removeEventListener('loadedmetadata', inspect);
      audio.removeEventListener('durationchange', inspect);
      audio.removeEventListener('error', fail);
      signal?.removeEventListener('abort', fail);
      audio.pause();
      audio.removeAttribute('src');
      audio.load();
      resolve(duration);
    };
    const inspect = () => {
      if (Number.isFinite(audio.duration) && audio.duration > 0) finish(audio.duration);
    };
    const fail = () => finish();
    const timer = setTimeout(fail, timeoutMs);
    audio.addEventListener('loadedmetadata', inspect);
    audio.addEventListener('durationchange', inspect);
    audio.addEventListener('error', fail);
    signal?.addEventListener('abort', fail, { once: true });
    audio.preload = 'metadata';
    // convertFileSrc already escapes local paths. Let the media element handle
    // plain paths too; encodeURI here would corrupt existing % escapes.
    audio.src = src;
    audio.load();
  });
}
