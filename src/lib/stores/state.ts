import { writable } from 'svelte/store';
import type {
  AppSettings,
  CloudContactGroup,
  CloudDeviceNode,
  IncomingTransferEvent,
} from '../utils/tauri-ipc';

export const appSettings = writable<AppSettings>({
  device_id: 'RAY-0000-0000-0000',
  alias_name: 'Raydrop-Device',
  user_id: null,
  user_email: null,
  user_name: null,
  auth_token: null,
  discoverable: true,
  autostart: true,
  download_dir: '',
  signaling_url: 'wss://stun.raydrop.web.id/ws',
  stun_addr: 'stun.raydrop.web.id:3478',
});

export const deviceCryptoMeta = writable<{
  ed25519Pubkey: string;
  osType: string;
}>({
  ed25519Pubkey: '',
  osType: 'windows',
});

export const networkInfo = writable<{
  localIp: string;
  listenPort: number;
  wanReflexiveAddr: string | null;
  signalingConnected: boolean;
}>({
  localIp: '127.0.0.1',
  listenPort: 53317,
  wanReflexiveAddr: null,
  signalingConnected: false,
});

export const cloudMyDevices = writable<CloudDeviceNode[]>([]);
export const cloudContacts = writable<CloudContactGroup[]>([]);
export const incomingRequestQueue = writable<IncomingTransferEvent[]>([]);
export const cliQueuedFiles = writable<string[]>([]);
export const cliConvertFiles = writable<string[]>([]);
export const settingsModalOpen = writable<boolean>(false);
export const authModalOpen = writable<boolean>(false);
export type MainTab =
  | 'home'
  | 'transfers'
  | 'chat'
  | 'meeting'
  | 'remote'
  | 'lan'
  | 'devices'
  | 'contacts'
  | 'dashboard'
  | 'clipboard'
  | 'copyeverywhere'
  | 'notes'
  | 'converter'
  | 'downloader'
  | 'webdebugger'
  | 'skills'
  | 'mcplibrary'
  | 'raybot'
  | 'llmbridge'
  | 'whatsappbot'
  | 'devops'
  | 'soundboard'
  | 'voicestudio';

export const activeMainTab = writable<MainTab>('transfers');
export const stopRayBotVoice = writable<(() => void) | null>(null);
export const activeChatPeerId = writable<string | null>(null);
export const myRankExp = writable<number>(0);
export const isDraggingFiles = writable<boolean>(false);
export const cpeDroppedFiles = writable<string[]>([]);
