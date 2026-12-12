<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { installRemoteMouseEvents } from "../utils/remote-mouse-events";
  import {
    Monitor,
    Shield,
    Lock,
    Key,
    Keyboard,
    RefreshCw,
    Play,
    Check,
    X,
    Maximize,
    Minimize,
    LogOut,
    Copy,
    Laptop,
    AlertCircle,
    MonitorPlay,
    Square,
    Sparkles,
    ChevronDown,
    ChevronUp,
    MousePointer,
    Search,
    Plus,
    Tv,
    Smartphone,
    Radio,
    Volume2,
    VolumeX,
    Power,
    PictureInPicture2,
    PenTool,
    Zap,
    QrCode,
    Gamepad2,
  } from "lucide-svelte";
  import QRCode from "qrcode";
  import { invoke } from "@tauri-apps/api/core";
  import { notifyToast } from "../stores/presence";
  import AnnotationOverlay from "./AnnotationOverlay.svelte";
  import AndroidMirrorModal from "./AndroidMirrorModal.svelte";
  import IosMirrorModal from "./IosMirrorModal.svelte";
  import { triggerWakeOnLan } from "../stores/wol";
  import { isDraggingFiles } from "../stores/state";
  import { raydropApi } from "../utils/tauri-ipc";
  import {
    remoteHostSettings,
    isHostSharingScreen,
    clientRemoteStream,
    activeRemoteSession,
    remoteConnectionStatus,
    remoteErrorMessage,
    remoteLatencyMs,
    remoteStreamFps,
    remoteVideoRecovering,
    isolatedRemoteHostReady,
    remoteStreamMbps,
    remoteHostMonitors,
    activeMonitorIndex,
    remoteCursorShape,
    remoteSessionMode,
    remotePreferGpuCapture,
    activeGamepadCount,
    remoteDebugInfo,
    remoteInputWarning,
    setRemoteSessionMode,
    loadRemoteDesktopSettings,
    saveRemoteDesktopSettings,
    connectToRemoteHost,
    disconnectRemoteSession,
    sendInputToHost,
    sendPasteKeyToHost,
    triggerLocalClipboardSyncNow,
    sendShortcutToHost,
    switchRemoteMonitor,
    sendPowerActionToHost,
    initRemoteDesktopListener,
    startHostScreenCapture,
    stopHostScreenCapture,
    acquireHostScreenStream,
    resumeClientAudio,
    setClientAudioMuted,
    pendingRemoteAuthRequest,
    acceptPendingRemoteRequest,
    rejectPendingRemoteRequest,
  } from "../stores/remote_desktop";
  import { contacts, lanContacts, lanStatusMap, refreshLanStatuses } from "../stores/contacts";
  import LanInfoModal from "./LanInfoModal.svelte";
  import type { LanStatusInfo } from "../utils/tauri-ipc";
  import { cloudMyDevices, appSettings } from "../stores/state";
  import { peerAvatars, loadPeerAvatar } from "../stores/avatars";
  import { formatLastOnline, formatLastOnlineCompact } from "../utils/time";

  let selectedTargetDeviceId = "";
  let inputPin = "";

  // Modals & Navigation state
  let isHostSettingsModalOpen = false;
  let isConnectPinModalOpen = false;
  let isManualConnectModalOpen = false;
  let manualDeviceIdInput = "";
  let selectedPeer: {
    id: string;
    name: string;
    type: string;
    isOnline: boolean;
    lastSeenAt?: number;
  } | null = null;
  let searchQuery = "";
  let filterType: "all" | "cloud" | "lan" | "contacts" = "all";

  // Host configuration state
  let hostEnabled = true;
  let hostPin = "";
  let hostUnattended = true;
  let isSavingSettings = false;
  let saveSuccess = false;

  // Change PIN modal state
  let isChangePinModalOpen = false;
  let newPin = "";
  let confirmPin = "";
  let pinChangeError = "";
  let pinChangeSuccess = false;

  // Viewer state
  let videoEl: HTMLVideoElement | null = null;
  let viewerContainerEl: HTMLDivElement | null = null;
  let videoCanvasWrapEl: HTMLDivElement | null = null;
  let isPointerLocked = false;
  let pointerLockedAt = 0;
  let showGameModeToast = false;
  let vigemInstalled = false;
  let installingVigem = false;

  async function refreshVigemStatus() {
    try {
      vigemInstalled = await invoke<boolean>("check_vigem_installed");
    } catch (_) {
      vigemInstalled = false;
    }
  }

  async function handleInstallVigemDriver() {
    installingVigem = true;
    try {
      const msg = await invoke<string>("install_vigem_driver");
      await refreshVigemStatus();
      notifyToast("Gamepad Driver Ready", msg, "emerald");
    } catch (e) {
      notifyToast("Gamepad Driver Failed", String(e), "rose", 6000);
    } finally {
      installingVigem = false;
    }
  }

  function triggerGameModeHintToast() {
    showGameModeToast = true;
  }

  $: if ($remoteSessionMode !== "game") {
    isPointerLocked = false;
    if (typeof document !== "undefined" && document.pointerLockElement) {
      try {
        document.exitPointerLock?.();
      } catch (_) {}
    }
  }
  let isFullscreen = false;
  let showToolbar = true;
  let showMonitorBar = true;
  let hideLocalCursor = false;
  let lockKeyboardToHost = true;
  let touchpadMode =
    typeof window !== "undefined" &&
    ("ontouchstart" in window || navigator.maxTouchPoints > 0);
  let showVirtualTouchCursor = false;
  let touchCursorX = 0.5;
  let touchCursorY = 0.5;
  let virtualCursorLeft = 0;
  let virtualCursorTop = 0;
  let touchStartTime = 0;
  let touchMaxFingers = 0;
  let touchMovedDist = 0;
  let lastSingleTouchX = 0;
  let lastSingleTouchY = 0;
  let lastTapEndTime = 0;
  let isTouchDraggingLeft = false;
  let showMobileKeyboard = false;
  let mobileKeyboardInputEl: HTMLInputElement | null = null;
  let autoKeyboardCheckTimers: number[] = [];
  let lastMobileSpecialKeyAt = 0;

  function openMobileKeyboard() {
    showMobileKeyboard = true;
    setTimeout(() => {
      mobileKeyboardInputEl?.focus();
    }, 20);
  }

  function closeMobileKeyboard() {
    showMobileKeyboard = false;
    mobileKeyboardInputEl?.blur();
  }

  function toggleMobileKeyboard() {
    if (showMobileKeyboard) {
      closeMobileKeyboard();
    } else {
      openMobileKeyboard();
    }
  }

  function scheduleAutoKeyboardCheck() {
    for (const t of autoKeyboardCheckTimers) clearTimeout(t);
    autoKeyboardCheckTimers = [];
    if ($remoteCursorShape === "text") {
      openMobileKeyboard();
      return;
    }
    autoKeyboardCheckTimers.push(
      window.setTimeout(() => {
        if (isClientConnected && $remoteCursorShape === "text") openMobileKeyboard();
      }, 180),
      window.setTimeout(() => {
        if (isClientConnected && $remoteCursorShape === "text") openMobileKeyboard();
      }, 420),
    );
  }

  function handleMobileKeyboardKeyDown(e: KeyboardEvent) {
    if (!isClientConnected) return;
    if (e.key === "Unidentified") return;
    const special = ["Backspace", "Enter", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
    if (special.includes(e.key)) {
      e.preventDefault();
      lastMobileSpecialKeyAt = performance.now();
      sendInputToHost({ t: "kk", k: e.key, c: e.code || e.key, a: "down" });
      sendInputToHost({ t: "kk", k: e.key, c: e.code || e.key, a: "up" });
    }
  }

  function handleMobileKeyboardInput(e: Event) {
    if (!isClientConnected) return;
    const ie = e as InputEvent;
    const inputType = ie.inputType || "";
    const recentlySentSpecial = performance.now() - lastMobileSpecialKeyAt < 80;

    if (inputType === "deleteContentBackward") {
      if (!recentlySentSpecial) {
        sendInputToHost({ t: "kk", k: "Backspace", c: "Backspace", a: "down" });
        sendInputToHost({ t: "kk", k: "Backspace", c: "Backspace", a: "up" });
      }
    } else if (inputType === "insertLineBreak" || inputType === "insertParagraph") {
      if (!recentlySentSpecial) {
        sendInputToHost({ t: "kk", k: "Enter", c: "Enter", a: "down" });
        sendInputToHost({ t: "kk", k: "Enter", c: "Enter", a: "up" });
      }
    } else {
      const text = ie.data || mobileKeyboardInputEl?.value || "";
      for (const ch of text) {
        sendInputToHost({ t: "kk", k: ch, c: "", a: "down" });
        sendInputToHost({ t: "kk", k: ch, c: "", a: "up" });
      }
    }

    if (mobileKeyboardInputEl) {
      mobileKeyboardInputEl.value = "";
    }
  }
  let isAudioMuted = false;
  let isPiP = false;
  let showAnnotation = false;
  let isSecondDisplayFill = false;
  let isPowerMenuOpen = false;
  let isAndroidMirrorModalOpen = false;
  let isIosMirrorModalOpen = false;
  const isMobileClient =
    typeof navigator !== "undefined" &&
    /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
  let isSecondScreenModalOpen = false;
  let isSecondScreenActive = false;
  let isSecondScreenLoading = false;
  let secondScreenUrl = "";
  let secondScreenQrDataUrl = "";
  let secondScreenError = "";
  let showVirtualDisplayGuide = false;
  let secondScreenTimer: any = null;
  let secondScreenInFlight = false;
  let secondScreenLastSendAt = 0;
  let secondScreenVideoEl: HTMLVideoElement | null = null;
  let secondScreenCanvasEl: HTMLCanvasElement | null = null;
  let secondScreenCtx: CanvasRenderingContext2D | null = null;
  let secondScreenStream: MediaStream | null = null;
  let secondScreenMonitors: { index: number; name: string; width: number; height: number; is_primary: boolean }[] = [];
  let selectedSecondScreenMonitorIdx = 0;
  let secondScreenResolutions: [number, number][] = [];
  let selectedResolutionKey = "";
  let isChangingResolution = false;
  let autoAppliedSecondaryRes = false;
  let extendPlatformInfo: {
    platform: string;
    session_type: string;
    has_xrandr: boolean;
    has_nvidia: boolean;
    virtual_active: boolean;
    virtual_output: string | null;
  } | null = null;
  let isEnablingLinuxVdd = false;
  let linuxVddNote = "";
  let isBootServiceInstalled = false;
  let isInstallingBootService = false;
  let windowsServiceStatus = "not_installed";
  let isManagingWinService = false;
  let vddStatus: { supported: boolean; installed: boolean; enabled: boolean; status_text: string } | null = null;
  let isTogglingVdd = false;
  let pendingPowerAction: "lock" | "sleep" | "restart" | "shutdown" | null = null;
  let lastMouseMoveTime = 0;
  let selectedLanBadge: { deviceId: string; deviceName: string; info: LanStatusInfo } | null = null;

  function openLanBadgeModal(deviceId: string, deviceName: string) {
    const info: LanStatusInfo = $lanStatusMap[deviceId] || {
      active: false,
      kind: "none",
      label: "WAN",
      detail: "Tidak ada jalur LAN aktif (menggunakan WAN / Relay)",
      ip: null,
      local_active: false,
      tailscale_active: false,
      mesh_active: false,
    };
    selectedLanBadge = { deviceId, deviceName, info };
    refreshLanStatuses();
  }

  $: isClientConnected =
    $remoteConnectionStatus === "connected" &&
    $activeRemoteSession?.isClient &&
    !!$clientRemoteStream;

  $: isHostActive =
    $activeRemoteSession?.isHost && $remoteConnectionStatus === "connected";

  $: if (isClientConnected && isConnectPinModalOpen) {
    isConnectPinModalOpen = false;
  }

  $: if (!isClientConnected && hideLocalCursor) {
    hideLocalCursor = false;
  }

  // Svelte action to reliably attach MediaStream to video DOM element with autoplay & unfreeze handling
  function attachStream(node: HTMLVideoElement, stream: MediaStream | null) {
    node.srcObject = stream;
    let lastPresentedAt = Date.now();
    let lastPlaybackResetAt = 0;
    let frameCallback: number | undefined;

    const playSafe = () => {
      if (node && node.srcObject) {
        node.muted = isAudioMuted;
        const playPromise = node.play();
        if (playPromise !== undefined) {
          playPromise.catch(() => {
            node.muted = true;
            isAudioMuted = true;
            node.play().catch(() => {});
          });
        }
      }
    };

    if (stream) {
      playSafe();
    }

    // Receiving/decoding frames and presenting them in the video element are separate.
    const onFrame = () => {
      lastPresentedAt = Date.now();
      frameCallback = node.requestVideoFrameCallback(onFrame);
    };
    let playbackWatchdog: ReturnType<typeof setInterval> | undefined;
    if (typeof node.requestVideoFrameCallback === "function") {
      frameCallback = node.requestVideoFrameCallback(onFrame);
      playbackWatchdog = setInterval(() => {
        const attached = node.srcObject;
        const now = Date.now();
        if (!attached || document.hidden || $remoteStreamFps <= 0
            || now - lastPresentedAt < 4000 || now - lastPlaybackResetAt < 10000) return;
        if (!node.getClientRects().length && document.pictureInPictureElement !== node) return;
        lastPlaybackResetAt = now;
        node.srcObject = null;
        node.srcObject = attached;
        playSafe();
      }, 2000);
    }

    // Auto-resume playback if paused by browser on maximize, minimize, resize, or tab blur
    const handlePause = () => {
      if (node && node.srcObject) {
        playSafe();
      }
    };

    let fsResumeTimers: ReturnType<typeof setTimeout>[] = [];
    const handleResume = () => {
      if (node && node.srcObject) {
        playSafe();
      }
    };
    const handleFullscreenResume = () => {
      handleResume();
      fsResumeTimers.push(setTimeout(handleResume, 120));
      fsResumeTimers.push(setTimeout(handleResume, 350));
    };

    node.addEventListener("pause", handlePause);
    node.addEventListener("enterpictureinpicture", () => (isPiP = true));
    node.addEventListener("leavepictureinpicture", () => (isPiP = false));
    window.addEventListener("resize", handleResume);
    window.addEventListener("focus", handleResume);
    document.addEventListener("visibilitychange", handleResume);
    document.addEventListener("fullscreenchange", handleFullscreenResume);
    document.addEventListener("webkitfullscreenchange", handleFullscreenResume);

    return {
      update(newStream: MediaStream | null) {
        if (node.srcObject !== newStream) {
          lastPresentedAt = Date.now();
          node.srcObject = newStream;
        }
        if (newStream) {
          playSafe();
        }
      },
      destroy() {
        if (playbackWatchdog !== undefined) clearInterval(playbackWatchdog);
        if (frameCallback !== undefined) node.cancelVideoFrameCallback(frameCallback);
        for (const t of fsResumeTimers) clearTimeout(t);
        fsResumeTimers = [];
        node.removeEventListener("pause", handlePause);
        window.removeEventListener("resize", handleResume);
        window.removeEventListener("focus", handleResume);
        document.removeEventListener("visibilitychange", handleResume);
        document.removeEventListener("fullscreenchange", handleFullscreenResume);
        document.removeEventListener("webkitfullscreenchange", handleFullscreenResume);
        node.srcObject = null;
      },
    };
  }

  // Combined list of reachable remote target devices
  $: availablePeers = (() => {
    const list: {
      id: string;
      name: string;
      type: string;
      isOnline: boolean;
      lastSeenAt: number;
    }[] = [];
    const seen = new Set<string>();
    const myDevId = $appSettings.device_id;

    for (const d of $cloudMyDevices) {
      if (d.device_id === myDevId || seen.has(d.device_id)) continue;
      seen.add(d.device_id);
      list.push({
        id: d.device_id,
        name: d.device_name || "My Cloud Device",
        type: "My Cloud Device",
        isOnline: d.is_online,
        lastSeenAt: d.last_seen_at || 0,
      });
    }

    for (const c of $contacts) {
      if (c.device_id === myDevId || seen.has(c.device_id)) continue;
      seen.add(c.device_id);
      list.push({
        id: c.device_id,
        name: c.custom_name || c.alias_name || "Contact",
        type: "Contact",
        isOnline: c.is_online,
        lastSeenAt: c.last_seen_at || 0,
      });
    }

    for (const l of $lanContacts) {
      if (l.device_id === myDevId || seen.has(l.device_id)) continue;
      seen.add(l.device_id);
      list.push({
        id: l.device_id,
        name: l.alias_name || "LAN Peer",
        type: "LAN Peer",
        isOnline: true,
        lastSeenAt: l.last_seen_at || 0,
      });
    }

    return list;
  })();

  $: filteredPeers = availablePeers.filter((p) => {
    if (filterType === "cloud" && p.type !== "My Cloud Device") return false;
    if (filterType === "lan" && p.type !== "LAN Peer") return false;
    if (filterType === "contacts" && p.type !== "Contact") return false;
    if (searchQuery.trim()) {
      const q = searchQuery.toLowerCase().trim();
      return p.name.toLowerCase().includes(q) || p.id.toLowerCase().includes(q);
    }
    return true;
  });

  // Automatically request avatars for all reachable peers
  $: {
    for (const p of availablePeers) {
      if (!$peerAvatars[p.id]) {
        loadPeerAvatar(p.id);
      }
    }
  }

  function openConnectModalForPeer(peer: {
    id: string;
    name: string;
    type: string;
    isOnline: boolean;
    lastSeenAt?: number;
  }) {
    if (!$appSettings.discoverable || !peer.isOnline) return;
    selectedPeer = peer;
    selectedTargetDeviceId = peer.id;
    inputPin = "";
    isConnectPinModalOpen = true;
  }

  function openManualConnectModal() {
    if (!$appSettings.discoverable) return;
    manualDeviceIdInput = "";
    isManualConnectModalOpen = true;
  }

  function proceedManualToPin() {
    const id = manualDeviceIdInput.trim();
    if (!id) return;
    selectedPeer = {
      id,
      name: id,
      type: "Custom Device",
      isOnline: true,
    };
    selectedTargetDeviceId = id;
    inputPin = "";
    isManualConnectModalOpen = false;
    isConnectPinModalOpen = true;
  }

  function handleModalConnect(withPin: boolean = true) {
    if (!selectedTargetDeviceId) return;
    const pinToSend = withPin ? inputPin.trim() : "";
    connectToRemoteHost(selectedTargetDeviceId, pinToSend);
  }

  let lockedPasteModifierDown = false;
  const onWindowFocusClipSync = () => {
    if (isClientConnected) {
      triggerLocalClipboardSyncNow(true).catch(() => {});
    }
  };

  onMount(async () => {
    initRemoteDesktopListener();
    refreshVigemStatus();
    await loadRemoteDesktopSettings();
    hostEnabled = $remoteHostSettings.enabled;
    hostPin = $remoteHostSettings.pin;
    hostUnattended = $remoteHostSettings.unattended;

    raydropApi.checkUnattendedBootService().then((res) => {
      isBootServiceInstalled = res;
    }).catch(() => {});

    raydropApi.checkWindowsServiceStatus().then((st) => {
      windowsServiceStatus = st;
    }).catch(() => {});

    refreshVddStatus();

    const unlistenLockedKeyPromise = raydropApi.listenEvent<{ k: string; c: string; a: string }>(
      "client_locked_key",
      (ev) => {
        if (!isClientConnected || !lockKeyboardToHost) return;
        const payload = {
          t: "kk",
          k: ev.k,
          c: ev.c,
          a: ev.a,
        };
        // Track modifier state locally (locked key events carry no ctrl/meta flags)
        if (ev.c === "ControlLeft" || ev.c === "ControlRight" || ev.c === "MetaLeft" || ev.c === "MetaRight") {
          lockedPasteModifierDown = ev.a === "down";
        }
        if (ev.a === "down" && lockedPasteModifierDown && ev.c === "KeyV") {
          sendPasteKeyToHost(payload);
          return;
        }
        sendInputToHost(payload);
      },
    );

    window.addEventListener("focus", onWindowFocusClipSync);
    document.addEventListener("fullscreenchange", handleFullscreenChange);
    document.addEventListener("webkitfullscreenchange", handleFullscreenChange);
  });

  onDestroy(() => {
    handleWindowBlur();
    for (const t of autoKeyboardCheckTimers) clearTimeout(t);
    autoKeyboardCheckTimers = [];
    raydropApi.setClientKeyboardLock(false).catch(() => {});
    stopSecondScreenSharing();
    window.removeEventListener("focus", onWindowFocusClipSync);
    document.removeEventListener("fullscreenchange", handleFullscreenChange);
    document.removeEventListener("webkitfullscreenchange", handleFullscreenChange);
    if (typeof navigator !== "undefined" && (navigator as any).keyboard?.unlock) {
      (navigator as any).keyboard.unlock();
    }
  });

  let prevLockBeforeFullscreen = false;

  function syncKeyboardLockState() {
    const shouldLock = isClientConnected && (lockKeyboardToHost || isFullscreen || $remoteSessionMode === "game");
    raydropApi.setClientKeyboardLock(shouldLock).catch(() => {});
    if (shouldLock && isFullscreen) {
      if (typeof navigator !== "undefined" && (navigator as any).keyboard?.lock) {
        (navigator as any).keyboard.lock().catch(() => {});
      }
    } else {
      if (typeof navigator !== "undefined" && (navigator as any).keyboard?.unlock) {
        (navigator as any).keyboard.unlock();
      }
    }
  }

  $: if (!isClientConnected) {
    if (zoomScale !== 1 || panX !== 0 || panY !== 0) {
      zoomScale = 1;
      panX = 0;
      panY = 0;
    }
    if (showMobileKeyboard) {
      showMobileKeyboard = false;
    }
  }

  $: if (isClientConnected || !isClientConnected || lockKeyboardToHost || !lockKeyboardToHost || isFullscreen || $remoteSessionMode) {
    syncKeyboardLockState();
  }

  function handleFullscreenChange() {
    const nowFs = !!(document.fullscreenElement || (document as any).webkitFullscreenElement);
    if (nowFs !== isFullscreen) handleWindowBlur();
    if (nowFs && !isFullscreen) {
      prevLockBeforeFullscreen = lockKeyboardToHost;
      lockKeyboardToHost = true;
      showToolbar = false;
    } else if (!nowFs && isFullscreen) {
      lockKeyboardToHost = prevLockBeforeFullscreen;
    }
    isFullscreen = nowFs;
    syncKeyboardLockState();
    const resumeVid = () => {
      if (remoteVideoEl && remoteVideoEl.srcObject) {
        remoteVideoEl.play().catch(() => {});
      }
    };
    resumeVid();
    setTimeout(resumeVid, 120);
    setTimeout(resumeVid, 350);
  }

  async function handleToggleHostEnabled() {
    try {
      isSavingSettings = true;
      await saveRemoteDesktopSettings(hostEnabled, hostPin, hostUnattended);
      saveSuccess = true;
      setTimeout(() => (saveSuccess = false), 2500);

      if (!hostEnabled && $isHostSharingScreen) {
        stopHostScreenCapture();
      }
    } catch (err: any) {
      alert(`Failed to save settings: ${err?.message || err}`);
    } finally {
      isSavingSettings = false;
    }
  }

  function openChangePinModal() {
    newPin = "";
    confirmPin = "";
    pinChangeError = "";
    pinChangeSuccess = false;
    isChangePinModalOpen = true;
  }

  function closeChangePinModal() {
    isChangePinModalOpen = false;
  }

  function generateRandomPinInModal() {
    const r = Math.floor(100000 + Math.random() * 900000).toString();
    newPin = r;
    confirmPin = r;
    pinChangeError = "";
  }

  async function handleSaveNewPin() {
    pinChangeError = "";
    if (!/^\d{6}$/.test(newPin.trim())) {
      pinChangeError = "PIN must be exactly 6 digits (numbers only).";
      return;
    }
    if (newPin.trim() !== confirmPin.trim()) {
      pinChangeError = "PINs do not match. Please re-enter.";
      return;
    }

    try {
      hostPin = newPin.trim();
      await saveRemoteDesktopSettings(hostEnabled, hostPin, hostUnattended);
      pinChangeSuccess = true;
      setTimeout(() => {
        closeChangePinModal();
        pinChangeSuccess = false;
      }, 1200);
    } catch (err: any) {
      pinChangeError = `Failed to update PIN: ${err?.message || err}`;
    }
  }

  async function handleToggleScreenCapture() {
    if ($isHostSharingScreen) {
      stopHostScreenCapture();
    } else {
      await startHostScreenCapture();
    }
  }

  async function handleInstallBootService() {
    try {
      isInstallingBootService = true;
      const msg = await raydropApi.installUnattendedBootService();
      isBootServiceInstalled = await raydropApi.checkUnattendedBootService();
      alert(msg);
    } catch (err: any) {
      alert(`Boot service setup failed: ${err?.message || err}`);
    } finally {
      isInstallingBootService = false;
    }
  }

  async function handleInstallWindowsService() {
    try {
      isManagingWinService = true;
      const msg = await raydropApi.installWindowsService();
      windowsServiceStatus = await raydropApi.checkWindowsServiceStatus();
      alert(msg);
    } catch (err: any) {
      alert(`Windows Service setup failed: ${err?.message || err}`);
    } finally {
      isManagingWinService = false;
    }
  }

  async function handleUninstallWindowsService() {
    try {
      isManagingWinService = true;
      const msg = await raydropApi.uninstallWindowsService();
      windowsServiceStatus = await raydropApi.checkWindowsServiceStatus();
      alert(msg);
    } catch (err: any) {
      alert(`Windows Service uninstall failed: ${err?.message || err}`);
    } finally {
      isManagingWinService = false;
    }
  }

  function handleConnect() {
    if (!selectedTargetDeviceId) {
      alert("Please select or enter a target device first.");
      return;
    }
    // Connect with PIN (direct auto-connect) or without PIN (requires host approval)
    connectToRemoteHost(selectedTargetDeviceId, inputPin.trim());
  }

  function toggleFullscreen() {
    if (!viewerContainerEl) return;
    const fsEl = document.fullscreenElement || (document as any).webkitFullscreenElement;
    if (!fsEl) {
      const req =
        viewerContainerEl.requestFullscreen?.bind(viewerContainerEl) ||
        (viewerContainerEl as any).webkitRequestFullscreen?.bind(viewerContainerEl);
      if (req) {
        Promise.resolve(req()).catch((err) => {
          console.warn("Fullscreen request error:", err);
        });
      }
    } else {
      const exit =
        document.exitFullscreen?.bind(document) ||
        (document as any).webkitExitFullscreen?.bind(document);
      if (exit) {
        Promise.resolve(exit()).catch((err) => {
          console.warn("Exit fullscreen error:", err);
        });
      }
    }
  }

  function toggleAudioMute() {
    isAudioMuted = !isAudioMuted;
    setClientAudioMuted(isAudioMuted);
    if (videoEl) {
      videoEl.muted = isAudioMuted;
    }
  }

  async function refreshSecondScreenMonitors() {
    try {
      extendPlatformInfo = await raydropApi.getExtendPlatformInfo().catch(() => null);
      secondScreenMonitors = await raydropApi.getHostMonitors();
      if (secondScreenMonitors.length > 1) {
        const secondary = secondScreenMonitors.find((m) => !m.is_primary);
        if (secondary) {
          selectedSecondScreenMonitorIdx = secondary.index;
          await raydropApi.setHostTargetMonitor(secondary.index).catch(() => {});
          await loadResolutionsForMonitor(secondary.index);

          // Automatically upgrade tiny default virtual display resolutions (e.g. 800x600 / 1024x768) to 1366x768
          if (!autoAppliedSecondaryRes && secondary.width < 1366) {
            autoAppliedSecondaryRes = true;
            const preferred =
              secondScreenResolutions.find(([w, h]) => w === 1366 && h === 768) ||
              secondScreenResolutions.find(([w, h]) => w === 1360 && h === 768) ||
              (secondary.width < 1280
                ? secondScreenResolutions.find(([w, h]) => w === 1280 && h === 720)
                : undefined);
            if (preferred) {
              const [pw, ph] = preferred;
              await raydropApi
                .setMonitorResolution(secondary.index, pw, ph)
                .then(async () => {
                  secondScreenMonitors = await raydropApi.getHostMonitors();
                  selectedResolutionKey = `${pw}x${ph}`;
                })
                .catch(() => {});
            }
          }
          return;
        }
      } else {
        autoAppliedSecondaryRes = false;
      }
      await loadResolutionsForMonitor(selectedSecondScreenMonitorIdx);
    } catch (_) {}
  }

  async function loadResolutionsForMonitor(idx: number) {
    try {
      const list = await raydropApi.getMonitorResolutions(idx).catch(() => []);
      secondScreenResolutions = list || [];
      const cur = secondScreenMonitors.find((m) => m.index === idx);
      if (cur) {
        selectedResolutionKey = `${cur.width}x${cur.height}`;
      }
    } catch (_) {
      secondScreenResolutions = [];
    }
  }

  async function handleResolutionChange(e: Event) {
    const val = (e.target as HTMLSelectElement).value;
    if (!val) return;
    const [wStr, hStr] = val.split("x");
    const w = parseInt(wStr, 10);
    const h = parseInt(hStr, 10);
    if (!w || !h) return;
    isChangingResolution = true;
    secondScreenError = "";
    try {
      await raydropApi.setMonitorResolution(selectedSecondScreenMonitorIdx, w, h);
      selectedResolutionKey = val;
      await refreshSecondScreenMonitors();
      await raydropApi.setHostTargetMonitor(selectedSecondScreenMonitorIdx).catch(() => {});
    } catch (err: any) {
      secondScreenError = err?.message || String(err);
    } finally {
      isChangingResolution = false;
    }
  }

  async function refreshVddStatus() {
    try {
      vddStatus = await raydropApi.getVirtualDisplayStatus();
    } catch (_) {}
  }

  async function handleToggleVirtualDisplay() {
    if (!vddStatus || isTogglingVdd) return;
    isTogglingVdd = true;
    try {
      const next = !vddStatus.enabled;
      vddStatus = await raydropApi.setVirtualDisplayEnabled(next);
      await checkExtendSupport();
    } catch (err: any) {
      alert(typeof err === "string" ? err : err?.message || "Gagal mengubah status Virtual Display Driver.");
    } finally {
      isTogglingVdd = false;
    }
  }

  async function handleEnableLinuxVirtualDisplay() {
    isEnablingLinuxVdd = true;
    linuxVddNote = "";
    try {
      await raydropApi.enableLinuxVirtualDisplay(1366, 768);
      await refreshSecondScreenMonitors();
    } catch (err: any) {
      linuxVddNote = err?.message || String(err);
    } finally {
      isEnablingLinuxVdd = false;
    }
  }

  async function selectSecondScreenTouchMonitor(idx: number) {
    selectedSecondScreenMonitorIdx = idx;
    await raydropApi.setHostTargetMonitor(idx).catch(() => {});
    await loadResolutionsForMonitor(idx);
    if (isSecondScreenActive) {
      if (secondScreenTimer) {
        clearInterval(secondScreenTimer);
        secondScreenTimer = null;
      }
      if (secondScreenStream) {
        secondScreenStream.getTracks().forEach((t) => t.stop());
        secondScreenStream = null;
      }
      if (secondScreenVideoEl) {
        secondScreenVideoEl.srcObject = null;
      }
      await raydropApi.setSecondScreenSource(true, idx).catch(() => {});
    }
  }

  async function startSecondScreenSharing(forcePicker = false) {
    secondScreenError = "";
    linuxVddNote = "";
    isSecondScreenLoading = true;
    try {
      await refreshSecondScreenMonitors();
      if (
        !forcePicker &&
        extendPlatformInfo?.platform === "linux" &&
        extendPlatformInfo.session_type === "x11" &&
        extendPlatformInfo.has_xrandr &&
        secondScreenMonitors.length <= 1
      ) {
        try {
          await raydropApi.enableLinuxVirtualDisplay(1366, 768);
          await refreshSecondScreenMonitors();
        } catch (err: any) {
          linuxVddNote = err?.message || String(err);
        }
      }
      if (secondScreenTimer) {
        clearInterval(secondScreenTimer);
        secondScreenTimer = null;
      }
      if (secondScreenStream) {
        secondScreenStream.getTracks().forEach((t) => t.stop());
        secondScreenStream = null;
      }

      // When multiple monitors exist on Windows (Extended Display, e.g. MttVDD Display 2), use native Windows GDI capture directly.
      // Chromium getDisplayMedia() WGC frequently outputs solid black frames on virtual indirect displays (IddCx).
      if (!forcePicker && secondScreenMonitors.length > 1 && extendPlatformInfo?.platform === "windows") {
        const targetIdx = selectedSecondScreenMonitorIdx;
        if (isSecondScreenActive && secondScreenUrl) {
          await raydropApi.setSecondScreenSource(true, targetIdx).catch(() => {});
        } else {
          const info = await raydropApi.startSecondScreenServer(true, targetIdx);
          secondScreenUrl = info.url;
          secondScreenQrDataUrl = await QRCode.toDataURL(info.url, {
            width: 240,
            margin: 2,
            color: { dark: "#0f172a", light: "#ffffff" },
          });
          isSecondScreenActive = true;
        }
        return;
      }

      const stream: MediaStream = await (navigator.mediaDevices as any).getDisplayMedia({
        video: true,
        audio: false,
        surfaceSwitching: "include",
        selfBrowserSurface: "include",
        monitorTypeSurfaces: "include",
      });
      if (!stream || stream.getVideoTracks().length === 0) {
        secondScreenError = "Please select a Display 2 monitor or App Window to extend to your iPad/Tablet.";
        return;
      }
      secondScreenStream = stream;

      if (isSecondScreenActive && secondScreenUrl) {
        await raydropApi.setSecondScreenSource(false).catch(() => {});
      } else {
        const info = await raydropApi.startSecondScreenServer(false, selectedSecondScreenMonitorIdx);
        secondScreenUrl = info.url;
        secondScreenQrDataUrl = await QRCode.toDataURL(info.url, {
          width: 240,
          margin: 2,
          color: { dark: "#0f172a", light: "#ffffff" },
        });
        isSecondScreenActive = true;
      }

      if (!secondScreenVideoEl) {
        secondScreenVideoEl = document.createElement("video");
        secondScreenVideoEl.muted = true;
        secondScreenVideoEl.playsInline = true;
      }
      secondScreenVideoEl.srcObject = stream;
      await secondScreenVideoEl.play().catch(() => {});

      if (!secondScreenCanvasEl) {
        secondScreenCanvasEl = document.createElement("canvas");
        secondScreenCtx = null;
      }
      if (!secondScreenCtx) {
        secondScreenCtx = secondScreenCanvasEl.getContext("2d", { alpha: false });
      }

      secondScreenInFlight = false;
      secondScreenLastSendAt = 0;
      if (secondScreenTimer) clearInterval(secondScreenTimer);
      secondScreenTimer = setInterval(() => {
        if (!isSecondScreenActive || !secondScreenVideoEl || !secondScreenCanvasEl) return;
        if (secondScreenVideoEl.readyState < 2) return;
        // Backpressure: skip frame if previous IPC encode/send is still in-flight
        if (secondScreenInFlight && Date.now() - secondScreenLastSendAt < 500) return;

        const vw = secondScreenVideoEl.videoWidth;
        const vh = secondScreenVideoEl.videoHeight;
        if (!vw || !vh) return;
        const scale = Math.min(1, 1600 / vw);
        const cw = Math.round(vw * scale);
        const ch = Math.round(vh * scale);
        if (secondScreenCanvasEl.width !== cw) secondScreenCanvasEl.width = cw;
        if (secondScreenCanvasEl.height !== ch) secondScreenCanvasEl.height = ch;
        if (secondScreenCtx) {
          secondScreenInFlight = true;
          secondScreenLastSendAt = Date.now();
          secondScreenCtx.drawImage(secondScreenVideoEl, 0, 0, cw, ch);
          const dataUrl = secondScreenCanvasEl.toDataURL("image/jpeg", 0.72);
          raydropApi
            .pushSecondScreenFrame(dataUrl)
            .catch(() => {})
            .finally(() => {
              secondScreenInFlight = false;
            });
        }
      }, 42); // ~24 fps smooth stream with backpressure
    } catch (err: any) {
      secondScreenError = err?.message || String(err);
    } finally {
      isSecondScreenLoading = false;
    }
  }

  async function stopSecondScreenSharing() {
    isSecondScreenActive = false;
    isSecondScreenLoading = false;
    secondScreenInFlight = false;
    if (secondScreenTimer) {
      clearInterval(secondScreenTimer);
      secondScreenTimer = null;
    }
    if (secondScreenStream) {
      secondScreenStream.getTracks().forEach((t) => t.stop());
      secondScreenStream = null;
    }
    if (secondScreenVideoEl) {
      secondScreenVideoEl.srcObject = null;
    }
    secondScreenUrl = "";
    secondScreenQrDataUrl = "";
    await raydropApi.stopSecondScreenServer().catch(() => {});
    if (extendPlatformInfo?.platform === "linux" && extendPlatformInfo?.virtual_active) {
      await raydropApi.disableLinuxVirtualDisplay().catch(() => {});
      await refreshSecondScreenMonitors();
    }
  }

  function openSecondScreenModal() {
    isSecondScreenModalOpen = true;
    refreshSecondScreenMonitors();
    if (!isSecondScreenActive) {
      startSecondScreenSharing();
    }
  }

  async function togglePictureInPicture() {
    if (!videoEl) return;
    try {
      if (document.pictureInPictureElement) {
        await document.exitPictureInPicture();
        isPiP = false;
      } else if ((videoEl as any).requestPictureInPicture) {
        await (videoEl as any).requestPictureInPicture();
        isPiP = true;
      }
    } catch (err) {
      console.warn("Picture-in-Picture error:", err);
    }
  }

  function requestPowerAction(action: "lock" | "sleep" | "restart" | "shutdown") {
    isPowerMenuOpen = false;
    if (action === "lock") {
      sendPowerActionToHost("lock");
    } else {
      pendingPowerAction = action;
    }
  }

  function confirmPowerAction() {
    if (!pendingPowerAction) return;
    sendPowerActionToHost(pendingPowerAction);
    pendingPowerAction = null;
  }

  // Mouse & Keyboard Input Event Handlers on Remote Video Canvas
  let lastTouchInteractionAt = 0;

  function isSyntheticMouseAfterTouch(): boolean {
    return performance.now() - lastTouchInteractionAt < 650;
  }

  function handleMouseMove(e: MouseEvent) {
    if (!videoEl || !isClientConnected || isSyntheticMouseAfterTouch()) return;

    if ($remoteSessionMode === "game" && document.pointerLockElement === videoCanvasWrapEl) {
      // Skip initial WebView2/Chromium pointer-lock warp delta right after locking
      if (performance.now() - pointerLockedAt < 45) return;
      const rawDx = e.movementX || 0;
      const rawDy = e.movementY || 0;
      // Discard known Chromium pointer-lock teleport spikes
      if (Math.abs(rawDx) > 350 || Math.abs(rawDy) > 350) return;
      const dx = Math.max(-120, Math.min(120, Math.round(rawDx)));
      const dy = Math.max(-120, Math.min(120, Math.round(rawDy)));
      if (dx !== 0 || dy !== 0) {
        sendInputToHost({
          t: "mm_rel",
          dx,
          dy,
        });
      }
      return;
    }

    const now = performance.now();
    // Throttle to ~60 updates per second
    if (now - lastMouseMoveTime < 16) return;
    lastMouseMoveTime = now;

    const rect = videoEl.getBoundingClientRect();
    const x = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const y = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));

    sendInputToHost({
      t: "mm",
      x,
      y,
    });
  }

  function getVideoNormalizedCoords(e: MouseEvent): { x: number; y: number } | null {
    if (!videoEl) return null;
    const rect = videoEl.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    return {
      x: Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)),
      y: Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height)),
    };
  }

  let remoteMouseController: ReturnType<typeof installRemoteMouseEvents> | null = null;
  function remoteMouseInput(node: HTMLElement) {
    const controller = installRemoteMouseEvents(node, {
      allow: () => isClientConnected && !isSyntheticMouseAfterTouch(),
      down: handleMouseDown,
      up: handleMouseUp,
      cancel: handleWindowBlur,
    });
    remoteMouseController = controller;
    return { destroy() {
      controller.destroy();
      if (remoteMouseController === controller) remoteMouseController = null;
    } };
  }

  function handleMouseDown(e: MouseEvent) {
    if (!isClientConnected || isSyntheticMouseAfterTouch()) return;
    resumeClientAudio();
    if ($remoteSessionMode === "game") {
      showToolbar = false;
    }
    const button =
      e.button === 0 ? "left" : e.button === 2 ? "right" : "middle";
    const coords =
      $remoteSessionMode === "game" && document.pointerLockElement === videoCanvasWrapEl
        ? null
        : getVideoNormalizedCoords(e);
    sendInputToHost({
      t: "mc",
      b: button,
      a: "down",
      ...(coords ? { x: coords.x, y: coords.y } : {}),
      alt: e.altKey,
      ctrl: e.ctrlKey,
      shift: e.shiftKey,
      meta: e.metaKey,
    });
  }

  function handleMouseUp(e: MouseEvent) {
    // Window-level mouseup also covers releases outside the video, including
    // toolbar/fullscreen transitions. Only release buttons pressed remotely.
    if (!isClientConnected) return;
    const button =
      e.button === 0 ? "left" : e.button === 2 ? "right" : "middle";
    const coords =
      $remoteSessionMode === "game" && document.pointerLockElement === videoCanvasWrapEl
        ? null
        : getVideoNormalizedCoords(e);
    sendInputToHost({
      t: "mc",
      b: button,
      a: "up",
      ...(coords ? { x: coords.x, y: coords.y } : {}),
      alt: e.altKey,
      ctrl: e.ctrlKey,
      shift: e.shiftKey,
      meta: e.metaKey,
    });
  }

  function handleWindowBlur() {
    remoteMouseController?.clear();
    if (!isClientConnected) return;
    // Release all modifiers when viewer window loses focus so Alt/Ctrl never get stuck on host
    sendInputToHost({
      t: "release_modifiers",
    });
  }

  function handleWheel(e: WheelEvent) {
    if (!isClientConnected) return;
    e.preventDefault();
    const dy = e.deltaY > 0 ? 120 : -120;
    sendInputToHost({
      t: "mw",
      dy,
    });
  }

  function handleContextMenu(e: MouseEvent) {
    // Prevent browser default context menu so right-click operates on remote host
    e.preventDefault();
  }

  let lastTouchY = 0;
  let zoomScale = 1;
  let panX = 0;
  let panY = 0;
  let pinchStartDist = 0;
  let pinchStartScale = 1;
  let pinchDidZoom = false;
  let pinchLastMidX = 0;
  let pinchLastMidY = 0;

  function resetMobileZoom() {
    zoomScale = 1;
    panX = 0;
    panY = 0;
    setTimeout(updateVirtualCursorScreenPos, 20);
  }

  function initPinchGesture(e: TouchEvent) {
    const dx = e.touches[0].clientX - e.touches[1].clientX;
    const dy = e.touches[0].clientY - e.touches[1].clientY;
    pinchStartDist = Math.hypot(dx, dy);
    pinchStartScale = zoomScale;
    pinchDidZoom = false;
    pinchLastMidX = (e.touches[0].clientX + e.touches[1].clientX) / 2;
    pinchLastMidY = (e.touches[0].clientY + e.touches[1].clientY) / 2;
    lastTouchY = pinchLastMidY;
  }

  function handleTwoFingerMove(e: TouchEvent): boolean {
    const dx = e.touches[0].clientX - e.touches[1].clientX;
    const dy = e.touches[0].clientY - e.touches[1].clientY;
    const dist = Math.hypot(dx, dy);
    const midX = (e.touches[0].clientX + e.touches[1].clientX) / 2;
    const midY = (e.touches[0].clientY + e.touches[1].clientY) / 2;

    if (Math.abs(dist - pinchStartDist) > 12 || zoomScale > 1.02 || pinchDidZoom) {
      pinchDidZoom = true;
      const nextScale = Math.max(1, Math.min(4, pinchStartScale * (dist / (pinchStartDist || 1))));
      zoomScale = nextScale;
      if (zoomScale <= 1.02) {
        zoomScale = 1;
        panX = 0;
        panY = 0;
      } else {
        const maxPanX = (zoomScale - 1) * (videoCanvasWrapEl?.clientWidth || window.innerWidth) * 0.55;
        const maxPanY = (zoomScale - 1) * (videoCanvasWrapEl?.clientHeight || window.innerHeight) * 0.55;
        panX = Math.max(-maxPanX, Math.min(maxPanX, panX + (midX - pinchLastMidX)));
        panY = Math.max(-maxPanY, Math.min(maxPanY, panY + (midY - pinchLastMidY)));
      }
      pinchLastMidX = midX;
      pinchLastMidY = midY;
      touchMovedDist += Math.abs(dist - pinchStartDist);
      updateVirtualCursorScreenPos();
      return true;
    }

    const diff = midY - lastTouchY;
    touchMovedDist += Math.abs(diff);
    if (Math.abs(diff) > 10) {
      sendInputToHost({ t: "mw", dy: diff > 0 ? 120 : -120 });
      lastTouchY = midY;
    }
    return true;
  }

  function getNormalizedTouchCoords(touch: Touch): { x: number; y: number } | null {
    if (!videoEl) return null;
    const rect = videoEl.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return null;
    const x = Math.max(0, Math.min(1, (touch.clientX - rect.left) / rect.width));
    const y = Math.max(0, Math.min(1, (touch.clientY - rect.top) / rect.height));
    return { x, y };
  }

  function updateVirtualCursorScreenPos() {
    if (!videoEl || !videoCanvasWrapEl) return;
    const vRect = videoEl.getBoundingClientRect();
    const wRect = videoCanvasWrapEl.getBoundingClientRect();
    if (vRect.width <= 0 || vRect.height <= 0) return;
    virtualCursorLeft = vRect.left - wRect.left + touchCursorX * vRect.width;
    virtualCursorTop = vRect.top - wRect.top + touchCursorY * vRect.height;
  }

  function handleTouchStart(e: TouchEvent) {
    if (!isClientConnected || !e.touches.length) return;
    lastTouchInteractionAt = performance.now();
    resumeClientAudio();
    touchMaxFingers = Math.max(touchMaxFingers, e.touches.length);

    if (!touchpadMode) {
      if (e.touches.length === 2) {
        touchStartTime = performance.now();
        touchMovedDist = 0;
        initPinchGesture(e);
        // Release any left-down triggered by first finger before 2nd finger landed
        sendInputToHost({ t: "mc", b: "left", a: "up", alt: false, ctrl: false, shift: false, meta: false });
        return;
      }
      const coords = getNormalizedTouchCoords(e.touches[0]);
      if (!coords) return;
      sendInputToHost({ t: "mm", x: coords.x, y: coords.y });
      sendInputToHost({ t: "mc", b: "left", a: "down", alt: false, ctrl: false, shift: false, meta: false });
      return;
    }

    // Touchpad Mode
    showVirtualTouchCursor = true;
    updateVirtualCursorScreenPos();

    if (e.touches.length === 1) {
      touchStartTime = performance.now();
      touchMovedDist = 0;
      lastSingleTouchX = e.touches[0].clientX;
      lastSingleTouchY = e.touches[0].clientY;

      // Double-tap-and-drag support (tap then immediately hold+drag within 260ms)
      if (touchStartTime - lastTapEndTime < 260) {
        isTouchDraggingLeft = true;
        sendInputToHost({ t: "mc", b: "left", a: "down", alt: false, ctrl: false, shift: false, meta: false });
      }
    } else if (e.touches.length === 2) {
      touchStartTime = performance.now();
      touchMovedDist = 0;
      initPinchGesture(e);
    }
  }

  function handleTouchMove(e: TouchEvent) {
    if (!isClientConnected || !e.touches.length) return;
    lastTouchInteractionAt = performance.now();
    e.preventDefault();

    if (!touchpadMode) {
      if (e.touches.length === 2) {
        handleTwoFingerMove(e);
        return;
      }
      const now = performance.now();
      if (now - lastMouseMoveTime < 16) return;
      lastMouseMoveTime = now;
      const coords = getNormalizedTouchCoords(e.touches[0]);
      if (!coords) return;
      sendInputToHost({ t: "mm", x: coords.x, y: coords.y });
      return;
    }

    // Touchpad Mode: 2-finger pinch-to-zoom or scroll
    if (e.touches.length === 2) {
      handleTwoFingerMove(e);
      return;
    }

    // Touchpad Mode: 1-finger relative cursor movement
    if (e.touches.length === 1) {
      const t = e.touches[0];
      const dxPx = t.clientX - lastSingleTouchX;
      const dyPx = t.clientY - lastSingleTouchY;
      lastSingleTouchX = t.clientX;
      lastSingleTouchY = t.clientY;
      touchMovedDist += Math.hypot(dxPx, dyPx);

      if ($remoteSessionMode === "game") {
        sendInputToHost({ t: "mmr", dx: Math.round(dxPx * 1.5), dy: Math.round(dyPx * 1.5) });
        return;
      }

      const rect = videoEl?.getBoundingClientRect();
      const refW = rect && rect.width > 0 ? rect.width : window.innerWidth;
      const refH = rect && rect.height > 0 ? rect.height : window.innerHeight;
      const sensitivity = 1.35;
      touchCursorX = Math.max(0, Math.min(1, touchCursorX + (dxPx * sensitivity) / refW));
      touchCursorY = Math.max(0, Math.min(1, touchCursorY + (dyPx * sensitivity) / refH));
      updateVirtualCursorScreenPos();

      const now = performance.now();
      if (now - lastMouseMoveTime < 16) return;
      lastMouseMoveTime = now;
      sendInputToHost({ t: "mm", x: touchCursorX, y: touchCursorY });
    }
  }

  function handleTouchEnd(e: TouchEvent) {
    if (!isClientConnected) return;
    lastTouchInteractionAt = performance.now();

    if (!touchpadMode) {
      if (e.touches.length === 0) {
        const elapsed = performance.now() - touchStartTime;
        if (touchMaxFingers === 2 && elapsed < 320 && touchMovedDist < 16) {
          sendInputToHost({ t: "mc", b: "right", a: "click", alt: false, ctrl: false, shift: false, meta: false });
        } else {
          sendInputToHost({ t: "mc", b: "left", a: "up", alt: false, ctrl: false, shift: false, meta: false });
          if (touchMaxFingers === 1 && elapsed < 320 && touchMovedDist < 14) {
            scheduleAutoKeyboardCheck();
          }
        }
        touchMaxFingers = 0;
      }
      return;
    }

    if (e.touches.length === 0) {
      if (pinchDidZoom) {
        pinchDidZoom = false;
        touchMaxFingers = 0;
        return;
      }
      const elapsed = performance.now() - touchStartTime;
      if (isTouchDraggingLeft) {
        isTouchDraggingLeft = false;
        sendInputToHost({ t: "mc", b: "left", a: "up", alt: false, ctrl: false, shift: false, meta: false });
      } else if (touchMaxFingers === 2 && elapsed < 320 && touchMovedDist < 16) {
        // 2-finger tap -> Right Click
        sendInputToHost({ t: "mm", x: touchCursorX, y: touchCursorY });
        sendInputToHost({ t: "mc", b: "right", a: "click", alt: false, ctrl: false, shift: false, meta: false });
      } else if (touchMaxFingers === 1 && elapsed < 260 && touchMovedDist < 10) {
        // 1-finger tap -> Left Click
        sendInputToHost({ t: "mm", x: touchCursorX, y: touchCursorY });
        sendInputToHost({ t: "mc", b: "left", a: "click", alt: false, ctrl: false, shift: false, meta: false });
        lastTapEndTime = performance.now();
        scheduleAutoKeyboardCheck();
      }
      touchMaxFingers = 0;
    }
  }

  let autoFullscreenTriggered = false;
  $: if (!isClientConnected || $remoteSessionMode !== "game") {
    autoFullscreenTriggered = false;
  } else if (viewerContainerEl && !autoFullscreenTriggered) {
    autoFullscreenTriggered = true;
    if (!document.fullscreenElement) {
      viewerContainerEl.requestFullscreen?.().catch(() => {});
    }
    triggerGameModeHintToast();
  }

  function handleSelectGameMode() {
    autoFullscreenTriggered = true;
    hideLocalCursor = false;
    setRemoteSessionMode("game");
    showToolbar = false;
    triggerGameModeHintToast();
    if (viewerContainerEl && !document.fullscreenElement) {
      viewerContainerEl.requestFullscreen?.().catch(() => {});
    }
  }

  function handleSelectDesktopMode() {
    hideLocalCursor = false;
    isPointerLocked = false;
    setRemoteSessionMode("desktop");
    if (document.pointerLockElement) {
      document.exitPointerLock?.();
    }
    if (document.fullscreenElement) {
      document.exitFullscreen?.().catch(() => {});
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (!isClientConnected) return;
    if (e.ctrlKey && e.altKey && e.shiftKey && e.code === "KeyQ") {
      e.preventDefault();
      e.stopPropagation();
      if (document.pointerLockElement) {
        document.exitPointerLock?.();
      }
      if (document.fullscreenElement) {
        document.exitFullscreen?.().catch(() => {});
      }
      showToolbar = true;
      return;
    }
    // Don't intercept if user is typing in a local input field
    const target = e.target as HTMLElement;
    if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA"))
      return;

    const isPasteShortcut = (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v";
    if (isPasteShortcut) {
      sendPasteKeyToHost({
        t: "kk",
        k: e.key,
        c: e.code,
        a: "down",
      });
    } else {
      // Send key down to host
      sendInputToHost({
        t: "kk",
        k: e.key,
        c: e.code,
        a: "down",
      });

      if ((e.ctrlKey || e.metaKey) && ["c", "x"].includes(e.key.toLowerCase())) {
        triggerLocalClipboardSyncNow();
      }
    }

    // When Keyboard Lock is ON (in Desktop Mode or Game Mode, windowed or fullscreen),
    // intercept system/browser shortcuts so they go to Host instead of local OS/browser!
    if (isFullscreen || lockKeyboardToHost) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }

    // Windowed mode: prevent common browser defaults
    if (
      ["Tab", "F5", "Alt", "Meta"].includes(e.key) ||
      (e.ctrlKey && ["w", "r", "t"].includes(e.key.toLowerCase()))
    ) {
      e.preventDefault();
    }
  }

  function handleKeyUp(e: KeyboardEvent) {
    if (!isClientConnected) return;
    const target = e.target as HTMLElement;
    if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA"))
      return;

    sendInputToHost({
      t: "kk",
      k: e.key,
      c: e.code,
      a: "up",
    });

    if (isFullscreen || lockKeyboardToHost) {
      e.preventDefault();
      e.stopPropagation();
    }
  }
</script>

<svelte:window
  on:keydown={handleKeyDown}
  on:keyup={handleKeyUp}
  on:blur={handleWindowBlur}
/>
<svelte:document
  on:visibilitychange={() => { if (document.hidden) handleWindowBlur(); }}
  on:pointerlockchange={() => {
    const wasLocked = isPointerLocked;
    isPointerLocked = !!videoCanvasWrapEl && document.pointerLockElement === videoCanvasWrapEl;
    if (isPointerLocked && !wasLocked) {
      pointerLockedAt = performance.now();
    }
    if (wasLocked && !isPointerLocked) {
      handleWindowBlur();
      showToolbar = true;
    }
  }}
/>

<div
  class="h-full w-full flex flex-col bg-slate-950 text-slate-100 overflow-hidden relative select-none"
>
  {#if isClientConnected}
    <!-- Active Remote Desktop Viewer Screen -->
    <div
      bind:this={viewerContainerEl}
      class="flex-1 w-full h-full relative flex flex-col bg-black overflow-hidden"
      on:dragenter|preventDefault={(e) => {
        if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
      }}
      on:dragover|preventDefault={(e) => {
        if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
      }}
      on:drop|preventDefault
    >
      {#if $remoteInputWarning}
        <div
          role="alert"
          class="absolute top-12 left-1/2 -translate-x-1/2 z-50 max-w-[min(90%,40rem)] rounded-lg border border-amber-500/50 bg-amber-950/90 px-3 py-2 text-xs text-amber-100 shadow-xl"
        >
          <span>Host input warning: {$remoteInputWarning}</span>
          <button
            type="button"
            class="ml-3 text-amber-300 underline"
            on:click={() => remoteInputWarning.set(null)}
          >Dismiss</button>
        </div>
      {/if}

      <!-- Unified 1-Line Docked Tab & Control Toolbar (never overlaps remote screen; collapsible via Hide button) -->
      {#if showToolbar}
        <div
          class="w-full bg-[#090d16] border-b border-slate-800/90 px-2.5 pt-[max(env(safe-area-inset-top),5px)] sm:pt-1.5 pb-1 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 shrink-0 z-40 select-none rd-dark-card"
        >
          <!-- Left: Monitor Tabs (or Single Session Tab when 1 monitor) -->
          <div class="flex items-end gap-1 min-w-0 flex-1 basis-[220px] overflow-x-auto">
            {#if $remoteHostMonitors.length > 1 && $remoteSessionMode !== "game" && showMonitorBar}
              <!-- All Displays (Combined Virtual) Tab -->
              <button
                type="button"
                on:click={() => switchRemoteMonitor(-1)}
                class="group relative flex items-center gap-1 px-2.5 py-1 rounded-t-lg text-[11px] font-medium transition-all cursor-pointer shrink-0 border border-b-0 {$activeMonitorIndex === -1
                  ? 'bg-[#171e2e] text-sky-400 border-slate-700/80 shadow-[0_-2px_10px_rgba(56,189,248,0.12)]'
                  : 'bg-transparent text-slate-400 border-transparent hover:text-slate-200 hover:bg-slate-800/50'}"
                title="All Displays (Combined)"
              >
                <svg
                  class="w-3 h-3 shrink-0 {$activeMonitorIndex === -1 ? 'text-sky-400' : 'text-slate-400 group-hover:text-slate-200'}"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                >
                  <rect x="2" y="4" width="13" height="9" rx="1.5" />
                  <path d="M6 17h5" />
                  <path d="M8.5 13v4" />
                  <path d="M18 8h2.5A1.5 1.5 0 0 1 22 9.5v7A1.5 1.5 0 0 1 20.5 18h-9A1.5 1.5 0 0 1 10 16.5V16" />
                </svg>
                <span>All</span>
              </button>

              <!-- Individual Host Monitor Tabs -->
              {#each $remoteHostMonitors as mon}
                {@const isActive = $activeMonitorIndex === mon.index}
                <button
                  type="button"
                  on:click={() => switchRemoteMonitor(mon.index)}
                  class="group relative flex items-center gap-1.5 px-2.5 py-1 rounded-t-lg text-[11px] font-semibold transition-all cursor-pointer shrink-0 border border-b-0 {isActive
                    ? 'bg-[#171e2e] text-sky-400 border-slate-700/80 shadow-[0_-2px_12px_rgba(56,189,248,0.14)]'
                    : 'bg-transparent text-slate-300 border-transparent hover:text-white hover:bg-slate-800/50'}"
                  title="{mon.name} ({mon.width}×{mon.height}){mon.is_primary ? ' • Primary' : ''}"
                >
                  {#if isActive}
                    <span class="absolute top-0 left-2 right-2 h-[2px] rounded-full bg-sky-400/90"></span>
                  {/if}
                  <Monitor
                    class="w-3 h-3 shrink-0 {isActive
                      ? 'text-sky-400'
                      : 'text-slate-400 group-hover:text-slate-200'}"
                  />
                  <span class="max-w-[110px] truncate">{mon.name}</span>
                  <span
                    class="hidden xl:inline text-[9px] font-mono px-1 rounded {isActive
                      ? 'bg-sky-500/15 text-sky-300'
                      : 'bg-slate-800/80 text-slate-400'}"
                  >
                    {mon.width}×{mon.height}
                  </span>
                </button>
              {/each}
            {:else}
              <!-- Single-Session Tab Look -->
              <div
                class="relative flex items-center gap-1.5 px-2.5 py-1 rounded-t-lg text-[11px] font-semibold bg-[#171e2e] text-sky-300 border border-b-0 border-slate-700/80 shadow-[0_-2px_12px_rgba(56,189,248,0.12)] shrink-0"
              >
                <span class="absolute top-0 left-2 right-2 h-[2px] rounded-full bg-sky-400/90"></span>
                <span class="w-2 h-2 rounded-full bg-emerald-400 animate-pulse shadow-[0_0_6px_rgba(52,211,153,0.7)]"></span>
                <Monitor class="w-3 h-3 text-sky-400 shrink-0" />
                <span class="max-w-[130px] truncate text-white" title={$activeRemoteSession?.peerAlias}>
                  {$activeRemoteSession?.peerAlias}
                </span>
              </div>
            {/if}
          </div>

          <!-- Right Group: Disconnect + Live Stats + Remote Controls (never overlaps) -->
          <div class="flex items-center flex-wrap justify-end gap-1.5 shrink-0 text-[11px]">
            <button
              type="button"
              on:click={disconnectRemoteSession}
              class="px-2.5 py-0.5 rounded-md bg-rose-500/20 hover:bg-rose-500/35 text-rose-300 border border-rose-500/45 text-[11px] font-semibold transition flex items-center gap-1 cursor-pointer active:scale-95 whitespace-nowrap shadow-sm shrink-0"
              title="Disconnect Remote Session"
            >
              <LogOut class="w-3 h-3 shrink-0" />
              <span>Disconnect</span>
            </button>

            <span class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-slate-800/90 text-cyan-300 border border-slate-700 whitespace-nowrap shrink-0">
              ⚡ {$remoteLatencyMs}ms
            </span>
            {#if $remoteStreamFps > 0 || $remoteStreamMbps > 0}
              <span
                class="inline-flex text-[10px] font-mono px-1.5 py-0.5 rounded bg-slate-800/90 text-emerald-300 border border-slate-700 whitespace-nowrap shrink-0"
                title="Live WebRTC Video FPS & Throughput"
              >
                {$remoteStreamFps} FPS • {$remoteStreamMbps.toFixed(1)} Mbps
              </span>
            {/if}

            <!-- Desktop vs Game Mode Switcher -->
            <div class="flex items-center gap-0.5 p-0.5 rounded-lg bg-slate-950/90 border border-slate-700/80 shrink-0">
              <button
                type="button"
                on:click={handleSelectDesktopMode}
                class="px-1.5 py-0.5 rounded text-[10px] font-semibold flex items-center gap-1 transition cursor-pointer {$remoteSessionMode === 'desktop'
                  ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
                  : 'text-slate-400 hover:text-white border border-transparent'}"
                title="Desktop Mode: Sharp text, Lock Screen/UAC support, dynamic cursor"
              >
                <Monitor class="w-3 h-3" />
                <span class="hidden sm:inline">Desktop</span>
              </button>
              <button
                type="button"
                on:click={handleSelectGameMode}
                class="px-1.5 py-0.5 rounded text-[10px] font-semibold flex items-center gap-1 transition cursor-pointer {$remoteSessionMode === 'game'
                  ? 'bg-purple-500/25 text-purple-300 border border-purple-500/40'
                  : 'text-slate-400 hover:text-white border border-transparent'}"
                title="Game Mode (Auto Fullscreen): 60 FPS DXGI, 35 Mbps, Pointer Lock & Gamepad. Press Ctrl+Alt+Shift+Q for menu."
              >
                <Gamepad2 class="w-3 h-3" />
                <span class="hidden sm:inline">Game</span>
                {#if $activeGamepadCount > 0}
                  <span class="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-pulse"></span>
                {/if}
              </button>
            </div>

            {#if $remoteHostMonitors.length > 1 && $remoteSessionMode !== "game"}
              <button
                type="button"
                on:click={() => (showMonitorBar = !showMonitorBar)}
                class="px-1.5 py-0.5 rounded text-[10px] font-semibold flex items-center gap-1 transition cursor-pointer border {showMonitorBar
                  ? 'bg-sky-500/15 text-sky-300 border-sky-500/35 hover:bg-sky-500/25'
                  : 'bg-slate-800 text-slate-400 border-slate-700 hover:text-white'}"
                title={showMonitorBar ? "Collapse monitor tabs" : "Expand monitor tabs"}
              >
                <Monitor class="w-3 h-3" />
                <span class="hidden xl:inline">{showMonitorBar ? "Tabs" : "Tabs"}</span>
              </button>
            {/if}

            <button
              type="button"
              on:click={() => (touchpadMode = !touchpadMode)}
              class="px-1.5 py-0.5 rounded text-[10px] font-semibold transition cursor-pointer border {touchpadMode
                ? 'bg-cyan-500/15 text-cyan-300 border-cyan-500/35'
                : 'bg-slate-800 text-slate-400 border-slate-700 hover:text-white'}"
              title={touchpadMode ? "Touchpad Mode" : "Direct Touch Mode"}
            >
              {touchpadMode ? "Touchpad" : "Touch"}
            </button>

            <button
              type="button"
              on:click={toggleMobileKeyboard}
              class="p-1 rounded transition cursor-pointer border {showMobileKeyboard
                ? 'bg-indigo-500/25 text-indigo-200 border-indigo-400/50'
                : 'bg-slate-800 text-slate-400 border-slate-700 hover:text-white'}"
              title={showMobileKeyboard ? "Hide Keyboard" : "Show Keyboard"}
            >
              <Keyboard class="w-3 h-3" />
            </button>

            <button
              type="button"
              on:click={() => (lockKeyboardToHost = !lockKeyboardToHost)}
              class="px-1.5 py-0.5 rounded text-[10px] font-semibold flex items-center gap-1 transition cursor-pointer border {lockKeyboardToHost
                ? 'bg-emerald-500/15 text-emerald-300 border-emerald-500/35'
                : 'bg-slate-800 text-slate-400 border-slate-700 hover:text-white'}"
              title={lockKeyboardToHost ? "Keyboard Lock ON (Win/Alt+Tab sent to Host)" : "Keyboard Lock OFF"}
            >
              <Lock class="w-3 h-3" />
              <span class="hidden xl:inline">{lockKeyboardToHost ? "Lock ON" : "Lock OFF"}</span>
            </button>

            <button
              type="button"
              on:click={toggleAudioMute}
              class="p-1 rounded transition cursor-pointer {!isAudioMuted
                ? 'text-emerald-400 bg-slate-800 border border-emerald-500/30'
                : 'text-slate-400 hover:text-white hover:bg-slate-800 border border-transparent'}"
              title={isAudioMuted ? "Unmute Host Audio" : "Mute Host Audio"}
            >
              {#if isAudioMuted}
                <VolumeX class="w-3.5 h-3.5" />
              {:else}
                <Volume2 class="w-3.5 h-3.5" />
              {/if}
            </button>

            <button
              type="button"
              on:click={() => (isPowerMenuOpen = !isPowerMenuOpen)}
              class="p-1 rounded transition cursor-pointer {isPowerMenuOpen
                ? 'text-amber-400 bg-slate-800 border border-amber-500/30'
                : 'text-slate-400 hover:text-amber-300 hover:bg-slate-800 border border-transparent'}"
              title="Remote Power Management (Lock, Sleep, Restart, Shutdown)"
            >
              <Power class="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              on:click={() => (hideLocalCursor = !hideLocalCursor)}
              class="p-1 rounded transition cursor-pointer {!hideLocalCursor
                ? 'text-cyan-400 bg-slate-800 border border-cyan-500/30'
                : 'text-slate-400 hover:text-white hover:bg-slate-800 border border-transparent'}"
              title={!hideLocalCursor ? "Client Cursor Active" : "Client Cursor Hidden"}
            >
              <MousePointer class="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              on:click={togglePictureInPicture}
              class="p-1 rounded transition cursor-pointer {isPiP
                ? 'text-cyan-400 bg-slate-800 border border-cyan-500/30'
                : 'text-slate-400 hover:text-white hover:bg-slate-800 border border-transparent'}"
              title={isPiP ? "Exit Mini Player (PiP)" : "Floating Mini Player (PiP)"}
            >
              <PictureInPicture2 class="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              on:click={() => (showAnnotation = !showAnnotation)}
              class="p-1 rounded transition cursor-pointer {showAnnotation
                ? 'text-rose-400 bg-slate-800 border border-rose-500/40'
                : 'text-slate-400 hover:text-white hover:bg-slate-800 border border-transparent'}"
              title="Laser Pointer & Screen Annotation"
            >
              <PenTool class="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              on:click={() => (isSecondDisplayFill = !isSecondDisplayFill)}
              class="p-1 rounded transition cursor-pointer {isSecondDisplayFill
                ? 'text-indigo-400 bg-slate-800 border border-indigo-500/40'
                : 'text-slate-400 hover:text-white hover:bg-slate-800 border border-transparent'}"
              title={isSecondDisplayFill ? "Fit Aspect Ratio" : "Second Display Mode (Fill Screen)"}
            >
              <Tv class="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              on:click={toggleFullscreen}
              class="p-1 rounded text-slate-400 hover:text-white hover:bg-slate-800 transition cursor-pointer"
              title={isFullscreen ? "Exit Fullscreen" : "Fullscreen"}
            >
              {#if isFullscreen}
                <Minimize class="w-3.5 h-3.5" />
              {:else}
                <Maximize class="w-3.5 h-3.5" />
              {/if}
            </button>

            <button
              type="button"
              on:click={() => (showToolbar = false)}
              class="p-1 rounded text-slate-400 hover:text-white hover:bg-slate-800 transition cursor-pointer shrink-0"
              title="Hide toolbar"
            >
              <ChevronUp class="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      {/if}

      <div class="flex-1 w-full relative flex flex-col bg-black overflow-hidden">
      {#if isPowerMenuOpen && showToolbar}
        <div class="absolute top-1 right-2 w-44 rounded-xl bg-slate-900 border border-slate-700 shadow-2xl py-1 z-50 text-xs rd-dark-card">
          <button type="button" on:click={() => requestPowerAction("lock")} class="w-full px-3 py-1.5 text-left text-slate-200 hover:bg-slate-800 hover:text-cyan-300 flex items-center gap-2 cursor-pointer">
            <Lock class="w-3.5 h-3.5 text-cyan-400" /> <span>Lock Screen</span>
          </button>
          <button type="button" on:click={() => requestPowerAction("sleep")} class="w-full px-3 py-1.5 text-left text-slate-200 hover:bg-slate-800 hover:text-indigo-300 flex items-center gap-2 cursor-pointer">
            <Minimize class="w-3.5 h-3.5 text-indigo-400" /> <span>Sleep PC</span>
          </button>
          <button type="button" on:click={() => requestPowerAction("restart")} class="w-full px-3 py-1.5 text-left text-amber-300 hover:bg-slate-800 flex items-center gap-2 cursor-pointer">
            <RefreshCw class="w-3.5 h-3.5 text-amber-400" /> <span>Restart PC</span>
          </button>
          <button type="button" on:click={() => requestPowerAction("shutdown")} class="w-full px-3 py-1.5 text-left text-rose-400 hover:bg-rose-950/50 flex items-center gap-2 cursor-pointer">
            <Power class="w-3.5 h-3.5 text-rose-400" /> <span>Shutdown PC</span>
          </button>
        </div>
      {/if}
      <!-- Tiny Top Arrow Trigger Handle (shown when toolbar is hidden) -->
      {#if !showToolbar && $remoteSessionMode !== "game"}
        <button
          type="button"
          on:click={() => (showToolbar = true)}
          class="absolute top-0 left-1/2 -translate-x-1/2 w-12 h-3.5 z-50 bg-slate-900/90 hover:bg-slate-800 text-slate-400 hover:text-cyan-400 border-x border-b border-slate-700/80 rounded-b-md flex items-center justify-center cursor-pointer shadow-md transition-all group"
          title="Show remote controls"
        >
          <ChevronDown class="w-3 h-3 group-hover:translate-y-0.5 transition-transform" />
        </button>
      {/if}

      <!-- Game Mode Hint Banner with Manual Close Button -->
      {#if showGameModeToast && $remoteSessionMode === "game"}
        <div
          class="pointer-events-auto absolute top-5 left-1/2 -translate-x-1/2 z-50 flex items-center gap-2.5 px-4 py-2 rounded-full bg-slate-950/95 border border-purple-500/50 shadow-2xl backdrop-blur-md text-xs text-slate-100 animate-in fade-in duration-200"
        >
          <Gamepad2 class="w-4 h-4 text-purple-400 shrink-0" />
          <span>
            Game Mode Aktif • Tekan
            <kbd class="px-1.5 py-0.5 mx-1 rounded bg-slate-800 border border-purple-400/40 font-mono text-[11px] text-purple-200">Ctrl+Alt+Shift+Q</kbd>
            untuk menu & disconnect
          </span>
          <button
            type="button"
            on:click|stopPropagation={() => (showGameModeToast = false)}
            class="ml-1 p-1 rounded-full text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
            title="Tutup pesan"
            aria-label="Tutup pesan"
          >
            <X class="w-3.5 h-3.5" />
          </button>
        </div>
      {/if}

      <!-- Main Video Display Canvas -->
      <!-- svelte-ignore a11y-no-static-element-interactions -->
      <div
        bind:this={videoCanvasWrapEl}
        class="flex-1 w-full h-full flex items-center justify-center bg-black overflow-hidden relative"
        style="cursor: {hideLocalCursor || isPointerLocked ? 'none' : $remoteCursorShape};"
        on:mousemove={handleMouseMove}
        use:remoteMouseInput
        on:wheel={handleWheel}
        on:contextmenu={handleContextMenu}
        on:touchstart={handleTouchStart}
        on:touchmove={handleTouchMove}
        on:touchend={handleTouchEnd}
      >
        <input
          bind:this={mobileKeyboardInputEl}
          type="text"
          autocapitalize="off"
          autocomplete="off"
          autocorrect="off"
          spellcheck={false}
          aria-label="Remote Mobile Keyboard Input"
          on:keydown={handleMobileKeyboardKeyDown}
          on:input={handleMobileKeyboardInput}
          on:blur={() => (showMobileKeyboard = false)}
          class="fixed -left-[9999px] top-0 w-px h-px opacity-0 pointer-events-none"
        />
        <video
          bind:this={videoEl}
          use:attachStream={$clientRemoteStream}
          autoplay
          playsinline
          muted={isAudioMuted}
          style="transform: translate({panX}px, {panY}px) scale({zoomScale}); transform-origin: center center;"
          class="{isSecondDisplayFill ? 'w-full h-full object-fill' : 'max-w-full max-h-full object-contain'} pointer-events-none select-none shadow-2xl transition-transform duration-75 ease-out"
        ></video>
        {#if $remoteVideoRecovering}
          <div role="status" class="pointer-events-none absolute bottom-4 left-1/2 z-30 -translate-x-1/2 rounded-lg bg-slate-950/90 px-3 py-2 text-xs text-slate-200">
            { $remoteLatencyMs > 0 ? 'Menyambungkan ulang video...' : 'Menunggu respons kontrol dari host...' }
          </div>
        {/if}
        {#if zoomScale > 1.05}
          <button
            type="button"
            on:click|stopPropagation={resetMobileZoom}
            class="absolute bottom-3 right-3 z-40 px-2.5 py-1 rounded-full bg-slate-900/90 border border-cyan-500/40 text-[11px] font-mono font-bold text-cyan-300 shadow-lg backdrop-blur-md cursor-pointer"
          >
            {zoomScale.toFixed(1)}x • Reset
          </button>
        {/if}
        {#if $remoteLatencyMs === 0 && $remoteStreamFps === 0 && (!videoEl || videoEl.readyState < 2)}
          <div class="pointer-events-none absolute inset-0 flex items-center justify-center z-20">
            <div class="pointer-events-auto px-4 py-3 rounded-2xl bg-slate-900/95 border border-cyan-500/30 shadow-2xl flex flex-col items-center gap-2 text-xs text-slate-200 backdrop-blur-md">
              <div class="flex items-center gap-2.5">
                <RefreshCw class="w-4 h-4 text-cyan-400 animate-spin" />
                <span class="font-medium">Connecting P2P video stream...</span>
              </div>
              {#if $remoteDebugInfo}
                <span class="text-[10px] font-mono text-slate-400">{$remoteDebugInfo}</span>
              {/if}
              <button
                type="button"
                on:click={() => disconnectRemoteSession()}
                class="mt-1 px-3 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 hover:text-white text-[11px] border border-slate-700 transition cursor-pointer"
              >
                Cancel
              </button>
            </div>
          </div>
        {/if}
        {#if touchpadMode && showVirtualTouchCursor && $remoteSessionMode !== "game"}
          <div
            style="left: {virtualCursorLeft}px; top: {virtualCursorTop}px;"
            class="pointer-events-none absolute z-30 -translate-x-[2px] -translate-y-[2px] drop-shadow-[0_2px_4px_rgba(0,0,0,0.85)]"
          >
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
              <path
                d="M4 3L19 12L12 14L9 21L4 3Z"
                fill="white"
                stroke="#0f172a"
                stroke-width="2"
                stroke-linejoin="round"
              />
            </svg>
          </div>
        {/if}
        <AnnotationOverlay active={showAnnotation} on:close={() => (showAnnotation = false)} />
      </div>
      </div>

      {#if isFullscreen && $isDraggingFiles}
        <div
          class="absolute inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex flex-col items-center justify-center pointer-events-none"
        >
          <div
            class="p-6 rounded-2xl border-2 border-dashed border-cyan-400 bg-slate-900/95 shadow-2xl text-center max-w-sm mx-4"
          >
            <p class="text-base font-bold text-white">
              Drop to Send Directly to {$activeRemoteSession?.peerAlias || "Host"}
            </p>
            <p class="text-xs text-slate-300 mt-1">
              Files dropped onto the Remote Desktop screen will transfer immediately.
            </p>
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <!-- Remote Desktop Full-Page Device List Dashboard -->
    <div
      class="flex-1 p-4 sm:p-6 overflow-y-auto max-w-6xl w-full mx-auto space-y-6"
    >
      <!-- Header Banner & Action Buttons -->
      <div
        class="flex flex-col xl:flex-row xl:items-center justify-between gap-3.5 pb-4 border-b border-slate-800"
      >
        <div class="flex items-center gap-3 min-w-0">
          <div
            class="w-11 h-11 rounded-2xl bg-gradient-to-br from-cyan-500/20 to-indigo-600/30 border border-cyan-500/30 flex items-center justify-center text-cyan-400 shadow-xl shadow-cyan-500/10 shrink-0"
          >
            <Monitor class="w-5 h-5 stroke-[1.8]" />
          </div>
          <div class="min-w-0">
            <h2 class="text-base sm:text-lg font-bold text-white truncate">
              Raydrop Remote Desktop
            </h2>
            <p class="text-xs text-slate-400 mt-0.5">
              Click any device below to connect with PIN or request access.
            </p>
          </div>
        </div>

        <div class="flex items-center gap-2 flex-wrap">
          {#if isHostActive}
            <div
              class="flex items-center gap-2 px-3 py-1.5 rounded-xl bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 text-xs font-semibold"
            >
              <span class="w-2.5 h-2.5 rounded-full bg-emerald-400 animate-pulse"
              ></span>
              <span
                >Host Active ({$activeRemoteSession?.peerAlias || "Remote User"})</span
              >
              <button
                type="button"
                on:click={disconnectRemoteSession}
                class="ml-1.5 px-2 py-0.5 rounded bg-rose-500/20 hover:bg-rose-500/30 text-rose-300 border border-rose-500/30 text-[11px]"
              >
                Stop
              </button>
            </div>
          {/if}

          <!-- Extend to iPad / Tablet (QR Code) Quick Button -->
          <button
            type="button"
            on:click={openSecondScreenModal}
            class="px-3 py-2 rounded-xl bg-gradient-to-r from-indigo-500/20 to-cyan-500/20 hover:from-indigo-500/30 hover:to-cyan-500/30 text-cyan-300 border border-cyan-500/40 text-xs font-semibold transition flex items-center gap-1.5 cursor-pointer active:scale-95 shadow-sm whitespace-nowrap"
            title="Use iPad, Tablet or Phone as Wireless Second Display via QR Code"
          >
            <QrCode class="w-3.5 h-3.5 text-cyan-400" />
            <span>Extend to iPad / Tablet</span>
            {#if isSecondScreenActive}
              <span class="w-2 h-2 rounded-full bg-emerald-400 animate-pulse"></span>
            {/if}
          </button>

          {#if !isMobileClient}
            <!-- Android Mirror (scrcpy + ADB) Quick Button -->
            <button
              type="button"
              on:click={() => (isAndroidMirrorModalOpen = true)}
              class="px-3 py-2 rounded-xl bg-gradient-to-r from-emerald-500/20 to-teal-500/20 hover:from-emerald-500/30 hover:to-teal-500/30 text-emerald-300 border border-emerald-500/40 text-xs font-semibold transition flex items-center gap-1.5 cursor-pointer active:scale-95 shadow-sm whitespace-nowrap"
              title="Mirror & control Android phone via USB or Wi-Fi (scrcpy + ADB)"
            >
              <Smartphone class="w-3.5 h-3.5 text-emerald-400" />
              <span>Android Mirror</span>
            </button>

            <!-- iPhone / iPad AirPlay Mirror (UxPlay) Quick Button -->
            <button
              type="button"
              on:click={() => (isIosMirrorModalOpen = true)}
              class="px-3 py-2 rounded-xl bg-gradient-to-r from-indigo-500/20 to-violet-500/20 hover:from-indigo-500/30 hover:to-violet-500/30 text-indigo-300 border border-indigo-500/40 text-xs font-semibold transition flex items-center gap-1.5 cursor-pointer active:scale-95 shadow-sm whitespace-nowrap"
              title="View-only iPhone / iPad AirPlay Mirroring (UxPlay for macOS / Linux)"
            >
              <Tv class="w-3.5 h-3.5 text-indigo-400" />
              <span>iPhone Mirror</span>
            </button>
          {/if}

          <!-- Connect by ID Quick Button -->
          <button
            type="button"
            on:click={openManualConnectModal}
            class="px-3 py-2 rounded-xl bg-slate-800/90 hover:bg-slate-700 text-slate-200 border border-slate-700 text-xs font-semibold transition flex items-center gap-1.5 cursor-pointer active:scale-95 shadow-sm whitespace-nowrap"
          >
            <Plus class="w-3.5 h-3.5 text-cyan-400" />
            <span>Connect by ID</span>
          </button>

          <!-- Host Settings Modal Trigger -->
          <button
            type="button"
            on:click={() => (isHostSettingsModalOpen = true)}
            class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-white border border-slate-700 text-xs font-semibold transition flex items-center gap-2 cursor-pointer shadow-sm active:scale-95 whitespace-nowrap"
            title="Configure Host Remote Access, Device ID & PIN"
          >
            <Shield
              class="w-4 h-4 {hostEnabled ? 'text-indigo-400' : 'text-slate-400'}"
            />
            <span>Host Settings</span>
            <span
              class="w-2 h-2 rounded-full {hostEnabled
                ? 'bg-emerald-400 animate-pulse'
                : 'bg-slate-600'}"
            ></span>
          </button>
        </div>
      </div>

      <!-- Compact Mode & Host Status Strip -->
      <div class="flex flex-wrap items-center gap-2 pt-0.5 pb-1">
        <!-- Desktop vs Game Mode Selector -->
        <div class="inline-flex items-center gap-0.5 p-0.5 rounded-full bg-slate-900 border border-slate-700/80">
          <button
            type="button"
            on:click={() => setRemoteSessionMode("desktop")}
            class="px-2.5 py-1 rounded-full text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer {$remoteSessionMode === 'desktop'
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/40'
              : 'text-slate-400 hover:text-white border border-transparent'}"
            title="Desktop Mode: Sharp UI/text, Lock Screen & UAC support"
          >
            <Monitor class="w-3 h-3" />
            <span>Desktop Mode</span>
          </button>
          <button
            type="button"
            on:click={() => setRemoteSessionMode("game")}
            class="px-2.5 py-1 rounded-full text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer {$remoteSessionMode === 'game'
              ? 'bg-purple-500/25 text-purple-300 border border-purple-500/40'
              : 'text-slate-400 hover:text-white border border-transparent'}"
            title="Game Mode: relative mouse input and virtual Xbox 360 gamepad"
          >
            <Gamepad2 class="w-3 h-3" />
            <span>Game Mode</span>
          </button>
        </div>

        {#if $isolatedRemoteHostReady}
          <span class="px-2.5 py-1 rounded-full text-[11px] font-semibold border bg-slate-900 text-slate-400 border-slate-700/80">
            Native Windows Capture
          </span>
        {:else}
          <button
          type="button"
          on:click={() => remotePreferGpuCapture.update((v) => !v)}
          class="px-2.5 py-1 rounded-full text-[11px] font-semibold border transition cursor-pointer flex items-center gap-1.5 {$remotePreferGpuCapture
            ? 'bg-amber-500/20 text-amber-300 border-amber-500/40'
            : 'bg-slate-900 text-slate-400 border-slate-700/80 hover:text-white'}"
          title="Use the browser screen picker instead of native Windows capture"
        >
          <span class="w-1.5 h-1.5 rounded-full {$remotePreferGpuCapture ? 'bg-amber-400' : 'bg-emerald-400'}"></span>
          <span>{$remotePreferGpuCapture ? "Browser Picker: ON" : "Native Windows Capture"}</span>
          </button>
        {/if}

        <!-- Host Ready / Disabled Badge -->
        <button
          type="button"
          on:click={() => (isHostSettingsModalOpen = true)}
          class="px-2.5 py-1 rounded-full text-[11px] font-semibold border transition cursor-pointer flex items-center gap-1.5 {hostEnabled
            ? 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30 hover:bg-emerald-500/25'
            : 'bg-rose-500/15 text-rose-300 border-rose-500/30 hover:bg-rose-500/25'}"
          title="Click to configure Host Remote Access & PIN"
        >
          <span class="w-1.5 h-1.5 rounded-full {hostEnabled ? 'bg-emerald-400' : 'bg-rose-400'}"></span>
          <span>
            {hostEnabled
              ? $remoteHostSettings.pin
                ? 'Host Ready • PIN Set'
                : 'Host Ready • Approval'
              : 'Host Disabled'}
          </span>
        </button>

        <!-- Pre-Login Service Active Badge -->
        {#if windowsServiceStatus === "running"}
          <span class="px-2.5 py-1 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 text-[11px] font-semibold flex items-center gap-1">
            <Shield class="w-3 h-3 text-emerald-400" />
            <span>Pre-Login Active</span>
          </span>
        {/if}

        {#if vigemInstalled}
          <span class="px-2.5 py-1 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 text-[11px] font-semibold flex items-center gap-1" title="ViGEmBus Virtual Xbox 360 Controller aktif di Host">
            <Gamepad2 class="w-3 h-3" />
            <span>Xbox Gamepad Ready</span>
          </span>
        {:else}
          <button
            type="button"
            disabled={installingVigem}
            on:click={handleInstallVigemDriver}
            class="px-2.5 py-1 rounded-full bg-amber-500/15 hover:bg-amber-500/25 text-amber-300 border border-amber-500/30 text-[11px] font-semibold flex items-center gap-1 cursor-pointer transition active:scale-95 disabled:opacity-60"
            title="Install ViGEmBus driver agar Gamepad/Joystick terdeteksi sebagai Xbox 360 Controller di game PC"
          >
            <Gamepad2 class="w-3 h-3 {installingVigem ? 'animate-spin' : ''}" />
            <span>{installingVigem ? "Installing Driver..." : "Install Gamepad Driver"}</span>
          </button>
        {/if}

        <!-- Admin / UIPI Elevated Control Badge -->
        {#if windowsServiceStatus !== "unsupported"}
          {#if isBootServiceInstalled}
            <span
              class="px-2.5 py-1 rounded-full bg-indigo-500/15 text-indigo-300 border border-indigo-500/30 text-[11px] font-semibold"
              title="Elevated UIPI task is installed: can control Admin apps & Task Manager"
            >
              Admin/UIPI Active
            </span>
          {:else}
            <button
              type="button"
              disabled={isInstallingBootService}
              on:click={handleInstallBootService}
              class="px-2.5 py-1 rounded-full bg-amber-500/15 hover:bg-amber-500/25 text-amber-300 border border-amber-500/35 text-[11px] font-semibold transition cursor-pointer disabled:opacity-60"
              title="Click to enable Admin/UIPI privileges so remote sessions can control Task Manager & elevated apps"
            >
              {isInstallingBootService ? "Enabling Admin..." : "+ Enable Admin Control"}
            </button>
          {/if}
        {/if}

        <!-- Virtual Display Driver ON/OFF Toggle -->
        {#if vddStatus?.supported}
          <button
            type="button"
            disabled={isTogglingVdd}
            on:click={handleToggleVirtualDisplay}
            class="px-2.5 py-1 rounded-full text-[11px] font-semibold border transition cursor-pointer flex items-center gap-1 disabled:opacity-60 {vddStatus.enabled
              ? 'bg-emerald-500/15 hover:bg-rose-500/20 text-emerald-300 hover:text-rose-300 border-emerald-500/35 hover:border-rose-500/35'
              : 'bg-slate-800 hover:bg-cyan-500/20 text-slate-400 hover:text-cyan-300 border-slate-700 hover:border-cyan-500/40'}"
            title={vddStatus.enabled
              ? "Virtual Display Driver aktif (Klik untuk mematikan / OFF)"
              : "Virtual Display Driver mati (Klik untuk mengaktifkan / ON)"}
          >
            <Tv class="w-3 h-3" />
            <span>
              {#if isTogglingVdd}
                Updating VDD...
              {:else}
                Virtual Display: {vddStatus.enabled ? "ON" : "OFF"}
              {/if}
            </span>
          </button>
        {/if}
      </div>

      <!-- Windows System Service Install Prompt Banner (shown when service is not running on Windows) -->
      {#if windowsServiceStatus !== "running" && windowsServiceStatus !== "unsupported"}
        <div
          class="p-3.5 rounded-xl bg-amber-950/40 border border-amber-500/40 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs shadow-lg"
        >
          <div class="flex items-start sm:items-center gap-2.5">
            <Shield class="w-4 h-4 text-amber-400 shrink-0 mt-0.5 sm:mt-0" />
            <div class="space-y-0.5">
              <div class="flex items-center gap-2 flex-wrap">
                <span class="font-semibold text-amber-200">
                  Windows System Service
                </span>
                <span
                  class="text-[10px] px-2 py-0.5 rounded-full font-semibold bg-amber-500/20 text-amber-300 border border-amber-500/30"
                >
                  {windowsServiceStatus === "stopped" ? "Stopped" : "Not Installed"}
                </span>
              </div>
              <p class="text-[11px] text-amber-200/80">
                Install the Windows System Service so this PC can be remoted directly on the Windows PIN / Lock screen right after restart.
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={isManagingWinService}
            on:click={handleInstallWindowsService}
            class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-60 text-slate-950 font-bold text-xs transition flex items-center justify-center gap-1.5 shrink-0 cursor-pointer active:scale-95 shadow-sm"
          >
            <Shield class="w-3.5 h-3.5" />
            <span>
              {isManagingWinService
                ? "Installing..."
                : windowsServiceStatus === "stopped"
                  ? "Start / Reinstall Service"
                  : "Install Service"}
            </span>
          </button>
        </div>
      {/if}

      <!-- Error Alert Banner -->
      {#if $remoteErrorMessage}
        <div
          class="p-4 rounded-xl bg-rose-950/70 border border-rose-800/80 flex items-center justify-between gap-3 text-rose-200 text-xs shadow-lg"
        >
          <div class="flex items-center gap-2.5">
            <AlertCircle class="w-5 h-5 text-rose-400 shrink-0" />
            <span>{$remoteErrorMessage}</span>
          </div>
          <button
            type="button"
            on:click={() => remoteErrorMessage.set(null)}
            class="p-1 rounded text-rose-400 hover:text-white"
          >
            <X class="w-4 h-4" />
          </button>
        </div>
      {/if}

      <!-- Search Bar & Category Filter Tabs -->
      <div
        class="flex flex-col sm:flex-row items-stretch sm:items-center justify-between gap-3"
      >
        <!-- Filter Pills -->
        <div
          class="flex items-center gap-1.5 p-1 bg-slate-900/80 border border-slate-800 rounded-xl overflow-x-auto"
        >
          <button
            type="button"
            on:click={() => (filterType = "all")}
            class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {filterType ===
            'all'
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            All Devices ({availablePeers.length})
          </button>
          <button
            type="button"
            on:click={() => (filterType = "cloud")}
            class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {filterType ===
            'cloud'
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            Cloud Devices
          </button>
          <button
            type="button"
            on:click={() => (filterType = "lan")}
            class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {filterType ===
            'lan'
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            LAN Radar
          </button>
          <button
            type="button"
            on:click={() => (filterType = "contacts")}
            class="px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer {filterType ===
            'contacts'
              ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            Contacts
          </button>
        </div>

        <!-- Search Input -->
        <div class="relative w-full sm:w-64">
          <Search
            class="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 text-slate-500"
          />
          <input
            type="text"
            bind:value={searchQuery}
            placeholder="Search devices or ID..."
            class="w-full pl-9 pr-8 py-2 rounded-xl bg-slate-900/80 border border-slate-800 text-xs text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500 transition"
          />
          {#if searchQuery}
            <button
              type="button"
              on:click={() => (searchQuery = "")}
              class="absolute right-2.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-white"
            >
              <X class="w-3.5 h-3.5" />
            </button>
          {/if}
        </div>
      </div>

      <!-- Full-Page Device Cards Grid -->
      {#if filteredPeers.length === 0}
        <div
          class="p-12 rounded-2xl bg-slate-900/40 border border-slate-800 text-center space-y-3"
        >
          <div
            class="w-14 h-14 mx-auto rounded-2xl bg-slate-800/80 flex items-center justify-center text-slate-500"
          >
            <Laptop class="w-7 h-7" />
          </div>
          <div class="space-y-1">
            <h3 class="text-sm font-semibold text-slate-300">
              {searchQuery
                ? "No matching devices found"
                : "No reachable remote devices detected"}
            </h3>
            <p class="text-xs text-slate-500 max-w-md mx-auto">
              {searchQuery
                ? `No devices match "${searchQuery}". Try a different name or device ID.`
                : "Make sure other devices are signed into the same cloud account, on the same local Wi-Fi/LAN, or connect directly by Device ID."}
            </p>
          </div>
          <div class="pt-2">
            <button
              type="button"
              on:click={openManualConnectModal}
              class="px-4 py-2 rounded-xl bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-300 border border-cyan-500/40 text-xs font-semibold transition inline-flex items-center gap-1.5 cursor-pointer active:scale-95"
            >
              <Plus class="w-3.5 h-3.5" />
              <span>Connect by Device ID</span>
            </button>
          </div>
        </div>
      {:else}
        <div
          class="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 lg:grid-cols-4 gap-4"
        >
          {#each filteredPeers as peer}
            {@const canRemote = $appSettings.discoverable && peer.isOnline}
            <!-- Device Card with User Avatar -->
            <!-- svelte-ignore a11y-click-events-have-key-events -->
            <!-- svelte-ignore a11y-no-static-element-interactions -->
            <div
              on:click={() => canRemote && openConnectModalForPeer(peer)}
              class="p-4 rounded-2xl bg-slate-900/60 border border-slate-800/90 transition-all duration-200 shadow-lg group flex flex-col justify-between space-y-3 relative overflow-hidden {canRemote
                ? 'hover:bg-slate-800/80 hover:border-cyan-500/50 hover:shadow-cyan-500/10 cursor-pointer'
                : 'opacity-75 cursor-not-allowed'}"
              title={!$appSettings.discoverable
                ? "Your device is Hidden (Offline) — switch to Visible to remote"
                : !peer.isOnline
                  ? "Device is offline / hidden"
                  : "Click to connect Remote Desktop"}
            >
              <!-- Card Top: Avatar with Online Badge + Device Type Pill -->
              <div class="flex items-start justify-between gap-3">
                <div class="relative">
                  {#if $peerAvatars[peer.id]}
                    <img
                      src={$peerAvatars[peer.id]}
                      alt={peer.name}
                      class="w-12 h-12 rounded-full object-cover border-2 border-slate-700 group-hover:border-cyan-400 transition shadow-md"
                    />
                  {:else}
                    <div
                      class="w-12 h-12 rounded-full bg-gradient-to-br from-cyan-600 to-indigo-700 flex items-center justify-center text-white font-bold text-base border-2 border-slate-700 group-hover:border-cyan-400 transition shadow-md select-none"
                    >
                      {peer.name.charAt(0).toUpperCase()}
                    </div>
                  {/if}

                  <!-- Online indicator pill on avatar -->
                  <span
                    class="absolute bottom-0 right-0 w-3.5 h-3.5 rounded-full border-2 border-slate-900 {peer.isOnline
                      ? 'bg-emerald-400'
                      : 'bg-slate-600'}"
                    title={peer.isOnline ? "Online" : "Offline"}
                  ></span>
                </div>

                <!-- Device Type Pill & Status -->
                <div class="flex flex-col items-end gap-1">
                  <div class="flex items-center gap-1 flex-wrap justify-end">
                    {#if $lanStatusMap[peer.id]?.active}
                      {@const lanInfo = $lanStatusMap[peer.id]}
                      <button
                        type="button"
                        on:click|stopPropagation={() => openLanBadgeModal(peer.id, peer.name)}
                        class="px-2 py-0.5 rounded-md text-[10px] font-semibold border flex items-center gap-1 cursor-pointer transition {lanInfo.kind === 'tailscale'
                          ? 'bg-indigo-500/15 hover:bg-indigo-500/25 text-indigo-300 border-indigo-500/30'
                          : lanInfo.kind === 'raydrop_mesh'
                            ? 'bg-sky-500/15 hover:bg-sky-500/25 text-sky-300 border-sky-500/30'
                            : 'bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-300 border-emerald-500/30'}"
                        title="Klik untuk melihat detail jalur LAN"
                      >
                        <span>LAN • {lanInfo.kind === 'tailscale' ? 'Tailscale' : lanInfo.kind === 'raydrop_mesh' ? 'Mesh' : 'Local'}</span>
                      </button>
                    {:else if peer.isOnline}
                      <button
                        type="button"
                        on:click|stopPropagation={() => openLanBadgeModal(peer.id, peer.name)}
                        class="px-2 py-0.5 rounded-md text-[10px] font-semibold border bg-slate-800/80 hover:bg-slate-700 text-slate-400 border-slate-700 cursor-pointer transition"
                        title="Klik untuk cek status LAN"
                      >
                        WAN
                      </button>
                    {/if}
                    <span
                      class="px-2 py-0.5 rounded-md text-[10px] font-semibold border {peer.isOnline
                        ? 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30'
                        : 'bg-slate-800 text-slate-300 border-slate-700'}"
                      title={peer.isOnline ? "Online now" : formatLastOnline(peer.lastSeenAt, false)}
                    >
                      {peer.isOnline ? "Online" : formatLastOnlineCompact(peer.lastSeenAt, false)}
                    </span>
                  </div>
                  <span
                    class="text-[10px] text-slate-400 flex items-center gap-1"
                  >
                    {#if peer.type === "My Cloud Device"}
                      <Laptop class="w-3 h-3 text-cyan-400" />
                    {:else if peer.type === "LAN Peer"}
                      <Radio class="w-3 h-3 text-emerald-400" />
                    {:else}
                      <Laptop class="w-3 h-3 text-indigo-400" />
                    {/if}
                    <span class="truncate max-w-[90px]">{peer.type}</span>
                  </span>
                </div>
              </div>

              <!-- Card Middle: Device Name, ID & Last Online -->
              <div class="space-y-1">
                <h4
                  class="text-sm font-bold text-white group-hover:text-cyan-300 transition truncate"
                  title={peer.name}
                >
                  {peer.name}
                </h4>
                <div class="flex items-center justify-between text-[11px] gap-2">
                  <p
                    class="font-mono text-slate-400 group-hover:text-slate-300 transition truncate"
                    title={peer.id}
                  >
                    {peer.id}
                  </p>
                  <span
                    class="text-[10px] {peer.isOnline ? 'text-emerald-400' : 'text-slate-400'} shrink-0 truncate font-sans"
                  >
                    {peer.isOnline ? "Online now" : formatLastOnline(peer.lastSeenAt, false)}
                  </span>
                </div>
              </div>

              <!-- Card Bottom: Connect Action -->
              <div
                class="pt-2 border-t border-slate-800/80 flex items-center justify-between text-xs"
              >
                <span
                  class="text-[11px] text-slate-500 group-hover:text-cyan-400 font-medium transition flex items-center gap-1"
                >
                  <Key class="w-3 h-3" />
                  <span>Connect with PIN</span>
                </span>
                <div class="flex items-center gap-1.5">
                  {#if !peer.isOnline}
                    <button
                      type="button"
                      on:click|stopPropagation={() => triggerWakeOnLan(peer.id, peer.name)}
                      class="px-2 py-1 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 text-amber-300 border border-amber-500/30 text-[10px] font-semibold flex items-center gap-1 transition cursor-pointer"
                      title="Send Wake-on-LAN Magic Packet"
                    >
                      <Zap class="w-3 h-3" />
                      <span>Wake</span>
                    </button>
                  {/if}
                  <div
                    class="w-7 h-7 rounded-lg flex items-center justify-center transition shadow-sm {canRemote
                      ? 'bg-cyan-500/10 group-hover:bg-cyan-500 text-cyan-400 group-hover:text-slate-950'
                      : 'bg-slate-800 text-slate-600'}"
                  >
                    <Play class="w-3.5 h-3.5 fill-current ml-0.5" />
                  </div>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <!-- Connect PIN Modal (Triggered by clicking device card or manual connect) -->
  {#if isConnectPinModalOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-sm max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-cyan-500/40 p-5 shadow-2xl space-y-4"
      >
        <!-- Modal Header -->
        <div
          class="flex items-center justify-between pb-3 border-b border-slate-800"
        >
          <div class="flex items-center gap-3">
            {#if selectedPeer && $peerAvatars[selectedPeer.id]}
              <img
                src={$peerAvatars[selectedPeer.id]}
                alt={selectedPeer.name}
                class="w-10 h-10 rounded-full object-cover border border-cyan-500/40"
              />
            {:else}
              <div
                class="w-10 h-10 rounded-full bg-gradient-to-br from-cyan-600 to-indigo-700 flex items-center justify-center text-white font-bold text-sm"
              >
                {selectedPeer?.name?.charAt(0).toUpperCase() || "R"}
              </div>
            {/if}
            <div class="overflow-hidden">
              <h3 class="text-sm font-bold text-white truncate max-w-[200px]">
                {selectedPeer?.name || "Remote Host"}
              </h3>
              <p
                class="text-[11px] font-mono text-cyan-300 truncate max-w-[200px]"
              >
                {selectedPeer?.id || selectedTargetDeviceId}
              </p>
              {#if selectedPeer}
                <p class="text-[10px] {selectedPeer.isOnline ? 'text-emerald-400 font-medium' : 'text-slate-400'} truncate">
                  {selectedPeer.isOnline ? "🟢 Online now" : `⚪ ${formatLastOnline(selectedPeer.lastSeenAt, false)}`}
                </p>
              {/if}
            </div>
          </div>
          <button
            type="button"
            on:click={() => {
              if ($remoteConnectionStatus === "verifying_pin" || $remoteConnectionStatus === "connecting") {
                disconnectRemoteSession();
              }
              remoteErrorMessage.set(null);
              isConnectPinModalOpen = false;
            }}
            class="p-1 rounded text-slate-400 hover:text-white cursor-pointer"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <!-- Enter PIN Form with immediate ENTER submission -->
        <form
          on:submit|preventDefault={() => handleModalConnect(true)}
          class="space-y-4"
        >
          <div>
            <div class="flex items-center justify-between mb-1.5">
              <label
                for="rd-modal-pin"
                class="block text-xs font-semibold text-slate-300"
              >
                Host Security PIN:
              </label>
              <span class="text-[10px] text-cyan-400 font-medium">
                Press Enter to Connect
              </span>
            </div>
            <!-- svelte-ignore a11y-autofocus -->
            <input
              id="rd-modal-pin"
              type="password"
              maxlength="6"
              inputmode="numeric"
              autofocus
              bind:value={inputPin}
              on:input={() => {
                if ($remoteErrorMessage) remoteErrorMessage.set(null);
              }}
              on:keydown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  handleModalConnect(true);
                }
              }}
              placeholder="••••••"
              class="w-full px-4 py-3 rounded-xl bg-slate-950 border border-slate-700 text-base text-white placeholder-slate-600 font-mono tracking-[0.4em] focus:outline-none focus:border-cyan-400 focus:ring-1 focus:ring-cyan-400 transition text-center shadow-inner"
            />
            <p class="text-[10px] text-slate-500 mt-1.5 leading-relaxed">
              Enter host's 6-digit PIN for instant unattended access. Press
              <b>Enter</b> to connect immediately without clicking.
            </p>
          </div>

          <!-- Status indicator if currently connecting -->
          {#if $remoteConnectionStatus === "verifying_pin" || $remoteConnectionStatus === "connecting"}
            <div
              class="p-2.5 rounded-xl bg-cyan-950/60 border border-cyan-800/80 flex flex-col gap-1 text-cyan-300 text-xs"
            >
              <div class="flex items-center gap-2">
                <RefreshCw class="w-4 h-4 animate-spin text-cyan-400 shrink-0" />
                <span>
                  {$remoteConnectionStatus === "verifying_pin"
                    ? "Verifying PIN & authenticating..."
                    : "Connecting WebRTC stream..."}
                </span>
              </div>
              {#if $remoteDebugInfo}
                <span class="text-[10px] font-mono text-cyan-200/75 pl-6">{$remoteDebugInfo}</span>
              {/if}
            </div>
          {:else if $remoteErrorMessage}
            <div
              class="p-2.5 rounded-xl bg-rose-950/70 border border-rose-500/40 flex items-start gap-2 text-rose-200 text-xs"
            >
              <AlertCircle class="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
              <span class="leading-relaxed">{$remoteErrorMessage}</span>
            </div>
          {/if}

          <!-- Action Buttons -->
          <div class="space-y-2 pt-2 border-t border-slate-800">
            <button
              type="submit"
              disabled={$remoteConnectionStatus === "verifying_pin" ||
                $remoteConnectionStatus === "connecting"}
              class="w-full py-2.5 rounded-xl bg-gradient-to-r from-cyan-500 to-indigo-600 hover:from-cyan-400 hover:to-indigo-500 disabled:opacity-50 text-white font-bold text-xs shadow-lg shadow-cyan-500/20 transition flex items-center justify-center gap-2 cursor-pointer active:scale-95"
            >
              {#if $remoteConnectionStatus === "verifying_pin" || $remoteConnectionStatus === "connecting"}
                <RefreshCw class="w-4 h-4 animate-spin" />
                <span>Connecting...</span>
              {:else}
                <Play class="w-4 h-4 fill-white" />
                <span>Connect with PIN (Instant)</span>
              {/if}
            </button>

            <div class="flex items-center gap-2">
              <button
                type="button"
                on:click={() => handleModalConnect(false)}
                disabled={$remoteConnectionStatus === "verifying_pin" ||
                  $remoteConnectionStatus === "connecting"}
                class="flex-1 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-slate-300 text-xs font-semibold border border-slate-700 transition cursor-pointer"
                title="Connect without PIN and ask host user to accept permission"
              >
                Request Approval
              </button>
              <button
                type="button"
                on:click={() => {
                  if ($remoteConnectionStatus === "verifying_pin" || $remoteConnectionStatus === "connecting") {
                    disconnectRemoteSession();
                  }
                  remoteErrorMessage.set(null);
                  isConnectPinModalOpen = false;
                }}
                class="px-3.5 py-2 rounded-xl bg-slate-900 hover:bg-slate-800 text-slate-400 hover:text-white text-xs border border-slate-800 transition cursor-pointer"
              >
                Cancel
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- Host Settings Modal (Allow Remote Access, Device ID, PIN) -->
  {#if isHostSettingsModalOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-md max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-slate-800 p-5 shadow-2xl space-y-4"
      >
        <!-- Modal Header -->
        <div
          class="flex items-center justify-between pb-3 border-b border-slate-800"
        >
          <div class="flex items-center gap-2.5">
            <Shield class="w-5 h-5 text-indigo-400" />
            <div>
              <h3 class="text-sm font-bold text-white">
                Host Remote Access Settings
              </h3>
              <p class="text-[11px] text-slate-400">
                Configure remote control permissions and security PIN
              </p>
            </div>
          </div>
          <button
            type="button"
            on:click={() => (isHostSettingsModalOpen = false)}
            class="p-1 rounded text-slate-400 hover:text-white"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <div class="space-y-4">
          <!-- Allow Remote Access Toggle -->
          <div
            class="flex items-center justify-between p-3 rounded-xl bg-slate-950 border border-slate-800"
          >
            <div>
              <span class="block text-xs font-semibold text-white">
                Allow Remote Access
              </span>
              <p class="text-[11px] text-slate-400">
                Enable remote control of this computer by authorized peers
              </p>
            </div>
            <label class="relative inline-flex items-center cursor-pointer">
              <input
                type="checkbox"
                bind:checked={hostEnabled}
                on:change={handleToggleHostEnabled}
                class="sr-only peer"
              />
              <div
                class="w-9 h-5 bg-slate-800 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:border-slate-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-cyan-500"
              ></div>
            </label>
          </div>

          <!-- Host Device ID -->
          <div>
            <span class="block text-xs font-semibold text-slate-300 mb-1"
              >Your Device ID:</span
            >
            <div
              class="flex items-center justify-between p-2.5 rounded-xl bg-slate-950 border border-slate-800 font-mono text-xs text-cyan-300"
            >
              <span>{$appSettings.device_id}</span>
              <button
                type="button"
                on:click={() => {
                  navigator.clipboard.writeText($appSettings.device_id);
                  alert("Device ID copied to clipboard!");
                }}
                class="p-1 text-slate-400 hover:text-white"
                title="Copy Device ID"
              >
                <Copy class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <!-- Host Security PIN -->
          <div>
            <div class="flex items-center justify-between mb-1">
              <span class="text-xs font-semibold text-slate-300"
                >Security PIN:</span
              >
              <span
                class="text-[11px] text-emerald-400 flex items-center gap-1"
              >
                <Lock class="w-3 h-3" />
                Protected & Masked
              </span>
            </div>

            <div
              class="flex items-center justify-between p-2.5 rounded-xl bg-slate-950 border border-slate-800"
            >
              <div class="flex items-center gap-2">
                <span
                  class="font-mono text-base tracking-[0.35em] text-slate-300 select-none"
                  >••••••</span
                >
                <span class="text-[10px] text-slate-500 italic"
                  >(Always hidden)</span
                >
              </div>
              <button
                type="button"
                on:click={openChangePinModal}
                class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-cyan-300 font-semibold border border-slate-700 flex items-center gap-1.5 transition cursor-pointer active:scale-95"
              >
                <Key class="w-3.5 h-3.5" />
                <span>Change PIN</span>
              </button>
            </div>
            <p class="text-[10px] text-slate-500 mt-1">
              Clients with this PIN can connect instantly without prompting you.
            </p>
          </div>

          <!-- Host Screen Sharing -->
          <div>
            <div class="flex items-center justify-between mb-1">
              <span class="text-xs font-semibold text-slate-300"
                >Host Screen Capture:</span
              >
              <span
                class="text-[11px] {$isHostSharingScreen
                  ? 'text-emerald-400'
                  : hostEnabled
                    ? 'text-cyan-400'
                    : 'text-slate-400'} flex items-center gap-1"
              >
                <span
                  class="w-2 h-2 rounded-full {$isHostSharingScreen
                    ? 'bg-emerald-400 animate-pulse'
                    : hostEnabled
                      ? 'bg-cyan-400'
                      : 'bg-slate-600'}"
                ></span>
                {$isHostSharingScreen ? "Streaming" : hostEnabled ? "Auto-Start Ready" : "Disabled"}
              </span>
            </div>
            <div
              class="flex items-center justify-between p-2.5 rounded-xl bg-slate-950 border border-slate-800"
            >
              <div class="text-[11px] text-slate-400">
                {#if $isHostSharingScreen}
                  Screen capture is actively streaming to the connected client.
                {:else if hostEnabled}
                  Screen capture starts automatically when a client connects.
                {:else}
                  Enable Allow Remote Access above to accept remote connections.
                {/if}
              </div>
            </div>
          </div>

          <!-- Windows SYSTEM Service (Pre-Login / Lock Screen Access) -->
          <div
            class="p-3 rounded-xl bg-slate-950 border border-cyan-500/30 space-y-2"
          >
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                <Shield class="w-3.5 h-3.5 text-cyan-400" />
                <span>Windows System Service (Pre-Login PIN)</span>
              </span>
              <span
                class="text-[10px] px-2 py-0.5 rounded-full font-semibold {windowsServiceStatus === 'running'
                  ? 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
                  : windowsServiceStatus === 'stopped'
                  ? 'bg-amber-500/15 text-amber-300 border border-amber-500/30'
                  : 'bg-slate-800 text-slate-400 border border-slate-700'}"
              >
                {windowsServiceStatus === 'running'
                  ? "Running (Boot Ready)"
                  : windowsServiceStatus === 'stopped'
                  ? "Stopped"
                  : "Not Installed"}
              </span>
            </div>
            <p class="text-[11px] text-slate-400 leading-relaxed">
              Runs as a Windows <code class="text-cyan-300">SYSTEM</code> service on boot, enabling remote access and PIN entry directly on the Windows Lock/Login screen before signing in.
            </p>
            <div class="flex items-center gap-2">
              <button
                type="button"
                disabled={isManagingWinService}
                on:click={handleInstallWindowsService}
                class="flex-1 py-1.5 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 disabled:opacity-50 text-cyan-300 border border-cyan-500/40 text-xs font-semibold transition cursor-pointer"
              >
                {isManagingWinService
                  ? "Working..."
                  : windowsServiceStatus === 'running'
                  ? "Sync Config & Restart Service"
                  : "Install & Start Windows Service"}
              </button>
              {#if windowsServiceStatus !== 'not_installed' && windowsServiceStatus !== 'unsupported'}
                <button
                  type="button"
                  disabled={isManagingWinService}
                  on:click={handleUninstallWindowsService}
                  class="px-3 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 disabled:opacity-50 text-rose-300 border border-rose-500/30 text-xs font-semibold transition cursor-pointer"
                >
                  Uninstall
                </button>
              {/if}
            </div>
          </div>

          <!-- Unattended Boot & Elevated Admin Service -->
          <div
            class="p-3 rounded-xl bg-slate-950 border border-slate-800 space-y-2"
          >
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                <Zap class="w-3.5 h-3.5 text-amber-400" />
                <span>Unattended Boot & Admin Control</span>
              </span>
              <span
                class="text-[10px] px-2 py-0.5 rounded-full font-semibold {isBootServiceInstalled
                  ? 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30'
                  : 'bg-slate-800 text-slate-400 border border-slate-700'}"
              >
                {isBootServiceInstalled ? "Installed (Active)" : "Standard User"}
              </span>
            </div>
            <p class="text-[11px] text-slate-400 leading-relaxed">
              Registers an elevated Windows boot/logon task so Raydrop starts automatically after a PC restart with zero screen-share prompts and full UAC/Admin control.
            </p>
            <button
              type="button"
              disabled={isInstallingBootService}
              on:click={handleInstallBootService}
              class="w-full py-1.5 rounded-lg bg-indigo-500/20 hover:bg-indigo-500/30 disabled:opacity-50 text-indigo-300 border border-indigo-500/40 text-xs font-semibold transition cursor-pointer"
            >
              {isInstallingBootService
                ? "Requesting Admin Elevation..."
                : isBootServiceInstalled
                ? "Re-verify / Update Unattended Boot Task"
                : "Enable Unattended Boot & Admin Service"}
            </button>
          </div>

          <!-- Security Info Banner -->
          <div
            class="p-3 rounded-xl bg-slate-950/70 border border-slate-800 text-xs text-slate-400 space-y-1.5"
          >
            <div
              class="flex items-center gap-1.5 text-slate-200 font-semibold"
            >
              <Lock class="w-3.5 h-3.5 text-emerald-400" />
              <span>P2P End-to-End Encrypted (Zero-Cloud)</span>
            </div>
            <p class="text-[11px] leading-relaxed">
              Remote desktop sessions are direct peer-to-peer and encrypted
              end-to-end. No video, keystrokes, or screen data are stored on
              any server.
            </p>
          </div>
        </div>

        <div class="pt-2 border-t border-slate-800 flex justify-end">
          <button
            type="button"
            on:click={() => (isHostSettingsModalOpen = false)}
            class="px-4 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-white text-xs font-semibold transition"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- Manual Connect by ID Modal -->
  {#if isManualConnectModalOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-sm max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-slate-800 p-5 shadow-2xl space-y-4"
      >
        <div
          class="flex items-center justify-between pb-2 border-b border-slate-800"
        >
          <div class="flex items-center gap-2 text-white font-bold text-sm">
            <Laptop class="w-4 h-4 text-cyan-400" />
            <span>Connect by Device ID</span>
          </div>
          <button
            type="button"
            on:click={() => (isManualConnectModalOpen = false)}
            class="p-1 rounded text-slate-400 hover:text-white"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <form on:submit|preventDefault={proceedManualToPin} class="space-y-3">
          <div>
            <label
              for="rd-manual-target-id"
              class="block text-xs font-semibold text-slate-300 mb-1"
            >
              Enter Host Device ID:
            </label>
            <input
              id="rd-manual-target-id"
              type="text"
              autofocus
              bind:value={manualDeviceIdInput}
              placeholder="RAY-XXXX-XXXX-XXXX"
              class="w-full px-3 py-2.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white placeholder-slate-600 font-mono focus:outline-none focus:border-cyan-500 transition"
            />
          </div>

          <div
            class="flex items-center justify-end gap-2 pt-2 border-t border-slate-800"
          >
            <button
              type="button"
              on:click={() => (isManualConnectModalOpen = false)}
              class="px-3 py-1.5 rounded-xl text-xs text-slate-400 hover:text-white hover:bg-slate-800 transition"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={!manualDeviceIdInput.trim()}
              class="px-4 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 disabled:opacity-50 text-slate-950 font-bold text-xs shadow transition active:scale-95"
            >
              Next: Enter PIN
            </button>
          </div>
        </form>
      </div>
    </div>
  {/if}

  <!-- Remote Power Action Confirmation Modal -->
  {#if pendingPowerAction}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-sm max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-amber-500/40 p-5 shadow-2xl space-y-4"
      >
        <div class="flex items-center gap-3 pb-3 border-b border-slate-800">
          <div
            class="w-10 h-10 rounded-xl bg-amber-500/20 border border-amber-500/30 flex items-center justify-center text-amber-400"
          >
            <Power class="w-5 h-5" />
          </div>
          <div>
            <h3 class="text-sm font-bold text-white capitalize">
              Confirm Remote {pendingPowerAction}
            </h3>
            <p class="text-xs text-slate-400">
              Target: {$activeRemoteSession?.peerAlias || "Host PC"}
            </p>
          </div>
        </div>

        <p class="text-xs text-slate-300 leading-relaxed">
          Are you sure you want to <b>{pendingPowerAction}</b> the remote host computer?
          {pendingPowerAction === "shutdown" || pendingPowerAction === "sleep"
            ? "Your active remote desktop session will be disconnected."
            : "You will need to wait until the computer finishes rebooting to reconnect."}
        </p>

        <div class="flex items-center justify-end gap-2 pt-2 border-t border-slate-800">
          <button
            type="button"
            on:click={() => (pendingPowerAction = null)}
            class="px-3.5 py-1.5 rounded-xl text-xs text-slate-400 hover:text-white hover:bg-slate-800 transition cursor-pointer"
          >
            Cancel
          </button>
          <button
            type="button"
            on:click={confirmPowerAction}
            class="px-4 py-1.5 rounded-xl bg-rose-500 hover:bg-rose-400 text-white font-bold text-xs shadow transition cursor-pointer active:scale-95 capitalize"
          >
            Yes, {pendingPowerAction}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- Change PIN Modal -->
  {#if isChangePinModalOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/70 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-sm max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-slate-800 p-5 shadow-2xl space-y-4"
      >
        <div
          class="flex items-center justify-between pb-2 border-b border-slate-800"
        >
          <div class="flex items-center gap-2 text-white font-bold text-sm">
            <Key class="w-4 h-4 text-cyan-400" />
            <span>Set New Security PIN</span>
          </div>
          <button
            type="button"
            on:click={closeChangePinModal}
            class="p-1 rounded text-slate-400 hover:text-white"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <p class="text-xs text-slate-400">
          Enter a new 6-digit numeric PIN to protect this computer. For
          security, your PIN will never be visible on screen.
        </p>

        {#if pinChangeError}
          <div
            class="p-2.5 rounded-xl bg-rose-950/70 border border-rose-800/80 text-rose-300 text-xs flex items-center gap-2"
          >
            <AlertCircle class="w-4 h-4 shrink-0" />
            <span>{pinChangeError}</span>
          </div>
        {/if}

        {#if pinChangeSuccess}
          <div
            class="p-2.5 rounded-xl bg-emerald-950/70 border border-emerald-800/80 text-emerald-300 text-xs flex items-center gap-2"
          >
            <Check class="w-4 h-4 shrink-0 text-emerald-400" />
            <span>New Security PIN saved successfully!</span>
          </div>
        {/if}

        <div class="space-y-3">
          <div>
            <label
              for="rd-new-pin"
              class="block text-xs font-semibold text-slate-300 mb-1"
            >
              New 6-Digit PIN:
            </label>
            <input
              id="rd-new-pin"
              type="password"
              maxlength="6"
              inputmode="numeric"
              bind:value={newPin}
              placeholder="••••••"
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white placeholder-slate-600 font-mono tracking-widest focus:outline-none focus:border-cyan-500 transition text-center sm:text-left"
            />
          </div>

          <div>
            <label
              for="rd-confirm-pin"
              class="block text-xs font-semibold text-slate-300 mb-1"
            >
              Confirm New PIN:
            </label>
            <input
              id="rd-confirm-pin"
              type="password"
              maxlength="6"
              inputmode="numeric"
              bind:value={confirmPin}
              placeholder="••••••"
              class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white placeholder-slate-600 font-mono tracking-widest focus:outline-none focus:border-cyan-500 transition text-center sm:text-left"
            />
          </div>

          <button
            type="button"
            on:click={generateRandomPinInModal}
            class="text-[11px] text-cyan-400 hover:text-cyan-300 transition flex items-center gap-1 cursor-pointer"
          >
            <Sparkles class="w-3.5 h-3.5" />
            <span>Generate Random 6-Digit PIN</span>
          </button>
        </div>

        <div
          class="flex items-center justify-end gap-2 pt-2 border-t border-slate-800"
        >
          <button
            type="button"
            on:click={closeChangePinModal}
            class="px-3 py-1.5 rounded-xl text-xs text-slate-400 hover:text-white hover:bg-slate-800 transition"
          >
            Cancel
          </button>
          <button
            type="button"
            on:click={handleSaveNewPin}
            class="px-4 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs shadow transition active:scale-95"
          >
            Save PIN
          </button>
        </div>
      </div>
    </div>
  {/if}

  <AndroidMirrorModal
    isOpen={isAndroidMirrorModalOpen}
    onClose={() => (isAndroidMirrorModalOpen = false)}
  />

  <IosMirrorModal
    isOpen={isIosMirrorModalOpen}
    onClose={() => (isIosMirrorModalOpen = false)}
  />

  <!-- Extend to iPad / Tablet / Phone (QR Code Second Display Modal) -->
  {#if isSecondScreenModalOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-sm animate-in fade-in duration-150"
    >
      <div
        class="w-full max-w-md max-h-[90vh] overflow-y-auto rounded-2xl bg-slate-900 border border-cyan-500/40 p-5 shadow-2xl space-y-4"
      >
        <div
          class="flex items-center justify-between pb-3 border-b border-slate-800"
        >
          <div class="flex items-center gap-2.5">
            <div
              class="w-9 h-9 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-400"
            >
              <QrCode class="w-5 h-5" />
            </div>
            <div>
              <h3 class="text-sm font-bold text-white">
                Extend to iPad / Tablet / Phone
              </h3>
              <p class="text-[11px] text-slate-400">
                Scan QR Code using Camera to open Wireless Second Display
              </p>
            </div>
          </div>
          <button
            type="button"
            on:click={() => (isSecondScreenModalOpen = false)}
            class="p-1 rounded text-slate-400 hover:text-white"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        {#if secondScreenError}
          <div
            class="p-3 rounded-xl bg-rose-950/70 border border-rose-800/80 text-rose-200 text-xs flex items-center gap-2"
          >
            <AlertCircle class="w-4 h-4 text-rose-400 shrink-0" />
            <span>{secondScreenError}</span>
          </div>
        {/if}

        {#if isSecondScreenActive && secondScreenQrDataUrl}
          <div class="flex flex-col items-center space-y-3 py-2">
            <div
              class="p-3 rounded-2xl bg-white shadow-xl border-4 border-cyan-500/30"
            >
              <img
                src={secondScreenQrDataUrl}
                alt="QR Code for Second Display"
                class="w-48 h-48 object-contain"
              />
            </div>

            <div class="w-full space-y-1.5">
              <span class="block text-[11px] font-semibold text-slate-400">
                Direct Local Wi-Fi URL (No App Required on iPad):
              </span>
              <div
                class="flex items-center justify-between p-2 rounded-xl bg-slate-950 border border-slate-800 font-mono text-[11px] text-cyan-300 gap-2"
              >
                <span class="truncate">{secondScreenUrl}</span>
                <button
                  type="button"
                  on:click={() => {
                    navigator.clipboard.writeText(secondScreenUrl);
                    alert("Second Display URL copied!");
                  }}
                  class="p-1 text-slate-400 hover:text-white shrink-0 cursor-pointer"
                  title="Copy URL"
                >
                  <Copy class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <!-- Detected Monitors & True Extend Setup -->
            <div
              class="w-full p-3 rounded-xl bg-slate-950/90 border border-slate-800 space-y-2.5 text-xs"
            >
              <div class="flex items-center justify-between">
                <span class="font-semibold text-slate-200 flex items-center gap-1.5">
                  <Monitor class="w-3.5 h-3.5 text-cyan-400" />
                  <span>Detected Displays ({secondScreenMonitors.length})</span>
                </span>
                <button
                  type="button"
                  on:click={refreshSecondScreenMonitors}
                  class="text-[11px] text-cyan-400 hover:text-cyan-300 flex items-center gap-1 cursor-pointer"
                  title="Refresh detected Windows displays"
                >
                  <RefreshCw class="w-3 h-3" />
                  <span>Refresh</span>
                </button>
              </div>

              {#if secondScreenMonitors.length > 1}
                <div class="p-2 rounded-lg bg-emerald-500/10 border border-emerald-500/30 text-[11px] text-emerald-300">
                  ✅ Extended Display detected! Select which display iPad touch controls target:
                </div>
                <div class="flex flex-wrap gap-1.5">
                  {#each secondScreenMonitors as mon}
                    <button
                      type="button"
                      on:click={() => selectSecondScreenTouchMonitor(mon.index)}
                      class="px-2.5 py-1 rounded-lg text-[11px] font-medium border transition cursor-pointer {selectedSecondScreenMonitorIdx === mon.index
                        ? 'bg-cyan-500/20 text-cyan-300 border-cyan-500/40'
                        : 'bg-slate-900 text-slate-400 border-slate-700 hover:text-white'}"
                    >
                      {mon.name} ({mon.width}x{mon.height})
                    </button>
                  {/each}
                </div>
                {#if secondScreenResolutions.length > 0}
                  <div class="flex items-center justify-between gap-2 pt-1">
                    <label for="second-screen-res" class="text-[11px] text-slate-400 shrink-0">
                      Resolution:
                    </label>
                    <select
                      id="second-screen-res"
                      value={selectedResolutionKey}
                      on:change={handleResolutionChange}
                      disabled={isChangingResolution}
                      class="flex-1 bg-slate-900 border border-slate-700 rounded-lg px-2 py-1 text-[11px] text-slate-200 focus:outline-none focus:border-cyan-500 disabled:opacity-50"
                    >
                      {#each secondScreenResolutions as [rw, rh]}
                        <option value={`${rw}x${rh}`}>{rw} × {rh}</option>
                      {/each}
                    </select>
                  </div>
                {/if}
              {:else}
                <div class="p-2.5 rounded-lg bg-amber-500/10 border border-amber-500/30 text-[11px] text-amber-200 space-y-1.5 leading-relaxed">
                  <p class="font-semibold text-amber-300">
                    ℹ️ Only 1 active display detected (Mirror / App Window Mode)
                  </p>
                  {#if extendPlatformInfo?.platform === "linux"}
                    <p>
                      {#if extendPlatformInfo.session_type === "wayland"}
                        Wayland session detected. Automatic virtual displays via <code>xrandr</code> require an <b>X11 (Xorg)</b> session; you can still mirror your screen or share a specific <b>App Window</b>.
                      {:else if extendPlatformInfo.has_xrandr}
                        On Linux X11 (Intel/AMD), Raydrop can create a virtual 2nd display automatically via <code>xrandr</code>. Click <b>Add Virtual Display</b> below, then pick the new display in the share dialog.
                      {:else}
                        Install <code>xrandr</code> on X11 to enable automatic virtual displays, or share a specific <b>App Window</b>.
                      {/if}
                    </p>
                    {#if linuxVddNote}
                      <p class="text-rose-300 text-[10px]">{linuxVddNote}</p>
                    {/if}
                    <div class="flex flex-wrap gap-2 pt-1">
                      {#if extendPlatformInfo.session_type === "x11" && extendPlatformInfo.has_xrandr}
                        <button
                          type="button"
                          on:click={handleEnableLinuxVirtualDisplay}
                          disabled={isEnablingLinuxVdd}
                          class="px-2.5 py-1 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-300 border border-cyan-500/40 text-[10px] font-semibold cursor-pointer disabled:opacity-50"
                        >
                          {isEnablingLinuxVdd ? "Creating Virtual Display..." : "Add Virtual Display (X11)"}
                        </button>
                      {/if}
                      <a
                        href="https://github.com/VirtualDrivers/Linux-Virtual-Display-Driver"
                        target="_blank"
                        rel="noopener"
                        class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 border border-slate-700 text-[10px] font-semibold"
                      >
                        Linux VDD Guide (NVIDIA/Xorg) ↗
                      </a>
                    </div>
                  {:else if extendPlatformInfo?.platform === "macos"}
                    <p>
                      macOS does not bundle a virtual display driver. Share a specific <b>App Window</b>, or connect a 2nd monitor / virtual display app (e.g. BetterDisplay) and click <b>Refresh</b>.
                    </p>
                  {:else}
                    <p>
                      Raydrop's Windows installer includes the Virtual Display Driver automatically. Press <code>Win + P</code> → <b>Extend</b> (or open Display Settings → <b>Extend these displays</b>), then click <b>Refresh</b> above.
                    </p>
                    <div class="flex flex-wrap gap-2 pt-1">
                      <button
                        type="button"
                        on:click={() => raydropApi.openSystemDisplaySettings()}
                        class="px-2.5 py-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-200 border border-slate-700 text-[10px] font-semibold cursor-pointer"
                      >
                        Open Display Settings
                      </button>
                      <button
                        type="button"
                        on:click={() => (showVirtualDisplayGuide = !showVirtualDisplayGuide)}
                        class="px-2.5 py-1 rounded-lg bg-cyan-500/15 hover:bg-cyan-500/25 text-cyan-300 border border-cyan-500/40 text-[10px] font-semibold cursor-pointer"
                      >
                        {showVirtualDisplayGuide ? "Hide Help" : "Display 2 not showing?"}
                      </button>
                    </div>

                    {#if showVirtualDisplayGuide}
                      <div class="mt-2 p-2.5 rounded-lg bg-slate-950/90 border border-slate-800 text-[11px] text-slate-300 space-y-1.5 leading-relaxed">
                        <p class="font-bold text-cyan-300">Troubleshooting Display 2:</p>
                        <ul class="list-disc list-inside space-y-1 text-slate-300">
                          <li>
                            <b>Enable Extend Mode:</b> Click <b>Open Display Settings</b> (or press <code>Win + P</code> → <b>Extend</b>), select <b>Extend these displays</b>, then click <b>Refresh</b> above.
                          </li>
                          <li>
                            <b>If auto-install was blocked:</b> Run <code>install-vdd.ps1</code> as <b>Administrator</b> inside Raydrop's install folder (<code>_up_\assets\VirtualDisplayDriver</code>), or <a href="https://github.com/VirtualDrivers/Virtual-Display-Driver/releases" target="_blank" rel="noopener" class="text-indigo-300 underline">download the driver manually ↗</a>.
                          </li>
                        </ul>
                      </div>
                    {/if}
                  {/if}
                </div>
              {/if}

              <button
                type="button"
                on:click={() => startSecondScreenSharing(true)}
                class="w-full py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 border border-slate-700 text-[11px] font-semibold transition cursor-pointer"
              >
                🔄 Switch Shared Screen or App Window
              </button>
            </div>
          </div>
        {:else if isSecondScreenLoading}
          <div class="py-8 flex flex-col items-center justify-center gap-3 text-xs text-slate-400">
            <RefreshCw class="w-6 h-6 animate-spin text-cyan-400" />
            <span>Initializing Second Display stream & QR Code...</span>
          </div>
        {:else if !secondScreenError}
          <div class="py-8 flex flex-col items-center justify-center gap-2 text-xs text-slate-400 text-center">
            <Monitor class="w-7 h-7 text-slate-500" />
            <p class="font-semibold text-slate-300">Second Display Streaming Stopped</p>
            <p class="text-[11px] text-slate-500 max-w-xs">
              Click <b>Start / Retry</b> below whenever you want to extend or mirror your screen to your iPad/Tablet.
            </p>
          </div>
        {/if}

        <div class="flex items-center justify-between pt-2 border-t border-slate-800">
          {#if isSecondScreenActive}
            <button
              type="button"
              on:click={stopSecondScreenSharing}
              class="px-3.5 py-1.5 rounded-xl bg-rose-500/20 hover:bg-rose-500/30 text-rose-300 border border-rose-500/40 text-xs font-semibold transition cursor-pointer"
            >
              Stop Streaming
            </button>
          {:else}
            <button
              type="button"
              on:click={startSecondScreenSharing}
              class="px-3.5 py-1.5 rounded-xl bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-300 border border-cyan-500/40 text-xs font-semibold transition cursor-pointer"
            >
              Start / Retry
            </button>
          {/if}

          <button
            type="button"
            on:click={() => (isSecondScreenModalOpen = false)}
            class="px-4 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-white text-xs font-semibold transition cursor-pointer"
          >
            {isSecondScreenActive ? "Minimize (Keep Active)" : "Close"}
          </button>
        </div>
      </div>
    </div>
  {/if}

  {#if selectedLanBadge}
    <LanInfoModal
      deviceId={selectedLanBadge.deviceId}
      deviceName={selectedLanBadge.deviceName}
      info={$lanStatusMap[selectedLanBadge.deviceId] || selectedLanBadge.info}
      onClose={() => (selectedLanBadge = null)}
    />
  {/if}
</div>
