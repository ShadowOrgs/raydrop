<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { open as openExternal } from "@tauri-apps/plugin-shell";
  import { Terminal as XTerm } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import "@xterm/xterm/css/xterm.css";
  import { notifyToast } from "../stores/presence";
  import { contacts } from "../stores/contacts";
  import { appSettings, cloudMyDevices, cloudContacts } from "../stores/state";
  import {
    Terminal,
    Database,
    Activity,
    Plus,
    Trash2,
    Edit3,
    Play,
    Square,
    Copy,
    ClipboardPaste,
    RefreshCw,
    Download,
    Upload,
    Clock,
    HeartPulse,
    Server,
    FolderPlus,
    ExternalLink,
    Share2,
    Loader2,
    X,
    Maximize2,
    Minimize2,
    SlidersHorizontal,
  } from "lucide-svelte";

  let activeSubTab: "ssh" | "db" | "uptime" = "ssh";

  // ===================== STAGE 1: SSH =====================
  interface SshGroup {
    id: string;
    name: string;
    color: string;
  }
  interface SshServer {
    id: string;
    group_id: string;
    name: string;
    host: string;
    port: number;
    username: string;
    auth_type: string;
    password: string;
    private_key_path: string;
    notes: string;
  }
  interface SshServerHealth {
    server_id: string;
    kernel: string;
    uptime: string;
    cpu_cores: number;
    load_1m: number;
    load_5m: number;
    ram_used_mb: number;
    ram_total_mb: number;
    disk_used_mb: number;
    disk_total_mb: number;
  }

  let sshGroups: SshGroup[] = [];
  let sshServers: SshServer[] = [];
  let selectedSshGroupId = "";
  let sshHealth: SshServerHealth | null = null;
  let checkingSshHealthId = "";

  // Terminal tabs
  interface SshTermTab {
    sessionId: string;
    server: SshServer;
    status: "connected" | "disconnected" | "connecting";
  }
  let termTabs: SshTermTab[] = [];
  let activeTermId = "";
  let termPanelEl: HTMLDivElement | null = null;
  let isTermFullscreen = false;
  const termInstances = new Map<string, { term: XTerm; fit: FitAddon }>();
  let connectingSshId = "";
  let testingSsh = false;
  let sshTestResult: { ok: boolean; msg: string } | null = null;
  let unlistenSshOut: UnlistenFn | null = null;
  let unlistenSshStatus: UnlistenFn | null = null;

  // Modals for SSH
  let showGroupModal = false;
  let groupForm = { id: "", name: "", color: "#06b6d4" };
  let showServerModal = false;
  let serverForm = {
    id: "",
    group_id: "",
    name: "",
    host: "",
    port: 22,
    username: "root",
    auth_type: "password",
    password: "",
    private_key_path: "",
    notes: "",
  };

  async function loadSshWorkspace() {
    try {
      const res = await invoke<{ groups: SshGroup[]; servers: SshServer[] }>("ssh_list_workspace");
      sshGroups = res.groups;
      sshServers = res.servers;
    } catch (e) {
      notifyToast("SSH Error", String(e), "rose");
    }
  }

  async function saveSshGroup() {
    try {
      await invoke("ssh_save_group", {
        id: groupForm.id || null,
        name: groupForm.name,
        color: groupForm.color,
      });
      showGroupModal = false;
      await loadSshWorkspace();
      notifyToast("SSH Group", "Group berhasil disimpan", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function deleteSshGroup(g: SshGroup) {
    try {
      await invoke("ssh_delete_group", { id: g.id });
      if (selectedSshGroupId === g.id) {
        selectedSshGroupId = "";
      }
      await loadSshWorkspace();
      notifyToast("SSH Group Dihapus", `Group '${g.name}' telah dihapus.`, "amber");
    } catch (e) {
      notifyToast("Gagal Hapus Group", String(e), "rose");
    }
  }

  async function saveSshServer() {
    try {
      await invoke("ssh_save_server", {
        input: {
          ...serverForm,
          id: serverForm.id || null,
          port: Number(serverForm.port) || 22,
        },
      });
      showServerModal = false;
      await loadSshWorkspace();
      notifyToast("SSH Server", "Server config berhasil disimpan", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function deleteSshServer(id: string) {
    await invoke("ssh_delete_server", { id });
    await loadSshWorkspace();
  }

  async function testSshConnection() {
    testingSsh = true;
    sshTestResult = null;
    try {
      const msg = await invoke<string>("ssh_test_connection", {
        input: {
          ...serverForm,
          id: serverForm.id || null,
          port: Number(serverForm.port) || 22,
        },
      });
      sshTestResult = { ok: true, msg };
      notifyToast("SSH Test OK", msg, "emerald");
    } catch (e) {
      sshTestResult = { ok: false, msg: String(e) };
      notifyToast("SSH Test Failed", String(e), "rose", 5000);
    } finally {
      testingSsh = false;
    }
  }

  async function connectSshServer(srv: SshServer) {
    connectingSshId = srv.id;
    try {
      const sessionId = await invoke<string>("ssh_connect", {
        serverId: srv.id,
        cols: 100,
        rows: 30,
      });
      termTabs = [...termTabs, { sessionId, server: srv, status: "connected" }];
      activeTermId = sessionId;
      await tick();
      fitActiveTerminal();
      notifyToast("SSH Connected", `${srv.username}@${srv.host}`, "emerald");
    } catch (e) {
      notifyToast("SSH Connect Failed", String(e), "rose", 6000);
    } finally {
      connectingSshId = "";
    }
  }

  function fitActiveTerminal() {
    if (!activeTermId) return;
    const entry = termInstances.get(activeTermId);
    if (!entry) return;
    setTimeout(() => {
      try {
        entry.fit.fit();
        entry.term.focus();
      } catch (_) {}
    }, 30);
  }

  async function toggleTermFullscreen() {
    if (!isTermFullscreen) {
      isTermFullscreen = true;
      try {
        await termPanelEl?.requestFullscreen?.();
      } catch (_) {}
    } else {
      isTermFullscreen = false;
      if (document.fullscreenElement) {
        await document.exitFullscreen?.().catch(() => {});
      }
    }
    await tick();
    fitActiveTerminal();
  }

  function attachXterm(node: HTMLDivElement, sessionId: string) {
    let entry = termInstances.get(sessionId);
    if (!entry) {
      const term = new XTerm({
        cursorBlink: true,
        fontSize: 13,
        fontFamily: "Consolas, 'Cascadia Mono', monospace",
        theme: {
          background: "#050912",
          foreground: "#e2e8f0",
          cursor: "#22d3ee",
        },
      });
      const fit = new FitAddon();
      term.loadAddon(fit);
      term.registerLinkProvider({
        provideLinks(bufferLineNumber, callback) {
          const line = term.buffer.active.getLine(bufferLineNumber - 1);
          if (!line) {
            callback(undefined);
            return;
          }
          const lineText = line.translateToString(true);
          const urlRegex = /https?:\/\/[^\s"'<>()\[\]{}]+/g;
          const links: Array<{
            range: { start: { x: number; y: number }; end: { x: number; y: number } };
            text: string;
            activate: (ev: MouseEvent, text: string) => void;
          }> = [];
          let m: RegExpExecArray | null;
          while ((m = urlRegex.exec(lineText)) !== null) {
            let url = m[0].replace(/[.,;:!?]+$/, "");
            if (!url) continue;
            const startX = m.index + 1;
            const endX = startX + url.length - 1;
            links.push({
              range: {
                start: { x: startX, y: bufferLineNumber },
                end: { x: endX, y: bufferLineNumber },
              },
              text: url,
              activate(ev, text) {
                if (ev.ctrlKey || ev.metaKey) {
                  invoke("open_external_url", { url: text }).catch(() => openExternal(text).catch(() => {}));
                }
              },
            });
          }
          callback(links.length > 0 ? links : undefined);
        },
      });
      term.attachCustomKeyEventHandler((ev) => {
        if (ev.type === "keydown" && ev.ctrlKey && ev.shiftKey && ev.code === "KeyC") {
          ev.preventDefault();
          ev.stopPropagation();
          copyTerminalSelection();
          return false;
        }
        if (ev.type === "keydown" && ev.ctrlKey && ev.shiftKey && ev.code === "KeyV") {
          ev.preventDefault();
          ev.stopPropagation();
          pasteToTerminal();
          return false;
        }
        return true;
      });
      term.onData((data) => {
        const bytes = new TextEncoder().encode(data);
        let bin = "";
        for (const b of bytes) bin += String.fromCharCode(b);
        const b64 = btoa(bin);
        invoke("ssh_send_input", { sessionId, dataB64: b64 }).catch(() => {});
      });
      term.onResize(({ cols, rows }) => {
        invoke("ssh_resize", { sessionId, cols, rows }).catch(() => {});
      });
      entry = { term, fit };
      termInstances.set(sessionId, entry);
      term.open(node);
      setTimeout(() => {
        try {
          fit.fit();
          term.focus();
        } catch (_) {}
      }, 40);
    }
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(() => {
        if (node.clientWidth > 0 && node.clientHeight > 0) {
          try {
            entry?.fit.fit();
          } catch (_) {}
        }
      });
      ro.observe(node);
    }
    return {
      destroy() {
        ro?.disconnect();
      },
    };
  }

  async function selectTermTab(sessionId: string) {
    activeTermId = sessionId;
    await tick();
    fitActiveTerminal();
  }

  async function closeTermTab(sessionId: string) {
    await invoke("ssh_disconnect", { sessionId }).catch(() => {});
    const inst = termInstances.get(sessionId);
    inst?.term.dispose();
    termInstances.delete(sessionId);
    termTabs = termTabs.filter((t) => t.sessionId !== sessionId);
    if (activeTermId === sessionId) {
      activeTermId = termTabs[0]?.sessionId || "";
      if (activeTermId) {
        await tick();
        fitActiveTerminal();
      }
    }
  }

  async function copyTerminalSelection() {
    const inst = termInstances.get(activeTermId);
    const sel = inst?.term.getSelection() || "";
    if (!sel) {
      notifyToast("Terminal", "Pilih teks di terminal terlebih dahulu", "amber");
      return;
    }
    await navigator.clipboard.writeText(sel);
    notifyToast("Copied", "Teks terminal disalin ke clipboard", "cyan");
  }

  let isPastingTerminal = false;
  async function pasteToTerminal() {
    if (!activeTermId || isPastingTerminal) return;
    isPastingTerminal = true;
    try {
      const text = await navigator.clipboard.readText();
      if (!text) return;
      const inst = termInstances.get(activeTermId);
      if (inst) {
        inst.term.paste(text);
        inst.term.focus();
      } else {
        const bytes = new TextEncoder().encode(text);
        let bin = "";
        for (const b of bytes) bin += String.fromCharCode(b);
        await invoke("ssh_send_input", { sessionId: activeTermId, dataB64: btoa(bin) });
      }
    } finally {
      setTimeout(() => {
        isPastingTerminal = false;
      }, 150);
    }
  }

  async function checkSshHealth(srv: SshServer) {
    checkingSshHealthId = srv.id;
    try {
      sshHealth = await invoke<SshServerHealth>("ssh_check_server_health", { serverId: srv.id });
    } catch (e) {
      notifyToast("Health Check Failed", String(e), "rose");
    } finally {
      checkingSshHealthId = "";
    }
  }

  // ===================== STAGE 2: DATABASE MANAGER =====================
  interface DbGroup {
    id: string;
    name: string;
    color: string;
  }
  interface DbConnection {
    id: string;
    group_id: string;
    name: string;
    db_type: string;
    host: string;
    port: number;
    username: string;
    password: string;
    database_name: string;
    ssh_server_id: string;
    admin_tool: string;
    backup_dir: string;
  }
  interface DbSchedule {
    id: string;
    connection_id: string;
    interval_minutes: number;
    cron_expr?: string;
    keep_last: number;
    enabled: boolean;
    last_run_at: number;
    last_status: string;
  }
  interface DbBackupRecord {
    id: string;
    connection_id: string;
    file_path: string;
    size_bytes: number;
    status: string;
    created_at: number;
  }
  interface DbToolsStatus {
    tools_dir: string;
    mysql_client: string | null;
    mysqldump_client: string | null;
    psql_client: string | null;
    pg_dump_client: string | null;
    sqlite_client: string | null;
    php_bin: string | null;
    adminer_installed: boolean;
    phpmyadmin_installed: boolean;
    pgweb_bin: string | null;
    mysql_server_installed: boolean;
    postgres_server_installed: boolean;
    mysql_server_running: boolean;
    postgres_server_running: boolean;
    mysql_server_port: number;
    postgres_server_port: number;
    running_admins: Array<{ connection_id: string; tool: string; port: number; url: string }>;
  }
  interface DbHealth {
    connection_id: string;
    ok: boolean;
    latency_ms: number;
    version: string;
    uptime_secs: number;
    active_connections: number;
    table_count: number;
    size_mb: number;
    message: string;
  }

  let dbGroups: DbGroup[] = [];
  let selectedDbGroupId = "";
  let showDbGroupModal = false;
  let dbGroupForm = { id: "", name: "", color: "#10b981" };
  let dbConns: DbConnection[] = [];
  let dbSchedules: DbSchedule[] = [];
  let dbHistory: DbBackupRecord[] = [];
  let dbTools: DbToolsStatus | null = null;
  let installingTools: Record<string, boolean> = {};
  let localServerBusy = "";
  let localMysqlPort = 3306;
  let localPostgresPort = 5432;
  let dbHealthMap: Record<string, DbHealth> = {};
  let checkingDbId = "";
  let backingUpDbIds: Record<string, boolean> = {};
  let launchingDbId = "";
  let restoringDbId = "";
  let showDbToolsPanel = false;
  let showPhpSettingsModal = false;
  let savingPhpSettings = false;
  let phpSettings = {
    upload_max_filesize: "2048M",
    post_max_size: "2048M",
    memory_limit: "2048M",
    max_execution_time: 600,
    max_input_time: 600,
    display_errors: false,
  };
  let activeBackupDb: DbConnection | null = null;
  let activeSchedDb: DbConnection | null = null;

  let showDbModal = false;
  let dbTestBusy = false;
  let dbCreateBusy = false;
  let dbModalStatus: { ok: boolean; server_ok?: boolean; db_exists?: boolean; message: string } | null = null;
  let dbForm = {
    id: "",
    group_id: "",
    name: "",
    db_type: "mysql",
    host: "127.0.0.1",
    port: 3306,
    username: "root",
    password: "",
    database_name: "",
    ssh_server_id: "",
    admin_tool: "adminer",
    backup_dir: "",
  };

  const CRON_PRESETS = [
    "* * * * *",
    "*/15 * * * *",
    "0 * * * *",
    "0 0 * * *",
    "0 0 * * 0",
    "0 0 1 * *",
    "0 0 * * 1-5",
  ];

  let showSchedModal = false;
  let schedForm = {
    id: "",
    connection_id: "",
    cronPreset: "0 0 * * *",
    cron_expr: "0 0 * * *",
    interval_minutes: 1440,
    keep_last: 7,
    enabled: true,
  };

  function openEditSchedule(sc: DbSchedule) {
    const expr = (sc.cron_expr || "").trim() || "0 0 * * *";
    schedForm = {
      id: sc.id,
      connection_id: sc.connection_id,
      cronPreset: CRON_PRESETS.includes(expr) ? expr : "custom",
      cron_expr: expr,
      interval_minutes: sc.interval_minutes || 1440,
      keep_last: sc.keep_last || 7,
      enabled: sc.enabled,
    };
    showSchedModal = true;
  }

  async function loadDbOverview() {
    try {
      const ov = await invoke<{
        groups: DbGroup[];
        connections: DbConnection[];
        schedules: DbSchedule[];
        history: DbBackupRecord[];
        tools: DbToolsStatus;
      }>("dbm_list_overview");
      dbGroups = ov.groups || [];
      dbConns = ov.connections;
      dbSchedules = ov.schedules;
      dbHistory = ov.history;
      dbTools = ov.tools;
    } catch (e) {
      notifyToast("DB Error", String(e), "rose");
    }
  }

  async function saveDbGroup() {
    try {
      await invoke("dbm_save_group", {
        id: dbGroupForm.id || null,
        name: dbGroupForm.name,
        color: dbGroupForm.color,
      });
      showDbGroupModal = false;
      await loadDbOverview();
      notifyToast("Database Group", "Group berhasil disimpan", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function deleteDbGroup(g: DbGroup) {
    try {
      await invoke("dbm_delete_group", { id: g.id });
      if (selectedDbGroupId === g.id) {
        selectedDbGroupId = "";
      }
      await loadDbOverview();
      notifyToast("Database Group Dihapus", `Group '${g.name}' telah dihapus.`, "amber");
    } catch (e) {
      notifyToast("Gagal Hapus Group", String(e), "rose");
    }
  }

  async function openPhpSettings() {
    try {
      phpSettings = await invoke<typeof phpSettings>("dbm_get_php_settings");
    } catch (_) {}
    showPhpSettingsModal = true;
  }

  async function savePhpSettings() {
    savingPhpSettings = true;
    try {
      phpSettings = await invoke<typeof phpSettings>("dbm_save_php_settings", {
        settings: {
          ...phpSettings,
          max_execution_time: Number(phpSettings.max_execution_time) || 600,
          max_input_time: Number(phpSettings.max_input_time) || 600,
        },
      });
      showPhpSettingsModal = false;
      notifyToast(
        "PHP Settings Disimpan",
        "Limit upload/import PHP diperbarui. Tutup & buka ulang phpMyAdmin/Adminer jika sedang berjalan.",
        "emerald",
        5000,
      );
    } catch (e) {
      notifyToast("Gagal Simpan PHP Settings", String(e), "rose");
    } finally {
      savingPhpSettings = false;
    }
  }

  async function installDbTool(toolId: string) {
    installingTools = { ...installingTools, [toolId]: true };
    try {
      dbTools = await invoke<DbToolsStatus>("dbm_install_tool", { toolId });
      notifyToast("Tool Installed", `${toolId} berhasil diinstall`, "emerald");
    } catch (e) {
      notifyToast("Install Failed", String(e), "rose", 6000);
    } finally {
      installingTools = { ...installingTools, [toolId]: false };
    }
  }

  async function toggleLocalDbServer(engine: "mysql" | "postgres", currentlyRunning: boolean) {
    localServerBusy = engine;
    try {
      if (currentlyRunning) {
        dbTools = await invoke<DbToolsStatus>("dbm_stop_local_server", { engine });
        notifyToast("Local DB Stopped", `${engine === "mysql" ? "MySQL" : "PostgreSQL"} server dihentikan`, "emerald");
      } else {
        const port = engine === "mysql" ? Number(localMysqlPort) || 3306 : Number(localPostgresPort) || 5432;
        dbTools = await invoke<DbToolsStatus>("dbm_start_local_server", { engine, port });
        await loadDbOverview();
        notifyToast(
          "Local DB Running",
          `${engine === "mysql" ? "MySQL" : "PostgreSQL"} aktif di 127.0.0.1:${port}`,
          "emerald",
        );
      }
    } catch (e) {
      notifyToast("Local DB Error", String(e), "rose", 6000);
    } finally {
      localServerBusy = "";
    }
  }

  function defaultPortForDbType(t: string): number {
    if (t === "postgres" || t === "postgresql") return 5432;
    if (t === "sqlite") return 0;
    return 3306;
  }

  function defaultUserForDbType(t: string): string {
    if (t === "postgres" || t === "postgresql") return "postgres";
    if (t === "sqlite") return "";
    return "root";
  }

  function handleDbTypeChange(e: Event) {
    const nextType = (e.currentTarget as HTMLSelectElement).value;
    dbForm.db_type = nextType;
    const curPort = Number(dbForm.port) || 0;
    if (curPort === 0 || curPort === 3306 || curPort === 5432) {
      dbForm.port = defaultPortForDbType(nextType);
    }
    const curUser = (dbForm.username || "").trim();
    if (!curUser || curUser === "root" || curUser === "postgres") {
      dbForm.username = defaultUserForDbType(nextType);
    }
  }

  async function testDbConnConfig() {
    dbTestBusy = true;
    dbModalStatus = null;
    try {
      const res = await invoke<{
        ok: boolean;
        server_ok?: boolean;
        db_exists?: boolean;
        message: string;
      }>("dbm_test_connection", {
        input: {
          ...dbForm,
          id: dbForm.id || null,
          port: Number(dbForm.port) || defaultPortForDbType(dbForm.db_type),
          username: (dbForm.username || "").trim() || defaultUserForDbType(dbForm.db_type),
        },
      });
      dbModalStatus = res;
    } catch (e) {
      dbModalStatus = { ok: false, message: String(e) };
    } finally {
      dbTestBusy = false;
    }
  }

  async function createDbFromConfig(customInput?: any) {
    const payload = customInput || dbForm;
    if (!String(payload.database_name || "").trim()) {
      const msg = "Please enter a Database Name first.";
      if (!customInput) dbModalStatus = { ok: false, message: msg };
      notifyToast("Create DB", msg, "amber");
      return;
    }
    dbCreateBusy = true;
    try {
      const msg = await invoke<string>("dbm_create_database", {
        input: {
          ...payload,
          id: payload.id || null,
          port: Number(payload.port) || defaultPortForDbType(payload.db_type),
          username: (payload.username || "").trim() || defaultUserForDbType(payload.db_type),
        },
      });
      if (!customInput) {
        dbModalStatus = { ok: true, server_ok: true, db_exists: true, message: msg };
      }
      notifyToast("Create DB", msg, "emerald");
    } catch (e) {
      const err = String(e);
      if (!customInput) {
        dbModalStatus = { ok: false, message: err };
      }
      notifyToast("Create DB Failed", err, "rose", 6000);
    } finally {
      dbCreateBusy = false;
    }
  }

  async function saveDbConn() {
    try {
      await invoke("dbm_save_connection", {
        input: {
          ...dbForm,
          id: dbForm.id || null,
          port: Number(dbForm.port) || defaultPortForDbType(dbForm.db_type),
          username: (dbForm.username || "").trim() || defaultUserForDbType(dbForm.db_type),
        },
      });
      showDbModal = false;
      await loadDbOverview();
      notifyToast("Database", "Database config saved", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function launchDbAdmin(conn: DbConnection) {
    launchingDbId = conn.id;
    try {
      const res = await invoke<{ url: string; port: number; tool: string }>("dbm_launch_admin", {
        connectionId: conn.id,
      });
      await loadDbOverview();
      notifyToast("DB Admin Ready", `${res.tool} auto-login di port ${res.port}`, "cyan");
      try {
        await openExternal(res.url);
      } catch (_) {
        window.open(res.url, "_blank");
      }
    } catch (e) {
      notifyToast("Launch Admin Failed", String(e), "rose", 5000);
    } finally {
      launchingDbId = "";
    }
  }

  async function stopDbAdmin(connId: string) {
    await invoke("dbm_stop_admin", { connectionId: connId });
    await loadDbOverview();
  }

  async function checkDbHealth(connId: string) {
    checkingDbId = connId;
    try {
      const h = await invoke<DbHealth>("dbm_check_health", { connectionId: connId });
      dbHealthMap = { ...dbHealthMap, [connId]: h };
      notifyToast(
        h.ok ? "DB Healthy" : "DB Unreachable",
        h.ok ? `${h.version} • ${h.latency_ms}ms` : h.message,
        h.ok ? "emerald" : "rose"
      );
    } catch (e) {
      notifyToast("DB Health Error", String(e), "rose");
    } finally {
      checkingDbId = "";
    }
  }

  async function backupDbNow(connId: string) {
    if (backingUpDbIds[connId]) return;
    backingUpDbIds = { ...backingUpDbIds, [connId]: true };
    try {
      const rec = await invoke<DbBackupRecord>("dbm_backup_now", { connectionId: connId });
      await loadDbOverview();
      notifyToast("Backup Complete", `Saved .sql.gz (${Math.round(rec.size_bytes / 1024)} KB)`, "emerald");
    } catch (e) {
      notifyToast("Backup Failed", String(e), "rose", 6000);
    } finally {
      const next = { ...backingUpDbIds };
      delete next[connId];
      backingUpDbIds = next;
    }
  }

  async function restoreSpecificBackup(conn: DbConnection, filePath: string) {
    restoringDbId = conn.id;
    try {
      const msg = await invoke<string>("dbm_restore_backup", {
        connectionId: conn.id,
        filePath,
        allowNonEmpty: false,
      });
      notifyToast("Restore Complete", msg, "emerald");
    } catch (e: any) {
      const errStr = String(e);
      if (errStr.includes("SAFE_RESTORE_BLOCKED")) {
        notifyToast("Safe Restore Blocked", errStr, "amber", 8000);
      } else {
        notifyToast("Restore Failed", errStr, "rose", 6000);
      }
    } finally {
      restoringDbId = "";
    }
  }

  async function restoreDbFile(conn: DbConnection) {
    const picked = await openDialog({
      multiple: false,
      title: `Restore Backup to ${conn.database_name}`,
      filters: [{ name: "SQL / GZ Backup", extensions: ["gz", "sql"] }],
    });
    if (typeof picked !== "string" || !picked) return;
    await restoreSpecificBackup(conn, picked);
  }

  async function saveDbSchedule() {
    const finalCron = schedForm.cronPreset === "custom" ? schedForm.cron_expr.trim() : schedForm.cronPreset;
    try {
      await invoke("dbm_save_schedule", {
        id: schedForm.id || null,
        connectionId: schedForm.connection_id,
        intervalMinutes: Number(schedForm.interval_minutes) || 1440,
        cronExpr: finalCron,
        keepLast: Number(schedForm.keep_last) || 7,
        enabled: schedForm.enabled,
      });
      showSchedModal = false;
      await loadDbOverview();
      notifyToast("Schedule Saved", `Cron aktif: ${finalCron}`, "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  // ===================== STAGE 3: UPTIME MONITOR =====================
  interface UptimeGroup {
    id: string;
    name: string;
    color: string;
  }
  interface UptimeMonitor {
    id: string;
    group_id: string;
    name: string;
    monitor_type: string;
    target: string;
    interval_minutes: number;
    timeout_secs: number;
    expected_status: number;
    enabled: boolean;
    current_status: string;
    last_latency_ms: number;
    last_checked_at: number;
    last_error: string;
  }
  interface UptimeCheckRecord {
    id: number;
    monitor_id: string;
    status: string;
    latency_ms: number;
  }

  let uptimeGroups: UptimeGroup[] = [];
  let uptimeMonitors: UptimeMonitor[] = [];
  let uptimeChecks: UptimeCheckRecord[] = [];
  let selectedUptimeGroupId = "";
  let checkingMonitorId = "";

  let showUptimeGroupModal = false;
  let uptimeGroupForm = { id: "", name: "", color: "#10b981" };
  let showMonitorModal = false;
  let monitorForm = {
    id: "",
    group_id: "",
    name: "",
    monitor_type: "http",
    target: "https://",
    interval_minutes: 5,
    timeout_secs: 10,
    expected_status: 200,
    enabled: true,
  };

  async function loadUptimeOverview() {
    try {
      const ov = await invoke<{
        groups: UptimeGroup[];
        monitors: UptimeMonitor[];
        recent_checks: UptimeCheckRecord[];
      }>("uptime_list_overview");
      uptimeGroups = ov.groups;
      uptimeMonitors = ov.monitors;
      uptimeChecks = ov.recent_checks;
    } catch (e) {
      notifyToast("Uptime Error", String(e), "rose");
    }
  }

  async function saveUptimeGroup() {
    try {
      await invoke("uptime_save_group", {
        id: uptimeGroupForm.id || null,
        name: uptimeGroupForm.name,
        color: uptimeGroupForm.color,
      });
      showUptimeGroupModal = false;
      await loadUptimeOverview();
      notifyToast("Uptime Group", "Group disimpan", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function saveMonitor() {
    try {
      await invoke("uptime_save_monitor", {
        input: {
          ...monitorForm,
          id: monitorForm.id || null,
          interval_minutes: Number(monitorForm.interval_minutes) || 5,
          timeout_secs: Number(monitorForm.timeout_secs) || 10,
          expected_status: Number(monitorForm.expected_status) || 200,
        },
      });
      showMonitorModal = false;
      await loadUptimeOverview();
      notifyToast("Uptime Monitor", "Monitor berhasil disimpan", "emerald");
    } catch (e) {
      notifyToast("Error", String(e), "rose");
    }
  }

  async function checkMonitorNow(id: string) {
    checkingMonitorId = id;
    try {
      await invoke("uptime_check_now", { monitorId: id });
      await loadUptimeOverview();
    } catch (e) {
      notifyToast("Check Failed", String(e), "rose");
    } finally {
      checkingMonitorId = "";
    }
  }

  const SHARED_URLS_STORAGE_KEY = "raydrop_uptime_shared_urls";
  let publishingStatus = false;
  let unpublishingStatus = false;
  let sharedStatusUrls: Record<string, string> = {};
  try {
    const raw = localStorage.getItem(SHARED_URLS_STORAGE_KEY);
    if (raw) sharedStatusUrls = JSON.parse(raw) || {};
  } catch (_) {}

  $: activeShareKey = selectedUptimeGroupId || "all";
  $: sharedStatusUrl = sharedStatusUrls[activeShareKey] || "";

  function persistSharedStatusUrls() {
    try {
      localStorage.setItem(SHARED_URLS_STORAGE_KEY, JSON.stringify(sharedStatusUrls));
    } catch (_) {}
  }

  function getServerHttpBase(): string {
    const raw = $appSettings.signaling_url || "wss://stun.raydrop.web.id/ws";
    return raw
      .replace(/^wss:\/\//i, "https://")
      .replace(/^ws:\/\//i, "http://")
      .replace(/\/ws\/?$/i, "")
      .replace(/\/+$/, "");
  }

  function extractShareId(url: string): string | null {
    if (!url) return null;
    const idx = url.indexOf("/status/");
    if (idx === -1) return null;
    return url.slice(idx + 8).split(/[?#]/)[0] || null;
  }

  async function shareGroupStatusPage() {
    publishingStatus = true;
    try {
      const serverBaseUrl = getServerHttpBase();
      const key = activeShareKey;
      const existingShareId = extractShareId(sharedStatusUrls[key] || "");
      const url = await invoke<string>("uptime_publish_status_page", {
        groupId: selectedUptimeGroupId || null,
        serverBaseUrl,
        shareId: existingShareId,
      });
      sharedStatusUrls = { ...sharedStatusUrls, [key]: url };
      persistSharedStatusUrls();
      await navigator.clipboard.writeText(url).catch(() => {});
      notifyToast("Public Status URL Ready", `Disalin ke clipboard: ${url}`, "emerald", 6000);
    } catch (e) {
      notifyToast("Share Status Failed", String(e), "rose", 5000);
    } finally {
      publishingStatus = false;
    }
  }

  async function unshareGroupStatusPage() {
    if (unpublishingStatus) return;
    unpublishingStatus = true;
    try {
      const serverBaseUrl = getServerHttpBase();
      const key = activeShareKey;
      const existingShareId = extractShareId(sharedStatusUrls[key] || "");
      await invoke("uptime_unpublish_status_page", {
        groupId: selectedUptimeGroupId || null,
        serverBaseUrl,
        shareId: existingShareId,
      });
      const next = { ...sharedStatusUrls };
      delete next[key];
      sharedStatusUrls = next;
      persistSharedStatusUrls();
      notifyToast("Public Status URL Dihapus", "Link share status sudah dinonaktifkan dan tidak bisa diakses lagi.", "amber", 5000);
    } catch (e) {
      notifyToast("Hapus Share URL Gagal", String(e), "rose", 5000);
    } finally {
      unpublishingStatus = false;
    }
  }

  async function deleteUptimeGroup(g: UptimeGroup) {
    try {
      await invoke("uptime_delete_group", { id: g.id });
      if (sharedStatusUrls[g.id]) {
        const next = { ...sharedStatusUrls };
        delete next[g.id];
        sharedStatusUrls = next;
        persistSharedStatusUrls();
      }
      if (selectedUptimeGroupId === g.id) {
        selectedUptimeGroupId = "";
      }
      await loadUptimeOverview();
      notifyToast("Group Dihapus", `Group '${g.name}' telah dihapus.`, "amber");
    } catch (e) {
      notifyToast("Gagal Hapus Group", String(e), "rose");
    }
  }

  // ===================== DEVOPS CONFIG SHARING =====================
  interface ShareConfigTarget {
    itemType: "ssh" | "db" | "uptime";
    itemId: string;
    itemName: string;
    summary: string;
  }

  let shareModalTarget: ShareConfigTarget | null = null;
  let shareSearchQuery = "";
  let sendingDevopsShareId: string | null = null;
  let unlistenDevopsReceived: UnlistenFn | null = null;
  let unlistenDevopsAck: UnlistenFn | null = null;

  $: shareDeviceCandidates = (() => {
    const myId = $appSettings.device_id;
    const map = new Map<
      string,
      {
        device_id: string;
        name: string;
        subtitle: string;
        is_online: boolean;
        is_own: boolean;
        auto_accept: boolean;
      }
    >();

    for (const c of $contacts) {
      if (!c.device_id || c.device_id === myId || c.trust_level === "blocked") continue;
      map.set(c.device_id, {
        device_id: c.device_id,
        name: c.custom_name || c.alias_name || c.device_id,
        subtitle: c.is_own_device
          ? "Device Saya"
          : c.user_email || (c.network_type === "lan" ? "LAN Device" : "WAN Contact"),
        is_online: c.is_online,
        is_own: c.is_own_device,
        auto_accept: c.is_own_device || c.trust_level === "trusted_auto_accept",
      });
    }

    for (const d of $cloudMyDevices) {
      if (!d.device_id || d.device_id === myId) continue;
      if (!map.has(d.device_id)) {
        map.set(d.device_id, {
          device_id: d.device_id,
          name: d.device_name || d.device_id,
          subtitle: "Device Saya (Cloud)",
          is_online: d.is_online,
          is_own: true,
          auto_accept: true,
        });
      }
    }

    for (const g of $cloudContacts) {
      for (const d of g.devices || []) {
        if (!d.device_id || d.device_id === myId) continue;
        if (!map.has(d.device_id)) {
          map.set(d.device_id, {
            device_id: d.device_id,
            name: d.device_name || g.user_name || d.device_id,
            subtitle: g.user_email || "Cloud Contact",
            is_online: d.is_online,
            is_own: false,
            auto_accept: false,
          });
        }
      }
    }

    const q = shareSearchQuery.trim().toLowerCase();
    return Array.from(map.values())
      .filter((item) => {
        if (!q) return true;
        return (
          item.name.toLowerCase().includes(q) ||
          item.device_id.toLowerCase().includes(q) ||
          item.subtitle.toLowerCase().includes(q)
        );
      })
      .sort((a, b) => {
        if (a.is_online !== b.is_online) return a.is_online ? -1 : 1;
        if (a.is_own !== b.is_own) return a.is_own ? -1 : 1;
        return a.name.localeCompare(b.name);
      });
  })();

  function openShareConfigModal(
    itemType: "ssh" | "db" | "uptime",
    itemId: string,
    itemName: string,
    summary: string
  ) {
    shareModalTarget = { itemType, itemId, itemName, summary };
    shareSearchQuery = "";
    sendingDevopsShareId = null;
  }

  async function sendDevopsShare(targetDeviceId: string, targetName: string) {
    if (!shareModalTarget || sendingDevopsShareId) return;
    sendingDevopsShareId = targetDeviceId;
    try {
      await invoke("devops_share_config", {
        targetDeviceId,
        itemType: shareModalTarget.itemType,
        itemId: shareModalTarget.itemId,
      });
      notifyToast(
        "Config Dikirim",
        `'${shareModalTarget.itemName}' dikirim ke ${targetName}.`,
        "cyan",
        4000
      );
      shareModalTarget = null;
    } catch (e) {
      notifyToast("Gagal Share Config", String(e), "rose", 5000);
    } finally {
      sendingDevopsShareId = null;
    }
  }

  onMount(async () => {
    await Promise.all([loadSshWorkspace(), loadDbOverview(), loadUptimeOverview()]);
    unlistenDevopsReceived = await listen<{
      item_type: string;
      item_name: string;
      from_alias: string;
      auto_accepted: boolean;
    }>("devops_config_received", async (ev) => {
      const p = ev.payload;
      if (p.item_type === "ssh") await loadSshWorkspace();
      else if (p.item_type === "db") await loadDbOverview();
      else if (p.item_type === "uptime") await loadUptimeOverview();
      else await Promise.all([loadSshWorkspace(), loadDbOverview(), loadUptimeOverview()]);
    });
    unlistenDevopsAck = await listen<{
      share_id: string;
      accepted: boolean;
      item_name: string;
      peer_alias: string;
    }>("devops_share_ack", (ev) => {
      const p = ev.payload;
      if (p.accepted) {
        notifyToast(
          "Config Diterima",
          `${p.peer_alias} menerima config '${p.item_name}'.`,
          "emerald",
          4500
        );
      } else {
        notifyToast(
          "Config Ditolak",
          `${p.peer_alias} menolak config '${p.item_name}'.`,
          "amber",
          4500
        );
      }
    });
    unlistenSshOut = await listen<{ session_id: string; data_b64: string }>("ssh_output", (ev) => {
      const inst = termInstances.get(ev.payload.session_id);
      if (!inst) return;
      const bin = atob(ev.payload.data_b64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      inst.term.write(bytes);
    });
    unlistenSshStatus = await listen<{ session_id: string; status: string }>("ssh_status", (ev) => {
      termTabs = termTabs.map((t) =>
        t.sessionId === ev.payload.session_id
          ? { ...t, status: (ev.payload.status as any) || "disconnected" }
          : t
      );
    });
  });

  onDestroy(() => {
    if (unlistenSshOut) unlistenSshOut();
    if (unlistenSshStatus) unlistenSshStatus();
    if (unlistenDevopsReceived) unlistenDevopsReceived();
    if (unlistenDevopsAck) unlistenDevopsAck();
    for (const [, inst] of termInstances) {
      inst.term.dispose();
    }
    termInstances.clear();
  });
</script>

<svelte:window on:resize={fitActiveTerminal} />
<svelte:document
  on:fullscreenchange={() => {
    if (!document.fullscreenElement && isTermFullscreen) {
      isTermFullscreen = false;
      fitActiveTerminal();
    }
  }}
/>

<div class="h-full flex flex-col gap-3 overflow-hidden">
  <!-- Top Sub-Navigation -->
  <div class="bg-slate-900/80 border border-slate-800 rounded-2xl p-2 flex flex-wrap items-center justify-between gap-2 shrink-0">
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        on:click={() => (activeSubTab = "ssh")}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-bold transition cursor-pointer {activeSubTab === 'ssh'
          ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
          : 'text-slate-400 hover:text-white'}"
      >
        <Terminal class="w-3.5 h-3.5" />
        <span>SSH Terminal</span>
      </button>
      <button
        type="button"
        on:click={() => {
          activeSubTab = "db";
          loadDbOverview();
        }}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-bold transition cursor-pointer {activeSubTab === 'db'
          ? 'bg-indigo-500/20 text-indigo-300 border border-indigo-500/40'
          : 'text-slate-400 hover:text-white'}"
      >
        <Database class="w-3.5 h-3.5" />
        <span>Database Manager</span>
      </button>
      <button
        type="button"
        on:click={() => {
          activeSubTab = "uptime";
          loadUptimeOverview();
        }}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-bold transition cursor-pointer {activeSubTab === 'uptime'
          ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
          : 'text-slate-400 hover:text-white'}"
      >
        <Activity class="w-3.5 h-3.5" />
        <span>Uptime Monitor</span>
      </button>
    </div>

    <div class="text-[11px] text-slate-400 px-2">
      Keepalive SSH • On-Demand DB Tools • .sql.gz Auto-Backup • Uptime Alerts
    </div>
  </div>

  <!-- TAB 1: SSH TERMINAL & SERVERS -->
  {#if activeSubTab === "ssh"}
    <div class="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-3 overflow-hidden">
      <!-- Left Server & Group Sidebar -->
      <div class="lg:col-span-4 bg-slate-900/75 border border-slate-800 rounded-2xl p-3 flex flex-col gap-2.5 overflow-hidden">
        <div class="flex items-center justify-between gap-2">
          <span class="text-xs font-bold text-white">SSH Servers &amp; Groups</span>
          <div class="flex items-center gap-1">
            <button
              type="button"
              on:click={() => {
                groupForm = { id: "", name: "", color: "#06b6d4" };
                showGroupModal = true;
              }}
              class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 text-[11px] flex items-center gap-1 cursor-pointer"
            >
              <FolderPlus class="w-3 h-3" /> Group
            </button>
            <button
              type="button"
              on:click={() => {
                serverForm = {
                  id: "",
                  group_id: selectedSshGroupId,
                  name: "",
                  host: "",
                  port: 22,
                  username: "root",
                  auth_type: "password",
                  password: "",
                  private_key_path: "",
                  notes: "",
                };
                showServerModal = true;
              }}
              class="px-2 py-1 rounded-lg bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-[11px] flex items-center gap-1 cursor-pointer"
            >
              <Plus class="w-3 h-3" /> Server
            </button>
          </div>
        </div>

        <!-- Group Pills -->
        <div class="flex flex-wrap gap-1">
          <button
            type="button"
            on:click={() => (selectedSshGroupId = "")}
            class="px-2 py-0.5 rounded-full text-[10px] font-semibold cursor-pointer {selectedSshGroupId === ''
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
              : 'bg-slate-800 text-slate-400'}"
          >
            All ({sshServers.length})
          </button>
          {#each sshGroups as g}
            {@const count = sshServers.filter((s) => s.group_id === g.id).length}
            <div
              class="inline-flex items-center rounded-full text-[10px] font-semibold border overflow-hidden {selectedSshGroupId === g.id
                ? 'bg-slate-800 text-white border-cyan-400'
                : 'bg-slate-900 text-slate-400 border-slate-700'}"
              style="border-left-color: {g.color}; border-left-width: 3px;"
            >
              <button
                type="button"
                on:click={() => (selectedSshGroupId = g.id)}
                class="px-2 py-0.5 cursor-pointer hover:text-white transition"
              >
                {g.name}
              </button>
              {#if count === 0}
                <button
                  type="button"
                  on:click|stopPropagation={() => deleteSshGroup(g)}
                  class="pr-1.5 pl-0.5 py-0.5 text-slate-500 hover:text-rose-400 cursor-pointer transition"
                  title="Hapus group {g.name}"
                >
                  <X class="w-2.5 h-2.5" />
                </button>
              {/if}
            </div>
          {/each}
        </div>

        <!-- Server List -->
        <div class="flex-1 overflow-y-auto space-y-2 pr-1">
          {#each sshServers.filter((s) => !selectedSshGroupId || s.group_id === selectedSshGroupId) as srv (srv.id)}
            <div class="p-2.5 rounded-xl bg-slate-950/75 border border-slate-800 space-y-2">
              <div class="flex items-start justify-between gap-2">
                <div class="min-w-0">
                  <div class="text-xs font-bold text-white truncate">{srv.name}</div>
                  <div class="text-[11px] font-mono text-slate-400 truncate">
                    {srv.username}@{srv.host}:{srv.port}
                  </div>
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    disabled={connectingSshId === srv.id}
                    on:click={() => connectSshServer(srv)}
                    class="px-2 py-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500 text-emerald-300 hover:text-slate-950 text-[11px] font-bold cursor-pointer transition active:scale-95 disabled:opacity-60 flex items-center gap-1"
                  >
                    {#if connectingSshId === srv.id}
                      <Loader2 class="w-3 h-3 animate-spin" />
                      <span>Connecting...</span>
                    {:else}
                      <span>Connect</span>
                    {/if}
                  </button>
                  <button
                    type="button"
                    on:click={() => checkSshHealth(srv)}
                    disabled={checkingSshHealthId === srv.id}
                    class="p-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 cursor-pointer transition active:scale-95 disabled:opacity-60"
                    title="Check Remote Server Health"
                  >
                    {#if checkingSshHealthId === srv.id}
                      <Loader2 class="w-3.5 h-3.5 animate-spin" />
                    {:else}
                      <HeartPulse class="w-3.5 h-3.5" />
                    {/if}
                  </button>
                  <button
                    type="button"
                    title="Share config ke user/device lain"
                    on:click={() =>
                      openShareConfigModal(
                        "ssh",
                        srv.id,
                        srv.name,
                        `${srv.username}@${srv.host}:${srv.port}`
                      )}
                    class="p-1 rounded-lg bg-slate-800 hover:bg-cyan-500/20 text-cyan-300 cursor-pointer transition active:scale-95"
                  >
                    <Share2 class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    on:click={() => {
                      serverForm = { ...srv };
                      sshTestResult = null;
                      showServerModal = true;
                    }}
                    class="p-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer transition active:scale-95"
                  >
                    <Edit3 class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    on:click={() => deleteSshServer(srv.id)}
                    class="p-1 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-rose-400 cursor-pointer transition active:scale-95"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>
              </div>
            </div>
          {/each}
        </div>
      </div>

      <!-- Right Terminal & Health Panel -->
      <div class="lg:col-span-8 flex flex-col gap-2.5 min-h-0 overflow-hidden">
        {#if sshHealth}
          <div class="bg-slate-900/90 border border-cyan-500/30 rounded-2xl p-3 flex flex-wrap items-center justify-between gap-3 text-xs shrink-0">
            <div class="flex items-center gap-3 flex-wrap">
              <span class="font-bold text-cyan-300 flex items-center gap-1">
                <Server class="w-3.5 h-3.5" /> {sshHealth.kernel}
              </span>
              <span class="text-slate-400">Uptime: {sshHealth.uptime}</span>
              <span class="px-2 py-0.5 rounded bg-slate-800 text-emerald-300 font-mono">
                CPU Load: {sshHealth.load_1m} ({sshHealth.cpu_cores} cores)
              </span>
              <span class="px-2 py-0.5 rounded bg-slate-800 text-amber-300 font-mono">
                RAM: {sshHealth.ram_used_mb}/{sshHealth.ram_total_mb} MB
              </span>
              <span class="px-2 py-0.5 rounded bg-slate-800 text-indigo-300 font-mono">
                Disk /: {sshHealth.disk_used_mb}/{sshHealth.disk_total_mb} MB
              </span>
            </div>
            <button type="button" on:click={() => (sshHealth = null)} class="text-slate-400 hover:text-white cursor-pointer">
              <X class="w-4 h-4" />
            </button>
          </div>
        {/if}

        <div
          bind:this={termPanelEl}
          class="{isTermFullscreen
            ? 'fixed inset-0 z-[80] rounded-none border-0'
            : 'flex-1 min-h-0 rounded-2xl border border-slate-800'} bg-[#050912] flex flex-col overflow-hidden"
        >
          <!-- Terminal Tabs & Copy/Paste/Fullscreen Toolbar -->
          <div class="px-3 py-2 bg-slate-900/95 border-b border-slate-800 flex items-center justify-between gap-2 flex-wrap shrink-0">
            <div class="flex items-center gap-1 overflow-x-auto">
              {#each termTabs as tab (tab.sessionId)}
                <div
                  class="flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs cursor-pointer {activeTermId === tab.sessionId
                    ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
                    : 'bg-slate-800 text-slate-400'}"
                >
                  <button type="button" on:click={() => selectTermTab(tab.sessionId)} class="flex items-center gap-1.5 cursor-pointer">
                    <span class="w-2 h-2 rounded-full {tab.status === 'connected' ? 'bg-emerald-400' : 'bg-rose-400'}"></span>
                    <span>{tab.server.name}</span>
                  </button>
                  <button type="button" on:click={() => closeTermTab(tab.sessionId)} class="hover:text-white cursor-pointer">
                    <X class="w-3 h-3" />
                  </button>
                </div>
              {/each}
              {#if termTabs.length === 0}
                <span class="text-xs text-slate-500">Pilih server di sebelah kiri lalu klik Connect</span>
              {/if}
            </div>

            {#if activeTermId}
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  on:click={copyTerminalSelection}
                  title="Copy selection (Ctrl+Shift+C)"
                  class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-[11px] flex items-center gap-1 cursor-pointer transition active:scale-95"
                >
                  <Copy class="w-3 h-3" /> Copy (Ctrl+Shift+C)
                </button>
                <button
                  type="button"
                  on:click={pasteToTerminal}
                  title="Paste to terminal (Ctrl+Shift+V)"
                  class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-[11px] flex items-center gap-1 cursor-pointer transition active:scale-95"
                >
                  <ClipboardPaste class="w-3 h-3" /> Paste (Ctrl+Shift+V)
                </button>
                <button
                  type="button"
                  on:click={toggleTermFullscreen}
                  title={isTermFullscreen ? "Exit Fullscreen" : "Fullscreen Terminal"}
                  class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 text-[11px] flex items-center gap-1 cursor-pointer transition active:scale-95"
                >
                  {#if isTermFullscreen}
                    <Minimize2 class="w-3 h-3" /> Exit
                  {:else}
                    <Maximize2 class="w-3 h-3" /> Fullscreen
                  {/if}
                </button>
              </div>
            {/if}
          </div>

          <div class="flex-1 min-h-0 relative overflow-hidden">
            {#each termTabs as tab (tab.sessionId)}
              <div
                class="absolute inset-0 p-2 pb-3 overflow-hidden {activeTermId === tab.sessionId ? 'block' : 'hidden'}"
              >
                <div use:attachXterm={tab.sessionId} class="w-full h-full overflow-hidden"></div>
              </div>
            {/each}
          </div>
        </div>
      </div>
    </div>

  <!-- TAB 2: DATABASE MANAGER -->
  {:else if activeSubTab === "db"}
    <div class="flex-1 min-h-0 overflow-y-auto space-y-3 pr-1">
      <!-- Clean Connections Header -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 class="text-sm font-bold text-white">Databases ({dbConns.length})</h3>
          <p class="text-[11px] text-slate-400">Kelola koneksi, auto-login DB Admin, backup jadwal &amp; restore per database.</p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            on:click={() => (showDbToolsPanel = !showDbToolsPanel)}
            class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition active:scale-95 border {showDbToolsPanel ? 'border-cyan-500/40 text-cyan-300' : 'border-slate-700'}"
          >
            <Download class="w-3.5 h-3.5" />
            <span>{showDbToolsPanel ? "Tutup Tools" : "Install DB Tools"}</span>
          </button>
          <button
            type="button"
            on:click={openPhpSettings}
            class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition active:scale-95 border border-slate-700"
            title="Atur limit upload/import PHP untuk phpMyAdmin & Adminer"
          >
            <SlidersHorizontal class="w-3.5 h-3.5 text-cyan-400" />
            <span>PHP Settings</span>
          </button>
          <button
            type="button"
            on:click={() => {
              dbGroupForm = { id: "", name: "", color: "#10b981" };
              showDbGroupModal = true;
            }}
            class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold flex items-center gap-1 cursor-pointer"
          >
            <FolderPlus class="w-3.5 h-3.5" /> + Group
          </button>
          <button
            type="button"
            on:click={() => {
              dbForm = {
                id: "",
                group_id: selectedDbGroupId,
                name: "",
                db_type: "mysql",
                host: "127.0.0.1",
                port: 3306,
                username: "root",
                password: "",
                database_name: "",
                ssh_server_id: "",
                admin_tool: "adminer",
                backup_dir: "",
              };
              dbModalStatus = null;
              showDbModal = true;
            }}
            class="px-3 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 text-xs font-bold flex items-center gap-1.5 cursor-pointer transition active:scale-95"
          >
            <Plus class="w-3.5 h-3.5" /> Add Database
          </button>
        </div>
      </div>

      <!-- Database Group Pills -->
      {#if dbGroups.length > 0}
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            on:click={() => (selectedDbGroupId = "")}
            class="px-2.5 py-1 rounded-full text-xs font-semibold cursor-pointer {selectedDbGroupId === ''
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
              : 'bg-slate-800 text-slate-400'}"
          >
            All ({dbConns.length})
          </button>
          {#each dbGroups as g}
            {@const count = dbConns.filter((c) => c.group_id === g.id).length}
            <div
              class="inline-flex items-center rounded-full text-xs font-semibold border overflow-hidden {selectedDbGroupId === g.id
                ? 'bg-slate-800 text-white border-cyan-400'
                : 'bg-slate-900 text-slate-400 border-slate-700'}"
              style="border-left-color: {g.color}; border-left-width: 3px;"
            >
              <button
                type="button"
                on:click={() => (selectedDbGroupId = g.id)}
                class="px-2.5 py-1 cursor-pointer hover:text-white transition"
              >
                {g.name}
              </button>
              {#if count === 0}
                <button
                  type="button"
                  on:click|stopPropagation={() => deleteDbGroup(g)}
                  class="pr-2 pl-0.5 py-1 text-slate-500 hover:text-rose-400 cursor-pointer transition"
                  title="Hapus group {g.name}"
                >
                  <X class="w-3 h-3" />
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      <!-- Collapsible On-Demand Clients & DB Admin Installer -->
      {#if showDbToolsPanel && dbTools}
        <div class="bg-slate-900/80 border border-slate-800 rounded-2xl p-3.5 space-y-2">
          <div class="flex items-center justify-between flex-wrap gap-2">
            <div>
              <h3 class="text-xs font-bold text-white">On-Demand DB Clients &amp; Lightweight DB Admin</h3>
              <p class="text-[11px] text-slate-400">
                Tidak di-bundle agar app ringan. Port DB Admin otomatis di 48910–48999 (bebas bentrok WAMP/XAMPP).
              </p>
            </div>
            <button type="button" on:click={loadDbOverview} class="p-1.5 rounded-lg bg-slate-800 text-slate-300 hover:text-white cursor-pointer">
              <RefreshCw class="w-3.5 h-3.5" />
            </button>
          </div>
          <div class="flex flex-wrap gap-2 text-[11px]">
            {#each [
              { id: "mysql_client", label: "MySQL Server & CLI", ok: dbTools.mysql_server_installed || (!!dbTools.mysqldump_client && !!dbTools.mysql_client), okText: "Ready (PATH)", btnText: "Install + PATH" },
              { id: "postgres_client", label: "Postgres Server & CLI", ok: dbTools.postgres_server_installed || (!!dbTools.pg_dump_client && !!dbTools.psql_client), okText: "Ready (PATH)", btnText: "Install + PATH" },
              { id: "sqlite_client", label: "SQLite CLI", ok: !!dbTools.sqlite_client, okText: "Installed", btnText: "Install" },
              { id: "php", label: "PHP Runtime", ok: !!dbTools.php_bin, okText: "Installed", btnText: "Install" },
              { id: "adminer", label: "Adminer (Light)", ok: dbTools.adminer_installed, okText: "Installed", btnText: "Install" },
              { id: "phpmyadmin", label: "phpMyAdmin", ok: dbTools.phpmyadmin_installed, okText: "Installed", btnText: "Install" },
              { id: "pgweb", label: "pgweb (Postgres)", ok: !!dbTools.pgweb_bin, okText: "Installed", btnText: "Install" },
            ] as tool}
              <button
                type="button"
                disabled={!!installingTools[tool.id]}
                on:click={() => installDbTool(tool.id)}
                class="px-2.5 py-1 rounded-lg border flex items-center gap-1 cursor-pointer disabled:opacity-60 {tool.ok
                  ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
                  : 'bg-cyan-500/15 border-cyan-500/30 text-cyan-300 hover:bg-cyan-500/25'}"
              >
                {#if installingTools[tool.id]}
                  <Loader2 class="w-3 h-3 animate-spin" />
                {:else}
                  <Download class="w-3 h-3" />
                {/if}
                <span>{tool.label}: {installingTools[tool.id] ? "Installing..." : tool.ok ? tool.okText : tool.btnText}</span>
              </button>
            {/each}
          </div>

          <!-- Local Database Servers (Zero-XAMPP / Zero-WAMP) -->
          <div class="pt-2 border-t border-slate-800/80 flex flex-wrap items-center gap-2 text-[11px]">
            <span class="text-slate-400 font-semibold mr-1">Local Server:</span>
            <div class="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-950/80 border border-slate-800">
              <span class="w-2 h-2 rounded-full {dbTools.mysql_server_running ? 'bg-emerald-400 animate-pulse' : 'bg-slate-600'}"></span>
              <span class="text-slate-200 font-semibold">MySQL</span>
              <input
                type="number"
                bind:value={localMysqlPort}
                disabled={dbTools.mysql_server_running}
                on:wheel={(e) => e.currentTarget.blur()}
                class="w-14 px-1.5 py-0.5 rounded bg-slate-900 border border-slate-700 text-[10px] font-mono text-cyan-300 text-center [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none"
              />
              <button
                type="button"
                disabled={localServerBusy === "mysql" || !dbTools.mysql_server_installed}
                on:click={() => toggleLocalDbServer("mysql", !!dbTools?.mysql_server_running)}
                class="px-2 py-0.5 rounded font-bold cursor-pointer disabled:opacity-45 {dbTools.mysql_server_running
                  ? 'bg-rose-500/20 text-rose-300 hover:bg-rose-500/30'
                  : 'bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30'}"
              >
                {localServerBusy === "mysql" ? "..." : dbTools.mysql_server_running ? "Stop" : "Start"}
              </button>
            </div>

            <div class="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-950/80 border border-slate-800">
              <span class="w-2 h-2 rounded-full {dbTools.postgres_server_running ? 'bg-emerald-400 animate-pulse' : 'bg-slate-600'}"></span>
              <span class="text-slate-200 font-semibold">Postgres</span>
              <input
                type="number"
                bind:value={localPostgresPort}
                disabled={dbTools.postgres_server_running}
                on:wheel={(e) => e.currentTarget.blur()}
                class="w-14 px-1.5 py-0.5 rounded bg-slate-900 border border-slate-700 text-[10px] font-mono text-cyan-300 text-center [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none"
              />
              <button
                type="button"
                disabled={localServerBusy === "postgres" || !dbTools.postgres_server_installed}
                on:click={() => toggleLocalDbServer("postgres", !!dbTools?.postgres_server_running)}
                class="px-2 py-0.5 rounded font-bold cursor-pointer disabled:opacity-45 {dbTools.postgres_server_running
                  ? 'bg-rose-500/20 text-rose-300 hover:bg-rose-500/30'
                  : 'bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30'}"
              >
                {localServerBusy === "postgres" ? "..." : dbTools.postgres_server_running ? "Stop" : "Start"}
              </button>
            </div>
          </div>
        </div>
      {/if}

      <!-- DB Cards -->
      <div class="grid grid-cols-1 xl:grid-cols-2 gap-3">
        {#each dbConns.filter((c) => !selectedDbGroupId || c.group_id === selectedDbGroupId) as conn (conn.id)}
          {@const running = dbTools?.running_admins.find((a) => a.connection_id === conn.id)}
          {@const health = dbHealthMap[conn.id]}
          {@const connBackups = dbHistory.filter((b) => b.connection_id === conn.id)}
          {@const connSched = dbSchedules.find((s) => s.connection_id === conn.id)}
          <div class="bg-slate-900/75 border border-slate-800 rounded-2xl p-4 space-y-3">
            <div class="flex items-start justify-between gap-2">
              <div>
                <div class="flex items-center gap-2">
                  <span class="text-sm font-bold text-white">{conn.name}</span>
                  <span class="px-2 py-0.5 rounded-full text-[10px] font-bold uppercase bg-indigo-500/20 text-indigo-300 border border-indigo-500/30">
                    {conn.db_type}
                  </span>
                  <span class="px-2 py-0.5 rounded-full text-[10px] bg-slate-800 text-slate-300">
                    Admin: {conn.admin_tool}
                  </span>
                </div>
                <div class="text-xs font-mono text-slate-400 mt-0.5">
                  {conn.username}@{conn.host}:{conn.port}/{conn.database_name}
                  {conn.ssh_server_id ? " • via SSH Tunnel" : ""}
                </div>
              </div>
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  title="Create Database '{conn.database_name}' if it does not exist"
                  disabled={dbCreateBusy}
                  on:click={() => createDbFromConfig(conn)}
                  class="px-2 py-1 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-[10px] font-semibold cursor-pointer disabled:opacity-50"
                >
                  Create DB
                </button>
                <button
                  type="button"
                  title="Share config ke user/device lain"
                  on:click={() =>
                    openShareConfigModal(
                      "db",
                      conn.id,
                      conn.name,
                      `${conn.db_type} • ${conn.host}:${conn.port}/${conn.database_name}`
                    )}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-cyan-500/20 text-cyan-300 cursor-pointer"
                >
                  <Share2 class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  on:click={() => {
                    dbForm = { ...conn };
                    dbModalStatus = null;
                    showDbModal = true;
                  }}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer"
                >
                  <Edit3 class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  on:click={async () => {
                    await invoke("dbm_delete_connection", { id: conn.id });
                    await loadDbOverview();
                  }}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-rose-400 cursor-pointer"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {#if health}
              <div class="p-2.5 rounded-xl text-[11px] font-mono border {health.ok ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-200' : 'bg-rose-500/10 border-rose-500/30 text-rose-200'}">
                {#if health.ok}
                  {health.version} • {health.latency_ms}ms • Conn: {health.active_connections} • Tables: {health.table_count} • Size: {health.size_mb} MB
                {:else}
                  {health.message}
                {/if}
              </div>
            {/if}

            <div class="flex flex-wrap items-center gap-1.5">
              {#if running}
                <button
                  type="button"
                  on:click={() => openExternal(running.url)}
                  class="px-2.5 py-1.5 rounded-lg bg-emerald-500 text-slate-950 font-bold text-xs flex items-center gap-1 cursor-pointer"
                >
                  <ExternalLink class="w-3.5 h-3.5" /> Open ({running.port})
                </button>
                <button
                  type="button"
                  on:click={() => stopDbAdmin(conn.id)}
                  class="px-2.5 py-1.5 rounded-lg bg-rose-500/20 text-rose-300 text-xs font-semibold flex items-center gap-1 cursor-pointer"
                >
                  <Square class="w-3 h-3" /> Stop Admin
                </button>
              {:else}
                <button
                  type="button"
                  disabled={launchingDbId === conn.id}
                  on:click={() => launchDbAdmin(conn)}
                  class="px-2.5 py-1.5 rounded-lg bg-indigo-500/20 hover:bg-indigo-500/30 text-indigo-300 border border-indigo-500/30 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
                >
                  {#if launchingDbId === conn.id}
                    <Loader2 class="w-3.5 h-3.5 animate-spin" />
                    <span>Opening...</span>
                  {:else}
                    <ExternalLink class="w-3.5 h-3.5" />
                    <span>Launch {conn.admin_tool}</span>
                  {/if}
                </button>
              {/if}

              <button
                type="button"
                disabled={checkingDbId === conn.id}
                on:click={() => checkDbHealth(conn.id)}
                class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
              >
                {#if checkingDbId === conn.id}
                  <Loader2 class="w-3.5 h-3.5 animate-spin" />
                {:else}
                  <HeartPulse class="w-3.5 h-3.5" />
                {/if}
                <span>Health</span>
              </button>

              <button
                type="button"
                disabled={!!backingUpDbIds[conn.id]}
                on:click={() => backupDbNow(conn.id)}
                class="px-2.5 py-1.5 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-300 border border-emerald-500/30 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
              >
                {#if backingUpDbIds[conn.id]}
                  <Loader2 class="w-3.5 h-3.5 animate-spin" />
                {:else}
                  <Download class="w-3.5 h-3.5" />
                {/if}
                <span>Backup .sql.gz</span>
              </button>

              <button
                type="button"
                disabled={restoringDbId === conn.id}
                on:click={() => restoreDbFile(conn)}
                class="px-2.5 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 text-amber-300 border border-amber-500/30 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
              >
                {#if restoringDbId === conn.id}
                  <Loader2 class="w-3.5 h-3.5 animate-spin" />
                {:else}
                  <Upload class="w-3.5 h-3.5" />
                {/if}
                <span>Safe Restore</span>
              </button>

              <button
                type="button"
                on:click={() => (activeSchedDb = conn)}
                class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-amber-300 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95"
                title="Kelola jadwal auto-backup untuk database ini"
              >
                <Clock class="w-3.5 h-3.5" />
                <span>Auto-Backup {connSched ? `(${connSched.cron_expr || `${connSched.interval_minutes}m`})` : ""}</span>
              </button>

              <button
                type="button"
                on:click={() => (activeBackupDb = conn)}
                class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95"
                title="Lihat riwayat backup manual & otomatis"
              >
                <Database class="w-3.5 h-3.5" />
                <span>Backups ({connBackups.length})</span>
              </button>
            </div>
          </div>
        {/each}
      </div>
    </div>

  <!-- TAB 3: UPTIME MONITOR -->
  {:else if activeSubTab === "uptime"}
    <div class="flex-1 min-h-0 overflow-y-auto space-y-3 pr-1">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            on:click={() => (selectedUptimeGroupId = "")}
            class="px-2.5 py-1 rounded-full text-xs font-semibold cursor-pointer {selectedUptimeGroupId === ''
              ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
              : 'bg-slate-800 text-slate-400'}"
          >
            All ({uptimeMonitors.length})
          </button>
          {#each uptimeGroups as g}
            {@const count = uptimeMonitors.filter((m) => m.group_id === g.id).length}
            <div
              class="inline-flex items-center rounded-full text-xs font-semibold border overflow-hidden {selectedUptimeGroupId === g.id
                ? 'bg-slate-800 text-white border-emerald-400'
                : 'bg-slate-900 text-slate-400 border-slate-700'}"
              style="border-left-color: {g.color}; border-left-width: 3px;"
            >
              <button
                type="button"
                on:click={() => (selectedUptimeGroupId = g.id)}
                class="px-2.5 py-1 cursor-pointer hover:text-white transition"
              >
                {g.name}
              </button>
              {#if count === 0}
                <button
                  type="button"
                  on:click|stopPropagation={() => deleteUptimeGroup(g)}
                  class="pr-2 pl-0.5 py-1 text-slate-500 hover:text-rose-400 cursor-pointer transition"
                  title="Hapus group {g.name}"
                >
                  <X class="w-3 h-3" />
                </button>
              {/if}
            </div>
          {/each}
        </div>

        <div class="flex items-center gap-1.5">
          <button
            type="button"
            disabled={publishingStatus}
            on:click={shareGroupStatusPage}
            class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-cyan-300 text-xs font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
          >
            {#if publishingStatus}
              <Loader2 class="w-3.5 h-3.5 animate-spin" />
            {:else}
              <Share2 class="w-3.5 h-3.5" />
            {/if}
            <span>Share Public Status</span>
          </button>
          <button
            type="button"
            on:click={() => {
              uptimeGroupForm = { id: "", name: "", color: "#10b981" };
              showUptimeGroupModal = true;
            }}
            class="px-2.5 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 text-xs font-semibold flex items-center gap-1 cursor-pointer"
          >
            <FolderPlus class="w-3.5 h-3.5" /> + Group
          </button>
          <button
            type="button"
            on:click={() => {
              monitorForm = {
                id: "",
                group_id: selectedUptimeGroupId,
                name: "",
                monitor_type: "http",
                target: "https://",
                interval_minutes: 5,
                timeout_secs: 10,
                expected_status: 200,
                enabled: true,
              };
              showMonitorModal = true;
            }}
            class="px-3 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-xs font-bold flex items-center gap-1 cursor-pointer"
          >
            <Plus class="w-3.5 h-3.5" /> Add Monitor
          </button>
        </div>
      </div>

      {#if sharedStatusUrl}
        <div class="bg-cyan-500/10 border border-cyan-500/30 rounded-xl px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div class="min-w-0 flex-1">
            <span class="text-cyan-300 font-semibold">Public Status URL: </span>
            <a href={sharedStatusUrl} target="_blank" rel="noreferrer" class="font-mono text-white underline truncate">{sharedStatusUrl}</a>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              on:click={async () => {
                await navigator.clipboard.writeText(sharedStatusUrl).catch(() => {});
                notifyToast("Copied", "Public Status URL disalin ke clipboard.", "emerald", 3000);
              }}
              class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 font-semibold text-[11px] flex items-center gap-1 cursor-pointer active:scale-95"
              title="Copy Public Status URL"
            >
              <Copy class="w-3 h-3" />
              <span>Copy</span>
            </button>
            <button
              type="button"
              on:click={() => openExternal(sharedStatusUrl)}
              class="px-2.5 py-1 rounded-lg bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-[11px] cursor-pointer active:scale-95"
            >
              Open
            </button>
            <button
              type="button"
              disabled={unpublishingStatus}
              on:click={unshareGroupStatusPage}
              class="px-2.5 py-1 rounded-lg bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/40 text-rose-300 font-bold text-[11px] flex items-center gap-1 cursor-pointer active:scale-95 disabled:opacity-50"
              title="Hapus & nonaktifkan Public Status URL"
            >
              {#if unpublishingStatus}
                <Loader2 class="w-3 h-3 animate-spin" />
              {:else}
                <Trash2 class="w-3 h-3" />
              {/if}
              <span>Hapus URL</span>
            </button>
          </div>
        </div>
      {/if}

      <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
        {#each uptimeMonitors.filter((m) => !selectedUptimeGroupId || m.group_id === selectedUptimeGroupId) as mon (mon.id)}
          {@const dayCutoff = Math.floor(Date.now() / 1000) - 86400}
          {@const history = uptimeChecks.filter((c) => c.monitor_id === mon.id && c.checked_at >= dayCutoff).slice(0, 72).reverse()}
          {@const upCount = history.filter((c) => c.status === 'up').length}
          {@const uptimePct = history.length > 0 ? ((upCount / history.length) * 100).toFixed(1) : '—'}
          <div class="bg-slate-900/75 border border-slate-800 rounded-2xl p-4 space-y-2.5">
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="px-2 py-0.5 rounded-full text-[10px] font-bold uppercase {mon.current_status === 'up'
                    ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
                    : mon.current_status === 'down'
                      ? 'bg-rose-500/20 text-rose-300 border border-rose-500/40'
                      : 'bg-slate-800 text-slate-400'}">
                    {mon.current_status}
                  </span>
                  <span class="text-sm font-bold text-white truncate">{mon.name}</span>
                </div>
                <div class="text-xs font-mono text-slate-400 truncate mt-0.5">
                  {mon.monitor_type === "database"
                    ? `DB: ${dbConns.find((c) => c.id === mon.target)?.name || mon.target}`
                    : mon.target} • {mon.last_latency_ms}ms • every {mon.interval_minutes}m
                </div>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  disabled={checkingMonitorId === mon.id}
                  on:click={() => checkMonitorNow(mon.id)}
                  class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 text-[11px] font-semibold cursor-pointer"
                >
                  {checkingMonitorId === mon.id ? "..." : "Check"}
                </button>
                <button
                  type="button"
                  title="Share config ke user/device lain"
                  on:click={() =>
                    openShareConfigModal(
                      "uptime",
                      mon.id,
                      mon.name,
                      `${mon.monitor_type.toUpperCase()} • ${mon.target}`
                    )}
                  class="p-1 rounded-lg bg-slate-800 hover:bg-cyan-500/20 text-cyan-300 cursor-pointer"
                >
                  <Share2 class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  on:click={async () => {
                    await invoke("uptime_delete_monitor", { id: mon.id });
                    await loadUptimeOverview();
                  }}
                  class="p-1 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-rose-400 cursor-pointer"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {#if mon.last_error}
              <div class="text-[11px] text-rose-300 font-mono truncate">{mon.last_error}</div>
            {/if}

            <!-- 24h Per-Check Status Bars (Green = UP, Red = DOWN) -->
            <div class="space-y-1">
              <div class="flex items-center justify-between text-[10px] text-slate-400">
                <span>24h Checks ({history.length})</span>
                <span class="font-mono text-emerald-300">{uptimePct}% uptime</span>
              </div>
              <div class="flex items-center gap-[3px] h-6 overflow-hidden">
                {#if history.length === 0}
                  <div class="flex-1 h-full rounded bg-slate-800/70"></div>
                {:else}
                  {#each history as chk}
                    <span
                      class="flex-1 min-w-[3px] max-w-[10px] h-full rounded-[2px] transition-opacity hover:opacity-80 {chk.status === 'up' ? 'bg-emerald-400' : 'bg-rose-500'}"
                      title="{chk.status.toUpperCase()} • {chk.latency_ms}ms • {new Date(chk.checked_at * 1000).toLocaleTimeString()}"
                    ></span>
                  {/each}
                {/if}
              </div>
            </div>
          </div>
        {/each}
      </div>
    </div>
  {/if}
</div>

<!-- Modals -->
{#if showGroupModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-sm space-y-3">
      <h3 class="text-sm font-bold text-white">SSH Server Group</h3>
      <input type="text" bind:value={groupForm.name} placeholder="Group name (e.g. Production)" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white" />
      <input type="color" bind:value={groupForm.color} class="w-12 h-8 rounded bg-transparent cursor-pointer" />
      <div class="flex justify-end gap-2">
        <button type="button" on:click={() => (showGroupModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-xs text-slate-300">Cancel</button>
        <button type="button" on:click={saveSshGroup} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold text-xs">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if showServerModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-md space-y-2.5 text-xs">
      <h3 class="text-sm font-bold text-white">SSH Server Config</h3>
      <input type="text" bind:value={serverForm.name} placeholder="Server Name (e.g. VPS Prod)" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      <select bind:value={serverForm.group_id} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
        <option value="">No Group</option>
        {#each sshGroups as g}<option value={g.id}>{g.name}</option>{/each}
      </select>
      <div class="grid grid-cols-3 gap-2">
        <input type="text" bind:value={serverForm.host} placeholder="Host / IP" class="col-span-2 px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        <input type="number" bind:value={serverForm.port} placeholder="22" class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      </div>
      <div class="grid grid-cols-2 gap-2">
        <input type="text" bind:value={serverForm.username} placeholder="Username" class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        <select bind:value={serverForm.auth_type} class="px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
          <option value="password">Password</option>
          <option value="key">Private Key</option>
        </select>
      </div>
      {#if serverForm.auth_type === "key"}
        <input type="text" bind:value={serverForm.private_key_path} placeholder="Path to private key (id_ed25519 / .pem)" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      {/if}
      <input type="password" bind:value={serverForm.password} placeholder={serverForm.auth_type === "key" ? "Key passphrase (optional)" : "SSH Password"} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      {#if sshTestResult}
        <div class="px-2.5 py-1.5 rounded-xl text-[11px] font-mono border {sshTestResult.ok ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300' : 'bg-rose-500/10 border-rose-500/30 text-rose-300'}">
          {sshTestResult.msg}
        </div>
      {/if}
      <div class="flex items-center justify-between gap-2 pt-1">
        <button
          type="button"
          disabled={testingSsh}
          on:click={testSshConnection}
          class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-cyan-300 font-semibold flex items-center gap-1.5 cursor-pointer transition active:scale-95 disabled:opacity-60"
        >
          {#if testingSsh}
            <Loader2 class="w-3.5 h-3.5 animate-spin" />
            <span>Testing...</span>
          {:else}
            <Play class="w-3.5 h-3.5" />
            <span>Test Connection</span>
          {/if}
        </button>
        <div class="flex items-center gap-2">
          <button type="button" on:click={() => (showServerModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer active:scale-95">Cancel</button>
          <button type="button" on:click={saveSshServer} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold cursor-pointer active:scale-95">Save</button>
        </div>
      </div>
    </div>
  </div>
{/if}

{#if showPhpSettingsModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-sm space-y-3 text-xs">
      <div class="flex items-center justify-between pb-2 border-b border-slate-800">
        <div>
          <h3 class="text-sm font-bold text-white">PHP Settings (phpMyAdmin / Adminer)</h3>
          <p class="text-[11px] text-slate-400">Pilih ukuran limit upload &amp; import (maksimal 2 GB).</p>
        </div>
        <button type="button" on:click={() => (showPhpSettingsModal = false)} class="text-slate-400 hover:text-white cursor-pointer">
          <X class="w-4 h-4" />
        </button>
      </div>

      <div class="space-y-2.5">
        <div class="flex items-center justify-between gap-3">
          <label for="php-upload-max" class="text-slate-200 font-mono">upload_max_filesize</label>
          <select id="php-upload-max" bind:value={phpSettings.upload_max_filesize} class="w-36 px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono">
            <option value="2M">2M</option>
            <option value="16M">16M</option>
            <option value="64M">64M</option>
            <option value="128M">128M</option>
            <option value="256M">256M</option>
            <option value="512M">512M</option>
            <option value="1024M">1024M (1 GB)</option>
            <option value="2048M">2048M (2 GB)</option>
          </select>
        </div>

        <div class="flex items-center justify-between gap-3">
          <label for="php-post-max" class="text-slate-200 font-mono">post_max_size</label>
          <select id="php-post-max" bind:value={phpSettings.post_max_size} class="w-36 px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono">
            <option value="8M">8M</option>
            <option value="32M">32M</option>
            <option value="64M">64M</option>
            <option value="128M">128M</option>
            <option value="256M">256M</option>
            <option value="512M">512M</option>
            <option value="1024M">1024M (1 GB)</option>
            <option value="2048M">2048M (2 GB)</option>
          </select>
        </div>

        <div class="flex items-center justify-between gap-3">
          <label for="php-mem-limit" class="text-slate-200 font-mono">memory_limit</label>
          <select id="php-mem-limit" bind:value={phpSettings.memory_limit} class="w-36 px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono">
            <option value="128M">128M</option>
            <option value="256M">256M</option>
            <option value="512M">512M</option>
            <option value="1024M">1024M (1 GB)</option>
            <option value="2048M">2048M (2 GB)</option>
          </select>
        </div>

        <div class="flex items-center justify-between gap-3">
          <label for="php-exec-time" class="text-slate-200 font-mono">max_execution_time</label>
          <select id="php-exec-time" bind:value={phpSettings.max_execution_time} class="w-36 px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono">
            <option value={60}>60s</option>
            <option value={120}>120s</option>
            <option value={300}>300s</option>
            <option value={600}>600s</option>
            <option value={1200}>1200s</option>
          </select>
        </div>

        <div class="flex items-center justify-between gap-3">
          <label for="php-input-time" class="text-slate-200 font-mono">max_input_time</label>
          <select id="php-input-time" bind:value={phpSettings.max_input_time} class="w-36 px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono">
            <option value={60}>60s</option>
            <option value={120}>120s</option>
            <option value={300}>300s</option>
            <option value={600}>600s</option>
            <option value={1200}>1200s</option>
          </select>
        </div>

        <label class="flex items-center justify-between pt-1 cursor-pointer">
          <span class="text-slate-200 font-mono">display_errors</span>
          <input type="checkbox" bind:checked={phpSettings.display_errors} class="accent-cyan-500 cursor-pointer" />
        </label>
      </div>

      <div class="flex justify-end gap-2 pt-2 border-t border-slate-800">
        <button type="button" on:click={() => (showPhpSettingsModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer">
          Cancel
        </button>
        <button type="button" disabled={savingPhpSettings} on:click={savePhpSettings} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold cursor-pointer disabled:opacity-50">
          {savingPhpSettings ? "Saving..." : "Save"}
        </button>
      </div>
    </div>
  </div>
{/if}

{#if showDbGroupModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-sm space-y-3">
      <h3 class="text-sm font-bold text-white">Database Group</h3>
      <input type="text" bind:value={dbGroupForm.name} placeholder="Group name (e.g. Production)" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white" />
      <input type="color" bind:value={dbGroupForm.color} class="w-12 h-8 rounded bg-transparent cursor-pointer" />
      <div class="flex justify-end gap-2">
        <button type="button" on:click={() => (showDbGroupModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-xs text-slate-300 cursor-pointer">Cancel</button>
        <button type="button" on:click={saveDbGroup} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold text-xs cursor-pointer">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if showDbModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-md max-h-[90vh] overflow-y-auto space-y-2.5 text-xs">
      <h3 class="text-sm font-bold text-white">Database Connection</h3>
      <div class="space-y-1">
        <label for="db-name" class="text-[11px] text-slate-400 font-semibold">Connection Name</label>
        <input id="db-name" type="text" bind:value={dbForm.name} placeholder="e.g. Production MySQL" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      </div>
      <div class="space-y-1">
        <label for="db-group" class="text-[11px] text-slate-400 font-semibold">Group</label>
        <select id="db-group" bind:value={dbForm.group_id} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
          <option value="">No Group</option>
          {#each dbGroups as g}<option value={g.id}>{g.name}</option>{/each}
        </select>
      </div>
      <div class="grid grid-cols-2 gap-2">
        <div class="space-y-1">
          <label for="db-type" class="text-[11px] text-slate-400 font-semibold">Database Engine</label>
          <select id="db-type" value={dbForm.db_type} on:change={handleDbTypeChange} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
            <option value="mysql">MySQL / MariaDB</option>
            <option value="postgres">PostgreSQL</option>
            <option value="sqlite">SQLite</option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="db-admin-tool" class="text-[11px] text-slate-400 font-semibold">Web DB Admin</label>
          <select id="db-admin-tool" bind:value={dbForm.admin_tool} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
            <option value="adminer">Adminer</option>
            <option value="phpmyadmin">phpMyAdmin</option>
            <option value="pgweb">pgweb</option>
          </select>
        </div>
      </div>
      <div class="grid grid-cols-3 gap-2">
        <div class="col-span-2 space-y-1">
          <label for="db-host" class="text-[11px] text-slate-400 font-semibold">Host / IP</label>
          <input id="db-host" type="text" bind:value={dbForm.host} placeholder="127.0.0.1" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
        <div class="space-y-1">
          <label for="db-port" class="text-[11px] text-slate-400 font-semibold">Port</label>
          <input id="db-port" type="number" bind:value={dbForm.port} placeholder={String(defaultPortForDbType(dbForm.db_type))} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
      </div>
      <div class="grid grid-cols-2 gap-2">
        <div class="space-y-1">
          <label for="db-user" class="text-[11px] text-slate-400 font-semibold">Username</label>
          <input id="db-user" type="text" bind:value={dbForm.username} placeholder={defaultUserForDbType(dbForm.db_type) || "username"} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
        <div class="space-y-1">
          <label for="db-pass" class="text-[11px] text-slate-400 font-semibold">Password</label>
          <input id="db-pass" type="password" bind:value={dbForm.password} placeholder="Password" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
      </div>
      <div class="space-y-1">
        <label for="db-dbname" class="text-[11px] text-slate-400 font-semibold">Database Name / SQLite Path</label>
        <div class="flex gap-2">
          <input id="db-dbname" type="text" bind:value={dbForm.database_name} placeholder="e.g. app_prod" class="flex-1 px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
          <button
            type="button"
            disabled={dbCreateBusy || !String(dbForm.database_name || "").trim()}
            on:click={() => createDbFromConfig()}
            class="px-3 py-2 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-500/40 text-emerald-300 font-semibold whitespace-nowrap cursor-pointer active:scale-95 disabled:opacity-40"
            title="Create a new database on the server if it does not exist"
          >
            {dbCreateBusy ? "Creating..." : "+ Create DB"}
          </button>
        </div>
      </div>
      <div class="space-y-1">
        <label for="db-ssh" class="text-[11px] text-slate-400 font-semibold">SSH Tunnel (Optional)</label>
        <select id="db-ssh" bind:value={dbForm.ssh_server_id} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
          <option value="">Direct Connection (No SSH Tunnel)</option>
          {#each sshServers as s}<option value={s.id}>SSH Tunnel: {s.name} ({s.host})</option>{/each}
        </select>
      </div>
      {#if dbModalStatus}
        <div class="p-2.5 rounded-xl border text-[11px] {dbModalStatus.ok ? 'bg-emerald-500/10 border-emerald-500/40 text-emerald-200' : dbModalStatus.server_ok && !dbModalStatus.db_exists ? 'bg-amber-500/10 border-amber-500/40 text-amber-200' : 'bg-rose-500/10 border-rose-500/40 text-rose-200'}">
          <p>{dbModalStatus.message}</p>
          {#if dbModalStatus.server_ok && !dbModalStatus.db_exists && String(dbForm.database_name || "").trim()}
            <button
              type="button"
              disabled={dbCreateBusy}
              on:click={() => createDbFromConfig()}
              class="mt-1.5 px-2.5 py-1 rounded-lg bg-emerald-500 text-slate-950 font-bold text-[10px] cursor-pointer"
            >
              Create Database "{dbForm.database_name}" Now
            </button>
          {/if}
        </div>
      {/if}
      <div class="flex justify-end gap-2 pt-1">
        <button type="button" on:click={() => (showDbModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer active:scale-95">Cancel</button>
        <button type="button" disabled={dbTestBusy} on:click={testDbConnConfig} class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 border border-cyan-500/40 text-cyan-300 font-semibold cursor-pointer active:scale-95 disabled:opacity-50">
          {dbTestBusy ? "Testing..." : "Test Connection"}
        </button>
        <button type="button" on:click={saveDbConn} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold cursor-pointer active:scale-95">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if showSchedModal}
  <div class="fixed inset-0 z-[60] bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-sm space-y-2.5 text-xs">
      <h3 class="text-sm font-bold text-white">
        {schedForm.id ? "Edit Auto-Backup Schedule" : "Auto-Backup Schedule (.sql.gz)"}
      </h3>
      <div class="space-y-1">
        <label for="sched-conn" class="text-[11px] text-slate-400 font-semibold">Database</label>
        <select id="sched-conn" bind:value={schedForm.connection_id} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
          {#each dbConns as c}<option value={c.id}>{c.name}</option>{/each}
        </select>
      </div>
      <div class="space-y-1">
        <label for="sched-cron" class="text-[11px] text-slate-400 font-semibold">Cron Schedule</label>
        <select id="sched-cron" bind:value={schedForm.cronPreset} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
          <option value="* * * * *">Every minute (* * * * *)</option>
          <option value="*/15 * * * *">Every 15 minutes (*/15 * * * *)</option>
          <option value="0 * * * *">Every hour (0 * * * *)</option>
          <option value="0 0 * * *">Every day at midnight (0 0 * * *)</option>
          <option value="0 0 * * 0">Every Sunday at midnight (0 0 * * 0)</option>
          <option value="0 0 1 * *">Every month on the 1st at midnight (0 0 1 * *)</option>
          <option value="0 0 * * 1-5">Every weekday at midnight (0 0 * * 1-5)</option>
          <option value="custom">Custom Cron Expression</option>
        </select>
      </div>
      {#if schedForm.cronPreset === "custom"}
        <div class="space-y-1">
          <label for="sched-custom" class="text-[11px] text-slate-400 font-semibold">Custom Cron (min hour dom mon dow)</label>
          <input
            id="sched-custom"
            type="text"
            bind:value={schedForm.cron_expr}
            placeholder="min hour dom mon dow (e.g. 30 2 * * *)"
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono"
          />
        </div>
      {/if}
      <div class="space-y-1">
        <label for="sched-keep" class="text-[11px] text-slate-400 font-semibold">Keep Last N Backups</label>
        <input id="sched-keep" type="number" bind:value={schedForm.keep_last} placeholder="Keep last N" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      </div>
      <label class="flex items-center gap-2 text-slate-300 cursor-pointer pt-0.5">
        <input type="checkbox" bind:checked={schedForm.enabled} class="rounded border-slate-600 bg-slate-950 text-cyan-500" />
        <span>Schedule Enabled (Active)</span>
      </label>
      <div class="flex justify-end gap-2 pt-1">
        <button type="button" on:click={() => (showSchedModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer active:scale-95">Cancel</button>
        <button type="button" on:click={saveDbSchedule} class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold cursor-pointer active:scale-95">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if showUptimeGroupModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-sm space-y-3">
      <h3 class="text-sm font-bold text-white">Uptime Group</h3>
      <input type="text" bind:value={uptimeGroupForm.name} placeholder="Group name" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white" />
      <input type="color" bind:value={uptimeGroupForm.color} class="w-12 h-8 rounded bg-transparent cursor-pointer" />
      <div class="flex justify-end gap-2">
        <button type="button" on:click={() => (showUptimeGroupModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-xs text-slate-300">Cancel</button>
        <button type="button" on:click={saveUptimeGroup} class="px-3 py-1.5 rounded-xl bg-emerald-500 text-slate-950 font-bold text-xs">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if showMonitorModal}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-md max-h-[90vh] overflow-y-auto space-y-2.5 text-xs">
      <h3 class="text-sm font-bold text-white">Add Uptime Monitor</h3>
      <div class="space-y-1">
        <label for="mon-name" class="text-[11px] text-slate-400 font-semibold">Service / Monitor Name</label>
        <input id="mon-name" type="text" bind:value={monitorForm.name} placeholder="e.g. API Server or Production DB" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
      </div>
      <div class="grid grid-cols-2 gap-2">
        <div class="space-y-1">
          <label for="mon-group" class="text-[11px] text-slate-400 font-semibold">Monitor Group</label>
          <select id="mon-group" bind:value={monitorForm.group_id} class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white">
            <option value="">No Group</option>
            {#each uptimeGroups as g}<option value={g.id}>{g.name}</option>{/each}
          </select>
        </div>
        <div class="space-y-1">
          <label for="mon-type" class="text-[11px] text-slate-400 font-semibold">Monitor Type</label>
          <select
            id="mon-type"
            bind:value={monitorForm.monitor_type}
            on:change={() => {
              if (monitorForm.monitor_type === "database") {
                const firstDb = dbConns[0];
                monitorForm.target = firstDb ? firstDb.id : "";
                if (!monitorForm.name && firstDb) monitorForm.name = `${firstDb.name} Health`;
              } else if (monitorForm.monitor_type === "tcp") {
                if (monitorForm.target === "https://" || monitorForm.target.startsWith("dbc_")) monitorForm.target = "";
              } else {
                if (!monitorForm.target || monitorForm.target.startsWith("dbc_")) monitorForm.target = "https://";
              }
            }}
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white"
          >
            <option value="http">HTTP / HTTPS</option>
            <option value="tcp">TCP Port</option>
            <option value="database">Database (Saved Config)</option>
          </select>
        </div>
      </div>

      {#if monitorForm.monitor_type === "database"}
        <div class="space-y-1">
          <label for="mon-db-target" class="text-[11px] text-slate-400 font-semibold">Saved Database Config</label>
          <select
            id="mon-db-target"
            bind:value={monitorForm.target}
            on:change={() => {
              const sel = dbConns.find((c) => c.id === monitorForm.target);
              if (sel && !monitorForm.name.trim()) monitorForm.name = `${sel.name} Health`;
            }}
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white"
          >
            {#if dbConns.length === 0}
              <option value="">Belum ada config database tersimpan</option>
            {:else}
              {#each dbConns as db}<option value={db.id}>{db.name} ({db.db_type} • {db.host}:{db.port})</option>{/each}
            {/if}
          </select>
        </div>
      {:else}
        <div class="space-y-1">
          <label for="mon-target" class="text-[11px] text-slate-400 font-semibold">
            {monitorForm.monitor_type === "tcp" ? "Host & Port (host:port)" : "Endpoint URL"}
          </label>
          <input
            id="mon-target"
            type="text"
            bind:value={monitorForm.target}
            placeholder={monitorForm.monitor_type === "tcp" ? "127.0.0.1:3306" : "https://example.com"}
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white font-mono"
          />
        </div>
      {/if}

      <div class="grid {monitorForm.monitor_type === 'http' ? 'grid-cols-3' : 'grid-cols-2'} gap-2">
        <div class="space-y-1">
          <label for="mon-interval" class="text-[11px] text-slate-400 font-semibold">Check Interval (min)</label>
          <input id="mon-interval" type="number" bind:value={monitorForm.interval_minutes} placeholder="5" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
        <div class="space-y-1">
          <label for="mon-timeout" class="text-[11px] text-slate-400 font-semibold">Timeout (sec)</label>
          <input id="mon-timeout" type="number" bind:value={monitorForm.timeout_secs} placeholder="10" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
        </div>
        {#if monitorForm.monitor_type === "http"}
          <div class="space-y-1">
            <label for="mon-status" class="text-[11px] text-slate-400 font-semibold">Expected HTTP Status</label>
            <input id="mon-status" type="number" bind:value={monitorForm.expected_status} placeholder="200" class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-white" />
          </div>
        {/if}
      </div>
      <div class="flex justify-end gap-2 pt-1">
        <button type="button" on:click={() => (showMonitorModal = false)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer active:scale-95">Cancel</button>
        <button type="button" on:click={saveMonitor} class="px-3 py-1.5 rounded-xl bg-emerald-500 text-slate-950 font-bold cursor-pointer active:scale-95">Save</button>
      </div>
    </div>
  </div>
{/if}

{#if activeSchedDb}
  {@const modalScheds = dbSchedules.filter((s) => s.connection_id === activeSchedDb?.id)}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-md max-h-[85vh] flex flex-col gap-3 text-xs">
      <div class="flex items-center justify-between pb-2 border-b border-slate-800">
        <div>
          <h3 class="text-sm font-bold text-white">Auto-Backup: {activeSchedDb.name}</h3>
          <p class="text-[11px] text-slate-400">{activeSchedDb.database_name}</p>
        </div>
        <button type="button" on:click={() => (activeSchedDb = null)} class="text-slate-400 hover:text-white cursor-pointer">
          <X class="w-4 h-4" />
        </button>
      </div>
      <div class="flex-1 overflow-y-auto space-y-2">
        {#if modalScheds.length === 0}
          <div class="p-4 text-center text-slate-400 bg-slate-950/60 rounded-xl border border-slate-800">
            Belum ada jadwal auto-backup untuk database ini.
          </div>
        {:else}
          {#each modalScheds as sc (sc.id)}
            <div class="flex items-center justify-between p-2.5 rounded-xl bg-slate-950/80 border border-slate-800">
              <div>
                <div class="font-mono font-bold text-amber-300">{sc.cron_expr || `every ${sc.interval_minutes}m`}</div>
                <div class="text-[11px] text-slate-400">
                  Keep last {sc.keep_last} • {sc.enabled ? "Active" : "Paused"}
                  {sc.last_status ? ` • ${sc.last_status}` : ""}
                </div>
              </div>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  on:click={() => openEditSchedule(sc)}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 cursor-pointer active:scale-95"
                  title="Edit"
                >
                  <Edit3 class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  on:click={async () => {
                    await invoke("dbm_delete_schedule", { id: sc.id });
                    await loadDbOverview();
                  }}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-rose-400 cursor-pointer active:scale-95"
                  title="Delete"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          {/each}
        {/if}
      </div>
      <div class="flex justify-between items-center pt-2 border-t border-slate-800">
        <button
          type="button"
          on:click={() => {
            if (!activeSchedDb) return;
            schedForm = {
              id: "",
              connection_id: activeSchedDb.id,
              cronPreset: "0 0 * * *",
              cron_expr: "0 0 * * *",
              interval_minutes: 1440,
              keep_last: 7,
              enabled: true,
            };
            showSchedModal = true;
          }}
          class="px-3 py-1.5 rounded-xl bg-cyan-500 text-slate-950 font-bold flex items-center gap-1 cursor-pointer active:scale-95"
        >
          <Plus class="w-3.5 h-3.5" /> Tambah Jadwal
        </button>
        <button type="button" on:click={() => (activeSchedDb = null)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer">
          Tutup
        </button>
      </div>
    </div>
  </div>
{/if}

{#if activeBackupDb}
  {@const modalBackups = dbHistory.filter((b) => b.connection_id === activeBackupDb?.id)}
  <div class="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
    <div class="bg-slate-900 border border-slate-700 rounded-2xl p-4 w-full max-w-lg max-h-[85vh] flex flex-col gap-3 text-xs">
      <div class="flex items-center justify-between pb-2 border-b border-slate-800">
        <div>
          <h3 class="text-sm font-bold text-white">Backup History: {activeBackupDb.name}</h3>
          <p class="text-[11px] text-slate-400">Riwayat backup manual &amp; terjadwal (.sql.gz)</p>
        </div>
        <button type="button" on:click={() => (activeBackupDb = null)} class="text-slate-400 hover:text-white cursor-pointer">
          <X class="w-4 h-4" />
        </button>
      </div>
      <div class="flex-1 overflow-y-auto space-y-1.5">
        {#if modalBackups.length === 0}
          <div class="p-4 text-center text-slate-400 bg-slate-950/60 rounded-xl border border-slate-800">
            Belum ada riwayat backup untuk database ini.
          </div>
        {:else}
          {#each modalBackups as bk (bk.id)}
            <div class="flex items-center justify-between gap-2 p-2.5 rounded-xl bg-slate-950/80 border border-slate-800">
              <div class="min-w-0">
                <div class="font-mono text-slate-200 truncate">{bk.file_path.split(/[\\/]/).pop()}</div>
                <div class="text-[11px] text-slate-400">
                  {new Date(bk.created_at * 1000).toLocaleString()} • {Math.round(bk.size_bytes / 1024)} KB
                </div>
              </div>
              <button
                type="button"
                disabled={restoringDbId === activeBackupDb.id}
                on:click={() => activeBackupDb && restoreSpecificBackup(activeBackupDb, bk.file_path)}
                class="px-2.5 py-1 rounded-lg bg-amber-500/15 hover:bg-amber-500/30 text-amber-300 font-semibold shrink-0 cursor-pointer active:scale-95"
              >
                {restoringDbId === activeBackupDb.id ? "Restoring..." : "Restore"}
              </button>
            </div>
          {/each}
        {/if}
      </div>
      <div class="flex justify-between items-center pt-2 border-t border-slate-800">
        <button
          type="button"
          disabled={!!backingUpDbIds[activeBackupDb.id]}
          on:click={() => activeBackupDb && backupDbNow(activeBackupDb.id)}
          class="px-3 py-1.5 rounded-xl bg-emerald-500 text-slate-950 font-bold flex items-center gap-1 cursor-pointer active:scale-95 disabled:opacity-60"
        >
          {#if backingUpDbIds[activeBackupDb.id]}
            <Loader2 class="w-3.5 h-3.5 animate-spin" />
          {:else}
            <Download class="w-3.5 h-3.5" />
          {/if}
          <span>Backup Sekarang</span>
        </button>
        <button type="button" on:click={() => (activeBackupDb = null)} class="px-3 py-1.5 rounded-xl bg-slate-800 text-slate-300 cursor-pointer">
          Tutup
        </button>
      </div>
    </div>
  </div>
{/if}

{#if shareModalTarget}
  <div class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4">
    <div class="w-full max-w-md rounded-2xl bg-slate-900 border border-cyan-500/30 p-5 space-y-3 text-xs shadow-2xl">
      <div class="flex items-center justify-between border-b border-slate-800 pb-3">
        <div class="flex items-center gap-2.5 min-w-0">
          <div class="w-8 h-8 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-400 shrink-0">
            <Share2 class="w-4 h-4" />
          </div>
          <div class="min-w-0">
            <h3 class="text-sm font-bold text-white truncate">
              Share {shareModalTarget.itemType === "ssh" ? "SSH Server" : shareModalTarget.itemType === "db" ? "Database Config" : "Uptime Monitor"}
            </h3>
            <p class="text-[11px] text-cyan-300 truncate">{shareModalTarget.itemName}</p>
          </div>
        </div>
        <button
          type="button"
          on:click={() => (shareModalTarget = null)}
          class="p-1 rounded-lg hover:bg-slate-800 text-slate-400 hover:text-white cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <div class="px-3 py-2 rounded-xl bg-slate-950/70 border border-slate-800 text-[11px] font-mono text-slate-300 truncate">
        {shareModalTarget.summary}
      </div>

      <input
        type="text"
        bind:value={shareSearchQuery}
        placeholder="Cari nama device, email, atau device ID..."
        class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500/50"
      />

      <div class="max-h-64 overflow-y-auto space-y-1.5 pr-1">
        {#if shareDeviceCandidates.length === 0}
          <div class="text-slate-500 py-8 text-center">
            Tidak ada device atau kontak yang ditemukan.
          </div>
        {:else}
          {#each shareDeviceCandidates as dev}
            <div class="flex items-center justify-between gap-2 px-3 py-2.5 rounded-xl bg-slate-950/80 border border-slate-800 hover:border-slate-700 transition">
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-1.5">
                  <span class="w-2 h-2 rounded-full shrink-0 {dev.is_online ? 'bg-emerald-400' : 'bg-slate-600'}"></span>
                  <span class="font-semibold text-white truncate">{dev.name}</span>
                  {#if dev.auto_accept}
                    <span class="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[9px] font-semibold shrink-0">
                      Auto-Accept
                    </span>
                  {/if}
                </div>
                <div class="text-[10px] text-slate-400 truncate mt-0.5">
                  {dev.subtitle} • <span class="font-mono">{dev.device_id}</span>
                </div>
              </div>
              <button
                type="button"
                disabled={!dev.is_online || sendingDevopsShareId !== null}
                on:click={() => sendDevopsShare(dev.device_id, dev.name)}
                class="px-3 py-1.5 rounded-xl font-bold shrink-0 cursor-pointer transition active:scale-95 disabled:opacity-40 disabled:cursor-not-allowed {dev.is_online ? 'bg-cyan-500 hover:bg-cyan-400 text-slate-950' : 'bg-slate-800 text-slate-400'}"
              >
                {#if sendingDevopsShareId === dev.device_id}
                  Mengirim...
                {:else if !dev.is_online}
                  Offline
                {:else}
                  Kirim
                {/if}
              </button>
            </div>
          {/each}
        {/if}
      </div>

      <div class="flex justify-end pt-2 border-t border-slate-800">
        <button
          type="button"
          on:click={() => (shareModalTarget = null)}
          class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer"
        >
          Tutup
        </button>
      </div>
    </div>
  </div>
{/if}
