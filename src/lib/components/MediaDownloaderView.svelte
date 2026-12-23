<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import {
    Download,
    Globe,
    FolderOpen,
    X,
    Image as ImageIcon,
    Film,
    Music,
    Sparkles,
    Trash2,
    Send,
    Eye,
    RefreshCw,
    ExternalLink,
    KeyRound,
    Upload,
  } from "lucide-svelte";
  import { openWithLastDir } from "../utils/filePicker";
  import { formatBytes } from "../utils/tauri-ipc";
  import { cliQueuedFiles, activeMainTab } from "../stores/state";
  import { addCustomSoundPad, activeSoundBoardId } from "../stores/soundboard";

  interface MediaPreviewItem {
    id: string;
    kind: string;
    title: string;
    preview_url: string;
    download_url: string;
    ext: string;
    resolution?: string | null;
  }

  interface MediaInspectResult {
    platform: string;
    source_url: string;
    title: string;
    author?: string | null;
    thumbnail?: string | null;
    duration_sec?: number | null;
    supports_mp3: boolean;
    video_qualities: string[];
    items: MediaPreviewItem[];
  }

  interface MediaDownloadOutput {
    file_path: string;
    filename: string;
    size_bytes: number;
    kind: string;
  }

  interface MediaGalleryItem {
    id: string;
    kind: string;
    title: string;
    platform: string;
    source_url: string;
    file_path: string;
    filename: string;
    size_bytes: number;
    created_at: number;
  }

  let activeView: "downloader" | "gallery" = "downloader";
  let dlUrl = "";
  let dlSaveDir = "";
  let dlInspecting = false;
  let dlDownloading = false;
  let dlError = "";
  let dlNotice = "";
  let dlProgressPct = 0;
  let dlInspect: MediaInspectResult | null = null;
  let dlModalOpen = false;
  let dlSelectedIdx = 0;
  let dlMode: "image" | "gif" | "video" | "mp3" = "image";
  let dlQuality = "Best";
  let dlPreviewDataUrls: Record<string, string> = {};

  // Gallery state
  let galleryItems: MediaGalleryItem[] = [];
  let galleryFilter: "all" | "image" | "gif" | "video" | "mp3" = "all";
  let galleryPreviews: Record<string, string> = {};
  let galleryViewerItem: MediaGalleryItem | null = null;
  let galleryViewerDataUrl = "";

  interface MediaCookieStatus {
    mode: string;
    custom_cookies_path: string | null;
    has_builtin_cookies: boolean;
    builtin_cookie_count: number;
    saved_platforms: string[];
  }
  let cookieStatus: MediaCookieStatus | null = null;
  let loginWindowActivePlatform = "";
  let cookieBusy = false;

  $: filteredGallery =
    galleryFilter === "all"
      ? galleryItems
      : galleryItems.filter((item) => item.kind === galleryFilter);

  async function pickDlSaveDir() {
    const picked = await openWithLastDir({
      directory: true,
      multiple: false,
      title: "Pilih Folder Simpan Download",
    });
    if (typeof picked === "string") dlSaveDir = picked;
  }

  async function loadSafePreview(key: string, url: string) {
    if (!url || dlPreviewDataUrls[key]) return;
    try {
      const dataUrl = await invoke<string>("media_downloader_fetch_preview_data_url", { url });
      dlPreviewDataUrls = { ...dlPreviewDataUrls, [key]: dataUrl };
    } catch {}
  }

  async function refreshGallery() {
    try {
      galleryItems = await invoke<MediaGalleryItem[]>("media_downloader_gallery_list");
      for (const item of galleryItems.slice(0, 24)) {
        if ((item.kind === "image" || item.kind === "gif") && !galleryPreviews[item.id]) {
          void loadGalleryThumb(item);
        }
      }
    } catch {}
  }

  async function loadGalleryThumb(item: MediaGalleryItem) {
    try {
      const dataUrl = await invoke<string>("media_downloader_gallery_read_data_url", {
        filePath: item.file_path,
      });
      galleryPreviews = { ...galleryPreviews, [item.id]: dataUrl };
    } catch {}
  }

  async function handleInspectDownloadUrl() {
    if (!dlUrl.trim() || dlInspecting) return;
    dlInspecting = true;
    dlError = "";
    dlNotice = "";
    dlInspect = null;
    dlPreviewDataUrls = {};
    try {
      const res = await invoke<MediaInspectResult>("media_downloader_inspect", {
        url: dlUrl.trim(),
      });
      dlInspect = res;
      dlSelectedIdx = 0;
      const first = res.items[0];
      if (first?.kind === "gif") dlMode = "gif";
      else if (first?.kind === "video" || res.platform === "youtube") dlMode = "video";
      else dlMode = "image";
      dlQuality = res.video_qualities[0] || "Best";
      dlModalOpen = true;
      for (const it of res.items) {
        if (it.kind === "image" || it.kind === "gif") {
          void loadSafePreview(it.id, it.preview_url);
        }
      }
      if (res.thumbnail) {
        void loadSafePreview("thumb", res.thumbnail);
      }
    } catch (e: any) {
      dlError = String(e);
    } finally {
      dlInspecting = false;
    }
  }

  async function handleConfirmDownload() {
    if (!dlInspect || dlDownloading) return;
    dlDownloading = true;
    dlError = "";
    dlProgressPct = 0;
    let unlisten: (() => void) | null = null;
    try {
      unlisten = await listen<{ percent: number; status: string }>(
        "media-downloader-progress",
        (ev) => {
          if (ev.payload?.percent !== undefined) dlProgressPct = ev.payload.percent;
        },
      );
      const item = dlInspect.items[dlSelectedIdx] || dlInspect.items[0];
      const out = await invoke<MediaDownloadOutput>("media_downloader_download", {
        url: dlInspect.source_url,
        directUrl: dlMode === "mp3" ? null : item?.download_url || null,
        mode: dlMode,
        quality: dlMode === "video" ? dlQuality : null,
        saveDir: dlSaveDir.trim() || null,
        filenameHint: item?.title || dlInspect.title,
      });
      await refreshGallery();
      dlNotice = `Berhasil diunduh & masuk Gallery: ${out.filename} (${formatBytes(out.size_bytes)})`;
      dlModalOpen = false;
    } catch (e: any) {
      dlError = String(e);
    } finally {
      if (unlisten) unlisten();
      dlDownloading = false;
    }
  }

  async function handleDownloadAllSlides() {
    if (!dlInspect || dlDownloading || dlInspect.items.length <= 1) return;
    dlDownloading = true;
    dlError = "";
    dlProgressPct = 0;
    let count = 0;
    try {
      const total = dlInspect.items.length;
      for (let i = 0; i < total; i++) {
        const item = dlInspect.items[i];
        const mode = item.kind === "gif" ? "gif" : item.kind === "video" ? "video" : "image";
        await invoke<MediaDownloadOutput>("media_downloader_download", {
          url: dlInspect.source_url,
          directUrl: item.download_url || null,
          mode,
          quality: mode === "video" ? dlQuality : null,
          saveDir: dlSaveDir.trim() || null,
          filenameHint: `${item.title || dlInspect.title}_slide_${i + 1}`,
        });
        count++;
        dlProgressPct = Math.round((count / total) * 100);
      }
      await refreshGallery();
      dlNotice = `Berhasil mengunduh ${count} media sekaligus & masuk ke Gallery!`;
      dlModalOpen = false;
    } catch (e: any) {
      dlError = String(e);
    } finally {
      dlDownloading = false;
    }
  }

  async function openGalleryViewer(item: MediaGalleryItem) {
    galleryViewerItem = item;
    galleryViewerDataUrl = galleryPreviews[item.id] || "";
    if (!galleryViewerDataUrl) {
      try {
        galleryViewerDataUrl = await invoke<string>("media_downloader_gallery_read_data_url", {
          filePath: item.file_path,
        });
      } catch (e) {
        dlError = String(e);
      }
    }
  }

  async function handleDeleteGalleryItem(id: string) {
    try {
      galleryItems = await invoke<MediaGalleryItem[]>("media_downloader_gallery_delete", { id });
      if (galleryViewerItem?.id === id) {
        galleryViewerItem = null;
        galleryViewerDataUrl = "";
      }
    } catch (e) {
      dlError = String(e);
    }
  }

  async function handleOpenFolder(filePath: string) {
    try {
      await invoke("media_downloader_open_folder", { filePath });
    } catch (e) {
      dlError = String(e);
    }
  }

  function sendToTransfer(filePath: string) {
    cliQueuedFiles.update((prev) => (prev.includes(filePath) ? prev : [...prev, filePath]));
    activeMainTab.set("transfers");
  }

  async function sendMp3ToSoundboard(item: MediaGalleryItem) {
    try {
      const res = await invoke<string>("media_downloader_gallery_read_data_url", {
        filePath: item.file_path,
      });
      addCustomSoundPad(item.filename, res, $activeSoundBoardId, "cyan");
      dlNotice = `"${item.filename}" ditambahkan ke Soundboard!`;
    } catch (e) {
      dlError = String(e);
    }
  }

  function formatDate(ts: number): string {
    if (!ts) return "";
    return new Date(ts * 1000).toLocaleString("id-ID", {
      day: "2-digit",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  async function refreshCookieStatus() {
    try {
      cookieStatus = await invoke<MediaCookieStatus>("media_downloader_get_cookie_status");
    } catch {}
  }

  async function handleOpenSocialLogin(platform: string) {
    dlError = "";
    try {
      loginWindowActivePlatform = platform;
      await invoke("media_downloader_open_login", { platform });
      dlNotice = `Jendela login ${platform.toUpperCase()} dibuka. Login di sana lalu klik "Simpan Session" atau tutup jendela login.`;
    } catch (e) {
      dlError = String(e);
    }
  }

  async function handleSyncSocialCookies() {
    cookieBusy = true;
    dlError = "";
    try {
      cookieStatus = await invoke<MediaCookieStatus>("media_downloader_sync_login_cookies", {
        platform: loginWindowActivePlatform || null,
      });
      dlNotice = `Session cookies tersimpan (${cookieStatus.builtin_cookie_count} cookies). Sekarang coba ulang Preview & Download!`;
    } catch (e) {
      dlError = String(e);
    } finally {
      cookieBusy = false;
    }
  }

  async function handleCookieModeChange(mode: string) {
    cookieBusy = true;
    try {
      cookieStatus = await invoke<MediaCookieStatus>("media_downloader_set_cookie_mode", {
        mode,
        customPath: null,
      });
    } catch (e) {
      dlError = String(e);
    } finally {
      cookieBusy = false;
    }
  }

  async function handleImportCookiesTxt() {
    const picked = await openWithLastDir({
      directory: false,
      multiple: false,
      filters: [{ name: "Netscape Cookies", extensions: ["txt"] }],
      title: "Pilih File cookies.txt",
    });
    if (typeof picked !== "string") return;
    cookieBusy = true;
    dlError = "";
    try {
      cookieStatus = await invoke<MediaCookieStatus>("media_downloader_import_cookies_txt", {
        sourcePath: picked,
      });
      dlNotice = `Berhasil import ${cookieStatus.builtin_cookie_count} cookies dari ${picked}`;
    } catch (e) {
      dlError = String(e);
    } finally {
      cookieBusy = false;
    }
  }

  async function handleClearCookies() {
    cookieBusy = true;
    try {
      cookieStatus = await invoke<MediaCookieStatus>("media_downloader_clear_cookies");
      loginWindowActivePlatform = "";
      dlNotice = "Session cookies dibersihkan.";
    } catch (e) {
      dlError = String(e);
    } finally {
      cookieBusy = false;
    }
  }

  onMount(() => {
    void refreshGallery();
    void refreshCookieStatus();
    let unlistenCookies: (() => void) | null = null;
    void listen<MediaCookieStatus>("media-downloader-cookies-updated", (ev) => {
      if (ev.payload) {
        cookieStatus = ev.payload;
        dlNotice = `Session login otomatis tersimpan (${ev.payload.builtin_cookie_count} cookies).`;
      }
    }).then((fn) => {
      unlistenCookies = fn;
    });
    return () => {
      if (unlistenCookies) unlistenCookies();
    };
  });
</script>

<div class="h-full flex flex-col bg-slate-950/40 overflow-hidden">
  <!-- Header -->
  <div class="px-4 sm:px-6 py-4 border-b border-white/[0.08] flex flex-wrap items-center justify-between gap-3 bg-slate-900/50">
    <div class="flex items-center gap-3">
      <div class="w-10 h-10 rounded-xl bg-gradient-to-br from-indigo-500/30 to-cyan-500/30 border border-indigo-400/40 flex items-center justify-center text-indigo-300">
        <Download class="w-5 h-5" />
      </div>
      <div>
        <h2 class="text-base font-bold text-white">Universal Media Downloader</h2>
        <p class="text-[11px] text-slate-400">
          Download Image, GIF, Video &amp; YouTube MP3 dari Instagram, Pinterest, Facebook, TikTok, X &amp; YouTube + Gallery
        </p>
      </div>
    </div>

    <div class="flex items-center gap-1.5 bg-slate-900/90 p-1 rounded-xl border border-white/[0.08]">
      <button
        type="button"
        on:click={() => (activeView = "downloader")}
        class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {activeView === 'downloader'
          ? 'bg-indigo-600 text-white shadow-sm'
          : 'text-slate-400 hover:text-white'}"
      >
        Downloader
      </button>
      <button
        type="button"
        on:click={() => {
          activeView = "gallery";
          void refreshGallery();
        }}
        class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {activeView === 'gallery'
          ? 'bg-indigo-600 text-white shadow-sm'
          : 'text-slate-400 hover:text-white'}"
      >
        Gallery ({galleryItems.length})
      </button>
    </div>
  </div>

  {#if dlNotice}
    <div class="mx-4 sm:mx-6 mt-3 p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300 flex items-center justify-between gap-2">
      <span>{dlNotice}</span>
      {#if activeView === "downloader" && galleryItems.length > 0}
        <button
          type="button"
          on:click={() => (activeView = "gallery")}
          class="px-2.5 py-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-200 font-bold text-[11px] cursor-pointer"
        >
          Buka Gallery
        </button>
      {/if}
    </div>
  {/if}
  {#if dlError}
    <div class="mx-4 sm:mx-6 mt-3 p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300 space-y-1">
      <div>{dlError}</div>
      <div class="text-[11px] text-amber-300/90">
        Tips: Jika URL dari address bar browser gagal, klik tombol <strong>Share → Copy Link</strong> di YouTube/Instagram/X lalu tempel ulang link tersebut.
      </div>
      {#if dlError.toLowerCase().includes("login") || dlError.toLowerCase().includes("cookies") || dlError.toLowerCase().includes("empty media")}
        <div class="flex flex-wrap items-center gap-2 pt-1">
          <button
            type="button"
            on:click={() => handleOpenSocialLogin("instagram")}
            class="px-3 py-1 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-[11px] font-bold cursor-pointer"
          >
            Login Instagram Sekarang
          </button>
          <button
            type="button"
            on:click={() => handleOpenSocialLogin("twitter")}
            class="px-3 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-[11px] font-semibold cursor-pointer"
          >
            Login X / Twitter
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <div class="flex-1 overflow-y-auto px-4 sm:px-6 py-4 space-y-5">
    {#if activeView === "downloader"}
      <div class="bg-slate-900/80 border border-indigo-500/30 rounded-2xl p-5 space-y-4">
        <div>
          <h3 class="text-sm font-bold text-white flex items-center gap-2">
            <Globe class="w-4 h-4 text-indigo-400" />
            <span>Tempel Link Media</span>
          </h3>
          <p class="text-[11px] text-slate-400 mt-0.5">
            Preview muncul di popup modal sebelum diunduh. Semua hasil download otomatis masuk ke tab Gallery.
          </p>
          <p class="text-[11px] text-amber-300/85 mt-1">
            Tips: Jika link dari address bar browser gagal (misal YouTube / Instagram), gunakan tombol <strong>Share → Copy Link</strong> lalu tempel di sini.
          </p>
        </div>

        <div class="flex flex-wrap gap-2">
          <input
            type="url"
            bind:value={dlUrl}
            on:keydown={(e) => e.key === "Enter" && handleInspectDownloadUrl()}
            placeholder="https://www.instagram.com/p/... atau https://id.pinterest.com/pin/... atau link YouTube..."
            class="flex-1 min-w-[240px] px-4 py-3 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white outline-none focus:border-indigo-400"
          />
          <button
            type="button"
            disabled={dlInspecting || !dlUrl.trim()}
            on:click={handleInspectDownloadUrl}
            class="px-5 py-3 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold flex items-center gap-2 cursor-pointer"
          >
            <Download class="w-4 h-4" />
            <span>{dlInspecting ? "Mengambil Preview..." : "Preview & Download"}</span>
          </button>
        </div>

        <div class="flex flex-wrap items-center gap-2 text-xs">
          <input
            type="text"
            readonly
            value={dlSaveDir}
            placeholder="Folder simpan: Default (Downloads)"
            class="flex-1 min-w-[200px] px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-[11px] text-slate-300"
          />
          <button
            type="button"
            on:click={pickDlSaveDir}
            class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-[11px] font-semibold text-slate-200 flex items-center gap-1.5 cursor-pointer"
          >
            <FolderOpen class="w-3.5 h-3.5" />
            <span>Pilih Folder</span>
          </button>
        </div>

        <div class="flex flex-wrap gap-2 pt-2 border-t border-white/[0.06]">
          {#each ["Instagram (Post / Reel / Foto)", "Pinterest (Pin / GIF)", "YouTube (MP4 / MP3)", "Facebook", "TikTok", "X / Twitter"] as plat}
            <span class="px-2.5 py-1 rounded-lg bg-slate-950/80 border border-white/[0.07] text-[10px] text-slate-300">
              {plat}
            </span>
          {/each}
        </div>
      </div>

      <!-- Built-in Social Login & Cookies Panel -->
      <div class="bg-slate-900/70 border border-white/[0.08] rounded-2xl p-4 sm:p-5 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 class="text-xs font-bold text-white flex items-center gap-2">
              <KeyRound class="w-4 h-4 text-cyan-400" />
              <span>Login Akun Sosmed &amp; Cookies (Untuk Postingan Terkunci / Carousel IG / X / YT)</span>
            </h3>
            <p class="text-[11px] text-slate-400 mt-0.5">
              Login sekali lewat jendela browser internal Raydrop agar link yang butuh login bisa diunduh tanpa bentrok dengan Chrome/Edge.
            </p>
          </div>
          {#if cookieStatus}
            <span class="px-2.5 py-1 rounded-lg text-[10px] font-bold {cookieStatus.has_builtin_cookies
              ? 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
              : 'bg-slate-800 text-slate-400'}">
              {cookieStatus.has_builtin_cookies
                ? `${cookieStatus.builtin_cookie_count} cookies tersimpan`
                : "Belum ada session login"}
            </span>
          {/if}
        </div>

        <div class="flex flex-wrap items-center gap-1.5">
          {#each [
            { id: "instagram", label: "Login Instagram" },
            { id: "twitter", label: "Login X / Twitter" },
            { id: "tiktok", label: "Login TikTok" },
            { id: "facebook", label: "Login Facebook" },
            { id: "youtube", label: "Login YouTube" },
            { id: "pinterest", label: "Login Pinterest" },
          ] as p}
            <button
              type="button"
              on:click={() => handleOpenSocialLogin(p.id)}
              class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-indigo-600/80 border border-white/[0.08] text-[11px] font-semibold text-slate-200 hover:text-white transition cursor-pointer"
            >
              {p.label}
            </button>
          {/each}
          <button
            type="button"
            disabled={cookieBusy}
            on:click={handleSyncSocialCookies}
            class="px-3 py-1.5 rounded-xl bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-[11px] font-bold text-white cursor-pointer"
          >
            Simpan Session
          </button>
        </div>

        <div class="flex flex-wrap items-center gap-2 pt-2 border-t border-white/[0.06] text-xs">
          <span class="text-[11px] text-slate-400">Sumber Cookies:</span>
          <select
            value={cookieStatus?.mode || "auto"}
            disabled={cookieBusy}
            on:change={(e) => handleCookieModeChange(e.currentTarget.value)}
            class="px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-[11px] text-white"
          >
            <option value="auto">Auto (Built-in Login Raydrop)</option>
            <option value="builtin">Selalu Pakai Built-in Login / Import</option>
            <option value="firefox">Browser PC: Firefox</option>
            <option value="edge">Browser PC: Edge (tutup Edge dulu)</option>
            <option value="chrome">Browser PC: Chrome (tutup Chrome dulu)</option>
            <option value="none">Tanpa Cookies</option>
          </select>
          <button
            type="button"
            disabled={cookieBusy}
            on:click={handleImportCookiesTxt}
            class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-[11px] font-semibold text-slate-200 flex items-center gap-1 cursor-pointer"
          >
            <Upload class="w-3.5 h-3.5" />
            <span>Import cookies.txt</span>
          </button>
          {#if cookieStatus?.has_builtin_cookies}
            <button
              type="button"
              disabled={cookieBusy}
              on:click={handleClearCookies}
              class="px-3 py-1.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-[11px] font-semibold text-rose-300 cursor-pointer"
            >
              Hapus Session
            </button>
          {/if}
        </div>
      </div>

      {#if galleryItems.length > 0}
        <div class="bg-slate-900/60 border border-white/[0.08] rounded-2xl p-4 space-y-3">
          <div class="flex items-center justify-between">
            <h4 class="text-xs font-bold uppercase tracking-wider text-slate-400">Download Terbaru</h4>
            <button
              type="button"
              on:click={() => (activeView = "gallery")}
              class="text-xs font-semibold text-indigo-400 hover:text-indigo-300 cursor-pointer"
            >
              Lihat Semua di Gallery →
            </button>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
            {#each galleryItems.slice(0, 6) as item}
              <div class="p-3 rounded-xl bg-slate-950/80 border border-white/[0.07] flex items-center gap-3">
                <button
                  type="button"
                  on:click={() => openGalleryViewer(item)}
                  class="w-12 h-12 rounded-lg bg-slate-900 border border-white/[0.08] overflow-hidden shrink-0 flex items-center justify-center cursor-pointer"
                >
                  {#if galleryPreviews[item.id]}
                    <img src={galleryPreviews[item.id]} alt={item.filename} class="w-full h-full object-cover" />
                  {:else if item.kind === "mp3"}
                    <Music class="w-5 h-5 text-cyan-400" />
                  {:else if item.kind === "video"}
                    <Film class="w-5 h-5 text-indigo-400" />
                  {:else}
                    <ImageIcon class="w-5 h-5 text-emerald-400" />
                  {/if}
                </button>
                <div class="min-w-0 flex-1">
                  <div class="text-xs font-semibold text-white truncate">{item.filename}</div>
                  <div class="text-[10px] text-slate-400 uppercase">{item.platform} • {item.kind} • {formatBytes(item.size_bytes)}</div>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    {:else}
      <!-- Gallery Tab -->
      <div class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap gap-1.5">
            {#each [
              { id: "all", label: "Semua" },
              { id: "image", label: "Image" },
              { id: "gif", label: "GIF" },
              { id: "video", label: "Video" },
              { id: "mp3", label: "Audio MP3" },
            ] as f}
              <button
                type="button"
                on:click={() => (galleryFilter = f.id)}
                class="px-3 py-1.5 rounded-xl text-xs font-semibold cursor-pointer {galleryFilter === f.id
                  ? 'bg-indigo-600 text-white'
                  : 'bg-slate-900 text-slate-400 hover:text-white border border-white/[0.06]'}"
              >
                {f.label}
              </button>
            {/each}
          </div>
          <button
            type="button"
            on:click={refreshGallery}
            class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs text-slate-200 flex items-center gap-1.5 cursor-pointer"
          >
            <RefreshCw class="w-3.5 h-3.5" />
            <span>Refresh</span>
          </button>
        </div>

        {#if filteredGallery.length === 0}
          <div class="p-10 rounded-2xl bg-slate-900/50 border border-white/[0.06] text-center space-y-2">
            <Sparkles class="w-8 h-8 text-slate-600 mx-auto" />
            <div class="text-sm font-semibold text-slate-300">Gallery masih kosong</div>
            <p class="text-xs text-slate-500">
              Download gambar, GIF, video, atau MP3 dari tab Downloader dan file akan otomatis muncul di sini.
            </p>
          </div>
        {:else}
          <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
            {#each filteredGallery as item}
              <div class="rounded-2xl bg-slate-900/80 border border-white/[0.08] overflow-hidden flex flex-col">
                <button
                  type="button"
                  on:click={() => openGalleryViewer(item)}
                  class="h-44 bg-slate-950 flex items-center justify-center relative group cursor-pointer overflow-hidden"
                >
                  {#if galleryPreviews[item.id]}
                    <img src={galleryPreviews[item.id]} alt={item.filename} class="w-full h-full object-cover group-hover:scale-105 transition" />
                  {:else if item.kind === "mp3"}
                    <div class="flex flex-col items-center gap-2 text-cyan-300">
                      <Music class="w-10 h-10" />
                      <span class="text-[11px] font-semibold">Audio MP3</span>
                    </div>
                  {:else if item.kind === "video"}
                    <div class="flex flex-col items-center gap-2 text-indigo-300">
                      <Film class="w-10 h-10" />
                      <span class="text-[11px] font-semibold">Video MP4</span>
                    </div>
                  {:else}
                    <ImageIcon class="w-10 h-10 text-emerald-400" />
                  {/if}
                  <span class="absolute top-2 left-2 px-2 py-0.5 rounded bg-slate-950/85 text-[10px] font-bold uppercase text-indigo-300 border border-white/10">
                    {item.platform} • {item.kind}
                  </span>
                </button>

                <div class="p-3.5 space-y-2.5 flex-1 flex flex-col justify-between">
                  <div>
                    <div class="text-xs font-bold text-white truncate" title={item.filename}>{item.filename}</div>
                    <div class="text-[10px] text-slate-400 mt-0.5">
                      {formatBytes(item.size_bytes)} • {formatDate(item.created_at)}
                    </div>
                  </div>

                  <div class="flex flex-wrap items-center gap-1.5 pt-2 border-t border-white/[0.06]">
                    <button
                      type="button"
                      on:click={() => openGalleryViewer(item)}
                      class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-white flex items-center gap-1 cursor-pointer"
                    >
                      <Eye class="w-3 h-3" />
                      <span>Preview</span>
                    </button>
                    <button
                      type="button"
                      on:click={() => handleOpenFolder(item.file_path)}
                      class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-200 flex items-center gap-1 cursor-pointer"
                    >
                      <ExternalLink class="w-3 h-3" />
                      <span>Folder</span>
                    </button>
                    {#if item.kind === "mp3"}
                      <button
                        type="button"
                        on:click={() => sendMp3ToSoundboard(item)}
                        class="px-2.5 py-1 rounded-lg bg-pink-500/20 hover:bg-pink-500/30 text-[11px] text-pink-200 cursor-pointer"
                      >
                        Soundboard
                      </button>
                    {/if}
                    <button
                      type="button"
                      on:click={() => sendToTransfer(item.file_path)}
                      class="px-2.5 py-1 rounded-lg bg-indigo-500/20 hover:bg-indigo-500/30 text-[11px] text-indigo-200 flex items-center gap-1 cursor-pointer"
                    >
                      <Send class="w-3 h-3" />
                      <span>Share</span>
                    </button>
                    <button
                      type="button"
                      on:click={() => handleDeleteGalleryItem(item.id)}
                      class="ml-auto p-1 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                      title="Hapus dari gallery"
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
    {/if}
  </div>
</div>

<!-- Preview & Download Modal -->
{#if dlModalOpen && dlInspect}
  {@const activeItem = dlInspect.items[dlSelectedIdx] || dlInspect.items[0]}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-slate-950/85 backdrop-blur-md flex items-center justify-center p-4"
    on:click|self={() => !dlDownloading && (dlModalOpen = false)}
  >
    <div class="w-full max-w-xl rounded-2xl bg-slate-900 border border-indigo-500/40 shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
      <div class="px-5 py-3.5 border-b border-slate-800 flex items-center justify-between gap-2">
        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <span class="px-2 py-0.5 rounded text-[10px] font-mono font-bold uppercase bg-indigo-500/20 text-indigo-300">
              {dlInspect.platform}
            </span>
            <h3 class="text-sm font-bold text-white truncate">{dlInspect.title}</h3>
          </div>
          {#if dlInspect.author || dlInspect.duration_sec}
            <div class="text-[11px] text-slate-400 mt-0.5">
              {dlInspect.author || ""} {dlInspect.duration_sec ? `• ${Math.round(dlInspect.duration_sec)}s` : ""}
            </div>
          {/if}
        </div>
        <button
          type="button"
          disabled={dlDownloading}
          on:click={() => (dlModalOpen = false)}
          class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-white cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <div class="p-5 overflow-y-auto space-y-4">
        {#if activeItem}
          <div class="rounded-xl bg-slate-950 border border-slate-800 overflow-hidden flex items-center justify-center max-h-80">
            {#if activeItem.kind === "image" || activeItem.kind === "gif"}
              <img
                src={dlPreviewDataUrls[activeItem.id] || activeItem.preview_url}
                alt={activeItem.title}
                class="max-h-80 object-contain"
              />
            {:else if dlPreviewDataUrls["thumb"] || dlInspect.thumbnail}
              <img
                src={dlPreviewDataUrls["thumb"] || dlInspect.thumbnail || ""}
                alt={dlInspect.title}
                class="max-h-72 object-contain"
              />
            {:else}
              <div class="p-8 text-xs text-slate-400">Preview siap diunduh ({activeItem.ext.toUpperCase()})</div>
            {/if}
          </div>
        {/if}

        {#if dlInspect.items.length > 1}
          <div class="flex items-center gap-2 overflow-x-auto pb-1">
            {#each dlInspect.items as it, idx}
              <button
                type="button"
                on:click={() => {
                  dlSelectedIdx = idx;
                  dlMode = it.kind === "gif" ? "gif" : it.kind === "video" ? "video" : "image";
                }}
                class="w-14 h-14 rounded-lg border overflow-hidden shrink-0 cursor-pointer {dlSelectedIdx === idx
                  ? 'border-indigo-400 ring-2 ring-indigo-500/40'
                  : 'border-slate-700 opacity-70 hover:opacity-100'}"
              >
                <img
                  src={dlPreviewDataUrls[it.id] || it.preview_url}
                  alt={it.id}
                  class="w-full h-full object-cover"
                />
              </button>
            {/each}
          </div>
        {/if}

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <div>
            <label class="block text-[10px] font-semibold text-slate-400 uppercase mb-1">Format Download</label>
            <select
              bind:value={dlMode}
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
            >
              {#if activeItem?.kind === "image"}
                <option value="image">Image ({activeItem.ext.toUpperCase()})</option>
              {:else if activeItem?.kind === "gif"}
                <option value="gif">GIF Animation</option>
              {:else}
                <option value="video">Video (MP4)</option>
                {#if dlInspect.supports_mp3}
                  <option value="mp3">Audio Only (MP3)</option>
                {/if}
              {/if}
            </select>
          </div>
          {#if dlMode === "video" && dlInspect.video_qualities.length > 0}
            <div>
              <label class="block text-[10px] font-semibold text-slate-400 uppercase mb-1">Resolusi Video</label>
              <select
                bind:value={dlQuality}
                class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white"
              >
                {#each dlInspect.video_qualities as q}
                  <option value={q}>{q}</option>
                {/each}
              </select>
            </div>
          {/if}
        </div>

        {#if dlError}
          <div class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300">
            {dlError}
          </div>
        {/if}
      </div>

      <div class="px-5 py-3.5 border-t border-slate-800 flex items-center justify-between gap-3">
        <span class="text-[11px] text-slate-400">
          {dlDownloading ? `Mengunduh... ${dlProgressPct}%` : `Tipe: ${dlMode.toUpperCase()}`}
        </span>
        <div class="flex items-center gap-2">
          <button
            type="button"
            disabled={dlDownloading}
            on:click={() => (dlModalOpen = false)}
            class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-200 cursor-pointer"
          >
            Batal
          </button>
          {#if dlInspect.items.length > 1}
            <button
              type="button"
              disabled={dlDownloading}
              on:click={handleDownloadAllSlides}
              class="px-3.5 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white text-xs font-bold flex items-center gap-1.5 cursor-pointer"
            >
              <Download class="w-3.5 h-3.5" />
              <span>Download Semua ({dlInspect.items.length})</span>
            </button>
          {/if}
          <button
            type="button"
            disabled={dlDownloading}
            on:click={handleConfirmDownload}
            class="px-4 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white text-xs font-bold flex items-center gap-1.5 cursor-pointer"
          >
            <Download class="w-3.5 h-3.5" />
            <span>{dlDownloading ? `Downloading ${dlProgressPct}%...` : "Download & Simpan ke Gallery"}</span>
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<!-- Gallery Lightbox Viewer Modal -->
{#if galleryViewerItem}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-slate-950/90 backdrop-blur-md flex items-center justify-center p-4"
    on:click|self={() => (galleryViewerItem = null)}
  >
    <div class="w-full max-w-2xl rounded-2xl bg-slate-900 border border-white/15 shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
      <div class="px-5 py-3 border-b border-slate-800 flex items-center justify-between gap-2">
        <div class="min-w-0">
          <div class="text-sm font-bold text-white truncate">{galleryViewerItem.filename}</div>
          <div class="text-[11px] text-slate-400">{galleryViewerItem.file_path}</div>
        </div>
        <button
          type="button"
          on:click={() => (galleryViewerItem = null)}
          class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-white cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
      <div class="p-5 overflow-y-auto flex items-center justify-center bg-slate-950/60">
        {#if galleryViewerDataUrl}
          {#if galleryViewerItem.kind === "image" || galleryViewerItem.kind === "gif"}
            <img src={galleryViewerDataUrl} alt={galleryViewerItem.filename} class="max-h-[65vh] object-contain rounded-lg" />
          {:else if galleryViewerItem.kind === "video"}
            <!-- svelte-ignore a11y-media-has-caption -->
            <video src={galleryViewerDataUrl} controls autoplay class="max-h-[65vh] w-full rounded-lg"></video>
          {:else if galleryViewerItem.kind === "mp3"}
            <audio src={galleryViewerDataUrl} controls autoplay class="w-full"></audio>
          {/if}
        {:else}
          <div class="text-xs text-slate-400 py-8">Memuat preview...</div>
        {/if}
      </div>
      <div class="px-5 py-3 border-t border-slate-800 flex items-center justify-end gap-2">
        <button
          type="button"
          on:click={() => galleryViewerItem && handleOpenFolder(galleryViewerItem.file_path)}
          class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-white cursor-pointer"
        >
          Buka Folder
        </button>
        <button
          type="button"
          on:click={() => galleryViewerItem && sendToTransfer(galleryViewerItem.file_path)}
          class="px-3.5 py-2 rounded-xl bg-indigo-600 hover:bg-indigo-500 text-xs font-bold text-white cursor-pointer"
        >
          Share via Transfer
        </button>
      </div>
    </div>
  </div>
{/if}
