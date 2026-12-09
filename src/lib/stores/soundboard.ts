import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { get, writable } from "svelte/store";

export type PadColor = "blue" | "pink" | "emerald" | "amber" | "teal" | "purple" | "cyan";

export interface SoundPad {
  id: string;
  boardId: string;
  name: string;
  src: string;
  color: PadColor;
  shortcut: string;
  durationSec?: number;
  volume: number;
  isCustom?: boolean;
  localPath?: string;
}

export interface SoundBoardTab {
  id: string;
  name: string;
}

const STORAGE_BOARDS_KEY = "raydrop_soundboard_boards_v2";
const STORAGE_PADS_KEY = "raydrop_soundboard_pads_v2";
const STORAGE_MASTER_VOL_KEY = "raydrop_soundboard_master_vol_v1";
const STORAGE_OVERLAP_KEY = "raydrop_soundboard_overlap_v1";
const STORAGE_SPEAKER_ID_KEY = "raydrop_soundboard_speaker_id_v1";
const STORAGE_MIC_OUT_ID_KEY = "raydrop_soundboard_mic_out_id_v1";
const STORAGE_REAL_MIC_ID_KEY = "raydrop_soundboard_real_mic_id_v1";
const STORAGE_MIC_PASS_KEY = "raydrop_soundboard_mic_pass_v1";

const DEFAULT_BOARDS: SoundBoardTab[] = [
  { id: "board_1", name: "Board 1" },
  { id: "board_2", name: "Board 2" },
  { id: "board_3", name: "Board 3" },
];

const DEFAULT_SOUNDS: SoundPad[] = [
  { id: "snd_berisik", boardId: "board_1", name: "BERISIK", src: "/sounds/BERISIK.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_bruh", boardId: "board_1", name: "BRUH", src: "/sounds/BRUH.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_cihuy", boardId: "board_1", name: "Cihuy", src: "/sounds/Cihuy.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_club_horn", boardId: "board_1", name: "Club Horn", src: "/sounds/Club Horn.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_eits", boardId: "board_1", name: "Eits Tidak Kenaa", src: "/sounds/Eits Tidak Kenaa.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_fart_btn", boardId: "board_1", name: "Fart Button", src: "/sounds/Fart Button.mp3", color: "purple", shortcut: "", volume: 1 },
  { id: "snd_hidup", boardId: "board_1", name: "Hidup Jokowi - Prabowo", src: "/sounds/Hidup Jokowi - Prabowo.mp3", color: "cyan", shortcut: "", volume: 1 },
  { id: "snd_ingpo", boardId: "board_1", name: "Ingpo Min", src: "/sounds/ingpo-min.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_ireng", boardId: "board_1", name: "Ireng", src: "/sounds/Ireng.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_kentut", boardId: "board_1", name: "Kentut", src: "/sounds/Kentut.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_kiwkiw", boardId: "board_1", name: "Kiw Kiw Kuk Geruk", src: "/sounds/kiw-kiw-kuk-geruk-empuk-jeru.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_kobo", boardId: "board_1", name: "Kobo Jawa", src: "/sounds/Kobo Jawa.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_kontol", boardId: "board_1", name: "Kontol", src: "/sounds/Kontol.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_ohno", boardId: "board_1", name: "Oh No", src: "/sounds/Oh No.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_sorry", boardId: "board_1", name: "Prabowo - Sorry Ye", src: "/sounds/Prabowo - Sorry Ye.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_quack", boardId: "board_1", name: "Quack", src: "/sounds/Quack.mp3.mp3", color: "purple", shortcut: "", volume: 1 },
  { id: "snd_rawr", boardId: "board_1", name: "Rawr Keratau Berisik!", src: "/sounds/Rawr-Keratau Berisikk!.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_wuhuu", boardId: "board_1", name: "Wuhuu Mubtong", src: "/sounds/wuhuu-mubtong.mp3", color: "cyan", shortcut: "", volume: 1 },
];

function loadJson<T>(key: string, fallback: T): T {
  if (typeof localStorage === "undefined") return fallback;
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw);
    return parsed ?? fallback;
  } catch {
    return fallback;
  }
}

function loadStr(key: string, fallback = ""): string {
  if (typeof localStorage === "undefined") return fallback;
  return localStorage.getItem(key) || fallback;
}

export const soundBoards = writable<SoundBoardTab[]>(
  loadJson<SoundBoardTab[]>(STORAGE_BOARDS_KEY, DEFAULT_BOARDS),
);
export const activeSoundBoardId = writable<string>("board_1");
export const soundPads = writable<SoundPad[]>(
  loadJson<SoundPad[]>(STORAGE_PADS_KEY, DEFAULT_SOUNDS),
);
export const soundMasterVolume = writable<number>(
  parseFloat(loadStr(STORAGE_MASTER_VOL_KEY, "0.9")) || 0.9,
);
export const soundOverlapMode = writable<boolean>(
  loadStr(STORAGE_OVERLAP_KEY, "true") !== "false",
);
export const soundSpeakerDeviceId = writable<string>(loadStr(STORAGE_SPEAKER_ID_KEY, ""));
export const soundMicOutputDeviceId = writable<string>(loadStr(STORAGE_MIC_OUT_ID_KEY, ""));
export const soundRealMicDeviceId = writable<string>(loadStr(STORAGE_REAL_MIC_ID_KEY, ""));
export const soundMicPassthrough = writable<boolean>(
  loadStr(STORAGE_MIC_PASS_KEY, "false") === "true",
);

export const playingPadIds = writable<Set<string>>(new Set());
export const recordingShortcutPadId = writable<string | null>(null);
export const micPassthroughStatus = writable<string>("off");

// Declare module-level state before any store `.subscribe()` calls to avoid TDZ ReferenceError
let lastSyncedJson = "";
let micStream: MediaStream | null = null;
let micPassthroughAudio: HTMLAudioElement | null = null;
let activeAudios = new Map<string, Set<HTMLAudioElement>>();
const lastTriggerAt = new Map<string, number>();
let voiceChangerActiveGuard: (() => boolean) | null = null;
let extraShortcutsProvider: (() => Array<{ id: string; shortcut: string }>) | null = null;
let extraShortcutTrigger: ((id: string) => boolean) | null = null;

export function registerVoiceChangerGuard(fn: () => boolean) {
  voiceChangerActiveGuard = fn;
}

export function registerExtraGlobalShortcuts(
  provider: () => Array<{ id: string; shortcut: string }>,
  trigger: (id: string) => boolean,
) {
  extraShortcutsProvider = provider;
  extraShortcutTrigger = trigger;
  syncShortcutsToBackend(get(soundPads), true);
}

soundBoards.subscribe((v) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_BOARDS_KEY, JSON.stringify(v));
    } catch {}
  }
});

export function syncShortcutsToBackend(pads: SoundPad[], force = false) {
  if (typeof window === "undefined") return;
  const padShortcuts = pads
    .filter((p) => p.shortcut && p.shortcut.trim().length > 0)
    .map((p) => ({ id: p.id, shortcut: p.shortcut.trim() }));
  const extraShortcuts = (extraShortcutsProvider?.() || []).filter(
    (s) => s.shortcut && s.shortcut.trim().length > 0,
  );
  const payload = [...padShortcuts, ...extraShortcuts];
  const jsonStr = JSON.stringify(payload);
  if (!force && jsonStr === lastSyncedJson) return;
  lastSyncedJson = jsonStr;
  invoke("soundboard_sync_shortcuts", { shortcuts: payload }).catch(() => {});
}

soundPads.subscribe((list) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_PADS_KEY, JSON.stringify(list));
    } catch {}
  }
  syncShortcutsToBackend(list);
});

soundMasterVolume.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_MASTER_VOL_KEY, String(v));
});
soundOverlapMode.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_OVERLAP_KEY, String(v));
});
soundSpeakerDeviceId.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_SPEAKER_ID_KEY, v);
});
soundMicOutputDeviceId.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_MIC_OUT_ID_KEY, v);
  if (get(soundMicPassthrough)) {
    restartMicPassthrough();
  }
});
soundRealMicDeviceId.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_REAL_MIC_ID_KEY, v);
  if (get(soundMicPassthrough)) {
    restartMicPassthrough();
  }
});
soundMicPassthrough.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_MIC_PASS_KEY, String(v));
  if (v) {
    restartMicPassthrough();
  } else {
    stopMicPassthrough();
  }
});

let passthroughGen = 0;

// Live Mic -> Virtual Cable Passthrough
export function stopMicPassthrough() {
  passthroughGen += 1;
  if (micPassthroughAudio) {
    try {
      micPassthroughAudio.pause();
      micPassthroughAudio.srcObject = null;
    } catch {}
    micPassthroughAudio = null;
  }
  if (micStream) {
    micStream.getTracks().forEach((t) => t.stop());
    micStream = null;
  }
  micPassthroughStatus.set("off");
}

export async function restartMicPassthrough() {
  if (voiceChangerActiveGuard?.()) {
    stopMicPassthrough();
    return;
  }
  stopMicPassthrough();
  const myGen = ++passthroughGen;
  if (typeof navigator === "undefined" || !navigator.mediaDevices) return;
  const micOutId = get(soundMicOutputDeviceId);
  if (!micOutId) {
    micPassthroughStatus.set("select_virtual_cable");
    return;
  }
  try {
    const realMicId = get(soundRealMicDeviceId);
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: realMicId
        ? {
            deviceId: { exact: realMicId },
            echoCancellation: false,
            noiseSuppression: false,
            autoGainControl: false,
          }
        : {
            echoCancellation: false,
            noiseSuppression: false,
            autoGainControl: false,
          },
    });
    if (myGen !== passthroughGen || voiceChangerActiveGuard?.()) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    micStream = stream;
    const el = new Audio() as HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
    el.srcObject = micStream;
    el.volume = 1.0;
    if (typeof el.setSinkId === "function") {
      await el.setSinkId(micOutId);
    }
    if (myGen !== passthroughGen || voiceChangerActiveGuard?.()) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    await el.play();
    if (myGen !== passthroughGen || voiceChangerActiveGuard?.()) {
      try {
        el.pause();
        el.srcObject = null;
      } catch {}
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    micPassthroughAudio = el;
    micPassthroughStatus.set("active");
  } catch (err) {
    if (myGen !== passthroughGen) return;
    console.warn("Mic passthrough failed:", err);
    stopMicPassthrough();
    micPassthroughStatus.set("error");
  }
}

export function stopAllSounds() {
  for (const [, set] of activeAudios.entries()) {
    for (const audio of set) {
      try {
        audio.pause();
        audio.currentTime = 0;
      } catch {}
    }
    set.clear();
  }
  activeAudios.clear();
  playingPadIds.set(new Set());
}

async function spawnRoutedAudio(src: string, volume: number, sinkId: string, padId: string) {
  const finalSrc =
    src.startsWith("data:") ||
    src.startsWith("blob:") ||
    src.startsWith("asset:") ||
    src.includes("://asset.localhost") ||
    /%[0-9A-Fa-f]{2}/.test(src)
      ? src
      : encodeURI(src);
  const audio = new Audio(finalSrc) as HTMLAudioElement & {
    setSinkId?: (id: string) => Promise<void>;
  };
  audio.volume = volume;
  if (sinkId && typeof audio.setSinkId === "function") {
    try {
      await audio.setSinkId(sinkId);
    } catch (e) {
      console.warn("setSinkId failed:", e);
    }
  }

  if (!activeAudios.has(padId)) {
    activeAudios.set(padId, new Set());
  }
  activeAudios.get(padId)!.add(audio);

  const cleanup = () => {
    const set = activeAudios.get(padId);
    if (set) {
      set.delete(audio);
      if (set.size === 0) {
        activeAudios.delete(padId);
        playingPadIds.update((s) => {
          const next = new Set(s);
          next.delete(padId);
          return next;
        });
      }
    }
  };
  audio.addEventListener("ended", cleanup);
  audio.addEventListener("error", cleanup);
  audio.play().catch((err) => {
    console.warn("Soundboard playback error:", err);
    cleanup();
  });
}

export function playSoundPad(pad: SoundPad) {
  if (typeof Audio === "undefined") return;
  const now = Date.now();
  const prev = lastTriggerAt.get(pad.id) || 0;
  if (now - prev < 120) return;
  lastTriggerAt.set(pad.id, now);

  if (!get(soundOverlapMode)) {
    stopAllSounds();
  }
  const vol = Math.min(1, Math.max(0, pad.volume * get(soundMasterVolume)));
  const speakerId = get(soundSpeakerDeviceId);
  const micOutId = get(soundMicOutputDeviceId);

  playingPadIds.update((s) => {
    const next = new Set(s);
    next.add(pad.id);
    return next;
  });

  // 1. Play on local speaker / headphones
  spawnRoutedAudio(pad.src, vol, speakerId, pad.id);

  // 2. Simultaneously route into Virtual Mic / Discord Cable if selected
  if (micOutId && micOutId !== speakerId) {
    spawnRoutedAudio(pad.src, vol, micOutId, pad.id);
  }
}

export function triggerSoundPadById(padId: string) {
  if (extraShortcutTrigger?.(padId)) {
    return;
  }
  const pad = get(soundPads).find((p) => p.id === padId);
  if (pad) {
    playSoundPad(pad);
  }
}

export function updateSoundPadShortcut(padId: string, shortcut: string) {
  const clean = shortcut.trim();
  soundPads.update((list) =>
    list.map((p) => {
      if (p.id === padId) return { ...p, shortcut: clean };
      if (clean && p.shortcut.toLowerCase() === clean.toLowerCase()) {
        return { ...p, shortcut: "" };
      }
      return p;
    }),
  );
}

export function updateSoundPadMeta(
  padId: string,
  patch: Partial<Pick<SoundPad, "name" | "color" | "shortcut" | "durationSec" | "boardId">>,
) {
  soundPads.update((list) => list.map((p) => (p.id === padId ? { ...p, ...patch } : p)));
}

export function addCustomSoundPad(
  name: string,
  src: string,
  boardId: string,
  color: PadColor = "cyan",
  localPath?: string,
) {
  const pad: SoundPad = {
    id: `snd_custom_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
    boardId,
    name: name.trim() || "Custom Sound",
    src,
    color,
    shortcut: "",
    volume: 1,
    isCustom: true,
    localPath,
  };
  soundPads.update((list) => [...list, pad]);
}

export function removeSoundPad(padId: string) {
  soundPads.update((list) => list.filter((p) => p.id !== padId));
}

export function addSoundBoardTab(customName?: string) {
  const list = get(soundBoards);
  const idx = list.length + 1;
  const id = `board_${Date.now()}`;
  const name = customName?.trim() || `Board ${idx}`;
  soundBoards.set([...list, { id, name }]);
  activeSoundBoardId.set(id);
  return id;
}

export function renameSoundBoardTab(boardId: string, name: string) {
  const clean = name.trim();
  if (!clean) return;
  soundBoards.update((list) => list.map((b) => (b.id === boardId ? { ...b, name: clean } : b)));
}

export function removeSoundBoardTab(boardId: string): boolean {
  const list = get(soundBoards);
  if (list.length <= 1) return false;
  const remaining = list.filter((b) => b.id !== boardId);
  soundBoards.set(remaining);
  soundPads.update((pads) => pads.filter((p) => p.boardId !== boardId));
  if (get(activeSoundBoardId) === boardId && remaining.length > 0) {
    activeSoundBoardId.set(remaining[0].id);
  }
  return true;
}

export interface ImportedShareBundle {
  version?: number;
  boardName?: string;
  pads?: Array<{
    name?: string;
    color?: PadColor;
    shortcut?: string;
    volume?: number;
    durationSec?: number;
    src?: string;
    audioBase64?: string;
    mimeType?: string;
  }>;
}

function mimeToExt(mime?: string): string {
  const m = (mime || "").toLowerCase();
  if (m.includes("wav")) return "wav";
  if (m.includes("ogg")) return "ogg";
  if (m.includes("mp4") || m.includes("m4a")) return "m4a";
  if (m.includes("webm")) return "webm";
  if (m.includes("flac")) return "flac";
  return "mp3";
}

export async function importSoundBoardBundle(
  bundle: ImportedShareBundle,
): Promise<{ boardId: string; count: number }> {
  const boardName = bundle.boardName?.trim() || "Shared Board";
  const incomingPads = Array.isArray(bundle.pads) ? bundle.pads : [];
  const validColors: PadColor[] = ["blue", "pink", "emerald", "amber", "teal", "purple", "cyan"];

  const tempId = `board_${Date.now()}`;
  const newPads: SoundPad[] = [];

  for (let i = 0; i < incomingPads.length; i++) {
    const p = incomingPads[i];
    if (!p) continue;
    const padName = (p.name || `Sound ${i + 1}`).trim();
    const color = p.color && validColors.includes(p.color) ? p.color : validColors[i % validColors.length];
    let src = "";
    let localPath: string | undefined = undefined;

    if (p.audioBase64) {
      const slug = padName.replace(/[^a-zA-Z0-9_-]+/g, "_").slice(0, 32) || `sound_${i + 1}`;
      const ext = mimeToExt(p.mimeType);
      try {
        const savedPath = await invoke<string>("soundboard_save_imported_audio", {
          filename: `${slug}.${ext}`,
          audioBase64: p.audioBase64,
        });
        localPath = savedPath;
        src = convertFileSrc(savedPath);
      } catch {
        src = `data:${p.mimeType || "audio/mpeg"};base64,${p.audioBase64}`;
      }
    } else if (
      typeof p.src === "string" &&
      p.src.trim().length > 0 &&
      !p.src.startsWith("asset://") &&
      !p.src.startsWith("http://asset.localhost") &&
      !p.src.startsWith("https://asset.localhost")
    ) {
      src = p.src;
    } else {
      continue;
    }

    newPads.push({
      id: `snd_imp_${Date.now()}_${i}_${Math.random().toString(36).slice(2, 5)}`,
      boardId: tempId,
      name: padName,
      src,
      color,
      shortcut: p.shortcut || "",
      volume: typeof p.volume === "number" ? p.volume : 1,
      durationSec: p.durationSec,
      isCustom: Boolean(p.audioBase64),
      localPath,
    });
  }

  if (newPads.length === 0) {
    throw new Error("Bundle soundboard tidak memiliki file audio yang valid atau dapat diputar.");
  }

  const targetBoardId =
    (bundle as any).isSinglePad && finalizedCountCheck(newPads.length)
      ? get(activeSoundBoardId) || addSoundBoardTab(boardName)
      : addSoundBoardTab(boardName);
  const finalizedPads = newPads.map((p) => ({ ...p, boardId: targetBoardId }));
  soundPads.update((list) => [...list, ...finalizedPads]);
  return { boardId: targetBoardId, count: finalizedPads.length };
}

function finalizedCountCheck(len: number): boolean {
  return len === 1 && get(soundBoards).some((b) => b.id === get(activeSoundBoardId));
}

export function resetSoundboardDefaults() {
  stopAllSounds();
  soundBoards.set(DEFAULT_BOARDS.map((b) => ({ ...b })));
  soundPads.set(DEFAULT_SOUNDS.map((p) => ({ ...p })));
  activeSoundBoardId.set("board_1");
}

export function formatShortcutFromEvent(e: KeyboardEvent): string | null {
  const key = e.key;
  if (["Control", "Shift", "Alt", "Meta"].includes(key)) {
    return null;
  }
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  if (e.metaKey) parts.push("Meta");

  let normKey = key;
  if (key === " ") normKey = "Space";
  else if (key.length === 1) normKey = key.toUpperCase();
  parts.push(normKey);
  return parts.join("+");
}

export function handleGlobalSoundboardKeydown(e: KeyboardEvent) {
  if (get(recordingShortcutPadId)) return;

  const target = e.target as HTMLElement | null;
  const isInputFocused =
    target &&
    (target.tagName === "INPUT" ||
      target.tagName === "TEXTAREA" ||
      target.tagName === "SELECT" ||
      target.isContentEditable);

  const hasModifier = e.ctrlKey || e.altKey || e.metaKey;
  const isFunctionKey = /^F([1-9]|1[0-2])$/.test(e.key);
  if (isInputFocused && !hasModifier && !isFunctionKey) {
    return;
  }

  const combo = formatShortcutFromEvent(e);
  if (!combo) return;

  const matched = get(soundPads).find(
    (p) => p.shortcut && p.shortcut.toLowerCase() === combo.toLowerCase(),
  );
  if (matched) {
    e.preventDefault();
    playSoundPad(matched);
    return;
  }

  const extraMatched = (extraShortcutsProvider?.() || []).find(
    (s) => s.shortcut && s.shortcut.toLowerCase() === combo.toLowerCase(),
  );
  if (extraMatched && extraShortcutTrigger?.(extraMatched.id)) {
    e.preventDefault();
  }
}
