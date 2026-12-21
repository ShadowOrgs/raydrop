import { writable, get } from 'svelte/store';
import { getCurrentWindow, UserAttentionType } from '@tauri-apps/api/window';
import { invoke } from '@tauri-apps/api/core';
import { emit } from '@tauri-apps/api/event';
import { raydropApi, type RemoteDesktopSettings } from '../utils/tauri-ipc';
import { appSettings } from './state';
import { contacts } from './contacts';
import { playAppSound } from './presence';
import { createRemotePointerQueue } from '../utils/remote-pointer-queue';

let engineTurnServer: RTCIceServer | null = null;

function readCustomTurn(): RTCIceServer | null {
  try {
    const urls = localStorage.getItem('raydrop_custom_turn_url')?.trim();
    if (!urls) return null;
    const username = localStorage.getItem('raydrop_custom_turn_user')?.trim();
    const credential = localStorage.getItem('raydrop_custom_turn_pass')?.trim();
    return { urls, ...(username ? { username } : {}), ...(credential ? { credential } : {}) };
  } catch {
    return null;
  }
}

// ICE Servers for WebRTC peer connection (Raydrop coturn on :3479 + live public STUN + optional custom TURN)
function getIceConfig(): RTCConfiguration {
  const iceServers: RTCIceServer[] = [
    { urls: 'stun:stun.raydrop.web.id:3479' },
    { urls: 'stun:stun.l.google.com:19302' },
    { urls: 'stun:stun1.l.google.com:19302' },
    { urls: 'stun:stun.cloudflare.com:3478' },
    { urls: 'stun:stun.relay.metered.ca:80' },
    {
      urls: 'turn:stun.raydrop.web.id:3479',
      username: 'raydrop',
      credential: 'raydrop_turn_2026',
    },
    {
      urls: 'turn:stun.raydrop.web.id:3479?transport=tcp',
      username: 'raydrop',
      credential: 'raydrop_turn_2026',
    },
  ];
  const customTurn = remoteHostEngineRuntime ? engineTurnServer : readCustomTurn();
  if (customTurn) iceServers.unshift(customTurn);
  return {
    iceServers,
    iceCandidatePoolSize: 4,
  };
}

export const remotePreferGpuCapture = writable<boolean>(
  typeof localStorage !== 'undefined' &&
    localStorage.getItem('raydrop_rd_browser_picker_v2') === 'true',
);
remotePreferGpuCapture.subscribe((v) => {
  if (typeof localStorage !== 'undefined') {
    localStorage.setItem('raydrop_rd_browser_picker_v2', String(v));
  }
});

export interface RemoteSessionInfo {
  isHost: boolean;
  isClient: boolean;
  peerDeviceId: string;
  peerAlias: string;
  sessionId: string;
}

export const remoteHostSettings = writable<RemoteDesktopSettings>({
  enabled: true,
  pin: '123456',
  unattended: true,
});

export interface RemoteAuthRequest {
  clientDeviceId: string;
  sessionId: string;
  fromAlias: string;
}

export const pendingRemoteAuthRequest = writable<RemoteAuthRequest | null>(null);

export const isHostSharingScreen = writable(false);
export const hostScreenStream = writable<MediaStream | null>(null);
export const clientRemoteStream = writable<MediaStream | null>(null);
export const activeRemoteSession = writable<RemoteSessionInfo | null>(null);
export const remoteConnectionStatus = writable<
  'idle' | 'connecting' | 'verifying_pin' | 'connected' | 'disconnected' | 'error'
>('idle');
export const remoteErrorMessage = writable<string | null>(null);
export const remoteLatencyMs = writable<number>(0);
export const remoteStreamFps = writable<number>(0);
export const remoteVideoRecovering = writable(false);
export const remoteStreamMbps = writable<number>(0);
export const remoteQualityMode = writable<'60fps' | 'balanced' | 'low_bandwidth'>('60fps');
export const remoteHostMonitors = writable<
  { index: number; name: string; x: number; y: number; width: number; height: number; is_primary: boolean }[]
>([]);
export const activeMonitorIndex = writable<number>(0);
export const remoteAudioEnabled = writable<boolean>(true);
export const remoteCursorShape = writable<string>('default');
export const remoteSessionMode = writable<'desktop' | 'game'>('desktop');
export const activeGamepadCount = writable<number>(0);
export const remoteDebugInfo = writable<string>('');
export const remoteInputWarning = writable<string | null>(null);
export const isolatedRemoteHostReady = writable(false);

type RemoteHostState = {
  session: RemoteSessionInfo | null;
  auth: RemoteAuthRequest | null;
  sharing: boolean;
  status: 'idle' | 'connecting' | 'verifying_pin' | 'connected' | 'disconnected' | 'error';
  error: string | null;
};

type RemoteHostAction =
  | { type: 'approve' | 'reject'; sessionId: string }
  | { type: 'disconnect' | 'start-capture' | 'stop-capture' }
  | { type: 'sync'; alias: string; turn: RTCIceServer | null };

let remoteHostEngineRuntime = false;
let engineHostAlias = '';
let isolatedHostState: RemoteHostState | null = null;

function sendHostEngineAction(action: RemoteHostAction) {
  return emit('remote_host_engine_action', action);
}

function applyIsolatedHostState(state: RemoteHostState) {
  isolatedHostState = state;
  const session = get(activeRemoteSession);
  pendingRemoteAuthRequest.set(state.auth);
  isHostSharingScreen.set(state.sharing);
  if (session?.isClient || (!session?.isHost && !state.session)) return;
  activeRemoteSession.set(state.session);
  remoteConnectionStatus.set(state.status);
  remoteErrorMessage.set(state.error);
}

function connectToHostEngine() {
  const sync = () => sendHostEngineAction({
    type: 'sync', alias: get(appSettings).alias_name, turn: readCustomTurn(),
  }).catch(() => {});
  const ready = () => {
    isolatedRemoteHostReady.set(true);
    void sync();
  };
  void raydropApi.listenEvent<RemoteHostState>('remote_host_engine_state', applyIsolatedHostState);
  void raydropApi.listenEvent('remote_host_engine_unavailable', () => {
    applyIsolatedHostState({
      session: null, auth: null, sharing: false, status: 'disconnected',
      error: 'Remote Desktop host engine stopped. Reconnect to restart the engine.',
    });
    isolatedRemoteHostReady.set(false);
  });
  void raydropApi.listenEvent('remote_host_engine_ready', ready).then(async () => {
    if (await invoke<boolean>('remote_host_engine_ready')) ready();
  }).catch(() => {});
  window.addEventListener('storage', (event) => {
    if (get(isolatedRemoteHostReady) && event.key?.startsWith('raydrop_custom_turn_')) void sync();
  });
  let alias = get(appSettings).alias_name;
  appSettings.subscribe((settings) => {
    if (settings.alias_name === alias) return;
    alias = settings.alias_name;
    if (get(isolatedRemoteHostReady)) void sync();
  });
}

export async function startRemoteHostEngine() {
  if (getCurrentWindow().label !== 'remote-engine') return;
  remoteHostEngineRuntime = true;
  let publishScheduled = false;
  const publish = () => {
    if (publishScheduled) return;
    publishScheduled = true;
    queueMicrotask(() => {
      publishScheduled = false;
      void emit<RemoteHostState>('remote_host_engine_state', {
        session: get(activeRemoteSession), auth: get(pendingRemoteAuthRequest),
        sharing: get(isHostSharingScreen), status: get(remoteConnectionStatus), error: get(remoteErrorMessage),
      }).catch(() => {});
    });
  };
  await raydropApi.listenEvent<RemoteHostAction>('remote_host_engine_action', (action) => {
    switch (action.type) {
      case 'sync':
        engineHostAlias = action.alias || '';
        engineTurnServer = action.turn;
        publish();
        break;
      case 'approve':
        if (get(pendingRemoteAuthRequest)?.sessionId === action.sessionId) void acceptPendingRemoteRequest();
        break;
      case 'reject':
        if (get(pendingRemoteAuthRequest)?.sessionId === action.sessionId) rejectPendingRemoteRequest();
        break;
      case 'disconnect': disconnectRemoteSession(); break;
      case 'stop-capture':
        if (get(activeRemoteSession)?.isHost || pendingHostSession) disconnectRemoteSession();
        else stopHostScreenCapture();
        break;
      case 'start-capture': void startHostScreenCapture(); break;
    }
  });
  await initRemoteDesktopListener();
  activeRemoteSession.subscribe(publish);
  pendingRemoteAuthRequest.subscribe(publish);
  isHostSharingScreen.subscribe(publish);
  remoteConnectionStatus.subscribe(publish);
  remoteErrorMessage.subscribe(publish);
  while (!(await invoke<boolean>('mark_remote_host_engine_ready'))) {
    await new Promise((resolve) => setTimeout(resolve, 2000));
  }
}

let activePeerConnection: RTCPeerConnection | null = null;
let activeDataChannel: RTCDataChannel | null = null;
let activeVideoSender: RTCRtpSender | null = null;
let hostSetupGen = 0;
let pingInterval: any = null;
let authRetryTimer: any = null;
let pendingIceCandidates: RTCIceCandidateInit[] = [];
let isListenerInitialized = false;
let authTimeoutTimer: any = null;
let offerWaitTimer: any = null;
let iceWatchdogTimer: any = null;
let peerDisconnectTimer: ReturnType<typeof setTimeout> | null = null;
let lastRemoteInputWarningAt = 0;
const recentSignalKeys = new Set<string>();
const seenIceCandidates = new Set<string>();
const hostAuthReplies = new Map<string, { type: string; reason?: string; hostAlias?: string }>();
const hostVideoOffers = new Map<string, RTCSessionDescriptionInit>();
let pendingHostSession: RemoteSessionInfo | null = null;
let nativeHostActive: boolean | null = null;
let nativeHostActivity = Promise.resolve();

function syncNativeHostActivity(): Promise<void> {
  const active = !!pendingHostSession || !!get(activeRemoteSession)?.isHost;
  if (active === nativeHostActive) return nativeHostActivity;
  nativeHostActive = active;
  nativeHostActivity = nativeHostActivity.then(() => raydropApi.setRemoteHostSessionActive(active))
    .catch((error) => {
      if (nativeHostActive === active) nativeHostActive = null;
      console.warn('Failed to notify native host-window guard:', error);
    });
  return nativeHostActivity;
}

function isDuplicateSignal(sessionId: string, type: string): boolean {
  if (type === 'remote_webrtc_candidate') return false;
  const key = `${sessionId}:${type}`;
  if (recentSignalKeys.has(key)) return true;
  recentSignalKeys.add(key);
  setTimeout(() => recentSignalKeys.delete(key), 60_000);
  return false;
}

function clearAuthTimer() {
  if (authTimeoutTimer) {
    clearTimeout(authTimeoutTimer);
    authTimeoutTimer = null;
  }
  if (authRetryTimer) {
    clearTimeout(authRetryTimer);
    authRetryTimer = null;
  }
  if (offerWaitTimer) {
    clearTimeout(offerWaitTimer);
    offerWaitTimer = null;
  }
}

let isSettingsLoaded = false;
// Load persisted settings from SQLite backend
export async function loadRemoteDesktopSettings() {
  try {
    const settings = await raydropApi.getRemoteDesktopSettings();
    if (settings) {
      remoteHostSettings.set(settings);
      isSettingsLoaded = true;
    }
  } catch (err) {
    console.warn('Failed to load remote desktop settings:', err);
  }
}

// Save settings to SQLite backend
export async function saveRemoteDesktopSettings(enabled: boolean, pin: string, unattended: boolean) {
  try {
    await raydropApi.saveRemoteDesktopSettings(enabled, pin, unattended);
    remoteHostSettings.set({ enabled, pin, unattended });
  } catch (err: any) {
    console.error('Failed to save remote desktop settings:', err);
    throw err;
  }
}

// Send remote signal via LAN TCP or WAN relay
function sendRemoteSignal(targetDeviceId: string, sessionId: string, payload: any) {
  const key = `${targetDeviceId}:${sessionId}`;
  if (payload.type === 'remote_webrtc_offer') {
    hostVideoOffers.set(key, payload.sdp);
    setTimeout(() => {
      if (hostVideoOffers.get(key) === payload.sdp) hostVideoOffers.delete(key);
    }, 60_000);
  }
  if (payload.type === 'remote_auth_accepted' || payload.type === 'remote_auth_rejected') {
    hostAuthReplies.set(key, payload);
    setTimeout(() => {
      if (hostAuthReplies.get(key) === payload) hostAuthReplies.delete(key);
    }, 60_000);
  }
  raydropApi
    .sendMeetingSignal(targetDeviceId, `remote:${sessionId}`, payload)
    .catch((err) => {
      console.warn(`Failed to send remote signal to ${targetDeviceId}:`, err);
      if (get(remoteConnectionStatus) === 'verifying_pin' || get(remoteConnectionStatus) === 'connecting') {
        remoteDebugInfo.set(`Signal warning: ${String(err)}`);
      }
    });
}

// ----------------- Global Remote Signal Listener -----------------
export async function initRemoteDesktopListener() {
  if (isListenerInitialized) return;
  isListenerInitialized = true;
  if (!remoteHostEngineRuntime) connectToHostEngine();

  // Tell the native side whenever this PC is hosting a remote session so closing /
  // minimizing the window never suspends the WebView that runs the WebRTC pipeline.
  activeRemoteSession.subscribe(() => {
    if (remoteHostEngineRuntime || !get(isolatedRemoteHostReady)) void syncNativeHostActivity();
  });

  await raydropApi.listenEvent<{
    from_device_id: string;
    session_id: string;
    payload: any;
  }>(remoteHostEngineRuntime ? 'remote_host_engine_signal' : 'meeting_signal_received', async (event) => {
    const { from_device_id, session_id, payload } = event;
    if (!session_id || !session_id.startsWith('remote:') || !payload) return;
    // Windows sessions must never start in the UI renderer during engine startup.
    if (!remoteHostEngineRuntime && /Win|Mac|Linux/i.test(navigator.platform || navigator.userAgent) && !/Android|iPhone|iPad/i.test(navigator.userAgent)
        && payload.type === 'remote_request_auth') return;

    const rawSessionId = session_id.replace(/^remote:/, '');
    const currentSession = get(activeRemoteSession);
    if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady) && currentSession?.isHost) return;

    if (payload.type === 'remote_video_stalled') {
      if (currentSession?.isHost && currentSession.sessionId === rawSessionId
          && currentSession.peerDeviceId === from_device_id && activeVideoSender) {
        await recoverStalledHostVideo(activeVideoSender);
      }
      return;
    }

    // Deduplicate dual-path (WAN Relay + LAN TCP) signaling packets
    if (isDuplicateSignal(`${from_device_id}:${rawSessionId}`, payload.type)) {
      if (payload.type === 'remote_request_auth') {
        const key = `${from_device_id}:${rawSessionId}`;
        const reply = hostAuthReplies.get(key);
        if (reply) sendRemoteSignal(from_device_id, rawSessionId, reply);
        const offer = hostVideoOffers.get(key);
        if (offer && currentSession?.isHost && currentSession.sessionId === rawSessionId
            && currentSession.peerDeviceId === from_device_id) {
          const local = activePeerConnection?.localDescription;
          sendRemoteSignal(from_device_id, rawSessionId, {
            type: 'remote_webrtc_offer',
            sdp: local?.type === 'offer' ? { type: local.type, sdp: local.sdp } : offer,
          });
        }
      }
      return;
    }

    // 1. Host receives authentication request from a client
    if (payload.type === 'remote_request_auth') {
      await handleIncomingAuthRequest(from_device_id, rawSessionId, payload);
      return;
    }

    // 2. Client receives authentication rejection
    if (payload.type === 'remote_auth_rejected') {
      if (!currentSession?.isClient || currentSession.sessionId !== rawSessionId
          || currentSession.peerDeviceId !== from_device_id) return;
      clearAuthTimer();
      cleanupPeerConnection();
      activeRemoteSession.set(null);
      remoteConnectionStatus.set('error');
      remoteErrorMessage.set(payload.reason || 'Remote connection rejected by host.');
      return;
    }

    // 3. Client receives authentication acceptance -> awaiting WebRTC offer
    if (payload.type === 'remote_auth_accepted') {
      if (!currentSession?.isClient || currentSession.sessionId !== rawSessionId
          || currentSession.peerDeviceId !== from_device_id) return;
      // Guard against dual-path out-of-order delivery: if offer/track already arrived and set 'connected', don't revert to 'connecting'
      if (get(remoteConnectionStatus) !== 'connected' && !activePeerConnection?.remoteDescription) {
        remoteDebugInfo.set('Auth accepted, waiting for host video offer...');
        remoteConnectionStatus.set('connecting');
        offerWaitTimer = setTimeout(() => {
          const sess = get(activeRemoteSession);
          if (
            sess?.sessionId === rawSessionId &&
            get(remoteConnectionStatus) === 'connecting' &&
            !activePeerConnection?.remoteDescription
          ) {
            sendRemoteSignal(from_device_id, rawSessionId, { type: 'remote_session_ended' });
            cleanupPeerConnection();
            activeRemoteSession.set(null);
            remoteConnectionStatus.set('error');
            remoteErrorMessage.set('Host accepted authentication, but the P2P video offer was not received in time. Please retry.');
          }
        }, 35000);
      }
      return;
    }

    // 4. Client receives WebRTC offer from host
    if (payload.type === 'remote_webrtc_offer') {
      if (!currentSession?.isClient || currentSession.sessionId !== rawSessionId
          || currentSession.peerDeviceId !== from_device_id) return;
      clearAuthTimer();
      try {
        await handleIncomingOffer(from_device_id, rawSessionId, payload.sdp);
      } catch (err: any) {
        const session = get(activeRemoteSession);
        if (session?.sessionId !== rawSessionId || session.peerDeviceId !== from_device_id) return;
        console.error('Failed to handle remote WebRTC offer:', err);
        cleanupPeerConnection();
        activeRemoteSession.set(null);
        remoteConnectionStatus.set('error');
        remoteErrorMessage.set(`Failed to negotiate P2P video offer: ${err?.message || String(err)}`);
      }
      return;
    }

    // 5. Host receives WebRTC answer from client
    if (payload.type === 'remote_webrtc_answer') {
      if (!currentSession?.isHost || currentSession.sessionId !== rawSessionId
          || currentSession.peerDeviceId !== from_device_id) return;
      try {
        await handleIncomingAnswer(payload.sdp);
      } catch (err: any) {
        console.error('Failed to handle remote WebRTC answer:', err);
      }
      return;
    }

    // 6. ICE candidate exchange
    if (payload.type === 'remote_webrtc_candidate') {
      const session = currentSession ?? pendingHostSession;
      if (!session || session.sessionId !== rawSessionId || session.peerDeviceId !== from_device_id) return;
      const candKey = `${rawSessionId}:${payload.candidate?.candidate || ''}:${payload.candidate?.sdpMid || ''}:${payload.candidate?.sdpMLineIndex ?? ''}`;
      if (seenIceCandidates.has(candKey)) return;
      seenIceCandidates.add(candKey);
      await handleIncomingIceCandidate(payload.candidate);
      return;
    }

    // 7. Session terminated by peer (only if it matches the currently active session)
    if (payload.type === 'remote_session_ended') {
      const session = currentSession ?? pendingHostSession;
      if (session?.sessionId === rawSessionId && session.peerDeviceId === from_device_id) {
        const reason = typeof payload.reason === 'string' ? payload.reason.slice(0, 300) : undefined;
        endRemoteSession(reason, false);
      }
      return;
    }

    // 8. Fallback signaling channel for clipboard read reply
    if (payload.type === 'remote_clip_read_res') {
      if (payload.content) {
        await raydropApi.writeSystemClipboard(payload.content).catch(() => { });
      }
    }
  });

  // Forward native WASAPI host audio loopback chunks over WebRTC DataChannel
  raydropApi.listenEvent<string>('host_audio_chunk', (b64) => {
    const sess = get(activeRemoteSession);
    if (sess?.isHost && activeDataChannel && activeDataChannel.readyState === 'open' && b64) {
      // Drop stale audio frames early so mouse clicks & keys never wait behind audio on WAN
      if (activeDataChannel.bufferedAmount > 48 * 1024) return;
      try {
        activeDataChannel.send(JSON.stringify({ t: 'aud', d: b64 }));
      } catch (_) { }
    }
  });

  // Forward host OS cursor shape changes (text I-beam, hand pointer, resize arrows, move, etc.)
  raydropApi.listenEvent<string>('host_cursor_shape', (shape) => {
    const sess = get(activeRemoteSession);
    if (sess?.isHost && activeDataChannel && activeDataChannel.readyState === 'open' && shape) {
      try {
        activeDataChannel.send(JSON.stringify({ t: 'cur', s: shape }));
      } catch (_) { }
    }
  });
  await getCurrentWindow().listen('remote_host_window_layout_changed', checkHostVideoAfterLayout);
}

// ----------------- Host Handling Logic -----------------

let silentAudioKeepAlive: AudioContext | null = null;

export function startBackgroundKeepAlive() {
  if (silentAudioKeepAlive) return;
  try {
    const AudioContextClass = window.AudioContext || (window as any).webkitAudioContext;
    if (!AudioContextClass) return;
    const ctx = new AudioContextClass();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    gain.gain.value = 0.00001; // Inaudible, prevents Windows & Chromium background throttling/freeze on minimize
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    silentAudioKeepAlive = ctx;
  } catch (err) {
    console.warn('Could not initialize silent audio keepalive:', err);
  }
}

export function stopBackgroundKeepAlive() {
  if (silentAudioKeepAlive) {
    try {
      silentAudioKeepAlive.close();
    } catch (_) { }
    silentAudioKeepAlive = null;
  }
}

let nativeCanvasEl: HTMLCanvasElement | null = null;
let nativeCanvasCtx: CanvasRenderingContext2D | null = null;
let nativeCanvasTrack: CanvasCaptureMediaStreamTrack | null = null;
let nativeTrackGenerator: any = null;
let nativeTrackWriter: WritableStreamDefaultWriter<VideoFrame> | null = null;
let nativeTrackGeneration = 0;
let nativeFrameWritePending = false;
let nativeFrameWriteStartedAt = 0;
let lastNativeFrameAt = 0;
let nativeCaptureCommand = Promise.resolve();
let captureLifecycle = 0;
let lastHostCaptureError: string | null = null;

function queueNativeCapture(operation: () => Promise<void>): Promise<void> {
  const next = nativeCaptureCommand.catch(() => {}).then(operation);
  nativeCaptureCommand = next;
  return next;
}

const pauseCapturePull = () => new Promise<void>((resolve) => setTimeout(resolve, 80));

async function pullNativeFrames(
  captureGeneration: number,
  current: () => boolean,
  writer: WritableStreamDefaultWriter<VideoFrame> | null,
) {
  let after = 0;
  while (current()) {
    try {
      const packet = await raydropApi.nextNativeScreenFrame(captureGeneration, after);
      if (!current()) return;
      if (packet.byteLength <= 4) {
        await pauseCapturePull();
        continue;
      }
      after = new DataView(packet).getUint32(0, true);
      if (writer && (nativeFrameWritePending || (writer.desiredSize ?? 0) <= 0)) continue;

      const bitmap = await createImageBitmap(new Blob([packet.slice(4)], { type: 'image/jpeg' }));
      try {
        if (!current()) return;
        lastNativeFrameAt = Date.now();
        if (writer) {
          const frame = new VideoFrame(bitmap, { timestamp: performance.now() * 1000 });
          nativeFrameWritePending = true;
          nativeFrameWriteStartedAt = Date.now();
          void writer.write(frame).catch(() => {}).finally(() => {
            frame.close();
            if (current()) nativeFrameWritePending = false;
          });
        } else if (nativeCanvasEl && nativeCanvasCtx) {
          if (nativeCanvasEl.width !== bitmap.width || nativeCanvasEl.height !== bitmap.height) {
            nativeCanvasEl.width = bitmap.width;
            nativeCanvasEl.height = bitmap.height;
            nativeCanvasCtx.imageSmoothingEnabled = false;
          }
          nativeCanvasCtx.drawImage(bitmap, 0, 0);
          nativeCanvasTrack?.requestFrame?.();
        }
      } finally {
        bitmap.close();
      }
    } catch {
      await pauseCapturePull();
    }
  }
}

async function startNativeCanvasStream(isCurrent = () => true): Promise<MediaStream | null> {
  lastHostCaptureError = null;
  try {
    const generation = ++nativeTrackGeneration;
    const current = () => isCurrent() && generation === nativeTrackGeneration;
    nativeFrameWritePending = false;
    nativeFrameWriteStartedAt = 0;

    const GeneratorCtor = (window as any).MediaStreamTrackGenerator;
    const useTrackGenerator =
      typeof GeneratorCtor === 'function' && typeof VideoFrame === 'function';

    if (useTrackGenerator) {
      void nativeTrackWriter?.abort().catch(() => {});
      nativeTrackGenerator?.stop();
      nativeTrackGenerator = new GeneratorCtor({ kind: 'video' });
      nativeTrackWriter = nativeTrackGenerator.writable.getWriter();
    } else if (!nativeCanvasEl) {
      const [sw, sh] = await raydropApi.getHostScreenSize().catch(() => [1600, 900]);
      if (!current()) return null;
      const scale = sw > 3840 ? 3840 / sw : 1;
      nativeCanvasEl = document.createElement('canvas');
      nativeCanvasEl.width = Math.max(2, Math.round(sw * scale) & ~1);
      nativeCanvasEl.height = Math.max(2, Math.round(sh * scale) & ~1);
      nativeCanvasEl.style.cssText =
        'position:fixed;left:-9999px;top:-9999px;width:1px;height:1px;opacity:0.001;pointer-events:none;';
      document.body.appendChild(nativeCanvasEl);
      nativeCanvasCtx = nativeCanvasEl.getContext('2d', { alpha: false });
      if (!nativeCanvasCtx) return null;
      nativeCanvasCtx.imageSmoothingEnabled = false;
    }

    let captureGeneration: number | undefined;
    await queueNativeCapture(async () => {
      if (current()) captureGeneration = await raydropApi.startNativeScreenCapture();
    });
    if (!current() || captureGeneration === undefined) return null;
    let stream: MediaStream;
    if (useTrackGenerator) stream = new MediaStream([nativeTrackGenerator]);
    else {
      stream = nativeCanvasEl!.captureStream(0);
      nativeCanvasTrack = stream.getVideoTracks()[0] as CanvasCaptureMediaStreamTrack;
      if (typeof nativeCanvasTrack.requestFrame !== 'function') {
        nativeCanvasTrack.stop();
        stream = nativeCanvasEl!.captureStream(30);
        nativeCanvasTrack = stream.getVideoTracks()[0] as CanvasCaptureMediaStreamTrack;
      }
    }
    lastNativeFrameAt = Date.now();
    void pullNativeFrames(captureGeneration, current, useTrackGenerator ? nativeTrackWriter : null);
    return stream;
  } catch (err) {
    lastHostCaptureError = `Host capture unavailable: ${String(err)}. On macOS allow Screen Recording and Accessibility; on Wayland approve screen sharing and remote control.`;
    remoteErrorMessage.set(lastHostCaptureError);
    console.warn('Native zero-prompt screen capture unavailable:', err);
    return null;
  }
}

let hostUsingDisplayMedia = false;
let monitorOverrideNative = false;
let secureDesktopWatchdog: any = null;
let switchingCaptureSource = false;

async function replaceHostCaptureWithNative(sender: RTCRtpSender) {
  if (switchingCaptureSource || sender !== activeVideoSender) return;
  const lifecycle = captureLifecycle;
  const current = () => lifecycle === captureLifecycle && sender === activeVideoSender;
  switchingCaptureSource = true;
  const oldStream = get(hostScreenStream);
  // A generator can end when its writer is aborted. That is part of recovery.
  if (!hostUsingDisplayMedia && sender.track) sender.track.onended = null;
  try {
    const stream = await startNativeCanvasStream(current);
    const track = stream?.getVideoTracks()[0];
    if (!current() || !stream || !track) return;
    track.contentHint = 'text';
    await sender.replaceTrack(track);
    if (!current()) {
      track.stop();
      return;
    }
    hostUsingDisplayMedia = false;
    track.onended = () => {
      if (sender.track === track) void recoverStalledHostVideo(sender);
    };
    hostScreenStream.set(stream);
    oldStream?.getTracks().forEach((oldTrack) => {
      oldTrack.onended = null;
      oldTrack.stop();
    });
  } catch (error) {
    if (current()) {
      console.warn('Could not recover remote desktop video:', error);
    }
  } finally {
    if (current()) switchingCaptureSource = false;
  }
}

let hostLayoutCheck = 0;
let lastHostVideoRecoveryAt = 0;

async function recoverStalledHostVideo(sender: RTCRtpSender) {
  const now = Date.now();
  if (sender !== activeVideoSender || switchingCaptureSource || now - lastHostVideoRecoveryAt < 8000) return;
  if (!/Win|Mac|Linux/i.test(navigator.platform || navigator.userAgent)) return;
  lastHostVideoRecoveryAt = now;
  await replaceHostCaptureWithNative(sender);
}

async function checkHostVideoAfterLayout() {
  const sender = activeVideoSender;
  if (!sender || !get(activeRemoteSession)?.isHost) return;
  const check = ++hostLayoutCheck;
  const readFramesEncoded = async () => {
    let frames: number | undefined;
    (await sender.getStats()).forEach((report) => {
      if (report.type === 'outbound-rtp' && report.kind === 'video' && typeof report.framesEncoded === 'number') {
        frames = (frames ?? 0) + report.framesEncoded;
      }
    });
    return frames;
  };
  try {
    const before = await readFramesEncoded();
    await new Promise((resolve) => setTimeout(resolve, 2500));
    if (check !== hostLayoutCheck || sender !== activeVideoSender) return;
    const after = await readFramesEncoded();
    if (check === hostLayoutCheck && before !== undefined && after === before) {
      await recoverStalledHostVideo(sender);
    }
  } catch (_) {}
}

function startSecureDesktopWatchdog() {
  if (secureDesktopWatchdog) return;
  let mutedSince = 0;
  let lastRecoveryAt = 0;
  secureDesktopWatchdog = setInterval(async () => {
    const sender = activeVideoSender;
    if (!get(isHostSharingScreen) || !sender || switchingCaptureSource) return;
    const now = Date.now();
    if (now - lastRecoveryAt < 5000) return;
    if (hostUsingDisplayMedia) {
      mutedSince = sender.track?.muted ? mutedSince || now : 0;
      const secure = await raydropApi.isSecureDesktopActive().catch(() => false);
      if (sender !== activeVideoSender || !hostUsingDisplayMedia) return;
      if (!secure && (!mutedSince || now - mutedSince < 3000)) return;
      if (!/Win|Mac|Linux/i.test(navigator.platform || navigator.userAgent)) return;
    } else {
      const decoderStalled = sender.track?.readyState === 'ended' || now - lastNativeFrameAt > 5000;
      const writerStalled = nativeFrameWritePending && now - nativeFrameWriteStartedAt > 3000;
      if (!decoderStalled && !writerStalled) return;
    }
    lastRecoveryAt = now;
    await replaceHostCaptureWithNative(sender);
  }, 700);
}

// Helper to acquire monitor screen stream safely without host cursor:
// 1. Pre-login / Winlogon Lock Screen (--system-agent): Native Windows GDI Capture (switches thread to Winlogon desktop)
// 2. Normal Logged-in Desktop: GPU-accelerated DXGI/WGC (default ON) with auto-fallback to Native GDI on Lock Screen/UAC or multi-monitor switch
export async function acquireHostScreenStream(isCurrent = () => true): Promise<MediaStream | null> {
  const lifecycle = captureLifecycle;
  const current = () => lifecycle === captureLifecycle && isCurrent();
  if (!current()) return null;
  let stream = get(hostScreenStream);
  if (stream && stream.getVideoTracks().length > 0 && stream.getVideoTracks()[0].readyState === 'live') {
    raydropApi.setHostCursorHidden(true).catch(() => { });
    startBackgroundKeepAlive();
    startSecureDesktopWatchdog();
    return stream;
  }

  raydropApi.setHostCursorHidden(true).catch(() => { });
  const mode = get(remoteSessionMode);
  const requireNativeWinlogonCapture = await raydropApi.isSecureDesktopActive().catch(() => false);
  if (!current()) return null;
  const isWindowsHost =
    typeof navigator !== 'undefined' && /Win/i.test(navigator.platform || navigator.userAgent);
  const preferGpu = get(remotePreferGpuCapture);
  if (remoteHostEngineRuntime || requireNativeWinlogonCapture || monitorOverrideNative || (isWindowsHost && !preferGpu)) {
    hostUsingDisplayMedia = false;
    const nativeStream = await startNativeCanvasStream(current);
    if (!current()) return null;
    if (nativeStream && nativeStream.getVideoTracks().length > 0) {
      const track = nativeStream.getVideoTracks()[0];
      if ('contentHint' in track) {
        (track as any).contentHint = 'text';
      }
      hostScreenStream.set(nativeStream);
      isHostSharingScreen.set(true);
      startBackgroundKeepAlive();
      startSecureDesktopWatchdog();
      return nativeStream;
    }
    if (remoteHostEngineRuntime) return null;
  }

  // Try GPU-accelerated Browser displayMedia (60fps DXGI/WGC for Game Mode, or fallback)
  try {
    stream = await (navigator.mediaDevices as any).getDisplayMedia({
      video: {
        cursor: 'never', // Completely removes host OS cursor from video capture frames
        displaySurface: 'monitor',
        frameRate: mode === 'game' ? { ideal: 60, max: 60 } : { ideal: 30, max: 30 },
        width: { ideal: 2560, max: 3840 },
        height: { ideal: 1440, max: 2160 },
      },
      audio: false, // Audio is streamed cleanly via native WASAPI loopback (prevents duplicate/clicking WebRTC audio)
      selfBrowserSurface: 'exclude',
      surfaceSwitching: 'include',
      monitorTypeSurfaces: 'include',
    });
  } catch (err) {
    if (!current()) return null;
    console.warn('Standard monitor displayMedia with audio failed, trying video-only fallback:', err);
    try {
      stream = await (navigator.mediaDevices as any).getDisplayMedia({
        video: {
          cursor: 'never',
          displaySurface: 'monitor',
        },
        audio: false,
        monitorTypeSurfaces: 'include',
      });
    } catch (e2) {
      console.warn('displayMedia unavailable (e.g. Winlogon/pre-login desktop), switching to Native GDI fallback:', e2);
      stream = null;
    }
  }
  if (!current()) {
    stream?.getTracks().forEach((track) => track.stop());
    return null;
  }

  // 2. Fallback to Native Windows GDI Capture (Pre-login Winlogon / Lock screen)
  if (!stream || stream.getVideoTracks().length === 0) {
    hostUsingDisplayMedia = false;
    const nativeStream = await startNativeCanvasStream(current);
    if (!current()) return null;
    if (nativeStream && nativeStream.getVideoTracks().length > 0) {
      const track = nativeStream.getVideoTracks()[0];
      if ('contentHint' in track) {
        (track as any).contentHint = 'text';
      }
      hostScreenStream.set(nativeStream);
      isHostSharingScreen.set(true);
      startBackgroundKeepAlive();
      startSecureDesktopWatchdog();
      return nativeStream;
    }
    return null;
  }

  const track = stream.getVideoTracks()[0];

  // Prevent users from accidentally sharing only the Raydrop window (which freezes on minimize/maximize)
  const trackSettings = track.getSettings ? track.getSettings() : ({} as any);
  if (trackSettings.displaySurface && trackSettings.displaySurface !== 'monitor') {
    stream.getTracks().forEach((t) => t.stop());
    alert(
      "⚠️ Please choose 'Entire Screen' when sharing your desktop.\n\nSharing only a single window (like Raydrop) causes Windows to stop rendering and freeze frames whenever that window is minimized or maximized, and prevents controlling other apps."
    );
    return null;
  }

  track.onmute = () => {
    console.warn('Screen capture track temporarily muted by OS');
  };
  track.onunmute = () => {
    console.log('Screen capture track unmuted by OS');
  };

  if ('contentHint' in track) {
    // 'detail' keeps HUD/text sharp at 60fps in Game Mode; 'text' keeps crisp subpixel text in Desktop Mode
    (track as any).contentHint = mode === 'game' ? 'detail' : 'text';
  }

  track.onended = () => {
    stopHostScreenCapture();
    disconnectRemoteSession();
  };

  hostUsingDisplayMedia = true;
  hostScreenStream.set(stream);
  isHostSharingScreen.set(true);
  startBackgroundKeepAlive();
  startSecureDesktopWatchdog();
  return stream;
}

export async function startHostScreenCapture(): Promise<boolean> {
  if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady)) {
    await sendHostEngineAction({ type: 'start-capture' });
    return true;
  }
  const stream = await acquireHostScreenStream();
  return !!stream;
}

async function handleIncomingAuthRequest(
  clientDeviceId: string,
  sessionId: string,
  payload: any
) {
  if (remoteHostEngineRuntime || !isSettingsLoaded) {
    await loadRemoteDesktopSettings();
  }
  if (!isSettingsLoaded) {
    sendRemoteSignal(clientDeviceId, sessionId, {
      type: 'remote_auth_rejected',
      reason: 'Host security settings could not be loaded. Please retry.',
    });
    return;
  }
  if (payload.mode === 'game' || payload.mode === 'desktop') {
    remoteSessionMode.set(payload.mode);
  }
  const settings = get(remoteHostSettings);
  const myAlias = engineHostAlias || get(appSettings).alias_name || 'Raydrop Host';

  // Check if remote control is enabled
  if (!settings.enabled) {
    sendRemoteSignal(clientDeviceId, sessionId, {
      type: 'remote_auth_rejected',
      reason: 'Remote desktop access is disabled on this device.',
    });
    return;
  }

  const enteredPin = (payload.pin || '').trim();
  const hostPin = (settings.pin || '').trim();

  // 1. PIN matches -> Clean up any stale session, send immediate ack, then start new session
  if (enteredPin && enteredPin === hostPin) {
    if (activePeerConnection || get(activeRemoteSession)) {
      cleanupPeerConnection();
      stopHostScreenCapture();
      activeRemoteSession.set(null);
    }
    sendRemoteSignal(clientDeviceId, sessionId, {
      type: 'remote_auth_accepted',
      hostAlias: myAlias,
    });
    await proceedHostAcceptRemote(clientDeviceId, sessionId, payload.fromAlias || 'Remote Client');
    return;
  }

  // 2. No PIN provided -> Requires manual approval by the host user
  if (!enteredPin) {
    if (!remoteHostEngineRuntime && get(pendingRemoteAuthRequest)?.sessionId !== sessionId) {
      playAppSound('remote_request');
    }
    pendingRemoteAuthRequest.set({
      clientDeviceId,
      sessionId,
      fromAlias: payload.fromAlias || 'Remote Client',
    });
    if (remoteHostEngineRuntime) {
      await raydropApi.focusMainWindow().catch(() => {});
      return;
    }
    try {
      const win = getCurrentWindow();
      await win.setAlwaysOnTop(true);
      await raydropApi.focusMainWindow();
      await win.requestUserAttention(UserAttentionType.Critical);
      setTimeout(() => {
        win.setAlwaysOnTop(false).catch(() => {});
      }, 1800);
    } catch (_) { }
    return;
  }

  // 3. Incorrect PIN provided
  sendRemoteSignal(clientDeviceId, sessionId, {
    type: 'remote_auth_rejected',
    reason: 'Incorrect Security PIN! Access denied.',
  });
}

// User manually approves an incoming remote request (when no PIN was used)
export async function acceptPendingRemoteRequest() {
  const req = get(pendingRemoteAuthRequest);
  if (!req) return;
  if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady)) {
    await sendHostEngineAction({ type: 'approve', sessionId: req.sessionId });
    return;
  }
  pendingRemoteAuthRequest.set(null);
  const myAlias = engineHostAlias || get(appSettings).alias_name || 'Raydrop Host';
  sendRemoteSignal(req.clientDeviceId, req.sessionId, {
    type: 'remote_auth_accepted',
    hostAlias: myAlias,
  });
  await proceedHostAcceptRemote(req.clientDeviceId, req.sessionId, req.fromAlias);
}

// User manually rejects an incoming remote request
export function rejectPendingRemoteRequest() {
  const req = get(pendingRemoteAuthRequest);
  if (!req) return;
  if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady)) {
    void sendHostEngineAction({ type: 'reject', sessionId: req.sessionId });
    return;
  }
  pendingRemoteAuthRequest.set(null);
  sendRemoteSignal(req.clientDeviceId, req.sessionId, {
    type: 'remote_auth_rejected',
    reason: 'Remote request was declined by the host user.',
  });
}

async function proceedHostAcceptRemote(
  clientDeviceId: string,
  sessionId: string,
  clientAlias: string
) {
  const myGen = ++hostSetupGen;
  // Clean up any stale/lingering previous session before starting a new one
  if (activePeerConnection || get(activeRemoteSession)) {
    cleanupPeerConnection();
    stopHostScreenCapture();
  }
  hostSetupGen = myGen;
  pendingHostSession = {
    isHost: true,
    isClient: false,
    peerDeviceId: clientDeviceId,
    peerAlias: clientAlias,
    sessionId,
  };
  await syncNativeHostActivity();
  if (myGen !== hostSetupGen) return;

  // Ensure host screen stream is ready (auto-selects screen with cursor: 'never')
  const stream = await acquireHostScreenStream(() => myGen === hostSetupGen);
  if (myGen !== hostSetupGen) {
    return;
  }
  const hostSession = pendingHostSession;
  pendingHostSession = null;
  if (!hostSession) return;
  if (!stream) {
    stopHostScreenCapture();
    void syncNativeHostActivity();
    sendRemoteSignal(clientDeviceId, sessionId, {
      type: 'remote_auth_rejected',
      reason: lastHostCaptureError || 'Host screen capture could not be started or permission was cancelled.',
    });
    return;
  }

  // Set active session
  activeRemoteSession.set(hostSession);
  remoteConnectionStatus.set('connected');

  // In Desktop Mode, hide host OS cursor so screen capture frames have zero baked cursor (no double cursor).
  // In Game Mode, client uses pointer lock (hides local cursor), so keep Host OS cursor visible!
  raydropApi.setHostCursorHidden(get(remoteSessionMode) !== 'game').catch(() => { });

  // Reset any stuck modifier keys from previous session
  raydropApi.releaseRemoteModifiers().catch(() => { });

  // Setup WebRTC Host Peer Connection (minimize only AFTER DataChannel opens so WebView2 doesn't throttle handshake)
  try {
    await setupHostPeerConnection(clientDeviceId, sessionId, stream, myGen);
  } catch (err: any) {
    if (myGen !== hostSetupGen) return;
    console.error('Failed to setup host peer connection:', err);
    stopHostScreenCapture();
    cleanupPeerConnection();
    activeRemoteSession.set(null);
    remoteConnectionStatus.set('idle');
    sendRemoteSignal(clientDeviceId, sessionId, {
      type: 'remote_auth_rejected',
      reason: `Host WebRTC setup failed: ${err?.message || err}`,
    });
  }
}

// Utility to tune SDP bitrate across video codecs without forcing bufferbloat on slower WAN links
function boostSdpBitrate(sdp: string, kbps: number = 12000): string {
  if (!sdp) return sdp;
  const bps = kbps * 1000;
  const minKbps = kbps >= 20000 ? 650 : 350;
  const startKbps = kbps >= 20000 ? 2200 : 1200;
  const bitrateParams = `x-google-min-bitrate=${minKbps};x-google-max-bitrate=${kbps};x-google-start-bitrate=${startKbps}`;

  const lines = sdp.split(/\r\n|\n/);
  // Collect video codec payload types and which ones already have a=fmtp:
  const videoCodecPts = new Set<string>();
  const existingFmtpPts = new Set<string>();
  let scanningVideo = false;
  for (const l of lines) {
    if (l.startsWith('m=video')) {
      scanningVideo = true;
      continue;
    }
    if (l.startsWith('m=')) {
      scanningVideo = false;
      continue;
    }
    if (!scanningVideo) continue;
    const rtpmapMatch = /^a=rtpmap:(\d+)\s+([A-Za-z0-9_-]+)/.exec(l);
    if (rtpmapMatch) {
      const codec = rtpmapMatch[2].toUpperCase();
      if (codec !== 'RTX' && codec !== 'RED' && codec !== 'ULPFEC' && codec !== 'FLEXFEC') {
        videoCodecPts.add(rtpmapMatch[1]);
      }
    }
    const fmtpMatch = /^a=fmtp:(\d+)\s+/.exec(l);
    if (fmtpMatch) {
      existingFmtpPts.add(fmtpMatch[1]);
    }
  }

  const result: string[] = [];
  let inVideo = false;
  let bandwidthAdded = false;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith('m=video')) {
      inVideo = true;
      bandwidthAdded = false;
      result.push(line);
      continue;
    }
    if (line.startsWith('m=audio') || line.startsWith('m=application')) {
      inVideo = false;
    }

    if (inVideo && (line.startsWith('b=AS:') || line.startsWith('b=TIAS:'))) {
      continue;
    }

    if (inVideo && !bandwidthAdded && line.startsWith('a=')) {
      result.push(`b=AS:${kbps}`);
      result.push(`b=TIAS:${bps}`);
      bandwidthAdded = true;
    }

    if (inVideo && line.startsWith('a=fmtp:')) {
      const m = /^a=fmtp:(\d+)\s+/.exec(line);
      if (m && videoCodecPts.has(m[1]) && !line.includes('x-google-min-bitrate')) {
        result.push(`${line};${bitrateParams}`);
        continue;
      }
    }

    result.push(line);

    if (inVideo && !bandwidthAdded && line.startsWith('c=')) {
      result.push(`b=AS:${kbps}`);
      result.push(`b=TIAS:${bps}`);
      bandwidthAdded = true;
    }

    // Inject a=fmtp:<pt> right after a=rtpmap:<pt> for codecs like VP8/VP9 that lack fmtp
    if (inVideo && line.startsWith('a=rtpmap:')) {
      const m = /^a=rtpmap:(\d+)\s+/.exec(line);
      if (m && videoCodecPts.has(m[1]) && !existingFmtpPts.has(m[1])) {
        result.push(`a=fmtp:${m[1]} ${bitrateParams}`);
      }
    }
  }

  return result.join('\r\n');
}

async function setupHostPeerConnection(
  clientDeviceId: string,
  sessionId: string,
  stream: MediaStream,
  myGen: number = hostSetupGen
) {
  cleanupPeerConnection();
  hostSetupGen = myGen;
  raydropApi.setHostCursorHidden(get(remoteSessionMode) !== 'game').catch(() => { });

  pendingIceCandidates = [];
  const pc = new RTCPeerConnection(getIceConfig());
  activePeerConnection = pc;

  // Create DataChannel for low latency mouse/key/clipboard input
  const dc = pc.createDataChannel('raydrop_remote_input', { ordered: true });
  activeDataChannel = dc;
  setupHostDataChannel(dc);

  // Add Screen Share Video & System Audio Tracks
  const isGame = get(remoteSessionMode) === 'game';
  const videoTrack = stream.getVideoTracks()[0];
  if (videoTrack) {
    if ('contentHint' in videoTrack) {
      (videoTrack as any).contentHint = isGame ? 'detail' : 'text';
    }
    videoTrack.onended = () => {
      if (activePeerConnection === pc) {
        if (hostUsingDisplayMedia) endRemoteSession('Host display sharing ended.');
        else void recoverStalledHostVideo(sender);
      }
    };
  }
  const sender = pc.addTrack(videoTrack, stream);
  activeVideoSender = sender;

  for (const audioTrack of stream.getAudioTracks()) {
    pc.addTrack(audioTrack, stream);
  }

  // Prefer AV1 -> VP9 -> H264 -> VP8 (AV1 compresses desktop UI/text ~40-50% smaller over WAN)
  try {
    const caps = RTCRtpSender.getCapabilities?.('video');
    if (caps?.codecs) {
      const preferredOrder = ['video/AV1', 'video/VP9', 'video/H264', 'video/VP8'];
      const sortedCodecs = [...caps.codecs].sort((a, b) => {
        const ia = preferredOrder.indexOf(a.mimeType);
        const ib = preferredOrder.indexOf(b.mimeType);
        return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
      });
      const videoTransceiver = pc.getTransceivers().find((t) => t.sender === sender);
      if (sortedCodecs.length > 0) {
        videoTransceiver?.setCodecPreferences?.(sortedCodecs);
      }
    }
  } catch (_) {}

  // Adaptive bitrate tuned for smooth WAN & TURN relay without bufferbloat
  const targetMaxKbps = isGame ? 15_000 : 12_000;
  try {
    const params = sender.getParameters();
    (params as any).degradationPreference = isGame ? 'maintain-framerate' : 'maintain-resolution';
    if (params.encodings && params.encodings.length > 0) {
      params.encodings[0].maxBitrate = targetMaxKbps * 1000;
      params.encodings[0].minBitrate = isGame ? 400_000 : 200_000;
      params.encodings[0].maxFramerate = isGame ? 60 : 30;
    }
    await sender.setParameters(params);
  } catch (err) {
    console.warn('Encoding tuning warning:', err);
  }

  pc.onicecandidate = (event) => {
    if (event.candidate) {
      sendRemoteSignal(clientDeviceId, sessionId, {
        type: 'remote_webrtc_candidate',
        candidate: event.candidate,
      });
    }
  };

  pc.oniceconnectionstatechange = () => {
    if (activePeerConnection !== pc) return;
    if (pc.iceConnectionState === 'connected' || pc.iceConnectionState === 'completed') {
      if (iceWatchdogTimer) {
        clearTimeout(iceWatchdogTimer);
        iceWatchdogTimer = null;
      }
    } else if (pc.iceConnectionState === 'failed' && activeDataChannel?.readyState !== 'connecting') {
      waitForPeerRecovery(pc);
    }
  };

  if (iceWatchdogTimer) clearTimeout(iceWatchdogTimer);
  iceWatchdogTimer = setTimeout(() => {
    if (activePeerConnection === pc && pc.iceConnectionState !== 'connected' && pc.iceConnectionState !== 'completed' && pc.connectionState !== 'connected') {
      disconnectRemoteSession();
    }
  }, 35000);

  pc.onconnectionstatechange = () => {
    if (activePeerConnection !== pc) return;
    if (pc.connectionState === 'connected') {
      clearPeerRecoveryTimer();
      if (iceWatchdogTimer) {
        clearTimeout(iceWatchdogTimer);
        iceWatchdogTimer = null;
      }
    } else if (pc.connectionState === 'closed') {
      endRemoteSession('Host WebRTC connection closed.');
    } else if (pc.connectionState === 'disconnected' || pc.connectionState === 'failed') {
      // Restore host cursor immediately on connection drop so host isn't stuck with hidden cursor
      raydropApi.setHostCursorHidden(false).catch(() => { });
      raydropApi.releaseRemoteModifiers().catch(() => { });
      waitForPeerRecovery(pc);
    }
  };

  if (myGen !== hostSetupGen || activePeerConnection !== pc || pc.signalingState === 'closed') {
    return;
  }

  // Create and send offer to client with boosted bitrate
  const offer = await pc.createOffer();
  if (myGen !== hostSetupGen || activePeerConnection !== pc || pc.signalingState === 'closed') {
    return;
  }
  const boostedOffer = {
    type: offer.type,
    sdp: boostSdpBitrate(offer.sdp || '', targetMaxKbps),
  };
  await pc.setLocalDescription(boostedOffer);
  if (myGen !== hostSetupGen || activePeerConnection !== pc || pc.signalingState === 'closed') {
    return;
  }

  sendRemoteSignal(clientDeviceId, sessionId, {
    type: 'remote_webrtc_offer',
    sdp: boostedOffer,
  });
}

let hostWatchdogInterval: any = null;
let lastClientPingAt = 0;
let stopHostClipboardSync: (() => void) | null = null;
let stopClientClipboardSync: (() => void) | null = null;
let triggerClientClipboardCheck: ((force?: boolean) => Promise<boolean>) | null = null;
let sendClientClipboardContent: ((content: string) => Promise<void>) | null = null;

interface ClipSyncController {
  onRemoteReceived: (content: string) => Promise<void>;
  handleChunk: (msg: any) => Promise<void>;
  checkNow: (force?: boolean) => Promise<boolean>;
  sendContent: (content: string) => Promise<void>;
  waitIdle: () => Promise<void>;
  stop: () => void;
}

function createAutoClipboardSync(dc: RTCDataChannel): ClipSyncController {
  let lastSeq = 0;
  let lastContent = '';
  let suppressUntil = 0;
  let seeded = false;
  let stopped = false;
  let polling = false;
  const incomingChunks = new Map<string, { total: number; parts: string[]; received: number }>();

  const sendContent = async (content: string) => {
    if (dc.readyState !== 'open' || !content) return;
    // Cap at ~10MB base64 to support high-res screenshots without stalling DataChannel
    if (content.length > 10_000_000) return;
    try {
      if (content.length <= 16_000) {
        dc.send(JSON.stringify({ t: 'clip_sync', content }));
      } else {
        const chunkSize = 16_000;
        const total = Math.ceil(content.length / chunkSize);
        const id = `${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
        for (let i = 0; i < total; i++) {
          // Leave room for input events on the shared, ordered channel.
          while (!stopped && dc.readyState === 'open' && dc.bufferedAmount >= chunkSize) {
            await new Promise((resolve) => setTimeout(resolve, 8));
          }
          if (stopped || dc.readyState !== 'open') return;
          dc.send(
            JSON.stringify({
              t: 'clip_chunk',
              id,
              idx: i,
              total,
              data: content.slice(i * chunkSize, (i + 1) * chunkSize),
            })
          );
        }
      }
    } catch (err) {
      console.warn('Auto clipboard send error:', err);
    }
  };

  // Content the remote side is known to have (sent or received this session)
  let remoteHas = '';
  let inFlightPoll: Promise<boolean> | null = null;
  let pendingWrite: Promise<void> = Promise.resolve();

  const runPoll = async (force: boolean): Promise<boolean> => {
    if (!force && Date.now() <= suppressUntil) return false;
    const res = await raydropApi
      .readSystemClipboardIfChanged(force ? 0 : lastSeq)
      .catch(() => null);
    if (res && Array.isArray(res) && res.length === 2) {
      const [seq, content] = res;
      lastSeq = seq;
      const changed = content && content !== lastContent;
      // On explicit paste, also push clipboard copied BEFORE the session started
      const forcePush = force && content && content !== remoteHas;
      if (changed || forcePush) {
        lastContent = content;
        remoteHas = content;
        await sendContent(content);
        return true;
      }
    }
    return false;
  };

  const checkNow = async (force = false): Promise<boolean> => {
    if (stopped || !seeded || dc.readyState !== 'open') return false;
    // If a poll is already running, reuse it so Ctrl+V waits for the in-flight sync
    if (inFlightPoll) {
      const prev = await inFlightPoll.catch(() => false);
      if (!force) return prev;
      if (prev) return true;
    }
    polling = true;
    const p = runPoll(force);
    inFlightPoll = p;
    try {
      return await p;
    } catch (_) {
      return false;
    } finally {
      if (inFlightPoll === p) inFlightPoll = null;
      polling = false;
    }
  };

  // Seed initial clipboard sequence/content without pushing stale pre-session clipboard
  (async () => {
    try {
      const res = await raydropApi.readSystemClipboardIfChanged(0).catch(() => null);
      if (res && Array.isArray(res) && res.length === 2) {
        lastSeq = res[0];
        lastContent = res[1];
      } else {
        lastSeq = await raydropApi.getClipboardSequenceNumber().catch(() => 0);
      }
    } catch (_) {}
    seeded = true;
  })();

  const timer = setInterval(() => {
    checkNow().catch(() => {});
  }, 450);

  const onRemoteReceived = (content: string): Promise<void> => {
    if (!content || content === lastContent) return pendingWrite;
    suppressUntil = Date.now() + 900;
    lastContent = content;
    remoteHas = content;
    // Assigned synchronously so a following Ctrl+V key message can await this write
    pendingWrite = pendingWrite.then(async () => {
      await raydropApi.writeSystemClipboard(content).catch(() => {});
      lastSeq = await raydropApi.getClipboardSequenceNumber().catch(() => lastSeq);
    });
    return pendingWrite;
  };

  const waitIdle = () => pendingWrite;

  const handleChunk = async (msg: any) => {
    if (!msg || !msg.id || typeof msg.idx !== 'number' || typeof msg.total !== 'number' || typeof msg.data !== 'string') {
      return;
    }
    let entry = incomingChunks.get(msg.id);
    if (!entry) {
      entry = { total: msg.total, parts: new Array(msg.total), received: 0 };
      incomingChunks.set(msg.id, entry);
      // Cleanup stale incomplete chunks
      if (incomingChunks.size > 8) {
        const firstKey = incomingChunks.keys().next().value;
        if (firstKey) incomingChunks.delete(firstKey);
      }
    }
    if (msg.idx >= 0 && msg.idx < entry.total && entry.parts[msg.idx] === undefined) {
      entry.parts[msg.idx] = msg.data;
      entry.received++;
    }
    if (entry.received >= entry.total) {
      incomingChunks.delete(msg.id);
      await onRemoteReceived(entry.parts.join(''));
    }
  };

  return {
    onRemoteReceived,
    handleChunk,
    checkNow,
    sendContent,
    waitIdle,
    stop: () => {
      stopped = true;
      clearInterval(timer);
      incomingChunks.clear();
    },
  };
}

export async function triggerLocalClipboardSyncNow(immediate = false, force = false): Promise<boolean> {
  if (!triggerClientClipboardCheck) return false;
  if (immediate) {
    return await triggerClientClipboardCheck(force).catch(() => false);
  }
  setTimeout(() => {
    triggerClientClipboardCheck?.().catch(() => {});
  }, 80);
  return false;
}

function setupHostDataChannel(dc: RTCDataChannel) {
  dc.onopen = async () => {
    if (activeDataChannel !== dc || !get(activeRemoteSession)?.isHost) return;
    lastClientPingAt = Date.now();
    lastRemoteInputWarningAt = 0;
    remoteInputWarning.set(null);
    // Auto-minimize Host Raydrop window only after WebRTC DataChannel is open
    try {
      raydropApi.minimizeRemoteHostWindow().catch(() => { });
    } catch (_) { }
    if (hostWatchdogInterval) clearInterval(hostWatchdogInterval);
    let lastCheck = Date.now();
    let missedChecks = 0;
    hostWatchdogInterval = setInterval(() => {
      const sess = get(activeRemoteSession);
      if (!sess?.isHost || activeDataChannel !== dc) return;
      const now = Date.now();
      const sincePing = now - lastClientPingAt;
      // After waking, give queued pings time to be processed before deciding the peer is gone.
      missedChecks = now - lastCheck > 7000 || sincePing < 18000 ? 0 : missedChecks + 1;
      lastCheck = now;
      if (sincePing > 8000) {
        // Client stopped pinging (frozen/disconnected) -> restore cursor immediately
        raydropApi.setHostCursorHidden(false).catch(() => { });
        raydropApi.releaseRemoteModifiers().catch(() => { });
      }
      if (missedChecks >= 5) {
        endRemoteSession('The host stopped receiving keepalive messages from the client.');
      }
    }, 3000);

    try {
      const monitors = await raydropApi.getHostMonitors();
      if (dc.readyState === 'open') {
        dc.send(JSON.stringify({ t: 'monitors_list', monitors }));
      }
    } catch (_) { }
    if (activeDataChannel !== dc || dc.readyState !== 'open') return;
    // Start native WASAPI loopback audio streaming from host PC
    raydropApi.startHostAudioLoopback().catch((err) => {
      console.warn('Native host audio loopback start warning:', err);
    });

    // Start automatic bidirectional clipboard sync (Host -> Client)
    if (stopHostClipboardSync) stopHostClipboardSync();
    const hostClipSync = createAutoClipboardSync(dc);
    stopHostClipboardSync = hostClipSync.stop;
    (dc as any)._hostClipSync = hostClipSync;
  };

  dc.onclose = () => {
    if (activeDataChannel !== dc) return;
    if (hostWatchdogInterval) {
      clearInterval(hostWatchdogInterval);
      hostWatchdogInterval = null;
    }
    if (stopHostClipboardSync) {
      stopHostClipboardSync();
      stopHostClipboardSync = null;
    }
    raydropApi.setHostCursorHidden(false).catch(() => { });
    raydropApi.releaseRemoteModifiers().catch(() => { });
    if (get(activeRemoteSession)?.isHost) endRemoteSession('Host control channel closed.');
  };

  let inputFailurePending = false;
  const reportInputFailure = (error: unknown) => {
    inputFailurePending = true;
    const now = Date.now();
    if (now - lastRemoteInputWarningAt < 3000) return;
    lastRemoteInputWarningAt = now;
    const message = (error instanceof Error ? error.message : String(error)).slice(0, 300);
    console.warn('Remote host could not apply input:', error);
    remoteInputWarning.set(message);
    if (dc.readyState === 'open') {
      try {
        dc.send(JSON.stringify({ t: 'input_error', message }));
      } catch (sendError) {
        console.warn('Could not report remote input failure to the client:', sendError);
      }
    }
  };

  let monitorChange = Promise.resolve();
  const enqueuePointer = createRemotePointerQueue(
    () => dc === activeDataChannel && dc.readyState === 'open',
    reportInputFailure,
    () => {
      if (!inputFailurePending) return;
      inputFailurePending = false;
      remoteInputWarning.set(null);
      if (dc.readyState === 'open') {
        try { dc.send(JSON.stringify({ t: 'input_recovered' })); } catch (_) {}
      }
    },
  );

  dc.onmessage = async (event) => {
    lastClientPingAt = Date.now();
    try {
      const data = JSON.parse(event.data);
      if (!data || !data.t) return;

      // Mouse Move (Absolute)
      if (data.t === 'mm') {
        void enqueuePointer(true, () => raydropApi.simulateRemoteMouseMove(data.x, data.y));
        return;
      }

      // Mouse Move (Relative delta for Game Mode FPS/3D Pointer Lock)
      if (data.t === 'mm_rel') {
        raydropApi
          .simulateRemoteMouseMoveRelative(Math.round(data.dx || 0), Math.round(data.dy || 0))
          .catch(reportInputFailure);
        return;
      }

      // Gamepad / Joystick input (Game Mode)
      if (data.t === 'gp') {
        raydropApi
          .simulateRemoteGamepad(
            data.b || 0,
            data.lx || 0,
            data.ly || 0,
            data.rx || 0,
            data.ry || 0,
            data.lt || 0,
            data.rt || 0
          )
          .catch(reportInputFailure);
        return;
      }

      // Dynamic Mode Switch (Desktop <-> Game)
      if (data.t === 'set_mode' && (data.mode === 'desktop' || data.mode === 'game')) {
        remoteSessionMode.set(data.mode);
        const isGameNow = data.mode === 'game';
        // Use consistent smooth absolute cursor in both Desktop & Game Mode (hide Host OS cursor to avoid double cursor)
        raydropApi.setHostCursorHidden(true).catch(() => { });
        if (activeVideoSender) {
          try {
            const p = activeVideoSender.getParameters();
            (p as any).degradationPreference = isGameNow ? 'maintain-framerate' : 'maintain-resolution';
            if (p.encodings && p.encodings.length > 0) {
              p.encodings[0].maxBitrate = isGameNow ? 15_000_000 : 12_000_000;
              p.encodings[0].minBitrate = isGameNow ? 400_000 : 200_000;
              p.encodings[0].maxFramerate = isGameNow ? 60 : 30;
            }
            await activeVideoSender.setParameters(p);
          } catch (_) { }
          // Re-acquire stream for the new mode (e.g. DXGI 60fps for Game Mode, Native GDI for Desktop Mode)
          stopHostScreenCapture();
          const newStream = await acquireHostScreenStream();
          const newTrack = newStream?.getVideoTracks()[0];
          if (newTrack && activeVideoSender) {
            await activeVideoSender.replaceTrack(newTrack).catch(() => { });
          }
        }
        return;
      }

      // Mouse Click (move to exact click coordinate first if provided so clicks never miss)
      if (data.t === 'mc') {
        void enqueuePointer(false, async () => {
          if (dc !== activeDataChannel || dc.readyState !== 'open') return;
          // The native host positions and presses in one batch. A separate
          // positioning IPC must never prevent delivery of the button event.
          await raydropApi.simulateRemoteMouseClick(
            data.b, data.a, data.alt, data.ctrl, data.shift, data.meta,
            data.x, data.y,
          );
        }, data.a !== 'up');
        return;
      }

      // Explicit release modifiers
      if (data.t === 'release_modifiers') {
        // A focus-loss reset must follow pending downs, otherwise a queued
        // down can run after the reset and leave the host dragging forever.
        void enqueuePointer(false, () => raydropApi.releaseRemoteModifiers(), false);
        return;
      }

      // Mouse Wheel
      if (data.t === 'mw') {
        raydropApi.simulateRemoteMouseWheel(data.dy).catch(reportInputFailure);
        return;
      }

      // Keyboard Key (serialized so Ctrl+V waits for an in-progress clipboard write)
      if (data.t === 'kk') {
        const isPasteDown = data.a === 'down' && data.c === 'KeyV';
        const clipSync = (dc as any)._hostClipSync as ClipSyncController | undefined;
        const prevChain: Promise<void> = (dc as any)._hostKeyChain || Promise.resolve();
        (dc as any)._hostKeyChain = prevChain.then(async () => {
          if (isPasteDown && clipSync) {
            await Promise.race([
              clipSync.waitIdle().catch(() => {}),
              new Promise((r) => setTimeout(r, 2000)),
            ]);
          }
          await raydropApi.simulateRemoteKeyboardKey(data.k, data.c, data.a);
        }).catch(reportInputFailure);
        if (data.a === 'down' && (data.c === 'KeyC' || data.c === 'KeyX')) {
          const sync = (dc as any)._hostClipSync as ClipSyncController | undefined;
          if (sync) {
            setTimeout(() => {
              sync.checkNow().catch(() => {});
            }, 100);
          }
        }
        return;
      }

      // Shortcut
      if (data.t === 'sc') {
        raydropApi.simulateRemoteShortcut(data.s).catch(reportInputFailure);
        return;
      }

      // Auto Clipboard Sync or Write from Remote Client (Text or Data URL Image)
      if ((data.t === 'clip_sync' || data.t === 'clip_write') && data.content) {
        const sync = (dc as any)._hostClipSync as ClipSyncController | undefined;
        if (sync) {
          await sync.onRemoteReceived(data.content);
        } else {
          await raydropApi.writeSystemClipboard(data.content).catch(() => { });
        }
        return;
      }

      if (data.t === 'clip_chunk') {
        const sync = (dc as any)._hostClipSync as ClipSyncController | undefined;
        if (sync) {
          await sync.handleChunk(data);
        }
        return;
      }

      // Clipboard Read Request from Remote Client
      if (data.t === 'clip_read_req') {
        try {
          const content = await raydropApi.readSystemClipboard();
          if (content && dc.readyState === 'open') {
            const sync = (dc as any)._hostClipSync as ClipSyncController | undefined;
            if (sync) {
              await sync.sendContent(content);
            } else {
              dc.send(JSON.stringify({ t: 'clip_read_res', content }));
            }
          }
        } catch (_) { }
        return;
      }

      // Latency Ping from Client
      if (data.t === 'ping') {
        if (dc.readyState === 'open') {
          dc.send(JSON.stringify({ t: 'pong', time: data.time }));
        }
        return;
      }

      if (data.t === 'video_stalled' && activeDataChannel === dc && get(activeRemoteSession)?.isHost && activeVideoSender) {
        await recoverStalledHostVideo(activeVideoSender);
        return;
      }

      // Keep monitor changes ordered independently of pointer input.
      if (data.t === 'switch_monitor') {
        const targetIdx = data.monitorIndex ?? 0;
        monitorChange = monitorChange.then(async () => {
          if (dc !== activeDataChannel || dc.readyState !== 'open') return;
          await raydropApi.setHostTargetMonitor(targetIdx);
          if (activeDataChannel === dc && hostUsingDisplayMedia && activeVideoSender) {
            monitorOverrideNative = true;
            await replaceHostCaptureWithNative(activeVideoSender);
          }
        }).catch(reportInputFailure);
        return;
      }

      // Remote Power Management Action (lock, sleep, restart, shutdown)
      if (data.t === 'power_action' && data.action) {
        raydropApi.executeRemotePowerAction(data.action).catch(() => { });
        return;
      }
    } catch (_) { }
  };
}

// ----------------- Client Handling Logic -----------------

export async function connectToRemoteHost(targetDeviceId: string, pin: string) {
  clearAuthTimer();
  cleanupPeerConnection();

  const settings = get(appSettings);
  const myDeviceId = settings.device_id;
  const myAlias = settings.alias_name || 'Raydrop Client';

  remoteErrorMessage.set(null);
  remoteDebugInfo.set('Sending PIN verification to host...');
  remoteConnectionStatus.set('verifying_pin');

  const sessionId = `rem_${Date.now()}_${Math.random().toString(36).substring(2, 7)}`;

  // Find contact alias
  const allContacts = get(contacts);
  const peerContact = allContacts.find((c) => c.device_id === targetDeviceId);
  const peerAlias = peerContact ? peerContact.custom_name || peerContact.alias_name : 'Host PC';

  activeRemoteSession.set({
    isHost: false,
    isClient: true,
    peerDeviceId: targetDeviceId,
    peerAlias,
    sessionId,
  });

  // Timeout guard (45 seconds): Covers worst-case 25s signaling reconnect + retry + WebRTC handshake
  const timeoutMs = 45000;
  authTimeoutTimer = setTimeout(() => {
    if (get(activeRemoteSession)?.sessionId !== sessionId) return;
    const status = get(remoteConnectionStatus);
    if (status === 'verifying_pin' || status === 'connecting') {
      sendRemoteSignal(targetDeviceId, sessionId, { type: 'remote_session_ended' });
      cleanupPeerConnection();
      activeRemoteSession.set(null);
      remoteConnectionStatus.set('error');
      remoteErrorMessage.set(
        status === 'connecting'
          ? 'Host accepted authentication, but the P2P video offer was not received in time. Please retry.'
          : pin.trim()
          ? 'Connection timed out. Host did not respond. Please ensure Raydrop is running on the host device and Allow Remote Access is enabled.'
          : 'Request timed out. Host did not accept the remote control request.'
      );
    }
  }, timeoutMs);

  // Send authentication request with PIN & preferred session mode
  const authPayload = {
    type: 'remote_request_auth',
    sessionId,
    fromDeviceId: myDeviceId,
    fromAlias: myAlias,
    pin: pin.trim(),
    mode: get(remoteSessionMode),
  };
  sendRemoteSignal(targetDeviceId, sessionId, authPayload);

  // Keep retrying after PIN acceptance until the video offer actually arrives.
  const retry = () => {
    const sess = get(activeRemoteSession);
    if (sess?.sessionId !== sessionId || activePeerConnection) return;
    sendRemoteSignal(targetDeviceId, sessionId, authPayload);
    authRetryTimer = setTimeout(retry, 5000);
  };
  authRetryTimer = setTimeout(retry, 3000);
}

async function handleIncomingOffer(
  hostDeviceId: string,
  sessionId: string,
  sdp: RTCSessionDescriptionInit
) {
  const earlyCandidates =
    get(activeRemoteSession)?.sessionId === sessionId ? [...pendingIceCandidates] : [];
  cleanupPeerConnection();
  pendingIceCandidates = earlyCandidates;

  const pc = new RTCPeerConnection(getIceConfig());
  activePeerConnection = pc;

  pc.ondatachannel = (event) => {
    if (activePeerConnection !== pc) return;
    const dc = event.channel;
    activeDataChannel = dc;
    setupClientDataChannel(dc);
  };

  pc.ontrack = (event) => {
    if (activePeerConnection !== pc) return;
    let stream = event.streams && event.streams[0] ? event.streams[0] : null;
    if (!stream && event.track) {
      stream = new MediaStream([event.track]);
    }
    if (stream) {
      remoteErrorMessage.set(null);
      clientRemoteStream.set(stream);
      remoteConnectionStatus.set('connected');
    }
  };

  pc.onicecandidate = (event) => {
    if (event.candidate) {
      sendRemoteSignal(hostDeviceId, sessionId, {
        type: 'remote_webrtc_candidate',
        candidate: event.candidate,
      });
    }
  };

  function updateDebug() {
    if (activePeerConnection !== pc) return;
    remoteDebugInfo.set(
      `ICE: ${pc.iceConnectionState} • PC: ${pc.connectionState} • DC: ${activeDataChannel?.readyState || 'none'} • Sig: ${pc.signalingState}`
    );
  }
  updateDebug();

  pc.oniceconnectionstatechange = () => {
    if (activePeerConnection !== pc) return;
    updateDebug();
    if (pc.iceConnectionState === 'failed' && get(remoteConnectionStatus) === 'connected') {
      waitForPeerRecovery(pc);
    } else if (pc.iceConnectionState === 'failed') {
      if (iceWatchdogTimer) {
        clearTimeout(iceWatchdogTimer);
        iceWatchdogTimer = null;
      }
      cleanupPeerConnection();
      activeRemoteSession.set(null);
      remoteConnectionStatus.set('error');
      remoteErrorMessage.set(`P2P WebRTC ICE connection failed (${pc.iceConnectionState}). Check firewall or Tailscale/NAT connectivity between host and client.`);
    }
  };

  if (iceWatchdogTimer) clearTimeout(iceWatchdogTimer);
  iceWatchdogTimer = setTimeout(() => {
    if (
      activePeerConnection === pc &&
      (pc.connectionState !== 'connected' || activeDataChannel?.readyState !== 'open')
    ) {
      const state = `ICE=${pc.iceConnectionState}, PC=${pc.connectionState}, DC=${activeDataChannel?.readyState || 'none'}`;
      cleanupPeerConnection();
      activeRemoteSession.set(null);
      remoteConnectionStatus.set('error');
      remoteErrorMessage.set(`P2P video handshake timed out (${state}). Ensure both devices are updated and UDP/Tailscale is reachable.`);
    }
  }, 35000);

  pc.onconnectionstatechange = () => {
    if (activePeerConnection !== pc) return;
    updateDebug();
    if (pc.connectionState === 'connected' && activeDataChannel?.readyState === 'open') {
      clearPeerRecoveryTimer();
      if (iceWatchdogTimer) {
        clearTimeout(iceWatchdogTimer);
        iceWatchdogTimer = null;
      }
    } else if (pc.connectionState === 'failed' && get(remoteConnectionStatus) === 'connected') {
      waitForPeerRecovery(pc);
    } else if (pc.connectionState === 'failed' || pc.connectionState === 'closed') {
      const wasConnected = get(remoteConnectionStatus) === 'connected';
      cleanupPeerConnection();
      activeRemoteSession.set(null);
      if (wasConnected) {
        remoteConnectionStatus.set('disconnected');
      } else {
        remoteConnectionStatus.set('error');
        remoteErrorMessage.set('WebRTC peer connection failed. Please try reconnecting.');
      }
    } else if (pc.connectionState === 'disconnected') {
      waitForPeerRecovery(pc);
    }
  };

  await pc.setRemoteDescription(new RTCSessionDescription(sdp));
  if (activePeerConnection !== pc) return;

  // Flush pending ICE candidates if any arrived before offer
  for (const c of pendingIceCandidates) {
    try {
      await pc.addIceCandidate(new RTCIceCandidate(c));
    } catch (_) { }
  }
  pendingIceCandidates = [];

  const answer = await pc.createAnswer();
  if (activePeerConnection !== pc) return;
  const boostedAnswer = {
    type: answer.type,
    sdp: boostSdpBitrate(answer.sdp || '', 15000),
  };
  await pc.setLocalDescription(boostedAnswer);
  if (activePeerConnection !== pc) return;

  sendRemoteSignal(hostDeviceId, sessionId, {
    type: 'remote_webrtc_answer',
    sdp: boostedAnswer,
  });
}

async function handleIncomingAnswer(sdp: RTCSessionDescriptionInit) {
  if (!activePeerConnection) return;
  await activePeerConnection.setRemoteDescription(new RTCSessionDescription(sdp));

  for (const c of pendingIceCandidates) {
    try {
      await activePeerConnection.addIceCandidate(new RTCIceCandidate(c));
    } catch (_) { }
  }
  pendingIceCandidates = [];
}

async function handleIncomingIceCandidate(candidate: RTCIceCandidateInit) {
  if (!activePeerConnection || !activePeerConnection.remoteDescription) {
    pendingIceCandidates.push(candidate);
    return;
  }
  try {
    await activePeerConnection.addIceCandidate(new RTCIceCandidate(candidate));
  } catch (err) {
    console.warn('Failed to add remote candidate:', err);
  }
}

let clientAudioCtx: AudioContext | null = null;
let nextAudioPlayTime = 0;
let clientAudioMuted = false;

export function setClientAudioMuted(muted: boolean) {
  clientAudioMuted = muted;
  if (!muted) {
    resumeClientAudio();
  }
}

export function resumeClientAudio() {
  if (clientAudioMuted) return;
  try {
    if (!clientAudioCtx) {
      const AudioContextClass = window.AudioContext || (window as any).webkitAudioContext;
      if (AudioContextClass) {
        clientAudioCtx = new AudioContextClass({ sampleRate: 24000 });
        nextAudioPlayTime = 0;
      }
    }
    if (clientAudioCtx && clientAudioCtx.state === 'suspended') {
      clientAudioCtx.resume().catch(() => { });
    }
  } catch (_) { }
}

function playIncomingPcmChunk(b64: string) {
  if (clientAudioMuted) return;
  try {
    if (!clientAudioCtx) {
      const AudioContextClass = window.AudioContext || (window as any).webkitAudioContext;
      if (!AudioContextClass) return;
      clientAudioCtx = new AudioContextClass({ sampleRate: 24000 });
      nextAudioPlayTime = 0;
    }
    if (clientAudioCtx.state === 'suspended') {
      // Auto-resume if user has interacted
      clientAudioCtx.resume().catch(() => { });
      if (clientAudioCtx.state === 'suspended') return;
    }

    const bin = atob(b64);
    const len = bin.length;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      bytes[i] = bin.charCodeAt(i);
    }
    const int16 = new Int16Array(bytes.buffer);
    if (int16.length === 0) return;

    const audioBuf = clientAudioCtx.createBuffer(1, int16.length, 24000);
    const channelData = audioBuf.getChannelData(0);
    for (let i = 0; i < int16.length; i++) {
      channelData[i] = int16[i] / 32768.0;
    }

    const now = clientAudioCtx.currentTime;
    const isResync = nextAudioPlayTime < now || nextAudioPlayTime - now > 0.30;
    if (isResync) {
      // Tiny 2ms fade-in on resync so chunk boundaries never produce an audible "bip/click"
      const fadeLen = Math.min(48, channelData.length);
      for (let i = 0; i < fadeLen; i++) {
        channelData[i] *= i / fadeLen;
      }
      nextAudioPlayTime = now + 0.08;
    }

    const src = clientAudioCtx.createBufferSource();
    src.buffer = audioBuf;
    src.connect(clientAudioCtx.destination);
    src.onended = () => {
      try {
        src.disconnect();
      } catch (_) { }
    };

    src.start(nextAudioPlayTime);
    nextAudioPlayTime += audioBuf.duration;
  } catch (_) { }
}

function setupClientDataChannel(dc: RTCDataChannel) {
  let lastPongAt = 0;
  dc.onopen = () => {
    lastPongAt = Date.now();
    remoteInputWarning.set(null);
    if (iceWatchdogTimer) {
      clearTimeout(iceWatchdogTimer);
      iceWatchdogTimer = null;
    }
    remoteDebugInfo.set('Connected');
    remoteConnectionStatus.set('connected');
    // Send an immediate ping so latency & overlay clear without waiting 2s
    try {
      if (dc.readyState === 'open') {
        dc.send(JSON.stringify({ t: 'ping', time: Date.now() }));
      }
    } catch (_) {}
    // Start periodic ping to measure latency
    if (pingInterval) clearInterval(pingInterval);
    let prevStatsBytes = 0;
    let prevStatsTime = 0;
    let prevFramesDecoded = 0;
    let videoReportId: string | undefined;
    let canTrackVideoFrames = true;
    let lastVideoFrameAt = Date.now();
    let lastRecoveryRequestAt = 0;
    pingInterval = setInterval(async () => {
      if (activeDataChannel !== dc) return;
      if (Date.now() - lastPongAt >= 6000) remoteLatencyMs.set(0);
      try {
        if (dc.readyState === 'open') dc.send(JSON.stringify({ t: 'ping', time: Date.now() }));
      } catch (_) {}
      const pc = activePeerConnection;
      if (pc && activeDataChannel === dc) {
        try {
          const stats = await pc.getStats();
          if (pc !== activePeerConnection || activeDataChannel !== dc) return;
          stats.forEach((report) => {
            if (report.type === 'inbound-rtp' && report.kind === 'video') {
              if (videoReportId !== report.id) {
                videoReportId = report.id;
                prevStatsTime = 0;
                lastVideoFrameAt = Date.now();
              }
              const bytes = Number(report.bytesReceived || 0);
              const ts = Number(report.timestamp || Date.now());
              const decoded = typeof report.framesDecoded === 'number' ? report.framesDecoded : undefined;
              canTrackVideoFrames = decoded !== undefined;
              const reportedFps = typeof report.framesPerSecond === 'number' ? Math.round(report.framesPerSecond) : 0;
              if (prevStatsTime > 0 && ts > prevStatsTime) {
                const dtSec = (ts - prevStatsTime) / 1000;
                if (decoded !== undefined && decoded !== prevFramesDecoded) lastVideoFrameAt = Date.now();
                const decodedFps = decoded === undefined ? reportedFps : Math.max(0, Math.round((decoded - prevFramesDecoded) / dtSec));
                remoteStreamFps.set(decodedFps);
                if (bytes >= prevStatsBytes) {
                  const mbps = ((bytes - prevStatsBytes) * 8) / dtSec / 1_000_000;
                  remoteStreamMbps.set(Math.round(mbps * 10) / 10);
                }
              } else if (reportedFps > 0) {
                remoteStreamFps.set(reportedFps);
              }
              prevStatsBytes = bytes;
              prevStatsTime = ts;
              prevFramesDecoded = decoded ?? 0;
            }
          });
          const now = Date.now();
          if (canTrackVideoFrames && get(clientRemoteStream) && !document.hidden && dc.readyState === 'open'
              && now - lastVideoFrameAt >= 5000 && now - lastRecoveryRequestAt >= 10_000) {
            lastRecoveryRequestAt = now;
            remoteStreamFps.set(0);
            remoteVideoRecovering.set(true);
            remoteDebugInfo.set('Video stopped receiving frames. Recovering stream...');
            const session = get(activeRemoteSession);
            if (now - lastPongAt >= 6000 && session?.isClient) {
              sendRemoteSignal(session.peerDeviceId, session.sessionId, { type: 'remote_video_stalled' });
            } else {
              dc.send(JSON.stringify({ t: 'video_stalled' }));
            }
          } else if (canTrackVideoFrames && now - lastVideoFrameAt < 5000
              && get(remoteVideoRecovering)) {
            remoteVideoRecovering.set(false);
            remoteDebugInfo.set('Connected');
          }
        } catch (_) {}
      }
    }, 2000);

    // Start automatic bidirectional clipboard sync (Client -> Host)
    if (stopClientClipboardSync) stopClientClipboardSync();
    const clientClipSync = createAutoClipboardSync(dc);
    stopClientClipboardSync = clientClipSync.stop;
    triggerClientClipboardCheck = clientClipSync.checkNow;
    sendClientClipboardContent = clientClipSync.sendContent;
    (dc as any)._clientClipSync = clientClipSync;

    if (get(remoteSessionMode) === 'game') {
      startClientGamepadPolling();
    }
  };

  dc.onmessage = async (event) => {
    try {
      const data = JSON.parse(event.data);
      if (!data) return;

      if (data.t === 'input_recovered') {
        remoteInputWarning.set(null);
        return;
      }
      if (data.t === 'input_error') {
        remoteInputWarning.set(String(data.message || 'Host rejected remote input').slice(0, 300));
        return;
      }

      // Dynamic host cursor shape sync
      if (data.t === 'cur' && data.s) {
        remoteCursorShape.set(data.s);
        return;
      }

      // Pong latency measurement
      if (data.t === 'pong' && data.time) {
        lastPongAt = Date.now();
        const rtt = Math.max(1, lastPongAt - data.time);
        remoteLatencyMs.set(rtt);
        return;
      }

      // Auto-received clipboard from Host (Text or Image)
      if ((data.t === 'clip_sync' || data.t === 'clip_read_res') && data.content) {
        const sync = (dc as any)._clientClipSync as ClipSyncController | undefined;
        if (sync) {
          await sync.onRemoteReceived(data.content);
        } else {
          await raydropApi.writeSystemClipboard(data.content).catch(() => { });
        }
        return;
      }

      if (data.t === 'clip_chunk') {
        const sync = (dc as any)._clientClipSync as ClipSyncController | undefined;
        if (sync) {
          await sync.handleChunk(data);
        }
        return;
      }

      // Received host monitors list
      if (data.t === 'monitors_list' && Array.isArray(data.monitors)) {
        remoteHostMonitors.set(data.monitors);
        const primary = data.monitors.find((m: any) => m.is_primary);
        if (primary) activeMonitorIndex.set(primary.index);
        return;
      }

      // Received native PCM audio chunk from Host
      if (data.t === 'aud' && data.d) {
        playIncomingPcmChunk(data.d);
        return;
      }
    } catch (_) { }
  };

  dc.onclose = () => {
    if (activeDataChannel === dc && get(activeRemoteSession)?.isClient) {
      endRemoteSession('Client control channel closed.');
    }
  };
}

// ----------------- Client Input Dispatchers -----------------

// While a Ctrl+V clipboard pre-sync is pending, key events are queued so the host
// always receives keys in the original order (V-down before V-up).
let clientKeyGate: Promise<void> | null = null;

export function sendPasteKeyToHost(eventData: any) {
  const prev = clientKeyGate ?? Promise.resolve();
  const gate = prev.then(async () => {
    await Promise.race([
      triggerLocalClipboardSyncNow(true, true).catch(() => false),
      new Promise((r) => setTimeout(r, 1500)),
    ]);
    rawSendInputToHost(eventData);
  });
  clientKeyGate = gate;
  gate.finally(() => {
    if (clientKeyGate === gate) clientKeyGate = null;
  });
}

export function sendInputToHost(eventData: any) {
  if (clientKeyGate && eventData?.t === 'kk') {
    clientKeyGate.then(() => rawSendInputToHost(eventData));
    return;
  }
  rawSendInputToHost(eventData);
}

function rawSendInputToHost(eventData: any) {
  if (activeDataChannel && activeDataChannel.readyState === 'open') {
    // Drop high-frequency mouse moves when DataChannel buffer is backed up; never drop clicks/keys
    if (eventData?.t === 'mm' && activeDataChannel.bufferedAmount > 8 * 1024) {
      return;
    }
    activeDataChannel.send(JSON.stringify(eventData));
  }
}

// Copy local clipboard and send directly to remote Host (Text & Image)
export async function sendLocalClipboardToHost() {
  try {
    const content = await raydropApi.readSystemClipboard();
    if (!content || !content.trim()) {
      alert('Your local clipboard is currently empty.');
      return;
    }
    if (sendClientClipboardContent) {
      await sendClientClipboardContent(content);
    } else {
      sendInputToHost({
        t: 'clip_write',
        content,
      });
    }
    const isImg = content.startsWith('data:image/');
    alert(isImg ? '🖼️ Clipboard image sent to host!' : '📝 Clipboard text sent to host!');
  } catch (err) {
    console.warn('Failed to send clipboard to host:', err);
  }
}

// Request Host to send its clipboard back to Client
export function requestClipboardFromHost() {
  sendInputToHost({
    t: 'clip_read_req',
  });
}

// Trigger shortcut on Host
export function sendShortcutToHost(shortcut: string) {
  sendInputToHost({
    t: 'sc',
    s: shortcut,
  });
}

let gamepadRafId: number | null = null;
let lastGamepadSig = '';

function stopClientGamepadPolling() {
  if (gamepadRafId !== null) {
    cancelAnimationFrame(gamepadRafId);
    gamepadRafId = null;
  }
  lastGamepadSig = '';
  activeGamepadCount.set(0);
}

function startClientGamepadPolling() {
  stopClientGamepadPolling();
  const poll = () => {
    const sess = get(activeRemoteSession);
    if (!sess?.isClient || get(remoteSessionMode) !== 'game') {
      stopClientGamepadPolling();
      return;
    }
    const pads = navigator.getGamepads ? Array.from(navigator.getGamepads()).filter(Boolean) as Gamepad[] : [];
    activeGamepadCount.set(pads.length);
    if (pads.length > 0 && activeDataChannel && activeDataChannel.readyState === 'open') {
      const pad = pads[0];
      let b = 0;
      for (let i = 0; i < Math.min(pad.buttons.length, 18); i++) {
        if (pad.buttons[i]?.pressed) b |= 1 << i;
      }
      const lx = Number((pad.axes[0] || 0).toFixed(2));
      const ly = Number((pad.axes[1] || 0).toFixed(2));
      const rx = Number((pad.axes[2] || 0).toFixed(2));
      const ry = Number((pad.axes[3] || 0).toFixed(2));
      const lt = Number((pad.buttons[6]?.value || 0).toFixed(2));
      const rt = Number((pad.buttons[7]?.value || 0).toFixed(2));
      const sig = `${b}:${lx}:${ly}:${rx}:${ry}:${lt}:${rt}`;
      const stickMoving = Math.abs(rx) > 0.16 || Math.abs(ry) > 0.16;
      if (sig !== lastGamepadSig || stickMoving) {
        lastGamepadSig = sig;
        try {
          activeDataChannel.send(JSON.stringify({ t: 'gp', b, lx, ly, rx, ry, lt, rt }));
        } catch (_) { }
      }
    }
    gamepadRafId = requestAnimationFrame(poll);
  };
  gamepadRafId = requestAnimationFrame(poll);
}

export function setRemoteSessionMode(mode: 'desktop' | 'game') {
  remoteSessionMode.set(mode);
  const sess = get(activeRemoteSession);
  if (sess?.isClient) {
    sendInputToHost({ t: 'set_mode', mode });
    if (mode === 'game') {
      startClientGamepadPolling();
    } else {
      stopClientGamepadPolling();
      if (document.pointerLockElement) {
        document.exitPointerLock();
      }
    }
  }
}

// Switch target monitor bounds on Host
export function switchRemoteMonitor(monitorIndex: number) {
  activeMonitorIndex.set(monitorIndex);
  sendInputToHost({
    t: 'switch_monitor',
    monitorIndex,
  });
}

// Execute Power Action on Host (lock, sleep, restart, shutdown)
export function sendPowerActionToHost(action: 'lock' | 'sleep' | 'restart' | 'shutdown') {
  sendInputToHost({
    t: 'power_action',
    action,
  });
}

// ----------------- Cleanup & Teardown -----------------

export function stopHostScreenCapture() {
  if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady)) {
    void sendHostEngineAction({ type: 'stop-capture' });
    return;
  }
  captureLifecycle += 1;
  nativeTrackGeneration += 1;
  nativeFrameWritePending = false;
  if (secureDesktopWatchdog) {
    clearInterval(secureDesktopWatchdog);
    secureDesktopWatchdog = null;
  }
  hostUsingDisplayMedia = false;
  monitorOverrideNative = false;
  switchingCaptureSource = false;
  raydropApi.setHostCursorHidden(false).catch(() => { });
  queueNativeCapture(() => raydropApi.stopNativeScreenCapture()).catch(() => { });
  stopBackgroundKeepAlive();
  const stream = get(hostScreenStream);
  if (stream) {
    stream.getTracks().forEach((t) => {
      t.onended = null;
      t.stop();
    });
  }
  hostScreenStream.set(null);
  isHostSharingScreen.set(false);
  if (nativeCanvasEl && nativeCanvasEl.parentNode) {
    try { nativeCanvasEl.parentNode.removeChild(nativeCanvasEl); } catch (_) {}
  }
  nativeCanvasEl = null;
  nativeCanvasCtx = null;
  nativeCanvasTrack = null;
  if (nativeTrackWriter) {
    try { nativeTrackWriter.abort().catch(() => {}); } catch (_) {}
    nativeTrackWriter = null;
  }
  if (nativeTrackGenerator) {
    try { nativeTrackGenerator.stop(); } catch (_) {}
    nativeTrackGenerator = null;
  }
}

function cleanupPeerConnection() {
  clearAuthTimer();
  clearPeerRecoveryTimer();
  if (iceWatchdogTimer) {
    clearTimeout(iceWatchdogTimer);
    iceWatchdogTimer = null;
  }
  stopClientGamepadPolling();
  if (remoteHostEngineRuntime || !get(isolatedRemoteHostReady)) {
    raydropApi.setHostCursorHidden(false).catch(() => { });
    raydropApi.releaseRemoteModifiers().catch(() => { });
    raydropApi.stopHostAudioLoopback().catch(() => { });
  }
  if (hostWatchdogInterval) {
    clearInterval(hostWatchdogInterval);
    hostWatchdogInterval = null;
  }
  if (clientAudioCtx) {
    try {
      clientAudioCtx.close();
    } catch (_) { }
    clientAudioCtx = null;
    nextAudioPlayTime = 0;
  }
  if (pingInterval) {
    clearInterval(pingInterval);
    pingInterval = null;
  }
  stopHostClipboardSync?.();
  stopHostClipboardSync = null;
  stopClientClipboardSync?.();
  stopClientClipboardSync = null;
  triggerClientClipboardCheck = null;
  sendClientClipboardContent = null;
  if (activeDataChannel) {
    const channel = activeDataChannel;
    activeDataChannel = null;
    try {
      channel.close();
    } catch (_) { }
  }
  if (activePeerConnection) {
    const connection = activePeerConnection;
    activePeerConnection = null;
    try {
      connection.close();
    } catch (_) { }
  }
  activeVideoSender = null;
  remoteVideoRecovering.set(false);
  hostLayoutCheck += 1;
  lastHostVideoRecoveryAt = 0;
  clientRemoteStream.set(null);
  remoteCursorShape.set('default');
  remoteDebugInfo.set('');
  remoteInputWarning.set(null);
  pendingIceCandidates = [];
  seenIceCandidates.clear();
}

function clearPeerRecoveryTimer() {
  if (peerDisconnectTimer !== null) {
    clearTimeout(peerDisconnectTimer);
    peerDisconnectTimer = null;
  }
}

function waitForPeerRecovery(pc: RTCPeerConnection) {
  if (peerDisconnectTimer !== null) return;
  peerDisconnectTimer = setTimeout(() => {
    peerDisconnectTimer = null;
    if (activePeerConnection === pc && ['disconnected', 'failed'].includes(pc.connectionState)) {
      endRemoteSession(`WebRTC transport did not recover (${pc.connectionState}).`);
    }
  }, 30_000);
}

export function disconnectRemoteSession() {
  if (!remoteHostEngineRuntime && get(isolatedRemoteHostReady) && get(activeRemoteSession)?.isHost) {
    void sendHostEngineAction({ type: 'disconnect' });
    return;
  }
  endRemoteSession();
}

function endRemoteSession(reason?: string, notifyPeer = true) {
  hostSetupGen += 1;
  if (remoteHostEngineRuntime || !get(isolatedRemoteHostReady)) {
    raydropApi.setHostCursorHidden(false).catch(() => { });
  }
  stopBackgroundKeepAlive();
  clearAuthTimer();
  const session = get(activeRemoteSession) ?? pendingHostSession;
  pendingHostSession = null;
  if (session) {
    const key = `${session.peerDeviceId}:${session.sessionId}`;
    hostVideoOffers.delete(key);
    hostAuthReplies.delete(key);
    if (!remoteHostEngineRuntime && get(remoteConnectionStatus) === 'connected') {
      playAppSound('remote_disconnect');
    }
    if (session.isHost) {
      stopHostScreenCapture();
    }
    if (notifyPeer) {
      sendRemoteSignal(session.peerDeviceId, session.sessionId, {
        type: 'remote_session_ended',
        reason,
      });
    }
  }

  const prevStatus = get(remoteConnectionStatus);
  cleanupPeerConnection();
  activeRemoteSession.set(null);
  remoteConnectionStatus.set(
    reason ? 'error' : prevStatus === 'verifying_pin' || prevStatus === 'connecting' ? 'idle' : 'disconnected'
  );
  if (reason) remoteErrorMessage.set(reason);
  remoteLatencyMs.set(0);
  remoteStreamFps.set(0);
  remoteStreamMbps.set(0);
  if (!remoteHostEngineRuntime && isolatedHostState?.session) applyIsolatedHostState(isolatedHostState);
}
