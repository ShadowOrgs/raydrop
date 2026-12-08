<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    Tv,
    Play,
    Square,
    Download,
    X,
    CheckCircle2,
    AlertTriangle,
    Radio,
  } from "lucide-svelte";
  import { raydropApi, type IosMirrorStatus } from "../utils/tauri-ipc";

  export let isOpen = false;
  export let onClose: () => void = () => {};

  let status: IosMirrorStatus | null = null;
  let serverName = "Raydrop Mac";
  let resolution = "auto";
  let loading = false;
  let installing = false;
  let installMessage = "";
  let errorMsg = "";

  let unlistenStatus: (() => void) | null = null;
  let unlistenInstall: (() => void) | null = null;

  async function refresh() {
    loading = true;
    try {
      status = await raydropApi.iosMirrorGetStatus();
      if (status.server_name) {
        serverName = status.server_name;
      }
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to check UxPlay status";
    } finally {
      loading = false;
    }
  }

  async function handleInstall() {
    errorMsg = "";
    installing = true;
    installMessage = "Installing UxPlay via Homebrew...";
    try {
      status = await raydropApi.iosMirrorInstall();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to install UxPlay";
    } finally {
      installing = false;
    }
  }

  async function handleStart() {
    errorMsg = "";
    try {
      status = await raydropApi.iosMirrorStart(serverName, resolution);
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to start AirPlay Receiver";
    }
  }

  async function handleStop() {
    errorMsg = "";
    try {
      status = await raydropApi.iosMirrorStop();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to stop AirPlay Receiver";
    }
  }

  onMount(async () => {
    unlistenStatus = await raydropApi.listenEvent<IosMirrorStatus>(
      "ios_mirror_status_changed",
      (st) => {
        status = st;
      },
    );
    unlistenInstall = await raydropApi.listenEvent<{
      status: string;
      message: string;
    }>("ios_mirror_install_progress", (p) => {
      installMessage = p.message || "";
    });
  });

  $: if (isOpen) {
    refresh();
  }

  onDestroy(() => {
    unlistenStatus?.();
    unlistenInstall?.();
  });
</script>

{#if isOpen}
  <div
    class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-sm"
  >
    <div
      class="w-full max-w-lg rounded-2xl bg-slate-900 border border-indigo-500/40 p-5 shadow-2xl space-y-4"
    >
      <div class="flex items-center justify-between pb-3 border-b border-slate-800">
        <div class="flex items-center gap-2.5">
          <div
            class="w-9 h-9 rounded-xl bg-indigo-500/15 border border-indigo-500/30 flex items-center justify-center text-indigo-300"
          >
            <Tv class="w-4 h-4" />
          </div>
          <div>
            <h3 class="text-sm font-bold text-white">
              iPhone / iPad AirPlay Mirror (UxPlay)
            </h3>
            <p class="text-[11px] text-slate-400">
              View-only wireless AirPlay receiver untuk Mac lama &amp; Linux
            </p>
          </div>
        </div>
        <button
          type="button"
          on:click={onClose}
          class="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      {#if errorMsg}
        <div
          class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300 flex items-center justify-between gap-2"
        >
          <span class="flex items-center gap-1.5"
            ><AlertTriangle class="w-3.5 h-3.5 shrink-0" /> {errorMsg}</span
          >
          <button type="button" on:click={() => (errorMsg = "")} class="text-rose-400 hover:text-white">✕</button>
        </div>
      {/if}

      {#if loading && !status}
        <div class="p-4 text-center text-xs text-slate-400">
          Checking UxPlay AirPlay receiver...
        </div>
      {:else if status && !status.installed}
        <div class="p-4 rounded-xl bg-amber-500/10 border border-amber-500/30 space-y-3">
          <div class="flex items-start justify-between gap-3">
            <div>
              <p class="text-xs font-bold text-amber-300">UxPlay Belum Terpasang</p>
              <p class="text-[11px] text-slate-300 mt-0.5">
                {#if status.os === "macos"}
                  Klik <strong>Install UxPlay</strong> untuk memasang AirPlay Receiver via Homebrew (<span class="font-mono">brew install uxplay</span>).
                {:else if status.os === "linux"}
                  Install UxPlay di Linux dengan <span class="font-mono">sudo apt install uxplay</span>.
                {:else}
                  UxPlay AirPlay Receiver ditujukan untuk <strong>macOS</strong> &amp; <strong>Linux</strong> (untuk Windows/QuickTime iPhone tidak didukung di UxPlay).
                {/if}
              </p>
            </div>
            {#if status.os === "macos"}
              <button
                type="button"
                disabled={installing}
                on:click={handleInstall}
                class="px-3.5 py-2 rounded-xl bg-indigo-500 hover:bg-indigo-400 disabled:opacity-50 text-white font-bold text-xs flex items-center gap-1.5 shrink-0 cursor-pointer"
              >
                <Download class="w-3.5 h-3.5" />
                {installing ? "Installing..." : "Install UxPlay"}
              </button>
            {/if}
          </div>
          {#if installing && installMessage}
            <p class="text-[11px] text-amber-200">{installMessage}</p>
          {/if}
        </div>
      {:else if status}
        <div
          class="px-3 py-2 rounded-xl bg-slate-950/70 border border-slate-800 flex items-center justify-between text-xs"
        >
          <span class="flex items-center gap-1.5 {status.running ? 'text-emerald-300' : 'text-slate-300'}">
            {#if status.running}
              <Radio class="w-3.5 h-3.5 text-emerald-400 animate-pulse" />
              AirPlay Receiver aktif sebagai <strong>{status.server_name}</strong>
            {:else}
              <CheckCircle2 class="w-3.5 h-3.5 text-indigo-400" />
              UxPlay siap dijalankan
            {/if}
          </span>
        </div>

        <div class="grid grid-cols-2 gap-3 text-xs">
          <div>
            <label for="ios-airplay-name" class="text-[11px] text-slate-400 block mb-1">
              AirPlay Receiver Name
            </label>
            <input
              id="ios-airplay-name"
              type="text"
              bind:value={serverName}
              disabled={status.running}
              class="w-full px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-700 text-xs text-white disabled:opacity-60"
            />
          </div>
          <div>
            <label for="ios-airplay-res" class="text-[11px] text-slate-400 block mb-1">
              Resolution
            </label>
            <select
              id="ios-airplay-res"
              bind:value={resolution}
              disabled={status.running}
              class="w-full px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-700 text-xs text-white disabled:opacity-60"
            >
              <option value="auto">Auto (Native)</option>
              <option value="1920x1080">1920x1080</option>
              <option value="1280x720">1280x720</option>
            </select>
          </div>
        </div>

        <div class="p-3 rounded-xl bg-slate-950/60 border border-slate-800 text-[11px] text-slate-300 space-y-1">
          <p class="font-bold text-slate-200">Cara Mirror iPhone / iPad ke Mac:</p>
          <p>1. Pastikan Mac dan iPhone berada di jaringan Wi-Fi yang sama.</p>
          <p>2. Klik <strong>Start AirPlay Receiver</strong> di bawah.</p>
          <p>3. Di iPhone buka <strong>Control Center → Screen Mirroring</strong> → pilih <strong>{serverName}</strong>.</p>
          <p class="text-slate-500 pt-0.5">(Mode view-only: layar + audio tampil di Mac, kontrol tetap di iPhone.)</p>
        </div>

        <div class="flex justify-end gap-2 pt-1">
          {#if status.running}
            <button
              type="button"
              on:click={handleStop}
              class="px-4 py-2 rounded-xl bg-rose-500 hover:bg-rose-400 text-white font-bold text-xs flex items-center gap-1.5 cursor-pointer"
            >
              <Square class="w-3.5 h-3.5 fill-current" /> Stop AirPlay
            </button>
          {:else}
            <button
              type="button"
              on:click={handleStart}
              class="px-4 py-2 rounded-xl bg-indigo-500 hover:bg-indigo-400 text-white font-bold text-xs flex items-center gap-1.5 cursor-pointer"
            >
              <Play class="w-3.5 h-3.5 fill-current" /> Start AirPlay Receiver
            </button>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}
