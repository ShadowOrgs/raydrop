<script lang="ts">
  import { onMount } from "svelte";
  import { get } from "svelte/store";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import {
    Sparkles,
    Play,
    Square,
    Download,
    Share2,
    Upload,
    Wand2,
    Server,
    FileText,
    Mic,
    Copy,
    Check,
    Trash2,
    Plus,
    RefreshCw,
    Radio,
    Send,
  } from "lucide-svelte";
  import {
    voiceProfiles,
    activeVoiceProfileId,
    upsertVoiceProfile,
    deleteVoiceProfile,
    buildVoiceProfileShareJson,
    parseVoiceProfileShareJson,
    type VoiceProfileConfig,
  } from "../stores/voice_profiles";
  import { activeMainTab, cliQueuedFiles } from "../stores/state";
  import { addCustomSoundPad, activeSoundBoardId } from "../stores/soundboard";

  type StudioTab = "tts" | "design" | "dubbing" | "srt" | "gallery" | "api";
  let studioTab: StudioTab = "tts";

  interface VoiceGalleryItem {
    id: string;
    kind: "tts" | "podcast" | "dubbing" | "srt";
    title: string;
    profile_name: string;
    file_path: string;
    created_at: number;
  }
  let galleryItems: VoiceGalleryItem[] = [];
  let galleryFilter: "all" | "tts" | "podcast" | "dubbing" | "srt" = "all";

  interface AiModelEntry {
    id: string;
    name: string;
    category: string;
    format: string;
    installed: boolean;
  }

  let availableModels: AiModelEntry[] = [];
  let runtimeInstalled = false;
  let downloadingModelId = "";
  let downloadProgressPct = 0;
  let noticeMsg = "";
  let errorMsg = "";

  // TTS state
  let ttsText = "Halo! Ini adalah suara AI dari Raydrop Voice Studio. Kamu bisa mengubah gaya suara cukup dengan prompt.";
  let ttsBusy = false;
  let generatedAudioUrl = "";
  let audioEl: HTMLAudioElement | null = null;
  let isPlaying = false;
  let ttsHistory: { id: string; text: string; profileName: string; url: string; at: number }[] = [];

  // Voice Design Prompt state
  let designPrompt = "Suara cewek anime lembut, agak pelan, hangat dan stabil untuk narasi podcast";
  let designBusy = false;
  let shareModalOpen = false;
  let shareJsonText = "";
  let importJsonText = "";
  let copiedFlag = false;

  // Podcast / Dubbing state
  let podcastScript = "[Tsukuyomi Soft Narrator]: Selamat datang di podcast AI Raydrop!\n[Nanzhu Warm Host]: Hari ini kita bahas suara AI lokal tanpa biaya bulanan.";
  let podcastBusy = false;
  let podcastClips: { speaker: string; text: string; url: string }[] = [];
  let dubFilePath = "";
  let dubBusy = false;
  let dubOutputUrl = "";

  // Audio/Video -> SRT state
  let srtFilePath = "";
  let srtLang = "auto";
  let srtBusy = false;
  let srtResult = "";

  // ElevenLabs-compatible API state
  interface VoiceApiStatus {
    running: boolean;
    port: number;
    api_key: string;
    local_ip: string;
    tailscale_ip: string | null;
    public_url: string | null;
    voices_count: number;
  }
  let apiStatus: VoiceApiStatus | null = null;
  let apiPort = 17890;
  let apiKeyInput = "";
  let apiPublicUrlInput = "";
  let apiAutoTunnel = true;
  let apiBusy = false;
  let setupRuntimeBusy = false;

  async function handleSetupAiRuntime() {
    if (setupRuntimeBusy) return;
    setupRuntimeBusy = true;
    errorMsg = "";
    noticeMsg = "Menyiapkan AI Voice Runtime (Python 3.10 + rvc-python + PyAV)...";
    let unlisten: (() => void) | null = null;
    try {
      unlisten = await listen<string>("ai-voice-setup-progress", (ev) => {
        if (ev.payload) {
          noticeMsg = ev.payload;
        }
      });
      const res = await invoke<string>("ai_voice_setup_runtime");
      await refreshModelsAndApi();
      showNotice(res || "AI Voice Runtime siap digunakan!");
    } catch (e) {
      showError(e);
      await refreshModelsAndApi();
    } finally {
      if (unlisten) unlisten();
      setupRuntimeBusy = false;
    }
  }

  $: activeProfile =
    $voiceProfiles.find((p) => p.id === $activeVoiceProfileId) || $voiceProfiles[0];
  $: selectedModelEntry =
    availableModels.find((m) => m.id === activeProfile?.model_id) || null;

  function showNotice(msg: string) {
    errorMsg = "";
    noticeMsg = msg;
  }

  function showError(err: unknown) {
    noticeMsg = "";
    errorMsg = String(err);
  }

  async function handleDownloadModel(modelId: string) {
    const model = availableModels.find((m) => m.id === modelId);
    if (!model || downloadingModelId) return;
    downloadingModelId = model.id;
    downloadProgressPct = 0;
    errorMsg = "";
    noticeMsg = `Mengunduh model '${model.name}'...`;
    let unlisten: (() => void) | null = null;
    try {
      unlisten = await listen<{ model_id: string; percent: number }>(
        "ai-voice-download-progress",
        (ev) => {
          if (ev.payload?.model_id === model.id) {
            downloadProgressPct = ev.payload.percent || 0;
          }
        },
      );
      await invoke("ai_voice_download_model", { modelId: model.id });
      await refreshModelsAndApi();
      showNotice(`Model '${model.name}' berhasil di-download & siap digunakan!`);
    } catch (e) {
      showError(e);
    } finally {
      if (unlisten) unlisten();
      downloadingModelId = "";
      downloadProgressPct = 0;
    }
  }

  async function refreshModelsAndApi() {
    try {
      const st = await invoke<{ runtime_installed: boolean; models: AiModelEntry[] }>("ai_voice_get_status");
      runtimeInstalled = !!st?.runtime_installed;
      availableModels = (st?.models || []).filter((m) => m.format === "pth");
    } catch {}
    try {
      await syncProfilesToApi();
      apiStatus = await invoke<VoiceApiStatus>("voice_api_get_status");
      if (apiStatus) {
        apiPort = apiStatus.port || 17890;
        apiKeyInput = apiStatus.api_key || "";
        apiPublicUrlInput = apiStatus.public_url || "";
      }
    } catch {}
  }

  async function syncProfilesToApi() {
    const list = get(voiceProfiles).map((p) => ({
      id: p.id,
      name: p.name,
      description: p.description,
      model_id: p.model_id,
      base_gender: p.base_gender,
      pitch_shift: p.pitch_shift,
      speed: p.speed,
      stability: p.stability,
      protect: p.protect,
      rms_mix: p.rms_mix,
    }));
    await invoke("voice_api_sync_profiles", { profiles: list }).catch(() => {});
  }

  async function refreshGallery() {
    try {
      galleryItems = await invoke<VoiceGalleryItem[]>("ai_voice_gallery_list");
    } catch {}
  }

  async function saveToGallery(
    kind: "tts" | "podcast" | "dubbing" | "srt",
    title: string,
    profileName: string,
    contentOrDataUrl: string,
  ) {
    try {
      await invoke("ai_voice_gallery_save", {
        kind,
        title,
        profileName,
        contentOrDataUrl,
      });
      await refreshGallery();
    } catch {}
  }

  async function handlePlayGalleryItem(item: VoiceGalleryItem) {
    try {
      const res = await invoke<string>("ai_voice_gallery_read_data_url", { filePath: item.file_path });
      if (item.kind === "srt") {
        srtResult = res;
        studioTab = "srt";
        showNotice(`Subtitle "${item.title}" dimuat ke editor .SRT.`);
      } else {
        playAudioUrl(res, 1.0);
      }
    } catch (e) {
      showError(e);
    }
  }

  async function handleDownloadGalleryItem(item: VoiceGalleryItem) {
    try {
      const res = await invoke<string>("ai_voice_gallery_read_data_url", { filePath: item.file_path });
      if (item.kind === "srt") {
        const dest = await save({
          defaultPath: `${item.id}.srt`,
          filters: [{ name: "SubRip Subtitle", extensions: ["srt"] }],
        });
        if (!dest) return;
        await invoke("soundboard_write_text_file", { path: dest, content: res });
        showNotice(`Disimpan ke ${dest}`);
      } else {
        await handleSaveWav(res, `${item.id}.wav`);
      }
    } catch (e) {
      showError(e);
    }
  }

  async function handleSoundboardGalleryItem(item: VoiceGalleryItem) {
    if (item.kind === "srt") return;
    try {
      const res = await invoke<string>("ai_voice_gallery_read_data_url", { filePath: item.file_path });
      addCustomSoundPad(item.title, res, get(activeSoundBoardId), "indigo");
      showNotice(`"${item.title}" ditambahkan ke Soundboard!`);
    } catch (e) {
      showError(e);
    }
  }

  function handleShareGalleryItem(item: VoiceGalleryItem) {
    cliQueuedFiles.update((prev) => (prev.includes(item.file_path) ? prev : [...prev, item.file_path]));
    activeMainTab.set("transfers");
  }

  async function handleDeleteGalleryItem(id: string) {
    try {
      await invoke("ai_voice_gallery_delete", { id });
      await refreshGallery();
    } catch (e) {
      showError(e);
    }
  }

  onMount(() => {
    void refreshModelsAndApi();
    void refreshGallery();
    const unsub = voiceProfiles.subscribe(() => {
      void syncProfilesToApi();
    });
    return () => unsub();
  });

  function updateActiveField<K extends keyof VoiceProfileConfig>(key: K, val: VoiceProfileConfig[K]) {
    if (!activeProfile) return;
    upsertVoiceProfile({ ...activeProfile, [key]: val });
  }

  async function concatAudioUrlsToWav(segments: { url: string; pauseSec?: number; rate?: number }[]): Promise<string> {
    const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
    const ctx = new AudioCtx();
    const decoded: { buf: AudioBuffer; pauseSamples: number }[] = [];
    const targetSr = ctx.sampleRate;
    let totalLen = 0;

    for (const seg of segments) {
      if (seg.url) {
        const resp = await fetch(seg.url);
        const arr = await resp.arrayBuffer();
        const buf = await ctx.decodeAudioData(arr);
        const pauseSamples = Math.round((seg.pauseSec || 0) * targetSr);
        totalLen += buf.length + pauseSamples;
        decoded.push({ buf, pauseSamples });
      } else if (seg.pauseSec) {
        const pauseSamples = Math.round(seg.pauseSec * targetSr);
        totalLen += pauseSamples;
        decoded.push({ buf: ctx.createBuffer(1, 1, targetSr), pauseSamples });
      }
    }

    const out = new Float32Array(Math.max(1, totalLen));
    let offset = 0;
    for (const item of decoded) {
      const ch = item.buf.getChannelData(0);
      if (item.buf.length > 1) {
        out.set(ch, offset);
        offset += ch.length;
      }
      offset += item.pauseSamples;
    }

    // Encode PCM 16-bit WAV
    const wavBuf = new ArrayBuffer(44 + out.length * 2);
    const view = new DataView(wavBuf);
    const writeStr = (o: number, s: string) => {
      for (let i = 0; i < s.length; i++) view.setUint8(o + i, s.charCodeAt(i));
    };
    writeStr(0, "RIFF");
    view.setUint32(4, 36 + out.length * 2, true);
    writeStr(8, "WAVE");
    writeStr(12, "fmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, targetSr, true);
    view.setUint32(28, targetSr * 2, true);
    view.setUint16(32, 2, true);
    view.setUint16(34, 16, true);
    writeStr(36, "data");
    view.setUint32(40, out.length * 2, true);
    let pos = 44;
    for (let i = 0; i < out.length; i++) {
      const s = Math.max(-1, Math.min(1, out[i]));
      view.setInt16(pos, s < 0 ? s * 0x8000 : s * 0x7fff, true);
      pos += 2;
    }
    try { await ctx.close(); } catch {}
    const blob = new Blob([wavBuf], { type: "audio/wav" });
    return await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result || ""));
      reader.onerror = () => reject(new Error("Gagal encode WAV"));
      reader.readAsDataURL(blob);
    });
  }

  async function handleGenerateTts() {
    if (!activeProfile || !ttsText.trim()) return;
    ttsBusy = true;
    errorMsg = "";
    noticeMsg = "Menghasilkan audio TTS & mengkonversi ke suara AI...";
    try {
      const parts = ttsText.trim().split(/(\[pause\s+[\d.]+s?\])/gi).filter(Boolean);
      let convertedUrl = "";
      if (parts.length > 1) {
        const segs: { url: string; pauseSec?: number }[] = [];
        for (const part of parts) {
          const m = part.match(/^\[pause\s+([\d.]+)s?\]$/i);
          if (m) {
            segs.push({ url: "", pauseSec: Math.min(5, Math.max(0.1, Number(m[1]) || 0.5)) });
          } else if (part.trim()) {
            const rawUrl = await invoke<string>("tts_speak_indonesian", { text: part.trim() });
            const conv = await invoke<string>("ai_voice_tts_convert_studio", {
              audioDataUrl: rawUrl,
              modelId: activeProfile.model_id,
              pitchShift: activeProfile.pitch_shift,
              filterRadius: activeProfile.stability,
              protect: activeProfile.protect,
              rmsMix: activeProfile.rms_mix,
            });
            segs.push({ url: conv });
          }
        }
        convertedUrl = await concatAudioUrlsToWav(segs);
      } else {
        const rawUrl = await invoke<string>("tts_speak_indonesian", { text: ttsText.trim() });
        convertedUrl = await invoke<string>("ai_voice_tts_convert_studio", {
          audioDataUrl: rawUrl,
          modelId: activeProfile.model_id,
          pitchShift: activeProfile.pitch_shift,
          filterRadius: activeProfile.stability,
          protect: activeProfile.protect,
          rmsMix: activeProfile.rms_mix,
        });
      }
      generatedAudioUrl = convertedUrl;
      ttsHistory = [
        {
          id: `tts_${Date.now()}`,
          text: ttsText.trim().slice(0, 80),
          profileName: activeProfile.name,
          url: convertedUrl,
          at: Date.now(),
        },
        ...ttsHistory.slice(0, 9),
      ];
      void saveToGallery("tts", ttsText.trim().slice(0, 60), activeProfile.name, convertedUrl);
      playAudioUrl(convertedUrl, activeProfile.speed);
      showNotice(`Audio selesai dibuat & disimpan ke Gallery ("${activeProfile.name}").`);
    } catch (e) {
      showError(e);
    } finally {
      ttsBusy = false;
    }
  }

  function playAudioUrl(url: string, rate = 1.0) {
    stopAudioPlayback();
    const a = new Audio(url);
    a.playbackRate = rate;
    a.onended = () => {
      isPlaying = false;
      audioEl = null;
    };
    a.onerror = () => {
      isPlaying = false;
      audioEl = null;
    };
    audioEl = a;
    isPlaying = true;
    void a.play();
  }

  function stopAudioPlayback() {
    if (audioEl) {
      try {
        audioEl.pause();
        audioEl.currentTime = 0;
      } catch {}
      audioEl = null;
    }
    isPlaying = false;
  }

  async function handleSaveWav(url: string, defaultName = "raydrop-voice.wav") {
    if (!url) return;
    try {
      const dest = await save({
        defaultPath: defaultName,
        filters: [{ name: "WAV Audio", extensions: ["wav"] }],
      });
      if (!dest) return;
      await invoke("ai_voice_write_binary_file", { path: dest, dataUrl: url });
      showNotice(`Audio disimpan ke ${dest}`);
    } catch (e) {
      showError(e);
    }
  }

  function handleSendToSoundboard(url: string) {
    if (!url || !activeProfile) return;
    addCustomSoundPad(`${activeProfile.name} TTS`, url, get(activeSoundBoardId), "indigo");
    showNotice(`Clip ditambahkan ke Soundboard!`);
  }

  async function handleDesignFromPrompt() {
    if (!designPrompt.trim()) return;
    designBusy = true;
    errorMsg = "";
    noticeMsg = "AI sedang merancang konfigurasi voice dari prompt...";
    try {
      const raw = await invoke<string>("ai_voice_design_from_prompt", { prompt: designPrompt.trim() });
      const cleaned = raw.replace(/^```json\s*/i, "").replace(/```$/i, "").trim();
      const parsed = JSON.parse(cleaned);
      const newProfile: VoiceProfileConfig = {
        id: `vp_ai_${Date.now()}`,
        name: String(parsed.name || "AI Designed Voice"),
        description: String(parsed.description || designPrompt.trim()),
        prompt: designPrompt.trim(),
        model_id: String(parsed.model_id || availableModels[0]?.id || "ai_tsukuyomi_female"),
        base_gender: parsed.base_gender === "male" ? "male" : "female",
        pitch_shift: Number.isFinite(Number(parsed.pitch_shift)) ? Number(parsed.pitch_shift) : 0,
        speed: Number.isFinite(Number(parsed.speed)) ? Math.min(1.5, Math.max(0.75, Number(parsed.speed))) : 1.0,
        stability: Number.isFinite(Number(parsed.stability)) ? Math.min(7, Math.max(1, Number(parsed.stability))) : 5,
        protect: Number.isFinite(Number(parsed.protect)) ? Math.min(0.5, Math.max(0.1, Number(parsed.protect))) : 0.45,
        rms_mix: Number.isFinite(Number(parsed.rms_mix)) ? Math.min(1, Math.max(0.05, Number(parsed.rms_mix))) : 0.15,
        noise_gate_db: Number.isFinite(Number(parsed.noise_gate_db)) ? Number(parsed.noise_gate_db) : -33,
        is_builtin: false,
        created_at: Date.now(),
      };
      upsertVoiceProfile(newProfile);
      showNotice(`Voice Profile "${newProfile.name}" berhasil dibuat dari prompt!`);
    } catch (e) {
      showError(`Gagal merancang voice via AI: ${e}`);
    } finally {
      designBusy = false;
    }
  }

  function handleApplyToRayBot() {
    if (!activeProfile) return;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem("raydrop_raybot_ai_voice_enabled_v1", "true");
      localStorage.setItem("raydrop_raybot_ai_voice_model_v1", activeProfile.model_id);
      localStorage.setItem("raydrop_raybot_ai_voice_pitch_v1", String(activeProfile.pitch_shift));
    }
    void invoke("ai_voice_tts_warmup", { modelId: activeProfile.model_id }).catch(() => {});
    showNotice(`Profile "${activeProfile.name}" diterapkan ke RayBot AI Voice! Buka tab RayBot untuk mencoba.`);
  }

  function handleApplyToVoiceChanger() {
    if (!activeProfile) return;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem("raydrop_vc_ai_profile_v1", JSON.stringify(activeProfile));
    }
    activeMainTab.set("soundboard");
    showNotice(`Profile "${activeProfile.name}" siap dipakai di Soundboard -> Voice Changer -> AI Voices.`);
  }

  async function sendShareJsonToPeer() {
    if (!activeProfile || !shareJsonText) return;
    try {
      const saved = await invoke<VoiceGalleryItem>("ai_voice_gallery_save", {
        kind: "srt",
        title: `${activeProfile.name}.rayvoice.json`,
        profileName: activeProfile.name,
        contentOrDataUrl: shareJsonText,
      });
      const targetPath = saved.file_path.replace(/\.srt$/i, ".rayvoice.json");
      await invoke("soundboard_write_text_file", { path: targetPath, content: shareJsonText });
      cliQueuedFiles.update((prev) => (prev.includes(targetPath) ? prev : [...prev, targetPath]));
      shareModalOpen = false;
      activeMainTab.set("transfers");
    } catch (e) {
      showError(e);
    }
  }

  function openShareModal() {
    if (!activeProfile) return;
    shareJsonText = buildVoiceProfileShareJson(activeProfile);
    importJsonText = "";
    shareModalOpen = true;
  }

  async function copyShareText(txt: string) {
    try {
      await navigator.clipboard.writeText(txt);
      copiedFlag = true;
      setTimeout(() => (copiedFlag = false), 1800);
    } catch {}
  }

  function handleImportShareJson() {
    const parsed = parseVoiceProfileShareJson(importJsonText);
    if (!parsed) {
      showError("Format JSON Voice Profile tidak valid.");
      return;
    }
    upsertVoiceProfile(parsed);
    shareModalOpen = false;
    showNotice(`Voice Profile "${parsed.name}" berhasil di-import!`);
  }

  async function handleGeneratePodcast() {
    const lines = podcastScript
      .split("\n")
      .map((l) => l.trim())
      .filter(Boolean);
    if (lines.length === 0) return;
    podcastBusy = true;
    podcastClips = [];
    errorMsg = "";
    try {
      const profiles = get(voiceProfiles);
      for (const line of lines) {
        const match = line.match(/^\[([^\]]+)\]:\s*(.+)$/);
        const speakerName = match ? match[1].trim() : activeProfile?.name || "Speaker";
        const spokenText = match ? match[2].trim() : line;
        if (!spokenText) continue;
        const prof =
          profiles.find((p) => p.name.toLowerCase().includes(speakerName.toLowerCase())) ||
          activeProfile;
        if (!prof) continue;
        const rawUrl = await invoke<string>("tts_speak_indonesian", { text: spokenText });
        const converted = await invoke<string>("ai_voice_tts_convert_studio", {
          audioDataUrl: rawUrl,
          modelId: prof.model_id,
          pitchShift: prof.pitch_shift,
          filterRadius: prof.stability,
          protect: prof.protect,
          rmsMix: prof.rms_mix,
        });
        podcastClips = [...podcastClips, { speaker: prof.name, text: spokenText, url: converted }];
      }
      if (podcastClips.length > 0) {
        const merged = await concatAudioUrlsToWav(podcastClips.map((c) => ({ url: c.url, pauseSec: 0.25 })));
        await saveToGallery("podcast", `Podcast (${podcastClips.length} segmen)`, "Multi-Speaker", merged);
      }
      showNotice(`Podcast/Dialog selesai (${podcastClips.length} segmen) & disimpan ke Gallery.`);
    } catch (e) {
      showError(e);
    } finally {
      podcastBusy = false;
    }
  }

  async function pickDubFile() {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Audio / Video", extensions: ["mp3", "wav", "m4a", "ogg", "mp4", "mkv", "mov", "webm"] }],
    });
    if (typeof picked === "string") dubFilePath = picked;
  }

  async function handleDubMedia() {
    if (!dubFilePath || !activeProfile) return;
    dubBusy = true;
    errorMsg = "";
    noticeMsg = "Mengkonversi suara audio/video ke karakter AI...";
    try {
      dubOutputUrl = await invoke<string>("ai_voice_dub_media_file", {
        mediaPath: dubFilePath,
        modelId: activeProfile.model_id,
        pitchShift: activeProfile.pitch_shift,
        filterRadius: activeProfile.stability,
        protect: activeProfile.protect,
        rmsMix: activeProfile.rms_mix,
      });
      playAudioUrl(dubOutputUrl, 1.0);
      await saveToGallery("dubbing", dubFilePath.split(/[\\/]/).pop() || "Dubbed Audio", activeProfile.name, dubOutputUrl);
      showNotice("Dubbing suara AI selesai & disimpan ke Gallery!");
    } catch (e) {
      showError(e);
    } finally {
      dubBusy = false;
    }
  }

  async function pickSrtFile() {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Audio / Video", extensions: ["mp3", "wav", "m4a", "ogg", "mp4", "mkv", "mov", "webm", "avi"] }],
    });
    if (typeof picked === "string") srtFilePath = picked;
  }

  async function handleGenerateSrt() {
    if (!srtFilePath) return;
    srtBusy = true;
    errorMsg = "";
    noticeMsg = "Mengekstrak audio via PyAV & membuat subtitle .srt...";
    try {
      srtResult = await invoke<string>("ai_voice_transcribe_to_srt", {
        mediaPath: srtFilePath,
        language: srtLang,
      });
      await saveToGallery("srt", srtFilePath.split(/[\\/]/).pop() || "Subtitle", srtLang, srtResult);
      showNotice("Subtitle .srt berhasil dibuat & disimpan ke Gallery!");
    } catch (e) {
      showError(e);
    } finally {
      srtBusy = false;
    }
  }

  async function handleSaveSrtFile() {
    if (!srtResult.trim()) return;
    try {
      const dest = await save({
        defaultPath: "subtitle.srt",
        filters: [{ name: "SubRip Subtitle", extensions: ["srt"] }],
      });
      if (!dest) return;
      await invoke("soundboard_write_text_file", { path: dest, content: srtResult });
      showNotice(`File .srt disimpan ke ${dest}`);
    } catch (e) {
      showError(e);
    }
  }

  async function handleToggleApi() {
    apiBusy = true;
    errorMsg = "";
    try {
      await syncProfilesToApi();
      await invoke("voice_api_set_config", {
        apiKey: apiKeyInput,
        publicUrl: apiPublicUrlInput,
      });
      if (apiStatus?.running) {
        apiStatus = await invoke<VoiceApiStatus>("voice_api_stop");
        if (apiPublicUrlInput.includes(".trycloudflare.com")) {
          apiPublicUrlInput = "";
        }
        showNotice("TTS API Server dihentikan.");
      } else {
        if (apiAutoTunnel && apiPublicUrlInput.includes(".trycloudflare.com")) {
          apiPublicUrlInput = "";
        }
        apiStatus = await invoke<VoiceApiStatus>("voice_api_start", {
          port: Number(apiPort) || 17890,
          autoTunnel: apiAutoTunnel,
        });
        if (apiStatus?.public_url) {
          apiPublicUrlInput = apiStatus.public_url;
        }
        showNotice(
          apiStatus?.public_url
            ? `TTS API Server & Public Tunnel aktif (${apiStatus.public_url})!`
            : `TTS API Server aktif di port ${apiStatus.port}!`,
        );
      }
    } catch (e) {
      showError(e);
    } finally {
      apiBusy = false;
    }
  }
</script>

<div class="flex-1 flex flex-col h-full bg-slate-950 text-slate-100 overflow-hidden">
  <!-- Header -->
  <div class="px-4 sm:px-6 py-3.5 border-b border-white/[0.08] bg-slate-900/70 flex flex-wrap items-center justify-between gap-3 shrink-0">
    <div class="flex items-center gap-3">
      <div class="w-9 h-9 rounded-xl bg-gradient-to-br from-indigo-500/30 to-cyan-500/30 border border-indigo-400/40 flex items-center justify-center text-indigo-300">
        <Sparkles class="w-5 h-5" />
      </div>
      <div>
        <div class="flex items-center gap-2 flex-wrap">
          <h1 class="text-sm sm:text-base font-bold text-white">AI Voice Studio (ElevenLabs-Style)</h1>
          {#if runtimeInstalled}
            <span class="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[10px] font-bold text-emerald-300">
              AI Runtime Siap
            </span>
          {:else}
            <span class="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/35 text-[10px] font-bold text-amber-300">
              AI Runtime Belum Terinstall
            </span>
          {/if}
        </div>
        <p class="text-[11px] text-slate-400">
          Text-to-Speech, Prompt Voice Design, Dubbing, Auto-SRT &amp; Local/Tailscale/Public API
        </p>
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-1.5 bg-slate-950/80 p-1 rounded-xl border border-white/[0.08]">
      {#each [
        { id: "tts", label: "TTS Studio" },
        { id: "design", label: "Voice Design" },
        { id: "dubbing", label: "Podcast & Dubbing" },
        { id: "srt", label: "Audio/Video → SRT" },
        { id: "gallery", label: `Gallery (${galleryItems.length})` },
        { id: "api", label: "TTS API" },
      ] as tab}
        <button
          type="button"
          on:click={() => (studioTab = tab.id)}
          class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {studioTab === tab.id
            ? 'bg-indigo-600 text-white shadow-sm'
            : 'text-slate-400 hover:text-white'}"
        >
          {tab.label}
        </button>
      {/each}
    </div>
  </div>

  {#if !runtimeInstalled}
    <div class="mx-4 sm:mx-6 mt-3 p-3 rounded-2xl bg-amber-500/10 border border-amber-500/35 flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-0.5">
        <div class="flex items-center gap-2">
          <span class="px-2 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/40 text-[10px] font-bold uppercase tracking-wider text-amber-300">
            AI Runtime Belum Terinstall
          </span>
          <span class="text-xs font-semibold text-amber-100">
            Model suara tidak dapat di-generate / diputar sebelum AI Runtime disiapkan.
          </span>
        </div>
        <p class="text-[11px] text-amber-200/80">
          Klik <strong>Setup AI Runtime</strong> untuk mengunduh Python 3.10 terisolasi, PyTorch, PyAV &amp; rvc-python secara otomatis.
        </p>
      </div>
      <button
        type="button"
        disabled={setupRuntimeBusy}
        on:click={handleSetupAiRuntime}
        class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 text-xs font-bold cursor-pointer shrink-0"
      >
        {setupRuntimeBusy ? "Menyiapkan Runtime..." : "Setup AI Runtime"}
      </button>
    </div>
  {/if}

  {#if noticeMsg}
    <div class="mx-4 sm:mx-6 mt-3 p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300">
      {noticeMsg}
    </div>
  {/if}
  {#if errorMsg}
    <div class="mx-4 sm:mx-6 mt-3 p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300 flex flex-wrap items-center justify-between gap-2">
      <span>{errorMsg}</span>
      {#if selectedModelEntry && !selectedModelEntry.installed}
        <button
          type="button"
          on:click={() => handleDownloadModel(selectedModelEntry.id)}
          disabled={!!downloadingModelId}
          class="px-3 py-1 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white font-bold text-[11px] flex items-center gap-1.5 cursor-pointer"
        >
          <Download class="w-3.5 h-3.5" />
          <span>
            {downloadingModelId === selectedModelEntry.id
              ? `Downloading ${downloadProgressPct}%...`
              : `Download ${selectedModelEntry.name}`}
          </span>
        </button>
      {/if}
    </div>
  {/if}

  <div class="flex-1 overflow-y-auto px-4 sm:px-6 py-4 space-y-5">
    <!-- Active Voice Profile Bar -->
    <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2 flex-wrap">
          <span class="text-xs font-bold text-slate-300">Voice Profile:</span>
          <select
            value={$activeVoiceProfileId}
            on:change={(e) => activeVoiceProfileId.set(e.currentTarget.value)}
            class="px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white outline-none"
          >
            {#each $voiceProfiles as prof}
              <option value={prof.id}>
                [{prof.base_gender === "male" ? "Cowok" : "Cewek"}] {prof.name}
              </option>
            {/each}
          </select>
          <button
            type="button"
            on:click={openShareModal}
            class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs text-cyan-300 font-semibold flex items-center gap-1 cursor-pointer"
          >
            <Share2 class="w-3.5 h-3.5" />
            <span>Share / Import</span>
          </button>
          {#if activeProfile && !activeProfile.is_builtin}
            <button
              type="button"
              on:click={() => deleteVoiceProfile(activeProfile.id)}
              class="p-1.5 rounded-xl bg-slate-800 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
              title="Hapus profile"
            >
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          {/if}
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            on:click={handleApplyToRayBot}
            class="px-3 py-1.5 rounded-xl bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-200 border border-cyan-500/40 text-xs font-bold cursor-pointer"
          >
            Pakai di RayBot
          </button>
          <button
            type="button"
            on:click={handleApplyToVoiceChanger}
            class="px-3 py-1.5 rounded-xl bg-pink-500/20 hover:bg-pink-500/30 text-pink-200 border border-pink-500/40 text-xs font-bold cursor-pointer"
          >
            Pakai di Voice Changer
          </button>
        </div>
      </div>

      {#if activeProfile}
        <div class="grid grid-cols-2 sm:grid-cols-5 gap-3 pt-2 border-t border-white/[0.06]">
          <div>
            <div class="flex justify-between text-[10px] text-slate-400 mb-1">
              <span>Model AI</span>
              {#if selectedModelEntry && !selectedModelEntry.installed}
                <button
                  type="button"
                  on:click={() => handleDownloadModel(selectedModelEntry.id)}
                  disabled={!!downloadingModelId}
                  class="text-indigo-400 hover:text-indigo-300 font-bold flex items-center gap-1 cursor-pointer disabled:opacity-50"
                >
                  <Download class="w-3 h-3" />
                  <span>
                    {downloadingModelId === selectedModelEntry.id
                      ? `${downloadProgressPct}%`
                      : "Download"}
                  </span>
                </button>
              {/if}
            </div>
            <div class="flex items-center gap-1.5">
              <select
                value={activeProfile.model_id}
                on:change={(e) => updateActiveField("model_id", e.currentTarget.value)}
                class="w-full px-2 py-1 rounded-lg bg-slate-950 border border-slate-700 text-[11px] text-white"
              >
                {#each availableModels as m}
                  <option value={m.id}>{m.name} {m.installed ? "" : "(Belum download)"}</option>
                {/each}
              </select>
              {#if selectedModelEntry && !selectedModelEntry.installed}
                <button
                  type="button"
                  on:click={() => handleDownloadModel(selectedModelEntry.id)}
                  disabled={!!downloadingModelId}
                  title="Download model AI ini"
                  class="shrink-0 px-2 py-1 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-[10px] font-bold flex items-center gap-1 cursor-pointer"
                >
                  <Download class="w-3 h-3" />
                  <span>{downloadingModelId === selectedModelEntry.id ? `${downloadProgressPct}%` : "Unduh"}</span>
                </button>
              {/if}
            </div>
          </div>
          <div>
            <div class="flex justify-between text-[10px] text-slate-400 mb-1">
              <span>Pitch Shift</span>
              <span class="font-mono text-indigo-300">{activeProfile.pitch_shift} st</span>
            </div>
            <input
              type="range"
              min="-12"
              max="12"
              step="1"
              value={activeProfile.pitch_shift}
              on:input={(e) => updateActiveField("pitch_shift", Number(e.currentTarget.value))}
              class="w-full accent-indigo-500"
            />
          </div>
          <div>
            <div class="flex justify-between text-[10px] text-slate-400 mb-1">
              <span>Stability</span>
              <span class="font-mono text-cyan-300">{activeProfile.stability}</span>
            </div>
            <input
              type="range"
              min="1"
              max="7"
              step="1"
              value={activeProfile.stability}
              on:input={(e) => updateActiveField("stability", Number(e.currentTarget.value))}
              class="w-full accent-cyan-500"
            />
          </div>
          <div>
            <div class="flex justify-between text-[10px] text-slate-400 mb-1">
              <span>Clarity (Protect)</span>
              <span class="font-mono text-emerald-300">{activeProfile.protect.toFixed(2)}</span>
            </div>
            <input
              type="range"
              min="0.1"
              max="0.5"
              step="0.05"
              value={activeProfile.protect}
              on:input={(e) => updateActiveField("protect", Number(e.currentTarget.value))}
              class="w-full accent-emerald-500"
            />
          </div>
          <div>
            <div class="flex justify-between text-[10px] text-slate-400 mb-1">
              <span>Speed</span>
              <span class="font-mono text-amber-300">{activeProfile.speed.toFixed(2)}×</span>
            </div>
            <input
              type="range"
              min="0.75"
              max="1.5"
              step="0.05"
              value={activeProfile.speed}
              on:input={(e) => updateActiveField("speed", Number(e.currentTarget.value))}
              class="w-full accent-amber-500"
            />
          </div>
        </div>
      {/if}
    </div>

    {#if studioTab === "tts"}
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
        <div class="flex items-center justify-between">
          <span class="text-xs font-bold text-white">Text-to-Speech Generator</span>
          <span class="text-[11px] font-mono text-slate-400">{ttsText.length} karakter</span>
        </div>
        <textarea
          bind:value={ttsText}
          rows="5"
          placeholder="Tulis teks yang ingin diucapkan oleh suara AI..."
          class="w-full p-3 rounded-xl bg-slate-950 border border-slate-800 text-sm text-white outline-none focus:border-indigo-500"
        ></textarea>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <button
              type="button"
              disabled={ttsBusy || !runtimeInstalled}
              on:click={handleGenerateTts}
              class="px-4 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Play class="w-3.5 h-3.5" />
              <span>{ttsBusy ? "Generating..." : "Generate & Play"}</span>
            </button>
            {#if isPlaying}
              <button
                type="button"
                on:click={stopAudioPlayback}
                class="px-3 py-2 rounded-xl bg-rose-600 text-white text-xs font-bold flex items-center gap-1 cursor-pointer"
              >
                <Square class="w-3.5 h-3.5" />
                <span>Stop</span>
              </button>
            {/if}
          </div>
          {#if generatedAudioUrl}
            <div class="flex items-center gap-2">
              <button
                type="button"
                on:click={() => handleSaveWav(generatedAudioUrl)}
                class="px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-200 flex items-center gap-1 cursor-pointer"
              >
                <Download class="w-3.5 h-3.5" />
                <span>Download WAV</span>
              </button>
              <button
                type="button"
                on:click={() => handleSendToSoundboard(generatedAudioUrl)}
                class="px-3 py-2 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-200 border border-emerald-500/40 text-xs font-semibold flex items-center gap-1 cursor-pointer"
              >
                <Send class="w-3.5 h-3.5" />
                <span>Ke Soundboard</span>
              </button>
            </div>
          {/if}
        </div>
        {#if !runtimeInstalled}
          <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-amber-300 bg-amber-500/10 border border-amber-500/25 rounded-xl px-3 py-2">
            <span>AI Voice Runtime belum disiapkan. Klik <strong>Setup AI Runtime</strong> untuk mengaktifkan generate &amp; play suara.</span>
            <button
              type="button"
              disabled={setupRuntimeBusy}
              on:click={handleSetupAiRuntime}
              class="px-2.5 py-1 rounded-lg bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-[11px] cursor-pointer"
            >
              {setupRuntimeBusy ? "Menyiapkan..." : "Setup AI Runtime"}
            </button>
          </div>
        {/if}
      </div>

      {#if ttsHistory.length > 0}
        <div class="p-4 rounded-2xl bg-slate-900/50 border border-white/[0.06] space-y-2">
          <div class="text-xs font-bold text-slate-300">Riwayat Generate</div>
          <div class="space-y-2">
            {#each ttsHistory as item}
              <div class="flex items-center justify-between gap-3 p-2.5 rounded-xl bg-slate-950/70 border border-white/[0.05]">
                <div class="min-w-0">
                  <div class="text-xs text-white truncate">{item.text}</div>
                  <div class="text-[10px] text-slate-400">{item.profileName}</div>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    on:click={() => playAudioUrl(item.url, 1.0)}
                    class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-cyan-300 cursor-pointer"
                  >
                    Play
                  </button>
                  <button
                    type="button"
                    on:click={() => handleSaveWav(item.url, `${item.id}.wav`)}
                    class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-slate-300 cursor-pointer"
                  >
                    WAV
                  </button>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    {:else if studioTab === "design"}
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
        <div class="flex items-center gap-2">
          <Wand2 class="w-4 h-4 text-indigo-400" />
          <h2 class="text-xs font-bold text-white">Prompt-to-Voice Design (Otomatis via AI)</h2>
        </div>
        <p class="text-[11px] text-slate-400">
          Deskripsikan karakter suara yang Anda inginkan. AI akan memilihkan model, pitch, stabilitas, clarity, dan kecepatan secara otomatis.
        </p>
        <textarea
          bind:value={designPrompt}
          rows="3"
          placeholder="Contoh: Suara cowok dewasa hangat, agak pelan, cocok untuk host berita teknologi..."
          class="w-full p-3 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white outline-none focus:border-indigo-500"
        ></textarea>
        <button
          type="button"
          disabled={designBusy}
          on:click={handleDesignFromPrompt}
          class="px-4 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
        >
          {designBusy ? "Merancang Config..." : "Generate Voice Config"}
        </button>
      </div>
    {:else if studioTab === "dubbing"}
      <div class="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
          <div class="text-xs font-bold text-white">Multi-Speaker Podcast / Dialog Mode</div>
          <p class="text-[11px] text-slate-400">
            Gunakan format <code class="text-indigo-300">[Nama Profile]: teks</code> untuk memadukan suara Cewek &amp; Cowok.
          </p>
          <textarea
            bind:value={podcastScript}
            rows="6"
            class="w-full p-3 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white font-mono outline-none"
          ></textarea>
          <button
            type="button"
            disabled={podcastBusy}
            on:click={handleGeneratePodcast}
            class="px-4 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
          >
            {podcastBusy ? "Merender Dialog..." : "Render Multi-Speaker"}
          </button>
          {#if podcastClips.length > 0}
            <div class="space-y-1.5 pt-2">
              {#each podcastClips as clip, i}
                <div class="flex items-center justify-between gap-2 p-2 rounded-xl bg-slate-950/70 text-xs">
                  <span class="truncate text-slate-300"><strong>{clip.speaker}:</strong> {clip.text}</span>
                  <button
                    type="button"
                    on:click={() => playAudioUrl(clip.url)}
                    class="px-2 py-1 rounded bg-slate-800 text-cyan-300 shrink-0 cursor-pointer"
                  >
                    Play #{i + 1}
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
          <div class="text-xs font-bold text-white">Speech-to-Speech (Dubbing Audio / Video)</div>
          <p class="text-[11px] text-slate-400">
            Pilih file MP3/WAV/MP4/MKV untuk mengubah warna suaranya ke Voice Profile yang sedang aktif.
          </p>
          <div class="flex items-center gap-2">
            <input
              type="text"
              readonly
              value={dubFilePath}
              placeholder="Belum ada file dipilih..."
              class="flex-1 px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs text-slate-300"
            />
            <button
              type="button"
              on:click={pickDubFile}
              class="px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-white cursor-pointer"
            >
              Pilih File
            </button>
          </div>
          <div class="flex items-center gap-2">
            <button
              type="button"
              disabled={dubBusy || !dubFilePath}
              on:click={handleDubMedia}
              class="px-4 py-2 rounded-xl bg-pink-600 hover:bg-pink-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
            >
              {dubBusy ? "Memproses Dubbing..." : "Dubbing ke Suara AI"}
            </button>
            {#if dubOutputUrl}
              <button
                type="button"
                on:click={() => handleSaveWav(dubOutputUrl, "dubbed-ai.wav")}
                class="px-3 py-2 rounded-xl bg-slate-800 text-xs text-emerald-300 cursor-pointer"
              >
                Download WAV
              </button>
            {/if}
          </div>
        </div>
      </div>
    {:else if studioTab === "srt"}
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
        <div class="flex items-center gap-2">
          <FileText class="w-4 h-4 text-cyan-400" />
          <h2 class="text-xs font-bold text-white">Upload Audio / Video → Auto Subtitle (.srt)</h2>
        </div>
        <p class="text-[11px] text-slate-400">
          Ekstrak audio dari MP3, WAV, MP4, MKV, MOV secara otomatis via PyAV lalu buat subtitle <code class="text-cyan-300">.srt</code>.
        </p>
        <div class="flex flex-wrap items-center gap-2">
          <input
            type="text"
            readonly
            value={srtFilePath}
            placeholder="Pilih file audio/video..."
            class="flex-1 min-w-[220px] px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs text-slate-300"
          />
          <select
            bind:value={srtLang}
            class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white"
          >
            <option value="auto">Auto Detect</option>
            <option value="id">Indonesia (id)</option>
            <option value="en">English (en)</option>
            <option value="ja">Japanese (ja)</option>
          </select>
          <button
            type="button"
            on:click={pickSrtFile}
            class="px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-white cursor-pointer"
          >
            Pilih Audio/Video
          </button>
          <button
            type="button"
            disabled={srtBusy || !srtFilePath}
            on:click={handleGenerateSrt}
            class="px-4 py-2 rounded-xl bg-cyan-600 hover:bg-cyan-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
          >
            {srtBusy ? "Transkripsi..." : "Generate .SRT"}
          </button>
        </div>

        {#if srtResult}
          <textarea
            bind:value={srtResult}
            rows="10"
            class="w-full p-3 rounded-xl bg-slate-950 border border-slate-800 text-xs font-mono text-emerald-200 outline-none"
          ></textarea>
          <div class="flex items-center gap-2">
            <button
              type="button"
              on:click={handleSaveSrtFile}
              class="px-3 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-bold flex items-center gap-1 cursor-pointer"
            >
              <Download class="w-3.5 h-3.5" />
              <span>Download .SRT</span>
            </button>
            <button
              type="button"
              on:click={() => copyShareText(srtResult)}
              class="px-3 py-2 rounded-xl bg-slate-800 text-xs text-slate-200 cursor-pointer"
            >
              Copy SRT
            </button>
          </div>
        {/if}
      </div>
    {:else if studioTab === "gallery"}
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 class="text-xs font-bold text-white">Gallery &amp; Riwayat Hasil Generate</h2>
            <p class="text-[11px] text-slate-400">
              Semua hasil TTS, Podcast, Dubbing, dan .SRT tersimpan di disk — siap diputar, di-download, atau di-share ke device lain.
            </p>
          </div>
          <div class="flex items-center gap-1.5">
            {#each ["all", "tts", "podcast", "dubbing", "srt"] as f}
              <button
                type="button"
                on:click={() => (galleryFilter = f)}
                class="px-2.5 py-1 rounded-lg text-[11px] font-semibold uppercase cursor-pointer {galleryFilter === f
                  ? 'bg-indigo-600 text-white'
                  : 'bg-slate-800 text-slate-400 hover:text-white'}"
              >
                {f}
              </button>
            {/each}
          </div>
        </div>

        {#if galleryItems.filter((g) => galleryFilter === "all" || g.kind === galleryFilter).length === 0}
          <div class="p-6 text-center text-xs text-slate-500">
            Belum ada hasil generate di kategori ini.
          </div>
        {:else}
          <div class="space-y-2">
            {#each galleryItems.filter((g) => galleryFilter === "all" || g.kind === galleryFilter) as item (item.id)}
              <div class="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-slate-950/75 border border-white/[0.06]">
                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-2">
                    <span class="px-1.5 py-0.5 rounded text-[9px] font-mono font-bold uppercase bg-indigo-500/20 text-indigo-300">
                      {item.kind}
                    </span>
                    <span class="text-xs font-semibold text-white truncate">{item.title}</span>
                  </div>
                  <div class="text-[10px] text-slate-400 mt-0.5">
                    {item.profile_name} • {new Date(item.created_at).toLocaleString("id-ID")}
                  </div>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    on:click={() => handlePlayGalleryItem(item)}
                    class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-cyan-300 cursor-pointer"
                  >
                    {item.kind === "srt" ? "Buka SRT" : "Play"}
                  </button>
                  <button
                    type="button"
                    on:click={() => handleDownloadGalleryItem(item)}
                    class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-emerald-300 cursor-pointer"
                  >
                    Download
                  </button>
                  {#if item.kind !== "srt"}
                    <button
                      type="button"
                      on:click={() => handleSoundboardGalleryItem(item)}
                      class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-pink-300 cursor-pointer"
                    >
                      Soundboard
                    </button>
                  {/if}
                  <button
                    type="button"
                    on:click={() => handleShareGalleryItem(item)}
                    class="px-2.5 py-1 rounded-lg bg-indigo-500/20 hover:bg-indigo-500/30 text-indigo-200 border border-indigo-500/40 text-xs font-semibold cursor-pointer"
                  >
                    Share
                  </button>
                  <button
                    type="button"
                    on:click={() => handleDeleteGalleryItem(item.id)}
                    class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                    title="Hapus"
                  >
                    <Trash2 class="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else if studioTab === "api"}
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div class="text-xs font-bold text-white flex items-center gap-2">
              <Server class="w-4 h-4 text-emerald-400" />
              <span>ElevenLabs-Compatible TTS API Server</span>
            </div>
            <div class="text-[11px] text-slate-400 mt-0.5">
              Akses via Localhost, LAN, Tailscale (`100.x.x.x`), atau Public Tunnel URL.
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-3">
            <label class="flex items-center gap-1.5 text-[11px] text-slate-300 cursor-pointer select-none">
              <input type="checkbox" bind:checked={apiAutoTunnel} class="accent-emerald-500 rounded" />
              <span>Auto Public Tunnel</span>
            </label>
            <button
              type="button"
              disabled={apiBusy}
              on:click={handleToggleApi}
              class="px-4 py-2 rounded-xl text-xs font-bold cursor-pointer disabled:opacity-50 {apiStatus?.running
                ? 'bg-rose-600 hover:bg-rose-500 text-white'
                : 'bg-emerald-600 hover:bg-emerald-500 text-white'}"
            >
              {apiBusy
                ? "Menyiapkan Tunnel..."
                : apiStatus?.running
                  ? "Stop TTS API"
                  : "Aktifkan TTS API"}
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
          <div>
            <label class="block text-[10px] text-slate-400 mb-1">Port</label>
            <input
              type="number"
              bind:value={apiPort}
              class="w-full px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white font-mono"
            />
          </div>
          <div>
            <label class="block text-[10px] text-slate-400 mb-1">API Key (`xi-api-key`)</label>
            <input
              type="text"
              bind:value={apiKeyInput}
              class="w-full px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-cyan-300 font-mono"
            />
          </div>
          <div>
            <label class="block text-[10px] text-slate-400 mb-1">Public Tunnel URL (Otomatis / Custom)</label>
            <input
              type="text"
              bind:value={apiPublicUrlInput}
              placeholder={apiAutoTunnel ? "Otomatis dibuat saat Aktifkan TTS API..." : "https://your-tunnel.trycloudflare.com"}
              class="w-full px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-slate-200 font-mono"
            />
          </div>
        </div>

        {#if apiStatus}
          <div class="p-3 rounded-xl bg-slate-950/80 border border-slate-800 space-y-1.5 text-[11px] font-mono">
            <div class="text-slate-300">
              Local: <span class="text-cyan-300">http://127.0.0.1:{apiStatus.port}/v1/text-to-speech/{activeProfile?.id}</span>
            </div>
            <div class="text-slate-300">
              LAN: <span class="text-emerald-300">http://{apiStatus.local_ip}:{apiStatus.port}/v1/text-to-speech/{activeProfile?.id}</span>
            </div>
            {#if apiStatus.tailscale_ip}
              <div class="text-slate-300">
                Tailscale: <span class="text-indigo-300">http://{apiStatus.tailscale_ip}:{apiStatus.port}/v1/text-to-speech/{activeProfile?.id}</span>
              </div>
            {/if}
            {#if apiStatus.public_url}
              <div class="flex items-center justify-between gap-2 text-slate-300">
                <span class="truncate">
                  Public: <span class="text-amber-300">{apiStatus.public_url}/v1/text-to-speech/{activeProfile?.id}</span>
                </span>
                <button
                  type="button"
                  on:click={() => copyShareText(`${apiStatus?.public_url}/v1/text-to-speech/${activeProfile?.id}`)}
                  class="shrink-0 px-2 py-0.5 rounded bg-slate-800 hover:bg-slate-700 text-[10px] text-amber-200 cursor-pointer"
                >
                  Copy
                </button>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</div>

{#if shareModalOpen}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
    on:click|self={() => (shareModalOpen = false)}
  >
    <div class="w-full max-w-lg rounded-2xl bg-slate-900 border border-indigo-500/30 p-5 space-y-4">
      <div class="flex items-center justify-between">
        <h3 class="text-sm font-bold text-white">Share &amp; Import Voice Config</h3>
        <button
          type="button"
          on:click={() => (shareModalOpen = false)}
          class="text-xs text-slate-400 hover:text-white cursor-pointer"
        >
          Tutup
        </button>
      </div>
      <div class="space-y-1.5">
        <div class="flex items-center justify-between text-[11px] text-slate-300">
          <span>Share JSON ({activeProfile?.name})</span>
          <div class="flex items-center gap-1.5">
            <button
              type="button"
              on:click={sendShareJsonToPeer}
              class="px-2 py-0.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white cursor-pointer"
            >
              Kirim ke Peer
            </button>
            <button
              type="button"
              on:click={() => copyShareText(shareJsonText)}
              class="px-2 py-0.5 rounded bg-slate-800 text-cyan-300 cursor-pointer"
            >
              {copiedFlag ? "Copied!" : "Copy JSON"}
            </button>
          </div>
        </div>
        <textarea
          readonly
          value={shareJsonText}
          rows="5"
          class="w-full p-2.5 rounded-xl bg-slate-950 border border-slate-800 text-[11px] font-mono text-slate-300"
        ></textarea>
      </div>
      <div class="space-y-1.5">
        <div class="text-[11px] text-slate-300">Import Voice Config dari Device/User Lain</div>
        <textarea
          bind:value={importJsonText}
          rows="4"
          placeholder="Tempel JSON Voice Profile di sini..."
          class="w-full p-2.5 rounded-xl bg-slate-950 border border-slate-800 text-[11px] font-mono text-white"
        ></textarea>
        <button
          type="button"
          on:click={handleImportShareJson}
          class="px-4 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-bold cursor-pointer"
        >
          Import Voice Profile
        </button>
      </div>
    </div>
  </div>
{/if}
