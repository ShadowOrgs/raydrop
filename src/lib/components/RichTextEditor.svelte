<script lang="ts">
  import { onMount, onDestroy, createEventDispatcher } from "svelte";
  import { Editor } from "@tiptap/core";
  import StarterKit from "@tiptap/starter-kit";
  import Underline from "@tiptap/extension-underline";
  import Highlight from "@tiptap/extension-highlight";
  import TextAlign from "@tiptap/extension-text-align";
  import Link from "@tiptap/extension-link";
  import Placeholder from "@tiptap/extension-placeholder";
  import TaskList from "@tiptap/extension-task-list";
  import TaskItem from "@tiptap/extension-task-item";
  import { Table } from "@tiptap/extension-table";
  import TableRow from "@tiptap/extension-table-row";
  import TableCell from "@tiptap/extension-table-cell";
  import TableHeader from "@tiptap/extension-table-header";
  import { TextStyle } from "@tiptap/extension-text-style";
  import Color from "@tiptap/extension-color";
  import {
    Bold,
    Italic,
    Underline as UnderlineIcon,
    Strikethrough,
    Code,
    Heading1,
    Heading2,
    Heading3,
    List,
    ListOrdered,
    CheckSquare,
    Quote,
    FileCode2,
    Minus,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignJustify,
    Highlighter,
    Palette,
    Link as LinkIcon,
    Unlink,
    Table as TableIcon,
    Undo2,
    Redo2,
    RemoveFormatting,
    Plus,
    Trash2,
  } from "lucide-svelte";

  export let value = "";
  export let placeholder = "Write your note...";
  export let compact = false;
  export let minHeight = "160px";

  const dispatch = createEventDispatcher<{ change: string; pasteImage: string }>();

  let element: HTMLDivElement;
  let editor: Editor | null = null;
  let tick = 0; // reactive counter to refresh active toolbar states

  let showColorMenu = false;
  let showHighlightMenu = false;
  let showLinkPopover = false;
  let linkUrl = "";

  const TEXT_COLORS = [
    { label: "Default", value: "" },
    { label: "Cyan", value: "#22d3ee" },
    { label: "Emerald", value: "#34d399" },
    { label: "Amber", value: "#fbbf24" },
    { label: "Rose", value: "#fb7185" },
    { label: "Violet", value: "#a78bfa" },
    { label: "Slate", value: "#94a3b8" },
  ];

  const HIGHLIGHT_COLORS = [
    { label: "None", value: "" },
    { label: "Amber", value: "rgba(245, 158, 11, 0.35)" },
    { label: "Cyan", value: "rgba(6, 182, 212, 0.35)" },
    { label: "Emerald", value: "rgba(16, 185, 129, 0.35)" },
    { label: "Rose", value: "rgba(244, 63, 94, 0.35)" },
    { label: "Purple", value: "rgba(168, 85, 247, 0.35)" },
  ];

  function toEditorHtml(raw: string): string {
    const trimmed = (raw || "").trim();
    if (!trimmed) return "";
    // Preserve legacy plain-text notes with newlines when not yet HTML
    if (!/^<[a-z][\s\S]*>/i.test(trimmed)) {
      const escaped = raw
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");
      return escaped
        .split(/\r?\n/)
        .map((line) => (line ? `<p>${line}</p>` : "<p><br></p>"))
        .join("");
    }
    return raw;
  }

  onMount(() => {
    editor = new Editor({
      element,
      extensions: [
        StarterKit.configure({
          heading: { levels: [1, 2, 3] },
        }),
        Underline,
        TextStyle,
        Color,
        Highlight.configure({ multicolor: true }),
        TextAlign.configure({
          types: ["heading", "paragraph"],
        }),
        Link.configure({
          openOnClick: false,
          HTMLAttributes: {
            rel: "noopener noreferrer nofollow",
            target: "_blank",
          },
        }),
        Placeholder.configure({
          placeholder,
        }),
        TaskList,
        TaskItem.configure({
          nested: true,
        }),
        Table.configure({
          resizable: false,
        }),
        TableRow,
        TableHeader,
        TableCell,
      ],
      content: toEditorHtml(value),
      editorProps: {
        attributes: {
          class: "raydrop-tiptap-prose focus:outline-none",
        },
        handlePaste: (_view, event) => {
          const items = event.clipboardData?.items;
          if (!items) return false;
          let handled = false;
          for (const item of Array.from(items)) {
            if (item.type.startsWith("image/")) {
              const file = item.getAsFile();
              if (file) {
                handled = true;
                const reader = new FileReader();
                reader.onload = () => {
                  const res = String(reader.result || "");
                  if (res) dispatch("pasteImage", res);
                };
                reader.readAsDataURL(file);
              }
            }
          }
          if (handled) {
            event.preventDefault();
            return true;
          }
          return false;
        },
      },
      onTransaction: () => {
        tick += 1;
      },
      onUpdate: ({ editor: ed }) => {
        const html = ed.isEmpty ? "" : ed.getHTML();
        value = html;
        dispatch("change", html);
      },
    });
  });

  // Sync external resets (e.g. when composer resets or switching edited note)
  $: if (editor) {
    const current = editor.isEmpty ? "" : editor.getHTML();
    const incoming = value || "";
    if (incoming === "" && current !== "") {
      editor.commands.clearContent(false);
    }
  }

  onDestroy(() => {
    editor?.destroy();
    editor = null;
  });

  function openLinkEditor() {
    if (!editor) return;
    const prev = editor.getAttributes("link").href || "";
    linkUrl = prev;
    showLinkPopover = !showLinkPopover;
    showColorMenu = false;
    showHighlightMenu = false;
  }

  function applyLink() {
    if (!editor) return;
    const trimmed = linkUrl.trim();
    if (!trimmed) {
      editor.chain().focus().extendMarkRange("link").unsetLink().run();
    } else {
      const normalized =
        /^https?:\/\//i.test(trimmed) || /^mailto:/i.test(trimmed)
          ? trimmed
          : `https://${trimmed}`;
      editor
        .chain()
        .focus()
        .extendMarkRange("link")
        .setLink({ href: normalized })
        .run();
    }
    showLinkPopover = false;
  }

  function btnClass(active: boolean) {
    return active
      ? "p-1.5 rounded-lg bg-cyan-500/25 text-cyan-300 border border-cyan-400/40 cursor-pointer transition-colors"
      : "p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 border border-transparent cursor-pointer transition-colors";
  }
</script>

<div class="rounded-xl border border-white/10 bg-slate-950/55 overflow-visible flex flex-col">
  <!-- WYSIWYG Toolbar -->
  {#if editor}
    {@const _ = tick}
    <div class="flex flex-wrap items-center gap-0.5 p-1.5 border-b border-white/10 bg-slate-900/70 rounded-t-xl">
      {#if !compact}
        <button
          type="button"
          on:click={() => editor?.chain().focus().undo().run()}
          disabled={!editor.can().undo()}
          class="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 disabled:opacity-30 cursor-pointer"
          title="Undo"
        >
          <Undo2 class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().redo().run()}
          disabled={!editor.can().redo()}
          class="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 disabled:opacity-30 cursor-pointer"
          title="Redo"
        >
          <Redo2 class="w-3.5 h-3.5" />
        </button>
        <span class="w-px h-4 bg-white/10 mx-1"></span>
      {/if}

      <!-- Headings -->
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleHeading({ level: 1 }).run()}
        class={btnClass(editor.isActive("heading", { level: 1 }))}
        title="Heading 1"
      >
        <Heading1 class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleHeading({ level: 2 }).run()}
        class={btnClass(editor.isActive("heading", { level: 2 }))}
        title="Heading 2"
      >
        <Heading2 class="w-3.5 h-3.5" />
      </button>
      {#if !compact}
        <button
          type="button"
          on:click={() => editor?.chain().focus().toggleHeading({ level: 3 }).run()}
          class={btnClass(editor.isActive("heading", { level: 3 }))}
          title="Heading 3"
        >
          <Heading3 class="w-3.5 h-3.5" />
        </button>
      {/if}

      <span class="w-px h-4 bg-white/10 mx-1"></span>

      <!-- Inline Formatting -->
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleBold().run()}
        class={btnClass(editor.isActive("bold"))}
        title="Bold (Ctrl+B)"
      >
        <Bold class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleItalic().run()}
        class={btnClass(editor.isActive("italic"))}
        title="Italic (Ctrl+I)"
      >
        <Italic class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleUnderline().run()}
        class={btnClass(editor.isActive("underline"))}
        title="Underline (Ctrl+U)"
      >
        <UnderlineIcon class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleStrike().run()}
        class={btnClass(editor.isActive("strike"))}
        title="Strikethrough"
      >
        <Strikethrough class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleCode().run()}
        class={btnClass(editor.isActive("code"))}
        title="Inline Code"
      >
        <Code class="w-3.5 h-3.5" />
      </button>

      <!-- Text Color & Highlight -->
      <div class="relative">
        <button
          type="button"
          on:click={() => {
            showColorMenu = !showColorMenu;
            showHighlightMenu = false;
            showLinkPopover = false;
          }}
          class={btnClass(showColorMenu)}
          title="Text Color"
        >
          <Palette class="w-3.5 h-3.5" />
        </button>
        {#if showColorMenu}
          <div class="absolute left-0 top-full mt-1.5 p-2 rounded-xl bg-slate-900 border border-slate-700 shadow-2xl flex items-center gap-1.5 z-50">
            {#each TEXT_COLORS as c}
              <button
                type="button"
                on:click={() => {
                  if (c.value) editor?.chain().focus().setColor(c.value).run();
                  else editor?.chain().focus().unsetColor().run();
                  showColorMenu = false;
                }}
                class="w-5 h-5 rounded-full border border-white/20 cursor-pointer hover:scale-110 transition-transform flex items-center justify-center text-[9px] text-white"
                style="background-color: {c.value || '#e2e8f0'}"
                title={c.label}
              >
                {#if !c.value}×{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <div class="relative">
        <button
          type="button"
          on:click={() => {
            showHighlightMenu = !showHighlightMenu;
            showColorMenu = false;
            showLinkPopover = false;
          }}
          class={btnClass(editor.isActive("highlight") || showHighlightMenu)}
          title="Highlight Marker"
        >
          <Highlighter class="w-3.5 h-3.5" />
        </button>
        {#if showHighlightMenu}
          <div class="absolute left-0 top-full mt-1.5 p-2 rounded-xl bg-slate-900 border border-slate-700 shadow-2xl flex items-center gap-1.5 z-50">
            {#each HIGHLIGHT_COLORS as h}
              <button
                type="button"
                on:click={() => {
                  if (h.value) editor?.chain().focus().setHighlight({ color: h.value }).run();
                  else editor?.chain().focus().unsetHighlight().run();
                  showHighlightMenu = false;
                }}
                class="w-5 h-5 rounded-full border border-white/20 cursor-pointer hover:scale-110 transition-transform flex items-center justify-center text-[9px] text-white"
                style="background-color: {h.value || '#334155'}"
                title={h.label}
              >
                {#if !h.value}×{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <span class="w-px h-4 bg-white/10 mx-1"></span>

      <!-- Lists & Task List -->
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleBulletList().run()}
        class={btnClass(editor.isActive("bulletList"))}
        title="Bullet List"
      >
        <List class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleOrderedList().run()}
        class={btnClass(editor.isActive("orderedList"))}
        title="Numbered List"
      >
        <ListOrdered class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleTaskList().run()}
        class={btnClass(editor.isActive("taskList"))}
        title="Task Checklist"
      >
        <CheckSquare class="w-3.5 h-3.5" />
      </button>

      {#if !compact}
        <span class="w-px h-4 bg-white/10 mx-1"></span>

        <!-- Alignment -->
        <button
          type="button"
          on:click={() => editor?.chain().focus().setTextAlign("left").run()}
          class={btnClass(editor.isActive({ textAlign: "left" }))}
          title="Align Left"
        >
          <AlignLeft class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().setTextAlign("center").run()}
          class={btnClass(editor.isActive({ textAlign: "center" }))}
          title="Align Center"
        >
          <AlignCenter class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().setTextAlign("right").run()}
          class={btnClass(editor.isActive({ textAlign: "right" }))}
          title="Align Right"
        >
          <AlignRight class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().setTextAlign("justify").run()}
          class={btnClass(editor.isActive({ textAlign: "justify" }))}
          title="Justify"
        >
          <AlignJustify class="w-3.5 h-3.5" />
        </button>

        <span class="w-px h-4 bg-white/10 mx-1"></span>
      {/if}

      <!-- Blocks & Insert -->
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleBlockquote().run()}
        class={btnClass(editor.isActive("blockquote"))}
        title="Blockquote"
      >
        <Quote class="w-3.5 h-3.5" />
      </button>
      <button
        type="button"
        on:click={() => editor?.chain().focus().toggleCodeBlock().run()}
        class={btnClass(editor.isActive("codeBlock"))}
        title="Code Block"
      >
        <FileCode2 class="w-3.5 h-3.5" />
      </button>
      {#if !compact}
        <button
          type="button"
          on:click={() => editor?.chain().focus().setHorizontalRule().run()}
          class={btnClass(false)}
          title="Divider Line"
        >
          <Minus class="w-3.5 h-3.5" />
        </button>
      {/if}

      <!-- Link -->
      <div class="relative">
        <button
          type="button"
          on:click={openLinkEditor}
          class={btnClass(editor.isActive("link") || showLinkPopover)}
          title="Insert / Edit Link"
        >
          <LinkIcon class="w-3.5 h-3.5" />
        </button>
        {#if editor.isActive("link")}
          <button
            type="button"
            on:click={() => editor?.chain().focus().unsetLink().run()}
            class={btnClass(false)}
            title="Remove Link"
          >
            <Unlink class="w-3.5 h-3.5" />
          </button>
        {/if}
        {#if showLinkPopover}
          <div class="absolute right-0 sm:left-0 top-full mt-1.5 p-2 rounded-xl bg-slate-900 border border-slate-700 shadow-2xl flex items-center gap-1.5 z-50 w-64">
            <input
              type="url"
              bind:value={linkUrl}
              on:keydown={(e) => e.key === "Enter" && applyLink()}
              placeholder="https://..."
              class="flex-1 bg-slate-950 border border-slate-700 rounded-lg px-2 py-1 text-xs text-white focus:outline-none focus:border-cyan-500"
            />
            <button
              type="button"
              on:click={applyLink}
              class="px-2.5 py-1 rounded-lg bg-cyan-600 hover:bg-cyan-500 text-white text-xs font-semibold cursor-pointer"
            >
              OK
            </button>
          </div>
        {/if}
      </div>

      {#if !compact}
        <!-- Table -->
        <button
          type="button"
          on:click={() =>
            editor?.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run()}
          class={btnClass(editor.isActive("table"))}
          title="Insert 3x3 Table"
        >
          <TableIcon class="w-3.5 h-3.5" />
        </button>

        <button
          type="button"
          on:click={() => editor?.chain().focus().unsetAllMarks().clearNodes().run()}
          class={btnClass(false)}
          title="Clear Formatting"
        >
          <RemoveFormatting class="w-3.5 h-3.5" />
        </button>
      {/if}
    </div>

    <!-- Contextual Table Controls when cursor is inside a table -->
    {#if !compact && editor.isActive("table")}
      <div class="flex flex-wrap items-center gap-1 px-2 py-1 border-b border-white/10 bg-cyan-950/25 text-[11px] text-cyan-200">
        <span class="font-semibold text-cyan-400 mr-1">Table:</span>
        <button
          type="button"
          on:click={() => editor?.chain().focus().addRowAfter().run()}
          class="px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 flex items-center gap-1 cursor-pointer"
        >
          <Plus class="w-3 h-3" /> Row
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().addColumnAfter().run()}
          class="px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 flex items-center gap-1 cursor-pointer"
        >
          <Plus class="w-3 h-3" /> Col
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().deleteRow().run()}
          class="px-2 py-0.5 rounded bg-white/5 hover:bg-rose-500/20 hover:text-rose-300 cursor-pointer"
        >
          Del Row
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().deleteColumn().run()}
          class="px-2 py-0.5 rounded bg-white/5 hover:bg-rose-500/20 hover:text-rose-300 cursor-pointer"
        >
          Del Col
        </button>
        <button
          type="button"
          on:click={() => editor?.chain().focus().deleteTable().run()}
          class="px-2 py-0.5 rounded bg-rose-500/15 hover:bg-rose-500/30 text-rose-300 flex items-center gap-1 ml-auto cursor-pointer"
        >
          <Trash2 class="w-3 h-3" /> Delete Table
        </button>
      </div>
    {/if}
  {/if}

  <!-- Editable Prose Surface -->
  <div
    bind:this={element}
    class="px-3 py-2.5 text-xs sm:text-sm text-slate-200 overflow-y-auto"
    style="min-height: {minHeight}; max-height: {compact ? '220px' : '42vh'};"
  ></div>
</div>

<style>
  :global(.raydrop-tiptap-prose) {
    outline: none;
    line-height: 1.65;
    word-break: break-word;
  }
  :global(.raydrop-tiptap-prose p.is-editor-empty:first-child::before) {
    content: attr(data-placeholder);
    float: left;
    color: #64748b;
    pointer-events: none;
    height: 0;
  }
  :global(.raydrop-tiptap-prose h1) {
    font-size: 1.35rem;
    font-weight: 700;
    color: #f8fafc;
    margin: 0.6rem 0 0.35rem;
  }
  :global(.raydrop-tiptap-prose h2) {
    font-size: 1.15rem;
    font-weight: 700;
    color: #e2e8f0;
    margin: 0.5rem 0 0.3rem;
  }
  :global(.raydrop-tiptap-prose h3) {
    font-size: 1rem;
    font-weight: 600;
    color: #cbd5e1;
    margin: 0.4rem 0 0.25rem;
  }
  :global(.raydrop-tiptap-prose p) {
    margin: 0.25rem 0;
  }
  :global(.raydrop-tiptap-prose ul) {
    list-style-type: disc;
    padding-left: 1.3rem;
    margin: 0.35rem 0;
  }
  :global(.raydrop-tiptap-prose ol) {
    list-style-type: decimal;
    padding-left: 1.3rem;
    margin: 0.35rem 0;
  }
  :global(.raydrop-tiptap-prose ul[data-type="taskList"]) {
    list-style: none;
    padding-left: 0.2rem;
  }
  :global(.raydrop-tiptap-prose ul[data-type="taskList"] li) {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
    margin: 0.2rem 0;
  }
  :global(.raydrop-tiptap-prose ul[data-type="taskList"] li > label) {
    margin-top: 0.15rem;
    user-select: none;
  }
  :global(.raydrop-tiptap-prose ul[data-type="taskList"] li > div) {
    flex: 1;
  }
  :global(.raydrop-tiptap-prose ul[data-type="taskList"] li[data-checked="true"] > div) {
    text-decoration: line-through;
    color: #64748b;
  }
  :global(.raydrop-tiptap-prose blockquote) {
    border-left: 3px solid #06b6d4;
    padding-left: 0.75rem;
    color: #94a3b8;
    margin: 0.4rem 0;
  }
  :global(.raydrop-tiptap-prose code) {
    background: rgba(15, 23, 42, 0.85);
    border: 1px solid rgba(51, 65, 85, 0.7);
    border-radius: 0.3rem;
    padding: 0.1rem 0.35rem;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 0.85em;
    color: #38bdf8;
  }
  :global(.raydrop-tiptap-prose pre) {
    background: #020617;
    border: 1px solid #1e293b;
    border-radius: 0.6rem;
    padding: 0.6rem 0.8rem;
    overflow-x: auto;
    margin: 0.45rem 0;
  }
  :global(.raydrop-tiptap-prose pre code) {
    background: transparent;
    border: none;
    padding: 0;
    color: #e2e8f0;
  }
  :global(.raydrop-tiptap-prose a) {
    color: #38bdf8;
    text-decoration: underline;
    cursor: pointer;
  }
  :global(.raydrop-tiptap-prose hr) {
    border: none;
    border-top: 1px solid rgba(148, 163, 184, 0.25);
    margin: 0.65rem 0;
  }
  :global(.raydrop-tiptap-prose table) {
    border-collapse: collapse;
    width: 100%;
    margin: 0.5rem 0;
    table-layout: fixed;
  }
  :global(.raydrop-tiptap-prose th),
  :global(.raydrop-tiptap-prose td) {
    border: 1px solid rgba(148, 163, 184, 0.28);
    padding: 0.35rem 0.5rem;
    vertical-align: top;
    min-width: 60px;
  }
  :global(.raydrop-tiptap-prose th) {
    background: rgba(15, 23, 42, 0.75);
    font-weight: 600;
    color: #f1f5f9;
  }
</style>
