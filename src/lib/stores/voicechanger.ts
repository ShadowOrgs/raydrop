import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { get, writable } from "svelte/store";
import {
  soundMicOutputDeviceId,
  soundMicPassthrough,
  soundRealMicDeviceId,
  soundSpeakerDeviceId,
  soundPads,
  playingPadIds,
  micPassthroughStatus,
  stopMicPassthrough,
  restartMicPassthrough,
  registerVoiceChangerGuard,
  registerExtraGlobalShortcuts,
  syncShortcutsToBackend,
  acquireMicStreamWithFallback,
} from "./soundboard";

export type VoiceCategory = "normal" | "female" | "male" | "fx";
export type AmbienceMode = "none" | "rain" | "cafe" | "arcade";

export interface VoicePreset {
  id: string;
  name: string;
  subtitle: string;
  category: VoiceCategory;
  color: "slate" | "pink" | "purple" | "teal" | "blue" | "amber" | "cyan" | "emerald";
  pitchSemitones: number;
  formantShiftSemitones?: number;
  highpassHz: number;
  lowpassHz: number;
  warmthDb: number;
  formantHz: number;
  formantDb: number;
  brightnessDb: number;
  reverbMix: number;
  mechaMode?: boolean;
  isCustom?: boolean;
}

export const ANIME_VOICE_PRESETS: VoicePreset[] = [
  {
    id: "natural_girl",
    name: "Natural Female (Soft)",
    subtitle: "Suara cewek natural, hangat & lembut (anti-cempreng)",
    category: "female",
    color: "pink",
    pitchSemitones: 6.8,
    formantShiftSemitones: 1.6,
    highpassHz: 155,
    lowpassHz: 9200,
    warmthDb: 2.0,
    formantHz: 2550,
    formantDb: -4.5,
    brightnessDb: 0.5,
    reverbMix: 0.04,
  },
  {
    id: "anime_girl",
    name: "Anime Girl (Sweet)",
    subtitle: "Suara cewek anime manis & halus",
    category: "female",
    color: "pink",
    pitchSemitones: 7.8,
    formantShiftSemitones: 2.0,
    highpassHz: 165,
    lowpassHz: 9600,
    warmthDb: 1.5,
    formantHz: 2700,
    formantDb: -5.0,
    brightnessDb: 0.8,
    reverbMix: 0.05,
  },
  {
    id: "chibi_loli",
    name: "Chibi / Cute",
    subtitle: "Tinggi imut tanpa cempreng berlebihan",
    category: "female",
    color: "purple",
    pitchSemitones: 9.2,
    formantShiftSemitones: 2.6,
    highpassHz: 185,
    lowpassHz: 10000,
    warmthDb: 1.0,
    formantHz: 2950,
    formantDb: -5.5,
    brightnessDb: 0.8,
    reverbMix: 0.04,
  },
  {
    id: "oneesan",
    name: "Onee-san (Ara~)",
    subtitle: "Cewek dewasa lembut, penuh & hangat",
    category: "female",
    color: "teal",
    pitchSemitones: 5.6,
    formantShiftSemitones: 1.1,
    highpassHz: 140,
    lowpassHz: 8800,
    warmthDb: 2.8,
    formantHz: 2400,
    formantDb: -4.0,
    brightnessDb: 0.2,
    reverbMix: 0.07,
  },
  {
    id: "tsundere",
    name: "Tsundere (Crisp)",
    subtitle: "Cewek ekspresif, jelas & seimbang",
    category: "female",
    color: "amber",
    pitchSemitones: 7.2,
    formantShiftSemitones: 1.8,
    highpassHz: 160,
    lowpassHz: 9800,
    warmthDb: 1.5,
    formantHz: 2650,
    formantDb: -4.0,
    brightnessDb: 1.0,
    reverbMix: 0.04,
  },
  {
    id: "ikemen",
    name: "Ikemen / Senpai",
    subtitle: "Cowok anime cool, berat & halus",
    category: "male",
    color: "blue",
    pitchSemitones: -2.8,
    formantShiftSemitones: -1.4,
    highpassHz: 75,
    lowpassHz: 12000,
    warmthDb: 4.5,
    formantHz: 1500,
    formantDb: 2.0,
    brightnessDb: 2.0,
    reverbMix: 0.08,
  },
  {
    id: "shounen_mc",
    name: "Shounen MC",
    subtitle: "Cowok anime muda penuh energi",
    category: "male",
    color: "cyan",
    pitchSemitones: 1.4,
    formantShiftSemitones: 0.6,
    highpassHz: 95,
    lowpassHz: 13500,
    warmthDb: 1.5,
    formantHz: 1900,
    formantDb: 3.5,
    brightnessDb: 2.5,
    reverbMix: 0.05,
  },
  {
    id: "demon_king",
    name: "Maou / Villain",
    subtitle: "Suara dalam gelap ala boss anime",
    category: "male",
    color: "emerald",
    pitchSemitones: -5.5,
    formantShiftSemitones: -2.8,
    highpassHz: 60,
    lowpassHz: 9500,
    warmthDb: 6.5,
    formantHz: 1100,
    formantDb: 2.5,
    brightnessDb: 1.0,
    reverbMix: 0.25,
  },
  {
    id: "mecha_comms",
    name: "Mecha Pilot Comms",
    subtitle: "Radio kokpit robot / Gundam",
    category: "fx",
    color: "slate",
    pitchSemitones: -1.0,
    formantShiftSemitones: -0.5,
    highpassHz: 420,
    lowpassHz: 3200,
    warmthDb: -4.0,
    formantHz: 1700,
    formantDb: 6.0,
    brightnessDb: -2.0,
    reverbMix: 0.12,
    mechaMode: true,
  },
  {
    id: "vtuber_kawaii",
    name: "VTuber Kawaii",
    subtitle: "Cewek anime ceria, manis & terang ala streamer",
    category: "female",
    color: "pink",
    pitchSemitones: 8.4,
    formantShiftSemitones: 2.3,
    highpassHz: 175,
    lowpassHz: 10200,
    warmthDb: 1.2,
    formantHz: 2800,
    formantDb: -4.8,
    brightnessDb: 1.2,
    reverbMix: 0.05,
  },
  {
    id: "kuudere_whisper",
    name: "Kuudere / Whisper",
    subtitle: "Cewek anime kalem, dingin & lembut",
    category: "female",
    color: "purple",
    pitchSemitones: 6.2,
    formantShiftSemitones: 1.4,
    highpassHz: 150,
    lowpassHz: 8600,
    warmthDb: 2.2,
    formantHz: 2450,
    formantDb: -4.5,
    brightnessDb: 0.0,
    reverbMix: 0.08,
  },
  {
    id: "idol_singer",
    name: "Anime Idol (Bright)",
    subtitle: "Suara cewek jernih dengan gema panggung ringan",
    category: "female",
    color: "cyan",
    pitchSemitones: 7.4,
    formantShiftSemitones: 1.9,
    highpassHz: 165,
    lowpassHz: 11000,
    warmthDb: 1.6,
    formantHz: 2680,
    formantDb: -3.8,
    brightnessDb: 1.6,
    reverbMix: 0.16,
  },
  {
    id: "radio_host",
    name: "Radio / Podcast Host",
    subtitle: "Penyiar hangat, punchy & jernih",
    category: "male",
    color: "amber",
    pitchSemitones: -2.0,
    formantShiftSemitones: -0.9,
    highpassHz: 80,
    lowpassHz: 12500,
    warmthDb: 5.0,
    formantHz: 1600,
    formantDb: 2.5,
    brightnessDb: 2.2,
    reverbMix: 0.04,
  },
  {
    id: "gentleman_baritone",
    name: "Gentleman Baritone",
    subtitle: "Cowok dewasa berat, tenang & elegan",
    category: "male",
    color: "blue",
    pitchSemitones: -3.8,
    formantShiftSemitones: -1.8,
    highpassHz: 70,
    lowpassHz: 10800,
    warmthDb: 5.5,
    formantHz: 1350,
    formantDb: 2.2,
    brightnessDb: 1.4,
    reverbMix: 0.07,
  },
  {
    id: "knight_commander",
    name: "Knight Commander",
    subtitle: "Komandan tegas dengan gema aula kastil",
    category: "male",
    color: "teal",
    pitchSemitones: -3.2,
    formantShiftSemitones: -1.5,
    highpassHz: 75,
    lowpassHz: 11200,
    warmthDb: 4.8,
    formantHz: 1450,
    formantDb: 3.0,
    brightnessDb: 1.8,
    reverbMix: 0.22,
  },
  {
    id: "cyberpunk_android",
    name: "Cyberpunk Android",
    subtitle: "Vokal robotik futuristik & tajam",
    category: "fx",
    color: "cyan",
    pitchSemitones: 0.5,
    formantShiftSemitones: -1.2,
    highpassHz: 260,
    lowpassHz: 5200,
    warmthDb: -3.0,
    formantHz: 2100,
    formantDb: 6.5,
    brightnessDb: 2.0,
    reverbMix: 0.18,
    mechaMode: true,
  },
  {
    id: "walkie_talkie",
    name: "Tactical Walkie-Talkie",
    subtitle: "Komunikasi radio squad / militer",
    category: "fx",
    color: "emerald",
    pitchSemitones: 0.0,
    formantShiftSemitones: 0.0,
    highpassHz: 520,
    lowpassHz: 2800,
    warmthDb: -5.0,
    formantHz: 1550,
    formantDb: 7.0,
    brightnessDb: -2.5,
    reverbMix: 0.05,
    mechaMode: true,
  },
  {
    id: "cathedral_echo",
    name: "Cathedral / Spirit Echo",
    subtitle: "Gema luas dramatis ala roh / dewa anime",
    category: "fx",
    color: "purple",
    pitchSemitones: -1.5,
    formantShiftSemitones: -0.6,
    highpassHz: 95,
    lowpassHz: 11500,
    warmthDb: 3.0,
    formantHz: 1850,
    formantDb: 2.0,
    brightnessDb: 1.5,
    reverbMix: 0.45,
  },
];

const STORAGE_VC_ENABLED = "raydrop_vc_enabled_v1";
const STORAGE_VC_PRESET = "raydrop_vc_preset_v1";
const STORAGE_VC_MONITOR = "raydrop_vc_monitor_v1";
const STORAGE_VC_GAIN = "raydrop_vc_gain_v1";
const STORAGE_VC_CUSTOM = "raydrop_vc_custom_v1";
const STORAGE_VC_GATE_ON = "raydrop_vc_gate_on_v1";
const STORAGE_VC_GATE_DB = "raydrop_vc_gate_db_v1";
const STORAGE_VC_DUCK = "raydrop_vc_duck_v1";
const STORAGE_VC_AMBIENCE = "raydrop_vc_ambience_v1";
const STORAGE_VC_AMB_VOL = "raydrop_vc_amb_vol_v1";
const STORAGE_VC_SHORTCUTS = "raydrop_vc_shortcuts_v1";
const STORAGE_VC_CUSTOM_PRESETS = "raydrop_vc_custom_presets_v1";

function loadCustomVoicePresets(): VoicePreset[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const raw = localStorage.getItem(STORAGE_VC_CUSTOM_PRESETS);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function loadBool(key: string, def = false): boolean {
  if (typeof localStorage === "undefined") return def;
  const v = localStorage.getItem(key);
  return v === null ? def : v === "true";
}

function loadStr(key: string, def = ""): string {
  if (typeof localStorage === "undefined") return def;
  return localStorage.getItem(key) || def;
}

function loadNum(key: string, def: number): number {
  if (typeof localStorage === "undefined") return def;
  const n = parseFloat(localStorage.getItem(key) || "");
  return Number.isFinite(n) ? n : def;
}

function loadShortcuts(): Record<string, string> {
  if (typeof localStorage === "undefined") return {};
  try {
    const raw = localStorage.getItem(STORAGE_VC_SHORTCUTS);
    return raw ? JSON.parse(raw) || {} : {};
  } catch {
    return {};
  }
}

export interface VoiceTuneParams {
  pitchSemitones: number;
  formantShiftSemitones: number;
  warmthDb: number;
  formantDb: number;
  brightnessDb: number;
  reverbMix: number;
}

export const customVoicePresets = writable<VoicePreset[]>(loadCustomVoicePresets());

function getPresetById(id: string): VoicePreset {
  return (
    ANIME_VOICE_PRESETS.find((p) => p.id === id) ||
    get(customVoicePresets).find((p) => p.id === id) ||
    ANIME_VOICE_PRESETS[0]
  );
}

function loadInitialParams(presetId: string): VoiceTuneParams {
  const p = getPresetById(presetId);
  if (typeof localStorage !== "undefined") {
    try {
      const raw = localStorage.getItem(STORAGE_VC_CUSTOM);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed.pitchSemitones === "number") {
          return {
            pitchSemitones: parsed.pitchSemitones,
            formantShiftSemitones:
              typeof parsed.formantShiftSemitones === "number"
                ? parsed.formantShiftSemitones
                : (p.formantShiftSemitones ?? 0),
            warmthDb: typeof parsed.warmthDb === "number" ? parsed.warmthDb : p.warmthDb,
            formantDb: typeof parsed.formantDb === "number" ? parsed.formantDb : p.formantDb,
            brightnessDb: typeof parsed.brightnessDb === "number" ? parsed.brightnessDb : p.brightnessDb,
            reverbMix: typeof parsed.reverbMix === "number" ? parsed.reverbMix : p.reverbMix,
          };
        }
      }
    } catch {}
  }
  return {
    pitchSemitones: p.pitchSemitones,
    formantShiftSemitones: p.formantShiftSemitones ?? 0,
    warmthDb: p.warmthDb,
    formantDb: p.formantDb,
    brightnessDb: p.brightnessDb,
    reverbMix: p.reverbMix,
  };
}

const initialPresetId = loadStr(STORAGE_VC_PRESET, "anime_girl");

export const voiceChangerEnabled = writable<boolean>(false);
export const voiceChangerPresetId = writable<string>(initialPresetId);
export const voiceChangerMonitor = writable<boolean>(false);
export const voiceChangerGain = writable<number>(loadNum(STORAGE_VC_GAIN, 1.15));
export const voiceChangerParams = writable<VoiceTuneParams>(loadInitialParams(initialPresetId));
export const voiceGateEnabled = writable<boolean>(loadBool(STORAGE_VC_GATE_ON, true));
export const voiceGateThresholdDb = writable<number>(loadNum(STORAGE_VC_GATE_DB, -46));
export const voiceAutoDucking = writable<boolean>(loadBool(STORAGE_VC_DUCK, true));
export const voiceAmbienceMode = writable<AmbienceMode>(
  (loadStr(STORAGE_VC_AMBIENCE, "none") as AmbienceMode) || "none",
);
export const voiceAmbienceVolume = writable<number>(loadNum(STORAGE_VC_AMB_VOL, 0.12));
export const voiceChangerShortcuts = writable<Record<string, string>>(loadShortcuts());
export const recordingVcShortcutKey = writable<string | null>(null);

export const voiceChangerStatus = writable<"off" | "active" | "select_virtual_cable" | "error">("off");
export const voiceChangerError = writable<string>("");

// Test Recorder state
export const isRecordingVoiceTest = writable<boolean>(false);
export const recordedVoiceUrl = writable<string | null>(null);
export const recordedVoiceDataUrl = writable<string | null>(null);

// Declare ALL module-level DSP handles BEFORE any `.subscribe()` to avoid TDZ ReferenceError
let vcAudioCtx: AudioContext | null = null;
let vcMonitorCtx: AudioContext | null = null;
let vcMicStream: MediaStream | null = null;
let vcDestStream: MediaStream | null = null;
let vcCableAudio: HTMLAudioElement | null = null;
let vcMonitorAudio: HTMLAudioElement | null = null;
let vcPitchNode: AudioWorkletNode | null = null;
let vcHighpass: BiquadFilterNode | null = null;
let vcLowpass: BiquadFilterNode | null = null;
let vcWarmth: BiquadFilterNode | null = null;
let vcFormant: BiquadFilterNode | null = null;
let vcBrightness: BiquadFilterNode | null = null;
let vcDryGain: GainNode | null = null;
let vcWetGain: GainNode | null = null;
let vcInputGain: GainNode | null = null;
let vcDuckGain: GainNode | null = null;
let vcAnalyser: AnalyserNode | null = null;
let vcAmbienceSource: AudioBufferSourceNode | OscillatorNode | null = null;
let vcAmbienceGain: GainNode | null = null;
let vcDestNode: MediaStreamAudioDestinationNode | null = null;
let vcWorkletUrl: string | null = null;
let vcRecorder: MediaRecorder | null = null;
let vcRecordChunks: BlobPart[] = [];
let vcRecordTimer: ReturnType<typeof setTimeout> | null = null;
let vcPipelineGen = 0;
const liveDspSyncCallbacks = new Set<() => void>();

export function getVoiceAnalyser(): AnalyserNode | null {
  return vcAnalyser;
}

const PITCH_WORKLET_CODE = `
class RaydropPitchShifterProcessor extends AudioWorkletProcessor {
  static get parameterDescriptors() {
    return [
      { name: 'pitchRatio', defaultValue: 1.0, minValue: 0.4, maxValue: 2.5, automationRate: 'k-rate' },
      { name: 'formantRatio', defaultValue: 1.0, minValue: 0.5, maxValue: 2.0, automationRate: 'k-rate' },
      { name: 'gateEnabled', defaultValue: 1.0, minValue: 0.0, maxValue: 1.0, automationRate: 'k-rate' },
      { name: 'gateThresholdLin', defaultValue: 0.003, minValue: 0.0001, maxValue: 0.5, automationRate: 'k-rate' }
    ];
  }
  constructor() {
    super();
    this.bufSize = 4096;
    this.grainSize = 1536; // ~32ms at 48kHz for clean vocal clarity
    this.buf = new Float32Array(this.bufSize);
    this.writeIdx = 0;
    this.phase = 0;
    this.env = 0;
    this.gateGain = 1.0;
    this.lp = 0;
  }
  readDelay(delaySamples) {
    let idx = this.writeIdx - delaySamples;
    while (idx < 0) idx += this.bufSize;
    while (idx >= this.bufSize) idx -= this.bufSize;
    const i0 = Math.floor(idx);
    const i1 = (i0 + 1) % this.bufSize;
    const frac = idx - i0;
    return this.buf[i0] * (1 - frac) + this.buf[i1] * frac;
  }
  process(inputs, outputs, parameters) {
    const input = inputs[0];
    const output = outputs[0];
    if (!input || !input[0] || !output || !output[0]) return true;
    const inCh = input[0];
    const ratio = parameters.pitchRatio[0];
    const gateOn = parameters.gateEnabled[0] > 0.5;
    const thresh = parameters.gateThresholdLin[0];
    const bypass = Math.abs(ratio - 1.0) < 0.01;
    const phaseInc = (1.0 - ratio) / this.grainSize;

    for (let i = 0; i < inCh.length; i++) {
      let x = inCh[i];
      if (gateOn) {
        const ax = Math.abs(x);
        this.env = ax > this.env ? this.env * 0.9 + ax * 0.1 : this.env * 0.9992 + ax * 0.0008;
        const target = this.env >= thresh ? 1.0 : 0.0;
        this.gateGain += (target - this.gateGain) * (target > this.gateGain ? 0.06 : 0.002);
        x *= this.gateGain;
      }

      this.buf[this.writeIdx] = x;

      let s;
      if (bypass) {
        s = x;
      } else {
        // 3-grain Hann overlap-add (constant sum = 1.5, normalized by 2/3)
        const p1 = this.phase;
        const p2 = (this.phase + 1.0 / 3.0) % 1.0;
        const p3 = (this.phase + 2.0 / 3.0) % 1.0;

        const d1 = p1 * this.grainSize + 64;
        const d2 = p2 * this.grainSize + 64;
        const d3 = p3 * this.grainSize + 64;

        const w1 = 0.5 * (1.0 - Math.cos(2.0 * Math.PI * p1));
        const w2 = 0.5 * (1.0 - Math.cos(2.0 * Math.PI * p2));
        const w3 = 0.5 * (1.0 - Math.cos(2.0 * Math.PI * p3));

        const rawOut = (this.readDelay(d1) * w1 + this.readDelay(d2) * w2 + this.readDelay(d3) * w3) * (2.0 / 3.0);
        const coeff = ratio > 1.08 ? 0.65 : 0.9;
        this.lp += (rawOut - this.lp) * coeff;
        s = this.lp;
      }

      for (let ch = 0; ch < output.length; ch++) {
        output[ch][i] = s;
      }

      this.writeIdx = (this.writeIdx + 1) % this.bufSize;
      this.phase += phaseInc;
      if (this.phase >= 1.0) this.phase -= 1.0;
      if (this.phase < 0.0) this.phase += 1.0;
    }
    return true;
  }
}
registerProcessor('raydrop-pitch-shifter', RaydropPitchShifterProcessor);
`;

function applyLiveDspParams() {
  for (const cb of liveDspSyncCallbacks) {
    try {
      cb();
    } catch {}
  }
  if (!vcAudioCtx) return;
  const preset = getPresetById(get(voiceChangerPresetId));
  const params = get(voiceChangerParams);
  const gain = get(voiceChangerGain);
  const gateOn = get(voiceGateEnabled);
  const gateDb = get(voiceGateThresholdDb);

  if (vcPitchNode) {
    const ratio = Math.pow(2, params.pitchSemitones / 12);
    const fRatio = Math.pow(2, (params.formantShiftSemitones ?? 0) / 12);
    vcPitchNode.parameters
      .get("pitchRatio")
      ?.setValueAtTime(Math.min(2.5, Math.max(0.4, ratio)), vcAudioCtx.currentTime);
    vcPitchNode.parameters
      .get("formantRatio")
      ?.setValueAtTime(Math.min(2.0, Math.max(0.5, fRatio)), vcAudioCtx.currentTime);
    vcPitchNode.parameters
      .get("gateEnabled")
      ?.setValueAtTime(gateOn ? 1.0 : 0.0, vcAudioCtx.currentTime);
    const linThresh = Math.pow(10, gateDb / 20);
    vcPitchNode.parameters
      .get("gateThresholdLin")
      ?.setValueAtTime(Math.min(0.5, Math.max(0.0001, linThresh)), vcAudioCtx.currentTime);
  }
  if (vcInputGain) {
    vcInputGain.gain.setTargetAtTime(gain, vcAudioCtx.currentTime, 0.02);
  }
  if (vcHighpass) {
    vcHighpass.frequency.setTargetAtTime(preset.highpassHz, vcAudioCtx.currentTime, 0.02);
  }
  if (vcLowpass) {
    vcLowpass.frequency.setTargetAtTime(preset.lowpassHz, vcAudioCtx.currentTime, 0.02);
  }
  if (vcWarmth) {
    vcWarmth.gain.setTargetAtTime(params.warmthDb, vcAudioCtx.currentTime, 0.02);
  }
  if (vcFormant) {
    vcFormant.frequency.setTargetAtTime(preset.formantHz, vcAudioCtx.currentTime, 0.02);
    vcFormant.gain.setTargetAtTime(params.formantDb, vcAudioCtx.currentTime, 0.02);
  }
  if (vcBrightness) {
    vcBrightness.gain.setTargetAtTime(params.brightnessDb, vcAudioCtx.currentTime, 0.02);
  }
  if (vcDryGain && vcWetGain) {
    const wet = Math.min(0.6, Math.max(0, params.reverbMix));
    vcWetGain.gain.setTargetAtTime(wet, vcAudioCtx.currentTime, 0.02);
    vcDryGain.gain.setTargetAtTime(1.0 - wet * 0.25, vcAudioCtx.currentTime, 0.02);
  }
  if (vcAmbienceGain) {
    const ambMode = get(voiceAmbienceMode);
    const ambVol = ambMode === "none" ? 0 : get(voiceAmbienceVolume);
    vcAmbienceGain.gain.setTargetAtTime(ambVol, vcAudioCtx.currentTime, 0.05);
  }
}

function setupAmbienceInContext(ctx: AudioContext, dest: AudioNode) {
  if (vcAmbienceSource) {
    try {
      vcAmbienceSource.stop();
      vcAmbienceSource.disconnect();
    } catch {}
    vcAmbienceSource = null;
  }
  if (vcAmbienceGain) {
    try {
      vcAmbienceGain.disconnect();
    } catch {}
    vcAmbienceGain = null;
  }

  const mode = get(voiceAmbienceMode);
  if (mode === "none") return;

  const gain = ctx.createGain();
  gain.gain.value = get(voiceAmbienceVolume);
  vcAmbienceGain = gain;

  if (mode === "arcade") {
    const osc = ctx.createOscillator();
    osc.type = "triangle";
    osc.frequency.value = 110;
    const lp = ctx.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 260;
    osc.connect(lp);
    lp.connect(gain);
    gain.connect(dest);
    osc.start();
    vcAmbienceSource = osc;
    return;
  }

  // Procedural 3-second seamless pink/brown noise buffer for rain or cafe
  const len = ctx.sampleRate * 3;
  const buf = ctx.createBuffer(1, len, ctx.sampleRate);
  const data = buf.getChannelData(0);
  let b0 = 0, b1 = 0, b2 = 0;
  for (let i = 0; i < len; i++) {
    const white = Math.random() * 2 - 1;
    b0 = 0.99765 * b0 + white * 0.099046;
    b1 = 0.963 * b1 + white * 0.2965164;
    b2 = 0.57 * b2 + white * 1.0526913;
    data[i] = (b0 + b1 + b2 + white * 0.1848) * 0.12;
  }

  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.loop = true;

  const filter = ctx.createBiquadFilter();
  if (mode === "rain") {
    filter.type = "bandpass";
    filter.frequency.value = 1200;
    filter.Q.value = 0.5;
  } else {
    // Warm cafe murmur
    filter.type = "lowpass";
    filter.frequency.value = 650;
  }

  src.connect(filter);
  filter.connect(gain);
  gain.connect(dest);
  src.start();
  vcAmbienceSource = src;
}

export async function createVoiceChangerProcessedStream(
  rawStream: MediaStream,
): Promise<{ stream: MediaStream; cleanup: () => Promise<void> }> {
  const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
  const ctx = new AudioCtx({ latencyHint: "interactive" });
  if (!vcWorkletUrl) {
    const blob = new Blob([PITCH_WORKLET_CODE], { type: "application/javascript" });
    vcWorkletUrl = URL.createObjectURL(blob);
  }
  await ctx.audioWorklet.addModule(vcWorkletUrl);

  const source = ctx.createMediaStreamSource(rawStream);
  const inputGain = ctx.createGain();
  const highpass = ctx.createBiquadFilter();
  highpass.type = "highpass";
  const pitchNode = new AudioWorkletNode(ctx, "raydrop-pitch-shifter");
  const warmth = ctx.createBiquadFilter();
  warmth.type = "lowshelf";
  warmth.frequency.value = 260;
  const formant = ctx.createBiquadFilter();
  formant.type = "peaking";
  formant.Q.value = 1.1;
  const brightness = ctx.createBiquadFilter();
  brightness.type = "highshelf";
  brightness.frequency.value = 3400;
  const lowpass = ctx.createBiquadFilter();
  lowpass.type = "lowpass";

  const delay = ctx.createDelay(0.5);
  delay.delayTime.value = 0.045;
  const feedback = ctx.createGain();
  feedback.gain.value = 0.28;
  const dryGain = ctx.createGain();
  const wetGain = ctx.createGain();

  const compressor = ctx.createDynamicsCompressor();
  compressor.threshold.value = -16;
  compressor.knee.value = 12;
  compressor.ratio.value = 4;
  compressor.attack.value = 0.005;
  compressor.release.value = 0.12;

  const dest = ctx.createMediaStreamDestination();

  source.connect(inputGain);
  inputGain.connect(highpass);
  highpass.connect(pitchNode);
  pitchNode.connect(warmth);
  warmth.connect(formant);
  formant.connect(brightness);
  brightness.connect(lowpass);

  lowpass.connect(dryGain);
  dryGain.connect(compressor);
  lowpass.connect(delay);
  delay.connect(feedback);
  feedback.connect(delay);
  delay.connect(wetGain);
  wetGain.connect(compressor);
  compressor.connect(dest);

  const syncParams = () => {
    const preset = getPresetById(get(voiceChangerPresetId));
    const params = get(voiceChangerParams);
    const gain = get(voiceChangerGain);
    const gateOn = get(voiceGateEnabled);
    const gateDb = get(voiceGateThresholdDb);
    const ratio = Math.pow(2, params.pitchSemitones / 12);
    const fRatio = Math.pow(2, (params.formantShiftSemitones ?? 0) / 12);
    pitchNode.parameters
      .get("pitchRatio")
      ?.setValueAtTime(Math.min(2.5, Math.max(0.4, ratio)), ctx.currentTime);
    pitchNode.parameters
      .get("formantRatio")
      ?.setValueAtTime(Math.min(2.0, Math.max(0.5, fRatio)), ctx.currentTime);
    pitchNode.parameters.get("gateEnabled")?.setValueAtTime(gateOn ? 1.0 : 0.0, ctx.currentTime);
    const linThresh = Math.pow(10, gateDb / 20);
    pitchNode.parameters
      .get("gateThresholdLin")
      ?.setValueAtTime(Math.min(0.5, Math.max(0.0001, linThresh)), ctx.currentTime);
    inputGain.gain.setTargetAtTime(gain, ctx.currentTime, 0.02);
    highpass.frequency.setTargetAtTime(preset.highpassHz, ctx.currentTime, 0.02);
    lowpass.frequency.setTargetAtTime(preset.lowpassHz, ctx.currentTime, 0.02);
    warmth.gain.setTargetAtTime(params.warmthDb, ctx.currentTime, 0.02);
    formant.frequency.setTargetAtTime(preset.formantHz, ctx.currentTime, 0.02);
    formant.gain.setTargetAtTime(params.formantDb, ctx.currentTime, 0.02);
    brightness.gain.setTargetAtTime(params.brightnessDb, ctx.currentTime, 0.02);
    const wet = Math.min(0.6, Math.max(0, params.reverbMix));
    wetGain.gain.setTargetAtTime(wet, ctx.currentTime, 0.02);
    dryGain.gain.setTargetAtTime(1.0 - wet * 0.25, ctx.currentTime, 0.02);
  };

  syncParams();
  liveDspSyncCallbacks.add(syncParams);

  return {
    stream: dest.stream,
    cleanup: async () => {
      liveDspSyncCallbacks.delete(syncParams);
      try {
        await ctx.close();
      } catch {}
    },
  };
}

export async function stopVoiceChangerPipeline(restoreRawPassthrough = true, bumpGen = true) {
  if (bumpGen) vcPipelineGen++;
  stopVoiceTestRecording();
  if (vcAmbienceSource) {
    try {
      vcAmbienceSource.stop();
      vcAmbienceSource.disconnect();
    } catch {}
    vcAmbienceSource = null;
  }
  vcAmbienceGain = null;

  if (vcCableAudio) {
    try {
      vcCableAudio.pause();
      vcCableAudio.srcObject = null;
    } catch {}
    vcCableAudio = null;
  }
  if (vcMonitorAudio) {
    try {
      vcMonitorAudio.pause();
      vcMonitorAudio.srcObject = null;
    } catch {}
    vcMonitorAudio = null;
  }
  if (vcMicStream) {
    vcMicStream.getTracks().forEach((t) => t.stop());
    vcMicStream = null;
  }
  if (vcMonitorCtx) {
    try {
      await vcMonitorCtx.close();
    } catch {}
    vcMonitorCtx = null;
  }
  if (vcAudioCtx) {
    try {
      await vcAudioCtx.close();
    } catch {}
    vcAudioCtx = null;
  }
  vcDestStream = null;
  vcDestNode = null;
  vcPitchNode = null;
  vcHighpass = null;
  vcLowpass = null;
  vcWarmth = null;
  vcFormant = null;
  vcBrightness = null;
  vcDryGain = null;
  vcWetGain = null;
  vcInputGain = null;
  vcDuckGain = null;
  vcAnalyser = null;
  voiceChangerStatus.set("off");

  if (restoreRawPassthrough && get(soundMicPassthrough)) {
    restartMicPassthrough();
  }
}

export async function startVoiceChangerPipeline() {
  const myGen = ++vcPipelineGen;
  await stopVoiceChangerPipeline(false, false);
  if (myGen !== vcPipelineGen) return;
  voiceChangerError.set("");

  if (typeof navigator === "undefined" || !navigator.mediaDevices) return;
  const micOutId = get(soundMicOutputDeviceId);
  const monitor = get(voiceChangerMonitor);

  if (!micOutId && !monitor) {
    voiceChangerStatus.set("select_virtual_cable");
    voiceChangerError.set(
      "Pilih Virtual Cable Output (CABLE Input) di Settings Soundboard atau aktifkan Hear Myself untuk testing.",
    );
    return;
  }

  stopMicPassthrough();

  try {
    const realMicId = get(soundRealMicDeviceId);
    const stream = await acquireMicStreamWithFallback(realMicId);
    if (myGen !== vcPipelineGen || !get(voiceChangerEnabled)) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    vcMicStream = stream;
    const micTrack = stream.getAudioTracks()[0];
    if (micTrack) {
      micTrack.onended = () => {
        if (myGen === vcPipelineGen && get(voiceChangerEnabled)) {
          setTimeout(() => {
            if (get(voiceChangerEnabled)) startVoiceChangerPipeline();
          }, 600);
        }
      };
    }

    const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
    // Always run DSP on the default audio clock so a stalled/replugging Virtual Cable never freezes Test Record or Hear Myself
    const ctx: AudioContext = new AudioCtx({ latencyHint: "interactive" });
    vcAudioCtx = ctx;
    ctx.onstatechange = () => {
      if (ctx.state === "suspended" && get(voiceChangerEnabled) && vcAudioCtx === ctx) {
        ctx.resume().catch(() => {});
      }
    };
    if (ctx.state === "suspended") {
      await ctx.resume().catch(() => {});
    }
    stopMicPassthrough();

    if (!vcWorkletUrl) {
      const blob = new Blob([PITCH_WORKLET_CODE], { type: "application/javascript" });
      vcWorkletUrl = URL.createObjectURL(blob);
    }
    await ctx.audioWorklet.addModule(vcWorkletUrl);
    if (myGen !== vcPipelineGen || !get(voiceChangerEnabled)) {
      await stopVoiceChangerPipeline(false, false);
      return;
    }

    const source = ctx.createMediaStreamSource(vcMicStream);
    vcInputGain = ctx.createGain();
    vcHighpass = ctx.createBiquadFilter();
    vcHighpass.type = "highpass";

    vcPitchNode = new AudioWorkletNode(ctx, "raydrop-pitch-shifter");

    vcWarmth = ctx.createBiquadFilter();
    vcWarmth.type = "lowshelf";
    vcWarmth.frequency.value = 260;

    vcFormant = ctx.createBiquadFilter();
    vcFormant.type = "peaking";
    vcFormant.Q.value = 1.1;

    vcBrightness = ctx.createBiquadFilter();
    vcBrightness.type = "highshelf";
    vcBrightness.frequency.value = 3400;

    vcLowpass = ctx.createBiquadFilter();
    vcLowpass.type = "lowpass";

    const delay = ctx.createDelay(0.5);
    delay.delayTime.value = 0.045;
    const feedback = ctx.createGain();
    feedback.gain.value = 0.28;
    vcDryGain = ctx.createGain();
    vcWetGain = ctx.createGain();
    vcDuckGain = ctx.createGain();
    vcDuckGain.gain.value = 1.0;

    const compressor = ctx.createDynamicsCompressor();
    compressor.threshold.value = -20;
    compressor.knee.value = 10;
    compressor.ratio.value = 4.5;
    compressor.attack.value = 0.004;
    compressor.release.value = 0.10;

    // Makeup gain + brickwall limiter so Discord receives clear, full-volume speech
    const makeupGain = ctx.createGain();
    makeupGain.gain.value = 1.9;

    const limiter = ctx.createDynamicsCompressor();
    limiter.threshold.value = -2.0;
    limiter.knee.value = 0;
    limiter.ratio.value = 16;
    limiter.attack.value = 0.001;
    limiter.release.value = 0.05;

    vcAnalyser = ctx.createAnalyser();
    vcAnalyser.fftSize = 128;

    const dest = ctx.createMediaStreamDestination();
    vcDestNode = dest;
    vcDestStream = dest.stream;

    source.connect(vcInputGain);
    vcInputGain.connect(vcHighpass);
    vcHighpass.connect(vcPitchNode);
    vcPitchNode.connect(vcWarmth);
    vcWarmth.connect(vcFormant);
    vcFormant.connect(vcBrightness);
    vcBrightness.connect(vcLowpass);

    vcLowpass.connect(vcDryGain);
    vcDryGain.connect(vcDuckGain);

    vcLowpass.connect(delay);
    delay.connect(feedback);
    feedback.connect(delay);
    delay.connect(vcWetGain);
    vcWetGain.connect(vcDuckGain);

    vcDuckGain.connect(compressor);
    compressor.connect(makeupGain);
    makeupGain.connect(limiter);
    limiter.connect(vcAnalyser);
    vcAnalyser.connect(dest);

    // Silent keepalive sink ensures Chromium always pumps the AudioWorklet & MediaStreamDestination clock
    const keepalive = ctx.createGain();
    keepalive.gain.value = 0;
    vcAnalyser.connect(keepalive);
    keepalive.connect(ctx.destination);

    setupAmbienceInContext(ctx, vcAnalyser);
    applyLiveDspParams();

    if (micOutId) {
      try {
        const cableEl = new Audio() as HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
        cableEl.srcObject = dest.stream;
        cableEl.volume = 1.0;
        if (typeof cableEl.setSinkId === "function") {
          await cableEl.setSinkId(micOutId);
        }
        await cableEl.play();
        if (myGen !== vcPipelineGen || !get(voiceChangerEnabled)) {
          try {
            cableEl.pause();
            cableEl.srcObject = null;
          } catch {}
          await stopVoiceChangerPipeline(false, false);
          return;
        }
        vcCableAudio = cableEl;
        micPassthroughStatus.set("active");
      } catch (cableErr) {
        console.warn("Virtual Cable routing failed:", cableErr);
        micPassthroughStatus.set("error");
      }
    }

    if (monitor && myGen === vcPipelineGen && get(voiceChangerEnabled) && get(voiceChangerMonitor)) {
      const speakerId = get(soundSpeakerDeviceId);
      const useCustomSink =
        Boolean(speakerId) && speakerId !== "default" && speakerId !== "communications";
      let startedMonCtx = false;
      try {
        let monCtx: AudioContext;
        if (useCustomSink) {
          try {
            monCtx = new AudioCtx({ latencyHint: "interactive", sinkId: speakerId } as any);
          } catch {
            monCtx = new AudioCtx({ latencyHint: "interactive" });
          }
        } else {
          monCtx = new AudioCtx({ latencyHint: "interactive" });
        }
        if (monCtx.state === "suspended") {
          await monCtx.resume().catch(() => {});
        }
        if (myGen !== vcPipelineGen || !get(voiceChangerEnabled) || !get(voiceChangerMonitor)) {
          await monCtx.close().catch(() => {});
          return;
        }
        const monSrc = monCtx.createMediaStreamSource(dest.stream);
        const monGain = monCtx.createGain();
        monGain.gain.value = 0.9;
        monSrc.connect(monGain);
        monGain.connect(monCtx.destination);
        vcMonitorCtx = monCtx;
        startedMonCtx = true;
      } catch (monErr) {
        console.warn("Monitor AudioContext fallback to HTMLAudioElement:", monErr);
      }

      if (!startedMonCtx) {
        try {
          const monEl = new Audio() as HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
          monEl.srcObject = dest.stream;
          monEl.volume = 0.9;
          if (useCustomSink && typeof monEl.setSinkId === "function") {
            await monEl.setSinkId(speakerId).catch(() => {});
          }
          await monEl.play();
          if (myGen !== vcPipelineGen || !get(voiceChangerEnabled) || !get(voiceChangerMonitor)) {
            try {
              monEl.pause();
              monEl.srcObject = null;
            } catch {}
            return;
          }
          vcMonitorAudio = monEl;
        } catch (elErr) {
          console.warn("Hear Myself playback failed:", elErr);
        }
      }
    }

    voiceChangerStatus.set("active");
  } catch (err: any) {
    console.warn("Voice changer start failed:", err);
    await stopVoiceChangerPipeline(false);
    voiceChangerStatus.set("error");
    voiceChangerError.set(err?.message || String(err));
  }
}

export function selectAnimeVoicePreset(presetId: string) {
  const p = getPresetById(presetId);
  voiceChangerPresetId.set(p.id);
  voiceChangerParams.set({
    pitchSemitones: p.pitchSemitones,
    formantShiftSemitones: p.formantShiftSemitones ?? 0,
    warmthDb: p.warmthDb,
    formantDb: p.formantDb,
    brightnessDb: p.brightnessDb,
    reverbMix: p.reverbMix,
  });
}

export function saveCustomVoicePreset(
  name: string,
  subtitle?: string,
  color: VoicePreset["color"] = "purple",
): VoicePreset {
  const base = getPresetById(get(voiceChangerPresetId));
  const params = get(voiceChangerParams);
  const preset: VoicePreset = {
    id: `custom_vc_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
    name: name.trim() || "Racikan Saya",
    subtitle: (subtitle || `Custom (${params.pitchSemitones > 0 ? "+" : ""}${params.pitchSemitones.toFixed(1)} st)`).trim(),
    category: params.pitchSemitones >= 1.5 ? "female" : "male",
    color,
    pitchSemitones: params.pitchSemitones,
    formantShiftSemitones: params.formantShiftSemitones,
    highpassHz: base.highpassHz,
    lowpassHz: base.lowpassHz,
    warmthDb: params.warmthDb,
    formantHz: base.formantHz,
    formantDb: params.formantDb,
    brightnessDb: params.brightnessDb,
    reverbMix: params.reverbMix,
    isCustom: true,
  };
  customVoicePresets.update((list) => [...list, preset]);
  voiceChangerPresetId.set(preset.id);
  return preset;
}

export function deleteCustomVoicePreset(presetId: string) {
  customVoicePresets.update((list) => list.filter((p) => p.id !== presetId));
  updateVoiceChangerShortcut(presetId, "");
  if (get(voiceChangerPresetId) === presetId) {
    selectAnimeVoicePreset(ANIME_VOICE_PRESETS[0].id);
  }
}

export interface SharedVoicePresetBundle {
  type: "raydrop_voice_preset";
  version: number;
  preset: VoicePreset;
  gain: number;
  gateEnabled: boolean;
  gateThresholdDb: number;
  ambienceMode: AmbienceMode;
  ambienceVolume: number;
}

export function buildVoicePresetSharePayload(targetPresetId?: string): SharedVoicePresetBundle {
  const activeId = get(voiceChangerPresetId);
  const base = getPresetById(targetPresetId || activeId);
  const params = targetPresetId && targetPresetId !== activeId
    ? {
        pitchSemitones: base.pitchSemitones,
        warmthDb: base.warmthDb,
        formantDb: base.formantDb,
        brightnessDb: base.brightnessDb,
        reverbMix: base.reverbMix,
      }
    : get(voiceChangerParams);

  const exportPreset: VoicePreset = {
    ...base,
    pitchSemitones: params.pitchSemitones,
    warmthDb: params.warmthDb,
    formantDb: params.formantDb,
    brightnessDb: params.brightnessDb,
    reverbMix: params.reverbMix,
    isCustom: true,
  };

  return {
    type: "raydrop_voice_preset",
    version: 1,
    preset: exportPreset,
    gain: get(voiceChangerGain),
    gateEnabled: get(voiceGateEnabled),
    gateThresholdDb: get(voiceGateThresholdDb),
    ambienceMode: get(voiceAmbienceMode),
    ambienceVolume: get(voiceAmbienceVolume),
  };
}

export function importVoicePresetBundle(data: any): VoicePreset {
  const src = data?.preset && typeof data.preset === "object" ? data.preset : data;
  if (!src || typeof src.pitchSemitones !== "number") {
    throw new Error("Format file racikan voice changer (.rayvoice.json) tidak valid.");
  }
  const validColors: VoicePreset["color"][] = ["pink", "purple", "teal", "blue", "amber", "cyan", "emerald", "slate"];
  const color = validColors.includes(src.color) ? src.color : "cyan";
  const preset: VoicePreset = {
    id: `custom_vc_${Date.now()}_${Math.random().toString(36).slice(2, 5)}`,
    name: String(src.name || "Imported Voice").trim(),
    subtitle: String(src.subtitle || `Imported (${src.pitchSemitones > 0 ? "+" : ""}${Number(src.pitchSemitones).toFixed(1)} st)`).trim(),
    category: Number(src.pitchSemitones) >= 1.5 ? "female" : "male",
    color,
    pitchSemitones: Number(src.pitchSemitones) || 0,
    highpassHz: Number(src.highpassHz) || 120,
    lowpassHz: Number(src.lowpassHz) || 13500,
    warmthDb: Number(src.warmthDb) || 0,
    formantHz: Number(src.formantHz) || 2200,
    formantDb: Number(src.formantDb) || 0,
    brightnessDb: Number(src.brightnessDb) || 0,
    reverbMix: Number(src.reverbMix) || 0,
    isCustom: true,
  };
  customVoicePresets.update((list) => [...list, preset]);
  selectAnimeVoicePreset(preset.id);

  if (typeof data?.gain === "number") voiceChangerGain.set(data.gain);
  if (typeof data?.gateEnabled === "boolean") voiceGateEnabled.set(data.gateEnabled);
  if (typeof data?.gateThresholdDb === "number") voiceGateThresholdDb.set(data.gateThresholdDb);
  if (typeof data?.ambienceMode === "string") voiceAmbienceMode.set(data.ambienceMode as AmbienceMode);
  if (typeof data?.ambienceVolume === "number") voiceAmbienceVolume.set(data.ambienceVolume);

  return preset;
}

export function updateVoiceChangerShortcut(key: string, shortcut: string) {
  const clean = shortcut.trim();
  voiceChangerShortcuts.update((prev) => {
    const next = { ...prev };
    if (clean) {
      for (const k of Object.keys(next)) {
        if (next[k]?.toLowerCase() === clean.toLowerCase()) {
          delete next[k];
        }
      }
      next[key] = clean;
    } else {
      delete next[key];
    }
    return next;
  });
}

export function clearVoiceTestRecording() {
  const oldUrl = get(recordedVoiceUrl);
  if (oldUrl) {
    try {
      URL.revokeObjectURL(oldUrl);
    } catch {}
  }
  recordedVoiceUrl.set(null);
  recordedVoiceDataUrl.set(null);
}

export function stopVoiceTestRecording() {
  if (vcRecordTimer) {
    clearTimeout(vcRecordTimer);
    vcRecordTimer = null;
  }
  if (vcRecorder && vcRecorder.state !== "inactive") {
    try {
      vcRecorder.stop();
    } catch {}
  }
  isRecordingVoiceTest.set(false);
}

export async function startVoiceTestRecording(autoStopMs = 5000) {
  if (!get(voiceChangerEnabled)) {
    voiceChangerEnabled.set(true);
  }
  const deadline = Date.now() + 2500;
  while (!vcDestStream && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 100));
  }
  if (!vcDestStream) {
    voiceChangerError.set("Voice Changer belum siap atau mic gagal diakses.");
    return;
  }
  clearVoiceTestRecording();
  stopVoiceTestRecording();

  try {
    vcRecordChunks = [];
    const mimeType = MediaRecorder.isTypeSupported("audio/webm;codecs=opus")
      ? "audio/webm;codecs=opus"
      : "audio/webm";
    const rec = new MediaRecorder(vcDestStream, { mimeType });
    vcRecorder = rec;
    rec.ondataavailable = (e) => {
      if (e.data && e.data.size > 0) {
        vcRecordChunks.push(e.data);
      }
    };
    rec.onstop = () => {
      isRecordingVoiceTest.set(false);
      if (vcRecordChunks.length === 0) return;
      const blob = new Blob(vcRecordChunks, { type: mimeType });
      const url = URL.createObjectURL(blob);
      recordedVoiceUrl.set(url);
      const reader = new FileReader();
      reader.onloadend = () => {
        if (typeof reader.result === "string") {
          recordedVoiceDataUrl.set(reader.result);
        }
      };
      reader.readAsDataURL(blob);
    };
    rec.start();
    isRecordingVoiceTest.set(true);
    if (autoStopMs > 0) {
      vcRecordTimer = setTimeout(() => {
        stopVoiceTestRecording();
      }, autoStopMs);
    }
  } catch (err: any) {
    isRecordingVoiceTest.set(false);
    voiceChangerError.set(err?.message || "Gagal memulai perekaman suara.");
  }
}

// Register anti-double-mic guard & global preset/toggle hotkeys
registerVoiceChangerGuard(() => get(voiceChangerEnabled));
registerExtraGlobalShortcuts(
  () => {
    const map = get(voiceChangerShortcuts);
    return Object.entries(map)
      .filter(([, sc]) => sc && sc.trim().length > 0)
      .map(([k, sc]) => ({
        id: k === "vc_toggle" ? "vc_toggle" : `vc_preset:${k}`,
        shortcut: sc.trim(),
      }));
  },
  (id: string) => {
    if (id === "vc_toggle") {
      voiceChangerEnabled.update((v) => !v);
      return true;
    }
    if (id.startsWith("vc_preset:")) {
      const presetId = id.slice("vc_preset:".length);
      if (get(voiceChangerEnabled) && get(voiceChangerPresetId) === presetId) {
        voiceChangerEnabled.set(false);
      } else {
        selectAnimeVoicePreset(presetId);
        if (!get(voiceChangerEnabled)) {
          voiceChangerEnabled.set(true);
        }
      }
      return true;
    }
    return false;
  },
);

// Subscriptions (safe after all module-level vars are declared)
voiceChangerEnabled.subscribe((enabled) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_ENABLED, String(enabled));
  if (enabled) {
    startVoiceChangerPipeline();
  } else {
    stopVoiceChangerPipeline(true);
  }
});

voiceChangerPresetId.subscribe((id) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_PRESET, id);
  applyLiveDspParams();
});

voiceChangerParams.subscribe((params) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_VC_CUSTOM, JSON.stringify(params));
    } catch {}
  }
  applyLiveDspParams();
});

voiceChangerGain.subscribe((g) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_GAIN, String(g));
  applyLiveDspParams();
});

voiceGateEnabled.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_GATE_ON, String(v));
  applyLiveDspParams();
});

voiceGateThresholdDb.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_GATE_DB, String(v));
  applyLiveDspParams();
});

voiceAutoDucking.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_DUCK, String(v));
});

voiceAmbienceMode.subscribe((m) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_AMBIENCE, m);
  if (vcAudioCtx && vcAnalyser) {
    setupAmbienceInContext(vcAudioCtx, vcAnalyser);
  }
});

voiceAmbienceVolume.subscribe((v) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_AMB_VOL, String(v));
  applyLiveDspParams();
});

voiceChangerMonitor.subscribe((m) => {
  if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_VC_MONITOR, String(m));
  tauriInvoke("ai_voice_set_monitor", { enabled: m }).catch(() => {});
  if (get(voiceChangerEnabled)) {
    startVoiceChangerPipeline();
  }
});

voiceChangerShortcuts.subscribe((map) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_VC_SHORTCUTS, JSON.stringify(map));
    } catch {}
  }
  syncShortcutsToBackend(get(soundPads), true);
});

customVoicePresets.subscribe((list) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_VC_CUSTOM_PRESETS, JSON.stringify(list));
    } catch {}
  }
});

// Auto-Ducking when any Soundboard pad plays
playingPadIds.subscribe((set) => {
  if (!vcAudioCtx || !vcDuckGain) return;
  const shouldDuck = get(voiceAutoDucking) && set.size > 0;
  vcDuckGain.gain.setTargetAtTime(shouldDuck ? 0.3 : 1.0, vcAudioCtx.currentTime, shouldDuck ? 0.04 : 0.14);
});

// Auto-recover Voice Changer when Windows/USB audio devices reset or replug
if (typeof navigator !== "undefined" && navigator.mediaDevices?.addEventListener) {
  let vcDeviceChangeTimer: ReturnType<typeof setTimeout> | null = null;
  navigator.mediaDevices.addEventListener("devicechange", () => {
    if (vcDeviceChangeTimer) clearTimeout(vcDeviceChangeTimer);
    vcDeviceChangeTimer = setTimeout(() => {
      if (get(voiceChangerEnabled)) {
        startVoiceChangerPipeline();
      }
    }, 600);
  });
}
