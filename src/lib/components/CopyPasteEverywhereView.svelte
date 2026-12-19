<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { Editor } from "@tiptap/core";
  import StarterKit from "@tiptap/starter-kit";
  import Underline from "@tiptap/extension-underline";
  import Link from "@tiptap/extension-link";
  import TextAlign from "@tiptap/extension-text-align";
  import Highlight from "@tiptap/extension-highlight";
  import Placeholder from "@tiptap/extension-placeholder";
  import TaskList from "@tiptap/extension-task-list";
  import TaskItem from "@tiptap/extension-task-item";
  import {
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
    Bold,
    Italic,
    Underline as UnderlineIcon,
    Strikethrough,
    Highlighter,
    Code,
    List,
    ListOrdered,
    CheckSquare,
    Quote,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Undo2,
    Redo2,
    RemoveFormatting,
    Heading1,
    Heading2,
    Share2,
  } from "lucide-svelte";
  import ClipboardShareModal from "./ClipboardShareModal.svelte";
  import {
    appSettings,
    networkInfo,
    authModalOpen,
    cpeDroppedFiles,
    isDraggingFiles,
    cliQueuedFiles,
  } from "../stores/state";
  import {
    cpeWorkspaces,
    cpeActiveWorkspaceId,
    cpeItemsByWorkspace,
    cpeEditorItem,
    cpeAutoSync,
    cpeStoreTextToServer,
    cpeLastUpdate,
    cpeAutoSaveState,
    cpeToast,
    cpePendingQueueCount,
    initClipboardEverywhere,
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
  } from "../stores/clipboard_everywhere";

  export let active = false;

  let searchQuery = "";
  let editingTextId: string | undefined = undefined;
  let editingTextUpdatedAt = 0;
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  let dragOver = false;
  let shareTextContent: string | null = null;

  function shareCpeItem(item: CpeItem) {
    if (item.kind === "text") {
      shareTextContent = item.text || item.title || "";
    } else if (item.local_path) {
      cliQueuedFiles.set([item.local_path]);
    }
  }

  // TipTap WYSIWYG state
  let editorEl: HTMLDivElement | null = null;
  let editor: Editor | null = null;
  let editorTick = 0; // force toolbar reactivity
  let suppressEditorUpdate = false;

  // Modals
  let galleryKind: "image" | "file" | "video" | null = null;
  let gallerySearch = "";
  let manageWsOpen = false;
  let newWsName = "";
  let inviteEmail = "";
  let wsBusy = false;
  let wsError = "";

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

  $: isTextMode = !$cpeEditorItem || $cpeEditorItem.kind === "text";

  // Handle native Tauri OS file drop forwarded from App.svelte
  $: if (active && $cpeDroppedFiles.length > 0) {
    const paths = [...$cpeDroppedFiles];
    cpeDroppedFiles.set([]);
    (async () => {
      for (const p of paths) {
        await addFileFromPath(p);
      }
    })();
  }

  function escapeHtml(text: string): string {
    return text
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/\n/g, "<br>");
  }

  function syncEditorFromItem(item: CpeItem | null) {
    if (!editor) return;
    suppressEditorUpdate = true;
    try {
      if (!item || item.kind !== "text") {
        editingTextId = undefined;
        editingTextUpdatedAt = 0;
        editor.commands.setContent("", false);
      } else {
        editingTextId = item.id;
        editingTextUpdatedAt = item.updated_at || 0;
        const targetHtml = item.html || (item.text ? `<p>${escapeHtml(item.text)}</p>` : "");
        editor.commands.setContent(targetHtml, false);
      }
    } finally {
      suppressEditorUpdate = false;
    }
  }

  // Sync editor when cpeEditorItem changes externally
  $: if (editor && $cpeEditorItem && $cpeEditorItem.kind === "text") {
    if (
      editingTextId !== $cpeEditorItem.id ||
      (editingTextUpdatedAt !== ($cpeEditorItem.updated_at || 0) &&
        editor.getText() !== ($cpeEditorItem.text || ""))
    ) {
      syncEditorFromItem($cpeEditorItem);
    }
  } else if (editor && !$cpeEditorItem && editingTextId !== undefined) {
    syncEditorFromItem(null);
  }

  async function mountWysiwygEditor() {
    if (editor || !editorEl) return;
    editor = new Editor({
      element: editorEl,
      extensions: [
        StarterKit,
        Underline,
        Link.configure({ openOnClick: true }),
        TextAlign.configure({ types: ["heading", "paragraph"] }),
        Highlight.configure({ multicolor: false }),
        TaskList,
        TaskItem.configure({ nested: true }),
        Placeholder.configure({
          placeholder:
            "Type, format, paste (Ctrl+V), or drag & drop text, image, video, or any file here...",
        }),
      ],
      content: "",
      editorProps: {
        attributes: {
          class:
            "cpe-tiptap-prose focus:outline-none min-h-[260px] text-sm text-slate-100 leading-relaxed",
        },
        handlePaste(_view, event) {
          const items = event.clipboardData?.items;
          if (items) {
            for (let i = 0; i < items.length; i++) {
              const it = items[i];
              if (it.kind === "file") {
                const file = it.getAsFile();
                if (file) {
                  event.preventDefault();
                  addFileFromBrowserFile(file);
                  return true;
                }
              }
            }
          }
          return false;
        },
      },
      onTransaction: () => {
        editorTick += 1;
      },
      onUpdate: ({ editor: ed }) => {
        if (suppressEditorUpdate) return;
        const plain = ed.getText();
        const html = ed.getHTML();
        if (saveTimer) clearTimeout(saveTimer);
        if (!plain.trim()) {
          cpeAutoSaveState.set("idle");
          return;
        }
        cpeAutoSaveState.set("saving");
        saveTimer = setTimeout(async () => {
          const saved = await addTextItem(plain, editingTextId, false, html);
          if (saved) {
            editingTextId = saved.id;
            editingTextUpdatedAt = saved.updated_at || 0;
          }
          cpeAutoSaveState.set("saved");
          setTimeout(() => {
            if ($cpeAutoSaveState === "saved") cpeAutoSaveState.set("idle");
          }, 1500);
        }, 650);
      },
    });

    if ($cpeEditorItem && $cpeEditorItem.kind === "text") {
      syncEditorFromItem($cpeEditorItem);
    }
  }

  $: if (active && isTextMode && editorEl && !editor) {
    tick().then(() => mountWysiwygEditor());
  }

  onMount(async () => {
    await initClipboardEverywhere();
    await tick();
    if (isTextMode && editorEl) {
      await mountWysiwygEditor();
    }
  });

  onDestroy(() => {
    if (saveTimer) clearTimeout(saveTimer);
    if (editor) {
      editor.destroy();
      editor = null;
    }
  });

  function handleClearEditor() {
    if (saveTimer) clearTimeout(saveTimer);
    cpeEditorItem.set(null);
    editingTextId = undefined;
    if (editor) {
      suppressEditorUpdate = true;
      editor.commands.setContent("", false);
      suppressEditorUpdate = false;
    }
    cpeAutoSaveState.set("idle");
  }

  async function handleCopyEditorContent() {
    if ($cpeEditorItem && $cpeEditorItem.kind !== "text") {
      await copyItemToOsClipboard($cpeEditorItem);
      return;
    }
    if (editor) {
      const plain = editor.getText();
      const html = editor.getHTML();
      if (!plain.trim()) return;
      // Copy rich HTML + plain text when browser ClipboardItem is available, plus OS clipboard
      try {
        if (typeof ClipboardItem !== "undefined" && navigator.clipboard?.write) {
          await navigator.clipboard.write([
            new ClipboardItem({
              "text/html": new Blob([html], { type: "text/html" }),
              "text/plain": new Blob([plain], { type: "text/plain" }),
            }),
          ]);
        }
      } catch {}
      await addTextItem(plain, editingTextId, false, html);
      return;
    }
    if ($cpeEditorItem) {
      await copyItemToOsClipboard($cpeEditorItem);
    }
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

  async function handleHtmlDrop(e: DragEvent) {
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

  function selectHistoryItem(item: CpeItem) {
    cpeEditorItem.set(item);
    if (item.kind === "text") {
      tick().then(async () => {
        if (!editor && editorEl) await mountWysiwygEditor();
        syncEditorFromItem(item);
      });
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

  function isActiveMark(name: string, attrs?: Record<string, any>): boolean {
    void editorTick;
    return editor ? editor.isActive(name, attrs) : false;
  }
</script>

<div class="h-full w-full flex flex-col gap-3 overflow-hidden relative">
  {#if $cpeToast}
    <div
      class="fixed bottom-5 right-5 z-50 px-4 py-2.5 rounded-xl bg-slate-900/95 border border-cyan-500/40 text-xs font-semibold text-cyan-200 shadow-2xl"
    >
      {$cpeToast}
    </div>
  {/if}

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
          <span class={$networkInfo.signalingConnected ? "text-emerald-300" : "text-amber-300"}>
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
        <button
          type="button"
          on:click={() => cpeAutoSync.update((v) => !v)}
          class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11px] font-semibold transition-all cursor-pointer {$cpeAutoSync
            ? 'bg-emerald-500/15 border-emerald-500/40 text-emerald-300'
            : 'bg-slate-800 border-slate-700 text-slate-400'}"
          title="Auto-sync OS clipboard changes across your workspace devices"
        >
          <RefreshCw
            class="w-3 h-3 {$cpeAutoSync ? 'animate-spin' : ''}"
            style="animation-duration: 6s;"
          />
          Auto-Sync: {$cpeAutoSync ? "ON" : "OFF"}
        </button>

        <button
          type="button"
          on:click={() => {
            if (!$appSettings.auth_token) {
              authModalOpen.set(true);
              return;
            }
            cpeStoreTextToServer.update((v) => {
              const next = !v;
              if (next) setTimeout(() => syncUnsyncedTextToServer(), 50);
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
    <!-- Left: Live WYSIWYG Editor + Drop Zone -->
    <div
      role="region"
      aria-label="Live WYSIWYG Editor"
      on:dragover|preventDefault={() => (dragOver = true)}
      on:dragleave={() => (dragOver = false)}
      on:drop={handleHtmlDrop}
      class="lg:col-span-7 bg-slate-900/85 border rounded-2xl p-4 flex flex-col gap-3 min-h-0 overflow-hidden relative transition-colors {dragOver ||
      (active && $isDraggingFiles)
        ? 'border-blue-400 bg-blue-950/25 ring-2 ring-blue-500/40'
        : 'border-slate-800/90'}"
    >
      {#if dragOver || (active && $isDraggingFiles)}
        <div
          class="absolute inset-3 z-20 rounded-xl border-2 border-dashed border-blue-400 bg-slate-950/85 backdrop-blur-sm flex flex-col items-center justify-center gap-2 pointer-events-none"
        >
          <Upload class="w-8 h-8 text-blue-400 animate-bounce" />
          <p class="text-sm font-bold text-white">Drop file, image, video, or text here</p>
          <p class="text-xs text-slate-400">Auto-syncs to all devices in {activeWorkspace?.name}</p>
        </div>
      {/if}

      <!-- Live Editor Header -->
      <div class="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <div class="flex items-center gap-2">
          <FileText class="w-4 h-4 text-slate-300" />
          <h2 class="text-sm font-bold text-white">Live Editor</h2>
        </div>

        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            on:click={handleCopyEditorContent}
            class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-slate-200 text-xs font-semibold cursor-pointer"
          >
            <Copy class="w-3.5 h-3.5" />
            {$cpeEditorItem?.kind === "image" ? "Copy Image" : "Copy"}
          </button>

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

          <span class="px-2.5 py-1 rounded-full text-[11px] font-bold bg-white text-slate-900 shrink-0">
            {$cpeAutoSaveState === "saving"
              ? "Saving..."
              : $cpeAutoSaveState === "saved"
              ? "Saved"
              : "Auto-save"}
          </span>
        </div>
      </div>

      <!-- WYSIWYG Formatting Toolbar (only in text mode) -->
      {#if isTextMode}
        <div
          class="flex flex-wrap items-center gap-1 px-2 py-1.5 rounded-xl bg-slate-950/90 border border-slate-800/90 shrink-0"
        >
          <button
            type="button"
            on:click={() => editor?.chain().focus().undo().run()}
            class="p-1.5 rounded-lg text-slate-300 hover:bg-slate-800 cursor-pointer"
            title="Undo"
          >
            <Undo2 class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().redo().run()}
            class="p-1.5 rounded-lg text-slate-300 hover:bg-slate-800 cursor-pointer"
            title="Redo"
          >
            <Redo2 class="w-3.5 h-3.5" />
          </button>

          <span class="w-px h-4 bg-slate-800 mx-0.5"></span>

          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleBold().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('bold')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Bold"
          >
            <Bold class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleItalic().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('italic')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Italic"
          >
            <Italic class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleUnderline().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('underline')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Underline"
          >
            <UnderlineIcon class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleStrike().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('strike')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Strikethrough"
          >
            <Strikethrough class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleHighlight().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('highlight')
              ? 'bg-amber-500/30 text-amber-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Highlight"
          >
            <Highlighter class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleCode().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('code')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Inline Code"
          >
            <Code class="w-3.5 h-3.5" />
          </button>

          <span class="w-px h-4 bg-slate-800 mx-0.5"></span>

          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleHeading({ level: 1 }).run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('heading', { level: 1 })
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Heading 1"
          >
            <Heading1 class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleHeading({ level: 2 }).run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('heading', { level: 2 })
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Heading 2"
          >
            <Heading2 class="w-3.5 h-3.5" />
          </button>

          <span class="w-px h-4 bg-slate-800 mx-0.5"></span>

          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleBulletList().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('bulletList')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Bullet List"
          >
            <List class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleOrderedList().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('orderedList')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Numbered List"
          >
            <ListOrdered class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleTaskList().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('taskList')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Task Checklist"
          >
            <CheckSquare class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().toggleBlockquote().run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('blockquote')
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Blockquote"
          >
            <Quote class="w-3.5 h-3.5" />
          </button>

          <span class="w-px h-4 bg-slate-800 mx-0.5"></span>

          <button
            type="button"
            on:click={() => editor?.chain().focus().setTextAlign('left').run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('paragraph', { textAlign: 'left' })
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Align Left"
          >
            <AlignLeft class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().setTextAlign('center').run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('paragraph', {
              textAlign: 'center',
            })
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Align Center"
          >
            <AlignCenter class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().setTextAlign('right').run()}
            class="p-1.5 rounded-lg cursor-pointer {isActiveMark('paragraph', { textAlign: 'right' })
              ? 'bg-blue-600/30 text-blue-300'
              : 'text-slate-300 hover:bg-slate-800'}"
            title="Align Right"
          >
            <AlignRight class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            on:click={() => editor?.chain().focus().unsetAllMarks().clearNodes().run()}
            class="p-1.5 rounded-lg text-slate-300 hover:bg-slate-800 cursor-pointer"
            title="Clear Formatting"
          >
            <RemoveFormatting class="w-3.5 h-3.5" />
          </button>
        </div>
      {/if}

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
          <div bind:this={editorEl} class="flex-1 min-h-0 overflow-y-auto"></div>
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

        <span class="text-[11px] text-slate-500 font-mono">{workspaceItems.length} items</span>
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
              Type, paste, or drop text, images, videos, or files in the Live Editor.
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
                    on:click|stopPropagation={() => shareCpeItem(item)}
                    class="p-1.5 rounded-lg bg-slate-800 hover:bg-indigo-600/30 text-slate-300 hover:text-indigo-200 cursor-pointer"
                    title="Share to user or device"
                  >
                    <Share2 class="w-3 h-3" />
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
          <span class="px-2 py-0.5 rounded-full bg-slate-800 text-xs font-semibold text-slate-300">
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
                    <span class="px-2 py-0.5 rounded bg-slate-800 text-[10px] font-bold text-slate-300">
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
                      on:click={() => shareCpeItem(item)}
                      class="flex-1 inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-indigo-500/15 hover:bg-indigo-500/30 border border-indigo-500/30 text-indigo-200 text-xs font-semibold cursor-pointer"
                      title="Share to user or device"
                    >
                      <Share2 class="w-3.5 h-3.5" />
                      Share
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

        <div class="space-y-1.5">
          <label
            for="cpe-new-ws-name"
            class="text-[11px] font-semibold uppercase tracking-wider text-slate-400"
          >
            Create New Workspace
          </label>
          <div class="flex gap-2">
            <input
              id="cpe-new-ws-name"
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

{#if shareTextContent !== null}
  <ClipboardShareModal
    initialContent={shareTextContent}
    onClose={() => (shareTextContent = null)}
  />
{/if}

<style>
  :global(.cpe-tiptap-prose p.is-editor-empty:first-child::before) {
    content: attr(data-placeholder);
    float: left;
    color: #64748b;
    pointer-events: none;
    height: 0;
  }
  :global(.cpe-tiptap-prose h1) {
    font-size: 1.35rem;
    font-weight: 700;
    margin: 0.4rem 0;
    color: #fff;
  }
  :global(.cpe-tiptap-prose h2) {
    font-size: 1.15rem;
    font-weight: 700;
    margin: 0.35rem 0;
    color: #f8fafc;
  }
  :global(.cpe-tiptap-prose ul) {
    list-style: disc;
    padding-left: 1.35rem;
    margin: 0.3rem 0;
  }
  :global(.cpe-tiptap-prose ol) {
    list-style: decimal;
    padding-left: 1.35rem;
    margin: 0.3rem 0;
  }
  :global(.cpe-tiptap-prose ul[data-type="taskList"]) {
    list-style: none;
    padding-left: 0.25rem;
  }
  :global(.cpe-tiptap-prose ul[data-type="taskList"] li) {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
  }
  :global(.cpe-tiptap-prose blockquote) {
    border-left: 3px solid #3b82f6;
    padding-left: 0.75rem;
    color: #cbd5e1;
    margin: 0.4rem 0;
  }
  :global(.cpe-tiptap-prose code) {
    background: #1e293b;
    color: #7dd3fc;
    padding: 0.1rem 0.35rem;
    border-radius: 0.3rem;
    font-size: 0.85em;
  }
  :global(.cpe-tiptap-prose pre) {
    background: #020617;
    border: 1px solid #1e293b;
    padding: 0.65rem;
    border-radius: 0.5rem;
    overflow-x: auto;
    margin: 0.4rem 0;
  }
  :global(.cpe-tiptap-prose mark) {
    background: rgba(250, 204, 21, 0.35);
    color: #fef08a;
    border-radius: 0.2rem;
    padding: 0 0.2rem;
  }
</style>
