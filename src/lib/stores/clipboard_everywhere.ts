import { derived, get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { appSettings, cloudMyDevices, networkInfo } from './state';
import { raydropApi } from '../utils/tauri-ipc';

export type CpeItemKind = 'text' | 'image' | 'video' | 'file';

export interface CpeItem {
  id: string;
  workspace_id: string;
  kind: CpeItemKind;
  title: string;
  text?: string;
  html?: string;
  file_name?: string;
  mime?: string;
  size_bytes?: number;
  local_path?: string;
  author_name: string;
  user_id?: string;
  device_id: string;
  created_at: number;
  updated_at: number;
  synced_to_server?: boolean;
}

export interface CpeWorkspaceMember {
  user_id: string;
  email: string;
  name: string;
  role: string;
  online_device_ids: string[];
  all_device_ids?: string[];
}

export interface CpeWorkspace {
  id: string;
  name: string;
  owner_user_id: string;
  is_personal: boolean;
  created_at: number;
  members: CpeWorkspaceMember[];
}

export interface RichClipboardResult {
  kind: 'text' | 'image' | 'video' | 'file' | 'empty';
  text?: string;
  data_url?: string;
  file_path?: string;
  file_name?: string;
  mime?: string;
  size_bytes?: number;
}

export interface CpeQueuedOp {
  id: string;
  ws_id: string;
  target_device_id: string;
  op: 'upsert' | 'delete';
  item_id: string;
  created_at: number;
  retries: number;
}

const LS_WORKSPACES = 'raydrop_cpe_workspaces_v1';
const LS_ACTIVE_WS = 'raydrop_cpe_active_ws_v1';
const LS_ITEMS = 'raydrop_cpe_items_v1';
const LS_AUTO_SYNC = 'raydrop_cpe_auto_sync_v1';
const LS_STORE_TEXT_SERVER = 'raydrop_cpe_store_text_server_v1';
const LS_OUTBOX = 'raydrop_cpe_outbox_v1';
const LS_TOMBSTONES = 'raydrop_cpe_tombstones_v1';
const MAX_ITEMS_PER_WS = 60;
const MAX_MEDIA_BYTES = 20 * 1024 * 1024;
const CHUNK_CHARS = 160 * 1024;
const MAX_TOMBSTONES = 200;

function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function saveJson(key: string, val: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(val));
  } catch {
    // ignore quota errors
  }
}

function toMs(ts: number | undefined | null): number {
  if (!ts || !Number.isFinite(ts)) return Date.now();
  return ts < 1_000_000_000_000 ? ts * 1000 : ts;
}

const defaultPersonalWorkspace = (): CpeWorkspace => ({
  id: 'personal-local',
  name: 'Personal clipboard',
  owner_user_id: '',
  is_personal: true,
  created_at: Date.now(),
  members: [],
});

export const cpeWorkspaces = writable<CpeWorkspace[]>(
  loadJson<CpeWorkspace[]>(LS_WORKSPACES, [defaultPersonalWorkspace()])
);
export const cpeActiveWorkspaceId = writable<string>(
  localStorage.getItem(LS_ACTIVE_WS) || 'personal-local'
);
export const cpeItemsByWorkspace = writable<Record<string, CpeItem[]>>(
  loadJson<Record<string, CpeItem[]>>(LS_ITEMS, {})
);
export const cpeOutbox = writable<CpeQueuedOp[]>(
  loadJson<CpeQueuedOp[]>(LS_OUTBOX, [])
);
export const cpePendingQueueCount = derived(cpeOutbox, ($q) => $q.length);
export const cpeEditorItem = writable<CpeItem | null>(null);
export const cpeAutoSync = writable<boolean>(
  localStorage.getItem(LS_AUTO_SYNC) !== 'false'
);
export const cpeStoreTextToServer = writable<boolean>(
  localStorage.getItem(LS_STORE_TEXT_SERVER) === 'true'
);
export const cpeLastUpdate = writable<number | null>(null);
export const cpeSyncStatus = writable<'idle' | 'syncing' | 'synced' | 'error'>('idle');
export const cpeAutoSaveState = writable<'idle' | 'saving' | 'saved'>('idle');
export const cpeToast = writable<string | null>(null);

let tombstones: Record<string, number> = loadJson<Record<string, number>>(LS_TOMBSTONES, {});

function recordTombstone(itemId: string, deletedAt = Date.now()) {
  tombstones[itemId] = deletedAt;
  const entries = Object.entries(tombstones);
  if (entries.length > MAX_TOMBSTONES) {
    entries.sort((a, b) => b[1] - a[1]);
    tombstones = Object.fromEntries(entries.slice(0, MAX_TOMBSTONES));
  }
  saveJson(LS_TOMBSTONES, tombstones);
}

function isTombstoned(itemId: string, itemUpdatedAt: number): boolean {
  const deletedAt = tombstones[itemId];
  return typeof deletedAt === 'number' && deletedAt >= itemUpdatedAt;
}

cpeWorkspaces.subscribe((v) => saveJson(LS_WORKSPACES, v));
cpeActiveWorkspaceId.subscribe((v) => {
  try {
    localStorage.setItem(LS_ACTIVE_WS, v);
  } catch {}
});
cpeItemsByWorkspace.subscribe((v) => saveJson(LS_ITEMS, v));
cpeOutbox.subscribe((v) => saveJson(LS_OUTBOX, v));
cpeAutoSync.subscribe((v) => {
  try {
    localStorage.setItem(LS_AUTO_SYNC, v ? 'true' : 'false');
  } catch {}
});
cpeStoreTextToServer.subscribe((v) => {
  try {
    localStorage.setItem(LS_STORE_TEXT_SERVER, v ? 'true' : 'false');
  } catch {}
});

function showToast(msg: string) {
  cpeToast.set(msg);
  setTimeout(() => {
    if (get(cpeToast) === msg) cpeToast.set(null);
  }, 3200);
}

function getHttpBaseUrl(): string {
  const sig = get(appSettings).signaling_url || 'wss://stun.raydrop.web.id/ws';
  return sig
    .replace(/^wss:/i, 'https:')
    .replace(/^ws:/i, 'http:')
    .replace(/\/ws\/?$/i, '')
    .replace(/\/+$/, '');
}

async function apiFetch(path: string, init: RequestInit = {}): Promise<any> {
  const token = get(appSettings).auth_token;
  if (!token) throw new Error('Not logged in');
  const headers: Record<string, string> = {
    Authorization: `Bearer ${token}`,
    ...(init.headers as Record<string, string> | undefined),
  };
  if (init.body && !headers['Content-Type']) {
    headers['Content-Type'] = 'application/json';
  }
  const res = await fetch(`${getHttpBaseUrl()}${path}`, {
    ...init,
    headers,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(data?.error || `HTTP ${res.status}`);
  }
  return data;
}

function generateId(prefix = 'cpe'): string {
  return `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function makeTitleFromText(text: string): string {
  const firstLine = text.trim().split(/\r?\n/)[0] || 'Text snippet';
  return firstLine.length > 48 ? `${firstLine.slice(0, 48)}...` : firstLine;
}

function getAuthorName(): string {
  const s = get(appSettings);
  return s.user_name || s.alias_name || s.user_email || 'Me';
}

function upsertLocalItem(item: CpeItem, updateEditor = false) {
  if (isTombstoned(item.id, item.updated_at)) return;
  cpeItemsByWorkspace.update((map) => {
    const list = [...(map[item.workspace_id] || [])];
    const idx = list.findIndex((i) => i.id === item.id);
    if (idx >= 0) {
      list[idx] = { ...list[idx], ...item };
    } else {
      list.unshift(item);
    }
    list.sort((a, b) => b.updated_at - a.updated_at);
    return {
      ...map,
      [item.workspace_id]: list.slice(0, MAX_ITEMS_PER_WS),
    };
  });
  cpeLastUpdate.set(item.updated_at || Date.now());
  if (updateEditor && item.workspace_id === get(cpeActiveWorkspaceId)) {
    cpeEditorItem.set(item);
  }
}

function removeLocalItem(wsId: string, itemId: string) {
  recordTombstone(itemId, Date.now());
  cpeItemsByWorkspace.update((map) => {
    const list = (map[wsId] || []).filter((i) => i.id !== itemId);
    return { ...map, [wsId]: list };
  });
  const cur = get(cpeEditorItem);
  if (cur && cur.id === itemId) {
    const remaining = get(cpeItemsByWorkspace)[wsId] || [];
    cpeEditorItem.set(remaining[0] || null);
  }
}

function getOnlineDeviceIds(wsId: string): string[] {
  const myDeviceId = get(appSettings).device_id;
  const targets = new Set<string>();
  const ws = get(cpeWorkspaces).find((w) => w.id === wsId);
  if (ws) {
    for (const m of ws.members || []) {
      for (const did of m.online_device_ids || []) {
        if (did && did !== myDeviceId) targets.add(did);
      }
    }
  }
  if (!ws || ws.is_personal) {
    for (const dev of get(cloudMyDevices)) {
      if (dev.device_id && dev.device_id !== myDeviceId && dev.online !== false) {
        targets.add(dev.device_id);
      }
    }
  }
  return Array.from(targets);
}

function getAllKnownDeviceIds(wsId: string): string[] {
  const myDeviceId = get(appSettings).device_id;
  const targets = new Set<string>();
  const ws = get(cpeWorkspaces).find((w) => w.id === wsId);
  if (ws) {
    for (const m of ws.members || []) {
      for (const did of m.all_device_ids || m.online_device_ids || []) {
        if (did && did !== myDeviceId) targets.add(did);
      }
    }
  }
  if (!ws || ws.is_personal) {
    for (const dev of get(cloudMyDevices)) {
      if (dev.device_id && dev.device_id !== myDeviceId) {
        targets.add(dev.device_id);
      }
    }
  }
  return Array.from(targets);
}

function isDeviceCurrentlyOnline(wsId: string, deviceId: string): boolean {
  if (!get(networkInfo).signalingConnected) return false;
  if (getOnlineDeviceIds(wsId).includes(deviceId)) return true;
  const myDev = get(cloudMyDevices).find((d) => d.device_id === deviceId);
  return Boolean(myDev && myDev.online !== false);
}

async function sendMediaToDevice(targetDeviceId: string, item: CpeItem, base64Data: string): Promise<void> {
  const sessionId = `cpe:${item.workspace_id}`;
  const transferId = generateId('xfer');
  const totalChunks = Math.max(1, Math.ceil(base64Data.length / CHUNK_CHARS));
  const { local_path: _omit, ...wireItem } = item;
  await raydropApi.sendMeetingSignal(targetDeviceId, sessionId, {
    type: 'cpe_media_start',
    transfer_id: transferId,
    item: wireItem,
    total_chunks: totalChunks,
    total_bytes: item.size_bytes || 0,
  });
  for (let i = 0; i < totalChunks; i++) {
    const chunk = base64Data.slice(i * CHUNK_CHARS, (i + 1) * CHUNK_CHARS);
    await raydropApi.sendMeetingSignal(targetDeviceId, sessionId, {
      type: 'cpe_media_chunk',
      transfer_id: transferId,
      index: i,
      data: chunk,
    });
  }
  await raydropApi.sendMeetingSignal(targetDeviceId, sessionId, {
    type: 'cpe_media_end',
    transfer_id: transferId,
  });
}

function enqueueTargets(wsId: string, op: 'upsert' | 'delete', itemId: string, targetDeviceIds: string[]) {
  if (targetDeviceIds.length === 0) return;
  cpeOutbox.update((queue) => {
    const next = [...queue];
    for (const did of targetDeviceIds) {
      const existingIdx = next.findIndex(
        (q) => q.ws_id === wsId && q.target_device_id === did && q.item_id === itemId
      );
      const entry: CpeQueuedOp = {
        id: generateId('q'),
        ws_id: wsId,
        target_device_id: did,
        op,
        item_id: itemId,
        created_at: Date.now(),
        retries: 0,
      };
      if (existingIdx >= 0) {
        next[existingIdx] = entry;
      } else {
        next.push(entry);
      }
    }
    return next.slice(-200);
  });
}

async function dispatchUpsert(item: CpeItem, base64Data?: string) {
  const wsId = item.workspace_id;
  const allTargets = getAllKnownDeviceIds(wsId);
  if (allTargets.length === 0) return;

  const failedOrOffline: string[] = [];
  for (const did of allTargets) {
    if (!isDeviceCurrentlyOnline(wsId, did)) {
      failedOrOffline.push(did);
      continue;
    }
    try {
      if (item.kind === 'text') {
        await raydropApi.sendMeetingSignal(did, `cpe:${wsId}`, {
          type: 'cpe_text_upsert',
          item,
        });
      } else if (base64Data) {
        await sendMediaToDevice(did, item, base64Data);
      } else if (item.local_path) {
        const res = await invoke<{ base64: string }>('clipboard_read_file_base64', {
          filePath: item.local_path,
          maxBytes: MAX_MEDIA_BYTES,
        });
        await sendMediaToDevice(did, item, res.base64);
      }
    } catch {
      failedOrOffline.push(did);
    }
  }

  if (failedOrOffline.length > 0) {
    enqueueTargets(wsId, 'upsert', item.id, failedOrOffline);
  }
}

async function dispatchDelete(wsId: string, itemId: string) {
  const allTargets = getAllKnownDeviceIds(wsId);
  if (allTargets.length === 0) return;

  const failedOrOffline: string[] = [];
  for (const did of allTargets) {
    if (!isDeviceCurrentlyOnline(wsId, did)) {
      failedOrOffline.push(did);
      continue;
    }
    try {
      await raydropApi.sendMeetingSignal(did, `cpe:${wsId}`, {
        type: 'cpe_item_delete',
        item_id: itemId,
      });
    } catch {
      failedOrOffline.push(did);
    }
  }

  if (failedOrOffline.length > 0) {
    enqueueTargets(wsId, 'delete', itemId, failedOrOffline);
  }
}

let flushingOutbox = false;
export async function flushOutbox(specificDeviceId?: string): Promise<void> {
  if (flushingOutbox) return;
  if (!get(networkInfo).signalingConnected) return;
  const queue = get(cpeOutbox);
  if (queue.length === 0) return;

  flushingOutbox = true;
  try {
    const remaining: CpeQueuedOp[] = [];
    const itemsMap = get(cpeItemsByWorkspace);

    for (const entry of queue) {
      if (specificDeviceId && entry.target_device_id !== specificDeviceId) {
        remaining.push(entry);
        continue;
      }
      if (!isDeviceCurrentlyOnline(entry.ws_id, entry.target_device_id)) {
        remaining.push(entry);
        continue;
      }
      try {
        if (entry.op === 'delete') {
          await raydropApi.sendMeetingSignal(entry.target_device_id, `cpe:${entry.ws_id}`, {
            type: 'cpe_item_delete',
            item_id: entry.item_id,
          });
        } else {
          const item = (itemsMap[entry.ws_id] || []).find((i) => i.id === entry.item_id);
          if (!item) continue; // item no longer exists locally
          if (item.kind === 'text') {
            await raydropApi.sendMeetingSignal(entry.target_device_id, `cpe:${entry.ws_id}`, {
              type: 'cpe_text_upsert',
              item,
            });
          } else if (item.local_path) {
            const res = await invoke<{ base64: string }>('clipboard_read_file_base64', {
              filePath: item.local_path,
              maxBytes: MAX_MEDIA_BYTES,
            });
            await sendMediaToDevice(entry.target_device_id, item, res.base64);
          }
        }
      } catch {
        remaining.push({ ...entry, retries: entry.retries + 1 });
      }
    }
    cpeOutbox.set(remaining);
  } finally {
    flushingOutbox = false;
  }
}

export async function sendSyncRequest(wsId = get(cpeActiveWorkspaceId)): Promise<void> {
  if (!get(networkInfo).signalingConnected) return;
  const targets = getOnlineDeviceIds(wsId);
  if (targets.length === 0) return;
  const items = get(cpeItemsByWorkspace)[wsId] || [];
  const latestTs = items.reduce((max, it) => Math.max(max, it.updated_at || 0), 0);
  await Promise.allSettled(
    targets.map((did) =>
      raydropApi.sendMeetingSignal(did, `cpe:${wsId}`, {
        type: 'cpe_sync_request',
        since_ts: latestTs,
      })
    )
  );
}

async function syncTextItemToServerIfEnabled(item: CpeItem) {
  if (item.kind !== 'text' || !item.text) return;
  if (!get(cpeStoreTextToServer)) return;
  const token = get(appSettings).auth_token;
  if (!token || item.workspace_id === 'personal-local') return;
  try {
    await apiFetch(`/api/clipboard/workspaces/${encodeURIComponent(item.workspace_id)}/items`, {
      method: 'POST',
      body: JSON.stringify({
        id: item.id,
        title: item.title,
        content: item.text,
        author_name: item.author_name,
        device_id: item.device_id,
        created_at: item.created_at,
      }),
    });
    upsertLocalItem({ ...item, synced_to_server: true }, false);
  } catch (err) {
    console.warn('[CPE] Server text sync failed:', err);
  }
}

export async function syncUnsyncedTextToServer(): Promise<void> {
  if (!get(cpeStoreTextToServer)) return;
  const token = get(appSettings).auth_token;
  if (!token) return;
  const wsId = get(cpeActiveWorkspaceId);
  if (!wsId || wsId === 'personal-local') return;
  const items = (get(cpeItemsByWorkspace)[wsId] || []).filter(
    (i) => i.kind === 'text' && !i.synced_to_server && i.text
  );
  for (const item of items) {
    await syncTextItemToServerIfEnabled(item);
  }
}

export async function refreshWorkspaces(): Promise<void> {
  const token = get(appSettings).auth_token;
  if (!token) {
    const current = get(cpeWorkspaces);
    if (current.length === 0) {
      cpeWorkspaces.set([defaultPersonalWorkspace()]);
    }
    return;
  }
  try {
    cpeSyncStatus.set('syncing');
    const data = await apiFetch('/api/clipboard/workspaces');
    const list: CpeWorkspace[] = Array.isArray(data?.workspaces) ? data.workspaces : [];
    if (list.length > 0) {
      cpeWorkspaces.set(list);
      const curId = get(cpeActiveWorkspaceId);
      const exists = list.some((w) => w.id === curId);
      if (!exists) {
        const personal = list.find((w) => w.is_personal) || list[0];
        const localMap = get(cpeItemsByWorkspace);
        if (localMap['personal-local']?.length && personal) {
          const migrated = localMap['personal-local'].map((it) => ({
            ...it,
            workspace_id: personal.id,
          }));
          cpeItemsByWorkspace.update((m) => {
            const next = { ...m };
            const existing = next[personal.id] || [];
            const ids = new Set(existing.map((e) => e.id));
            next[personal.id] = [...migrated.filter((x) => !ids.has(x.id)), ...existing].slice(
              0,
              MAX_ITEMS_PER_WS
            );
            delete next['personal-local'];
            return next;
          });
          // Rebind queued ops from personal-local
          cpeOutbox.update((q) =>
            q.map((op) => (op.ws_id === 'personal-local' ? { ...op, ws_id: personal.id } : op))
          );
        }
        cpeActiveWorkspaceId.set(personal.id);
      }
      const activeId = get(cpeActiveWorkspaceId);
      await loadWorkspaceServerTextItems(activeId);
      if (get(cpeStoreTextToServer)) {
        syncUnsyncedTextToServer().catch(() => {});
      }
      flushOutbox().catch(() => {});
    }
    cpeSyncStatus.set('synced');
  } catch (err) {
    console.warn('[CPE] refreshWorkspaces error:', err);
    cpeSyncStatus.set('error');
  }
}

export async function loadWorkspaceServerTextItems(wsId: string): Promise<void> {
  const token = get(appSettings).auth_token;
  if (!token || !wsId || wsId === 'personal-local') return;
  try {
    const data = await apiFetch(`/api/clipboard/workspaces/${encodeURIComponent(wsId)}/items`);
    const rows: any[] = Array.isArray(data?.items) ? data.items : [];
    if (rows.length === 0) return;
    cpeItemsByWorkspace.update((map) => {
      const existing = [...(map[wsId] || [])];
      const byId = new Map(existing.map((i) => [i.id, i]));
      for (const r of rows) {
        const createdMs = toMs(r.created_at);
        const updatedMs = toMs(r.updated_at);
        if (isTombstoned(r.id, updatedMs)) continue;
        const prev = byId.get(r.id);
        if (!prev || updatedMs > prev.updated_at) {
          byId.set(r.id, {
            id: r.id,
            workspace_id: wsId,
            kind: 'text',
            title: r.title || makeTitleFromText(r.content || ''),
            text: r.content,
            author_name: r.author_name || 'User',
            user_id: r.user_id,
            device_id: r.device_id || '',
            created_at: createdMs,
            updated_at: updatedMs,
            synced_to_server: true,
          });
        }
      }
      const merged = Array.from(byId.values())
        .sort((a, b) => b.updated_at - a.updated_at)
        .slice(0, MAX_ITEMS_PER_WS);
      return { ...map, [wsId]: merged };
    });
  } catch (err) {
    console.warn('[CPE] loadWorkspaceServerTextItems error:', err);
  }
}

export async function switchWorkspace(wsId: string): Promise<void> {
  cpeActiveWorkspaceId.set(wsId);
  const items = get(cpeItemsByWorkspace)[wsId] || [];
  cpeEditorItem.set(items[0] || null);
  await loadWorkspaceServerTextItems(wsId);
  sendSyncRequest(wsId).catch(() => {});
  flushOutbox().catch(() => {});
}

export async function createWorkspace(name: string): Promise<CpeWorkspace | null> {
  const clean = name.trim();
  if (!clean) return null;
  const data = await apiFetch('/api/clipboard/workspaces', {
    method: 'POST',
    body: JSON.stringify({ name: clean }),
  });
  await refreshWorkspaces();
  if (data?.workspace?.id) {
    await switchWorkspace(data.workspace.id);
    return data.workspace;
  }
  return null;
}

export async function deleteWorkspace(wsId: string): Promise<void> {
  await apiFetch(`/api/clipboard/workspaces/${encodeURIComponent(wsId)}`, {
    method: 'DELETE',
  });
  cpeItemsByWorkspace.update((m) => {
    const next = { ...m };
    delete next[wsId];
    return next;
  });
  cpeOutbox.update((q) => q.filter((op) => op.ws_id !== wsId));
  await refreshWorkspaces();
}

export async function inviteWorkspaceMember(wsId: string, email: string): Promise<void> {
  await apiFetch(`/api/clipboard/workspaces/${encodeURIComponent(wsId)}/invite`, {
    method: 'POST',
    body: JSON.stringify({ email: email.trim() }),
  });
  await refreshWorkspaces();
}

export async function removeWorkspaceMember(wsId: string, memberUserId: string): Promise<void> {
  await apiFetch(
    `/api/clipboard/workspaces/${encodeURIComponent(wsId)}/members/${encodeURIComponent(memberUserId)}`,
    { method: 'DELETE' }
  );
  await refreshWorkspaces();
}

// Track remote signatures so OS clipboard polling doesn't echo remote updates back
let lastRemoteSignature = '';
let lastSeq = 0;

function signatureForText(t: string): string {
  return `text:${t.length}:${t.slice(0, 64)}`;
}

function signatureForImageB64(b64: string): string {
  return `img:${b64.length}:${b64.slice(0, 64)}:${b64.slice(-32)}`;
}

export async function addTextItem(
  text: string,
  existingId?: string,
  fromOsWatcher = false,
  html?: string
): Promise<CpeItem | null> {
  const wsId = get(cpeActiveWorkspaceId);
  const now = Date.now();
  const s = get(appSettings);
  const item: CpeItem = {
    id: existingId || generateId('txt'),
    workspace_id: wsId,
    kind: 'text',
    title: makeTitleFromText(text),
    text,
    html,
    author_name: getAuthorName(),
    user_id: s.user_id || undefined,
    device_id: s.device_id,
    created_at: now,
    updated_at: now,
  };
  if (existingId) {
    const prev = (get(cpeItemsByWorkspace)[wsId] || []).find((i) => i.id === existingId);
    if (prev) item.created_at = prev.created_at;
  }
  upsertLocalItem(item, true);
  if (!fromOsWatcher && get(cpeAutoSync)) {
    lastRemoteSignature = signatureForText(text);
    raydropApi.writeSystemClipboard(text).catch(() => {});
  }
  dispatchUpsert(item).catch(() => {});
  syncTextItemToServerIfEnabled(item).catch(() => {});
  return item;
}

async function addMediaFromBase64(
  kind: 'image' | 'video' | 'file',
  fileName: string,
  mime: string,
  base64Data: string,
  sizeBytes?: number
): Promise<CpeItem> {
  const wsId = get(cpeActiveWorkspaceId);
  const now = Date.now();
  const s = get(appSettings);
  const saved = await invoke<{ local_path: string; size_bytes: number }>(
    'clipboard_save_workspace_media',
    {
      filename: fileName,
      base64Data,
    }
  );
  const item: CpeItem = {
    id: generateId(kind),
    workspace_id: wsId,
    kind,
    title: fileName,
    file_name: fileName,
    mime,
    size_bytes: sizeBytes || saved.size_bytes,
    local_path: saved.local_path,
    author_name: getAuthorName(),
    user_id: s.user_id || undefined,
    device_id: s.device_id,
    created_at: now,
    updated_at: now,
  };
  upsertLocalItem(item, true);
  dispatchUpsert(item, base64Data).catch(() => {});
  return item;
}

export async function addFileFromPath(filePath: string): Promise<CpeItem | null> {
  try {
    const res = await invoke<{
      file_name: string;
      kind: 'image' | 'video' | 'file';
      mime: string;
      size_bytes: number;
      base64: string;
    }>('clipboard_read_file_base64', { filePath, maxBytes: MAX_MEDIA_BYTES });
    const item = await addMediaFromBase64(res.kind, res.file_name, res.mime, res.base64, res.size_bytes);
    showToast(`Added ${res.file_name}`);
    return item;
  } catch (err: any) {
    showToast(err?.toString() || 'Failed to read file (max 20 MB)');
    return null;
  }
}

export async function addFileFromBrowserFile(file: File): Promise<CpeItem | null> {
  if (file.size > MAX_MEDIA_BYTES) {
    showToast(`File "${file.name}" exceeds 20 MB limit`);
    return null;
  }
  const buffer = await file.arrayBuffer();
  const bytes = new Uint8Array(buffer);
  let binary = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    binary += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  const base64 = btoa(binary);
  const mime = file.type || 'application/octet-stream';
  let kind: 'image' | 'video' | 'file' = 'file';
  if (mime.startsWith('image/')) kind = 'image';
  else if (mime.startsWith('video/')) kind = 'video';
  else {
    const ext = file.name.split('.').pop()?.toLowerCase() || '';
    if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'bmp', 'svg'].includes(ext)) kind = 'image';
    else if (['mp4', 'webm', 'mov', 'mkv', 'avi', 'm4v'].includes(ext)) kind = 'video';
  }
  const item = await addMediaFromBase64(kind, file.name, mime, base64, file.size);
  showToast(`Added ${file.name}`);
  return item;
}

export async function pasteFromOsClipboard(): Promise<CpeItem | null> {
  try {
    const rich = await invoke<RichClipboardResult>('clipboard_read_rich');
    if (rich.kind === 'text' && rich.text) {
      return await addTextItem(rich.text);
    }
    if (rich.kind === 'image' && rich.data_url) {
      const b64 = rich.data_url.split(',')[1] || '';
      const name = rich.file_name || `clipboard-image-${Date.now()}.png`;
      return await addMediaFromBase64('image', name, rich.mime || 'image/png', b64, rich.size_bytes);
    }
    if ((rich.kind === 'video' || rich.kind === 'file') && rich.file_path) {
      return await addFileFromPath(rich.file_path);
    }
    showToast('Clipboard is empty');
    return null;
  } catch (err: any) {
    showToast(err?.toString() || 'Failed to read clipboard');
    return null;
  }
}

export async function copyItemToOsClipboard(item: CpeItem): Promise<void> {
  try {
    if (item.kind === 'text') {
      const txt = item.text || '';
      lastRemoteSignature = signatureForText(txt);
      await raydropApi.writeSystemClipboard(txt);
      showToast('Copied text to clipboard');
      return;
    }
    if (item.local_path) {
      lastRemoteSignature = `file:${item.local_path}`;
      await invoke('clipboard_copy_file_to_os', { filePath: item.local_path });
      showToast(`Copied ${item.file_name || item.kind} to clipboard`);
    }
  } catch (err: any) {
    showToast(err?.toString() || 'Copy failed');
  }
}

export async function downloadItemToDownloads(item: CpeItem): Promise<string | null> {
  try {
    if (item.kind === 'text') {
      const text = item.text || '';
      const bytes = new TextEncoder().encode(text);
      let binary = '';
      for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]);
      const base64Data = btoa(binary);
      const fileName = `${(item.title || 'snippet').replace(/[^a-z0-9_-]+/gi, '_')}.txt`;
      const path = await invoke<string>('clipboard_download_to_downloads', {
        filename: fileName,
        base64Data,
      });
      showToast(`Saved to Downloads/RAYDROP`);
      return path;
    }
    if (!item.local_path) {
      showToast('File not available locally');
      return null;
    }
    const path = await invoke<string>('clipboard_download_to_downloads', {
      filename: item.file_name || `${item.kind}-${Date.now()}`,
      localPath: item.local_path,
    });
    showToast(`Downloaded ${item.file_name || item.kind} to Downloads/RAYDROP`);
    return path;
  } catch (err: any) {
    showToast(err?.toString() || 'Download failed');
    return null;
  }
}

export async function deleteItem(wsId: string, itemId: string): Promise<void> {
  const existing = (get(cpeItemsByWorkspace)[wsId] || []).find((i) => i.id === itemId);
  removeLocalItem(wsId, itemId);
  dispatchDelete(wsId, itemId).catch(() => {});
  if (existing?.kind === 'text' && get(appSettings).auth_token && wsId !== 'personal-local') {
    apiFetch(
      `/api/clipboard/workspaces/${encodeURIComponent(wsId)}/items/${encodeURIComponent(itemId)}`,
      { method: 'DELETE' }
    ).catch(() => {});
  }
}

interface PendingMediaTransfer {
  item: Omit<CpeItem, 'local_path'>;
  total_chunks: number;
  chunks: string[];
}

const pendingTransfers = new Map<string, PendingMediaTransfer>();
let initialized = false;
let unlistenSignal: UnlistenFn | null = null;
let unsubNetwork: (() => void) | null = null;
let unsubDevices: (() => void) | null = null;
let unsubAutoSync: (() => void) | null = null;
let unsubOutboxRetry: (() => void) | null = null;
let pollTimer: ReturnType<typeof setInterval> | null = null;
let flushTimer: ReturnType<typeof setInterval> | null = null;
let prevSignalingConnected = false;
let prevOnlineSet = new Set<string>();

export async function initClipboardEverywhere(): Promise<void> {
  if (initialized) return;
  initialized = true;

  refreshWorkspaces().catch(() => {});

  const activeId = get(cpeActiveWorkspaceId);
  const existing = get(cpeItemsByWorkspace)[activeId] || [];
  if (existing.length > 0 && !get(cpeEditorItem)) {
    cpeEditorItem.set(existing[0]);
  }

  // Listen for cross-device CPE signals
  unlistenSignal = await listen<{
    from_device_id: string;
    session_id: string;
    payload: any;
  }>('meeting_signal_received', async (event) => {
    const { from_device_id, session_id, payload } = event.payload || {};
    if (!session_id || !session_id.startsWith('cpe:') || !payload) return;
    const wsId = session_id.slice(4);

    if (payload.type === 'cpe_sync_request') {
      if (from_device_id) {
        flushOutbox(from_device_id).catch(() => {});
        const sinceTs = typeof payload.since_ts === 'number' ? payload.since_ts : 0;
        const missed = (get(cpeItemsByWorkspace)[wsId] || [])
          .filter((i) => i.updated_at > sinceTs)
          .slice(0, 12);
        for (const item of missed.reverse()) {
          try {
            if (item.kind === 'text') {
              await raydropApi.sendMeetingSignal(from_device_id, `cpe:${wsId}`, {
                type: 'cpe_text_upsert',
                item,
              });
            } else if (item.local_path) {
              const res = await invoke<{ base64: string }>('clipboard_read_file_base64', {
                filePath: item.local_path,
                maxBytes: MAX_MEDIA_BYTES,
              });
              await sendMediaToDevice(from_device_id, item, res.base64);
            }
          } catch {
            // ignore individual catch-up error
          }
        }
      }
      return;
    }

    if (payload.type === 'cpe_text_upsert' && payload.item) {
      const incoming: CpeItem = { ...payload.item, workspace_id: wsId };
      upsertLocalItem(incoming, true);
      if (get(cpeAutoSync) && incoming.text) {
        lastRemoteSignature = signatureForText(incoming.text);
        raydropApi.writeSystemClipboard(incoming.text).catch(() => {});
      }
      return;
    }

    if (payload.type === 'cpe_item_delete' && payload.item_id) {
      removeLocalItem(wsId, payload.item_id);
      return;
    }

    if (payload.type === 'cpe_media_start' && payload.transfer_id && payload.item) {
      if (isTombstoned(payload.item.id, payload.item.updated_at || Date.now())) return;
      pendingTransfers.set(payload.transfer_id, {
        item: { ...payload.item, workspace_id: wsId },
        total_chunks: payload.total_chunks || 1,
        chunks: new Array(payload.total_chunks || 1).fill(''),
      });
      return;
    }

    if (payload.type === 'cpe_media_chunk' && payload.transfer_id) {
      const entry = pendingTransfers.get(payload.transfer_id);
      if (entry && typeof payload.index === 'number') {
        entry.chunks[payload.index] = payload.data || '';
      }
      return;
    }

    if (payload.type === 'cpe_media_end' && payload.transfer_id) {
      const entry = pendingTransfers.get(payload.transfer_id);
      pendingTransfers.delete(payload.transfer_id);
      if (!entry) return;
      try {
        const fullB64 = entry.chunks.join('');
        const saved = await invoke<{ local_path: string; size_bytes: number }>(
          'clipboard_save_workspace_media',
          {
            filename: entry.item.file_name || `remote-${Date.now()}`,
            base64Data: fullB64,
          }
        );
        const completeItem: CpeItem = {
          ...entry.item,
          local_path: saved.local_path,
          size_bytes: entry.item.size_bytes || saved.size_bytes,
        };
        upsertLocalItem(completeItem, true);
        if (get(cpeAutoSync)) {
          lastRemoteSignature =
            completeItem.kind === 'image'
              ? signatureForImageB64(fullB64)
              : `file:${saved.local_path}`;
          invoke('clipboard_copy_file_to_os', { filePath: saved.local_path }).catch(() => {});
        }
      } catch (err) {
        console.warn('[CPE] Failed saving remote media:', err);
      }
    }
  });

  // Flush outbox + request catch-up when signaling connects
  unsubNetwork = networkInfo.subscribe((info) => {
    const connected = Boolean(info.signalingConnected);
    if (connected && !prevSignalingConnected) {
      refreshWorkspaces().catch(() => {});
      flushOutbox().catch(() => {});
      sendSyncRequest().catch(() => {});
    }
    prevSignalingConnected = connected;
  });

  // Flush outbox whenever any device comes online
  unsubDevices = cloudMyDevices.subscribe((devs) => {
    const nowOnline = new Set(
      devs.filter((d) => d.online !== false).map((d) => d.device_id)
    );
    for (const did of nowOnline) {
      if (!prevOnlineSet.has(did)) {
        flushOutbox(did).catch(() => {});
      }
    }
    prevOnlineSet = nowOnline;
  });

  const canRetryOutbox = derived(
    [cpeOutbox, networkInfo],
    ([$outbox, $network]) => $outbox.length > 0 && Boolean($network.signalingConnected),
  );
  unsubOutboxRetry = canRetryOutbox.subscribe((canRetry) => {
    if (canRetry && flushTimer === null) {
      flushTimer = setInterval(() => {
        flushOutbox().catch(() => {});
      }, 5000);
    } else if (!canRetry && flushTimer !== null) {
      clearInterval(flushTimer);
      flushTimer = null;
    }
  });

  // OS clipboard watcher for Auto-sync
  try {
    const initial = await raydropApi.readSystemClipboardIfChanged(0).catch(() => null);
    if (initial && typeof initial.seq === 'number') {
      lastSeq = initial.seq;
    }
  } catch {}

  let clipboardPollPending = false;
  const pollClipboard = async () => {
    if (clipboardPollPending || !get(cpeAutoSync)) return;
    clipboardPollPending = true;
    try {
      const res = await raydropApi.readSystemClipboardIfChanged(lastSeq).catch(() => null);
      if (!get(cpeAutoSync) || !res || !res.changed) return;
      lastSeq = res.seq;

      const rich = await invoke<RichClipboardResult>('clipboard_read_rich').catch(() => null);
      if (!get(cpeAutoSync) || !rich || rich.kind === 'empty') return;

      if (rich.kind === 'text' && rich.text) {
        const sig = signatureForText(rich.text);
        if (sig === lastRemoteSignature) return;
        lastRemoteSignature = sig;
        await addTextItem(rich.text, undefined, true);
      } else if (rich.kind === 'image' && rich.data_url) {
        if (rich.file_path && `file:${rich.file_path}` === lastRemoteSignature) return;
        const b64 = rich.data_url.split(',')[1] || '';
        const imgSig = signatureForImageB64(b64);
        if (imgSig === lastRemoteSignature) return;
        lastRemoteSignature = imgSig;
        const name = rich.file_name || `clipboard-${Date.now()}.png`;
        await addMediaFromBase64('image', name, rich.mime || 'image/png', b64, rich.size_bytes);
      } else if ((rich.kind === 'video' || rich.kind === 'file') && rich.file_path) {
        const sig = `file:${rich.file_path}`;
        if (sig === lastRemoteSignature) return;
        lastRemoteSignature = sig;
        await addFileFromPath(rich.file_path);
      }
    } catch {
      // ignore transient clipboard lock
    } finally {
      clipboardPollPending = false;
    }
  };
  unsubAutoSync = cpeAutoSync.subscribe((enabled) => {
    if (enabled && pollTimer === null) {
      pollTimer = setInterval(pollClipboard, 1400);
    } else if (!enabled && pollTimer !== null) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  });
}

export function destroyClipboardEverywhere(): void {
  if (unlistenSignal) {
    unlistenSignal();
    unlistenSignal = null;
  }
  if (unsubNetwork) {
    unsubNetwork();
    unsubNetwork = null;
  }
  if (unsubDevices) {
    unsubDevices();
    unsubDevices = null;
  }
  unsubAutoSync?.();
  unsubAutoSync = null;
  unsubOutboxRetry?.();
  unsubOutboxRetry = null;
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
  if (flushTimer) {
    clearInterval(flushTimer);
    flushTimer = null;
  }
  initialized = false;
}
