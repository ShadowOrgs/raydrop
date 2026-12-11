Tugasmu adalah meng-upgrade fitur AI Chat (RayBot) di repositori Raydrop ini menjadi Full Autonomous Coding Agent yang setara dengan Claude Code/Codex, namun dirancang khusus agar sangat hemat biaya token saat menggunakan API pay-as-you-go (seperti DeepSeek V4.1 Flash, Kimi K3.1 Pro, dan OpenRouter).

Sebelum menulis kode apa pun, lakukan eksplorasi terlebih dahulu terhadap struktur codebase RayBot yang sudah ada di `src-tauri/` (terutama modul RayBot, MCP tools `project_*` / `code_*`, dan LLM provider client) serta UI RayBot di `src/` (Svelte 5).

Setelah memahami arsitektur saat ini, implementasikan upgrade berikut secara terstruktur:

### 1. Autonomous ReAct Agent Loop & Safety (`src-tauri/`)
- Ubah alur chat satu arah menjadi multi-step ReAct agentic loop (`Think -> Tool Call -> Observe -> Repeat`) dengan batas aman maksimal 20 iterasi per task, serta mekanisme pembatalan (`CancellationToken`) yang terhubung ke tombol **Stop Agent** di UI.
- Tambahkan **Git Auto-Checkpoint**: sebelum agen mulai memodifikasi file pertama kali dalam satu task, buat snapshot otomatis (misal `git stash create` atau commit/backup state sementara) dan sediakan Tauri command untuk **1-Click Undo/Rollback** dari UI.
- Tambahkan mode eksekusi di RayBot:
  1. **Safe Mode**: Meminta konfirmasi user di UI sebelum menjalankan perintah terminal (`terminal_exec`) atau menghapus file.
  2. **Auto-Edit / YOLO Mode**: Menjalankan edit file dan build/test check secara otomatis sampai selesai.

### 2. Core Coding Tools yang Hemat Token (`src-tauri/`)
Lengkapi MCP/internal tools `project_*` dan `code_*` yang sudah ada dengan spesifikasi berikut:
- `code_apply_patch`: Edit file menggunakan blok `SEARCH / REPLACE` (toleran terhadap indentasi/whitespace) dengan validasi keunikan match. **Larang** model menulis ulang seluruh isi file jika hanya mengedit sebagian baris.
- `code_read_lines`: Membaca file dengan parameter wajib `start_line` dan `end_line` (maksimal 250 baris per panggilan) agar model tidak menyedot seluruh file besar ke context.
- `code_grep_search`: Pencarian teks/simbol cepat di workspace proyek (menggunakan `rg` jika tersedia atau fallback walkdir Rust) yang hanya mengembalikan path file, nomor baris, dan cuplikan singkat.
- `terminal_exec`: Menjalankan perintah shell di root proyek aktif dengan timeout 45 detik. **Wajib potong output**: jika stdout/stderr lebih dari 80 baris, kembalikan 20 baris awal + 60 baris terakhir saja agar log error panjang tidak membakar ribuan token.

### 3. Arsitektur Penghemat Token & Prompt Caching (`src-tauri/`)
- **Static Prefix untuk Prompt Caching**: Pisahkan struktur `messages` yang dikirim ke API provider menjadi bagian statis di paling atas (`System Prompt` + `Tool Definitions` + `Compact Repo Map/Struktur Folder`) dan riwayat percakapan dinamis di bagian bawah, sehingga selalu memicu *cache hit* pada API DeepSeek/OpenRouter.
- **Sliding Window & Old Tool Output Pruning**: Sebelum mengirim request API pada iterasi berikutnya, ringkas/pangkas `tool_result` dari giliran lama (lebih dari 3 langkah ke belakang) menjadi placeholder singkat seperti `"[Output tool sebelumnya diringkas untuk menghemat token]"` sementara hasil langkah terbaru tetap utuh.
- **Compact System Prompt**: Buat system prompt khusus coding agent yang ringkas, tegas menggunakan `code_apply_patch`, tidak bertele-tele dalam penjelasan teks, dan selalu memverifikasi hasil perubahan dengan menjalankan linter/build check (`cargo check` / `npm run check`).

### 4. Dual-Model Routing & Pemantau Biaya di UI (`src/` Svelte 5 & `src-tauri/`)
- Tambahkan konfigurasi **Dual-Model Routing** di pengaturan RayBot:
  - **Worker / Fast Model** (default untuk eksekusi harian, baca file, edit patch, dan perintah terminal; misal `deepseek-flash`).
  - **Architect / Pro Model** (opsional/toggle di chat input untuk perencanaan fitur kompleks atau deep debugging; misal `kimi-k3.1-pro` atau `deepseek-v4-pro`).
- Tampilkan indikator **Token Usage & Estimasi Biaya Real-Time** (dalam USD & konversi Rupiah, termasuk indikator *Cache Hit*) di setiap pesan/sesi RayBot berdasarkan data `usage` dari response API.
- Tampilkan visualisasi langkah agen secara ringkas di UI Svelte 5 (accordion/collapsible step untuk pemanggilan tool, diff preview hijau/merah untuk `code_apply_patch`, tombol **Approve/Reject** pada Safe Mode, tombol **Stop**, dan tombol **Undo Changes**).

### Aturan Pengerjaan:
1. Ikuti konvensi kode yang sudah ada di proyek ini (Rust async Tokio/SQLite di `src-tauri`, Svelte 5 Runes + Tailwind CSS di `src`).
2. Pastikan kode dikompilasi bersih tanpa error (`cargo check` dan `npm run check` / `vite build`).
3. Mulai dengan memetakan file-file RayBot yang relevan dan ajukan rencana perubahan file-per-file sebelum mengeksekusi modifikasi.
