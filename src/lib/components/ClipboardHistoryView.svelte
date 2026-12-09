<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import {
    ClipboardList,
    Copy,
    ClipboardPaste,
    Trash2,
    Download,
    Upload,
    Search,
    Settings,
    Image as ImageIcon,
    FileText,
    Film,
    X,
    Plus,
    Users,
    Cloud,
    RefreshCw,
    UserPlus,
    Pin,
    Pencil,
  } from "lucide-svelte";
  import { appSettings, networkInfo, authModalOpen } from "../stores/state";
  import { raydropApi, type ClipboardHistoryItem } from "../utils/tauri-ipc";
  import SnippingEditorModal from "./SnippingEditorModal.svelte";
  import {
    cpeWorkspaces,
    cpeActiveWorkspaceId,
    cpeItemsByWorkspace,
    cpeEditorItem,
    cpeAutoSync,
    cpeStoreTextToServer,
    cpeLastUpdate,
    cpeSyncStatus,
    cpeAutoSaveState,
    cpeToast,
    cpePendingQueueCount,
    initClipboardEverywhere,
    destroyClipboardEverywhere,
    refreshWorkspaces,
    flushOutbox,
    syncUnsyncedTextToServer,
    switchWorkspace,
    createWorkspace,
    deleteWorkspace,
    inviteWorkspaceMember,
    removeWorkspaceMember,
    addTextItem,
    addFileFromPath,
    addFileFromBrowserFile,
    pasteFromOsClipboard,
    copyItemToOsClipboard,
    downloadItemToDownloads,
    deleteItem,
    type CpeItem,
    type CpeItemKind,
  } from "../stores/clipboard_everywhere";

  export let active = false;

  let viewMode: "everywhere" | "local" = "everywhere";
  let searchQuery = "";
  let draftText = "";
  let editingTextId: string | undefined = undefined;
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  let dragOver = false;

  // Modals
  let galleryKind: "image" | "file" | "video" | null = null;
  let gallerySearch = "";
  let manageWsOpen = false;
  let newWsName = "";
  let inviteEmail = "";
  let wsBusy = false;
  let wsError = "";

  // Local Win+V fallback state
  let localItems: ClipboardHistoryItem[] = [];
  let localFilter: "all" | "text" | "image" | "pinned" = "all";
  let localSearch = "";
  let editingLocalItem: ClipboardHistoryItem | null = null;
  let savingEdited = false;

  $: activeWorkspace =
    $cpeWorkspaces.find((w) => w.id === $cpeActiveWorkspaceId) || $cpeWorkspaces[0];

  $: workspaceItems = $cpeItemsByWorkspace[$cpeActiveWorkspaceId] || [];

  $: filteredHistory = workspaceItems.filter((item) => {
    if (!searchQuery.trim()) return true;
    const q = searchQuery.toLowerCase();
    return (
      (item.title || "").toLowerCase().includes(q) ||
      (item.text || "").toLowerCase().includes(q) ||
      (item.file_name || "").toLowerCase().includes(q) ||
      (item.author_name || "").toLowerCase().includes(q)
    );
  });

  $: imageCount = workspaceItems.filter((i) => i.kind === "image").length;
  $: fileCount = workspaceItems.filter((i) => i.kind === "file").length;
  $: videoCount = workspaceItems.filter((i) => i.kind === "video").length;

  $: galleryItems = galleryKind
    ? workspaceItems.filter((item) => {
        if (item.kind !== galleryKind) return false;
        if (!gallerySearch.trim()) return true;
        const q = gallerySearch.toLowerCase();
        return (
          (item.title || "").toLowerCase().includes(q) ||
          (item.file_name || "").toLowerCase().includes(q) ||
          (item.author_name || "").toLowerCase().includes(q)
        );
      })
    : [];

  // Sync editor textarea when cpeEditorItem changes externally
  $: if ($cpeEditorItem && $cpeEditorItem.kind === "text") {
    if (editingTextId !== $cpeEditorItem.id) {
      editingTextId = $cpeEditorItem.id;
      draftText = $cpeEditorItem.text || "";
    }
  } else if (!$cpeEditorItem) {
    if (editingTextId !== undefined) {
      editingTextId = undefined;
      draftText = "";
    }
  }

  $: if (active && viewMode === "local") {
    loadLocalHistory();
  }

  onMount(() => {
    initClipboardEverywhere();
    loadLocalHistory();
  });

  onDestroy(() => {
    if (saveTimer) clearTimeout(saveTimer);
    destroyClipboardEverywhere();
  });

  function handleDraftInput() {
    if (saveTimer) clearTimeout(saveTimer);
    cpeAutoSaveState.set("saving");
    saveTimer = setTimeout(async () => {
      const trimmed = draftText;
      if (!trimmed.trim()) {
        cpeAutoSaveState.set("idle");
        return;
      }
      const saved = await addTextItem(trimmed, editingTextId);
      if (saved) {
        editingTextId = saved.id;
      }
      cpeAutoSaveState.set("saved");
      setTimeout(() => {
        if ($cpeAutoSaveState === "saved") cpeAutoSaveState.set("idle");
      }, 1500);
    }, 650);
  }

  function handleClearEditor() {
    if (saveTimer) clearTimeout(saveTimer);
    cpeEditorItem.set(null);
    editingTextId = undefined;
    draftText = "";
    cpeAutoSaveState.set("idle");
  }

  async function handleChooseFile() {
    const selected = await openDialog({
      multiple: true,
      title: "Select file, image, or video to sync",
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    for (const p of paths) {
      if (typeof p === "string") {
        await addFileFromPath(p);
      }
    }
  }

  async function handleDrop(e: DragEvent) {
    e.preventDefault();
    dragOver = false;
    const files = e.dataTransfer?.files;
    if (files && files.length > 0) {
      for (let i = 0; i < files.length; i++) {
        await addFileFromBrowserFile(files[i]);
      }
      return;
    }
    const text = e.dataTransfer?.getData("text/plain");
    if (text && text.trim()) {
      await addTextItem(text);
    }
  }

  async function handleEditorPaste(e: ClipboardEvent) {
    const items = e.clipboardData?.items;
    if (items) {
      for (let i = 0; i < items.length; i++) {
        const it = items[i];
        if (it.kind === "file") {
          const file = it.getAsFile();
          if (file) {
            e.preventDefault();
            await addFileFromBrowserFile(file);
            return;
          }
        }
      }
    }
  }

  function selectHistoryItem(item: CpeItem) {
    cpeEditorItem.set(item);
    if (item.kind === "text") {
      editingTextId = item.id;
      draftText = item.text || "";
    } else {
      editingTextId = undefined;
    }
  }

  async function handleCreateWorkspace() {
    if (!newWsName.trim()) return;
    wsBusy = true;
    wsError = "";
    try {
      await createWorkspace(newWsName);
      newWsName = "";
    } catch (err: any) {
      wsError = err?.message || "Failed to create workspace";
    } finally {
      wsBusy = false;
    }
  }

  async function handleInviteMember() {
    if (!activeWorkspace || !inviteEmail.trim()) return;
    wsBusy = true;
    wsError = "";
    try {
      await inviteWorkspaceMember(activeWorkspace.id, inviteEmail);
      inviteEmail = "";
    } catch (err: any) {
      wsError = err?.message || "Failed to invite user";
    } finally {
      wsBusy = false;
    }
  }

  async function handleRemoveMember(memberUserId: string) {
    if (!activeWorkspace) return;
    wsBusy = true;
    wsError = "";
    try {
      await removeWorkspaceMember(activeWorkspace.id, memberUserId);
    } catch (err: any) {
      wsError = err?.message || "Failed to remove member";
    } finally {
      wsBusy = false;
    }
  }

  async function handleDeleteWorkspace() {
    if (!activeWorkspace || activeWorkspace.is_personal) return;
    wsBusy = true;
    wsError = "";
    try {
      await deleteWorkspace(activeWorkspace.id);
      manageWsOpen = false;
    } catch (err: any) {
      wsError = err?.message || "Failed to delete workspace";
    } finally {
      wsBusy = false;
    }
  }

  function formatTime(ms: number | null): string {
    if (!ms) return "—";
    try {
      return new Date(ms).toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
      });
    } catch {
      return "—";
    }
  }

  function formatDateShort(ms: number): string {
    try {
      const d = new Date(ms);
      return `${d.toLocaleDateString()} • ${d.toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
      })}`;
    } catch {
      return "";
    }
  }

  function formatBytes(bytes?: number): string {
    if (!bytes) return "";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function fileExt(name?: string): string {
    if (!name) return "FILE";
    const parts = name.split(".");
    return parts.length > 1 ? parts.pop()!.toUpperCase() : "FILE";
  }

  // Local Win+V functions
  async function loadLocalHistory() {
    try {
      localItems = await raydropApi.getClipboardHistory();
    } catch {}
  }

  async function handleCopyLocal(item: ClipboardHistoryItem) {
    try {
      await raydropApi.copyHistoryItem(item.id);
    } catch {}
  }

  async function handleTogglePinLocal(item: ClipboardHistoryItem) {
    try {
      await raydropApi.togglePinClipboardItem(item.id);
      await loadLocalHistory();
    } catch {}
  }

  async function handleDeleteLocal(item: ClipboardHistoryItem) {
    try {
      await raydropApi.deleteClipboardHistoryItem(item.id);
      localItems = localItems.filter((i) => i.id !== item.id);
    } catch {}
  }

  async function handleSaveEditedImage(
    e: CustomEvent<{ dataUrl: string; copyToClipboard: boolean }>
  ) {
    if (!editingLocalItem) return;
    savingEdited = true;
    try {
      await invoke("update_clipboard_history_image", {
        id: editingLocalItem.id,
        dataUrl: e.detail.dataUrl,
        copyToClipboard: e.detail.copyToClipboard,
      });
      await loadLocalHistory();
      editingLocalItem = null;
    } finally {
      savingEdited = false;
    }
  }

  $: filteredLocalItems = localItems.filter((item) => {
    if (localFilter === "text" && item.content_type !== "text") return false;
    if (localFilter === "image" && item.content_type !== "image") return false;
    if (localFilter === "pinned" && !item.pinned) return false;
    if (localSearch.trim()) {
      const q = localSearch.toLowerCase();
      if (item.content_type === "image") return "image snapshot".includes(q);
      return item.content.toLowerCase().includes(q);
    }
    return true;
  });
</script>

<div class="h-full w-full flex flex-col gap-3 overflow-hidden relative">
  {#if $cpeToast}
    <div
      class="fixed bottom-5 right-5 z-50 px-4 py-2.5 rounded-xl bg-slate-900/95 border border-cyan-500/40 text-xs font-semibold text-cyan-200 shadow-2xl"
    >
      {$cpeToast}
    </div>
  {/if}

  {#if viewMode === "everywhere"}
    <!-- Top Workspace & Sync Bar -->
    <div
      class="bg-slate-900/85 border border-slate-800/90 rounded-2xl px-4 py-3 flex flex-col gap-2.5 shrink-0"
    >
      <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex items-center gap-3 flex-wrap">
          <span class="inline-flex items-center gap-1.5 font-semibold">
            <span
              class="w-2 h-2 rounded-full {$networkInfo.signalingConnected
                ? 'bg-emerald-400 animate-pulse'
                : 'bg-amber-400'}"
            ></span>
            <span
              class={$networkInfo.signalingConnected ? "text-emerald-300" : "text-amber-300"}
            >
              {$networkInfo.signalingConnected ? "Realtime Connected" : "Local Mode"}
            </span>
          </span>
          <span class="text-slate-600">|</span>
          <span class="text-slate-400">
            Last update: <span class="text-slate-200 font-mono">{formatTime($cpeLastUpdate)}</span>
          </span>
          {#if $cpePendingQueueCount > 0}
            <button
              type="button"
              on:click={() => flushOutbox()}
              class="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/40 text-amber-300 text-[10px] font-semibold cursor-pointer"
              title="Items queued while other workspace devices are offline — auto-syncs when they come online"
            >
              Queued: {$cpePendingQueueCount}
            </button>
          {/if}
        </div>

        <div class="flex items-center gap-2 flex-wrap">
          <!-- Auto-sync toggle -->
          <button
            type="button"
            on:click={() => cpeAutoSync.update((v) => !v)}
            class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11px] font-semibold transition-all cursor-pointer {$cpeAutoSync
              ? 'bg-emerald-500/15 border-emerald-500/40 text-emerald-300'
              : 'bg-slate-800 border-slate-700 text-slate-400'}"
            title="Auto-sync OS clipboard changes across your workspace devices"
          >
            <RefreshCw class="w-3 h-3 {$cpeAutoSync ? 'animate-spin' : ''}" style="animation-duration: 6s;" />
            Auto-Sync: {$cpeAutoSync ? "ON" : "OFF"}
          </button>

          <!-- Store Text to Raydrop Server toggle (default OFF) -->
          <button
            type="button"
            on:click={() => {
              if (!$appSettings.auth_token) {
                authModalOpen.set(true);
                return;
              }
              cpeStoreTextToServer.update((v) => {
                const next = !v;
                if (next) {
                  setTimeout(() => syncUnsyncedTextToServer(), 50);
                }
                return next;
              });
            }}
            class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11px] font-semibold transition-all cursor-pointer {$cpeStoreTextToServer
              ? 'bg-blue-500/20 border-blue-500/50 text-blue-300'
              : 'bg-slate-800 border-slate-700 text-slate-400'}"
            title="Optionally store text snippets in Raydrop online database so you can recover text history if a device is lost (default OFF)"
          >
            <Cloud class="w-3 h-3" />
            Store Text to Server: {$cpeStoreTextToServer ? "ON" : "OFF"}
          </button>

          <button
            type="button"
            on:click={() => (viewMode = "local")}
            class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-300 text-[11px] font-semibold cursor-pointer"
          >
            <ClipboardList class="w-3 h-3" />
            Win+V Local
          </button>
        </div>
      </div>

      <!-- Workspace Selector Row -->
      <div class="flex flex-wrap items-center gap-2.5 pt-1 border-t border-slate-800/80">
        <span class="text-[10px] font-bold tracking-wider uppercase text-slate-400 shrink-0">
          ACTIVE WORKSPACE
        </span>
        <select
          value={$cpeActiveWorkspaceId}
          on:change={(e) => switchWorkspace(e.currentTarget.value)}
          class="flex-1 min-w-[200px] bg-slate-950/90 border border-slate-700/80 rounded-xl px-3 py-1.5 text-xs font-medium text-slate-100 focus:outline-none focus:border-blue-500"
        >
          {#each $cpeWorkspaces as ws (ws.id)}
            <option value={ws.id}>
              {ws.name} {ws.is_personal ? "(Private)" : `(${ws.members?.length || 1} members)`}
            </option>
          {/each}
        </select>
        <button
          type="button"
          on:click={() => {
            wsError = "";
            manageWsOpen = true;
            refreshWorkspaces();
          }}
          class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold transition-all cursor-pointer shrink-0"
        >
          <Settings class="w-3.5 h-3.5 text-slate-400" />
          Manage workspace
        </button>
      </div>
    </div>

    <!-- Main 2-Column Content -->
    <div class="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-3 overflow-hidden">
      <!-- Left: Live Editor -->
      <div
        role="region"
        aria-label="Live Clipboard Editor"
        on:dragover|preventDefault={() => (dragOver = true)}
        on:dragleave={() => (dragOver = false)}
        on:drop={handleDrop}
        class="lg:col-span-7 bg-slate-900/85 border rounded-2xl p-4 flex flex-col gap-3 min-h-0 overflow-hidden transition-colors {dragOver
          ? 'border-blue-400 bg-blue-950/20'
          : 'border-slate-800/90'}"
      >
        <!-- Live Editor Header -->
        <div class="flex flex-wrap items-center justify-between gap-2 shrink-0">
          <div class="flex items-center gap-2">
            <FileText class="w-4 h-4 text-slate-300" />
            <h2 class="text-sm font-bold text-white">Live Editor</h2>
          </div>

          <div class="flex flex-wrap items-center gap-1.5">
            {#if $cpeEditorItem}
              <button
                type="button"
                on:click={() => $cpeEditorItem && copyItemToOsClipboard($cpeEditorItem)}
                class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
              >
                <Copy class="w-3.5 h-3.5" />
                {$cpeEditorItem.kind === "image" ? "Copy Image" : "Copy"}
              </button>
            {:else if draftText.trim()}
              <button
                type="button"
                on:click={() => addTextItem(draftText, editingTextId)}
                class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
              >
                <Copy class="w-3.5 h-3.5" />
                Copy
              </button>
            {/if}

            <button
              type="button"
              on:click={pasteFromOsClipboard}
              class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
            >
              <ClipboardPaste class="w-3.5 h-3.5" />
              Paste
            </button>

            <button
              type="button"
              on:click={handleChooseFile}
              class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
            >
              <Upload class="w-3.5 h-3.5" />
              Choose File
            </button>

            <button
              type="button"
              on:click={handleClearEditor}
              class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-rose-500/20 border border-slate-700 hover:border-rose-500/40 text-slate-300 hover:text-rose-300 text-xs font-semibold cursor-pointer"
            >
              <Trash2 class="w-3.5 h-3.5" />
              Clear
            </button>

            <span
              class="px-2.5 py-1 rounded-full text-[11px] font-bold bg-white text-slate-900 shrink-0"
            >
              {$cpeAutoSaveState === "saving"
                ? "Saving..."
                : $cpeAutoSaveState === "saved"
                ? "Saved"
                : "Auto-save"}
            </span>
          </div>
        </div>

        <!-- Live Editor Body -->
        <div
          class="flex-1 min-h-0 rounded-xl bg-slate-950/80 border border-slate-800/80 p-3 flex flex-col overflow-auto"
        >
          {#if $cpeEditorItem && $cpeEditorItem.kind === "image" && $cpeEditorItem.local_path}
            <div class="flex-1 flex flex-col items-center justify-center gap-3 min-h-0">
              <img
                src={convertFileSrc($cpeEditorItem.local_path)}
                alt={$cpeEditorItem.file_name || "Clipboard image"}
                class="max-h-[340px] w-auto object-contain rounded-xl border border-slate-800 shadow-lg"
              />
              <p class="text-[11px] text-slate-400 text-center">
                Image detected ({$cpeEditorItem.file_name || "image"} • {formatBytes(
                  $cpeEditorItem.size_bytes
                )}). Use Paste to replace or Clear to reset.
              </p>
              <button
                type="button"
                on:click={() => $cpeEditorItem && downloadItemToDownloads($cpeEditorItem)}
                class="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold shadow-lg cursor-pointer"
              >
                <Download class="w-4 h-4" />
                Download Image
              </button>
            </div>
          {:else if $cpeEditorItem && $cpeEditorItem.kind === "video" && $cpeEditorItem.local_path}
            <div class="flex-1 flex flex-col items-center justify-center gap-3 min-h-0">
              <!-- svelte-ignore a11y-media-has-caption -->
              <video
                src={convertFileSrc($cpeEditorItem.local_path)}
                controls
                class="max-h-[340px] w-full rounded-xl border border-slate-800 bg-black"
              ></video>
              <p class="text-[11px] text-slate-400">
                {$cpeEditorItem.file_name || "Video"} • {formatBytes($cpeEditorItem.size_bytes)}
              </p>
              <button
                type="button"
                on:click={() => $cpeEditorItem && downloadItemToDownloads($cpeEditorItem)}
                class="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold shadow-lg cursor-pointer"
              >
                <Download class="w-4 h-4" />
                Download Video
              </button>
            </div>
          {:else if $cpeEditorItem && $cpeEditorItem.kind === "file"}
            <div class="flex-1 flex flex-col items-center justify-center gap-3 p-6 text-center">
              <div
                class="w-16 h-16 rounded-2xl bg-blue-500/15 border border-blue-500/30 flex items-center justify-center text-blue-400"
              >
                <FileText class="w-8 h-8" />
              </div>
              <div>
                <p class="text-sm font-bold text-white">
                  {$cpeEditorItem.file_name || $cpeEditorItem.title}
                </p>
                <p class="text-xs text-slate-400 mt-1">
                  {fileExt($cpeEditorItem.file_name)} • {formatBytes($cpeEditorItem.size_bytes)}
                </p>
              </div>
              <div class="flex items-center gap-2 mt-2">
                <button
                  type="button"
                  on:click={() => $cpeEditorItem && copyItemToOsClipboard($cpeEditorItem)}
                  class="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
                >
                  <Copy class="w-3.5 h-3.5" />
                  Copy File
                </button>
                <button
                  type="button"
                  on:click={() => $cpeEditorItem && downloadItemToDownloads($cpeEditorItem)}
                  class="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold cursor-pointer"
                >
                  <Download class="w-3.5 h-3.5" />
                  Download File
                </button>
              </div>
            </div>
          {:else}
            <textarea
              bind:value={draftText}
              on:input={handleDraftInput}
              on:paste={handleEditorPaste}
              placeholder="Type, paste (Ctrl+V), or drag & drop text, image, video, or any file here — synced across your workspace devices in real time..."
              class="flex-1 w-full bg-transparent text-sm text-slate-100 placeholder-slate-500 resize-none focus:outline-none leading-relaxed font-mono"
            ></textarea>
          {/if}
        </div>
      </div>

      <!-- Right: History + Gallery Launchers -->
      <div
        class="lg:col-span-5 bg-slate-900/85 border border-slate-800/90 rounded-2xl p-4 flex flex-col gap-3 min-h-0 overflow-hidden"
      >
        <!-- Top 3 Gallery Icon Buttons (Popup Modals, NOT direct filters) -->
        <div class="flex items-center justify-between gap-2 shrink-0">
          <div class="flex items-center gap-2">
            <button
              type="button"
              on:click={() => {
                gallerySearch = "";
                galleryKind = "image";
              }}
              class="relative w-10 h-10 rounded-xl bg-slate-800/90 hover:bg-blue-600/25 border border-slate-700 hover:border-blue-500/50 flex items-center justify-center text-slate-200 transition-all cursor-pointer"
              title="Open Image Gallery"
            >
              <ImageIcon class="w-4 h-4 text-blue-300" />
              {#if imageCount > 0}
                <span
                  class="absolute -top-1.5 -right-1.5 min-w-[18px] h-[18px] px-1 rounded-full bg-blue-600 text-[10px] font-bold text-white flex items-center justify-center"
                >
                  {imageCount}
                </span>
              {/if}
            </button>

            <button
              type="button"
              on:click={() => {
                gallerySearch = "";
                galleryKind = "file";
              }}
              class="relative w-10 h-10 rounded-xl bg-slate-800/90 hover:bg-emerald-600/25 border border-slate-700 hover:border-emerald-500/50 flex items-center justify-center text-slate-200 transition-all cursor-pointer"
              title="Open File Gallery"
            >
              <FileText class="w-4 h-4 text-emerald-300" />
              {#if fileCount > 0}
                <span
                  class="absolute -top-1.5 -right-1.5 min-w-[18px] h-[18px] px-1 rounded-full bg-emerald-600 text-[10px] font-bold text-white flex items-center justify-center"
                >
                  {fileCount}
                </span>
              {/if}
            </button>

            <button
              type="button"
              on:click={() => {
                gallerySearch = "";
                galleryKind = "video";
              }}
              class="relative w-10 h-10 rounded-xl bg-slate-800/90 hover:bg-purple-600/25 border border-slate-700 hover:border-purple-500/50 flex items-center justify-center text-slate-200 transition-all cursor-pointer"
              title="Open Video Gallery"
            >
              <Film class="w-4 h-4 text-purple-300" />
              {#if videoCount > 0}
                <span
                  class="absolute -top-1.5 -right-1.5 min-w-[18px] h-[18px] px-1 rounded-full bg-purple-600 text-[10px] font-bold text-white flex items-center justify-center"
                >
                  {videoCount}
                </span>
              {/if}
            </button>
          </div>

          <span class="text-[11px] text-slate-500 font-mono">
            {workspaceItems.length} items
          </span>
        </div>

        <!-- Search input -->
        <div class="relative shrink-0">
          <Search class="w-4 h-4 text-slate-400 absolute left-3 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            bind:value={searchQuery}
            placeholder="Search history..."
            class="w-full bg-slate-950/90 border border-slate-800 rounded-xl pl-9 pr-3 py-2 text-xs text-slate-100 placeholder-slate-500 focus:outline-none focus:border-blue-500"
          />
        </div>

        <!-- History List -->
        <div class="flex-1 min-h-0 overflow-y-auto space-y-2.5 pr-1">
          {#if filteredHistory.length === 0}
            <div class="h-full flex flex-col items-center justify-center text-center py-10 px-4">
              <p class="text-xs font-semibold text-slate-400">No clipboard items yet</p>
              <p class="text-[11px] text-slate-500 mt-1">
                Paste, type, or drop text, images, videos, or files in the Live Editor.
              </p>
            </div>
          {:else}
            {#each filteredHistory as item (item.id)}
              <div
                role="button"
                tabindex="0"
                on:click={() => selectHistoryItem(item)}
                on:keydown={(e) => e.key === "Enter" && selectHistoryItem(item)}
                class="group rounded-xl border p-3 transition-all cursor-pointer {$cpeEditorItem?.id ===
                item.id
                  ? 'bg-slate-800/90 border-blue-500/60'
                  : 'bg-slate-950/75 border-slate-800/90 hover:border-slate-700'}"
              >
                <div class="flex items-start justify-between gap-2">
                  <div class="min-w-0">
                    <h3 class="text-xs font-bold text-white truncate">{item.title}</h3>
                    <p class="text-[10px] text-slate-400 mt-0.5">
                      {formatDateShort(item.updated_at)}
                    </p>
                  </div>
                  <div class="flex items-center gap-1 opacity-80 group-hover:opacity-100 shrink-0">
                    <button
                      type="button"
                      on:click|stopPropagation={() => copyItemToOsClipboard(item)}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-blue-600/30 text-slate-300 hover:text-blue-200 cursor-pointer"
                      title="Copy"
                    >
                      <Copy class="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      on:click|stopPropagation={() => downloadItemToDownloads(item)}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-emerald-600/30 text-slate-300 hover:text-emerald-200 cursor-pointer"
                      title="Download"
                    >
                      <Download class="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      on:click|stopPropagation={() => deleteItem(item.workspace_id, item.id)}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-600/30 text-slate-300 hover:text-rose-200 cursor-pointer"
                      title="Delete"
                    >
                      <Trash2 class="w-3 h-3" />
                    </button>
                  </div>
                </div>

                <div class="mt-1.5 flex items-center gap-1.5 flex-wrap">
                  <span
                    class="px-2 py-0.5 rounded-md bg-slate-800 border border-slate-700 text-[10px] font-bold uppercase text-slate-300"
                  >
                    {item.author_name}
                  </span>
                  {#if item.synced_to_server}
                    <span
                      class="px-1.5 py-0.5 rounded-md bg-blue-500/15 border border-blue-500/30 text-[10px] font-semibold text-blue-300"
                    >
                      Cloud Text
                    </span>
                  {/if}
                </div>

                {#if item.kind === "image" && item.local_path}
                  <div class="mt-2 rounded-lg overflow-hidden border border-slate-800 bg-slate-900">
                    <img
                      src={convertFileSrc(item.local_path)}
                      alt={item.file_name || "img"}
                      class="w-full h-28 object-cover"
                    />
                    <div
                      class="px-2 py-1 text-[10px] text-slate-300 bg-slate-900/90 truncate flex items-center gap-1"
                    >
                      <ImageIcon class="w-3 h-3 text-blue-400 shrink-0" />
                      <span class="truncate">{item.file_name || "image"}</span>
                    </div>
                  </div>
                {:else if item.kind === "video"}
                  <div
                    class="mt-2 px-2.5 py-2 rounded-lg bg-slate-900 border border-slate-800 flex items-center gap-2 text-xs text-purple-300"
                  >
                    <Film class="w-4 h-4 shrink-0" />
                    <span class="truncate">{item.file_name || "Video clip"}</span>
                  </div>
                {:else if item.kind === "file"}
                  <div
                    class="mt-2 px-2.5 py-2 rounded-lg bg-slate-900 border border-slate-800 flex items-center gap-2 text-xs text-emerald-300"
                  >
                    <FileText class="w-4 h-4 shrink-0" />
                    <span class="truncate">{item.file_name || "File"}</span>
                  </div>
                {:else if item.text}
                  <p class="mt-2 text-xs text-slate-300 line-clamp-2 font-mono break-all">
                    {item.text}
                  </p>
                {/if}

                {#if item.kind !== "text"}
                  <div class="mt-2 flex items-center gap-1.5">
                    <span
                      class="px-2 py-0.5 rounded-md bg-slate-800 text-[10px] font-semibold text-slate-300"
                    >
                      {fileExt(item.file_name)}
                    </span>
                    {#if item.size_bytes}
                      <span
                        class="px-2 py-0.5 rounded-md bg-slate-800 text-[10px] font-semibold text-slate-400"
                      >
                        {formatBytes(item.size_bytes)}
                      </span>
                    {/if}
                  </div>
                {/if}
              </div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  {:else}
    <!-- Local Win+V History View -->
    <div
      class="bg-slate-900/80 border border-slate-800/80 rounded-2xl p-4 flex items-center justify-between gap-3 shrink-0"
    >
      <div class="flex items-center gap-2.5">
        <ClipboardList class="w-5 h-5 text-cyan-400" />
        <div>
          <h2 class="text-sm font-bold text-white">Local Copy History (Win+V)</h2>
          <p class="text-[11px] text-slate-400">Local OS clipboard snapshots stored on this device</p>
        </div>
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          on:click={() => (viewMode = "everywhere")}
          class="px-3 py-1.5 rounded-xl bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold cursor-pointer"
        >
          Back to Copy Paste Everywhere
        </button>
      </div>
    </div>

    <div class="flex items-center gap-2 shrink-0">
      <input
        type="text"
        bind:value={localSearch}
        placeholder="Search local history..."
        class="flex-1 bg-slate-900 border border-slate-800 rounded-xl px-3 py-2 text-xs text-slate-100"
      />
      {#each ["all", "text", "image", "pinned"] as tab}
        <button
          type="button"
          on:click={() => (localFilter = tab)}
          class="px-3 py-2 rounded-xl text-xs font-semibold capitalize cursor-pointer {localFilter ===
          tab
            ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
            : 'bg-slate-900 text-slate-400 border border-slate-800'}"
        >
          {tab}
        </button>
      {/each}
    </div>

    <div class="flex-1 min-h-0 overflow-y-auto grid grid-cols-1 md:grid-cols-2 gap-3 pr-1">
      {#each filteredLocalItems as item (item.id)}
        <div
          class="bg-slate-900/85 border border-slate-800 rounded-xl p-3 flex flex-col justify-between gap-2"
        >
          {#if item.content_type === "image"}
            <img
              src={item.content}
              alt="Clipboard snapshot"
              class="w-full h-36 object-contain rounded-lg bg-slate-950"
            />
          {:else}
            <p class="text-xs text-slate-200 font-mono line-clamp-4 break-all">{item.content}</p>
          {/if}
          <div class="flex items-center justify-between pt-2 border-t border-slate-800/80">
            <span class="text-[10px] text-slate-500">{item.content_type}</span>
            <div class="flex items-center gap-1.5">
              {#if item.content_type === "image"}
                <button
                  type="button"
                  on:click={() => (editingLocalItem = item)}
                  class="p-1.5 rounded-lg bg-slate-800 text-slate-300 hover:text-cyan-300 cursor-pointer"
                >
                  <Pencil class="w-3.5 h-3.5" />
                </button>
              {/if}
              <button
                type="button"
                on:click={() => handleTogglePinLocal(item)}
                class="p-1.5 rounded-lg bg-slate-800 cursor-pointer {item.pinned
                  ? 'text-amber-400'
                  : 'text-slate-400'}"
              >
                <Pin class="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                on:click={() => handleCopyLocal(item)}
                class="p-1.5 rounded-lg bg-slate-800 text-slate-300 hover:text-white cursor-pointer"
              >
                <Copy class="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                on:click={() => handleDeleteLocal(item)}
                class="p-1.5 rounded-lg bg-slate-800 text-slate-400 hover:text-rose-400 cursor-pointer"
              >
                <Trash2 class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<!-- Full Gallery Popup Modal (Image / File / Video) -->
{#if galleryKind}
  <div
    class="fixed inset-0 z-50 bg-slate-950/85 backdrop-blur-md flex items-center justify-center p-4 sm:p-6"
  >
    <div
      class="w-full max-w-5xl max-h-[88vh] bg-slate-900 border border-slate-700/80 rounded-2xl shadow-2xl flex flex-col overflow-hidden"
    >
      <div
        class="px-5 py-4 border-b border-slate-800 flex flex-wrap items-center justify-between gap-3 shrink-0"
      >
        <div class="flex items-center gap-2.5">
          {#if galleryKind === "image"}
            <ImageIcon class="w-5 h-5 text-blue-400" />
            <h3 class="text-base font-bold text-white">Image Gallery</h3>
          {:else if galleryKind === "video"}
            <Film class="w-5 h-5 text-purple-400" />
            <h3 class="text-base font-bold text-white">Video Gallery</h3>
          {:else}
            <FileText class="w-5 h-5 text-emerald-400" />
            <h3 class="text-base font-bold text-white">File Gallery</h3>
          {/if}
          <span
            class="px-2 py-0.5 rounded-full bg-slate-800 text-xs font-semibold text-slate-300"
          >
            {galleryItems.length}
          </span>
        </div>

        <div class="flex items-center gap-2">
          <div class="relative">
            <Search class="w-3.5 h-3.5 text-slate-400 absolute left-3 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              bind:value={gallerySearch}
              placeholder="Search gallery..."
              class="bg-slate-950 border border-slate-800 rounded-xl pl-8 pr-3 py-1.5 text-xs text-slate-100 focus:outline-none focus:border-blue-500"
            />
          </div>
          <button
            type="button"
            on:click={() => (galleryKind = null)}
            class="p-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-300 hover:text-white cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>
      </div>

      <div class="flex-1 overflow-y-auto p-5">
        {#if galleryItems.length === 0}
          <div class="py-20 text-center text-slate-400 text-sm">
            No {galleryKind} items in this workspace yet.
          </div>
        {:else}
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
            {#each galleryItems as item (item.id)}
              <div
                class="bg-slate-950/90 border border-slate-800 rounded-2xl overflow-hidden flex flex-col"
              >
                {#if item.kind === "image" && item.local_path}
                  <button
                    type="button"
                    on:click={() => {
                      selectHistoryItem(item);
                      galleryKind = null;
                    }}
                    class="block w-full bg-slate-900 overflow-hidden cursor-pointer"
                  >
                    <img
                      src={convertFileSrc(item.local_path)}
                      alt={item.file_name || "image"}
                      class="w-full h-48 object-cover hover:scale-105 transition-transform duration-200"
                    />
                  </button>
                {:else if item.kind === "video" && item.local_path}
                  <!-- svelte-ignore a11y-media-has-caption -->
                  <video
                    src={convertFileSrc(item.local_path)}
                    controls
                    class="w-full h-48 bg-black object-contain"
                  ></video>
                {:else}
                  <div class="h-36 bg-slate-900/80 flex flex-col items-center justify-center gap-2 p-4">
                    <FileText class="w-10 h-10 text-emerald-400" />
                    <span
                      class="px-2 py-0.5 rounded bg-slate-800 text-[10px] font-bold text-slate-300"
                    >
                      {fileExt(item.file_name)}
                    </span>
                  </div>
                {/if}

                <div class="p-3.5 flex-1 flex flex-col justify-between gap-3">
                  <div>
                    <p class="text-xs font-bold text-white truncate" title={item.file_name}>
                      {item.file_name || item.title}
                    </p>
                    <p class="text-[11px] text-slate-400 mt-0.5">
                      {item.author_name} • {formatBytes(item.size_bytes)} • {formatDateShort(
                        item.updated_at
                      )}
                    </p>
                  </div>

                  <div class="flex items-center gap-2">
                    <button
                      type="button"
                      on:click={() => copyItemToOsClipboard(item)}
                      class="flex-1 inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
                    >
                      <Copy class="w-3.5 h-3.5" />
                      Copy
                    </button>
                    <button
                      type="button"
                      on:click={() => downloadItemToDownloads(item)}
                      class="flex-1 inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold cursor-pointer"
                    >
                      <Download class="w-3.5 h-3.5" />
                      Download
                    </button>
                    <button
                      type="button"
                      on:click={() => deleteItem(item.workspace_id, item.id)}
                      class="p-1.5 rounded-xl bg-slate-800 hover:bg-rose-600/30 border border-slate-700 hover:border-rose-500/40 text-slate-300 hover:text-rose-200 cursor-pointer"
                      title="Delete"
                    >
                      <Trash2 class="w-4 h-4" />
                    </button>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<!-- Manage Workspace Modal -->
{#if manageWsOpen}
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
  >
    <div
      class="w-full max-w-lg bg-slate-900 border border-slate-700/80 rounded-2xl shadow-2xl p-5 flex flex-col gap-4 max-h-[85vh] overflow-y-auto"
    >
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Users class="w-5 h-5 text-blue-400" />
          <h3 class="text-base font-bold text-white">Manage Workspaces</h3>
        </div>
        <button
          type="button"
          on:click={() => (manageWsOpen = false)}
          class="p-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      {#if !$appSettings.auth_token}
        <div class="p-4 rounded-xl bg-amber-500/10 border border-amber-500/30 text-xs text-amber-200">
          Login to Raydrop Cloud to create shared workspaces, invite other users, and optionally back
          up text snippets to the server.
          <button
            type="button"
            on:click={() => {
              manageWsOpen = false;
              authModalOpen.set(true);
            }}
            class="mt-2 block px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 text-white font-semibold cursor-pointer"
          >
            Login / Sign Up
          </button>
        </div>
      {:else}
        {#if wsError}
          <div class="p-2.5 rounded-xl bg-rose-500/15 border border-rose-500/40 text-xs text-rose-200">
            {wsError}
          </div>
        {/if}

        <!-- Create Workspace -->
        <div class="space-y-1.5">
          <label class="text-[11px] font-semibold uppercase tracking-wider text-slate-400">
            Create New Workspace
          </label>
          <div class="flex gap-2">
            <input
              type="text"
              bind:value={newWsName}
              placeholder="e.g. Design Team Clipboard"
              class="flex-1 bg-slate-950 border border-slate-800 rounded-xl px-3 py-2 text-xs text-white focus:outline-none focus:border-blue-500"
            />
            <button
              type="button"
              disabled={wsBusy || !newWsName.trim()}
              on:click={handleCreateWorkspace}
              class="inline-flex items-center gap-1 px-3.5 py-2 rounded-xl bg-blue-600 hover:bg-blue-500 disabled:opacity-40 text-white text-xs font-semibold cursor-pointer"
            >
              <Plus class="w-3.5 h-3.5" />
              Create
            </button>
          </div>
        </div>

        {#if activeWorkspace}
          <div class="border-t border-slate-800 pt-3 space-y-3">
            <div class="flex items-center justify-between">
              <div>
                <h4 class="text-xs font-bold text-white">{activeWorkspace.name}</h4>
                <p class="text-[11px] text-slate-400">
                  {activeWorkspace.is_personal
                    ? "Private workspace (syncs across your own devices)"
                    : "Shared workspace (syncs across all member devices)"}
                </p>
              </div>
              {#if !activeWorkspace.is_personal && activeWorkspace.owner_user_id === $appSettings.user_id}
                <button
                  type="button"
                  disabled={wsBusy}
                  on:click={handleDeleteWorkspace}
                  class="px-2.5 py-1 rounded-lg bg-rose-500/15 hover:bg-rose-500/30 border border-rose-500/30 text-rose-300 text-[11px] font-semibold cursor-pointer"
                >
                  Delete Workspace
                </button>
              {/if}
            </div>

            {#if !activeWorkspace.is_personal}
              <div class="flex gap-2">
                <input
                  type="email"
                  bind:value={inviteEmail}
                  placeholder="Invite user by Raydrop email..."
                  class="flex-1 bg-slate-950 border border-slate-800 rounded-xl px-3 py-2 text-xs text-white focus:outline-none focus:border-blue-500"
                />
                <button
                  type="button"
                  disabled={wsBusy || !inviteEmail.trim()}
                  on:click={handleInviteMember}
                  class="inline-flex items-center gap-1 px-3 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 disabled:opacity-40 text-white text-xs font-semibold cursor-pointer"
                >
                  <UserPlus class="w-3.5 h-3.5" />
                  Invite
                </button>
              </div>
            {/if}

            <div class="space-y-1.5">
              <p class="text-[11px] font-semibold uppercase tracking-wider text-slate-400">
                Members ({activeWorkspace.members?.length || 1})
              </p>
              <div class="space-y-1.5">
                {#each activeWorkspace.members || [] as member (member.user_id)}
                  <div
                    class="flex items-center justify-between px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs"
                  >
                    <div>
                      <p class="font-semibold text-white">
                        {member.name || member.email}
                        <span class="text-[10px] text-slate-400 ml-1">({member.role})</span>
                      </p>
                      <p class="text-[10px] text-slate-500">
                        {member.email} • {member.online_device_ids?.length || 0} device(s) online
                      </p>
                    </div>
                    {#if !activeWorkspace.is_personal && activeWorkspace.owner_user_id === $appSettings.user_id && member.user_id !== activeWorkspace.owner_user_id}
                      <button
                        type="button"
                        disabled={wsBusy}
                        on:click={() => handleRemoveMember(member.user_id)}
                        class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                        title="Remove member"
                      >
                        <Trash2 class="w-3.5 h-3.5" />
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>
            </div>
          </div>
        {/if}
      {/if}
    </div>
  </div>
{/if}

{#if editingLocalItem}
  <SnippingEditorModal
    dataUrl={editingLocalItem.content}
    saving={savingEdited}
    on:close={() => (editingLocalItem = null)}
    on:save={handleSaveEditedImage}
  />
{/if}
