<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    Smartphone,
    Wifi,
    Usb,
    Play,
    Square,
    Download,
    RefreshCw,
    X,
    Upload,
    Link2,
    Volume2,
    VolumeX,
    EyeOff,
    SlidersHorizontal,
    CheckCircle2,
    AlertTriangle,
  } from "lucide-svelte";
  import {
    raydropApi,
    type AdbDeviceInfo,
    type AndroidMirrorToolsStatus,
  } from "../utils/tauri-ipc";

  export let isOpen = false;
  export let onClose: () => void = () => {};

  let tools: AndroidMirrorToolsStatus | null = null;
  let devices: AdbDeviceInfo[] = [];
  let loadingTools = false;
  let installing = false;
  let installPercent = 0;
  let installMsg = "";
  let loadingDevices = false;
  let errorMsg = "";
  let statusMsg = "";

  // Wireless ADB
  let showWifiPanel = false;
  let wifiAddress = "";
  let pairAddress = "";
  let pairCode = "";
  let connectingWifi = false;

  // scrcpy Launch Options
  let maxSize: number = 1920;
  let maxFps: number = 60;
  let videoBitRate = "8M";
  let turnScreenOff = false;
  let stayAwake = true;
  let noAudio = false;
  let alwaysOnTop = false;
  let showTouches = false;
  let readOnly = false;

  let unlistenInstall: (() => void) | null = null;
  let unlistenSessions: (() => void) | null = null;
  let pollTimer: any = null;

  async function refreshStatus() {
    loadingTools = true;
    try {
      tools = await raydropApi.androidMirrorGetToolsStatus();
      if (tools.adb_installed) {
        await refreshDevices();
      }
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to check scrcpy/ADB status";
    } finally {
      loadingTools = false;
    }
  }

  async function refreshDevices() {
    if (!tools?.adb_installed) return;
    loadingDevices = true;
    try {
      devices = await raydropApi.androidMirrorListDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to list ADB devices";
    } finally {
      loadingDevices = false;
    }
  }

  async function handleInstallTools() {
    errorMsg = "";
    statusMsg = "";
    installing = true;
    installPercent = 5;
    installMsg = "Starting download...";
    try {
      tools = await raydropApi.androidMirrorInstallTools();
      statusMsg = "scrcpy & ADB installed successfully!";
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to install scrcpy + ADB";
    } finally {
      installing = false;
    }
  }

  async function handleStartMirror(serial: string) {
    errorMsg = "";
    statusMsg = "";
    try {
      const msg = await raydropApi.androidMirrorStart({
        serial,
        max_size: maxSize > 0 ? maxSize : null,
        max_fps: maxFps > 0 ? maxFps : null,
        video_bit_rate: videoBitRate || null,
        turn_screen_off: turnScreenOff,
        stay_awake: stayAwake,
        no_audio: noAudio,
        always_on_top: alwaysOnTop,
        show_touches: showTouches,
        read_only: readOnly,
      });
      statusMsg = msg;
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to start Android Mirror";
    }
  }

  async function handleStopMirror(serial: string) {
    errorMsg = "";
    try {
      await raydropApi.androidMirrorStop(serial);
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to stop mirroring";
    }
  }

  async function handleSwitchToWifi(serial: string) {
    errorMsg = "";
    statusMsg = "";
    connectingWifi = true;
    try {
      statusMsg = await raydropApi.androidMirrorSwitchToWifi(serial, 5555);
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to switch device to Wi-Fi ADB";
    } finally {
      connectingWifi = false;
    }
  }

  async function handleConnectWifi() {
    if (!wifiAddress.trim()) return;
    errorMsg = "";
    statusMsg = "";
    connectingWifi = true;
    try {
      statusMsg = await raydropApi.androidMirrorConnectWifi(wifiAddress.trim());
      wifiAddress = "";
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to connect wireless ADB";
    } finally {
      connectingWifi = false;
    }
  }

  async function handlePairWifi() {
    if (!pairAddress.trim() || !pairCode.trim()) return;
    errorMsg = "";
    statusMsg = "";
    connectingWifi = true;
    try {
      statusMsg = await raydropApi.androidMirrorPairWifi(
        pairAddress.trim(),
        pairCode.trim(),
      );
      pairAddress = "";
      pairCode = "";
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to pair wireless ADB";
    } finally {
      connectingWifi = false;
    }
  }

  async function handleDisconnect(serial: string) {
    errorMsg = "";
    try {
      await raydropApi.androidMirrorDisconnect(serial);
      await refreshDevices();
    } catch (e: any) {
      errorMsg = e?.toString() || "Disconnect failed";
    }
  }

  async function handlePushOrInstall(serial: string) {
    errorMsg = "";
    statusMsg = "";
    try {
      const picked = await open({
        multiple: false,
        title: "Select APK to Install or File to Push to Android",
      });
      if (typeof picked === "string" && picked) {
        statusMsg = await raydropApi.androidMirrorPushOrInstall(serial, picked);
      }
    } catch (e: any) {
      errorMsg = e?.toString() || "Failed to push/install file";
    }
  }

  onMount(async () => {
    unlistenInstall = await raydropApi.listenEvent<{
      status: string;
      percent: number;
      message: string;
    }>("android_mirror_install_progress", (p) => {
      installPercent = p.percent || 0;
      installMsg = p.message || "";
    });

    unlistenSessions = await raydropApi.listenEvent<string[]>(
      "android_mirror_sessions_updated",
      () => {
        if (isOpen) refreshDevices();
      },
    );
  });

  $: if (isOpen) {
    refreshStatus();
    if (!pollTimer) {
      pollTimer = setInterval(() => {
        if (isOpen && tools?.adb_installed) refreshDevices();
      }, 4000);
    }
  } else if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }

  onDestroy(() => {
    unlistenInstall?.();
    unlistenSessions?.();
    if (pollTimer) clearInterval(pollTimer);
  });
</script>

{#if isOpen}
  <div
    class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-sm"
  >
    <div
      class="w-full max-w-2xl max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-emerald-500/40 p-5 shadow-2xl space-y-4"
    >
      <!-- Header -->
      <div class="flex items-center justify-between pb-3 border-b border-slate-800">
        <div class="flex items-center gap-2.5">
          <div
            class="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center text-emerald-400"
          >
            <Smartphone class="w-4 h-4" />
          </div>
          <div>
            <h3 class="text-sm font-bold text-white">
              Android Mirror &amp; Control (scrcpy + ADB)
            </h3>
            <p class="text-[11px] text-slate-400">
              Mirror layar &amp; kontrol penuh Android via USB atau Wi-Fi ADB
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

      {#if statusMsg}
        <div
          class="p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300 flex items-center justify-between gap-2"
        >
          <span class="flex items-center gap-1.5"
            ><CheckCircle2 class="w-3.5 h-3.5 shrink-0" /> {statusMsg}</span
          >
          <button type="button" on:click={() => (statusMsg = "")} class="text-emerald-400 hover:text-white">✕</button>
        </div>
      {/if}

      <!-- Tools Status / Auto Installer -->
      {#if loadingTools && !tools}
        <div class="p-4 text-center text-xs text-slate-400">
          Checking scrcpy &amp; ADB installation...
        </div>
      {:else if tools && (!tools.scrcpy_installed || !tools.adb_installed)}
        <div
          class="p-4 rounded-xl bg-amber-500/10 border border-amber-500/30 space-y-3"
        >
          <div class="flex items-start justify-between gap-3">
            <div>
              <p class="text-xs font-bold text-amber-300">
                scrcpy / ADB Belum Terpasang
              </p>
              <p class="text-[11px] text-slate-300 mt-0.5">
                Raydrop bisa langsung download &amp; install bundle resmi
                <span class="font-mono text-amber-200">Genymobile/scrcpy</span>
                (sudah termasuk <span class="font-mono">adb</span>) ke:
                <span class="font-mono text-slate-400">{tools.install_dir}</span>
              </p>
            </div>
            <button
              type="button"
              disabled={installing}
              on:click={handleInstallTools}
              class="px-3.5 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5 shrink-0 cursor-pointer"
            >
              <Download class="w-3.5 h-3.5" />
              {installing ? "Installing..." : "Install scrcpy + ADB"}
            </button>
          </div>
          {#if installing}
            <div class="space-y-1">
              <div class="w-full h-2 rounded-full bg-slate-800 overflow-hidden">
                <div
                  class="h-full bg-emerald-400 transition-all duration-200"
                  style="width: {installPercent}%"
                ></div>
              </div>
              <p class="text-[11px] text-slate-300">{installMsg} ({installPercent}%)</p>
            </div>
          {/if}
        </div>
      {:else if tools}
        <div
          class="px-3 py-2 rounded-xl bg-slate-950/70 border border-slate-800 flex items-center justify-between text-[11px]"
        >
          <div class="flex items-center gap-2 text-emerald-300">
            <CheckCircle2 class="w-3.5 h-3.5" />
            <span>{tools.scrcpy_version || "scrcpy + ADB Ready"}</span>
          </div>
          <div class="flex items-center gap-2">
            <button
              type="button"
              on:click={() => (showWifiPanel = !showWifiPanel)}
              class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 border border-slate-700 flex items-center gap-1 cursor-pointer"
            >
              <Wifi class="w-3 h-3" /> Wireless ADB
            </button>
            <button
              type="button"
              on:click={refreshDevices}
              class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 border border-slate-700 flex items-center gap-1 cursor-pointer"
            >
              <RefreshCw class="w-3 h-3 {loadingDevices ? 'animate-spin' : ''}" /> Refresh
            </button>
          </div>
        </div>

        <!-- Wireless ADB Connect / Pair -->
        {#if showWifiPanel}
          <div class="p-3.5 rounded-xl bg-slate-950/80 border border-cyan-500/30 space-y-3">
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div class="space-y-1.5">
                <label class="text-[11px] font-semibold text-cyan-300 block">
                  Connect Wireless ADB (IP:Port)
                </label>
                <div class="flex gap-1.5">
                  <input
                    type="text"
                    bind:value={wifiAddress}
                    placeholder="192.168.1.50:5555"
                    class="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
                  />
                  <button
                    type="button"
                    disabled={connectingWifi}
                    on:click={handleConnectWifi}
                    class="px-3 py-1.5 rounded-lg bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs cursor-pointer"
                  >
                    Connect
                  </button>
                </div>
              </div>
              <div class="space-y-1.5">
                <label class="text-[11px] font-semibold text-indigo-300 block">
                  Android 11+ Pair (IP:Port + Code)
                </label>
                <div class="flex gap-1.5">
                  <input
                    type="text"
                    bind:value={pairAddress}
                    placeholder="192.168.1.50:37421"
                    class="w-32 px-2 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
                  />
                  <input
                    type="text"
                    bind:value={pairCode}
                    placeholder="123456"
                    class="w-20 px-2 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
                  />
                  <button
                    type="button"
                    disabled={connectingWifi}
                    on:click={handlePairWifi}
                    class="px-2.5 py-1.5 rounded-lg bg-indigo-500 hover:bg-indigo-400 text-white font-bold text-xs cursor-pointer"
                  >
                    Pair
                  </button>
                </div>
              </div>
            </div>
          </div>
        {/if}

        <!-- Mirror Options -->
        <div class="p-3 rounded-xl bg-slate-950/60 border border-slate-800 space-y-2.5">
          <div class="flex items-center gap-1.5 text-[11px] font-bold uppercase tracking-wider text-slate-400">
            <SlidersHorizontal class="w-3.5 h-3.5" /> Mirror Settings
          </div>
          <div class="grid grid-cols-3 gap-2.5 text-xs">
            <div>
              <label class="text-[10px] text-slate-400 block mb-1">Max Resolution</label>
              <select
                bind:value={maxSize}
                class="w-full px-2 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value={0}>Native</option>
                <option value={1920}>1080p (1920)</option>
                <option value={1280}>720p (1280)</option>
                <option value={1024}>Compact (1024)</option>
              </select>
            </div>
            <div>
              <label class="text-[10px] text-slate-400 block mb-1">Max FPS</label>
              <select
                bind:value={maxFps}
                class="w-full px-2 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value={30}>30 FPS</option>
                <option value={60}>60 FPS</option>
                <option value={90}>90 FPS</option>
                <option value={120}>120 FPS</option>
              </select>
            </div>
            <div>
              <label class="text-[10px] text-slate-400 block mb-1">Bitrate</label>
              <select
                bind:value={videoBitRate}
                class="w-full px-2 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white"
              >
                <option value="4M">4 Mbps</option>
                <option value="8M">8 Mbps (Balanced)</option>
                <option value="16M">16 Mbps (Sharp)</option>
              </select>
            </div>
          </div>
          <div class="flex flex-wrap gap-3 text-[11px] text-slate-300 pt-1">
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={turnScreenOff} class="rounded" />
              <EyeOff class="w-3 h-3 text-slate-400" /> Screen Off
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={stayAwake} class="rounded" />
              Stay Awake
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={noAudio} class="rounded" />
              {#if noAudio}<VolumeX class="w-3 h-3 text-rose-400" />{:else}<Volume2 class="w-3 h-3 text-emerald-400" />{/if}
              Mute Audio
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={alwaysOnTop} class="rounded" />
              Always on Top
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={showTouches} class="rounded" />
              Show Touches
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={readOnly} class="rounded" />
              View Only
            </label>
          </div>
        </div>

        <!-- Connected ADB Devices -->
        <div class="space-y-2">
          <h4 class="text-xs font-bold text-slate-300">
            Connected Android Devices ({devices.length})
          </h4>
          {#if devices.length === 0}
            <div class="p-5 rounded-xl bg-slate-950/50 border border-slate-800 text-center text-xs text-slate-400 space-y-1">
              <p>Belum ada HP Android terdeteksi.</p>
              <p class="text-[11px] text-slate-500">
                Colok kabel USB dengan <strong>USB Debugging</strong> aktif, atau gunakan <strong>Wireless ADB</strong> di atas.
              </p>
            </div>
          {:else}
            <div class="space-y-2">
              {#each devices as dev (dev.serial)}
                <div
                  class="p-3 rounded-xl bg-slate-950/70 border border-slate-800 flex flex-wrap items-center justify-between gap-3"
                >
                  <div class="flex items-center gap-2.5 min-w-0">
                    <div
                      class="w-9 h-9 rounded-xl {dev.transport_type === 'wifi'
                        ? 'bg-cyan-500/15 text-cyan-300 border-cyan-500/30'
                        : 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30'} border flex items-center justify-center shrink-0"
                    >
                      {#if dev.transport_type === "wifi"}
                        <Wifi class="w-4 h-4" />
                      {:else}
                        <Usb class="w-4 h-4" />
                      {/if}
                    </div>
                    <div class="min-w-0">
                      <p class="text-xs font-bold text-white truncate">
                        {dev.model}
                        <span
                          class="ml-1.5 px-1.5 py-0.5 rounded text-[10px] font-mono {dev.state === 'device'
                            ? 'bg-emerald-500/20 text-emerald-300'
                            : 'bg-amber-500/20 text-amber-300'}"
                        >
                          {dev.state}
                        </span>
                      </p>
                      <p class="text-[11px] font-mono text-slate-400 truncate">
                        {dev.serial}
                      </p>
                    </div>
                  </div>

                  <div class="flex items-center gap-1.5">
                    {#if dev.state === "device"}
                      <button
                        type="button"
                        on:click={() => handlePushOrInstall(dev.serial)}
                        class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 border border-slate-700 text-[11px] flex items-center gap-1 cursor-pointer"
                        title="Install APK or Push File to /sdcard/Download/"
                      >
                        <Upload class="w-3 h-3" /> APK / File
                      </button>
                      {#if dev.transport_type === "usb"}
                        <button
                          type="button"
                          disabled={connectingWifi}
                          on:click={() => handleSwitchToWifi(dev.serial)}
                          class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 border border-slate-700 text-[11px] flex items-center gap-1 cursor-pointer"
                          title="Enable Wi-Fi ADB and connect wirelessly"
                        >
                          <Link2 class="w-3 h-3" /> To Wi-Fi
                        </button>
                      {:else}
                        <button
                          type="button"
                          on:click={() => handleDisconnect(dev.serial)}
                          class="px-2 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 text-[11px] cursor-pointer"
                        >
                          Disconnect
                        </button>
                      {/if}

                      {#if dev.is_mirroring}
                        <button
                          type="button"
                          on:click={() => handleStopMirror(dev.serial)}
                          class="px-3 py-1.5 rounded-lg bg-rose-500 hover:bg-rose-400 text-white font-bold text-xs flex items-center gap-1 cursor-pointer"
                        >
                          <Square class="w-3 h-3 fill-current" /> Stop
                        </button>
                      {:else}
                        <button
                          type="button"
                          on:click={() => handleStartMirror(dev.serial)}
                          class="px-3 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs flex items-center gap-1 cursor-pointer"
                        >
                          <Play class="w-3 h-3 fill-current" /> Mirror
                        </button>
                      {/if}
                    {:else}
                      <span class="text-[11px] text-amber-300">
                        Accept USB Debugging prompt on phone
                      </span>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}
