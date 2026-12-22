import { get, writable } from "svelte/store";

export interface VoiceProfileConfig {
  id: string;
  name: string;
  description: string;
  prompt?: string;
  model_id: string;
  base_gender: "female" | "male" | "neutral";
  pitch_shift: number;
  speed: number;
  stability: number; // F0 filter_radius 1..7
  protect: number; // 0.1..0.5
  rms_mix: number; // 0.0..1.0
  noise_gate_db: number; // -46..-20
  is_builtin?: boolean;
  created_at: number;
}

const STORAGE_KEY = "raydrop_voice_profiles_v1";
const ACTIVE_PROFILE_KEY = "raydrop_active_voice_profile_v1";

export const DEFAULT_VOICE_PROFILES: VoiceProfileConfig[] = [
  {
    id: "vp_tsukuyomi_narrator",
    name: "Tsukuyomi Soft Narrator",
    description: "Suara cewek jernih, hangat & natural untuk narasi atau asisten AI",
    prompt: "Suara cewek jernih, hangat, natural, stabil untuk narasi dan asisten AI",
    model_id: "ai_tsukuyomi_female",
    base_gender: "female",
    pitch_shift: 0,
    speed: 1.0,
    stability: 5,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 1,
  },
  {
    id: "vp_amitaro_cheerful",
    name: "Amitaro Cheerful",
    description: "Suara cewek manis, ceria & ekspresif",
    prompt: "Suara cewek manis, ceria, agak cepat dan penuh energi",
    model_id: "ai_amitaro_female",
    base_gender: "female",
    pitch_shift: 1,
    speed: 1.08,
    stability: 5,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 2,
  },
  {
    id: "vp_kikoto_calm",
    name: "Kikoto Mahiro Calm",
    description: "Suara cewek lembut, pelan & menenangkan",
    prompt: "Suara cewek lembut, kalem, santai, cocok untuk podcast atau bedtime story",
    model_id: "ai_kikoto_mahiro_female",
    base_gender: "female",
    pitch_shift: -1,
    speed: 0.94,
    stability: 6,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 3,
  },
  {
    id: "vp_nanzhu_warm",
    name: "Nanzhu Warm Host",
    description: "Suara cowok hangat, jelas & berwibawa",
    prompt: "Suara cowok dewasa hangat, tenang, jelas untuk host atau asisten",
    model_id: "ai_nanzhu_male",
    base_gender: "male",
    pitch_shift: -5,
    speed: 1.0,
    stability: 5,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 4,
  },
  {
    id: "vp_anime_waifu_sweet",
    name: "Anime Waifu (Sweet)",
    description: "Suara cewek anime manis, ramah & ekspresif",
    prompt: "Suara cewek anime manis, ramah, ceria seperti karakter utama anime slice of life",
    model_id: "ai_tsukuyomi_female",
    base_gender: "female",
    pitch_shift: 1,
    speed: 1.02,
    stability: 5,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 5,
  },
  {
    id: "vp_anime_chibi_vtuber",
    name: "Chibi / VTuber Kawaii",
    description: "Suara cewek imut, tinggi & lincah ala VTuber",
    prompt: "Suara cewek imut, kawaii, ceria, penuh semangat ala VTuber",
    model_id: "ai_amitaro_female",
    base_gender: "female",
    pitch_shift: 3,
    speed: 1.08,
    stability: 4,
    protect: 0.42,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 6,
  },
  {
    id: "vp_anime_oneesan",
    name: "Onee-san (Ara~)",
    description: "Suara cewek dewasa lembut, hangat & berwibawa",
    prompt: "Suara kakak perempuan anime dewasa yang lembut, kalem, dan hangat",
    model_id: "ai_kikoto_mahiro_female",
    base_gender: "female",
    pitch_shift: -2,
    speed: 0.94,
    stability: 6,
    protect: 0.46,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 7,
  },
  {
    id: "vp_anime_tsundere",
    name: "Tsundere (Energetic)",
    description: "Suara cewek anime ekspresif, tajam & cepat",
    prompt: "Suara cewek tsundere anime yang ekspresif, agak cepat dan tegas",
    model_id: "ai_amitaro_female",
    base_gender: "female",
    pitch_shift: 2,
    speed: 1.06,
    stability: 5,
    protect: 0.44,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 8,
  },
  {
    id: "vp_anime_kuudere",
    name: "Kuudere / Whisper Calm",
    description: "Suara cewek dingin, tenang & datar ala kuudere",
    prompt: "Suara cewek anime kuudere yang dingin, pelan, datar dan stabil",
    model_id: "ai_kikoto_mahiro_female",
    base_gender: "female",
    pitch_shift: -1,
    speed: 0.9,
    stability: 7,
    protect: 0.47,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 9,
  },
  {
    id: "vp_anime_ikemen",
    name: "Anime Ikemen / Senpai",
    description: "Suara cowok anime cool, santai & karismatik",
    prompt: "Suara cowok anime senpai yang cool, tenang dan karismatik",
    model_id: "ai_nanzhu_male",
    base_gender: "male",
    pitch_shift: -2,
    speed: 0.98,
    stability: 6,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 10,
  },
  {
    id: "vp_anime_shounen",
    name: "Shounen MC (Energetic)",
    description: "Suara cowok muda penuh semangat ala protagonis anime",
    prompt: "Suara cowok muda anime shonen yang bersemangat dan agak cepat",
    model_id: "ai_nanzhu_male",
    base_gender: "male",
    pitch_shift: 2,
    speed: 1.06,
    stability: 4,
    protect: 0.42,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 11,
  },
  {
    id: "vp_anime_villain",
    name: "Maou / Deep Villain",
    description: "Suara cowok dalam, berat & dramatis ala boss anime",
    prompt: "Suara raja iblis anime yang sangat dalam, berat, pelan dan mengintimidasi",
    model_id: "ai_nanzhu_male",
    base_gender: "male",
    pitch_shift: -7,
    speed: 0.9,
    stability: 6,
    protect: 0.45,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 12,
  },
  {
    id: "vp_podcast_broadcaster",
    name: "Radio / Podcast Broadcaster",
    description: "Suara penyiar cowok jernih, mantap & profesional",
    prompt: "Suara penyiar radio atau podcaster profesional yang jelas dan bertenaga",
    model_id: "ai_nanzhu_male",
    base_gender: "male",
    pitch_shift: -4,
    speed: 1.0,
    stability: 6,
    protect: 0.46,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 13,
  },
  {
    id: "vp_asmr_storyteller",
    name: "ASMR / Storyteller",
    description: "Suara cewek pelan, dekat & menenangkan untuk cerita",
    prompt: "Suara cewek lembut, pelan, intim dan sangat menenangkan untuk dongeng",
    model_id: "ai_kikoto_mahiro_female",
    base_gender: "female",
    pitch_shift: -1,
    speed: 0.86,
    stability: 7,
    protect: 0.48,
    rms_mix: 0.15,
    noise_gate_db: -33,
    is_builtin: true,
    created_at: 14,
  },
];

function loadProfiles(): VoiceProfileConfig[] {
  if (typeof localStorage === "undefined") return [...DEFAULT_VOICE_PROFILES];
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return [...DEFAULT_VOICE_PROFILES];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed) || parsed.length === 0) return [...DEFAULT_VOICE_PROFILES];
    const byId = new Map<string, VoiceProfileConfig>();
    for (const def of DEFAULT_VOICE_PROFILES) byId.set(def.id, def);
    for (const item of parsed) {
      if (item && typeof item.id === "string" && typeof item.model_id === "string") {
        byId.set(item.id, item);
      }
    }
    return Array.from(byId.values());
  } catch {
    return [...DEFAULT_VOICE_PROFILES];
  }
}

export const voiceProfiles = writable<VoiceProfileConfig[]>(loadProfiles());
export const activeVoiceProfileId = writable<string>(
  (typeof localStorage !== "undefined" && localStorage.getItem(ACTIVE_PROFILE_KEY)) ||
    DEFAULT_VOICE_PROFILES[0].id,
);

voiceProfiles.subscribe((list) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(list));
    } catch {}
  }
});

activeVoiceProfileId.subscribe((id) => {
  if (typeof localStorage !== "undefined") {
    try {
      localStorage.setItem(ACTIVE_PROFILE_KEY, id);
    } catch {}
  }
});

export function upsertVoiceProfile(profile: VoiceProfileConfig) {
  voiceProfiles.update((list) => {
    const idx = list.findIndex((p) => p.id === profile.id);
    if (idx >= 0) {
      const next = [...list];
      next[idx] = profile;
      return next;
    }
    return [profile, ...list];
  });
  activeVoiceProfileId.set(profile.id);
}

export function deleteVoiceProfile(id: string) {
  voiceProfiles.update((list) => list.filter((p) => p.id !== id || p.is_builtin));
  if (get(activeVoiceProfileId) === id) {
    activeVoiceProfileId.set(DEFAULT_VOICE_PROFILES[0].id);
  }
}

export function buildVoiceProfileShareJson(profile: VoiceProfileConfig): string {
  return JSON.stringify(
    {
      raydrop_voice_profile: 1,
      profile: {
        ...profile,
        is_builtin: false,
      },
    },
    null,
    2,
  );
}

export function parseVoiceProfileShareJson(raw: string): VoiceProfileConfig | null {
  try {
    const parsed = JSON.parse(raw.trim());
    const p = parsed?.raydrop_voice_profile ? parsed.profile : parsed;
    if (!p || typeof p.name !== "string" || typeof p.model_id !== "string") return null;
    return {
      id: typeof p.id === "string" && !p.id.startsWith("vp_") ? p.id : `vp_imp_${Date.now()}`,
      name: p.name.trim() || "Imported Voice",
      description: String(p.description || "Shared Voice Profile"),
      prompt: p.prompt ? String(p.prompt) : undefined,
      model_id: String(p.model_id),
      base_gender: p.base_gender === "male" || p.base_gender === "neutral" ? p.base_gender : "female",
      pitch_shift: Number.isFinite(Number(p.pitch_shift)) ? Number(p.pitch_shift) : 0,
      speed: Number.isFinite(Number(p.speed)) ? Math.min(2, Math.max(0.5, Number(p.speed))) : 1.0,
      stability: Number.isFinite(Number(p.stability)) ? Math.min(7, Math.max(1, Number(p.stability))) : 5,
      protect: Number.isFinite(Number(p.protect)) ? Math.min(0.5, Math.max(0.05, Number(p.protect))) : 0.45,
      rms_mix: Number.isFinite(Number(p.rms_mix)) ? Math.min(1, Math.max(0, Number(p.rms_mix))) : 0.15,
      noise_gate_db: Number.isFinite(Number(p.noise_gate_db)) ? Number(p.noise_gate_db) : -33,
      is_builtin: false,
      created_at: Date.now(),
    };
  } catch {
    return null;
  }
}
