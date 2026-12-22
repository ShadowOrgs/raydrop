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
const STORAGE_EXPANDED_SOUNDS_KEY = "raydrop_soundboard_expanded_sounds_v1";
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

const ORIGINAL_SOUNDS: SoundPad[] = [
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

const EXPANDED_SOUNDS: SoundPad[] = [
  { id: "snd_anime_girl_laugh", boardId: "board_1", name: "Anime Girl Laugh", src: "/sounds/anime girl laugh.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_anime_girl_moan", boardId: "board_1", name: "Anime Girl Moan", src: "/sounds/Anime Girl Moan.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_mika_ok", boardId: "board_1", name: "Blue Archive Mika OK", src: "/sounds/Blue Archive Mika OK.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_bohahaha", boardId: "board_1", name: "Bohahaha Inoue", src: "/sounds/Bohahaha Inoue.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_goblok_kobo", boardId: "board_1", name: "Goblok Kobo", src: "/sounds/Goblok Kobo.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_hoshino_uhe", boardId: "board_1", name: "Hoshino Uhe", src: "/sounds/Hoshino uhe.mp3", color: "purple", shortcut: "", volume: 1 },
  { id: "snd_itadakimasu", boardId: "board_1", name: "Itadakimasu", src: "/sounds/Itadakimasu-time to eat anime.mp3", color: "cyan", shortcut: "", volume: 1 },
  { id: "snd_kobo_ga_boleh_toxic", boardId: "board_1", name: "Kobo: Ga Boleh Toxic", src: "/sounds/Kobo Kanaeru prit pritt ga boleh toxic ga boleh toxic Sound Eff.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_megumin_explosion", boardId: "board_1", name: "Megumin's Explosion", src: "/sounds/Megumin's explosion.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_oh_my_gahh", boardId: "board_1", name: "Oh My Gahh", src: "/sounds/Oh my gahh.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_onichan", boardId: "board_1", name: "Onichan", src: "/sounds/onichan.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_onichan_h_audio", boardId: "board_1", name: "Onichan H-Audio", src: "/sounds/onichan h-audio.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_rubychan_suki", boardId: "board_1", name: "Rubychan Suki", src: "/sounds/rubychan suki_.mp3", color: "purple", shortcut: "", volume: 1 },
  { id: "snd_tuturu", boardId: "board_1", name: "TUTURU", src: "/sounds/TUTURU.mp3", color: "cyan", shortcut: "", volume: 1 },
  { id: "snd_uwu", boardId: "board_1", name: "UwU", src: "/sounds/UwU.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_zeta_aku_juga_mau", boardId: "board_1", name: "Zeta Aku Juga Mau", src: "/sounds/vestia zeta aku juga mau sound effect.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_zeta_dadah", boardId: "board_1", name: "Zeta Dadah", src: "/sounds/Vestia Zeta dadah.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_zeta_halo_sayang", boardId: "board_1", name: "Zeta Halo Sayang", src: "/sounds/Vestia Zeta halo sayang Sound Effect (128 kbps).mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_zeta_kenapa", boardId: "board_1", name: "Zeta Kenapa", src: "/sounds/Vestia Zeta kenapa.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_zeta_muach", boardId: "board_1", name: "Zeta Muach", src: "/sounds/Vestia Zeta Muach.mp3", color: "purple", shortcut: "", volume: 1 },
  { id: "snd_zeta_santai_dulu", boardId: "board_1", name: "Zeta Santai Dulu Gak Sih", src: "/sounds/Vestia Zeta Santai Dulu Gak Sih.mp3", color: "cyan", shortcut: "", volume: 1 },
  { id: "snd_zeta_tapi_boong", boardId: "board_1", name: "Zeta Tapi Boong", src: "/sounds/Vestia Zeta Tapi Boong.mp3", color: "pink", shortcut: "", volume: 1 },
  { id: "snd_zeta_uwee", boardId: "board_1", name: "Zeta Uwee", src: "/sounds/Vestia Zeta uwee.mp3", color: "blue", shortcut: "", volume: 1 },
  { id: "snd_wow", boardId: "board_1", name: "WOW", src: "/sounds/WOW.mp3", color: "emerald", shortcut: "", volume: 1 },
  { id: "snd_yemete", boardId: "board_1", name: "Yemete", src: "/sounds/Yemete.mp3", color: "amber", shortcut: "", volume: 1 },
  { id: "snd_zeta_ah_gapapa", boardId: "board_1", name: "Zeta Ah Gapapa", src: "/sounds/Zeta ah gapapa.mp3", color: "teal", shortcut: "", volume: 1 },
  { id: "snd_zeta_jangan_dong", boardId: "board_1", name: "Zeta Jangan Dong", src: "/sounds/Zeta Jangan dong.mp3", color: "purple", shortcut: "", volume: 1 },
];

const DEFAULT_SOUNDS = [...ORIGINAL_SOUNDS, ...EXPANDED_SOUNDS];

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

const savedBoards = loadJson<SoundBoardTab[]>(STORAGE_BOARDS_KEY, DEFAULT_BOARDS);
const initialBoard = savedBoards.find((board) => board.id === "board_1") ?? savedBoards[0];
const hasExpandedSounds = loadStr(STORAGE_EXPANDED_SOUNDS_KEY) === "true";

function loadSoundPads(): SoundPad[] {
  const pads = loadJson<SoundPad[]>(STORAGE_PADS_KEY, DEFAULT_SOUNDS);
  if (hasExpandedSounds || !initialBoard) return pads;
  const existingIds = new Set(pads.map((pad) => pad.id));
  const existingSources = new Set(pads.map((pad) => pad.src));
  const missingPads = EXPANDED_SOUNDS
    .filter((pad) => !existingIds.has(pad.id) && !existingSources.has(pad.src))
    .map((pad) => ({ ...pad, boardId: initialBoard.id }));
  return [...pads, ...missingPads];
}

export const soundBoards = writable<SoundBoardTab[]>(savedBoards);
export const activeSoundBoardId = writable<string>(initialBoard?.id ?? "board_1");
export const soundPads = writable<SoundPad[]>(loadSoundPads());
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
export const soundPlaybackError = writable<string>("");
export const recordingShortcutPadId = writable<string | null>(null);
export const micPassthroughStatus = writable<string>("off");

// Declare module-level state before any store `.subscribe()` calls to avoid TDZ ReferenceError
let lastSyncedJson = "";
let micStream: MediaStream | null = null;
let micPassthroughAudio: HTMLAudioElement | null = null;
let passthroughGen = 0;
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

let expandedSoundsSaved = hasExpandedSounds;
soundPads.subscribe((list) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_PADS_KEY, JSON.stringify(list));
      if (!expandedSoundsSaved) {
        localStorage.setItem(STORAGE_EXPANDED_SOUNDS_KEY, "true");
        expandedSoundsSaved = true;
      }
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

export async function acquireMicStreamWithFallback(realMicId: string): Promise<MediaStream> {
  const baseAudio = {
    echoCancellation: false,
    noiseSuppression: false,
    autoGainControl: false,
  };
  if (realMicId) {
    try {
      return await navigator.mediaDevices.getUserMedia({
        audio: { deviceId: { exact: realMicId }, ...baseAudio },
      });
    } catch {
      // Fallback to ideal / default mic if saved deviceId became stale or rotated
      try {
        return await navigator.mediaDevices.getUserMedia({
          audio: { deviceId: { ideal: realMicId }, ...baseAudio },
        });
      } catch {}
    }
  }
  return await navigator.mediaDevices.getUserMedia({ audio: baseAudio });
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
    const stream = await acquireMicStreamWithFallback(realMicId);
    if (myGen !== passthroughGen || voiceChangerActiveGuard?.()) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    micStream = stream;
    const track = stream.getAudioTracks()[0];
    if (track) {
      track.onended = () => {
        if (myGen === passthroughGen && get(soundMicPassthrough) && !voiceChangerActiveGuard?.()) {
          setTimeout(() => restartMicPassthrough(), 600);
        }
      };
    }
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

export async function autoSelectDefaultAudioDevices(): Promise<{
  outputs: MediaDeviceInfo[];
  inputs: MediaDeviceInfo[];
}> {
  if (typeof navigator === "undefined" || !navigator.mediaDevices) {
    return { outputs: [], inputs: [] };
  }
  try {
    const list = await navigator.mediaDevices.enumerateDevices();
    const outputs = list.filter((d) => d.kind === "audiooutput");
    const inputs = list.filter((d) => d.kind === "audioinput");

    // 1. Auto-select Speaker if unset or stale (prefer OS default, never pick VB-Cable as speaker)
    const curSpeaker = get(soundSpeakerDeviceId);
    const speakerValid = curSpeaker && outputs.some((d) => d.deviceId === curSpeaker);
    if (!speakerValid && outputs.length > 0) {
      const defSpeaker =
        outputs.find((d) => d.deviceId === "default") ||
        outputs.find((d) => {
          const l = (d.label || "").toLowerCase();
          return !l.includes("cable input") && !l.includes("voicemeeter");
        }) ||
        outputs[0];
      if (defSpeaker) soundSpeakerDeviceId.set(defSpeaker.deviceId);
    }

    // 2. Auto-select VB-Audio Virtual Cable Input if unset or stale
    const curCable = get(soundMicOutputDeviceId);
    const cableValid = curCable && outputs.some((d) => d.deviceId === curCable);
    if (!cableValid && outputs.length > 0) {
      const vc = outputs.find((d) => {
        const l = (d.label || "").toLowerCase();
        return (
          l.includes("cable input") ||
          l.includes("vb-audio") ||
          l.includes("blackhole") ||
          l.includes("voicemeeter")
        );
      });
      if (vc) soundMicOutputDeviceId.set(vc.deviceId);
    }

    // 3. Auto-select Real Mic if unset or stale (prefer OS default, avoid CABLE Output feedback loop)
    const curMic = get(soundRealMicDeviceId);
    const micValid = curMic && inputs.some((d) => d.deviceId === curMic);
    if (!micValid && inputs.length > 0) {
      const defMic =
        inputs.find((d) => {
          const l = (d.label || "").toLowerCase();
          return d.deviceId === "default" && !l.includes("cable output");
        }) ||
        inputs.find((d) => !(d.label || "").toLowerCase().includes("cable output")) ||
        inputs[0];
      if (defMic) soundRealMicDeviceId.set(defMic.deviceId);
    }

    return { outputs, inputs };
  } catch {
    return { outputs: [], inputs: [] };
  }
}

if (typeof navigator !== "undefined" && navigator.mediaDevices?.addEventListener) {
  autoSelectDefaultAudioDevices();
  let deviceChangeTimer: ReturnType<typeof setTimeout> | null = null;
  navigator.mediaDevices.addEventListener("devicechange", () => {
    if (deviceChangeTimer) clearTimeout(deviceChangeTimer);
    deviceChangeTimer = setTimeout(async () => {
      await autoSelectDefaultAudioDevices();
      if (get(soundMicPassthrough) && !voiceChangerActiveGuard?.()) {
        restartMicPassthrough();
      }
    }, 500);
  });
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

function guessAudioMime(src: string): string {
  const lower = src.toLowerCase().split("?")[0];
  if (lower.endsWith(".wav")) return "audio/wav";
  if (lower.endsWith(".ogg")) return "audio/ogg";
  if (lower.endsWith(".m4a")) return "audio/mp4";
  if (lower.endsWith(".webm")) return "audio/webm";
  return "audio/mpeg";
}

function normalizePlayableSrc(src: string): string {
  if (src.startsWith("/sounds/") && !src.includes("%")) {
    return encodeURI(src);
  }
  return src;
}

async function spawnRoutedAudio(src: string, volume: number, sinkId: string, padId: string, isBlobRetry = false) {
  const resolvedSrc = isBlobRetry ? src : normalizePlayableSrc(src);
  // The browser escapes plain paths; Tauri asset URLs are already escaped.
  const audio = new Audio(resolvedSrc) as HTMLAudioElement & {
    setSinkId?: (id: string) => Promise<void>;
  };
  audio.volume = volume;
  audio.preload = "auto";
  const updateDuration = () => {
    if (Number.isFinite(audio.duration) && audio.duration > 0) {
      updateSoundPadMeta(padId, { durationSec: audio.duration });
    }
  };
  audio.addEventListener("loadedmetadata", updateDuration);
  audio.addEventListener("durationchange", updateDuration);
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
    if (isBlobRetry && resolvedSrc.startsWith("blob:")) {
      try {
        URL.revokeObjectURL(resolvedSrc);
      } catch {}
    }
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
  let retriedBlob = false;
  const retryViaBlob = async (detail: string) => {
    if (isBlobRetry || retriedBlob || resolvedSrc.startsWith("data:") || resolvedSrc.startsWith("blob:")) {
      const name = get(soundPads).find(p => p.id === padId)?.name || "Audio";
      soundPlaybackError.set(`Tidak dapat memutar "${name}": ${detail}`);
      cleanup();
      return;
    }
    retriedBlob = true;
    try {
      const resp = await fetch(resolvedSrc);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const buf = await resp.arrayBuffer();
      const blobUrl = URL.createObjectURL(new Blob([buf], { type: guessAudioMime(resolvedSrc) }));
      const set = activeAudios.get(padId);
      if (set) set.delete(audio);
      await spawnRoutedAudio(blobUrl, volume, sinkId, padId, true);
    } catch (e) {
      const name = get(soundPads).find(p => p.id === padId)?.name || "Audio";
      soundPlaybackError.set(`Tidak dapat memutar "${name}": ${detail}`);
      cleanup();
    }
  };
  audio.addEventListener("error", () => {
    void retryViaBlob(audio.error?.message || `media error ${audio.error?.code || "unknown"}`);
  });
  audio.play().catch((err) => {
    console.warn("Soundboard playback error:", err);
    void retryViaBlob(err instanceof Error ? err.message : String(err));
  });
}

export function playSoundPad(pad: SoundPad) {
  if (typeof Audio === "undefined") return;
  soundPlaybackError.set("");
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

const lastShortcutFireMs = new Map<string, number>();

function canFireShortcut(id: string): boolean {
  const now = Date.now();
  const prev = lastShortcutFireMs.get(id) || 0;
  if (now - prev < 280) return false;
  lastShortcutFireMs.set(id, now);
  return true;
}

export function triggerSoundPadById(padId: string) {
  if (!canFireShortcut(padId)) return;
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
  if (e.repeat) return;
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
    if (!canFireShortcut(matched.id)) return;
    e.preventDefault();
    playSoundPad(matched);
    return;
  }

  const extraMatched = (extraShortcutsProvider?.() || []).find(
    (s) => s.shortcut && s.shortcut.toLowerCase() === combo.toLowerCase(),
  );
  if (extraMatched) {
    if (!canFireShortcut(extraMatched.id)) return;
    if (extraShortcutTrigger?.(extraMatched.id)) {
      e.preventDefault();
    }
  }
}
