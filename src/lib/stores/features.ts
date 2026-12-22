import { writable, derived } from 'svelte/store';
import type { MainTab } from './state';

export type FeatureCategory = 'core' | 'productivity' | 'ai' | 'devtools';

export interface FeatureDefinition {
  id: MainTab;
  label: string;
  description: string;
  category: FeatureCategory;
  categoryLabel: string;
  section: 'primary' | 'more';
}

export const RAYDROP_FEATURES: FeatureDefinition[] = [
  {
    id: 'transfers',
    label: 'File Transfers',
    description: 'High-speed P2P, HTTP accelerator & Magnet torrent transfers',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'chat',
    label: 'Messages',
    description: 'Encrypted P2P & group chat with media sharing',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'lan',
    label: 'Network & Contacts',
    description: 'LAN radar, trusted devices & cloud contacts',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'remote',
    label: 'Remote Desktop',
    description: 'Unattended PC control, virtual display & tablet extend',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'meeting',
    label: 'Online Meeting',
    description: 'P2P voice & video conference rooms with screen sharing',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'dashboard',
    label: 'Dashboard',
    description: 'System monitor, network analytics & transfer stats',
    category: 'core',
    categoryLabel: 'Core P2P & Sharing',
    section: 'primary',
  },
  {
    id: 'clipboard',
    label: 'Copy History',
    description: 'Win+V clipboard history, snipping editor & device share',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'copyeverywhere',
    label: 'Copy Paste Everywhere',
    description: 'Cross-device synced workspace for text, rich notes & files',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'notes',
    label: 'Notes & Lists',
    description: 'Keep-style rich notes, checklists & quick memos',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'converter',
    label: 'File Converter',
    description: 'Image Studio, DOCX/PDF, Video/Audio & Mobile Icon Pack',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'downloader',
    label: 'Media Downloader',
    description: 'Download Image, GIF, Video & MP3 from IG, Pinterest, FB, TikTok, X & YouTube + Gallery',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'soundboard',
    label: 'Soundboard',
    description: 'Instant audio clips & voice effects for meetings',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'voicestudio',
    label: 'AI Voice Studio',
    description: 'ElevenLabs-style TTS, Voice Design prompt, Dubbing, SRT & TTS API',
    category: 'productivity',
    categoryLabel: 'Productivity & Media',
    section: 'more',
  },
  {
    id: 'raybot',
    label: 'RayBot AI Chat',
    description: 'Built-in AI assistant & coding agent with MCP & Skills',
    category: 'ai',
    categoryLabel: 'AI, Agents & Bots',
    section: 'primary',
  },
  {
    id: 'skills',
    label: 'AI Skills Library',
    description: 'Manage & sync skills across 15+ coding agents & RayBot',
    category: 'ai',
    categoryLabel: 'AI, Agents & Bots',
    section: 'more',
  },
  {
    id: 'mcplibrary',
    label: 'MCP Library',
    description: 'Configure & install MCP servers to Desktop/CLI agents',
    category: 'ai',
    categoryLabel: 'AI, Agents & Bots',
    section: 'more',
  },
  {
    id: 'llmbridge',
    label: 'LLM Bridge',
    description: 'Local OpenAI/Anthropic API proxy for CLI coding tools',
    category: 'ai',
    categoryLabel: 'AI, Agents & Bots',
    section: 'more',
  },
  {
    id: 'whatsappbot',
    label: 'WhatsApp Bot',
    description: 'Connect RayBot AI & MCP workflows to WhatsApp',
    category: 'ai',
    categoryLabel: 'AI, Agents & Bots',
    section: 'more',
  },
  {
    id: 'devops',
    label: 'DevOps (SSH • DB • Uptime)',
    description: 'SSH terminal, database explorer & uptime monitor',
    category: 'devtools',
    categoryLabel: 'Developer Tools',
    section: 'more',
  },
  {
    id: 'webdebugger',
    label: 'Web Debugger',
    description: 'HTTP/API request tester & response inspector',
    category: 'devtools',
    categoryLabel: 'Developer Tools',
    section: 'more',
  },
];

export const ALL_FEATURE_IDS: MainTab[] = RAYDROP_FEATURES.map((f) => f.id);

export const FEATURE_PRESETS: { id: string; name: string; subtitle: string; features: MainTab[] }[] = [
  {
    id: 'essential',
    name: 'Ringan / Essential',
    subtitle: 'Transfer, Chat, Contacts & Clipboard',
    features: ['transfers', 'chat', 'lan', 'clipboard', 'copyeverywhere'],
  },
  {
    id: 'ai_dev',
    name: 'AI & Developer',
    subtitle: 'Transfer, RayBot, Skills, MCP, LLM Bridge, Voice Studio & DevOps',
    features: ['transfers', 'lan', 'raybot', 'skills', 'mcplibrary', 'llmbridge', 'voicestudio', 'devops', 'webdebugger', 'clipboard'],
  },
  {
    id: 'remote_work',
    name: 'Remote & Meeting',
    subtitle: 'Transfer, Remote Desktop, Meeting, Chat & Notes',
    features: ['transfers', 'chat', 'lan', 'remote', 'meeting', 'clipboard', 'notes'],
  },
  {
    id: 'soundboard_voice',
    name: 'Soundboard & Voice',
    subtitle: 'Soundboard, Voice Changer, AI Voices & Voice Studio',
    features: ['soundboard', 'voicestudio'],
  },
  {
    id: 'full',
    name: 'Semua Fitur',
    subtitle: 'Aktifkan seluruh 19 modul Raydrop',
    features: [...ALL_FEATURE_IDS],
  },
];

const STORAGE_FEATURES_KEY = 'raydrop_enabled_features_v1';
const STORAGE_CONFIGURED_KEY = 'raydrop_features_configured_v1';

function loadInitialConfigured(): boolean {
  if (typeof localStorage === 'undefined') return true;
  try {
    return localStorage.getItem(STORAGE_CONFIGURED_KEY) === '1';
  } catch {
    return true;
  }
}

function loadInitialEnabledFeatures(): MainTab[] {
  if (typeof localStorage === 'undefined') return [...ALL_FEATURE_IDS];
  try {
    const raw = localStorage.getItem(STORAGE_FEATURES_KEY);
    if (!raw) return [...ALL_FEATURE_IDS];
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      const validSet = new Set(ALL_FEATURE_IDS);
      const filtered = parsed.filter((id): id is MainTab => validSet.has(id as MainTab));
      if (filtered.length > 0) return filtered;
    }
  } catch {}
  return [...ALL_FEATURE_IDS];
}

export const featuresConfigured = writable<boolean>(loadInitialConfigured());
export const enabledFeatures = writable<MainTab[]>(loadInitialEnabledFeatures());
export const enabledFeaturesSet = derived(enabledFeatures, ($list) => new Set<MainTab>($list));
export const featurePickerOpen = writable<boolean>(!loadInitialConfigured());

export function isTabEnabled(tab: MainTab, enabledSet: Set<MainTab>): boolean {
  if (tab === 'home') return true;
  if (tab === 'devices' || tab === 'contacts') return enabledSet.has('lan');
  return enabledSet.has(tab);
}

export function saveEnabledFeatures(list: MainTab[]) {
  const validSet = new Set(ALL_FEATURE_IDS);
  const cleaned = Array.from(new Set(list.filter((id) => validSet.has(id))));
  const finalList: MainTab[] = cleaned.length > 0 ? cleaned : ['transfers'];

  enabledFeatures.set(finalList);
  featuresConfigured.set(true);
  featurePickerOpen.set(false);

  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(STORAGE_FEATURES_KEY, JSON.stringify(finalList));
      localStorage.setItem(STORAGE_CONFIGURED_KEY, '1');
    } catch {}
  }
}
