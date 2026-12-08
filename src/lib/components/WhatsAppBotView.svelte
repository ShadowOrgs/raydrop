<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { notifyToast } from "../stores/presence";
  import {
    MessageCircle,
    QrCode,
    Power,
    LogOut,
    RefreshCw,
    Plus,
    Trash2,
    Save,
    Shield,
    BookOpen,
    Terminal,
    Users,
    Check,
    Upload,
    Loader2,
  } from "lucide-svelte";

  interface WaGroupEntry {
    jid: string;
    subject: string;
  }

  interface WhatsAppBotConfig {
    enabled: boolean;
    dm_mode: "all" | "selected" | "off";
    allowed_numbers: string[];
    group_mode: "exclude_all" | "selected" | "all";
    allowed_groups: WaGroupEntry[];
    group_require_mention: boolean;
    allow_self_chat: boolean;
    owner_numbers: string[];
    reply_delay_ms: number;
    bot_role_prompt: string;
  }

  interface WhatsAppBotStatus {
    worker_running: boolean;
    connected: boolean;
    connecting: boolean;
    phone: string | null;
    name: string | null;
    qr_data_url: string | null;
    last_error: string | null;
  }

  interface WaKnowledgeDoc {
    id: string;
    title: string;
    filename: string;
    content: string;
    created_at: number;
  }

  interface WaCommand {
    id: string;
    trigger: string;
    description: string;
    mode: "static" | "ai_prompt";
    response_template: string;
    owner_only: boolean;
    enabled: boolean;
    created_at: number;
  }

  let activeTab: "connection" | "rules" | "knowledge" | "commands" = "connection";
  let status: WhatsAppBotStatus = {
    worker_running: false,
    connected: false,
    connecting: false,
    phone: null,
    name: null,
    qr_data_url: null,
    last_error: null,
  };
  let config: WhatsAppBotConfig = {
    enabled: false,
    dm_mode: "all",
    allowed_numbers: [],
    group_mode: "exclude_all",
    allowed_groups: [],
    group_require_mention: true,
    allow_self_chat: true,
    owner_numbers: [],
    reply_delay_ms: 1200,
    bot_role_prompt: "",
  };

  let logs: string[] = [];
  let knowledgeDocs: WaKnowledgeDoc[] = [];
  let commands: WaCommand[] = [];
  let fetchedGroups: Array<{ jid: string; subject: string; size: number }> = [];
  let fetchingGroups = false;
  let connectingBtn = false;
  let savingConfig = false;

  // Inputs
  let newAllowedPhone = "";
  let newOwnerPhone = "";
  let newKbTitle = "";
  let newKbContent = "";
  let cmdTrigger = "";
  let cmdDesc = "";
  let cmdMode: "static" | "ai_prompt" = "static";
  let cmdTemplate = "";
  let cmdOwnerOnly = false;

  let unlistenStatus: UnlistenFn | null = null;
  let logInterval: any = null;

  async function loadAll() {
    const [stRes, cfgRes, kbRes, cmdRes, logRes] = await Promise.allSettled([
      invoke<WhatsAppBotStatus>("wa_get_status"),
      invoke<WhatsAppBotConfig>("wa_get_config"),
      invoke<WaKnowledgeDoc[]>("wa_list_knowledge"),
      invoke<WaCommand[]>("wa_list_commands"),
      invoke<string[]>("wa_get_logs"),
    ]);
    if (stRes.status === "fulfilled") status = stRes.value;
    if (cfgRes.status === "fulfilled") config = cfgRes.value;
    if (kbRes.status === "fulfilled") knowledgeDocs = kbRes.value;
    if (cmdRes.status === "fulfilled") commands = cmdRes.value;
    if (logRes.status === "fulfilled") logs = logRes.value;
  }

  onMount(async () => {
    await loadAll();
    unlistenStatus = await listen<WhatsAppBotStatus>("wa_status_changed", (ev) => {
      if (ev.payload) status = ev.payload;
    });
    logInterval = setInterval(async () => {
      try {
        logs = await invoke<string[]>("wa_get_logs");
      } catch (_) {}
    }, 3000);
  });

  onDestroy(() => {
    if (unlistenStatus) unlistenStatus();
    if (logInterval) clearInterval(logInterval);
  });

  async function saveConfig(showToast = true) {
    savingConfig = true;
    try {
      config = await invoke<WhatsAppBotConfig>("wa_save_config", { config });
      if (showToast) notifyToast("WhatsApp Bot", "Konfigurasi disimpan.", "emerald");
    } catch (e) {
      notifyToast("WhatsApp Bot Error", String(e), "rose");
    } finally {
      savingConfig = false;
    }
  }

  async function connectWa() {
    connectingBtn = true;
    try {
      if (!config.enabled) {
        config.enabled = true;
        await saveConfig(false);
      }
      status = await invoke<WhatsAppBotStatus>("wa_connect");
    } catch (e) {
      notifyToast("WhatsApp Connect Failed", String(e), "rose");
    } finally {
      connectingBtn = false;
    }
  }

  async function disconnectWa() {
    try {
      status = await invoke<WhatsAppBotStatus>("wa_disconnect");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function logoutWa() {
    try {
      config.enabled = false;
      await saveConfig(false);
      status = await invoke<WhatsAppBotStatus>("wa_logout");
      notifyToast("WhatsApp Bot", "Session dihapus & logout berhasil.", "amber");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function fetchGroups() {
    fetchingGroups = true;
    try {
      fetchedGroups = await invoke("wa_list_groups");
    } catch (e) {
      notifyToast("Fetch Groups Failed", String(e), "rose");
    } finally {
      fetchingGroups = false;
    }
  }

  function toggleGroupAllowed(g: { jid: string; subject: string }) {
    const exists = config.allowed_groups.some((x) => x.jid === g.jid);
    if (exists) {
      config.allowed_groups = config.allowed_groups.filter((x) => x.jid !== g.jid);
    } else {
      config.allowed_groups = [...config.allowed_groups, { jid: g.jid, subject: g.subject }];
    }
  }

  function addAllowedNumber() {
    const v = newAllowedPhone.trim();
    if (!v) return;
    if (!config.allowed_numbers.includes(v)) {
      config.allowed_numbers = [...config.allowed_numbers, v];
    }
    newAllowedPhone = "";
  }

  function addOwnerNumber() {
    const v = newOwnerPhone.trim();
    if (!v) return;
    if (!config.owner_numbers.includes(v)) {
      config.owner_numbers = [...config.owner_numbers, v];
    }
    newOwnerPhone = "";
  }

  async function pickAndUploadKnowledgeFiles() {
    try {
      const selected = await open({
        multiple: true,
        filters: [
          {
            name: "Knowledge Files",
            extensions: ["txt", "md", "csv", "json", "log", "pdf", "docx", "xlsx", "xls", "png", "jpg", "jpeg", "webp"],
          },
        ],
      });
      const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
      for (const filePath of paths) {
        try {
          knowledgeDocs = await invoke<WaKnowledgeDoc[]>("wa_add_knowledge_file", {
            filePath,
            title: null,
          });
          notifyToast("Knowledge Added", "Dokumen berhasil di-chunk & disimpan.", "emerald");
        } catch (err) {
          notifyToast("Upload Error", String(err), "rose");
        }
      }
    } catch (e) {
      notifyToast("Dialog Error", String(e), "rose");
    }
  }

  async function addManualKnowledge() {
    if (!newKbContent.trim()) return;
    try {
      knowledgeDocs = await invoke<WaKnowledgeDoc[]>("wa_add_knowledge", {
        title: newKbTitle.trim() || "Custom Note",
        filename: "manual.txt",
        content: newKbContent.trim(),
      });
      newKbTitle = "";
      newKbContent = "";
      notifyToast("Knowledge Added", "Knowledge berhasil ditambahkan.", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function deleteKnowledge(id: string) {
    knowledgeDocs = await invoke<WaKnowledgeDoc[]>("wa_delete_knowledge", { id });
  }

  async function saveNewCommand() {
    if (!cmdTrigger.trim() || !cmdTemplate.trim()) return;
    try {
      commands = await invoke<WaCommand[]>("wa_save_command", {
        id: null,
        trigger: cmdTrigger.trim(),
        description: cmdDesc.trim(),
        mode: cmdMode,
        responseTemplate: cmdTemplate,
        ownerOnly: cmdOwnerOnly,
        enabled: true,
      });
      cmdTrigger = "";
      cmdDesc = "";
      cmdTemplate = "";
      cmdOwnerOnly = false;
      notifyToast("Command Saved", "Custom command WhatsApp disimpan.", "emerald");
    } catch (e) {
      notifyToast("Command Error", String(e), "rose");
    }
  }

  async function toggleCommandEnabled(c: WaCommand) {
    commands = await invoke<WaCommand[]>("wa_save_command", {
      id: c.id,
      trigger: c.trigger,
      description: c.description,
      mode: c.mode,
      responseTemplate: c.response_template,
      ownerOnly: c.owner_only,
      enabled: !c.enabled,
    });
  }

  async function deleteCommand(id: string) {
    commands = await invoke<WaCommand[]>("wa_delete_command", { id });
  }
</script>

<div class="h-full flex flex-col bg-slate-950/70 text-slate-100 overflow-hidden">
  <!-- Header -->
  <div class="px-4 sm:px-6 py-3.5 border-b border-slate-800/80 bg-slate-900/50 flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-3">
      <div class="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center text-emerald-400">
        <MessageCircle class="w-5 h-5" />
      </div>
      <div>
        <div class="flex items-center gap-2">
          <h1 class="text-sm sm:text-base font-extrabold text-white">WhatsApp Bot (Baileys + RayBot AI)</h1>
          <span
            class="px-2 py-0.5 rounded-full text-[10px] font-bold {status.connected
              ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
              : status.connecting
              ? 'bg-amber-500/20 text-amber-300 border border-amber-500/40'
              : 'bg-slate-800 text-slate-400 border border-slate-700'}"
          >
            {status.connected ? `Connected (${status.phone || "Active"})` : status.connecting ? "Connecting / Waiting QR..." : "Disconnected"}
          </span>
        </div>
        <p class="text-[11px] text-slate-400">
          Persistent session • Knowledge Base RAG • DM/Group Filters • Custom Commands • Connected to RayBot LLM
        </p>
      </div>
    </div>

    <div class="flex items-center gap-2">
      <label class="flex items-center gap-2 px-3 py-1.5 rounded-xl bg-slate-900 border border-slate-700 text-xs cursor-pointer">
        <input
          type="checkbox"
          bind:checked={config.enabled}
          on:change={() => saveConfig(true)}
          class="accent-emerald-500"
        />
        <span class="font-semibold">Bot Auto-Reply Active</span>
      </label>
    </div>
  </div>

  <!-- Sub-tabs -->
  <div class="px-4 sm:px-6 pt-3 pb-2 border-b border-slate-800/70 flex items-center gap-1.5 overflow-x-auto shrink-0">
    {#each [
      { id: "connection", label: "Connection & QR", icon: QrCode },
      { id: "rules", label: "DM / Group Rules", icon: Shield },
      { id: "knowledge", label: `Knowledge Base (${knowledgeDocs.length})`, icon: BookOpen },
      { id: "commands", label: `Commands (${commands.length})`, icon: Terminal },
    ] as t}
      <button
        type="button"
        on:click={() => (activeTab = t.id)}
        class="px-3 py-1.5 rounded-xl text-xs font-semibold flex items-center gap-1.5 whitespace-nowrap transition cursor-pointer {activeTab === t.id
          ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
          : 'bg-slate-900/60 text-slate-400 hover:text-slate-200 border border-slate-800'}"
      >
        <svelte:component this={t.icon} class="w-3.5 h-3.5" />
        <span>{t.label}</span>
      </button>
    {/each}
  </div>

  <!-- Body -->
  <div class="flex-1 overflow-y-auto p-4 sm:p-6 space-y-4">
    {#if activeTab === "connection"}
      <div class="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <!-- QR & Session Card -->
        <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-4">
          <div class="flex items-center justify-between">
            <h2 class="text-xs font-bold text-white uppercase tracking-wider">WhatsApp Session</h2>
            <div class="flex items-center gap-2">
              {#if !status.connected}
                <button
                  type="button"
                  disabled={connectingBtn}
                  on:click={connectWa}
                  class="px-3 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-xs font-bold flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                >
                  {#if connectingBtn}
                    <Loader2 class="w-3.5 h-3.5 animate-spin" />
                  {:else}
                    <Power class="w-3.5 h-3.5" />
                  {/if}
                  <span>Connect / Scan QR</span>
                </button>
              {:else}
                <button
                  type="button"
                  on:click={disconnectWa}
                  class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
                >
                  Disconnect
                </button>
              {/if}
              <button
                type="button"
                on:click={logoutWa}
                class="px-3 py-1.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-rose-300 text-xs font-semibold flex items-center gap-1 cursor-pointer"
              >
                <LogOut class="w-3.5 h-3.5" />
                <span>Logout</span>
              </button>
            </div>
          </div>

          {#if status.last_error}
            <div class="p-2.5 rounded-xl bg-rose-500/15 border border-rose-500/30 text-rose-300 text-xs">
              {status.last_error}
            </div>
          {/if}

          {#if status.qr_data_url}
            <div class="flex flex-col items-center justify-center p-4 rounded-2xl bg-white text-slate-900 gap-2">
              <img src={status.qr_data_url} alt="WhatsApp QR Code" class="w-56 h-56" />
              <p class="text-xs font-semibold text-center">
                Buka WhatsApp di HP → Perangkat Tertaut (Linked Devices) → Tautkan Perangkat
              </p>
            </div>
          {:else if status.connected}
            <div class="p-4 rounded-xl bg-emerald-500/10 border border-emerald-500/30 space-y-1">
              <div class="text-sm font-bold text-emerald-300">WhatsApp Terhubung!</div>
              <div class="text-xs text-slate-300">Akun: {status.name || "-"} ({status.phone || "-"})</div>
              <div class="text-[11px] text-slate-400">Session tersimpan otomatis (persistent) dan akan auto-reconnect saat Raydrop dibuka kembali.</div>
            </div>
          {:else}
            <div class="p-6 rounded-xl bg-slate-950/70 border border-slate-800 text-center text-xs text-slate-400">
              Klik <b>Connect / Scan QR</b> untuk menghubungkan akun WhatsApp Anda.
            </div>
          {/if}
        </div>

        <!-- Live Logs Card -->
        <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 flex flex-col gap-2">
          <h2 class="text-xs font-bold text-white uppercase tracking-wider">Activity Logs</h2>
          <div class="flex-1 min-h-[240px] max-h-[340px] overflow-y-auto rounded-xl bg-slate-950 border border-slate-800 p-3 font-mono text-[11px] text-slate-300 space-y-1">
            {#if logs.length === 0}
              <div class="text-slate-500">Belum ada aktivitas...</div>
            {:else}
              {#each logs as line}
                <div class="break-all">{line}</div>
              {/each}
            {/if}
          </div>
        </div>
      </div>

    {:else if activeTab === "rules"}
      <div class="space-y-4 max-w-4xl">
        <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
          <!-- DM Filter -->
          <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-3">
            <h3 class="text-xs font-bold text-cyan-300 uppercase">Personal Chat (DM) Filter</h3>
            <select bind:value={config.dm_mode} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white">
              <option value="all">Balas Semua Pesan Masuk (All DMs)</option>
              <option value="selected">Hanya Nomor WA Tertentu (Allowlist)</option>
              <option value="off">Nonaktifkan Balasan DM</option>
            </select>

            {#if config.dm_mode === "selected"}
              <div class="space-y-2">
                <div class="flex gap-1.5">
                  <input
                    type="text"
                    bind:value={newAllowedPhone}
                    placeholder="Contoh: 081234567890"
                    class="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-700 text-xs text-white"
                  />
                  <button type="button" on:click={addAllowedNumber} class="px-2.5 py-1.5 rounded-lg bg-cyan-500 text-slate-950 text-xs font-bold cursor-pointer">
                    <Plus class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="flex flex-wrap gap-1.5">
                  {#each config.allowed_numbers as num}
                    <span class="px-2 py-0.5 rounded-full bg-slate-800 border border-slate-700 text-[11px] font-mono flex items-center gap-1">
                      {num}
                      <button type="button" on:click={() => (config.allowed_numbers = config.allowed_numbers.filter((x) => x !== num))} class="text-rose-400 cursor-pointer">×</button>
                    </span>
                  {/each}
                </div>
              </div>
            {/if}

            <label class="flex items-center gap-2 text-xs text-slate-300 cursor-pointer pt-1">
              <input type="checkbox" bind:checked={config.allow_self_chat} class="accent-emerald-500" />
              <span>Izinkan chat ke nomor sendiri (Note to Self)</span>
            </label>
          </div>

          <!-- Group Filter -->
          <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-3">
            <div class="flex items-center justify-between">
              <h3 class="text-xs font-bold text-amber-300 uppercase">Group Filter</h3>
              <button
                type="button"
                disabled={!status.connected || fetchingGroups}
                on:click={fetchGroups}
                class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-cyan-300 flex items-center gap-1 cursor-pointer disabled:opacity-40"
              >
                <RefreshCw class="w-3 h-3 {fetchingGroups ? 'animate-spin' : ''}" />
                <span>Fetch Groups</span>
              </button>
            </div>
            <select bind:value={config.group_mode} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white">
              <option value="exclude_all">Kecualikan Semua Grup (Jangan Balas Grup)</option>
              <option value="selected">Hanya Grup Tertentu yang Dipilih</option>
              <option value="all">Balas Semua Grup</option>
            </select>

            <label class="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
              <input type="checkbox" bind:checked={config.group_require_mention} class="accent-amber-500" />
              <span>Di grup, hanya balas jika @mention bot atau diawali `/` command</span>
            </label>

            {#if config.group_mode === "selected"}
              <div class="max-h-40 overflow-y-auto space-y-1 border border-slate-800 rounded-xl p-2 bg-slate-950/60">
                {#if fetchedGroups.length === 0 && config.allowed_groups.length === 0}
                  <div class="text-[11px] text-slate-500">Klik "Fetch Groups" saat WhatsApp terhubung untuk memilih grup.</div>
                {:else}
                  {#each (fetchedGroups.length > 0 ? fetchedGroups : config.allowed_groups.map((g) => ({ ...g, size: 0 }))) as g}
                    {@const checked = config.allowed_groups.some((x) => x.jid === g.jid)}
                    <button
                      type="button"
                      on:click={() => toggleGroupAllowed(g)}
                      class="w-full px-2 py-1 rounded-lg text-left text-xs flex items-center justify-between hover:bg-slate-800 cursor-pointer"
                    >
                      <span class="truncate">{g.subject}</span>
                      {#if checked}
                        <Check class="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                      {/if}
                    </button>
                  {/each}
                {/if}
              </div>
            {/if}
          </div>
        </div>

        <!-- Owner/Admin Tier & Role Prompt -->
        <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-3">
          <h3 class="text-xs font-bold text-indigo-300 uppercase">Owner/Admin Numbers (Full RayBot MCP Tools &amp; Deployment)</h3>
          <p class="text-[11px] text-slate-400">
            Nomor Owner boleh memakai tools RayBot (SSH/Deployment, File, DB, Keuangan). Nomor lain/Customer otomatis dibatasi hanya membaca Knowledge Base (aman untuk CS).
          </p>
          <div class="flex gap-1.5 max-w-md">
            <input
              type="text"
              bind:value={newOwnerPhone}
              placeholder="Nomor Owner: 081234567890"
              class="flex-1 px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-700 text-xs text-white"
            />
            <button type="button" on:click={addOwnerNumber} class="px-3 py-1.5 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-bold cursor-pointer shrink-0 whitespace-nowrap transition active:scale-95">
              Simpan
            </button>
          </div>
          <div class="flex flex-wrap gap-1.5">
            {#each config.owner_numbers as num}
              <span class="px-2.5 py-0.5 rounded-full bg-indigo-500/20 border border-indigo-400/40 text-indigo-200 text-[11px] font-mono flex items-center gap-1">
                {num}
                <button type="button" on:click={() => (config.owner_numbers = config.owner_numbers.filter((x) => x !== num))} class="text-rose-300 cursor-pointer">×</button>
              </span>
            {/each}
          </div>

          <div class="grid grid-cols-1 sm:grid-cols-3 gap-3 pt-2">
            <div class="sm:col-span-2">
              <label for="wa-role-prompt" class="block text-[11px] text-slate-400 mb-1">Role / System Instruction Tambahan (CS / Keuangan / Deployment)</label>
              <textarea
                id="wa-role-prompt"
                rows="3"
                bind:value={config.bot_role_prompt}
                placeholder="Contoh: Kamu adalah Customer Service toko X. Jawab ramah berdasarkan Knowledge Base."
                class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
              />
            </div>
            <div>
              <label for="wa-reply-delay" class="block text-[11px] text-slate-400 mb-1">Natural Typing Delay (ms)</label>
              <input
                id="wa-reply-delay"
                type="number"
                min="0"
                max="5000"
                step="200"
                bind:value={config.reply_delay_ms}
                class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs font-mono text-white"
              />
            </div>
          </div>

          <div class="pt-1">
            <button
              type="button"
              disabled={savingConfig}
              on:click={() => saveConfig(true)}
              class="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-xs font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Save class="w-3.5 h-3.5" />
              <span>Save Rules</span>
            </button>
          </div>
        </div>
      </div>

    {:else if activeTab === "knowledge"}
      <div class="space-y-4 max-w-4xl">
        <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h3 class="text-xs font-bold text-cyan-300 uppercase">Upload Knowledge Base (PDF, DOCX, XLSX, CSV, TXT, MD, Gambar)</h3>
              <p class="text-[11px] text-slate-400">Dokumen besar otomatis di-chunk (1200 karakter + overlap) untuk pencarian cepat &amp; akurat.</p>
            </div>
            <button
              type="button"
              on:click={pickAndUploadKnowledgeFiles}
              class="px-3 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 text-xs font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Upload class="w-3.5 h-3.5" />
              <span>Upload File (PDF/Word/Excel/TXT/Img)</span>
            </button>
          </div>

          <div class="space-y-2 pt-2 border-t border-slate-800">
            <input
              type="text"
              bind:value={newKbTitle}
              placeholder="Judul Knowledge (misal: Daftar Harga & FAQ)"
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
            />
            <textarea
              rows="4"
              bind:value={newKbContent}
              placeholder="Atau paste teks knowledge di sini..."
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
            />
            <button
              type="button"
              on:click={addManualKnowledge}
              class="px-3.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-cyan-300 cursor-pointer"
            >
              + Tambah Knowledge Teks
            </button>
          </div>
        </div>

        <div class="space-y-2">
          {#each knowledgeDocs as doc (doc.id)}
            <div class="p-3.5 rounded-xl bg-slate-900/75 border border-slate-800 flex items-start justify-between gap-3">
              <div class="min-w-0">
                <div class="text-xs font-bold text-white">{doc.title} <span class="text-[10px] font-mono text-slate-400">({doc.filename})</span></div>
                <div class="text-[11px] text-slate-400 line-clamp-2 mt-0.5">{doc.content}</div>
              </div>
              <button type="button" on:click={() => deleteKnowledge(doc.id)} class="p-1.5 rounded-lg hover:bg-rose-500/20 text-rose-400 cursor-pointer shrink-0">
                <Trash2 class="w-3.5 h-3.5" />
              </button>
            </div>
          {/each}
        </div>
      </div>

    {:else if activeTab === "commands"}
      <div class="space-y-4 max-w-4xl">
        <div class="p-4 rounded-2xl bg-slate-900/75 border border-slate-800 space-y-3">
          <h3 class="text-xs font-bold text-amber-300 uppercase">Tambah Custom Command (/harga, /saldo, /deploy, dll)</h3>
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
            <input type="text" bind:value={cmdTrigger} placeholder="/harga" class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs font-mono text-white" />
            <input type="text" bind:value={cmdDesc} placeholder="Deskripsi singkat" class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white" />
            <select bind:value={cmdMode} class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white">
              <option value="static">Static Reply</option>
              <option value="ai_prompt">AI Prompt / MCP Action</option>
            </select>
          </div>
          <textarea
            rows="3"
            bind:value={cmdTemplate}
            placeholder={cmdMode === "static" ? "Balasan teks statis (boleh pakai {sender} atau {args})" : "Instruksi ke RayBot AI (misal: Jalankan deploy via SSH server X atau cek saldo)"}
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
          />
          <div class="flex items-center justify-between">
            <label class="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
              <input type="checkbox" bind:checked={cmdOwnerOnly} class="accent-amber-500" />
              <span>Khusus Owner/Admin</span>
            </label>
            <button type="button" on:click={saveNewCommand} class="px-4 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 text-xs font-bold cursor-pointer">
              + Simpan Command
            </button>
          </div>
        </div>

        <div class="space-y-2">
          {#each commands as c (c.id)}
            <div class="p-3.5 rounded-xl bg-slate-900/75 border border-slate-800 flex items-center justify-between gap-3">
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="text-xs font-mono font-bold text-cyan-300">{c.trigger}</span>
                  <span class="px-1.5 py-0.5 rounded bg-slate-800 text-[10px] text-slate-300">{c.mode}</span>
                  {#if c.owner_only}
                    <span class="px-1.5 py-0.5 rounded bg-indigo-500/20 text-[10px] text-indigo-300">Owner Only</span>
                  {/if}
                </div>
                <div class="text-[11px] text-slate-400 truncate mt-0.5">{c.response_template}</div>
              </div>
              <div class="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  on:click={() => toggleCommandEnabled(c)}
                  class="px-2.5 py-1 rounded-lg text-[11px] font-bold cursor-pointer {c.enabled ? 'bg-emerald-500/20 text-emerald-300' : 'bg-slate-800 text-slate-400'}"
                >
                  {c.enabled ? "ON" : "OFF"}
                </button>
                <button type="button" on:click={() => deleteCommand(c.id)} class="p-1.5 rounded-lg hover:bg-rose-500/20 text-rose-400 cursor-pointer">
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</div>
