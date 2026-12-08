<script lang="ts">
  import { onDestroy, onMount } from "svelte";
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
  } from "lucide-svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { activeMainTab, cliQueuedFiles } from "../stores/state";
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
    playingPadIds,
    recordingShortcutPadId,
    micPassthroughStatus,
    playSoundPad,
    stopAllSounds,
    updateSoundPadShortcut,
    updateSoundPadMeta,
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

  let isEditMode = false;
  let isSettingsOpen = false;
  let isShareOpen = false;
  let shareBusy = false;
  let shareStatusMsg = "";
  let shareErrorMsg = "";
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

  function formatDuration(sec?: number): string {
    if (!sec || !Number.isFinite(sec)) return "0:02";
    const s = Math.max(1, Math.round(sec));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${m}:${r.toString().padStart(2, "0")}`;
  }

  function probeDurations(pads: SoundPad[]) {
    if (typeof Audio === "undefined") return;
    for (const p of pads) {
      if (p.durationSec && p.durationSec > 0) continue;
      const a = new Audio(encodeURI(p.src));
      a.addEventListener(
        "loadedmetadata",
        () => {
          if (Number.isFinite(a.duration) && a.duration > 0) {
            updateSoundPadMeta(p.id, { durationSec: a.duration });
          }
        },
        { once: true },
      );
    }
  }

  async function refreshAudioDevices() {
    if (typeof navigator === "undefined" || !navigator.mediaDevices) return;
    try {
      const list = await navigator.mediaDevices.enumerateDevices();
      audioOutputs = list.filter((d) => d.kind === "audiooutput");
      audioInputs = list.filter((d) => d.kind === "audioinput");

      // Auto-select Virtual Cable Input if user hasn't picked one yet
      if (!$soundMicOutputDeviceId) {
        const vc = audioOutputs.find((d) => {
          const l = (d.label || "").toLowerCase();
          return l.includes("cable input") || l.includes("blackhole") || l.includes("voicemeeter");
        });
        if (vc) {
          soundMicOutputDeviceId.set(vc.deviceId);
        }
      }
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
        title: "Add Custom Sound Effects (.mp3, .wav, .ogg, .m4a)",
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
      const res = importSoundBoardBundle(parsed);
      shareStatusMsg = `Board diimport (${res.count} suara)!`;
    } catch (e: any) {
      shareErrorMsg = e?.toString() || "File soundboard tidak valid.";
    } finally {
      shareBusy = false;
    }
  }

  function startShortcutRecord(padId: string) {
    recordingShortcutPadId.set(padId);
  }

  function handleShortcutRecordKeydown(e: KeyboardEvent) {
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
    probeDurations($soundPads);
    refreshAudioDevices();
    window.addEventListener("keydown", handleShortcutRecordKeydown, true);
  });

  onDestroy(() => {
    recordingShortcutPadId.set(null);
    if (typeof window !== "undefined") {
      window.removeEventListener("keydown", handleShortcutRecordKeydown, true);
    }
  });
</script>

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
      <div class="px-4 py-1.5 rounded-full bg-white/[0.07] border border-white/[0.1] flex items-center gap-2 text-xs font-bold text-white shadow-inner">
        <LayoutGrid class="w-3.5 h-3.5 text-cyan-400" />
        <span>Soundboard</span>
      </div>
      {#if $soundMicOutputDeviceId}
        <span
          class="hidden sm:inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-[11px] font-semibold text-emerald-300"
          title="Audio routed to Virtual Mic for Discord / Gaming"
        >
          <Mic class="w-3 h-3" />
          Discord Mic Ready
          {#if $micPassthroughStatus === "active"}
            <span class="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-pulse"></span>
          {/if}
        </span>
      {/if}
    </div>

    <div class="flex items-center gap-2">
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
    </div>
  </div>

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
              {isPlaying ? "Playing..." : formatDuration(pad.durationSec)}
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
</div>
