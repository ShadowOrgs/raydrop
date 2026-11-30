export interface VoiceMeterHandle {
  stop: () => void;
}

const DEFAULT_BAR_COUNT = 36;

export function createInitialVoiceLevels(count = DEFAULT_BAR_COUNT): number[] {
  return Array.from({ length: count }, () => 0.08);
}

/**
 * Attaches a Web Audio API AnalyserNode to a MediaStream and calls `onSample`
 * periodically with a normalized 0..1 amplitude level for live waveform display.
 */
export function startVoiceMeter(
  stream: MediaStream,
  onSample: (level: number) => void,
  intervalMs = 75,
): VoiceMeterHandle {
  let ctx: AudioContext | null = null;
  let timer: ReturnType<typeof setInterval> | null = null;

  try {
    const AudioCtx =
      window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (AudioCtx) {
      ctx = new AudioCtx();
      const source = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 256;
      analyser.smoothingTimeConstant = 0.6;
      source.connect(analyser);

      const buffer = new Uint8Array(analyser.fftSize);
      timer = setInterval(() => {
        if (ctx && ctx.state === "suspended") {
          ctx.resume().catch(() => {});
        }
        analyser.getByteTimeDomainData(buffer);
        let sumSq = 0;
        for (let i = 0; i < buffer.length; i++) {
          const norm = (buffer[i] - 128) / 128;
          sumSq += norm * norm;
        }
        const rms = Math.sqrt(sumSq / buffer.length);
        // Scale speech RMS (~0.01..0.25) to 0.08..1.0 for clear visual bars
        const level = Math.min(1, Math.max(0.08, rms * 4.5));
        onSample(level);
      }, intervalMs);
    }
  } catch {
    // Fallback if AudioContext is unavailable
  }

  return {
    stop: () => {
      if (timer) {
        clearInterval(timer);
        timer = null;
      }
      if (ctx) {
        ctx.close().catch(() => {});
        ctx = null;
      }
    },
  };
}
