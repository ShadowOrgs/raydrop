<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { get } from "svelte/store";
  import { listen } from "@tauri-apps/api/event";
  import {
    Settings,
    Plus,
    Square,
    Volume2,
    Mic,
    Keyboard,
    Trash2,
    RotateCcw,
    X,
    Download,
    CheckCircle2,
    AlertTriangle,
    LayoutGrid,
    Share2,
    Upload,
    Send,
    Sparkles,
    Headphones,
    Power,
    Circle,
    ShieldCheck,
    Music,
    Globe,
    Search,
    Sliders,
  } from "lucide-svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { activeMainTab, cliQueuedFiles, appSettings } from "../stores/state";
  import {
    voiceProfiles,
    activeVoiceProfileId,
    type VoiceProfileConfig,
  } from "../stores/voice_profiles";
  import {
    ANIME_VOICE_PRESETS,
    voiceChangerEnabled,
    stopVoiceChangerPipeline,
    voiceChangerPresetId,
    voiceChangerMonitor,
    voiceChangerGain,
    voiceChangerParams,
    voiceGateEnabled,
    voiceGateThresholdDb,
    voiceAutoDucking,
    voiceAmbienceMode,
    voiceAmbienceVolume,
    voiceChangerShortcuts,
    recordingVcShortcutKey,
    voiceChangerStatus,
    voiceChangerError,
    isRecordingVoiceTest,
    recordedVoiceUrl,
    recordedVoiceDataUrl,
    selectAnimeVoicePreset,
    updateVoiceChangerShortcut,
    startVoiceTestRecording,
    stopVoiceTestRecording,
    clearVoiceTestRecording,
    getVoiceAnalyser,
    customVoicePresets,
    saveCustomVoicePreset,
    deleteCustomVoicePreset,
    buildVoicePresetSharePayload,
    importVoicePresetBundle,
    type VoicePreset,
  } from "../stores/voicechanger";
  import {
    soundBoards,
    activeSoundBoardId,
    soundPads,
    soundMasterVolume,
    soundOverlapMode,
    soundSpeakerDeviceId,
    soundMicOutputDeviceId,
    soundRealMicDeviceId,
    soundMicPassthrough,
    stopMicPassthrough,
    restartMicPassthrough,
    playingPadIds,
    recordingShortcutPadId,
    micPassthroughStatus,
    playSoundPad,
    stopAllSounds,
    soundPlaybackError,
    updateSoundPadShortcut,
    updateSoundPadMeta,
    autoSelectDefaultAudioDevices,
    addCustomSoundPad,
    removeSoundPad,
    addSoundBoardTab,
    renameSoundBoardTab,
    removeSoundBoardTab,
    importSoundBoardBundle,
    resetSoundboardDefaults,
    formatShortcutFromEvent,
    type PadColor,
    type SoundPad,
  } from "../stores/soundboard";

  import { formatSoundDuration, measureSoundDuration } from "../utils/sound-duration";

  let activeViewMode: "soundboard" | "voicechanger" | "library" = "soundboard";
  let isEditMode = false;
  let isSettingsOpen = false;
  let isShareOpen = false;
  let shareBusy = false;
  let shareStatusMsg = "";
  let shareErrorMsg = "";
  let vcWaveCanvas: HTMLCanvasElement | null = null;
  export let active = true;

  let vcWaveRaf: number | null = null;
  let pageVisible = typeof document !== "undefined" && !document.hidden;
  let waveData = new Uint8Array(0);
  let voiceNoteStatusMsg = "";
  let isSavePresetModalOpen = false;
  let newPresetName = "";
  let newPresetSubtitle = "";
  let newPresetColor: VoicePreset["color"] = "purple";
  let isVoiceShareModalOpen = false;
  let voiceShareTargetId: string | undefined = undefined;
  let voiceShareStatusMsg = "";
  let voiceShareErrorMsg = "";
  let voiceShareBusy = false;

  function handleSaveCustomPreset() {
    if (!newPresetName.trim()) return;
    saveCustomVoicePreset(newPresetName, newPresetSubtitle || undefined, newPresetColor);
    newPresetName = "";
    newPresetSubtitle = "";
    isSavePresetModalOpen = false;
  }

  async function handleShareVoiceViaRaydrop() {
    voiceShareErrorMsg = "";
    voiceShareStatusMsg = "";
    voiceShareBusy = true;
    try {
      const bundle = buildVoicePresetSharePayload(voiceShareTargetId);
      const slug = bundle.preset.name.replace(/[^a-zA-Z0-9_-]+/g, "_") || "voice_preset";
      const filePath = await invoke<string>("soundboard_write_text_file", {
        filePath: null,
        defaultFilename: `${slug}.rayvoice.json`,
        content: JSON.stringify(bundle, null, 2),
      });
      cliQueuedFiles.update((prev) => [...prev, filePath]);
      isVoiceShareModalOpen = false;
      activeMainTab.set("transfers");
    } catch (e: any) {
      voiceShareErrorMsg = e?.toString() || "Gagal menyiapkan file racikan.";
    } finally {
      voiceShareBusy = false;
    }
  }

  interface PublicAudioPackMeta {
    id: string;
    kind: "soundboard" | "voicechanger";
    title: string;
    description: string;
    author_name: string;
    author_device_id: string;
    item_count: number;
    downloads: number;
    created_at: number;
  }

  let publicPacks: PublicAudioPackMeta[] = [];
  let publicLibLoading = false;
  let publicLibFilter: "all" | "soundboard" | "voicechanger" = "all";
  let publicLibSearch = "";
  let publicLibError = "";
  let publicLibNotice = "";
  let installingPackId = "";
  let deletingPackId = "";
  let publishBoardDesc = "";
  let publishBoardScope: "board" | "single" = "board";
  let publishSinglePadId = "";
  let publishVoiceDesc = "";

  // AI Voices Engine (ONNX / DirectML / CUDA) state
  interface AiVoiceModelEntry {
    id: string;
    name: string;
    subtitle: string;
    category: string;
    format: string;
    license: string;
    recommended_pitch: number;
    model_path: string;
    index_path?: string | null;
    download_url?: string | null;
    size_mb?: number | null;
    installed: boolean;
    is_custom: boolean;
  }
  interface AiVoiceEngineStatus {
    gpu_provider: string;
    gpu_name: string;
    runtime_installed: boolean;
    runtime_dir: string;
    models_dir: string;
    sidecar_running: boolean;
    active_model_id: string | null;
    models: AiVoiceModelEntry[];
  }
  let aiEngineStatus: AiVoiceEngineStatus | null = null;
  let aiEngineBusy = false;
  let aiEngineNotice = "";
  let aiEngineError = "";
  let vcEngineTab: "dsp" | "ai" = "dsp";
  let downloadingModelId: string | null = null;
  let downloadProgressPct = 0;
  let startingModelId: string | null = null;
  let aiPitchOffset = 0;
  let aiFilterRadius = 5;
  let aiProtect = 0.45;
  let aiRmsMix = 0.15;
  let aiNoiseGateDb = -33;
  let lastAiModelId: string | null = null;

  async function handleDownloadAiModel(model: AiVoiceModelEntry) {
    downloadingModelId = model.id;
    downloadProgressPct = 0;
    aiEngineError = "";
    aiEngineNotice = "";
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
      aiEngineNotice = `Model '${model.name}' berhasil di-download & siap digunakan!`;
      await refreshAiVoiceStatus();
    } catch (e: any) {
      aiEngineError = String(e);
    } finally {
      if (unlisten) unlisten();
      downloadingModelId = null;
      downloadProgressPct = 0;
    }
  }

  async function refreshAiVoiceStatus() {
    try {
      aiEngineStatus = await invoke<AiVoiceEngineStatus>("ai_voice_get_status");
    } catch (e) {
      console.warn("AI voice status unavailable:", e);
    }
  }

  async function handleSetupAiRuntime() {
    aiEngineBusy = true;
    aiEngineError = "";
    aiEngineNotice = "Menyiapkan AI Voice Runtime...";
    let unlisten: (() => void) | null = null;
    try {
      unlisten = await listen<string>("ai-voice-setup-progress", (ev) => {
        if (ev.payload) aiEngineNotice = ev.payload;
      });
      aiEngineNotice = await invoke<string>("ai_voice_setup_runtime");
      await refreshAiVoiceStatus();
    } catch (e: any) {
      aiEngineError = String(e);
      aiEngineNotice = "";
    } finally {
      if (unlisten) unlisten();
      aiEngineBusy = false;
    }
  }

  async function handleImportAiModel() {
    aiEngineError = "";
    aiEngineNotice = "";
    try {
      const picked = await open({
        directory: false,
        multiple: false,
        filters: [{ name: "AI Voice Model", extensions: ["onnx", "pth"] }],
        title: "Pilih File Model AI Voice (.onnx atau .pth)",
      });
      if (typeof picked !== "string" || !picked) return;
      const baseName = picked.split(/[/\\]/).pop()?.replace(/\.(onnx|pth)$/i, "") || "Custom AI Voice";
      aiEngineBusy = true;
      const added = await invoke<AiVoiceModelEntry>("ai_voice_import_model", {
        modelPath: picked,
        indexPath: null,
        name: baseName,
        category: "female",
        recommendedPitch: 12,
      });
      aiEngineNotice = `Model '${added.name}' berhasil di-import.`;
      await refreshAiVoiceStatus();
    } catch (e: any) {
      aiEngineError = String(e);
    } finally {
      aiEngineBusy = false;
    }
  }

  async function toggleDspVoiceChanger() {
    const next = !get(voiceChangerEnabled);
    if (next && aiEngineStatus?.sidecar_running) {
      try {
        await invoke("ai_voice_stop_sidecar");
        await refreshAiVoiceStatus();
      } catch {}
    }
    voiceChangerEnabled.set(next);
  }

  async function handleUnifiedVoiceToggle() {
    if (aiEngineBusy || startingModelId !== null) return;
    if (aiEngineStatus?.sidecar_running) {
      aiEngineBusy = true;
      try {
        await invoke("ai_voice_stop_sidecar");
        aiEngineNotice = "AI Voice Engine dihentikan.";
        await refreshAiVoiceStatus();
        if (get(soundMicPassthrough) && !get(voiceChangerEnabled)) {
          void restartMicPassthrough();
        }
      } catch (e: any) {
        aiEngineError = String(e);
      } finally {
        aiEngineBusy = false;
      }
      return;
    }
    if (get(voiceChangerEnabled)) {
      voiceChangerEnabled.set(false);
      await stopVoiceChangerPipeline(false);
      if (vcEngineTab !== "ai") {
        return;
      }
    }
    if (vcEngineTab === "ai") {
      const target =
        aiEngineStatus?.models.find((m) => m.id === lastAiModelId && m.installed) ||
        aiEngineStatus?.models.find((m) => m.installed);
      if (target) {
        await handleToggleAiModel(target);
      } else {
        aiEngineError = "Download atau import model AI (.pth / .onnx) terlebih dahulu.";
      }
      return;
    }
    await toggleDspVoiceChanger();
  }

  async function handleToggleAiModel(model: AiVoiceModelEntry) {
    aiEngineBusy = true;
    aiEngineError = "";
    aiEngineNotice = "";
    let unlisten: (() => void) | null = null;
    try {
      if (aiEngineStatus?.sidecar_running && aiEngineStatus?.active_model_id === model.id) {
        await invoke("ai_voice_stop_sidecar");
        aiEngineNotice = "AI Voice Engine dihentikan.";
        if (get(soundMicPassthrough) && !get(voiceChangerEnabled)) {
          void restartMicPassthrough();
        }
      } else {
        lastAiModelId = model.id;
        startingModelId = model.id;
        aiEngineNotice = `Memuat model ${model.name} ke GPU (~10 detik)...`;
        if (get(voiceChangerEnabled)) {
          voiceChangerEnabled.set(false);
        }
        // Await full DSP pipeline teardown with restoreRawPassthrough=false so mic isn't re-opened
        await stopVoiceChangerPipeline(false);
        stopMicPassthrough();
        unlisten = await listen<string>("ai-voice-setup-progress", (ev) => {
          if (ev.payload) aiEngineNotice = ev.payload;
        });
        aiEngineNotice = await invoke<string>("ai_voice_start_sidecar", {
          modelId: model.id,
          pitchShift: model.recommended_pitch + aiPitchOffset,
          filterRadius: aiFilterRadius,
          protect: aiProtect,
          rmsMix: aiRmsMix,
          noiseGate: Math.pow(10, aiNoiseGateDb / 20),
          monitor: get(voiceChangerMonitor),
        });
      }
      await refreshAiVoiceStatus();
    } catch (e: any) {
      aiEngineError = String(e);
      aiEngineNotice = "";
    } finally {
      if (unlisten) unlisten();
      startingModelId = null;
      aiEngineBusy = false;
    }
  }

  async function applyVoiceProfileToAiVc(prof: VoiceProfileConfig, autoStart = false) {
    activeVoiceProfileId.set(prof.id);
    lastAiModelId = prof.model_id;
    aiPitchOffset = Math.max(-6, Math.min(6, Math.round(prof.pitch_shift || 0)));
    aiFilterRadius = Math.max(1, Math.min(7, Math.round(prof.stability || 5)));
    aiProtect = Math.max(0.1, Math.min(0.5, Number(prof.protect ?? 0.45)));
    aiRmsMix = Math.max(0.05, Math.min(1, Number(prof.rms_mix ?? 0.15)));
    aiNoiseGateDb = Math.max(-46, Math.min(-20, Math.round(prof.noise_gate_db ?? -33)));
    aiEngineError = "";
    const targetModel = aiEngineStatus?.models.find((m) => m.id === prof.model_id);
    if (!targetModel) return;
    if (!targetModel.installed) {
      aiEngineNotice = `Profile "${prof.name}" dipilih — silakan download model '${targetModel.name}' di bawah.`;
      return;
    }
    if (autoStart) {
      if (aiEngineStatus?.sidecar_running && aiEngineStatus?.active_model_id === targetModel.id) {
        await invoke("ai_voice_stop_sidecar").catch(() => {});
        await refreshAiVoiceStatus();
      }
      await handleToggleAiModel(targetModel);
    } else {
      aiEngineNotice = `Profile "${prof.name}" diterapkan (${targetModel.name}). Klik Pakai untuk mengaktifkan.`;
    }
  }

  async function handleDeleteAiModel(modelId: string) {
    aiEngineBusy = true;
    aiEngineError = "";
    try {
      await invoke("ai_voice_delete_model", { modelId });
      await refreshAiVoiceStatus();
    } catch (e: any) {
      aiEngineError = String(e);
    } finally {
      aiEngineBusy = false;
    }
  }

  async function readFetchError(res: Response): Promise<string> {
    try {
      const data = await res.json();
      if (data?.error) return String(data.error);
    } catch {}
    if (res.status === 413) return "Ukuran pack terlalu besar (maks 24 MB).";
    return `HTTP ${res.status}`;
  }

  function getLibraryBaseUrl(): string {
    const sig = ($appSettings.signaling_url || "wss://stun.raydrop.web.id/ws").trim();
    try {
      const u = new URL(sig.replace(/^wss:/i, "https:").replace(/^ws:/i, "http:"));
      return `${u.protocol}//${u.host}`;
    } catch {
      return "https://stun.raydrop.web.id";
    }
  }

  async function fetchPublicLibrary() {
    publicLibLoading = true;
    publicLibError = "";
    try {
      const base = getLibraryBaseUrl();
      const params = new URLSearchParams();
      if (publicLibFilter !== "all") params.set("kind", publicLibFilter);
      if (publicLibSearch.trim()) params.set("q", publicLibSearch.trim());
      const res = await fetch(`${base}/api/audio-library?${params.toString()}`);
      if (!res.ok) throw new Error(await readFetchError(res));
      const data = await res.json();
      publicPacks = Array.isArray(data?.items) ? data.items : [];
    } catch (e: any) {
      publicLibError = e?.message || "Gagal memuat Public Library (pastikan server online).";
    } finally {
      publicLibLoading = false;
    }
  }

  async function handleInstallPublicPack(pack: PublicAudioPackMeta) {
    installingPackId = pack.id;
    publicLibError = "";
    publicLibNotice = "";
    try {
      const base = getLibraryBaseUrl();
      const res = await fetch(`${base}/api/audio-library/${encodeURIComponent(pack.id)}`);
      if (!res.ok) throw new Error(await readFetchError(res));
      const data = await res.json();
      const parsed = JSON.parse(data.payload_json);
      if (pack.kind === "soundboard") {
        const imp = await importSoundBoardBundle(parsed);
        publicPacks = publicPacks.map((p) =>
          p.id === pack.id ? { ...p, downloads: (p.downloads || 0) + 1 } : p,
        );
        publicLibNotice = `Soundboard "${pack.title}" (${imp.count} suara) berhasil diinstall!`;
        activeViewMode = "soundboard";
      } else {
        const imp = importVoicePresetBundle(parsed);
        publicPacks = publicPacks.map((p) =>
          p.id === pack.id ? { ...p, downloads: (p.downloads || 0) + 1 } : p,
        );
        publicLibNotice = `Voice Changer "${imp.name}" berhasil diinstall!`;
        activeViewMode = "voicechanger";
      }
    } catch (e: any) {
      publicLibError = e?.message || "Gagal menginstall pack dari Public Library.";
    } finally {
      installingPackId = "";
    }
  }

  async function handleDeletePublicPack(packId: string) {
    if (deletingPackId === packId) return;
    deletingPackId = packId;
    publicLibError = "";
    try {
      const base = getLibraryBaseUrl();
      const res = await fetch(
        `${base}/api/audio-library/${encodeURIComponent(packId)}?device_id=${encodeURIComponent($appSettings.device_id)}`,
        { method: "DELETE" },
      );
      if (!res.ok) throw new Error(await readFetchError(res));
      publicPacks = publicPacks.filter((p) => p.id !== packId);
    } catch (e: any) {
      publicLibError = e?.message || "Gagal menghapus pack.";
    } finally {
      deletingPackId = "";
    }
  }

  async function handlePublishSoundboardPublic() {
    shareErrorMsg = "";
    shareStatusMsg = "";
    shareBusy = true;
    try {
      const board = $soundBoards.find((b) => b.id === $activeSoundBoardId);
      const boardName = board?.name || "Soundboard";
      const isSingle = publishBoardScope === "single";
      const singlePad = isSingle
        ? boardPads.find((p) => p.id === publishSinglePadId) || boardPads[0]
        : null;
      if (isSingle && !singlePad) {
        throw new Error("Pilih 1 suara yang ingin dipublish.");
      }
      const targetPads = isSingle && singlePad ? [singlePad] : boardPads;
      const packTitle = isSingle && singlePad ? singlePad.name : boardName;
      const payload = targetPads.map((p) => ({
        name: p.name,
        color: p.color,
        shortcut: p.shortcut,
        volume: p.volume,
        durationSec: p.durationSec,
        src: p.src,
        localPath: p.localPath || null,
      }));
      let bundleJson = await invoke<string>("soundboard_build_share_bundle_json", {
        boardName: packTitle,
        padsJson: JSON.stringify(payload),
      });
      if (isSingle) {
        const parsedBundle = JSON.parse(bundleJson);
        parsedBundle.isSinglePad = true;
        bundleJson = JSON.stringify(parsedBundle);
      }
      if (bundleJson.length > 22 * 1024 * 1024) {
        throw new Error("Total ukuran audio board melebihi batas 22 MB untuk Public Library.");
      }
      const base = getLibraryBaseUrl();
      const res = await fetch(`${base}/api/audio-library`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: "soundboard",
          title: packTitle,
          description:
            publishBoardDesc.trim() ||
            (isSingle ? "1 sound effect (satuan)" : `${targetPads.length} sound effects`),
          author_name: $appSettings.alias_name || $appSettings.user_name || "Raydrop User",
          author_device_id: $appSettings.device_id,
          item_count: targetPads.length,
          payload_json: bundleJson,
        }),
      });
      if (!res.ok) throw new Error(await readFetchError(res));
      publishBoardDesc = "";
      shareStatusMsg = isSingle
        ? `Suara "${packTitle}" berhasil dipublish ke Public Library!`
        : `Soundboard "${packTitle}" berhasil dipublish ke Public Library!`;
    } catch (e: any) {
      shareErrorMsg = e?.message || e?.toString() || "Gagal publish Soundboard ke Public Library.";
    } finally {
      shareBusy = false;
    }
  }

  async function handlePublishVoicePublic() {
    voiceShareErrorMsg = "";
    voiceShareStatusMsg = "";
    voiceShareBusy = true;
    try {
      const bundle = buildVoicePresetSharePayload(voiceShareTargetId);
      const base = getLibraryBaseUrl();
      const res = await fetch(`${base}/api/audio-library`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: "voicechanger",
          title: bundle.preset.name,
          description: publishVoiceDesc.trim() || bundle.preset.subtitle,
          author_name: $appSettings.alias_name || $appSettings.user_name || "Raydrop User",
          author_device_id: $appSettings.device_id,
          item_count: 1,
          payload_json: JSON.stringify(bundle),
        }),
      });
      if (!res.ok) throw new Error(await readFetchError(res));
      publishVoiceDesc = "";
      voiceShareStatusMsg = `Racikan "${bundle.preset.name}" berhasil dipublish ke Public Library!`;
    } catch (e: any) {
      voiceShareErrorMsg = e?.message || e?.toString() || "Gagal publish racikan ke Public Library.";
    } finally {
      voiceShareBusy = false;
    }
  }

  async function handleExportVoicePresetFile() {
    voiceShareErrorMsg = "";
    voiceShareStatusMsg = "";
    try {
      const bundle = buildVoicePresetSharePayload(voiceShareTargetId);
      const slug = bundle.preset.name.replace(/[^a-zA-Z0-9_-]+/g, "_") || "voice_preset";
      const target = await save({
        title: "Export Racikan Voice Changer",
        defaultPath: `${slug}.rayvoice.json`,
        filters: [{ name: "Raydrop Voice Preset", extensions: ["rayvoice.json", "json"] }],
      });
      if (!target) return;
      voiceShareBusy = true;
      const saved = await invoke<string>("soundboard_write_text_file", {
        filePath: target,
        defaultFilename: `${slug}.rayvoice.json`,
        content: JSON.stringify(bundle, null, 2),
      });
      voiceShareStatusMsg = `Racikan disimpan ke ${saved}`;
    } catch (e: any) {
      voiceShareErrorMsg = e?.toString() || "Gagal export racikan.";
    } finally {
      voiceShareBusy = false;
    }
  }

  async function handleImportVoicePresetFile() {
    voiceShareErrorMsg = "";
    voiceShareStatusMsg = "";
    try {
      const picked = await open({
        multiple: false,
        title: "Import Racikan Voice Changer (.rayvoice.json)",
        filters: [{ name: "Raydrop Voice Preset", extensions: ["json", "rayvoice.json"] }],
      });
      if (!picked || Array.isArray(picked)) return;
      voiceShareBusy = true;
      const raw = await invoke<string>("soundboard_read_share_bundle", { filePath: picked });
      const parsed = JSON.parse(raw);
      const imported = importVoicePresetBundle(parsed);
      voiceShareStatusMsg = `Racikan "${imported.name}" berhasil diimport & dipilih!`;
    } catch (e: any) {
      voiceShareErrorMsg = e?.toString() || "File racikan tidak valid.";
    } finally {
      voiceShareBusy = false;
    }
  }

  function startVcVisualizerLoop() {
    if (vcWaveRaf !== null) return;
    const render = () => {
      if (activeViewMode !== "voicechanger" || !$voiceChangerEnabled) {
        vcWaveRaf = null;
        return;
      }
      const canvas = vcWaveCanvas;
      const analyser = getVoiceAnalyser();
      if (canvas && analyser) {
        const ctx = canvas.getContext("2d");
        if (ctx) {
          const w = canvas.width;
          const h = canvas.height;
          ctx.clearRect(0, 0, w, h);
          if (waveData.length !== analyser.frequencyBinCount) {
            waveData = new Uint8Array(analyser.frequencyBinCount);
          }
          const data = waveData;
          analyser.getByteFrequencyData(data);
          const bars = 32;
          const step = Math.max(1, Math.floor(data.length / bars));
          const barW = Math.max(2, (w - (bars - 1) * 3) / bars);
          for (let i = 0; i < bars; i++) {
            const val = data[i * step] / 255;
            const barH = Math.max(3, val * (h - 4));
            const x = i * (barW + 3);
            const y = h - barH;
            ctx.fillStyle = val > 0.65 ? "#f472b6" : val > 0.3 ? "#38bdf8" : "#34d399";
            ctx.fillRect(x, y, barW, barH);
          }
        }
      }
      vcWaveRaf = requestAnimationFrame(render);
    };
    vcWaveRaf = requestAnimationFrame(render);
  }

  $: if (active && pageVisible && activeViewMode === "voicechanger" && $voiceChangerEnabled) {
    startVcVisualizerLoop();
  } else if (vcWaveRaf !== null) {
    cancelAnimationFrame(vcWaveRaf);
    vcWaveRaf = null;
  }

  async function handleSaveRecordingToSoundboard() {
    const dataUrl = $recordedVoiceDataUrl;
    if (!dataUrl) return;
    const preset = ANIME_VOICE_PRESETS.find((p) => p.id === $voiceChangerPresetId);
    const label = `${preset?.name || "Anime Voice"} Clip`;
    addCustomSoundPad(label, dataUrl, $activeSoundBoardId, "pink");
    voiceNoteStatusMsg = `Clip "${label}" ditambahkan ke Soundboard!`;
  }

  async function handleSendVoiceNoteViaRaydrop() {
    const dataUrl = $recordedVoiceDataUrl;
    if (!dataUrl) return;
    try {
      const preset = ANIME_VOICE_PRESETS.find((p) => p.id === $voiceChangerPresetId);
      const slug = (preset?.id || "anime_voice").replace(/[^a-z0-9_]/gi, "_");
      const filename = `${slug}_${Date.now()}.webm`;
      const path = await invoke<string>("soundboard_save_temp_audio", {
        filename,
        audioBase64: dataUrl,
      });
      cliQueuedFiles.update((prev) => [...prev, path]);
      activeMainTab.set("transfers");
    } catch (e: any) {
      voiceNoteStatusMsg = e?.toString() || "Gagal menyiapkan Voice Note.";
    }
  }
  let audioOutputs: MediaDeviceInfo[] = [];
  let audioInputs: MediaDeviceInfo[] = [];
  let installingCable = false;
  let cableStatusMsg = "";
  let cableErrorMsg = "";

  const PAD_COLORS: Record<PadColor, string> = {
    blue: "bg-[#3b82f6] hover:bg-[#4f90ff] border-[#60a5fa]/50 shadow-blue-900/40",
    pink: "bg-[#ec4899] hover:bg-[#f45ca8] border-[#f472b6]/50 shadow-pink-900/40",
    emerald: "bg-[#10b981] hover:bg-[#19c98f] border-[#34d399]/50 shadow-emerald-900/40",
    amber: "bg-[#f59e0b] hover:bg-[#ffaa1d] border-[#fbbf24]/50 shadow-amber-900/40",
    teal: "bg-[#14b8a6] hover:bg-[#1ecbb8] border-[#2dd4bf]/50 shadow-teal-900/40",
    purple: "bg-[#8b5cf6] hover:bg-[#9b70ff] border-[#a78bfa]/50 shadow-purple-900/40",
    cyan: "bg-[#06b6d4] hover:bg-[#14c8e8] border-[#22d3ee]/50 shadow-cyan-900/40",
  };
  const COLOR_KEYS: PadColor[] = ["blue", "pink", "emerald", "amber", "teal", "purple", "cyan"];

  $: boardPads = $soundPads.filter((p) => p.boardId === $activeSoundBoardId);
  $: hasVirtualCable = audioOutputs.some((d) => {
    const l = (d.label || "").toLowerCase();
    return l.includes("cable input") || l.includes("vb-audio") || l.includes("blackhole") || l.includes("voicemeeter") || l.includes("raydropmic");
  });

  const durationProbes = new Map<string, string>();
  let durationProbeAbort: AbortController | null = null;

  function probeDurations(pads: SoundPad[]) {
    if (typeof Audio === "undefined" || !durationProbeAbort) return;
    const signal = durationProbeAbort.signal;
    for (const pad of pads) {
      if (pad.durationSec && pad.durationSec > 0 && Number.isFinite(pad.durationSec)) continue;
      if (durationProbes.get(pad.id) === pad.src) continue;
      durationProbes.set(pad.id, pad.src);
      void measureSoundDuration(pad.src, signal).then(duration => {
        if (signal.aborted || duration === undefined) return;
        if (get(soundPads).some(p => p.id === pad.id && p.src === pad.src)) {
          updateSoundPadMeta(pad.id, { durationSec: duration });
        }
      });
    }
  }

  async function refreshAudioDevices() {
    if (typeof navigator === "undefined" || !navigator.mediaDevices) return;
    try {
      const { outputs, inputs } = await autoSelectDefaultAudioDevices();
      audioOutputs = outputs;
      audioInputs = inputs;
    } catch {}
  }

  async function handleInstallVbCable() {
    cableErrorMsg = "";
    cableStatusMsg = "";
    installingCable = true;
    try {
      cableStatusMsg = await invoke<string>("soundboard_install_vbcable");
      await refreshAudioDevices();
    } catch (e: any) {
      cableErrorMsg = e?.toString() || "Failed to install VB-Cable";
    } finally {
      installingCable = false;
    }
  }

  async function handleAddCustomSound() {
    try {
      const picked = await open({
        multiple: true,
        title: "Add Sounds or Music (.mp3, .wav, .ogg, .m4a)",
        filters: [{ name: "Audio", extensions: ["mp3", "wav", "ogg", "m4a", "webm", "flac"] }],
      });
      if (!picked) return;
      const list = Array.isArray(picked) ? picked : [picked];
      for (let i = 0; i < list.length; i++) {
        const filePath = list[i];
        const base = filePath.split(/[\\/]/).pop() || "Sound";
        const cleanName = base.replace(/\.[^.]+$/, "");
        const color = COLOR_KEYS[($soundPads.length + i) % COLOR_KEYS.length];
        addCustomSoundPad(cleanName, convertFileSrc(filePath), $activeSoundBoardId, color, filePath);
      }
    } catch (e) {
      console.warn("Add custom sound cancelled/failed:", e);
    }
  }

  async function buildShareBundleFile(targetPath?: string): Promise<string> {
    const board = $soundBoards.find((b) => b.id === $activeSoundBoardId);
    const boardName = board?.name || "Soundboard";
    const payload = boardPads.map((p) => ({
      name: p.name,
      color: p.color,
      shortcut: p.shortcut,
      volume: p.volume,
      durationSec: p.durationSec,
      src: p.src,
      localPath: p.localPath || null,
    }));
    return invoke<string>("soundboard_save_share_bundle", {
      boardName,
      padsJson: JSON.stringify(payload),
      targetPath: targetPath || null,
    });
  }

  async function handleShareViaRaydrop() {
    shareErrorMsg = "";
    shareStatusMsg = "";
    shareBusy = true;
    try {
      const bundlePath = await buildShareBundleFile();
      cliQueuedFiles.update((prev) => [...prev, bundlePath]);
      isShareOpen = false;
      activeMainTab.set("transfers");
    } catch (e: any) {
      shareErrorMsg = e?.toString() || "Gagal membuat paket soundboard.";
    } finally {
      shareBusy = false;
    }
  }

  async function handleExportBundleFile() {
    shareErrorMsg = "";
    shareStatusMsg = "";
    const board = $soundBoards.find((b) => b.id === $activeSoundBoardId);
    const defaultFile = `${(board?.name || "soundboard").replace(/[^a-zA-Z0-9_-]+/g, "_")}.rayboard.json`;
    try {
      const target = await save({
        title: "Export Soundboard Bundle",
        defaultPath: defaultFile,
        filters: [{ name: "Raydrop Soundboard", extensions: ["rayboard.json", "json"] }],
      });
      if (!target) return;
      shareBusy = true;
      const saved = await buildShareBundleFile(target);
      shareStatusMsg = `Berhasil disimpan ke ${saved}`;
    } catch (e: any) {
      shareErrorMsg = e?.toString() || "Gagal export soundboard.";
    } finally {
      shareBusy = false;
    }
  }

  async function handleImportBundleFile() {
    shareErrorMsg = "";
    shareStatusMsg = "";
    try {
      const picked = await open({
        multiple: false,
        title: "Import Soundboard (.rayboard.json)",
        filters: [{ name: "Raydrop Soundboard", extensions: ["json", "rayboard.json"] }],
      });
      if (!picked || Array.isArray(picked)) return;
      shareBusy = true;
      const raw = await invoke<string>("soundboard_read_share_bundle", { filePath: picked });
      const parsed = JSON.parse(raw);
      const res = await importSoundBoardBundle(parsed);
      shareStatusMsg = `Board diimport (${res.count} suara)!`;
    } catch (e: any) {
      shareErrorMsg = e?.toString() || "File soundboard tidak valid.";
    } finally {
      shareBusy = false;
    }
  }

  function startShortcutRecord(padId: string) {
    recordingVcShortcutKey.set(null);
    recordingShortcutPadId.set(padId);
  }

  function startVcShortcutRecord(key: string) {
    recordingShortcutPadId.set(null);
    recordingVcShortcutKey.set(key);
  }

  function handleShortcutRecordKeydown(e: KeyboardEvent) {
    const vcKey = $recordingVcShortcutKey;
    if (vcKey) {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        recordingVcShortcutKey.set(null);
        return;
      }
      if (e.key === "Backspace" || e.key === "Delete") {
        updateVoiceChangerShortcut(vcKey, "");
        recordingVcShortcutKey.set(null);
        return;
      }
      const combo = formatShortcutFromEvent(e);
      if (!combo) return;
      updateVoiceChangerShortcut(vcKey, combo);
      recordingVcShortcutKey.set(null);
      return;
    }

    const padId = $recordingShortcutPadId;
    if (!padId) return;
    e.preventDefault();
    e.stopPropagation();

    if (e.key === "Escape") {
      recordingShortcutPadId.set(null);
      return;
    }
    if (e.key === "Backspace" || e.key === "Delete") {
      updateSoundPadShortcut(padId, "");
      recordingShortcutPadId.set(null);
      return;
    }

    const combo = formatShortcutFromEvent(e);
    if (!combo) return;
    updateSoundPadShortcut(padId, combo);
    recordingShortcutPadId.set(null);
  }

  function cyclePadColor(pad: SoundPad) {
    const idx = COLOR_KEYS.indexOf(pad.color);
    const next = COLOR_KEYS[(idx + 1) % COLOR_KEYS.length];
    updateSoundPadMeta(pad.id, { color: next });
  }

  onMount(() => {
    durationProbeAbort = new AbortController();
    const unsubscribeDurations = soundPads.subscribe(probeDurations);
    refreshAudioDevices();
    window.addEventListener("keydown", handleShortcutRecordKeydown, true);
    try {
      const rawProf = localStorage.getItem("raydrop_vc_ai_profile_v1");
      if (rawProf) {
        const prof = JSON.parse(rawProf);
        if (prof?.model_id) {
          lastAiModelId = prof.model_id;
          if (Number.isFinite(Number(prof.stability))) aiFilterRadius = Number(prof.stability);
          if (Number.isFinite(Number(prof.protect))) aiProtect = Number(prof.protect);
          if (Number.isFinite(Number(prof.rms_mix))) aiRmsMix = Number(prof.rms_mix);
          if (Number.isFinite(Number(prof.noise_gate_db))) aiNoiseGateDb = Number(prof.noise_gate_db);
          activeViewMode = "voicechanger";
          vcEngineTab = "ai";
          aiEngineNotice = `Profile "${prof.name}" dimuat dari Voice Studio. Klik Pakai untuk mengaktifkan.`;
          localStorage.removeItem("raydrop_vc_ai_profile_v1");
        }
      }
    } catch {}
    return () => {
      unsubscribeDurations();
      durationProbeAbort?.abort();
    };
  });

  onDestroy(() => {
    recordingShortcutPadId.set(null);
    recordingVcShortcutKey.set(null);
    if (vcWaveRaf !== null) {
      cancelAnimationFrame(vcWaveRaf);
      vcWaveRaf = null;
    }
    if (typeof window !== "undefined") {
      window.removeEventListener("keydown", handleShortcutRecordKeydown, true);
    }
  });
</script>

<svelte:document on:visibilitychange={() => (pageVisible = !document.hidden)} />

<div class="h-full w-full flex flex-col bg-[#0b1120] rounded-[22px] border border-white/[0.1] overflow-hidden relative select-none">
  <!-- Top Bar (matching reference design) -->
  <div class="px-4 sm:px-6 pt-4 pb-3 flex items-center justify-between gap-3 border-b border-white/[0.07]">
    <button
      type="button"
      on:click={() => {
        isSettingsOpen = true;
        refreshAudioDevices();
      }}
      class="w-9 h-9 rounded-full bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] flex items-center justify-center text-slate-300 hover:text-white transition cursor-pointer"
      title="Discord / Mic Routing & Audio Settings"
    >
      <Settings class="w-4 h-4" />
    </button>

    <div class="flex items-center gap-2">
      <div class="p-1 rounded-full bg-white/[0.06] border border-white/[0.1] flex items-center gap-1 shadow-inner">
        <button
          type="button"
          on:click={() => {
            recordingShortcutPadId.set(null);
            recordingVcShortcutKey.set(null);
            activeViewMode = "soundboard";
          }}
          class="px-3.5 py-1 rounded-full text-xs font-bold flex items-center gap-1.5 transition cursor-pointer {activeViewMode === 'soundboard'
            ? 'bg-blue-500 text-white shadow'
            : 'text-slate-300 hover:text-white'}"
        >
          <LayoutGrid class="w-3.5 h-3.5" />
          <span>Soundboard</span>
        </button>
        <button
          type="button"
          on:click={() => {
            recordingShortcutPadId.set(null);
            recordingVcShortcutKey.set(null);
            activeViewMode = "voicechanger";
          }}
          class="px-3.5 py-1 rounded-full text-xs font-bold flex items-center gap-1.5 transition cursor-pointer {activeViewMode === 'voicechanger'
            ? 'bg-pink-500 text-white shadow'
            : 'text-slate-300 hover:text-white'}"
        >
          <Sparkles class="w-3.5 h-3.5" />
          <span>Voice Changer</span>
          {#if $voiceChangerEnabled}
            <span class="w-1.5 h-1.5 rounded-full bg-emerald-300 animate-pulse"></span>
          {/if}
        </button>
        <button
          type="button"
          on:click={() => {
            recordingShortcutPadId.set(null);
            recordingVcShortcutKey.set(null);
            activeViewMode = "library";
            fetchPublicLibrary();
          }}
          class="px-3.5 py-1 rounded-full text-xs font-bold flex items-center gap-1.5 transition cursor-pointer {activeViewMode === 'library'
            ? 'bg-emerald-500 text-slate-950 shadow'
            : 'text-slate-300 hover:text-white'}"
        >
          <Globe class="w-3.5 h-3.5" />
          <span>Public Library</span>
        </button>
      </div>
      {#if $soundMicOutputDeviceId}
        <span
          class="hidden sm:inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-[11px] font-semibold text-emerald-300"
          title="Audio routed to Virtual Mic for Discord / Gaming"
        >
          <Mic class="w-3 h-3" />
          Discord Mic Ready
          {#if $micPassthroughStatus === "active" || $voiceChangerStatus === "active"}
            <span class="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-pulse"></span>
          {/if}
        </span>
      {/if}
    </div>

    <div class="flex items-center gap-2">
      {#if activeViewMode === "soundboard"}
        {#if $playingPadIds.size > 0}
          <button
            type="button"
            on:click={stopAllSounds}
            class="px-3 py-1.5 rounded-full bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/40 text-rose-300 text-xs font-bold flex items-center gap-1.5 cursor-pointer"
          >
            <Square class="w-3 h-3 fill-current" /> Stop
          </button>
        {/if}
        <button
          type="button"
          on:click={() => {
            shareErrorMsg = "";
            shareStatusMsg = "";
            isShareOpen = true;
          }}
          class="px-3 py-1.5 rounded-full bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.12] text-slate-200 text-xs font-bold flex items-center gap-1.5 cursor-pointer transition"
          title="Share / Export / Import Soundboard"
        >
          <Share2 class="w-3.5 h-3.5 text-cyan-400" />
          <span class="hidden sm:inline">Share</span>
        </button>
        <button
          type="button"
          on:click={() => (isEditMode = !isEditMode)}
          class="px-4 py-1.5 rounded-full text-xs font-bold transition cursor-pointer border {isEditMode
            ? 'bg-blue-500 text-white border-blue-400 shadow-lg shadow-blue-500/30'
            : 'bg-white/[0.06] hover:bg-white/[0.12] text-slate-200 border-white/[0.12]'}"
        >
          {isEditMode ? "Done" : "Edit"}
        </button>
      {:else if activeViewMode === "voicechanger"}
        <button
          type="button"
          disabled={aiEngineBusy || startingModelId !== null}
          on:click={handleUnifiedVoiceToggle}
          class="px-4 py-1.5 rounded-full text-xs font-bold transition cursor-pointer border flex items-center gap-1.5 disabled:opacity-60 {aiEngineStatus?.sidecar_running
            ? 'bg-indigo-500 text-white border-indigo-400 shadow-lg shadow-indigo-500/30'
            : $voiceChangerEnabled
              ? 'bg-emerald-500 text-slate-950 border-emerald-400 shadow-lg shadow-emerald-500/30'
              : 'bg-white/[0.06] hover:bg-white/[0.12] text-slate-200 border-white/[0.12]'}"
        >
          <Power class="w-3.5 h-3.5" />
          <span>{startingModelId !== null ? "Loading AI..." : aiEngineStatus?.sidecar_running ? "AI Voice ON" : $voiceChangerEnabled ? "Voice ON" : "Voice OFF"}</span>
        </button>
      {/if}
    </div>
  </div>

  {#if publicLibNotice}
    <div class="mx-4 sm:mx-6 mt-3 p-3 rounded-xl bg-emerald-500/15 border border-emerald-500/40 text-xs text-emerald-300 flex items-center justify-between gap-2">
      <span>{publicLibNotice}</span>
      <button
        type="button"
        on:click={() => (publicLibNotice = "")}
        class="p-1 rounded-lg hover:bg-emerald-500/20 text-emerald-200 cursor-pointer shrink-0"
      >
        <X class="w-3.5 h-3.5" />
      </button>
    </div>
  {/if}

  {#if activeViewMode === "soundboard"}
  <!-- Board Tabs Row -->
  <div class="px-4 sm:px-6 py-3 flex items-center gap-2 overflow-x-auto">
    <button
      type="button"
      on:click={() => addSoundBoardTab()}
      class="w-8 h-8 rounded-full bg-white/[0.07] hover:bg-white/[0.14] border border-white/[0.1] flex items-center justify-center text-slate-200 shrink-0 cursor-pointer transition"
      title="Add new board"
    >
      <Plus class="w-4 h-4" />
    </button>

    {#each $soundBoards as board (board.id)}
      {#if isEditMode}
        <div
          class="flex items-center gap-1 pl-3 pr-1.5 py-1 rounded-full text-xs font-bold shrink-0 border {$activeSoundBoardId === board.id
            ? 'bg-[#3b82f6]/25 text-white border-blue-400'
            : 'bg-white/[0.06] text-slate-200 border-white/[0.12]'}"
        >
          <input
            type="text"
            value={board.name}
            on:click={() => activeSoundBoardId.set(board.id)}
            on:input={(e) => renameSoundBoardTab(board.id, e.currentTarget.value)}
            class="bg-transparent text-xs font-bold text-white w-20 focus:outline-none"
          />
          {#if $soundBoards.length > 1}
            <button
              type="button"
              on:click={() => removeSoundBoardTab(board.id)}
              class="w-5 h-5 rounded-full bg-rose-500/20 hover:bg-rose-500/40 text-rose-300 flex items-center justify-center cursor-pointer"
              title="Hapus board"
            >
              <X class="w-3 h-3" />
            </button>
          {/if}
        </div>
      {:else}
        <button
          type="button"
          on:click={() => activeSoundBoardId.set(board.id)}
          class="px-4 py-1.5 rounded-full text-xs font-bold transition shrink-0 cursor-pointer {$activeSoundBoardId === board.id
            ? 'bg-[#3b82f6] text-white shadow-md shadow-blue-500/30'
            : 'bg-white/[0.06] hover:bg-white/[0.1] text-slate-300 border border-white/[0.08]'}"
        >
          {board.name}
        </button>
      {/if}
    {/each}
  </div>

  <!-- Sound Pads Grid -->
  <div class="flex-1 overflow-y-auto px-4 sm:px-6 pb-20">
    {#if boardPads.length === 0}
      <div class="h-56 rounded-2xl border border-dashed border-slate-700/80 flex flex-col items-center justify-center text-center p-6 space-y-2">
        <p class="text-sm font-semibold text-slate-300">Board ini masih kosong</p>
        <p class="text-xs text-slate-500">Klik tombol + di pojok kanan bawah untuk menambahkan file audio (.mp3 / .wav).</p>
      </div>
    {:else}
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 gap-3 sm:gap-4">
        {#if $soundPlaybackError}
          <p role="alert" class="col-span-full rounded-xl bg-rose-950/60 border border-rose-700/50 p-3 text-sm text-rose-200">{$soundPlaybackError}</p>
        {/if}
        {#each boardPads as pad (pad.id)}
          {@const isPlaying = $playingPadIds.has(pad.id)}
          {@const isRecording = $recordingShortcutPadId === pad.id}
          <div
            role="button"
            tabindex="0"
            on:click={() => {
              if (!isEditMode && !isRecording) playSoundPad(pad);
            }}
            on:keydown={(e) => {
              if (!isEditMode && !isRecording && (e.key === "Enter" || e.key === " ")) {
                e.preventDefault();
                playSoundPad(pad);
              }
            }}
            class="group relative aspect-[1.08/1] rounded-2xl border p-3.5 flex flex-col items-center justify-center text-center shadow-lg transition-all duration-150 cursor-pointer {PAD_COLORS[pad.color]} {isPlaying
              ? 'ring-4 ring-white/80 scale-[0.97] brightness-110'
              : 'active:scale-95'}"
          >
            <!-- Top-right Shortcut / Edit pill -->
            <div class="absolute top-2.5 right-2.5 flex items-center gap-1">
              <button
                type="button"
                on:click|stopPropagation={() => startShortcutRecord(pad.id)}
                class="px-2 py-0.5 rounded-md text-[10px] font-mono font-bold transition cursor-pointer {isRecording
                  ? 'bg-white text-slate-950 animate-pulse'
                  : 'bg-black/25 hover:bg-black/45 text-white/90'}"
                title="Klik lalu tekan tombol keyboard untuk set shortcut (Esc batal, Backspace hapus)"
              >
                {#if isRecording}
                  Press key...
                {:else if pad.shortcut}
                  {pad.shortcut}
                {:else}
                  <span class="inline-flex items-center gap-1 opacity-75">
                    <Keyboard class="w-2.5 h-2.5" /> Key
                  </span>
                {/if}
              </button>

              {#if isEditMode}
                <button
                  type="button"
                  on:click|stopPropagation={() => cyclePadColor(pad)}
                  class="w-5 h-5 rounded-md bg-black/30 hover:bg-black/50 text-[10px] text-white flex items-center justify-center cursor-pointer"
                  title="Ganti warna"
                >
                  🎨
                </button>
                <button
                  type="button"
                  on:click|stopPropagation={() => removeSoundPad(pad.id)}
                  class="w-5 h-5 rounded-md bg-black/35 hover:bg-rose-600 text-white flex items-center justify-center cursor-pointer"
                  title="Hapus sound"
                >
                  <Trash2 class="w-3 h-3" />
                </button>
              {/if}
            </div>

            <!-- Pad Title & Duration -->
            {#if isEditMode}
              <input
                type="text"
                value={pad.name}
                on:click|stopPropagation={() => {}}
                on:input={(e) => updateSoundPadMeta(pad.id, { name: e.currentTarget.value })}
                class="w-full px-2 py-1 rounded-lg bg-black/25 text-white font-bold text-sm text-center border border-white/25 focus:outline-none"
              />
            {:else}
              <span class="text-white font-extrabold text-sm sm:text-base leading-snug drop-shadow-sm line-clamp-2 px-1">
                {pad.name}
              </span>
            {/if}

            <span class="mt-1 text-white/80 text-xs font-medium tabular-nums">
              {isPlaying ? "Playing..." : formatSoundDuration(pad.durationSec)}
            </span>
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Floating + Button (bottom right, matching reference design) -->
  <button
    type="button"
    on:click={handleAddCustomSound}
    class="absolute bottom-5 right-5 w-12 h-12 rounded-full bg-[#3b82f6] hover:bg-[#4f90ff] text-white shadow-xl shadow-blue-500/40 flex items-center justify-center transition active:scale-95 cursor-pointer"
    title="Tambah file audio custom ke board ini"
  >
    <Plus class="w-6 h-6" />
  </button>
  {:else if activeViewMode === "voicechanger"}
  <!-- Anime Voice Changer Panel -->
  {@const femalePresets = ANIME_VOICE_PRESETS.filter((p) => p.category === "female")}
  {@const malePresets = ANIME_VOICE_PRESETS.filter((p) => p.category === "male" || p.category === "fx")}
  <div class="flex-1 overflow-y-auto px-4 sm:px-6 py-4 space-y-5">
    <!-- Status & Quick Controls -->
    <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-1">
        <div class="flex items-center gap-2">
          <Sparkles class="w-4 h-4 text-pink-400" />
          <h2 class="text-sm font-bold text-white">Anime Voice Changer (Real-Time ke VB-Cable Discord)</h2>
        </div>
        <p class="text-[11px] text-slate-400">
          Otomatis menggantikan raw mic passthrough saat aktif, lalu masuk ke <span class="text-emerald-300 font-mono">CABLE Input</span> bersama Soundboard.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          on:click={() => startVcShortcutRecord("vc_toggle")}
          class="px-2.5 py-2 rounded-xl text-[11px] font-mono font-bold border transition cursor-pointer {$recordingVcShortcutKey === 'vc_toggle'
            ? 'bg-white text-slate-950 border-white animate-pulse'
            : 'bg-white/[0.05] hover:bg-white/[0.1] border-white/[0.1] text-slate-300'}"
          title="Set global hotkey untuk ON/OFF Voice Changer"
        >
          {#if $recordingVcShortcutKey === "vc_toggle"}
            Press key...
          {:else if $voiceChangerShortcuts["vc_toggle"]}
            Toggle: {$voiceChangerShortcuts["vc_toggle"]}
          {:else}
            Hotkey ON/OFF
          {/if}
        </button>

        <button
          type="button"
          on:click={() => voiceChangerMonitor.update((v) => !v)}
          class="px-3 py-2 rounded-xl text-xs font-semibold flex items-center gap-1.5 border transition cursor-pointer {$voiceChangerMonitor
            ? 'bg-cyan-500/20 border-cyan-400/50 text-cyan-200'
            : 'bg-white/[0.05] border-white/[0.1] text-slate-300 hover:text-white'}"
          title="Dengarkan suara hasil voice changer di headset kamu sendiri"
        >
          <Headphones class="w-3.5 h-3.5" />
          <span>Hear Myself: {$voiceChangerMonitor ? "ON" : "OFF"}</span>
        </button>

        <button
          type="button"
          disabled={aiEngineBusy || startingModelId !== null}
          on:click={handleUnifiedVoiceToggle}
          class="px-4 py-2 rounded-xl text-xs font-bold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-60 {aiEngineStatus?.sidecar_running
            ? 'bg-indigo-500 hover:bg-indigo-400 text-white shadow-lg shadow-indigo-500/25'
            : $voiceChangerEnabled
              ? 'bg-emerald-500 hover:bg-emerald-400 text-slate-950 shadow-lg shadow-emerald-500/25'
              : 'bg-pink-600 hover:bg-pink-500 text-white shadow-lg shadow-pink-600/25'}"
        >
          <Power class="w-3.5 h-3.5" />
          <span>{startingModelId !== null ? "Memuat AI Voice..." : aiEngineStatus?.sidecar_running ? "AI Voice Aktif (Klik untuk Matikan)" : $voiceChangerEnabled ? "Aktif (Klik untuk Matikan)" : "Aktifkan Voice Changer"}</span>
        </button>
      </div>
    </div>

    <!-- Live Visualizer & 5s Record / Voice Note Test -->
    <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center gap-3 flex-1 min-w-[200px]">
          <canvas
            bind:this={vcWaveCanvas}
            width="240"
            height="36"
            class="h-9 w-48 sm:w-60 rounded-lg bg-slate-950/80 border border-white/[0.06]"
          ></canvas>
          <div class="text-[11px] text-slate-400">
            {#if aiEngineStatus?.sidecar_running}
              <span class="text-indigo-300 font-semibold">AI Voice Aktif</span> — memproses suara real-time GPU ke VB-Cable.
            {:else if $voiceChangerEnabled}
              <span class="text-emerald-400 font-semibold">Live DSP Aktif</span>
            {:else}
              <span>Aktifkan Voice Changer untuk lihat gelombang mic</span>
            {/if}
          </div>
        </div>

        <div class="flex items-center gap-2">
          {#if $isRecordingVoiceTest}
            <button
              type="button"
              on:click={stopVoiceTestRecording}
              class="px-3.5 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 text-white text-xs font-bold flex items-center gap-1.5 animate-pulse cursor-pointer"
            >
              <Square class="w-3.5 h-3.5 fill-current" /> Stop Rekam
            </button>
          {:else}
            <button
              type="button"
              on:click={() => {
                if (aiEngineStatus?.sidecar_running) {
                  aiEngineNotice = "AI Voice sedang aktif — gunakan tombol Hear Myself: ON untuk mendengar hasil AI secara langsung.";
                  return;
                }
                void startVoiceTestRecording(5000);
              }}
              class="px-3.5 py-2 rounded-xl bg-white/[0.07] hover:bg-white/[0.14] border border-white/[0.12] text-white text-xs font-bold flex items-center gap-1.5 cursor-pointer transition"
            >
              <Circle class="w-3.5 h-3.5 text-rose-400 fill-rose-400" /> Rekam Test 5s
            </button>
          {/if}
        </div>
      </div>

      {#if $recordedVoiceUrl}
        <div class="pt-2 border-t border-white/[0.06] flex flex-wrap items-center justify-between gap-2.5">
          <audio controls src={$recordedVoiceUrl} class="h-8 max-w-full sm:w-64"></audio>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              on:click={handleSaveRecordingToSoundboard}
              class="px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 text-white text-[11px] font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Plus class="w-3.5 h-3.5" /> Simpan ke Soundboard
            </button>
            <button
              type="button"
              on:click={handleSendVoiceNoteViaRaydrop}
              class="px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white text-[11px] font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Send class="w-3.5 h-3.5" /> Kirim Voice Note
            </button>
            <button
              type="button"
              on:click={clearVoiceTestRecording}
              class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer"
              title="Hapus rekaman"
            >
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      {/if}
      {#if voiceNoteStatusMsg}
        <p class="text-[11px] text-emerald-400">{voiceNoteStatusMsg}</p>
      {/if}
    </div>

    {#if $voiceChangerError}
      <div class="p-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300 flex items-center gap-2">
        <AlertTriangle class="w-4 h-4 shrink-0" />
        <span>{$voiceChangerError}</span>
      </div>
    {/if}

    <!-- Clean Voicemod-style Engine Mode Tabs -->
    <div class="flex flex-wrap items-center justify-between gap-2 p-1.5 rounded-2xl bg-slate-900/80 border border-white/[0.08]">
      <div class="flex items-center gap-1">
        <button
          type="button"
          on:click={() => (vcEngineTab = "dsp")}
          class="px-4 py-2 rounded-xl text-xs font-bold transition cursor-pointer flex items-center gap-1.5 {vcEngineTab === 'dsp'
            ? 'bg-gradient-to-r from-pink-500/25 to-purple-500/25 text-white border border-pink-400/40 shadow-sm'
            : 'text-slate-400 hover:text-white'}"
        >
          <Sliders class="w-3.5 h-3.5 text-pink-400" />
          <span>DSP Studio (Ringan &amp; Instan)</span>
        </button>
        <button
          type="button"
          on:click={() => {
            vcEngineTab = "ai";
            if (!aiEngineStatus) refreshAiVoiceStatus();
          }}
          class="px-4 py-2 rounded-xl text-xs font-bold transition cursor-pointer flex items-center gap-1.5 {vcEngineTab === 'ai'
            ? 'bg-gradient-to-r from-indigo-500/25 to-cyan-500/25 text-white border border-indigo-400/40 shadow-sm'
            : 'text-slate-400 hover:text-white'}"
        >
          <Sparkles class="w-3.5 h-3.5 text-indigo-400" />
          <span>AI Voices (Neural GPU)</span>
          {#if aiEngineStatus?.sidecar_running}
            <span class="w-2 h-2 rounded-full bg-emerald-400 animate-pulse"></span>
          {/if}
        </button>
      </div>
      {#if vcEngineTab === "ai" && aiEngineStatus}
        <span class="px-2.5 py-1 rounded-full text-[10px] font-mono font-bold bg-indigo-500/15 text-indigo-300 border border-indigo-500/30 mr-1">
          {aiEngineStatus.gpu_provider.toUpperCase()} • {aiEngineStatus.gpu_name}
        </span>
      {/if}
    </div>

    {#if vcEngineTab === "ai"}
      <!-- AI Voices Tab -->
      <div class="space-y-4">
        {#if !aiEngineStatus?.runtime_installed}
          <div class="p-3.5 rounded-2xl bg-amber-500/10 border border-amber-500/35 flex flex-wrap items-center justify-between gap-3">
            <div class="space-y-0.5">
              <div class="flex items-center gap-2">
                <span class="px-2 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/40 text-[10px] font-bold uppercase tracking-wider text-amber-300">
                  AI Runtime Belum Terinstall
                </span>
                <span class="text-xs font-semibold text-amber-100">
                  Setup AI Runtime diperlukan sebelum model AI Voice bisa dijalankan.
                </span>
              </div>
              <p class="text-[11px] text-amber-200/80">
                Klik tombol <strong>Setup AI Runtime</strong> di sebelah kanan untuk mengunduh Python 3.10 terisolasi, PyTorch, PyAV &amp; rvc-python secara otomatis.
              </p>
            </div>
            <button
              type="button"
              disabled={aiEngineBusy}
              on:click={handleSetupAiRuntime}
              class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 text-xs font-bold cursor-pointer shrink-0"
            >
              {aiEngineBusy ? "Menyiapkan Runtime..." : "Setup AI Runtime"}
            </button>
          </div>
        {/if}

        <div class="p-3.5 rounded-2xl bg-slate-900/70 border border-white/[0.08] flex flex-wrap items-center justify-between gap-2.5">
          <div class="flex items-center gap-2 flex-wrap text-[11px] text-slate-300">
            {#if aiEngineStatus?.runtime_installed}
              <span class="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[10px] font-bold text-emerald-300">
                AI Runtime Siap
              </span>
            {:else}
              <span class="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/35 text-[10px] font-bold text-amber-300">
                Belum Terinstall
              </span>
            {/if}
            <span>Menjalankan model RVC (<code class="text-indigo-300">.pth</code>) / ONNX lokal di GPU Anda.</span>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={aiEngineBusy}
              on:click={handleSetupAiRuntime}
              class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-white text-xs font-semibold cursor-pointer"
            >
              {aiEngineStatus?.runtime_installed ? "Sync Runtime" : "Setup AI Runtime"}
            </button>
            <button
              type="button"
              disabled={aiEngineBusy}
              on:click={handleImportAiModel}
              class="px-3 py-1.5 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
            >
              + Import (.onnx / .pth)
            </button>
            <button
              type="button"
              on:click={refreshAiVoiceStatus}
              class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-300 text-xs cursor-pointer"
            >
              Refresh
            </button>
          </div>
        </div>

        {#if aiEngineNotice}
          <div class="p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300 flex items-center gap-2">
            {#if aiEngineBusy || startingModelId !== null}
              <span class="w-3.5 h-3.5 border-2 border-emerald-400 border-t-transparent rounded-full animate-spin shrink-0"></span>
            {/if}
            <span>{aiEngineNotice}</span>
          </div>
        {/if}
        {#if aiEngineError}
          <div class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300">
            {aiEngineError}
          </div>
        {/if}

        <div class="p-3 rounded-2xl bg-slate-900/70 border border-indigo-500/25 flex flex-wrap items-center justify-between gap-2.5">
          <div class="flex flex-wrap items-center gap-2 flex-1 min-w-[220px]">
            <span class="text-[11px] font-bold text-indigo-300 shrink-0">Voice Profile:</span>
            <select
              value={$activeVoiceProfileId}
              on:change={(e) => {
                const prof = $voiceProfiles.find((p) => p.id === e.currentTarget.value);
                if (prof) void applyVoiceProfileToAiVc(prof, false);
              }}
              class="flex-1 min-w-[180px] max-w-xs px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white outline-none"
            >
              {#each $voiceProfiles as prof}
                <option value={prof.id}>
                  [{prof.base_gender === "male" ? "Cowok" : "Cewek"}] {prof.name}
                </option>
              {/each}
            </select>
          </div>
          <div class="flex items-center gap-2">
            <button
              type="button"
              disabled={aiEngineBusy || startingModelId !== null}
              on:click={() => {
                const prof = $voiceProfiles.find((p) => p.id === $activeVoiceProfileId) || $voiceProfiles[0];
                if (prof) void applyVoiceProfileToAiVc(prof, true);
              }}
              class="px-3 py-1.5 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold cursor-pointer"
            >
              Pakai Profile
            </button>
            <button
              type="button"
              on:click={() => activeMainTab.set("voicestudio")}
              class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-300 cursor-pointer"
            >
              Kelola di Voice Studio
            </button>
          </div>
        </div>

        <div class="p-3 rounded-2xl bg-slate-900/60 border border-white/[0.07] grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
          <div>
            <div class="flex items-center justify-between text-[11px] mb-1">
              <span class="text-slate-300 font-semibold">Fine-Tune Pitch</span>
              <span class="font-mono text-indigo-300">{aiPitchOffset >= 0 ? `+${aiPitchOffset}` : aiPitchOffset} st</span>
            </div>
            <input type="range" min="-6" max="6" step="1" bind:value={aiPitchOffset} class="w-full accent-indigo-500 cursor-pointer" />
          </div>
          <div>
            <div class="flex items-center justify-between text-[11px] mb-1">
              <span class="text-slate-300 font-semibold">Kehalusan (F0 Filter)</span>
              <span class="font-mono text-cyan-300">{aiFilterRadius}</span>
            </div>
            <input type="range" min="1" max="7" step="1" bind:value={aiFilterRadius} class="w-full accent-cyan-500 cursor-pointer" />
          </div>
          <div>
            <div class="flex items-center justify-between text-[11px] mb-1">
              <span class="text-slate-300 font-semibold">Naturalness (Protect)</span>
              <span class="font-mono text-emerald-300">{aiProtect.toFixed(2)}</span>
            </div>
            <input type="range" min="0.1" max="0.5" step="0.05" bind:value={aiProtect} class="w-full accent-emerald-500 cursor-pointer" />
          </div>
          <div>
            <div class="flex items-center justify-between text-[11px] mb-1">
              <span class="text-slate-300 font-semibold">Noise Gate (Room)</span>
              <span class="font-mono text-amber-300">{aiNoiseGateDb} dB</span>
            </div>
            <input type="range" min="-46" max="-20" step="1" bind:value={aiNoiseGateDb} class="w-full accent-amber-500 cursor-pointer" />
          </div>
        </div>

        {#if aiEngineStatus}
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
            {#each aiEngineStatus.models as model (model.id)}
              {@const isActive = aiEngineStatus.sidecar_running && aiEngineStatus.active_model_id === model.id}
              <div class="p-4 rounded-2xl border transition flex flex-col justify-between gap-3 {isActive
                ? 'bg-gradient-to-br from-emerald-500/20 to-indigo-500/15 border-emerald-400/60 shadow-lg shadow-emerald-500/10'
                : 'bg-slate-900/70 border-white/[0.08] hover:border-indigo-400/40'}">
                <div class="space-y-1">
                  <div class="flex items-start justify-between gap-2">
                    <div class="text-xs font-bold text-white">{model.name}</div>
                    <span class="px-1.5 py-0.5 rounded text-[9px] font-mono font-bold uppercase bg-white/10 text-indigo-200 shrink-0">
                      {model.format}
                    </span>
                  </div>
                  <div class="text-[11px] text-slate-400">{model.subtitle}</div>
                  <div class="text-[10px] font-mono text-slate-500">{model.license} • +{model.recommended_pitch} st</div>
                </div>

                <div class="flex items-center justify-between gap-2 pt-2 border-t border-white/[0.06]">
                  <span class="text-[10px] font-semibold {model.installed ? 'text-emerald-400' : 'text-amber-400'}">
                    {#if downloadingModelId === model.id}
                      <span class="text-cyan-300">Downloading {downloadProgressPct}%...</span>
                    {:else}
                      {model.installed ? (isActive ? "Aktif" : "Siap pakai") : `${model.size_mb || 53} MB`}
                    {/if}
                  </span>
                  <div class="flex items-center gap-1.5">
                    {#if model.installed}
                      {@const isStarting = startingModelId === model.id}
                      <button
                        type="button"
                        disabled={aiEngineBusy}
                        on:click={() => handleToggleAiModel(model)}
                        class="px-3 py-1 rounded-lg text-[11px] font-bold cursor-pointer disabled:opacity-60 flex items-center gap-1.5 {isActive
                          ? 'bg-rose-500 text-white'
                          : isStarting
                            ? 'bg-indigo-500/30 text-indigo-200 border border-indigo-400/50'
                            : 'bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-300 border border-emerald-500/40'}"
                      >
                        {#if isStarting}
                          <span class="w-3 h-3 border-2 border-indigo-300 border-t-transparent rounded-full animate-spin"></span>
                          <span>Loading...</span>
                        {:else}
                          <span>{isActive ? "Stop" : "Pakai"}</span>
                        {/if}
                      </button>
                    {:else if model.download_url}
                      <button
                        type="button"
                        disabled={downloadingModelId !== null || aiEngineBusy}
                        on:click={() => handleDownloadAiModel(model)}
                        class="px-3 py-1 rounded-lg text-[11px] font-bold cursor-pointer bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-200 border border-cyan-500/40 disabled:opacity-50 flex items-center gap-1"
                      >
                        <Download class="w-3 h-3" />
                        <span>{downloadingModelId === model.id ? `${downloadProgressPct}%` : "Download"}</span>
                      </button>
                    {/if}
                    {#if model.is_custom}
                      <button
                        type="button"
                        on:click={() => handleDeleteAiModel(model.id)}
                        class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                        title="Hapus model"
                      >
                        <Trash2 class="w-3.5 h-3.5" />
                      </button>
                    {/if}
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else}
    <!-- Anime Cewek -->
    <div class="space-y-2.5">
      <div class="flex items-center justify-between">
        <h3 class="text-xs font-extrabold uppercase tracking-wider text-pink-300">Anime Cewek</h3>
        <span class="text-[11px] text-slate-400">Pitch cerah + Formant brightening</span>
      </div>
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        {#each femalePresets as preset (preset.id)}
          {@const active = $voiceChangerPresetId === preset.id}
          {@const sc = $voiceChangerShortcuts[preset.id]}
          {@const isRec = $recordingVcShortcutKey === preset.id}
          <div
            role="button"
            tabindex="0"
            on:click={() => selectAnimeVoicePreset(preset.id)}
            on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selectAnimeVoicePreset(preset.id); } }}
            class="rounded-2xl border p-4 text-left transition-all cursor-pointer flex flex-col justify-between min-h-[112px] {PAD_COLORS[preset.color === 'slate' ? 'blue' : preset.color]} {active
              ? 'ring-4 ring-white/90 scale-[0.98] brightness-110'
              : 'opacity-90 hover:opacity-100 active:scale-95'}"
          >
            <div class="flex items-start justify-between gap-2">
              <span class="text-sm font-extrabold text-white drop-shadow-sm">{preset.name}</span>
              <button
                type="button"
                on:click|stopPropagation={() => startVcShortcutRecord(preset.id)}
                class="px-1.5 py-0.5 rounded text-[10px] font-mono font-bold shrink-0 cursor-pointer {isRec
                  ? 'bg-white text-slate-950 animate-pulse'
                  : 'bg-black/30 hover:bg-black/50 text-white/90'}"
                title="Klik untuk set global hotkey karakter ini"
              >
                {isRec ? "Key..." : sc || "Key"}
              </button>
            </div>
            <div class="mt-2 space-y-1">
              <p class="text-[11px] text-white/90 leading-snug">{preset.subtitle}</p>
              <div class="flex items-center justify-between">
                <span class="inline-block px-1.5 py-0.5 rounded bg-black/25 text-[10px] font-mono text-white/90">
                  {preset.pitchSemitones > 0 ? `+${preset.pitchSemitones}` : preset.pitchSemitones} st
                </span>
                {#if active}
                  <span class="px-1.5 py-0.5 rounded bg-black/35 text-[10px] font-bold text-white">Dipilih</span>
                {/if}
              </div>
            </div>
          </div>
        {/each}
      </div>
    </div>

    <!-- Anime Cowok & FX -->
    <div class="space-y-2.5">
      <div class="flex items-center justify-between">
        <h3 class="text-xs font-extrabold uppercase tracking-wider text-cyan-300">Anime Cowok &amp; Mecha</h3>
        <span class="text-[11px] text-slate-400">Warmth chest boost + Karakter suara cowok</span>
      </div>
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        {#each malePresets as preset (preset.id)}
          {@const active = $voiceChangerPresetId === preset.id}
          {@const sc = $voiceChangerShortcuts[preset.id]}
          {@const isRec = $recordingVcShortcutKey === preset.id}
          <div
            role="button"
            tabindex="0"
            on:click={() => selectAnimeVoicePreset(preset.id)}
            on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selectAnimeVoicePreset(preset.id); } }}
            class="rounded-2xl border p-4 text-left transition-all cursor-pointer flex flex-col justify-between min-h-[112px] {PAD_COLORS[preset.color === 'slate' ? 'cyan' : preset.color]} {active
              ? 'ring-4 ring-white/90 scale-[0.98] brightness-110'
              : 'opacity-90 hover:opacity-100 active:scale-95'}"
          >
            <div class="flex items-start justify-between gap-2">
              <span class="text-sm font-extrabold text-white drop-shadow-sm">{preset.name}</span>
              <button
                type="button"
                on:click|stopPropagation={() => startVcShortcutRecord(preset.id)}
                class="px-1.5 py-0.5 rounded text-[10px] font-mono font-bold shrink-0 cursor-pointer {isRec
                  ? 'bg-white text-slate-950 animate-pulse'
                  : 'bg-black/30 hover:bg-black/50 text-white/90'}"
                title="Klik untuk set global hotkey karakter ini"
              >
                {isRec ? "Key..." : sc || "Key"}
              </button>
            </div>
            <div class="mt-2 space-y-1">
              <p class="text-[11px] text-white/90 leading-snug">{preset.subtitle}</p>
              <div class="flex items-center justify-between">
                <span class="inline-block px-1.5 py-0.5 rounded bg-black/25 text-[10px] font-mono text-white/90">
                  {preset.pitchSemitones > 0 ? `+${preset.pitchSemitones}` : preset.pitchSemitones} st
                </span>
                {#if active}
                  <span class="px-1.5 py-0.5 rounded bg-black/35 text-[10px] font-bold text-white">Dipilih</span>
                {/if}
              </div>
            </div>
          </div>
        {/each}
      </div>
    </div>

    <!-- Racikan Saya (Custom Saved Presets) -->
    {#if $customVoicePresets.length > 0}
      <div class="space-y-2.5">
        <div class="flex items-center justify-between">
          <h3 class="text-xs font-extrabold uppercase tracking-wider text-purple-300">Racikan Saya (Custom)</h3>
          <span class="text-[11px] text-slate-400">Klik untuk pakai • Bisa di-share &amp; set hotkey</span>
        </div>
        <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
          {#each $customVoicePresets as preset (preset.id)}
            {@const active = $voiceChangerPresetId === preset.id}
            {@const sc = $voiceChangerShortcuts[preset.id]}
            {@const isRec = $recordingVcShortcutKey === preset.id}
            <div
              role="button"
              tabindex="0"
              on:click={() => selectAnimeVoicePreset(preset.id)}
              on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selectAnimeVoicePreset(preset.id); } }}
              class="rounded-2xl border p-4 text-left transition-all cursor-pointer flex flex-col justify-between min-h-[112px] {PAD_COLORS[preset.color === 'slate' ? 'purple' : preset.color]} {active
                ? 'ring-4 ring-white/90 scale-[0.98] brightness-110'
                : 'opacity-90 hover:opacity-100 active:scale-95'}"
            >
              <div class="flex items-start justify-between gap-1.5">
                <span class="text-sm font-extrabold text-white drop-shadow-sm truncate">{preset.name}</span>
                <div class="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    on:click|stopPropagation={() => startVcShortcutRecord(preset.id)}
                    class="px-1.5 py-0.5 rounded text-[10px] font-mono font-bold cursor-pointer {isRec
                      ? 'bg-white text-slate-950 animate-pulse'
                      : 'bg-black/30 hover:bg-black/50 text-white/90'}"
                    title="Set global hotkey"
                  >
                    {isRec ? "Key..." : sc || "Key"}
                  </button>
                  <button
                    type="button"
                    on:click|stopPropagation={() => {
                      voiceShareTargetId = preset.id;
                      voiceShareErrorMsg = "";
                      voiceShareStatusMsg = "";
                      isVoiceShareModalOpen = true;
                    }}
                    class="w-5 h-5 rounded bg-black/30 hover:bg-black/50 text-white flex items-center justify-center cursor-pointer"
                    title="Share racikan ini"
                  >
                    <Share2 class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    on:click|stopPropagation={() => deleteCustomVoicePreset(preset.id)}
                    class="w-5 h-5 rounded bg-rose-950/70 hover:bg-rose-700 text-rose-200 flex items-center justify-center cursor-pointer"
                    title="Hapus racikan"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>
              </div>
              <div class="mt-2 space-y-1">
                <p class="text-[11px] text-white/90 leading-snug truncate">{preset.subtitle}</p>
                <div class="flex items-center justify-between">
                  <span class="inline-block px-1.5 py-0.5 rounded bg-black/25 text-[10px] font-mono text-white/90">
                    {preset.pitchSemitones > 0 ? `+${preset.pitchSemitones.toFixed(1)}` : preset.pitchSemitones.toFixed(1)} st
                  </span>
                  {#if active}
                    <span class="px-1.5 py-0.5 rounded bg-black/35 text-[10px] font-bold text-white">Dipilih</span>
                  {/if}
                </div>
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}

    <!-- Fine-Tune Sliders -->
    <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-xs font-bold text-white">Racik &amp; Fine-Tune Suara Kamu</h3>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            on:click={() => {
              newPresetName = "";
              newPresetSubtitle = "";
              isSavePresetModalOpen = true;
            }}
            class="px-3 py-1 rounded-lg bg-pink-600 hover:bg-pink-500 text-white text-[11px] font-bold flex items-center gap-1 cursor-pointer"
          >
            <Plus class="w-3.5 h-3.5" /> Simpan Racikan
          </button>
          <button
            type="button"
            on:click={() => {
              voiceShareTargetId = undefined;
              voiceShareErrorMsg = "";
              voiceShareStatusMsg = "";
              isVoiceShareModalOpen = true;
            }}
            class="px-3 py-1 rounded-lg bg-white/[0.08] hover:bg-white/[0.15] border border-white/[0.12] text-cyan-300 text-[11px] font-bold flex items-center gap-1 cursor-pointer"
          >
            <Share2 class="w-3.5 h-3.5" /> Share / Import
          </button>
          <button
            type="button"
            on:click={() => selectAnimeVoicePreset($voiceChangerPresetId)}
            class="text-[11px] text-slate-300 hover:text-white flex items-center gap-1 cursor-pointer px-2 py-1"
          >
            <RotateCcw class="w-3 h-3" /> Reset
          </button>
        </div>
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4 text-xs">
        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Pitch (Nada)</span>
            <span class="font-mono text-pink-300">{$voiceChangerParams.pitchSemitones > 0 ? `+${$voiceChangerParams.pitchSemitones.toFixed(1)}` : $voiceChangerParams.pitchSemitones.toFixed(1)} st</span>
          </div>
          <input
            type="range"
            min="-10"
            max="10"
            step="0.2"
            bind:value={$voiceChangerParams.pitchSemitones}
            class="w-full accent-pink-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Formant Shift (Vocal Tract)</span>
            <span class="font-mono text-purple-300">
              {($voiceChangerParams.formantShiftSemitones ?? 0) > 0 ? "+" : ""}{($voiceChangerParams.formantShiftSemitones ?? 0).toFixed(1)} st
            </span>
          </div>
          <input
            type="range"
            min="-6"
            max="6"
            step="0.2"
            bind:value={$voiceChangerParams.formantShiftSemitones}
            class="w-full accent-purple-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Formant / Clarity</span>
            <span class="font-mono text-cyan-300">{$voiceChangerParams.formantDb.toFixed(1)} dB</span>
          </div>
          <input
            type="range"
            min="-8"
            max="8"
            step="0.5"
            bind:value={$voiceChangerParams.formantDb}
            class="w-full accent-cyan-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Warmth / Bass</span>
            <span class="font-mono text-blue-300">{$voiceChangerParams.warmthDb.toFixed(1)} dB</span>
          </div>
          <input
            type="range"
            min="-8"
            max="8"
            step="0.5"
            bind:value={$voiceChangerParams.warmthDb}
            class="w-full accent-blue-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Brightness / Air</span>
            <span class="font-mono text-amber-300">{$voiceChangerParams.brightnessDb.toFixed(1)} dB</span>
          </div>
          <input
            type="range"
            min="-8"
            max="8"
            step="0.5"
            bind:value={$voiceChangerParams.brightnessDb}
            class="w-full accent-amber-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Echo / Ambience</span>
            <span class="font-mono text-purple-300">{Math.round($voiceChangerParams.reverbMix * 100)}%</span>
          </div>
          <input
            type="range"
            min="0"
            max="0.5"
            step="0.02"
            bind:value={$voiceChangerParams.reverbMix}
            class="w-full accent-purple-500 cursor-pointer"
          />
        </label>

        <label class="space-y-1 block">
          <div class="flex justify-between text-slate-300">
            <span>Mic Gain</span>
            <span class="font-mono text-emerald-300">{Math.round($voiceChangerGain * 100)}%</span>
          </div>
          <input
            type="range"
            min="0.5"
            max="2.2"
            step="0.05"
            bind:value={$voiceChangerGain}
            class="w-full accent-emerald-500 cursor-pointer"
          />
        </label>
      </div>
    </div>

    <!-- Noise Gate, Auto-Ducking & Background Ambience -->
    <div class="grid grid-cols-1 lg:grid-cols-2 gap-4">
      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
        <div class="flex items-center gap-2 text-xs font-bold text-white">
          <ShieldCheck class="w-4 h-4 text-emerald-400" />
          <span>Noise Gate &amp; Auto-Ducking</span>
        </div>

        <label class="flex items-center gap-2 text-xs text-slate-200 cursor-pointer">
          <input type="checkbox" bind:checked={$voiceGateEnabled} class="rounded accent-emerald-500" />
          <span>Noise Gate (potong suara kipas &amp; ketikan pelan)</span>
        </label>

        {#if $voiceGateEnabled}
          <label class="space-y-1 block text-xs">
            <div class="flex justify-between text-slate-400">
              <span>Gate Threshold</span>
              <span class="font-mono text-emerald-300">{$voiceGateThresholdDb} dB</span>
            </div>
            <input
              type="range"
              min="-65"
              max="-20"
              step="1"
              bind:value={$voiceGateThresholdDb}
              class="w-full accent-emerald-500 cursor-pointer"
            />
          </label>
        {/if}

        <label class="flex items-center gap-2 text-xs text-slate-200 cursor-pointer pt-1">
          <input type="checkbox" bind:checked={$voiceAutoDucking} class="rounded accent-cyan-500" />
          <span>Auto-Ducking (mic mengecil otomatis saat Soundboard berbunyi)</span>
        </label>
      </div>

      <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] space-y-3">
        <div class="flex items-center gap-2 text-xs font-bold text-white">
          <Music class="w-4 h-4 text-amber-400" />
          <span>Background Ambience</span>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
          <label class="space-y-1 block">
            <span class="text-slate-400">Suasana Latar</span>
            <select
              bind:value={$voiceAmbienceMode}
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-slate-200"
            >
              <option value="none">Off (Hanya Suara Mic)</option>
              <option value="rain">Rain / Hujan Halus</option>
              <option value="cafe">Cozy Cafe Ambience</option>
              <option value="arcade">Retro Arcade Hum</option>
            </select>
          </label>

          <label class="space-y-1 block">
            <div class="flex justify-between text-slate-400">
              <span>Volume Ambience</span>
              <span class="font-mono text-amber-300">{Math.round($voiceAmbienceVolume * 100)}%</span>
            </div>
            <input
              type="range"
              min="0.02"
              max="0.4"
              step="0.02"
              bind:value={$voiceAmbienceVolume}
              disabled={$voiceAmbienceMode === "none"}
              class="w-full accent-amber-500 cursor-pointer disabled:opacity-40"
            />
          </label>
        </div>
      </div>
    </div>
    {/if}
  </div>
  {:else}
  <!-- Public Library Panel -->
  <div class="flex-1 overflow-y-auto px-4 sm:px-6 py-4 space-y-4">
    <div class="p-4 rounded-2xl bg-slate-900/70 border border-white/[0.08] flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-sm font-bold text-white flex items-center gap-2">
          <Globe class="w-4 h-4 text-emerald-400" /> Public Soundboard &amp; Voice Changer Library
        </h2>
        <p class="text-[11px] text-slate-400">
          Install Soundboard dan racikan Voice Changer buatan komunitas langsung ke device kamu dengan 1 klik.
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <div class="flex items-center gap-1 bg-slate-950 border border-white/10 rounded-xl px-2.5 py-1.5">
          <Search class="w-3.5 h-3.5 text-slate-400" />
          <input
            type="text"
            bind:value={publicLibSearch}
            on:keydown={(e) => e.key === "Enter" && fetchPublicLibrary()}
            placeholder="Cari soundboard / voice..."
            class="bg-transparent text-xs text-white placeholder-slate-500 focus:outline-none w-36 sm:w-48"
          />
        </div>
        <button
          type="button"
          on:click={fetchPublicLibrary}
          class="px-3 py-1.5 rounded-xl bg-white/[0.07] hover:bg-white/[0.14] text-xs font-semibold text-white flex items-center gap-1.5 cursor-pointer"
        >
          <RotateCcw class="w-3.5 h-3.5 {publicLibLoading ? 'animate-spin' : ''}" /> Refresh
        </button>
      </div>
    </div>

    <div class="flex items-center gap-2">
      {#each [["all", "Semua"], ["soundboard", "Soundboard"], ["voicechanger", "Voice Changer"]] as [val, label]}
        <button
          type="button"
          on:click={() => {
            publicLibFilter = val;
            fetchPublicLibrary();
          }}
          class="px-3.5 py-1.5 rounded-full text-xs font-bold cursor-pointer transition {publicLibFilter === val
            ? 'bg-emerald-500 text-slate-950'
            : 'bg-white/[0.06] text-slate-300 hover:bg-white/[0.1]'}"
        >
          {label}
        </button>
      {/each}
    </div>

    {#if publicLibError}
      <div class="p-3 rounded-xl bg-rose-500/15 border border-rose-500/40 text-xs text-rose-300">
        {publicLibError}
      </div>
    {/if}

    {#if publicLibLoading && publicPacks.length === 0}
      <div class="h-44 flex items-center justify-center text-xs text-slate-400">Memuat Public Library...</div>
    {:else if publicPacks.length === 0}
      <div class="h-48 rounded-2xl border border-dashed border-slate-700/80 flex flex-col items-center justify-center text-center p-6 space-y-2">
        <p class="text-sm font-semibold text-slate-300">Belum ada item di Public Library</p>
        <p class="text-xs text-slate-500">
          Klik tombol <strong>Share</strong> di Soundboard atau <strong>Share / Import</strong> di Voice Changer lalu pilih <strong>Publish ke Public Library</strong>.
        </p>
      </div>
    {:else}
      <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
        {#each publicPacks as pack (pack.id)}
          <div class="p-4 rounded-2xl bg-slate-900/80 border border-white/[0.08] flex flex-col justify-between gap-3">
            <div class="space-y-1.5">
              <div class="flex items-center justify-between gap-2">
                <span class="px-2 py-0.5 rounded-full text-[10px] font-bold uppercase {pack.kind === 'soundboard'
                  ? 'bg-blue-500/20 text-blue-300 border border-blue-500/40'
                  : 'bg-pink-500/20 text-pink-300 border border-pink-500/40'}">
                  {pack.kind === "soundboard" ? `Soundboard • ${pack.item_count} suara` : "Voice Changer"}
                </span>
                <span class="text-[11px] text-slate-400 font-mono">{pack.downloads}x install</span>
              </div>
              <h4 class="text-sm font-bold text-white truncate">{pack.title}</h4>
              <p class="text-xs text-slate-400 line-clamp-2">{pack.description || "Tanpa deskripsi"}</p>
            </div>

            <div class="flex items-center justify-between gap-2 pt-2 border-t border-white/[0.06]">
              <span class="text-[11px] text-slate-400 truncate">by {pack.author_name}</span>
              <div class="flex items-center gap-1.5 shrink-0">
                {#if pack.author_device_id && pack.author_device_id === $appSettings.device_id}
                  <button
                    type="button"
                    disabled={deletingPackId === pack.id}
                    on:click={() => handleDeletePublicPack(pack.id)}
                    class="p-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/30 disabled:opacity-50 text-rose-300 cursor-pointer"
                    title="Hapus dari Public Library"
                  >
                    <Trash2 class="w-3.5 h-3.5" />
                  </button>
                {/if}
                <button
                  type="button"
                  disabled={installingPackId === pack.id}
                  on:click={() => handleInstallPublicPack(pack)}
                  class="px-3 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 text-xs font-bold flex items-center gap-1 cursor-pointer"
                >
                  <Download class="w-3.5 h-3.5" />
                  <span>{installingPackId === pack.id ? "Installing..." : "Install"}</span>
                </button>
              </div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
  {/if}

  <!-- Settings Modal: Discord / Virtual Mic Routing + Volume + Reset -->
  {#if isSettingsOpen}
    <div class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-sm">
      <div class="w-full max-w-lg max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-blue-500/40 p-5 shadow-2xl space-y-4">
        <div class="flex items-center justify-between pb-3 border-b border-slate-800">
          <div class="flex items-center gap-2">
            <Volume2 class="w-4 h-4 text-blue-400" />
            <h3 class="text-sm font-bold text-white">Soundboard &amp; Discord Mic Routing</h3>
          </div>
          <button
            type="button"
            on:click={() => (isSettingsOpen = false)}
            class="p-1 rounded-lg text-slate-400 hover:text-white cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        {#if cableErrorMsg}
          <div class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300 flex items-center gap-1.5">
            <AlertTriangle class="w-3.5 h-3.5 shrink-0" /> {cableErrorMsg}
          </div>
        {/if}
        {#if cableStatusMsg}
          <div class="p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300 flex items-center gap-1.5">
            <CheckCircle2 class="w-3.5 h-3.5 shrink-0" /> {cableStatusMsg}
          </div>
        {/if}

        <!-- Master Volume & Overlap -->
        <div class="p-3.5 rounded-xl bg-slate-950/70 border border-slate-800 space-y-3">
          <div class="flex items-center justify-between text-xs">
            <span class="font-semibold text-slate-200">Master Volume</span>
            <span class="font-mono text-cyan-300">{Math.round($soundMasterVolume * 100)}%</span>
          </div>
          <input
            type="range"
            min="0"
            max="1"
            step="0.05"
            bind:value={$soundMasterVolume}
            class="w-full accent-blue-500"
          />
          <label class="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
            <input type="checkbox" bind:checked={$soundOverlapMode} class="rounded" />
            Allow overlapping sounds (play multiple sounds at once)
          </label>
        </div>

        <!-- Discord / Gaming Virtual Mic Routing -->
        <div class="p-3.5 rounded-xl bg-slate-950/70 border border-emerald-500/30 space-y-3">
          <div class="flex items-center justify-between">
            <span class="text-xs font-bold text-emerald-300 flex items-center gap-1.5">
              <Mic class="w-3.5 h-3.5" /> Route ke Mic Discord / Game (Virtual Cable)
            </span>
            {#if !hasVirtualCable}
              <button
                type="button"
                disabled={installingCable}
                on:click={handleInstallVbCable}
                class="px-2.5 py-1 rounded-lg bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-[11px] flex items-center gap-1 cursor-pointer"
              >
                <Download class="w-3 h-3" />
                {installingCable ? "Installing..." : "Install VB-Cable"}
              </button>
            {/if}
          </div>

          <div class="space-y-2 text-xs">
            <div>
              <label for="sb-speaker" class="text-[11px] text-slate-400 block mb-1">
                1. Headphone / Speaker (yang kamu dengar)
              </label>
              <select
                id="sb-speaker"
                bind:value={$soundSpeakerDeviceId}
                class="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value="">System Default Speaker</option>
                {#each audioOutputs as dev (dev.deviceId)}
                  <option value={dev.deviceId}>{dev.label || dev.deviceId}</option>
                {/each}
              </select>
            </div>

            <div>
              <label for="sb-mic-out" class="text-[11px] text-slate-400 block mb-1">
                2. Virtual Cable Output (pilih <strong>CABLE Input (VB-Audio)</strong>)
              </label>
              <select
                id="sb-mic-out"
                bind:value={$soundMicOutputDeviceId}
                class="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value="">Disabled (Local Speaker Only)</option>
                {#each audioOutputs as dev (dev.deviceId)}
                  <option value={dev.deviceId}>{dev.label || dev.deviceId}</option>
                {/each}
              </select>
            </div>

            <div>
              <label for="sb-real-mic" class="text-[11px] text-slate-400 block mb-1">
                3. Microphone Asli Kamu (untuk digabung ke Discord)
              </label>
              <select
                id="sb-real-mic"
                bind:value={$soundRealMicDeviceId}
                class="w-full px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value="">Default Microphone</option>
                {#each audioInputs as dev (dev.deviceId)}
                  <option value={dev.deviceId}>{dev.label || dev.deviceId}</option>
                {/each}
              </select>
            </div>

            <label class="flex items-center gap-2 text-xs text-slate-200 pt-1 cursor-pointer">
              <input type="checkbox" bind:checked={$soundMicPassthrough} class="rounded" />
              <span>
                Mix Real Mic + Soundboard ke Virtual Cable
                {#if $micPassthroughStatus === "active"}
                  <span class="text-emerald-400 font-semibold">(Live)</span>
                {/if}
              </span>
            </label>
          </div>

          <p class="text-[11px] text-slate-400 leading-relaxed">
            <strong>Setup Discord / Game:</strong> Install <strong>VB-Cable</strong>, pilih
            <span class="font-mono text-emerald-300">CABLE Input</span> di kolom #2, aktifkan
            <strong>Mix Real Mic</strong>, lalu di Discord atur <strong>Input Device = CABLE Output</strong>.
          </p>
        </div>

        <div class="flex items-center justify-between pt-1">
          <button
            type="button"
            on:click={resetSoundboardDefaults}
            class="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RotateCcw class="w-3.5 h-3.5" /> Reset Default Sounds
          </button>
          <button
            type="button"
            on:click={() => (isSettingsOpen = false)}
            class="px-4 py-1.5 rounded-lg bg-blue-500 hover:bg-blue-400 text-white font-bold text-xs cursor-pointer"
          >
            Selesai
          </button>
        </div>
      </div>
    </div>
  {/if}

  {#if isShareOpen}
    <div
      class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <div class="w-full max-w-md rounded-2xl bg-slate-900 border border-white/15 shadow-2xl p-5 space-y-4">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2">
            <Share2 class="w-4 h-4 text-cyan-400" />
            <h3 class="text-sm font-bold text-white">Share &amp; Import Soundboard</h3>
          </div>
          <button
            type="button"
            on:click={() => (isShareOpen = false)}
            class="w-7 h-7 rounded-full bg-white/10 hover:bg-white/20 flex items-center justify-center text-slate-300 cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <p class="text-xs text-slate-300 leading-relaxed">
          Bagikan board aktif beserta warna, shortcut, dan file audio custom ke user/device lain sebagai file <span class="font-mono text-cyan-300">.rayboard.json</span>.
        </p>

        <div class="space-y-2.5">
          <div class="flex items-center gap-1.5 p-1 rounded-xl bg-slate-950 border border-slate-800">
            <button
              type="button"
              on:click={() => (publishBoardScope = "board")}
              class="flex-1 py-1.5 rounded-lg text-[11px] font-bold cursor-pointer transition {publishBoardScope === 'board'
                ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
                : 'text-slate-400 hover:text-white border border-transparent'}"
            >
              Seluruh Board ({boardPads.length})
            </button>
            <button
              type="button"
              on:click={() => {
                publishBoardScope = "single";
                if (!publishSinglePadId && boardPads.length > 0) {
                  publishSinglePadId = boardPads[0].id;
                }
              }}
              class="flex-1 py-1.5 rounded-lg text-[11px] font-bold cursor-pointer transition {publishBoardScope === 'single'
                ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
                : 'text-slate-400 hover:text-white border border-transparent'}"
            >
              Satuan (1 Suara)
            </button>
          </div>

          {#if publishBoardScope === "single" && boardPads.length > 0}
            <select
              bind:value={publishSinglePadId}
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-emerald-500"
            >
              {#each boardPads as p}
                <option value={p.id}>{p.name}</option>
              {/each}
            </select>
          {/if}

          <input
            type="text"
            bind:value={publishBoardDesc}
            placeholder="Deskripsi singkat untuk Public Library (opsional)..."
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-emerald-500"
          />

          <button
            type="button"
            disabled={shareBusy || boardPads.length === 0}
            on:click={handlePublishSoundboardPublic}
            class="w-full px-4 py-2.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Globe class="w-4 h-4" />
            {publishBoardScope === "single"
              ? "Publish 1 Suara ke Public Library"
              : "Publish Board ke Public Library"}
          </button>

          <button
            type="button"
            disabled={shareBusy || boardPads.length === 0}
            on:click={handleShareViaRaydrop}
            class="w-full px-4 py-2.5 rounded-xl bg-blue-600 hover:bg-blue-500 disabled:opacity-50 text-white text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Send class="w-4 h-4" />
            Kirim Board Ini ke User / Device via Raydrop
          </button>

          <button
            type="button"
            disabled={shareBusy || boardPads.length === 0}
            on:click={handleExportBundleFile}
            class="w-full px-4 py-2.5 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 border border-white/10 text-slate-200 text-xs font-semibold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Download class="w-4 h-4 text-cyan-400" />
            Export sebagai File (.rayboard.json)
          </button>

          <button
            type="button"
            disabled={shareBusy}
            on:click={handleImportBundleFile}
            class="w-full px-4 py-2.5 rounded-xl bg-emerald-600/20 hover:bg-emerald-600/30 disabled:opacity-50 border border-emerald-500/40 text-emerald-300 text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Upload class="w-4 h-4" />
            Import Soundboard dari File (.rayboard.json)
          </button>
        </div>

        {#if shareStatusMsg}
          <p class="text-[11px] text-emerald-400">{shareStatusMsg}</p>
        {/if}
        {#if shareErrorMsg}
          <p class="text-[11px] text-rose-400">{shareErrorMsg}</p>
        {/if}
      </div>
    </div>
  {/if}

  {#if isSavePresetModalOpen}
    <div
      class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <form
        on:submit|preventDefault={handleSaveCustomPreset}
        class="w-full max-w-md rounded-2xl bg-slate-900 border border-pink-500/40 shadow-2xl p-5 space-y-4"
      >
        <div class="flex items-center justify-between">
          <h3 class="text-sm font-bold text-white flex items-center gap-2">
            <Sparkles class="w-4 h-4 text-pink-400" /> Simpan Racikan Suara
          </h3>
          <button
            type="button"
            on:click={() => (isSavePresetModalOpen = false)}
            class="w-7 h-7 rounded-full bg-white/10 hover:bg-white/20 flex items-center justify-center text-slate-300 cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <div class="space-y-3 text-xs">
          <label class="block space-y-1">
            <span class="text-slate-300 font-semibold">Nama Racikan</span>
            <input
              type="text"
              required
              bind:value={newPresetName}
              placeholder="Contoh: Waifu Kalem / Senpai Serak"
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white focus:outline-none focus:border-pink-500"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-slate-300 font-semibold">Catatan / Deskripsi (Opsional)</span>
            <input
              type="text"
              bind:value={newPresetSubtitle}
              placeholder="Contoh: Cocok buat mabar malam"
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white focus:outline-none focus:border-pink-500"
            />
          </label>
          <div class="space-y-1.5">
            <span class="text-slate-300 font-semibold block">Warna Kartu</span>
            <div class="flex flex-wrap gap-2">
              {#each COLOR_KEYS as c}
                <button
                  type="button"
                  on:click={() => (newPresetColor = c)}
                  class="w-7 h-7 rounded-full border-2 cursor-pointer transition {PAD_COLORS[c]} {newPresetColor === c
                    ? 'border-white scale-110'
                    : 'border-transparent opacity-70'}"
                ></button>
              {/each}
            </div>
          </div>
        </div>

        <div class="flex justify-end gap-2 pt-1">
          <button
            type="button"
            on:click={() => (isSavePresetModalOpen = false)}
            class="px-3.5 py-2 rounded-xl bg-slate-800 text-slate-300 text-xs font-semibold cursor-pointer"
          >
            Batal
          </button>
          <button
            type="submit"
            class="px-4 py-2 rounded-xl bg-pink-600 hover:bg-pink-500 text-white text-xs font-bold cursor-pointer"
          >
            Simpan Preset
          </button>
        </div>
      </form>
    </div>
  {/if}

  {#if isVoiceShareModalOpen}
    <div
      class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4"
      role="dialog"
      aria-modal="true"
    >
      <div class="w-full max-w-md rounded-2xl bg-slate-900 border border-cyan-500/40 shadow-2xl p-5 space-y-4">
        <div class="flex items-center justify-between">
          <h3 class="text-sm font-bold text-white flex items-center gap-2">
            <Share2 class="w-4 h-4 text-cyan-400" /> Share &amp; Import Racikan Voice
          </h3>
          <button
            type="button"
            on:click={() => (isVoiceShareModalOpen = false)}
            class="w-7 h-7 rounded-full bg-white/10 hover:bg-white/20 flex items-center justify-center text-slate-300 cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <p class="text-xs text-slate-300 leading-relaxed">
          Bagikan racikan pitch, formant, warmth, brightness, noise gate, dan ambience ke teman atau device lain sebagai file <span class="font-mono text-cyan-300">.rayvoice.json</span>.
        </p>

        <div class="space-y-2.5">
          <input
            type="text"
            bind:value={publishVoiceDesc}
            placeholder="Deskripsi singkat untuk Public Library (opsional)..."
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-emerald-500"
          />

          <button
            type="button"
            disabled={voiceShareBusy}
            on:click={handlePublishVoicePublic}
            class="w-full px-4 py-2.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Globe class="w-4 h-4" />
            Publish ke Public Library (Semua User Bisa Install)
          </button>

          <button
            type="button"
            disabled={voiceShareBusy}
            on:click={handleShareVoiceViaRaydrop}
            class="w-full px-4 py-2.5 rounded-xl bg-blue-600 hover:bg-blue-500 disabled:opacity-50 text-white text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Send class="w-4 h-4" />
            Kirim Racikan ke User / Device via Raydrop
          </button>
          <button
            type="button"
            disabled={voiceShareBusy}
            on:click={handleExportVoicePresetFile}
            class="w-full px-4 py-2.5 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 border border-white/10 text-slate-200 text-xs font-semibold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Download class="w-4 h-4 text-cyan-400" />
            Export Racikan sebagai File (.rayvoice.json)
          </button>
          <button
            type="button"
            disabled={voiceShareBusy}
            on:click={handleImportVoicePresetFile}
            class="w-full px-4 py-2.5 rounded-xl bg-emerald-600/20 hover:bg-emerald-600/30 disabled:opacity-50 border border-emerald-500/40 text-emerald-300 text-xs font-bold flex items-center justify-center gap-2 cursor-pointer transition"
          >
            <Upload class="w-4 h-4" />
            Import Racikan dari File (.rayvoice.json)
          </button>
        </div>

        {#if voiceShareStatusMsg}
          <p class="text-[11px] text-emerald-400">{voiceShareStatusMsg}</p>
        {/if}
        {#if voiceShareErrorMsg}
          <p class="text-[11px] text-rose-400">{voiceShareErrorMsg}</p>
        {/if}
      </div>
    </div>
  {/if}
</div>
