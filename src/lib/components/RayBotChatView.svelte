<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { marked } from "marked";
  import { raydropApi, type AiMcpConfig } from "../utils/tauri-ipc";
  import { cloudMyDevices, appSettings, stopRayBotVoice } from "../stores/state";
  import { isInMeeting } from "../stores/meeting";
  import VoiceRecorderBar from "./VoiceRecorderBar.svelte";
  import {
    createInitialVoiceLevels,
    startVoiceMeter,
    type VoiceMeterHandle,
  } from "../utils/voice-meter";
  import {
    Bot,
    Laptop,
    Plus,
    Send,
    Paperclip,
    Image as ImageIcon,
    Mic,
    Square,
    Trash2,
    Edit3,
    Check,
    Copy,
    X,
    Loader2,
    Search,
    Music,
    Sparkles,
    FileText,
    MessageSquare,
    FolderOpen,
    RefreshCw,
    FolderGit2,
    ChevronDown,
    Volume2,
    VolumeX,
    Radio,
  } from "lucide-svelte";

  interface RaybotAttachment {
    kind: "image" | "file" | "voice";
    name: string;
    path: string;
    mime: string;
    data_url: string;
    size_bytes: number;
  }

  interface RaybotSession {
    id: string;
    title: string;
    created_at: number;
    updated_at: number;
    last_message: string;
  }

  interface RaybotUsageSummary {
    model: string;
    prompt_tokens: number;
    completion_tokens: number;
    total_tokens: number;
    cached_tokens: number;
    cost_usd: number;
    cost_idr: number;
  }

  interface RaybotAgentStep {
    step: number;
    tool_name: string;
    status: string;
    summary: string;
    diff_preview?: string | null;
  }

  interface RaybotMessage {
    id: string;
    session_id: string;
    role: "user" | "assistant";
    content: string;
    attachments: RaybotAttachment[];
    created_at: number;
    usage_summary?: RaybotUsageSummary | null;
    agent_steps?: RaybotAgentStep[];
  }

  interface RaybotSendResult {
    user_message: RaybotMessage;
    assistant_message: RaybotMessage;
    session: RaybotSession;
    usage_summary?: RaybotUsageSummary | null;
    agent_steps?: RaybotAgentStep[];
  }

  interface ProjectEntry {
    name: string;
    path: string;
    tech_stack: string;
    summary: string;
    pending_tasks: string[];
    is_active: boolean;
    updated_at: number;
  }

  interface ProjectsOverview {
    root_dir: string;
    active_project: string | null;
    projects: ProjectEntry[];
    relations: Array<{
      source_project: string;
      target_project: string;
      relation_type: string;
      description: string;
    }>;
  }

  let projectsOverview: ProjectsOverview | null = null;
  let scanningProjects = false;

  async function loadProjectsOverview() {
    scanningProjects = true;
    try {
      if (targetDeviceId) {
        projectsOverview = await invoke<ProjectsOverview>("raybot_remote_get_projects_overview", {
          targetDeviceId,
        });
      } else {
        projectsOverview = await invoke<ProjectsOverview>("raybot_get_projects_overview");
      }
    } catch (e) {
      console.error("Failed to load projects overview:", e);
      if (targetDeviceId) {
        projectsOverview = null;
      }
    } finally {
      scanningProjects = false;
    }
  }

  async function pickProjectsRoot() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        defaultPath: projectsOverview?.root_dir || undefined,
      });
      if (typeof selected === "string" && selected.trim()) {
        scanningProjects = true;
        projectsOverview = await invoke<ProjectsOverview>("raybot_set_projects_root", {
          rootDir: selected,
        });
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      scanningProjects = false;
    }
  }

  async function scanProjects() {
    scanningProjects = true;
    try {
      if (targetDeviceId) {
        projectsOverview = await invoke<ProjectsOverview>("raybot_remote_get_projects_overview", {
          targetDeviceId,
        });
      } else {
        projectsOverview = await invoke<ProjectsOverview>("raybot_scan_projects");
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      scanningProjects = false;
    }
  }

  async function selectActiveProject(name: string) {
    if (!name) return;
    try {
      if (targetDeviceId) {
        projectsOverview = await invoke<ProjectsOverview>("raybot_remote_select_project", {
          targetDeviceId,
          name,
        });
      } else {
        projectsOverview = await invoke<ProjectsOverview>("raybot_select_project", { name });
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function handleProjectSelectChange(e: Event) {
    const target = e.currentTarget as HTMLSelectElement | null;
    if (target?.value) {
      void selectActiveProject(target.value);
    }
  }

  let sessions: RaybotSession[] = [];
  let activeSessionId: string | null = null;
  let messages: RaybotMessage[] = [];
  let searchQuery = "";
  let loadingSessions = true;
  let loadingMessages = false;
  let copiedMessageId: string | null = null;

  async function copyMessageBubble(msg: RaybotMessage) {
    if (!msg.content) return;
    try {
      await raydropApi.writeSystemClipboard(msg.content);
    } catch {
      try {
        await navigator.clipboard.writeText(msg.content);
      } catch (err) {
        console.warn("Failed to copy message:", err);
        return;
      }
    }
    copiedMessageId = msg.id;
    setTimeout(() => {
      if (copiedMessageId === msg.id) copiedMessageId = null;
    }, 1800);
  }
  let sending = false;
  let errorMsg = "";

  let personaName = "RayBot";
  let personaAvatar = "";
  let personaModel = "";
  const PERSONA_GENDER_KEY = "raydrop_persona_gender_v1";
  let personaGender: "female" | "male" | "neutral" =
    (typeof localStorage !== "undefined" &&
      (localStorage.getItem(PERSONA_GENDER_KEY) as "female" | "male" | "neutral")) ||
    "neutral";
  let targetDeviceId = "";
  let lastLoadedDeviceId: string | null = null;
  $: if (targetDeviceId !== lastLoadedDeviceId) {
    lastLoadedDeviceId = targetDeviceId;
    void loadProjectsOverview();
  }

  const CHAT_PROVIDER_PRESETS: Record<string, { label: string; baseUrl: string; defaultModel: string }> = {
    openai: { label: "OpenAI", baseUrl: "https://api.openai.com/v1", defaultModel: "gpt-4o-mini" },
    gemini: { label: "Google Gemini", baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai", defaultModel: "gemini-2.5-flash" },
    anthropic: { label: "Anthropic", baseUrl: "https://api.anthropic.com", defaultModel: "claude-sonnet-4-5" },
    deepseek: { label: "DeepSeek", baseUrl: "https://api.deepseek.com/v1", defaultModel: "deepseek-chat" },
    groq: { label: "Groq", baseUrl: "https://api.groq.com/openai/v1", defaultModel: "llama-3.3-70b-versatile" },
    openrouter: { label: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1", defaultModel: "openai/gpt-4o-mini" },
    ollama: { label: "Ollama", baseUrl: "http://127.0.0.1:11434/v1", defaultModel: "qwen2.5:7b" },
    lmstudio: { label: "LM Studio", baseUrl: "http://127.0.0.1:1234/v1", defaultModel: "local-model" },
    custom: { label: "Custom", baseUrl: "", defaultModel: "" },
  };

  let aiConfig: AiMcpConfig | null = null;
  interface CodexModelDetails {
    model: string;
    displayName: string;
    isDefault: boolean;
    defaultReasoningEffort: string;
    supportedReasoningEfforts: { reasoningEffort: string }[];
  }
  let localBridges: Array<{
    id: string;
    name: string;
    port: number;
    api_key: string;
    default_model: string;
    available_models?: string[];
    model_details?: CodexModelDetails[];
    running: boolean;
  }> = [];
  let peerProxies: Array<{
    id: string;
    peer_alias: string;
    provider_id: string;
    local_port: number;
    remote_api_key: string;
  }> = [];
  let localAiServices: Array<{
    id: string;
    name: string;
    base_url: string;
    api_key: string;
    running: boolean;
    models: string[];
  }> = [];
  let chatAvailableModels: string[] = [];
  let chatCodexModels: CodexModelDetails[] = [];
  let chatModelError = "";
  $: selectedCodexModel = chatCodexModels.find((model) => model.model === aiConfig?.llm_model);
  let fetchingChatModels = false;
  let showModelPicker = false;

  async function loadChatLlmOptions() {
    const [bRes, pRes, lRes] = await Promise.allSettled([
      invoke<typeof localBridges>("get_llm_bridge_status"),
      invoke<typeof peerProxies>("get_peer_llm_proxies"),
      invoke<typeof localAiServices>("detect_local_ai_services"),
    ]);
    if (bRes.status === "fulfilled") localBridges = bRes.value;
    if (pRes.status === "fulfilled") peerProxies = pRes.value;
    if (lRes.status === "fulfilled") localAiServices = lRes.value;
  }

  async function fetchChatModelsForProvider(providerKey: string, refreshCli = false) {
    fetchingChatModels = true;
    chatModelError = "";
    chatCodexModels = [];
    try {
      if (providerKey.startsWith("bridge:")) {
        const bid = providerKey.slice(7);
        let found = localBridges.find((b) => b.id === bid);
        if (refreshCli || !found?.available_models?.length) {
          try {
            localBridges = await invoke<typeof localBridges>("refresh_llm_bridge_models", {
              providerId: bid,
            });
            found = localBridges.find((b) => b.id === bid);
          } catch (error) {
            if (bid === "codex") chatModelError = String(error);
          }
        }
        const list = [...(found?.available_models || [])];
        if (bid !== "codex" && found?.default_model && !list.includes(found.default_model)) {
          list.unshift(found.default_model);
        }
        chatCodexModels = found?.model_details ?? [];
        chatAvailableModels = list;
        if (bid === "codex" && found?.default_model && list.length && aiConfig?.llm_provider === providerKey
            && !list.includes(aiConfig.llm_model)) {
          await saveQuickAiConfig({ ...aiConfig, llm_model: found.default_model, llm_reasoning_effort: undefined });
        }
        return;
      }
      const svc = localAiServices.find((s) => s.running && s.id === providerKey);
      if (svc?.models?.length && !refreshCli) {
        chatAvailableModels = [...svc.models];
        return;
      }
      const baseUrl = (aiConfig?.llm_base_url || "").trim().replace(/\/+$/, "");
      if (baseUrl && (providerKey.startsWith("peer:") || svc || baseUrl.includes("127.0.0.1") || baseUrl.includes("localhost"))) {
        try {
          const resp = await fetch(`${baseUrl}/models`, {
            headers: aiConfig?.llm_api_key ? { Authorization: `Bearer ${aiConfig.llm_api_key}` } : {},
          });
          if (resp.ok) {
            const json = await resp.json();
            const ids: string[] = Array.isArray(json?.data)
              ? json.data.map((m: any) => String(m?.id || "")).filter(Boolean)
              : [];
            if (ids.length > 0) {
              chatAvailableModels = ids;
              chatCodexModels = json.data.flatMap((entry: { codex?: CodexModelDetails }) =>
                entry.codex ? [entry.codex] : [],
              );
              return;
            }
          }
        } catch (_) {}
      }
      const preset = CHAT_PROVIDER_PRESETS[providerKey];
      chatAvailableModels = preset?.defaultModel ? [preset.defaultModel] : [];
    } finally {
      fetchingChatModels = false;
    }
  }

  async function saveQuickAiConfig(nextCfg: AiMcpConfig) {
    aiConfig = nextCfg;
    applyAiConfig(nextCfg);
    try {
      await raydropApi.saveAiMcpConfig(nextCfg);
      window.dispatchEvent(new CustomEvent("raybot-config-updated", { detail: nextCfg }));
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function onChatProviderChange(e: Event) {
    const providerKey = (e.currentTarget as HTMLSelectElement).value;
    if (!aiConfig) {
      aiConfig = await raydropApi.getAiMcpConfig();
    }
    const next: AiMcpConfig = { ...aiConfig, llm_provider: providerKey, llm_reasoning_effort: undefined };
    if (providerKey.startsWith("bridge:")) {
      const bid = providerKey.slice(7);
      const found = localBridges.find((b) => b.id === bid);
      if (found) {
        next.llm_base_url = `http://127.0.0.1:${found.port}/v1`;
        next.llm_api_key = found.api_key;
        next.llm_model = found.default_model;
      }
    } else if (providerKey.startsWith("peer:")) {
      const pid = providerKey.slice(5);
      const found = peerProxies.find((p) => p.id === pid);
      if (found) {
        next.llm_base_url = `http://127.0.0.1:${found.local_port}/v1`;
        next.llm_api_key = found.remote_api_key;
        next.llm_model = found.provider_id;
      }
    } else {
      const svc = localAiServices.find((s) => s.running && s.id === providerKey);
      if (svc) {
        next.llm_base_url = svc.base_url;
        if (svc.api_key) next.llm_api_key = svc.api_key;
        if (svc.models.length > 0) next.llm_model = svc.models[0];
      } else {
        const preset = CHAT_PROVIDER_PRESETS[providerKey];
        if (preset && providerKey !== "custom") {
          next.llm_base_url = preset.baseUrl;
          next.llm_model = preset.defaultModel;
        }
      }
    }
    await fetchChatModelsForProvider(providerKey, false);
    if (chatAvailableModels.length > 0 && !chatAvailableModels.includes(next.llm_model)) {
      next.llm_model = chatCodexModels.find((model) => model.isDefault)?.model ?? chatAvailableModels[0];
    }
    await saveQuickAiConfig(next);
  }

  async function selectChatModel(model: string) {
    if (!model) return;
    if (!aiConfig) {
      aiConfig = await raydropApi.getAiMcpConfig();
    }
    if (!chatCodexModels.length) showModelPicker = false;
    await saveQuickAiConfig({ ...aiConfig, llm_model: model, llm_reasoning_effort: undefined });
  }

  function selectReasoningEffort(event: Event) {
    if (!aiConfig) return;
    const effort = (event.currentTarget as HTMLSelectElement).value;
    void saveQuickAiConfig({ ...aiConfig, llm_reasoning_effort: effort || undefined });
  }

  function applyAiConfig(cfg: Partial<AiMcpConfig> | null | undefined) {
    if (!cfg) return;
    if ("llm_provider" in cfg && "llm_model" in cfg) {
      aiConfig = cfg as AiMcpConfig;
    }
    personaName = (cfg.persona_name || "RayBot").trim() || "RayBot";
    personaAvatar = cfg.persona_avatar || "";
    personaModel = cfg.llm_model || "";
    const g = (cfg.persona_gender || "neutral").toLowerCase();
    personaGender = g === "female" || g === "male" ? g : "neutral";
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(PERSONA_GENDER_KEY, personaGender);
    }
  }

  let codingMode: "auto" | "chat" | "code" = "auto";
  let useArchitect = false;
  let liveAgentSteps: RaybotAgentStep[] = [];
  let liveUsage: RaybotUsageSummary | null = null;
  let pendingApproval: { approval_id: string; tool_name: string; summary: string } | null = null;
  let fileCheckpoints: Record<string, boolean> = {};
  let sendingInCodingMode = false;
  let undoBusy = false;

  async function stopCodingAgent() {
    if (!activeSessionId) return;
    await invoke("raybot_stop_agent", { sessionId: activeSessionId }).catch(() => {});
    pendingApproval = null;
  }

  async function resolveApproval(approved: boolean) {
    if (!pendingApproval) return;
    const id = pendingApproval.approval_id;
    pendingApproval = null;
    await invoke("raybot_resolve_approval", { approvalId: id, approved }).catch(() => {});
  }

  async function undoFileEdits() {
    if (!activeSessionId || undoBusy || sending) return;
    const sessionId = activeSessionId;
    undoBusy = true;
    try {
      const msg = await invoke<string>("raybot_undo_checkpoint", { sessionId });
      fileCheckpoints = { ...fileCheckpoints, [sessionId]: false };
      if (activeSessionId !== sessionId) return;
      errorMsg = "";
      messages = [
        ...messages,
        {
          id: `undo_${Date.now()}`,
          session_id: activeSessionId,
          role: "assistant",
          content: `Rollback complete: ${msg}`,
          attachments: [],
          created_at: Math.floor(Date.now() / 1000),
        },
      ];
    } catch (e) {
      errorMsg = String(e);
    } finally {
      undoBusy = false;
    }
  }

  let inputText = "";
  let chatTextareaEl: HTMLTextAreaElement | null = null;
  function autoResizeTextarea() {
    if (!chatTextareaEl) return;
    chatTextareaEl.style.height = "auto";
    const maxH = 112;
    chatTextareaEl.style.height = `${Math.min(chatTextareaEl.scrollHeight, maxH)}px`;
  }
  let pendingAttachments: RaybotAttachment[] = [];
  $: effectiveCodingProvider = useArchitect && aiConfig?.architect_model
    ? aiConfig.architect_provider || aiConfig.llm_provider
    : aiConfig?.llm_provider;
  $: codingModeBlockReason = targetDeviceId && targetDeviceId !== $appSettings.device_id
    ? "Coding Mode tersedia di perangkat ini saja."
    : effectiveCodingProvider === "anthropic" || aiConfig?.llm_prompt_tool_mode
      ? "Coding Mode memerlukan provider OpenAI-compatible dengan tool calling."
      : pendingAttachments.some((attachment) => attachment.kind === "image")
        ? "Lepas lampiran gambar atau matikan Coding Mode untuk mengirim pesan ini."
        : "";
  let chatScrollEl: HTMLDivElement | null = null;
  let lightboxImage: string | null = null;

  // Rename state
  let renamingId: string | null = null;
  let renameValue = "";

  // Voice recording state
  let recording = false;
  let recordingPaused = false;
  let sendingVoice = false;
  let mediaRecorder: MediaRecorder | null = null;
  let voiceStream: MediaStream | null = null;
  let voiceChunks: Blob[] = [];
  let speechRec: any = null;
  let recordSecs = 0;
  let recordTimer: any = null;
  let voiceLevels: number[] = createInitialVoiceLevels();
  let voiceMeter: VoiceMeterHandle | null = null;

  // "Hey <Persona>" hands-free wake-word assistant state + Setup Voice verification
  const HEY_RAY_STORAGE_KEY = "raydrop_hey_ray_enabled_v1";
  const HEY_RAY_TTS_KEY = "raydrop_hey_ray_tts_v1";
  const HEY_RAY_TTS_RATE_KEY = "raydrop_hey_ray_tts_rate_v1";
  const speechRates = [1, 1.25, 1.5, 1.75, 2];
  const savedSpeechRate = typeof localStorage === "undefined" ? 0 : Number(localStorage.getItem(HEY_RAY_TTS_RATE_KEY));
  let speechRate = speechRates.includes(savedSpeechRate) ? savedSpeechRate : 1.25;
  const WAKE_TRIGGER_KEY = "raydrop_wake_trigger_name_v1";
  const WAKE_VERIFIED_FOR_KEY = "raydrop_wake_verified_for_v1";
  const WAKE_SILENCE_MS_KEY = "raydrop_wake_silence_ms_v1";
  const RAYBOT_AI_VOICE_ENABLED_KEY = "raydrop_raybot_ai_voice_enabled_v1";
  const RAYBOT_AI_VOICE_MODEL_KEY = "raydrop_raybot_ai_voice_model_v1";
  const RAYBOT_AI_VOICE_PITCH_KEY = "raydrop_raybot_ai_voice_pitch_v1";

  interface RaybotAiModelItem {
    id: string;
    name: string;
    category: string;
    format: string;
    installed: boolean;
  }
  let raybotAiVoiceEnabled =
    typeof localStorage !== "undefined" && localStorage.getItem(RAYBOT_AI_VOICE_ENABLED_KEY) === "true";
  let raybotAiVoiceModelId =
    (typeof localStorage !== "undefined" && localStorage.getItem(RAYBOT_AI_VOICE_MODEL_KEY)) || "";
  let raybotAiVoicePitch = Number(
    (typeof localStorage !== "undefined" && localStorage.getItem(RAYBOT_AI_VOICE_PITCH_KEY)) ?? "0",
  ) || 0;
  let raybotAiModels: RaybotAiModelItem[] = [];
  let raybotAiRuntimeReady = false;
  let raybotAiWarming = false;
  let raybotAiReady = false;
  let raybotAiError = "";

  async function loadRaybotAiModels() {
    try {
      const st = await invoke<{ runtime_installed: boolean; models: RaybotAiModelItem[] }>("ai_voice_get_status");
      raybotAiRuntimeReady = !!st?.runtime_installed;
      raybotAiModels = (st?.models || []).filter((m) => m.format === "pth" && m.installed);
      if (!raybotAiVoiceModelId && raybotAiModels.length > 0) {
        const preferred =
          raybotAiModels.find((m) => (personaGender === "male" ? m.category === "male" : m.category === "female")) ||
          raybotAiModels[0];
        raybotAiVoiceModelId = preferred.id;
        if (typeof localStorage !== "undefined") {
          localStorage.setItem(RAYBOT_AI_VOICE_MODEL_KEY, raybotAiVoiceModelId);
        }
      }
    } catch {}
  }

  function replayMessageVoice(msg: RaybotMessage) {
    if (!msg?.content) return;
    if (speakingMessageId === msg.id && $stopRayBotVoice) {
      $stopRayBotVoice();
      speakingMessageId = null;
      return;
    }
    speakingMessageId = msg.id;
    void speakWakeReply(msg.content, true);
  }

  async function syncRaybotAiWorker() {
    if (!raybotAiVoiceEnabled || !heyRayTtsEnabled) {
      raybotAiReady = false;
      raybotAiWarming = false;
      await invoke("ai_voice_tts_stop").catch(() => {});
      return;
    }
    if (!raybotAiModels.length) {
      await loadRaybotAiModels();
    }
    if (!raybotAiVoiceModelId) {
      raybotAiError = "Belum ada model AI (.pth) terinstall di Soundboard -> AI Voices.";
      raybotAiReady = false;
      return;
    }
    raybotAiWarming = true;
    raybotAiError = "";
    try {
      await invoke<string>("ai_voice_tts_warmup", { modelId: raybotAiVoiceModelId });
      raybotAiReady = true;
    } catch (e: any) {
      raybotAiReady = false;
      raybotAiError = String(e);
    } finally {
      raybotAiWarming = false;
    }
  }

  function toggleRaybotAiVoice() {
    raybotAiVoiceEnabled = !raybotAiVoiceEnabled;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(RAYBOT_AI_VOICE_ENABLED_KEY, String(raybotAiVoiceEnabled));
    }
    void syncRaybotAiWorker();
  }

  function handleRaybotAiModelChange(evOrId: Event | string) {
    const newId =
      typeof evOrId === "string"
        ? evOrId
        : (evOrId.currentTarget as HTMLSelectElement)?.value || "";
    raybotAiVoiceModelId = newId;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(RAYBOT_AI_VOICE_MODEL_KEY, newId);
    }
    const picked = raybotAiModels.find((m) => m.id === newId);
    if (picked) {
      // Base Indonesian TTS is female-sounding; auto-suggest pitch when targeting male model
      raybotAiVoicePitch = picked.category === "male" ? -5 : 0;
      if (typeof localStorage !== "undefined") {
        localStorage.setItem(RAYBOT_AI_VOICE_PITCH_KEY, String(raybotAiVoicePitch));
      }
    }
    if (raybotAiVoiceEnabled) {
      void syncRaybotAiWorker();
    }
  }

  let heyRayEnabled =
    typeof localStorage !== "undefined" && localStorage.getItem(HEY_RAY_STORAGE_KEY) === "true";
  let heyRayTtsEnabled =
    typeof localStorage === "undefined" || localStorage.getItem(HEY_RAY_TTS_KEY) !== "false";
  let customWakeTrigger =
    (typeof localStorage !== "undefined" && localStorage.getItem(WAKE_TRIGGER_KEY)) || "";
  let verifiedWakeFor =
    (typeof localStorage !== "undefined" && localStorage.getItem(WAKE_VERIFIED_FOR_KEY)) || "";
  let wakeSilenceMs = Number(
    (typeof localStorage !== "undefined" && localStorage.getItem(WAKE_SILENCE_MS_KEY)) || "2500",
  ) || 2500;

  function endsWithIncompleteThought(txt: string): boolean {
    const clean = txt.trim().toLowerCase();
    if (!clean) return false;
    return /(?:^|\s)(?:hmm+|eh+|em+|anu|terus|lalu|dan|atau|di|ke|dari|yang|untuk|kalau|kalo|tapi|soalnya|karena|with|and|or|to|for|in|on|at)$|\.\.\.$/.test(
      clean,
    );
  }

  $: defaultPersonaTrigger =
    personaName.trim().toLowerCase() === "raybot" ? "Ray" : personaName.trim() || "Ray";
  $: activeWakeTrigger = (customWakeTrigger.trim() || defaultPersonaTrigger).trim();
  $: primaryWakeDisplay = activeWakeTrigger.split(",")[0].trim() || defaultPersonaTrigger;
  $: isWakeVerifiedForCurrent =
    verifiedWakeFor.trim().toLowerCase() === activeWakeTrigger.toLowerCase();

  let isVoiceSetupOpen = false;
  let setupTriggerInput = "";
  let setupListening = false;
  let setupMatched = false;
  let setupLastHeard = "";
  let setupError = "";
  let setupSamples: string[] = [];
  let setupVoiceLevels: number[] = new Array(24).fill(4);
  const MIN_ENROLL_SAMPLES = 3;
  const MAX_ENROLL_SAMPLES = 5;

  let heyRayMode: "webspeech" | "whisper" = "webspeech";
  let heyRayStatus: "off" | "standby" | "armed" | "processing" | "speaking" | "paused_meeting" = "off";
  let heyRayLastHeard = "";
  let heyRayInterim = "";
  let wakeArmedUntil = 0;
  let wakeArmTimer: any = null;
  let wakeRec: any = null;
  let wakeRestartTimer: any = null;
  let wakeFlushTimer: any = null;
  let wakeBufferedFinal = "";
  let wakeVadStream: MediaStream | null = null;
  let wakeAudioCtx: AudioContext | null = null;
  let wakeVadTimer: any = null;
  let wakeVadRecorder: MediaRecorder | null = null;
  let wakeVadChunks: Blob[] = [];
  let wakeSpeakingNow = false;
  let wakeBusy = false;

  function escapeRegex(s: string): string {
    return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function normalizePhonetic(raw: string): string {
    return raw
      .toLowerCase()
      .replace(/[^a-z0-9\s]/g, "")
      .replace(/ph/g, "f")
      .replace(/ey/g, "ei")
      .replace(/ay/g, "ai")
      .replace(/ou/g, "o")
      .replace(/oo/g, "u")
      .replace(/y/g, "i")
      .replace(/c/g, "k")
      .replace(/(.)\1+/g, "$1")
      .trim();
  }

  function levenshteinDist(a: string, b: string): number {
    if (a === b) return 0;
    const al = a.length;
    const bl = b.length;
    if (al === 0) return bl;
    if (bl === 0) return al;
    const dp: number[] = Array.from({ length: bl + 1 }, (_, j) => j);
    for (let i = 1; i <= al; i++) {
      let prev = dp[0];
      dp[0] = i;
      for (let j = 1; j <= bl; j++) {
        const tmp = dp[j];
        const cost = a[i - 1] === b[j - 1] ? 0 : 1;
        dp[j] = Math.min(dp[j] + 1, dp[j - 1] + 1, prev + cost);
        prev = tmp;
      }
    }
    return dp[bl];
  }

  function expandWakeTriggers(triggerRaw: string): string[] {
    const tokens = triggerRaw
      .split(",")
      .map((t) => t.trim().toLowerCase().replace(/^[.,!?;:\s]+|[.,!?;:\s]+$/g, ""))
      .filter(Boolean);
    const expanded = new Set<string>();
    for (const tok of tokens) {
      expanded.add(tok);
      if (["ray", "raybot"].includes(tok)) {
        for (const a of ["ray", "rei", "rey", "rai", "re", "raybot", "raibot"]) {
          expanded.add(a);
        }
      }
    }
    if (expanded.size === 0) expanded.add("ray");
    return Array.from(expanded);
  }

  function matchWakePhrase(cleanTranscript: string, triggerRaw: string): { matched: boolean; command: string } {
    const clean = cleanTranscript.trim();
    if (!clean) return { matched: false, command: "" };

    const triggers = expandWakeTriggers(triggerRaw);
    const greetingPattern = "(?:hey|hei|hai|he|ok|oke|yo)";

    // 1. Exact greeting + trigger anywhere
    const alts = triggers.map((t) => escapeRegex(t).replace(/\s+/g, "\\s+")).join("|");
    const exactRegex = new RegExp(`(?:^|\\b)${greetingPattern}\\s*,?\\s*(?:${alts})\\b[\\s,.:;!?-]*(.*)$`, "i");
    const exactMatch = clean.match(exactRegex);
    if (exactMatch) {
      return { matched: true, command: (exactMatch[1] || "").trim() };
    }

    // 2. Learned alias or merged word at start of utterance (e.g. "Dirimu...", "Hai Rimu...")
    const words = clean.split(/\s+/);
    const cleanNoPunct = clean.toLowerCase().replace(/^[.,!?;:\s]+/, "");
    // Sort longest first so multi-word learned aliases match before single-word
    const sortedTriggers = [...triggers].sort((a, b) => b.length - a.length);
    for (const trig of sortedTriggers) {
      const trigEsc = escapeRegex(trig).replace(/\s+/g, "\\s+");
      const startRe = new RegExp(`^${trigEsc}(?:$|[\\s,.:;!?-]+(.*)$)`, "i");
      const sm = cleanNoPunct.match(startRe);
      if (sm) {
        return { matched: true, command: (sm[1] || "").trim() };
      }
    }

    // 3. Phonetic / Fuzzy match on greeting + word OR merged first word (e.g. "dirimu" -> "rimu")
    if (words.length >= 1) {
      const w0Raw = words[0].toLowerCase().replace(/[^a-z0-9]/g, "");
      const w0Norm = normalizePhonetic(w0Raw);

      // 3a. "hey <fuzzy_trigger>"
      if (words.length >= 2 && /^(?:hey|hei|hai|he|ok|oke|yo)$/i.test(w0Raw)) {
        const w1Raw = words[1].toLowerCase().replace(/[^a-z0-9]/g, "");
        const w1Norm = normalizePhonetic(w1Raw);
        for (const trig of sortedTriggers) {
          if (trig.includes(" ")) continue;
          const tNorm = normalizePhonetic(trig);
          const maxDist = tNorm.length <= 4 ? 1 : 2;
          if (levenshteinDist(w1Norm, tNorm) <= maxDist || levenshteinDist(w1Raw, trig) <= maxDist) {
            return { matched: true, command: words.slice(2).join(" ").trim() };
          }
        }
      }

      // 3b. Merged word at start (e.g. "Hey Rimu" -> "Dirimu" / "Harimu" / "Herimu")
      for (const trig of sortedTriggers) {
        if (trig.includes(" ") || trig.length < 3) continue;
        const tNorm = normalizePhonetic(trig);
        if (w0Norm.endsWith(tNorm) && w0Norm.length > tNorm.length && w0Norm.length <= tNorm.length + 3) {
          const prefix = w0Norm.slice(0, w0Norm.length - tNorm.length);
          if (["di", "he", "ha", "hi", "de", "se", "ri"].includes(prefix) || prefix.length <= 2) {
            return { matched: true, command: words.slice(1).join(" ").trim() };
          }
        }
        // Fuzzy match on learned >=4 char trigger at word 0
        if (tNorm.length >= 4 && levenshteinDist(w0Norm, tNorm) <= 1) {
          return { matched: true, command: words.slice(1).join(" ").trim() };
        }
      }
    }

    return { matched: false, command: "" };
  }

  function playWakeChime() {
    try {
      const Ctx = window.AudioContext || (window as any).webkitAudioContext;
      if (!Ctx) return;
      const ctx = new Ctx();
      const now = ctx.currentTime;
      const playTone = (freq: number, start: number, dur: number) => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "sine";
        osc.frequency.setValueAtTime(freq, start);
        gain.gain.setValueAtTime(0.001, start);
        gain.gain.exponentialRampToValueAtTime(0.12, start + 0.02);
        gain.gain.exponentialRampToValueAtTime(0.001, start + dur);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(start);
        osc.stop(start + dur);
      };
      playTone(659.25, now, 0.11);
      playTone(880, now + 0.1, 0.16);
      setTimeout(() => {
        ctx.close().catch(() => {});
      }, 450);
    } catch {}
  }

  function stripMarkdownForSpeech(raw: string): string {
    return raw
      .replace(/```[\s\S]*?```/g, " kode ")
      .replace(/`([^`]+)`/g, "$1")
      .replace(/!\[[^\]]*\]\([^)]+\)/g, "")
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
      .replace(/https?:\/\/\S+/gi, "")
      .replace(
        /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{2300}-\u{23FF}\u{FE00}-\u{FE0F}\u{200D}\u{20E3}]/gu,
        " "
      )
      .replace(/[#>*_~|`•·]+/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 450);
  }

  let activeTtsAudio: HTMLAudioElement | null = null;
  let activeUtterance: SpeechSynthesisUtterance | null = null;
  let ttsTimer: ReturnType<typeof setTimeout> | null = null;
  let ttsGeneration = 0;
  let speakingMessageId: string | null = null;

  function releaseTtsAudio() {
    if (activeTtsAudio) {
      const audio = activeTtsAudio;
      activeTtsAudio = null;
      audio.onended = null;
      audio.onerror = null;
      try {
        audio.pause();
        audio.removeAttribute("src");
        audio.load();
      } catch {}
    }
  }

  function stopAllTtsPlayback() {
    ttsGeneration += 1;
    speakingMessageId = null;
    if (ttsTimer !== null) clearTimeout(ttsTimer);
    ttsTimer = null;
    stopRayBotVoice.set(null);
    if (activeUtterance) {
      activeUtterance.onend = null;
      activeUtterance.onerror = null;
      activeUtterance = null;
      try { window.speechSynthesis.cancel(); } catch {}
    }
    releaseTtsAudio();
  }

  function changeSpeechRate(event: Event) {
    speechRate = Number((event.currentTarget as HTMLSelectElement).value);
    localStorage.setItem(HEY_RAY_TTS_RATE_KEY, String(speechRate));
    if (activeTtsAudio) activeTtsAudio.playbackRate = speechRate;
  }

  function pickIndonesianVoice(gender: "female" | "male" | "neutral"): SpeechSynthesisVoice | null {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return null;
    const voices = window.speechSynthesis.getVoices() || [];
    if (voices.length === 0) return null;

    const idVoices = voices.filter(
      (v) =>
        v.lang.toLowerCase().startsWith("id") ||
        v.name.toLowerCase().includes("indonesia") ||
        v.name.toLowerCase().includes("gadis") ||
        v.name.toLowerCase().includes("ardi") ||
        v.name.toLowerCase().includes("damayanti")
    );
    if (idVoices.length === 0) return null;

    const femaleHints = ["gadis", "damayanti", "siti", "putri", "female", "woman", "google bahasa indonesia"];
    const maleHints = ["ardi", "andika", "male", "man"];

    if (gender === "female") {
      // Never fall back to a male OS voice (e.g. Microsoft Andika) when female is selected
      return (
        idVoices.find(
          (v) =>
            femaleHints.some((h) => v.name.toLowerCase().includes(h)) &&
            !maleHints.some((m) => v.name.toLowerCase().includes(m))
        ) || null
      );
    }
    if (gender === "male") {
      return (
        idVoices.find(
          (v) =>
            maleHints.some((h) => v.name.toLowerCase().includes(h)) &&
            !femaleHints.some((f) => v.name.toLowerCase().includes(f))
        ) || null
      );
    }
    return idVoices[0];
  }

  async function handleSetupGenderChange(e: Event) {
    const val = (e.currentTarget as HTMLSelectElement).value as "female" | "male" | "neutral";
    personaGender = val;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(PERSONA_GENDER_KEY, val);
    }
    if (aiConfig) {
      await saveQuickAiConfig({ ...aiConfig, persona_gender: val });
    }
  }

  async function speakWakeReply(rawText: string, forcePlay = false) {
    if (!heyRayTtsEnabled && !forcePlay) return;
    const clean = stripMarkdownForSpeech(rawText);
    if (!clean) {
      speakingMessageId = null;
      return;
    }

    const activeMsgId = forcePlay ? speakingMessageId : null;
    stopAllTtsPlayback();
    speakingMessageId = activeMsgId;
    const generation = ttsGeneration;
    heyRayStatus = "speaking";

    const finishSpeaking = (armFollowUp: boolean) => {
      if (generation !== ttsGeneration) return;
      stopAllTtsPlayback();
      if (!heyRayEnabled) {
        heyRayStatus = "off";
      } else if ($isInMeeting) {
        heyRayStatus = "paused_meeting";
      } else if (armFollowUp) {
        wakeArmedUntil = Date.now() + 8_000;
        heyRayStatus = "armed";
        if (wakeArmTimer) clearTimeout(wakeArmTimer);
        wakeArmTimer = setTimeout(() => {
          if (heyRayEnabled && heyRayStatus === "armed") {
            heyRayStatus = "standby";
          }
        }, 8_000);
      } else {
        heyRayStatus = Date.now() < wakeArmedUntil ? "armed" : "standby";
      }
    };
    stopRayBotVoice.set(() => finishSpeaking(false));
    ttsTimer = setTimeout(() => finishSpeaking(false), 90_000);

    const idVoice = pickIndonesianVoice(personaGender);
    if (raybotAiVoiceEnabled && raybotAiVoiceModelId) {
      try {
        const rawTtsUrl = await invoke<string>("tts_speak_indonesian", { text: clean });
        if (generation !== ttsGeneration) return;
        const convertedUrl = await invoke<string>("ai_voice_tts_convert", {
          audioDataUrl: rawTtsUrl,
          modelId: raybotAiVoiceModelId,
          pitchShift: raybotAiVoicePitch,
        });
        if (generation !== ttsGeneration) return;
        raybotAiReady = true;
        const audio = new Audio(convertedUrl);
        activeTtsAudio = audio;
        audio.playbackRate = speechRate;
        audio.onended = () => finishSpeaking(true);
        await audio.play();
        if (generation === ttsGeneration) audio.onerror = () => finishSpeaking(false);
        return;
      } catch (err) {
        if (generation !== ttsGeneration) return;
        releaseTtsAudio();
        raybotAiError = String(err);
        console.warn("[TTS] AI Voice RVC conversion failed, falling back to standard TTS:", err);
      }
    }

    if (!idVoice) {
      try {
        const audioDataUrl = await invoke<string>("tts_speak_indonesian", { text: clean });
        if (generation !== ttsGeneration) return;
        const audio = new Audio(audioDataUrl);
        activeTtsAudio = audio;
        audio.playbackRate = speechRate;
        audio.onended = () => finishSpeaking(true);
        await audio.play();
        if (generation === ttsGeneration) audio.onerror = () => finishSpeaking(false);
        return;
      } catch (err) {
        if (generation !== ttsGeneration) return;
        releaseTtsAudio();
        console.warn("[TTS] Indonesian backend TTS fallback error:", err);
      }
    }

    if (typeof window === "undefined" || !("speechSynthesis" in window)) {
      finishSpeaking(false);
      return;
    }

    try {
      const utter = new SpeechSynthesisUtterance(clean);
      utter.lang = idVoice?.lang || "id-ID";
      utter.rate = speechRate;
      if (idVoice) {
        utter.voice = idVoice;
      }
      utter.pitch = personaGender === "female" ? 1.15 : personaGender === "male" ? 0.86 : 1.0;
      activeUtterance = utter;
      const onUtteranceFinished = (success: boolean) => {
        if (generation !== ttsGeneration) return;
        activeUtterance = null;
        finishSpeaking(success);
      };
      utter.onend = () => onUtteranceFinished(true);
      utter.onerror = () => onUtteranceFinished(false);
      window.speechSynthesis.speak(utter);
    } catch {
      finishSpeaking(false);
    }
  }

  async function handleWakeTranscript(rawTranscript: string) {
    const clean = rawTranscript.trim();
    if (!clean || recording || sending || wakeBusy) return;
    if ($stopRayBotVoice) return;

    if (isVoiceSetupOpen && setupListening) {
      setupLastHeard = clean;
      const samplePhrase = clean
        .replace(/^[.,!?;:\s]+|[.,!?;:\s]+$/g, "")
        .split(/\s+/)
        .slice(0, 3)
        .join(" ")
        .toLowerCase();
      if (samplePhrase && setupSamples.length < MAX_ENROLL_SAMPLES) {
        setupSamples = [...setupSamples, samplePhrase];
        const existing = setupTriggerInput
          .split(",")
          .map((t) => t.trim())
          .filter(Boolean);
        if (!existing.some((t) => t.toLowerCase() === samplePhrase)) {
          setupTriggerInput = [...existing, samplePhrase].join(", ");
        }
        playWakeChime();
        if (setupSamples.length >= MIN_ENROLL_SAMPLES) {
          setupMatched = true;
          setupError = "";
        }
        if (setupSamples.length >= MAX_ENROLL_SAMPLES) {
          setupListening = false;
          stopHeyRayEngine();
        }
      }
      return;
    }

    heyRayLastHeard = clean;
    const wakeMatch = matchWakePhrase(clean, activeWakeTrigger);
    let commandToSend = "";

    if (wakeMatch.matched) {
      const afterWake = wakeMatch.command;
      playWakeChime();
      if (!afterWake) {
        wakeArmedUntil = Date.now() + 10_000;
        heyRayStatus = "armed";
        if (wakeArmTimer) clearTimeout(wakeArmTimer);
        wakeArmTimer = setTimeout(() => {
          if (heyRayEnabled && heyRayStatus === "armed") {
            heyRayStatus = "standby";
          }
        }, 10_000);
        return;
      }
      wakeArmedUntil = 0;
      commandToSend = afterWake;
    } else if (Date.now() < wakeArmedUntil) {
      wakeArmedUntil = 0;
      commandToSend = clean;
    } else {
      return;
    }

    if (!commandToSend) return;
    wakeBusy = true;
    heyRayStatus = "processing";
    try {
      const reply = await sendMessage(commandToSend);
      if (reply && heyRayEnabled && !$isInMeeting) {
        speakWakeReply(reply);
      }
    } finally {
      wakeBusy = false;
      if (heyRayEnabled && !$isInMeeting && heyRayStatus !== "speaking") {
        heyRayStatus = Date.now() < wakeArmedUntil ? "armed" : "standby";
      }
    }
  }

  function stopHeyRayEngine() {
    stopAllTtsPlayback();
    if (wakeRestartTimer) {
      clearTimeout(wakeRestartTimer);
      wakeRestartTimer = null;
    }
    if (wakeFlushTimer) {
      clearTimeout(wakeFlushTimer);
      wakeFlushTimer = null;
    }
    wakeBufferedFinal = "";
    heyRayInterim = "";
    if (wakeArmTimer) {
      clearTimeout(wakeArmTimer);
      wakeArmTimer = null;
    }
    if (wakeRec) {
      try {
        wakeRec.onend = null;
        wakeRec.onerror = null;
        wakeRec.onresult = null;
        wakeRec.stop();
      } catch {}
      wakeRec = null;
    }
    if (wakeVadTimer) {
      clearInterval(wakeVadTimer);
      wakeVadTimer = null;
    }
    if (wakeVadRecorder && wakeVadRecorder.state !== "inactive") {
      try {
        wakeVadRecorder.onstop = null;
        wakeVadRecorder.stop();
      } catch {}
    }
    wakeVadRecorder = null;
    if (wakeAudioCtx) {
      wakeAudioCtx.close().catch(() => {});
      wakeAudioCtx = null;
    }
    if (wakeVadStream) {
      wakeVadStream.getTracks().forEach((t) => t.stop());
      wakeVadStream = null;
    }
    wakeSpeakingNow = false;
    wakeArmedUntil = 0;
    heyRayStatus = "off";
  }

  async function blobToWavBase64(blob: Blob): Promise<string> {
    const arr = await blob.arrayBuffer();
    const Ctx = window.AudioContext || (window as any).webkitAudioContext;
    const tmpCtx = new Ctx();
    try {
      const decoded = await tmpCtx.decodeAudioData(arr);
      const targetRate = 16000;
      const frameCount = Math.max(1, Math.floor(decoded.duration * targetRate));
      const offline = new OfflineAudioContext(1, frameCount, targetRate);
      const src = offline.createBufferSource();
      src.buffer = decoded;
      src.connect(offline.destination);
      src.start(0);
      const rendered = await offline.startRendering();
      const samples = rendered.getChannelData(0);
      const wavBuf = new ArrayBuffer(44 + samples.length * 2);
      const view = new DataView(wavBuf);
      const writeStr = (off: number, s: string) => {
        for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i));
      };
      writeStr(0, "RIFF");
      view.setUint32(4, 36 + samples.length * 2, true);
      writeStr(8, "WAVE");
      writeStr(12, "fmt ");
      view.setUint32(16, 16, true);
      view.setUint16(20, 1, true);
      view.setUint16(22, 1, true);
      view.setUint32(24, targetRate, true);
      view.setUint32(28, targetRate * 2, true);
      view.setUint16(32, 2, true);
      view.setUint16(34, 16, true);
      writeStr(36, "data");
      view.setUint32(40, samples.length * 2, true);
      let offset = 44;
      for (let i = 0; i < samples.length; i++, offset += 2) {
        const s = Math.max(-1, Math.min(1, samples[i]));
        view.setInt16(offset, s < 0 ? s * 0x8000 : s * 0x7fff, true);
      }
      const bytes = new Uint8Array(wavBuf);
      let bin = "";
      for (let i = 0; i < bytes.length; i += 0x8000) {
        bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
      }
      return btoa(bin);
    } finally {
      tmpCtx.close().catch(() => {});
    }
  }

  async function startWhisperVadWakeLoop(forSetup = false) {
    stopHeyRayEngine();
    if (!heyRayEnabled && !forSetup) return;
    heyRayMode = "whisper";
    if (!forSetup) heyRayStatus = "standby";
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      if (!heyRayEnabled && !forSetup) {
        stream.getTracks().forEach((t) => t.stop());
        return;
      }
      wakeVadStream = stream;
      const Ctx = window.AudioContext || (window as any).webkitAudioContext;
      const ctx = new Ctx();
      wakeAudioCtx = ctx;
      const src = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 1024;
      src.connect(analyser);
      const data = new Uint8Array(analyser.fftSize);

      let lastVoiceAt = 0;
      let speechStartedAt = 0;

      const startBurst = () => {
        if (wakeVadRecorder || recording || sending || wakeBusy) return;
        if ($stopRayBotVoice) return;
        wakeVadChunks = [];
        const rec = new MediaRecorder(stream);
        wakeVadRecorder = rec;
        rec.ondataavailable = (ev) => {
          if (ev.data.size > 0) wakeVadChunks.push(ev.data);
        };
        rec.onstop = async () => {
          wakeVadRecorder = null;
          const dur = Date.now() - speechStartedAt;
          const chunks = wakeVadChunks;
          wakeVadChunks = [];
          if ((!heyRayEnabled && !(isVoiceSetupOpen && setupListening)) || chunks.length === 0 || dur < 450) return;
          const blob = new Blob(chunks, { type: rec.mimeType || "audio/webm" });
          try {
            // In normal standby (not armed, not setup), use 0-token local Windows STT first!
            if (!forSetup && heyRayStatus !== "armed") {
              const wavB64 = await blobToWavBase64(blob);
              const triggerList = (setupTriggerInput || activeWakeTrigger || "ray")
                .split(",")
                .map((s) => s.trim())
                .filter(Boolean);
              const localRes = await invoke<{
                matched?: boolean;
                text?: string;
                confidence?: number;
              }>("raybot_local_wake_detect", {
                wavBase64: wavB64,
                triggers: triggerList,
              });
              if (!localRes?.matched) {
                return; // Room chatter / unrelated speech -> 0 API tokens spent
              }
              // Short wake phrase only ("Hey Rimu"): arm immediately with 0 API tokens!
              if (dur < 2200) {
                const primary = triggerList[0] || activeWakeTrigger || "ray";
                await handleWakeTranscript(`hey ${primary}`);
                return;
              }
            }

            const b64: string = await new Promise((resolve) => {
              const reader = new FileReader();
              reader.onloadend = () => resolve(String(reader.result || ""));
              reader.readAsDataURL(blob);
            });
            if (!b64) return;
            const promptHint = setupTriggerInput
              ? `Hey ${setupTriggerInput.split(",")[0].trim()}, ${setupTriggerInput}`
              : `Hey ${activeWakeTrigger}`;
            const transcript = await invoke<string>("raybot_transcribe_audio_base64", {
              audioBase64: b64,
              ext: "webm",
              prompt: promptHint,
            });
            if (transcript && transcript.trim()) {
              await handleWakeTranscript(transcript);
            }
          } catch (e) {
            console.warn("Hey Ray STT error:", e);
          }
        };
        speechStartedAt = Date.now();
        rec.start(200);
      };

      wakeVadTimer = setInterval(() => {
        if (!heyRayEnabled && !(isVoiceSetupOpen && setupListening)) return;
        if (ctx.state === "suspended") {
          ctx.resume().catch(() => {});
        }
        const tracks = stream.getAudioTracks();
        if (tracks.length === 0 || tracks.some((t) => t.readyState === "ended")) {
          const setupMode = isVoiceSetupOpen && setupListening;
          void startWhisperVadWakeLoop(setupMode);
          return;
        }
        analyser.getByteTimeDomainData(data);
        let sum = 0;
        for (let i = 0; i < data.length; i++) {
          const v = (data[i] - 128) / 128;
          sum += v * v;
        }
        const rms = Math.sqrt(sum / data.length);
        if (isVoiceSetupOpen && setupListening) {
          const norm = Math.min(100, Math.max(4, Math.round(rms * 550)));
          setupVoiceLevels = [...setupVoiceLevels.slice(1), norm];
        }
        const now = Date.now();
        const effectiveSilenceMs =
          wakeSilenceMs + (heyRayStatus === "armed" ? 500 : 0);
        if (rms > 0.032) {
          lastVoiceAt = now;
          // Extend armed window while user is actively speaking so they are never cut off
          if (heyRayStatus === "armed" && wakeArmedUntil < now + 5_000) {
            wakeArmedUntil = now + 5_000;
          }
          if (!wakeSpeakingNow) {
            wakeSpeakingNow = true;
            startBurst();
          } else if (wakeVadRecorder && now - speechStartedAt > 45_000) {
            wakeSpeakingNow = false;
            try {
              wakeVadRecorder.stop();
            } catch {}
          }
        } else if (wakeSpeakingNow && now - lastVoiceAt > effectiveSilenceMs) {
          wakeSpeakingNow = false;
          if (wakeVadRecorder && wakeVadRecorder.state !== "inactive") {
            try {
              wakeVadRecorder.stop();
            } catch {}
          }
        }
      }, 100);
    } catch (e) {
      heyRayEnabled = false;
      if (typeof localStorage !== "undefined") localStorage.setItem(HEY_RAY_STORAGE_KEY, "false");
      heyRayStatus = "off";
      errorMsg = `Hey Ray microphone error: ${e}`;
    }
  }

  $: if (heyRayEnabled) {
    if ($isInMeeting) {
      if (heyRayStatus !== "paused_meeting") {
        stopHeyRayEngine();
        heyRayStatus = "paused_meeting";
      }
    } else if (heyRayStatus === "paused_meeting" && !recording && !isVoiceSetupOpen) {
      startHeyRayEngine();
    }
  }

  function startHeyRayEngine(forSetup = false) {
    stopHeyRayEngine();
    if (!heyRayEnabled && !forSetup) return;
    if (!forSetup && $isInMeeting) {
      heyRayStatus = "paused_meeting";
      return;
    }

    const SpeechRecognitionCtor =
      (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;

    if (!SpeechRecognitionCtor) {
      void startWhisperVadWakeLoop(forSetup);
      return;
    }

    heyRayMode = "webspeech";
    if (!forSetup) heyRayStatus = "standby";
    const rec = new SpeechRecognitionCtor();
    rec.continuous = true;
    rec.interimResults = true;
    rec.lang = "id-ID";
    wakeRec = rec;

    rec.onresult = (ev: any) => {
      let interim = "";
      for (let i = ev.resultIndex; i < ev.results.length; i++) {
        const chunk = String(ev.results[i][0]?.transcript || "").trim();
        if (!chunk) continue;
        if (ev.results[i].isFinal) {
          wakeBufferedFinal = wakeBufferedFinal ? `${wakeBufferedFinal} ${chunk}` : chunk;
        } else {
          interim = interim ? `${interim} ${chunk}` : chunk;
        }
      }
      heyRayInterim = interim;
      // Keep extending armed timer while user is speaking
      if (heyRayStatus === "armed" && (interim || wakeBufferedFinal)) {
        wakeArmedUntil = Math.max(wakeArmedUntil, Date.now() + 5_000);
      }
      if (wakeFlushTimer) clearTimeout(wakeFlushTimer);
      if (wakeBufferedFinal) {
        const extraGrace = endsWithIncompleteThought(wakeBufferedFinal) ? 1500 : 0;
        const waitMs = (interim ? wakeSilenceMs : Math.max(1500, wakeSilenceMs - 500)) + extraGrace;
        wakeFlushTimer = setTimeout(() => {
          const toProcess = wakeBufferedFinal.trim();
          wakeBufferedFinal = "";
          heyRayInterim = "";
          if (toProcess) {
            void handleWakeTranscript(toProcess);
          }
        }, waitMs);
      }
    };

    rec.onerror = (ev: any) => {
      const err = String(ev?.error || "");
      if (err === "service-not-allowed" || err === "network" || err === "not-allowed") {
        void startWhisperVadWakeLoop(forSetup);
      }
    };

    rec.onend = () => {
      const keepRunning = (heyRayEnabled || (isVoiceSetupOpen && setupListening)) && heyRayMode === "webspeech";
      if (!keepRunning || (!forSetup && $isInMeeting)) return;
      wakeRestartTimer = setTimeout(() => {
        const stillRunning = (heyRayEnabled || (isVoiceSetupOpen && setupListening)) && heyRayMode === "webspeech";
        if (stillRunning && !recording && (forSetup || !$isInMeeting)) {
          try {
            rec.start();
          } catch {
            if (forSetup) void startWhisperVadWakeLoop(true);
          }
        }
      }, 350);
    };

    try {
      rec.start();
    } catch {
      void startWhisperVadWakeLoop(forSetup);
    }
  }

  function openVoiceSetupModal() {
    setupTriggerInput = activeWakeTrigger;
    setupMatched = false;
    setupLastHeard = "";
    setupError = "";
    setupSamples = [];
    setupListening = false;
    isVoiceSetupOpen = true;
  }

  function closeVoiceSetupModal() {
    setupListening = false;
    isVoiceSetupOpen = false;
    if (heyRayEnabled) {
      startHeyRayEngine();
    } else {
      stopHeyRayEngine();
    }
  }

  function startVoiceSetupTest() {
    const clean = setupTriggerInput.trim();
    if (!clean) {
      setupError = "Masukkan nama panggilan trigger terlebih dahulu.";
      return;
    }
    setupError = "";
    setupLastHeard = "";
    if (setupSamples.length >= MAX_ENROLL_SAMPLES) {
      setupSamples = [];
      setupMatched = false;
    }
    setupListening = true;
    startHeyRayEngine(true);
  }

  function resetVoiceSetupSamples() {
    setupSamples = [];
    setupMatched = false;
    setupLastHeard = "";
    setupTriggerInput = defaultPersonaTrigger;
  }

  function saveAndEnableVerifiedVoice() {
    if (!setupMatched) return;
    const clean = setupTriggerInput.trim() || defaultPersonaTrigger;
    customWakeTrigger = clean === defaultPersonaTrigger ? "" : clean;
    verifiedWakeFor = clean;
    if (typeof localStorage !== "undefined") {
      if (customWakeTrigger) {
        localStorage.setItem(WAKE_TRIGGER_KEY, customWakeTrigger);
      } else {
        localStorage.removeItem(WAKE_TRIGGER_KEY);
      }
      localStorage.setItem(WAKE_VERIFIED_FOR_KEY, verifiedWakeFor);
      localStorage.setItem(HEY_RAY_STORAGE_KEY, "true");
    }
    setupListening = false;
    isVoiceSetupOpen = false;
    heyRayEnabled = true;
    startHeyRayEngine();
  }

  function toggleHeyRay() {
    if (!heyRayEnabled && !isWakeVerifiedForCurrent) {
      openVoiceSetupModal();
      return;
    }
    heyRayEnabled = !heyRayEnabled;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(HEY_RAY_STORAGE_KEY, String(heyRayEnabled));
    }
    if (heyRayEnabled) {
      startHeyRayEngine();
    } else {
      stopHeyRayEngine();
    }
  }

  function toggleHeyRayTts() {
    heyRayTtsEnabled = !heyRayTtsEnabled;
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(HEY_RAY_TTS_KEY, String(heyRayTtsEnabled));
    }
    if (!heyRayTtsEnabled) {
      $stopRayBotVoice?.();
      void invoke("ai_voice_tts_stop").catch(() => {});
    } else if (raybotAiVoiceEnabled) {
      void syncRaybotAiWorker();
    }
  }

  const QUICK_PROMPTS = [
    "Putar lagu lo-fi chill di RayAmp",
    "Buat playlist 'Coding' dan tambahkan 3 lagu instrumental",
    "Tambahkan lagu ke queue dan tampilkan isi queue",
    "Cek status CPU, RAM & device yang online",
  ];

  async function loadSessions(selectFirstIfNone = true) {
    if (!projectsOverview) {
      void loadProjectsOverview();
    }
    loadingSessions = true;
    try {
      sessions = await invoke<RaybotSession[]>("raybot_list_sessions");
      if (selectFirstIfNone && !activeSessionId) {
        if (sessions.length > 0) {
          await selectSession(sessions[0].id);
        } else {
          await createNewChat();
        }
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      loadingSessions = false;
    }
  }

  function healWakeEngineIfNeeded() {
    if (!heyRayEnabled || $isInMeeting || recording || isVoiceSetupOpen) return;
    if (wakeAudioCtx && wakeAudioCtx.state === "suspended") {
      wakeAudioCtx.resume().catch(() => {});
    }
    if (heyRayMode === "whisper") {
      const dead =
        !wakeVadStream ||
        wakeVadStream.getAudioTracks().length === 0 ||
        wakeVadStream.getAudioTracks().some((t) => t.readyState === "ended");
      if (dead || heyRayStatus === "off") {
        startHeyRayEngine();
      }
    }
  }

  onMount(() => {
    loadSessions(true);
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      window.speechSynthesis.getVoices();
    }
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", healWakeEngineIfNeeded);
    }
    if (typeof window !== "undefined") {
      window.addEventListener("focus", healWakeEngineIfNeeded);
    }
    if (heyRayEnabled) {
      startHeyRayEngine();
    }
    loadRaybotAiModels().then(() => {
      if (raybotAiVoiceEnabled && heyRayTtsEnabled) {
        void syncRaybotAiWorker();
      }
    });
    loadChatLlmOptions().then(async () => {
      try {
        const cfg = await raydropApi.getAiMcpConfig();
        applyAiConfig(cfg);
        if (cfg?.llm_provider) {
          await fetchChatModelsForProvider(cfg.llm_provider, false);
        }
      } catch (_) {}
    });
    const onCfgUpdated = (e: Event) => {
      const detail = (e as CustomEvent<AiMcpConfig>).detail;
      applyAiConfig(detail);
      if (detail?.llm_provider) {
        void fetchChatModelsForProvider(detail.llm_provider, false);
      }
    };
    window.addEventListener("raybot-config-updated", onCfgUpdated);
    let unlistenChatUpdated: UnlistenFn | null = null;
    let unlistenAiCfg: UnlistenFn | null = null;
    let unlistenAgentStep: UnlistenFn | null = null;
    let unlistenMode: UnlistenFn | null = null;
    let unlistenApproval: UnlistenFn | null = null;
    let unlistenCheckpoint: UnlistenFn | null = null;
    listen<{ session_id: string; coding: boolean }>("raybot_mode_selected", (ev) => {
      if (sending && ev.payload.session_id === activeSessionId) sendingInCodingMode = ev.payload.coding;
    }).then((fn) => { unlistenMode = fn; });
    listen<string>("raybot_chat_updated", (ev) => {
      loadSessions(false);
      if (ev.payload && ev.payload === activeSessionId) {
        selectSession(activeSessionId);
      }
    }).then((fn) => {
      unlistenChatUpdated = fn;
    });
    listen<AiMcpConfig>("ai_mcp_config_updated", (ev) => {
      if (ev.payload) {
        applyAiConfig(ev.payload);
        void loadChatLlmOptions().then(() => fetchChatModelsForProvider(ev.payload.llm_provider, false));
      }
    }).then((fn) => {
      unlistenAiCfg = fn;
    });
    listen<{ session_id: string; step: RaybotAgentStep; usage?: RaybotUsageSummary }>(
      "raybot_agent_step",
      (ev) => {
        if (ev.payload?.session_id === activeSessionId && ev.payload.step) {
          liveAgentSteps = [...liveAgentSteps, ev.payload.step];
          if (ev.payload.usage) liveUsage = ev.payload.usage;
          void scrollToBottom();
        }
      },
    ).then((fn) => {
      unlistenAgentStep = fn;
    });
    listen<{ session_id: string; approval_id: string; tool_name: string; summary: string }>(
      "raybot_agent_approval_required",
      (ev) => {
        if (ev.payload?.session_id === activeSessionId) {
          pendingApproval = {
            approval_id: ev.payload.approval_id,
            tool_name: ev.payload.tool_name,
            summary: ev.payload.summary,
          };
          void scrollToBottom();
        }
      },
    ).then((fn) => {
      unlistenApproval = fn;
    });
    listen<{ session_id: string }>("raybot_file_checkpoint", (ev) => {
      if (ev.payload?.session_id) {
        fileCheckpoints = { ...fileCheckpoints, [ev.payload.session_id]: true };
      }
    }).then((fn) => {
      unlistenCheckpoint = fn;
    });
    return () => {
      window.removeEventListener("raybot-config-updated", onCfgUpdated);
      if (unlistenChatUpdated) unlistenChatUpdated();
      if (unlistenAiCfg) unlistenAiCfg();
      if (unlistenAgentStep) unlistenAgentStep();
      if (unlistenMode) unlistenMode();
      if (unlistenApproval) unlistenApproval();
      if (unlistenCheckpoint) unlistenCheckpoint();
      if (recordTimer) clearInterval(recordTimer);
    };
  });

  async function selectSession(id: string) {
    if (id !== activeSessionId) {
      liveAgentSteps = [];
      pendingApproval = null;
    }
    activeSessionId = id;
    loadingMessages = true;
    errorMsg = "";
    try {
      messages = await invoke<RaybotMessage[]>("raybot_get_messages", {
        sessionId: id,
      });
      await scrollToBottom();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      loadingMessages = false;
    }
  }

  async function createNewChat() {
    errorMsg = "";
    try {
      const s = await invoke<RaybotSession>("raybot_create_session", {
        title: "New Chat",
      });
      sessions = [s, ...sessions];
      activeSessionId = s.id;
      messages = [];
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function deleteChat(id: string) {
    try {
      await invoke("raybot_delete_session", { sessionId: id });
      sessions = sessions.filter((s) => s.id !== id);
      if (activeSessionId === id) {
        activeSessionId = null;
        messages = [];
        if (sessions.length > 0) {
          await selectSession(sessions[0].id);
        } else {
          await createNewChat();
        }
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function startRename(s: RaybotSession) {
    renamingId = s.id;
    renameValue = s.title;
  }

  async function submitRename(id: string) {
    if (!renameValue.trim()) {
      renamingId = null;
      return;
    }
    try {
      await invoke("raybot_rename_session", {
        sessionId: id,
        title: renameValue.trim(),
      });
      sessions = sessions.map((s) =>
        s.id === id ? { ...s, title: renameValue.trim() } : s,
      );
    } catch (e) {
      errorMsg = String(e);
    } finally {
      renamingId = null;
    }
  }

  async function scrollToBottom() {
    await tick();
    if (chatScrollEl) {
      chatScrollEl.scrollTop = chatScrollEl.scrollHeight;
    }
  }

  async function handleAttachFile() {
    try {
      const picked = await open({
        multiple: true,
        title: "Attach file(s) for RayBot",
      });
      if (!picked) return;
      const paths = Array.isArray(picked) ? picked : [picked];
      for (const p of paths) {
        const name = p.split(/[\\/]/).pop() || "file";
        const lower = name.toLowerCase();
        const isImg =
          lower.endsWith(".png") ||
          lower.endsWith(".jpg") ||
          lower.endsWith(".jpeg") ||
          lower.endsWith(".webp") ||
          lower.endsWith(".gif");
        pendingAttachments = [
          ...pendingAttachments,
          {
            kind: isImg ? "image" : "file",
            name,
            path: p,
            mime: isImg ? "image/*" : "application/octet-stream",
            data_url: "",
            size_bytes: 0,
          },
        ];
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function readBlobAsDataUrl(blob: Blob): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result || ""));
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
  }

  async function handleImageInputChange(e: Event) {
    const input = e.target as HTMLInputElement;
    if (!input.files) return;
    for (const file of Array.from(input.files)) {
      const dataUrl = await readBlobAsDataUrl(file);
      pendingAttachments = [
        ...pendingAttachments,
        {
          kind: "image",
          name: file.name,
          path: "",
          mime: file.type || "image/png",
          data_url: dataUrl,
          size_bytes: file.size,
        },
      ];
    }
    input.value = "";
  }

  async function handlePaste(e: ClipboardEvent) {
    const items = e.clipboardData?.items;
    if (!items) return;
    for (const item of Array.from(items)) {
      if (item.type.startsWith("image/")) {
        e.preventDefault();
        const blob = item.getAsFile();
        if (!blob) continue;
        const dataUrl = await readBlobAsDataUrl(blob);
        pendingAttachments = [
          ...pendingAttachments,
          {
            kind: "image",
            name: `pasted-${Date.now()}.png`,
            path: "",
            mime: blob.type || "image/png",
            data_url: dataUrl,
            size_bytes: blob.size,
          },
        ];
      }
    }
  }

  function stopVoiceHelpers() {
    if (recordTimer) {
      clearInterval(recordTimer);
      recordTimer = null;
    }
    if (voiceMeter) {
      voiceMeter.stop();
      voiceMeter = null;
    }
    try {
      speechRec?.stop();
    } catch {}
    speechRec = null;
  }

  function cancelVoiceRecord() {
    stopVoiceHelpers();
    if (mediaRecorder && mediaRecorder.state !== "inactive") {
      mediaRecorder.onstop = null;
      mediaRecorder.stop();
    }
    if (voiceStream) {
      voiceStream.getTracks().forEach((t) => t.stop());
    }
    voiceStream = null;
    mediaRecorder = null;
    voiceChunks = [];
    recording = false;
    recordingPaused = false;
    recordSecs = 0;
    voiceLevels = createInitialVoiceLevels();
    if (heyRayEnabled && !isVoiceSetupOpen) {
      startHeyRayEngine();
    }
  }

  function toggleVoicePause() {
    if (!mediaRecorder || !recording || sendingVoice) return;
    try {
      if (recordingPaused) {
        if (mediaRecorder.state === "paused") mediaRecorder.resume();
        recordingPaused = false;
      } else {
        if (mediaRecorder.state === "recording") mediaRecorder.pause();
        recordingPaused = true;
      }
    } catch {}
  }

  function sendVoiceRecord() {
    if (!mediaRecorder || !recording || sendingVoice) return;
    stopVoiceHelpers();
    sendingVoice = true;
    const durationAtSend = recordSecs;
    const recorder = mediaRecorder;
    const stream = voiceStream;
    const mime = recorder.mimeType || "audio/webm";

    recorder.onstop = async () => {
      try {
        stream?.getTracks().forEach((t) => t.stop());
        const blob = new Blob(voiceChunks, { type: mime });
        if (blob.size > 0) {
          const dataUrl = await readBlobAsDataUrl(blob);
          pendingAttachments = [
            ...pendingAttachments,
            {
              kind: "voice",
              name: `voice-${durationAtSend}s.webm`,
              path: "",
              mime,
              data_url: dataUrl,
              size_bytes: blob.size,
            },
          ];
          await tick();
          await sendMessage();
        }
      } catch (e) {
        errorMsg = `Failed to send voice: ${e}`;
      } finally {
        voiceStream = null;
        mediaRecorder = null;
        voiceChunks = [];
        recording = false;
        recordingPaused = false;
        sendingVoice = false;
        recordSecs = 0;
        voiceLevels = createInitialVoiceLevels();
        if (heyRayEnabled && !isVoiceSetupOpen) {
          startHeyRayEngine();
        }
      }
    };

    try {
      if (recorder.state === "recording" || recorder.state === "paused") {
        try {
          recorder.requestData();
        } catch {}
        recorder.stop();
      } else {
        sendingVoice = false;
      }
    } catch (e) {
      sendingVoice = false;
      errorMsg = `Failed to stop recording: ${e}`;
    }
  }

  async function toggleVoiceRecord() {
    if (recording) {
      sendVoiceRecord();
      return;
    }

    if (heyRayEnabled) {
      stopHeyRayEngine();
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      voiceStream = stream;
      voiceChunks = [];
      voiceLevels = createInitialVoiceLevels();
      mediaRecorder = new MediaRecorder(stream);
      mediaRecorder.ondataavailable = (ev) => {
        if (ev.data.size > 0) voiceChunks.push(ev.data);
      };
      mediaRecorder.start(200);
      recording = true;
      recordingPaused = false;
      recordSecs = 0;
      recordTimer = setInterval(() => {
        if (!recordingPaused) {
          recordSecs += 1;
        }
      }, 1000);
      voiceMeter = startVoiceMeter(stream, (level) => {
        if (!recordingPaused) {
          voiceLevels = [...voiceLevels.slice(1), level];
        }
      });

      // Optional live speech-to-text if supported by WebView
      const SpeechRecognitionCtor =
        (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;
      if (SpeechRecognitionCtor) {
        speechRec = new SpeechRecognitionCtor();
        speechRec.continuous = true;
        speechRec.interimResults = false;
        speechRec.lang = "id-ID";
        speechRec.onresult = (ev: any) => {
          for (let i = ev.resultIndex; i < ev.results.length; i++) {
            if (ev.results[i].isFinal) {
              const transcript = ev.results[i][0].transcript.trim();
              if (transcript) {
                inputText = inputText ? `${inputText} ${transcript}` : transcript;
              }
            }
          }
        };
        try {
          speechRec.start();
        } catch {}
      }
    } catch (e) {
      errorMsg = `Microphone unavailable: ${e}`;
    }
  }

  onDestroy(() => {
    if (typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", healWakeEngineIfNeeded);
    }
    if (typeof window !== "undefined") {
      window.removeEventListener("focus", healWakeEngineIfNeeded);
    }
    cancelVoiceRecord();
    stopHeyRayEngine();
  });

  function removeAttachment(idx: number) {
    pendingAttachments = pendingAttachments.filter((_, i) => i !== idx);
  }

  async function sendMessage(overrideText?: string): Promise<string | null> {
    const text = (overrideText ?? inputText).trim();
    if (!text && pendingAttachments.length === 0) return null;
    const useRemote = Boolean(targetDeviceId && targetDeviceId !== $appSettings.device_id);
    if (!useRemote && codingMode === "code" && codingModeBlockReason) {
      errorMsg = codingModeBlockReason;
      return null;
    }
    if (sending) return null;

    if (!activeSessionId) {
      await createNewChat();
    }
    if (!activeSessionId) return null;

    const atts = [...pendingAttachments];
    if (!overrideText) {
      inputText = "";
      if (chatTextareaEl) {
        chatTextareaEl.style.height = "auto";
      }
      pendingAttachments = [];
    }

    // Optimistic user bubble
    const tempId = `temp-${Date.now()}`;
    messages = [
      ...messages,
      {
        id: tempId,
        session_id: activeSessionId,
        role: "user",
        content: text,
        attachments: atts,
        created_at: Math.floor(Date.now() / 1000),
      },
    ];
    await scrollToBottom();

    sending = true;
    sendingInCodingMode = !useRemote && codingMode === "code";
    errorMsg = "";
    liveAgentSteps = [];
    liveUsage = null;
    pendingApproval = null;
    try {
      const res = useRemote
        ? await invoke<RaybotSendResult>("raybot_remote_send_message", {
            targetDeviceId,
            sessionId: activeSessionId,
            text,
            attachments: atts,
          })
        : await invoke<RaybotSendResult>("raybot_send_message", {
            sessionId: activeSessionId,
            text,
            attachments: atts,
            codingMode: codingMode === "auto" ? null : codingMode === "code",
            useArchitect,
          });
      const assistantMsg: RaybotMessage = {
        ...res.assistant_message,
        usage_summary: res.usage_summary ?? liveUsage,
        agent_steps: res.agent_steps?.length ? res.agent_steps : liveAgentSteps,
      };
      messages = [
        ...messages.filter((m) => m.id !== tempId),
        res.user_message,
        assistantMsg,
      ];
      sessions = [
        res.session,
        ...sessions.filter((s) => s.id !== res.session.id),
      ];
      await scrollToBottom();
      return assistantMsg?.content || null;
    } catch (e) {
      errorMsg = String(e);
      return null;
    } finally {
      sending = false;
      pendingApproval = null;
    }
  }

  function renderMarkdown(md: string): string {
    try {
      return marked.parse(md || "", { async: false }) as string;
    } catch {
      return md || "";
    }
  }

  function formatTime(ts: number): string {
    if (!ts) return "";
    return new Date(ts * 1000).toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  $: filteredSessions = sessions.filter((s) => {
    const q = searchQuery.trim().toLowerCase();
    return (
      !q ||
      s.title.toLowerCase().includes(q) ||
      s.last_message.toLowerCase().includes(q)
    );
  });

  $: activeSession = sessions.find((s) => s.id === activeSessionId) || null;
  let mobileShowSidebar = false;
</script>

<div class="h-full flex bg-slate-950 text-slate-100 overflow-hidden">
  <!-- Left Sidebar: Persistent Chat List (full width on mobile when toggled, fixed sidebar on md+) -->
  <div class="{mobileShowSidebar ? 'flex w-full' : 'hidden'} md:flex md:w-64 lg:w-72 border-r border-slate-800/80 bg-slate-900/40 flex-col shrink-0">
    <div class="p-3.5 border-b border-slate-800/80 space-y-2.5">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <div class="w-8 h-8 rounded-full overflow-hidden bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-400 shrink-0">
            {#if personaAvatar}
              <img src={personaAvatar} alt={personaName} class="w-full h-full object-cover" />
            {:else}
              <Bot class="w-4 h-4" />
            {/if}
          </div>
          <div class="min-w-0">
            <div class="text-xs font-bold text-white truncate">{personaName}</div>
            <div class="text-[10px] text-slate-400 truncate">
              {personaModel ? personaModel : "MCP + RayAmp + Vision"}
            </div>
          </div>
        </div>
        <button
          type="button"
          on:click={createNewChat}
          title="New Chat"
          class="px-2.5 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 text-xs font-bold flex items-center gap-1 transition active:scale-[0.97] cursor-pointer"
        >
          <Plus class="w-3.5 h-3.5" />
          New
        </button>
      </div>
      <div class="relative">
        <Search class="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
        <input
          type="text"
          bind:value={searchQuery}
          placeholder="Search chats..."
          class="w-full pl-8 pr-3 py-1.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white focus:outline-none focus:border-cyan-500"
        />
      </div>
    </div>

    <div class="flex-1 overflow-y-auto p-2 space-y-1">
      {#if loadingSessions}
        <div class="flex items-center justify-center py-8 text-xs text-slate-500 gap-2">
          <Loader2 class="w-4 h-4 animate-spin" />
          Loading...
        </div>
      {:else}
        {#each filteredSessions as s (s.id)}
          <div
            class="group rounded-xl p-2.5 transition border {activeSessionId === s.id
              ? 'bg-cyan-500/15 border-cyan-500/35'
              : 'bg-transparent border-transparent hover:bg-slate-800/50'}"
          >
            {#if renamingId === s.id}
              <div class="flex items-center gap-1">
                <input
                  type="text"
                  bind:value={renameValue}
                  on:keydown={(e) => e.key === "Enter" && submitRename(s.id)}
                  class="flex-1 px-2 py-1 rounded bg-slate-950 border border-cyan-500 text-xs text-white"
                />
                <button
                  type="button"
                  on:click={() => submitRename(s.id)}
                  class="p-1 text-emerald-400 hover:text-emerald-300 cursor-pointer"
                >
                  <Check class="w-3.5 h-3.5" />
                </button>
              </div>
            {:else}
              <div class="flex items-start justify-between gap-1.5">
                <button
                  type="button"
                  on:click={() => {
                    selectSession(s.id);
                    mobileShowSidebar = false;
                  }}
                  class="flex-1 text-left min-w-0 cursor-pointer"
                >
                  <div class="text-xs font-semibold text-white truncate flex items-center gap-1.5">
                    <MessageSquare class="w-3 h-3 text-cyan-400 shrink-0" />
                    <span class="truncate">{s.title}</span>
                  </div>
                  {#if s.last_message}
                    <div class="text-[11px] text-slate-400 truncate mt-0.5">{s.last_message}</div>
                  {/if}
                </button>
                <div class="hidden group-hover:flex items-center gap-0.5 shrink-0">
                  <button
                    type="button"
                    on:click={() => startRename(s)}
                    class="p-1 rounded hover:bg-slate-700 text-slate-400 hover:text-white transition active:scale-95 cursor-pointer"
                    title="Rename"
                  >
                    <Edit3 class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    on:click={() => deleteChat(s.id)}
                    class="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 transition active:scale-95 cursor-pointer"
                    title="Delete"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>
              </div>
            {/if}
          </div>
        {/each}
      {/if}
    </div>
  </div>

  <!-- Main Chat Area -->
  <div class="{mobileShowSidebar ? 'hidden' : 'flex'} md:flex flex-1 flex-col min-w-0">
    <!-- Top Header -->
    <div class="px-3 sm:px-5 py-2.5 sm:py-3 border-b border-slate-800/80 bg-slate-900/30 flex flex-wrap items-center justify-between gap-2 sm:gap-3">
      <div class="flex items-center gap-2 min-w-0 flex-1">
        <button
          type="button"
          on:click={() => (mobileShowSidebar = true)}
          class="md:hidden p-1.5 rounded-lg bg-slate-800/80 hover:bg-slate-700 text-slate-300 shrink-0 cursor-pointer"
          title="Chat List"
        >
          <MessageSquare class="w-4 h-4 text-cyan-400" />
        </button>
        <div class="min-w-0">
          <h2 class="text-xs sm:text-sm font-bold text-white truncate">
            {activeSession ? activeSession.title : "RayBot Assistant"}
          </h2>
          <div class="text-[10px] sm:text-[11px] text-slate-400 flex items-center gap-2 truncate">
            <span class="inline-flex items-center gap-1 text-emerald-400 shrink-0">
              <Music class="w-3 h-3" /> RayAmp Ready
            </span>
            <span class="hidden sm:inline">•</span>
            <span class="hidden sm:inline">Attach files, paste images (Ctrl+V), or record voice</span>
          </div>
        </div>
      </div>

      <div class="flex items-center gap-1.5 flex-wrap">
        <!-- Hey Ray / Hey Rei / Hey Rey Wake-Word Toggle -->
        <div class="inline-flex items-center gap-1">
          <button
            type="button"
            on:click={toggleHeyRay}
            class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs font-bold border transition cursor-pointer {heyRayEnabled
              ? heyRayStatus === 'armed'
                ? 'bg-amber-500/20 text-amber-300 border-amber-400/50 shadow-sm shadow-amber-500/20'
                : heyRayStatus === 'processing'
                  ? 'bg-cyan-500/20 text-cyan-300 border-cyan-400/50'
                  : 'bg-emerald-500/20 text-emerald-300 border-emerald-400/45'
              : 'bg-slate-800/80 hover:bg-slate-700 text-slate-300 border-slate-700'}"
            title="Aktifkan atau Setup panggilan suara hands-free: 'Hey {primaryWakeDisplay}'"
          >
            <Radio class="w-3.5 h-3.5 {heyRayEnabled ? 'animate-pulse' : ''}" />
            <span>
              {#if !heyRayEnabled}
                Hey {primaryWakeDisplay}
              {:else if heyRayStatus === "armed"}
                Mendengarkan...
              {:else if heyRayStatus === "processing"}
                Memproses...
              {:else if heyRayStatus === "speaking"}
                Berbicara...
              {:else if heyRayStatus === "paused_meeting"}
                Dijeda (Meeting)
              {:else}
                Hey {primaryWakeDisplay}: ON
              {/if}
            </span>
          </button>
          <button
            type="button"
            on:click={openVoiceSetupModal}
            class="px-2 py-1 rounded-lg bg-slate-800/80 hover:bg-slate-700 text-slate-300 border border-slate-700 text-[11px] font-semibold cursor-pointer transition"
            title="Setup & Train Voice Wake ({activeWakeTrigger})"
          >
            Setup
          </button>
          {#if heyRayEnabled}
            <button
              type="button"
              on:click={toggleHeyRayTts}
              class="p-1.5 rounded-lg border transition cursor-pointer {heyRayTtsEnabled
                ? 'bg-cyan-500/15 text-cyan-300 border-cyan-500/35'
                : 'bg-slate-800/80 text-slate-400 border-slate-700 hover:text-white'}"
              title={heyRayTtsEnabled ? "TTS voice reply active (Click to mute)" : "TTS voice reply muted"}
            >
              {#if heyRayTtsEnabled}
                <Volume2 class="w-3.5 h-3.5" />
              {:else}
                <VolumeX class="w-3.5 h-3.5" />
              {/if}
            </button>
          {/if}
          {#if heyRayTtsEnabled}
            <select
              value={speechRate}
              on:change={changeSpeechRate}
              aria-label="Kecepatan suara RayBot"
              title="Kecepatan suara RayBot"
              class="px-2 py-1 rounded-lg bg-slate-800/80 text-slate-200 border border-slate-700 text-xs cursor-pointer"
            >
              {#each speechRates as rate}
                <option value={rate}>{rate}×</option>
              {/each}
            </select>
            <button
              type="button"
              on:click={toggleRaybotAiVoice}
              class="inline-flex items-center gap-1 px-2 py-1 rounded-lg border text-[11px] font-semibold transition cursor-pointer {raybotAiVoiceEnabled
                ? raybotAiWarming
                  ? 'bg-amber-500/15 text-amber-300 border-amber-500/40'
                  : raybotAiReady
                    ? 'bg-indigo-500/20 text-indigo-200 border-indigo-400/50'
                    : 'bg-rose-500/15 text-rose-200 border-rose-500/40'
                : 'bg-slate-800/80 text-slate-400 border-slate-700 hover:text-white'}"
              title={raybotAiVoiceEnabled
                ? raybotAiWarming
                  ? "Memuat model AI Voice ke worker..."
                  : raybotAiReady
                    ? "AI Voice Reply aktif (keep-warm)"
                    : raybotAiError || "AI Voice Reply aktif"
                : "Aktifkan balasan suara AI (RVC)"}
            >
              <span>{raybotAiVoiceEnabled ? (raybotAiWarming ? "AI Loading..." : raybotAiReady ? "AI Voice" : "AI Voice (!)") : "AI Voice"}</span>
            </button>
          {/if}
          {#if $stopRayBotVoice}
            <button
              type="button"
              on:click={() => $stopRayBotVoice?.()}
              class="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-rose-500/15 text-rose-200 border border-rose-500/40 text-xs font-semibold hover:bg-rose-500/25"
            >
              <Square class="w-3 h-3" /> Stop suara
            </button>
          {/if}
        </div>

        <div class="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-950/80 border border-slate-800 text-xs">
          <Laptop class="w-3.5 h-3.5 text-emerald-400 shrink-0" />
          <select
            bind:value={targetDeviceId}
            class="bg-transparent text-slate-200 text-xs outline-none cursor-pointer max-w-[150px]"
            title="Choose which of your devices runs RayBot"
          >
            <option value="" class="bg-slate-900 text-slate-100">
              This Device ({$appSettings.alias_name || "Local"})
            </option>
            {#each $cloudMyDevices.filter((d) => d.device_id !== $appSettings.device_id) as dev}
              <option value={dev.device_id} class="bg-slate-900 text-slate-100" disabled={!dev.is_online}>
                {dev.device_name} ({dev.is_online ? "Online" : "Offline"})
              </option>
            {/each}
          </select>
        </div>

        <div class="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-950/80 border border-slate-800 text-xs">
          <FolderGit2 class="w-3.5 h-3.5 text-cyan-400 shrink-0" />
          <select
            value={projectsOverview?.active_project || ""}
            on:change={handleProjectSelectChange}
            class="bg-transparent text-slate-200 text-xs outline-none cursor-pointer max-w-[160px]"
            title={projectsOverview ? `Root: ${projectsOverview.root_dir}` : "Coding Project"}
          >
            <option value="" class="bg-slate-900 text-slate-400">
              {projectsOverview?.projects.length ? "Select project..." : "No projects scanned"}
            </option>
            {#each projectsOverview?.projects || [] as p}
              <option value={p.name} class="bg-slate-900 text-slate-100">
                {p.name}{p.tech_stack ? ` (${p.tech_stack})` : ""}
              </option>
            {/each}
          </select>
        </div>

        {#if !targetDeviceId}
          <button
            type="button"
            on:click={pickProjectsRoot}
            disabled={scanningProjects}
            class="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-slate-800/80 hover:bg-slate-700 text-slate-200 text-xs transition active:scale-[0.97] disabled:opacity-50 cursor-pointer"
            title={projectsOverview ? `Projects Root: ${projectsOverview.root_dir}` : "Set Projects Root Folder"}
          >
            <FolderOpen class="w-3.5 h-3.5 text-amber-400" />
            <span>Root</span>
          </button>
        {/if}

        <button
          type="button"
          on:click={scanProjects}
          disabled={scanningProjects}
          class="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-slate-800/80 hover:bg-slate-700 text-slate-200 text-xs transition active:scale-[0.97] disabled:opacity-50 cursor-pointer"
          title={targetDeviceId ? "Refresh Remote PC Projects" : "Scan Projects Root"}
        >
          {#if scanningProjects}
            <Loader2 class="w-3.5 h-3.5 animate-spin text-cyan-400" />
          {:else}
            <RefreshCw class="w-3.5 h-3.5 text-cyan-400" />
          {/if}
          <span>Scan</span>
        </button>
      </div>
    </div>

    {#if heyRayEnabled}
      <div class="mx-5 mt-2.5 px-3 py-1.5 rounded-xl bg-emerald-500/10 border border-emerald-500/25 text-[11px] text-emerald-200 flex items-center justify-between gap-2">
        <div class="flex items-center gap-2 min-w-0">
          <span class="w-2 h-2 rounded-full shrink-0 {heyRayStatus === 'armed' ? 'bg-amber-400 animate-ping' : 'bg-emerald-400 animate-pulse'}"></span>
          <span class="truncate">
            {#if heyRayStatus === "paused_meeting"}
              <strong>Dijeda otomatis saat Meeting berlangsung.</strong> Akan aktif kembali setelah meeting selesai.
            {:else if heyRayStatus === "armed"}
              <strong>Mendengarkan perintah...</strong> Ucapkan pertanyaan atau perintah MCP Anda.
            {:else}
              Ucapkan <strong>"Hey {primaryWakeDisplay}"</strong> diikuti perintah (Web Speech gratis, 0 token API).
            {/if}
          </span>
        </div>
        {#if heyRayInterim}
          <span class="text-[10px] text-cyan-300 truncate max-w-[220px]">
            "{heyRayInterim}..."
          </span>
        {:else if heyRayLastHeard}
          <span class="text-[10px] text-slate-400 truncate max-w-[220px]" title={heyRayLastHeard}>
            Terakhir: "{heyRayLastHeard}"
          </span>
        {/if}
      </div>
    {/if}

    {#if errorMsg}
      <div class="mx-5 mt-3 px-3.5 py-2 rounded-xl bg-rose-500/15 border border-rose-500/30 text-rose-300 text-xs flex items-center justify-between">
        <span>{errorMsg}</span>
        <button type="button" on:click={() => (errorMsg = "")} class="text-rose-200 hover:text-white cursor-pointer">
          <X class="w-3.5 h-3.5" />
        </button>
      </div>
    {/if}

    <!-- Messages Feed -->
    <div bind:this={chatScrollEl} class="flex-1 overflow-y-auto p-5 space-y-4">
      {#if loadingMessages}
        <div class="flex items-center justify-center py-20 text-slate-400 text-xs gap-2">
          <Loader2 class="w-4 h-4 animate-spin text-cyan-400" />
          Loading conversation...
        </div>
      {:else if messages.length === 0}
        <div class="max-w-xl mx-auto mt-10 text-center space-y-4">
          <div class="w-14 h-14 mx-auto rounded-full overflow-hidden bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-400">
            {#if personaAvatar}
              <img src={personaAvatar} alt={personaName} class="w-full h-full object-cover" />
            {:else}
              <Sparkles class="w-6 h-6" />
            {/if}
          </div>
          <div>
            <h3 class="text-base font-bold text-white">Chat with {personaName}</h3>
            <p class="text-xs text-slate-400 mt-1">
              Control RayAmp music queues &amp; playlists, inspect attached files/images, or use any MCP server you installed.
            </p>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-2 text-left">
            {#each QUICK_PROMPTS as qp}
              <button
                type="button"
                on:click={() => sendMessage(qp)}
                class="p-3 rounded-xl bg-slate-900/70 hover:bg-slate-800 border border-slate-800 text-xs text-slate-200 transition active:scale-[0.98] cursor-pointer"
              >
                {qp}
              </button>
            {/each}
          </div>
        </div>
      {:else}
        {#each messages as msg (msg.id)}
          <div class="flex {msg.role === 'user' ? 'justify-end' : 'justify-start items-start gap-2.5'}">
            {#if msg.role === "assistant"}
              <div class="w-7 h-7 rounded-full overflow-hidden bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-400 shrink-0 mt-0.5">
                {#if personaAvatar}
                  <img src={personaAvatar} alt={personaName} class="w-full h-full object-cover" />
                {:else}
                  <Bot class="w-3.5 h-3.5" />
                {/if}
              </div>
            {/if}
            <div
              class="max-w-[80%] rounded-2xl px-4 py-3 text-xs space-y-2 select-text {msg.role === 'user'
                ? 'bg-cyan-600/25 border border-cyan-500/35 text-white'
                : 'bg-slate-900/90 border border-slate-800 text-slate-100'}"
            >
              {#if msg.role === "assistant"}
                <div class="inline-flex items-center gap-1.5 text-[11px] font-extrabold tracking-wide text-blue-400">{personaName}</div>
              {/if}
              {#if msg.attachments && msg.attachments.length > 0}
                <div class="space-y-2">
                  {#each msg.attachments as att}
                    {#if att.kind === "image" && att.data_url}
                      <button
                        type="button"
                        on:click={() => (lightboxImage = att.data_url)}
                        class="block rounded-xl overflow-hidden border border-slate-700 max-w-xs cursor-pointer"
                      >
                        <img src={att.data_url} alt={att.name} class="max-h-56 object-contain" />
                      </button>
                    {:else if att.kind === "voice" && att.data_url}
                      <div class="p-2 rounded-xl bg-slate-950/70 border border-slate-800">
                        <div class="text-[10px] text-cyan-300 mb-1">{att.name}</div>
                        <audio controls src={att.data_url} class="h-8 w-56" />
                      </div>
                    {:else}
                      <div class="px-2.5 py-1.5 rounded-lg bg-slate-950/70 border border-slate-800 inline-flex items-center gap-1.5 text-[11px] text-slate-300">
                        <FileText class="w-3.5 h-3.5 text-cyan-400" />
                        <span>{att.name}</span>
                      </div>
                    {/if}
                  {/each}
                </div>
              {/if}

              {#if msg.role === "assistant" && msg.agent_steps && msg.agent_steps.length > 0}
                <details class="rounded-xl bg-slate-950/70 border border-slate-800/80 px-2.5 py-1.5 text-[11px]">
                  <summary class="cursor-pointer font-semibold text-emerald-300 select-none">
                    Agent Steps ({msg.agent_steps.length})
                  </summary>
                  <div class="mt-1.5 space-y-1.5 max-h-60 overflow-y-auto">
                    {#each msg.agent_steps as st}
                      <div class="px-2 py-1 rounded-lg bg-slate-900/90 border border-slate-800/70">
                        <div class="flex items-center justify-between gap-2">
                          <span class="font-mono text-cyan-300">#{st.step} {st.tool_name}</span>
                          <span class="text-[10px] {st.status === 'ok' ? 'text-emerald-400' : 'text-rose-400'}">{st.status}</span>
                        </div>
                        {#if st.summary}
                          <div class="text-[10px] text-slate-400 truncate font-mono">{st.summary}</div>
                        {/if}
                        {#if st.diff_preview}
                          <pre class="mt-1 p-1.5 rounded bg-black/50 text-[10px] font-mono overflow-x-auto leading-tight">{#each st.diff_preview.split("\n") as line}<span class="{line.startsWith('+') ? 'text-emerald-400' : line.startsWith('-') ? 'text-rose-400' : 'text-slate-400'} block">{line}</span>{/each}</pre>
                        {/if}
                      </div>
                    {/each}
                  </div>
                </details>
              {/if}

              {#if msg.content}
                {#if msg.role === "assistant"}
                  <div class="markdown-body max-w-none break-words">
                    {@html renderMarkdown(msg.content)}
                  </div>
                {:else}
                  <div class="whitespace-pre-wrap text-[13px] leading-relaxed break-words">{msg.content}</div>
                {/if}
              {/if}
              <div class="flex items-center justify-between gap-2 text-[10px] text-slate-400/80 select-none pt-1">
                {#if msg.role === "assistant" && msg.usage_summary}
                  <span class="font-mono text-slate-400">
                    {msg.usage_summary.total_tokens} tok
                    {#if msg.usage_summary.cached_tokens > 0}
                      <span class="text-emerald-400">• Cache {msg.usage_summary.cached_tokens}</span>
                    {/if}
                    • ${msg.usage_summary.cost_usd.toFixed(4)} (Rp {Math.round(msg.usage_summary.cost_idr).toLocaleString("id-ID")})
                  </span>
                {:else}
                  <span></span>
                {/if}
                <div class="flex items-center gap-2 shrink-0">
                  {#if msg.role === "assistant" && msg.content}
                    <button
                      type="button"
                      on:click={() => replayMessageVoice(msg)}
                      class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border transition cursor-pointer {speakingMessageId === msg.id
                        ? 'bg-indigo-500/25 border-indigo-400/50 text-indigo-200'
                        : 'bg-slate-800/80 hover:bg-slate-700 border-slate-700/80 text-slate-300 hover:text-white'}"
                      title={speakingMessageId === msg.id ? "Stop suara" : "Putar ulang suara"}
                    >
                      {#if speakingMessageId === msg.id}
                        <Square class="w-3 h-3" />
                        <span>Stop</span>
                      {:else}
                        <Volume2 class="w-3 h-3" />
                        <span>Dengar</span>
                      {/if}
                    </button>
                  {/if}
                  {#if msg.content}
                    <button
                      type="button"
                      on:click={() => copyMessageBubble(msg)}
                      class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border transition cursor-pointer {copiedMessageId === msg.id
                        ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300'
                        : 'bg-slate-800/80 hover:bg-slate-700 border-slate-700/80 text-slate-300 hover:text-white'}"
                      title="Copy entire chat bubble"
                    >
                      {#if copiedMessageId === msg.id}
                        <Check class="w-3 h-3" />
                        <span>Copied</span>
                      {:else}
                        <Copy class="w-3 h-3" />
                        <span>Copy</span>
                      {/if}
                    </button>
                  {/if}
                  <span>{formatTime(msg.created_at)}</span>
                </div>
              </div>
            </div>
          </div>
        {/each}

        {#if sending}
          <div class="flex justify-start">
            <div class="px-4 py-3 rounded-2xl bg-slate-900/90 border border-slate-800 text-xs text-cyan-300 space-y-2 max-w-xl">
              <div class="flex items-center justify-between gap-3">
                <div class="flex items-center gap-2">
                  <Loader2 class="w-4 h-4 animate-spin" />
                  <span>{sendingInCodingMode ? "Coding Agent working..." : "RayBot is thinking & running tools..."}</span>
                </div>
                {#if sendingInCodingMode}
                  <button
                    type="button"
                    on:click={stopCodingAgent}
                    class="px-2 py-0.5 rounded-lg bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/40 text-rose-300 text-[10px] font-semibold cursor-pointer"
                  >
                    Stop
                  </button>
                {/if}
              </div>
              {#if liveAgentSteps.length > 0}
                <div class="space-y-1 max-h-36 overflow-y-auto text-[10px] font-mono text-slate-300">
                  {#each liveAgentSteps.slice(-4) as st}
                    <div class="truncate">#{st.step} {st.tool_name}: {st.summary}</div>
                  {/each}
                </div>
              {/if}
              {#if pendingApproval}
                <div class="p-2.5 rounded-xl bg-amber-500/10 border border-amber-500/40 space-y-2">
                  <div class="text-[11px] font-semibold text-amber-300">
                    Safe Mode Confirmation: {pendingApproval.tool_name}
                  </div>
                  <pre class="max-h-64 overflow-auto whitespace-pre-wrap break-all text-[10px] font-mono text-slate-200">{pendingApproval.summary}</pre>
                  <div class="flex items-center gap-2">
                    <button
                      type="button"
                      on:click={() => resolveApproval(true)}
                      class="px-2.5 py-1 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-[11px] font-bold cursor-pointer"
                    >
                      Approve
                    </button>
                    <button
                      type="button"
                      on:click={() => resolveApproval(false)}
                      class="px-2.5 py-1 rounded-lg bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/40 text-rose-300 text-[11px] font-semibold cursor-pointer"
                    >
                      Reject
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          </div>
        {/if}
      {/if}
    </div>

    <!-- Composer -->
    <div class="p-2.5 sm:p-4 border-t border-slate-800/80 bg-slate-900/40 space-y-2">
      {#if pendingAttachments.length > 0}
        <div class="flex flex-wrap gap-2">
          {#each pendingAttachments as att, idx}
            <div class="relative px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 flex items-center gap-2 text-[11px]">
              {#if att.kind === "image" && att.data_url}
                <img src={att.data_url} alt={att.name} class="w-8 h-8 rounded object-cover" />
              {:else if att.kind === "voice"}
                <Mic class="w-3.5 h-3.5 text-rose-400" />
              {:else}
                <FileText class="w-3.5 h-3.5 text-cyan-400" />
              {/if}
              <span class="max-w-[140px] truncate text-slate-200">{att.name}</span>
              <button
                type="button"
                on:click={() => removeAttachment(idx)}
                class="text-slate-400 hover:text-rose-400 cursor-pointer"
              >
                <X class="w-3.5 h-3.5" />
              </button>
            </div>
          {/each}
        </div>
      {/if}

      {#if recording}
        <VoiceRecorderBar
          durationSecs={recordSecs}
          levels={voiceLevels}
          paused={recordingPaused}
          sending={sendingVoice}
          on:cancel={cancelVoiceRecord}
          on:togglePause={toggleVoicePause}
          on:send={sendVoiceRecord}
        />
      {:else}
        <div class="rounded-2xl bg-slate-950/90 border border-slate-700/80 focus-within:border-cyan-500/70 px-3 pt-2 pb-1.5 space-y-1.5 transition">
          <textarea
            bind:this={chatTextareaEl}
            bind:value={inputText}
            rows="1"
            on:input={autoResizeTextarea}
            on:paste={(e) => {
              handlePaste(e);
              setTimeout(autoResizeTextarea, 0);
            }}
            on:keydown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                sendMessage();
              }
            }}
            placeholder="Message RayBot... (Ctrl+V to paste image, Enter to send)"
            class="w-full bg-transparent text-xs sm:text-sm text-white placeholder-slate-500 resize-none min-h-[24px] max-h-[112px] overflow-y-auto focus:outline-none leading-snug"
          />

          <div class="flex items-center justify-between gap-1.5">
            <div class="flex items-center gap-1 min-w-0 relative">
              <button
                type="button"
                on:click={handleAttachFile}
                title="Attach File"
                class="p-1.5 rounded-full hover:bg-slate-800 text-slate-300 transition active:scale-95 cursor-pointer shrink-0"
              >
                <Paperclip class="w-4 h-4" />
              </button>
              <label
                title="Attach Image"
                class="p-1.5 rounded-full hover:bg-slate-800 text-slate-300 transition active:scale-95 cursor-pointer shrink-0"
              >
                <ImageIcon class="w-4 h-4" />
                <input type="file" accept="image/*" multiple class="hidden" on:change={handleImageInputChange} />
              </label>

              {#if (!targetDeviceId || targetDeviceId === $appSettings.device_id) && aiConfig}
                <label class="inline-flex items-center gap-1 text-[11px] text-slate-300" title="Auto memilih Chat atau Code berdasarkan pesan dan konteks workspace">
                  <span class="sr-only">Mode Raybot</span>
                  <select bind:value={codingMode} disabled={sending} class="rounded-full border border-slate-700 bg-slate-800 px-2 py-1 cursor-pointer disabled:opacity-50">
                    <option value="auto">Auto</option>
                    <option value="chat">Chat</option>
                    <option value="code">Code</option>
                  </select>
                </label>
                {#if codingMode !== "chat" && aiConfig.architect_model}
                  <button
                    type="button"
                    on:click={() => (useArchitect = !useArchitect)}
                    class="inline-flex items-center gap-1 px-2 py-1 rounded-full border text-[11px] font-semibold transition cursor-pointer shrink-0 {useArchitect
                      ? 'bg-purple-500/20 border-purple-500/50 text-purple-300'
                      : 'bg-slate-800/70 border-slate-700/70 text-slate-400 hover:text-slate-200'}"
                    title="Toggle Architect / Pro Model ({aiConfig.architect_model})"
                  >
                    <span>Architect</span>
                  </button>
                {/if}
                {#if fileCheckpoints[activeSessionId]}
                  <button
                    type="button"
                    disabled={undoBusy || sending}
                    on:click={undoFileEdits}
                    class="inline-flex items-center gap-1 px-2 py-1 rounded-full bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/40 text-amber-300 text-[11px] font-semibold transition cursor-pointer shrink-0 disabled:opacity-50"
                    title="Pulihkan perubahan file langsung oleh Coding Agent"
                  >
                    <span>{undoBusy ? "Undoing..." : "Undo edit"}</span>
                  </button>
                {/if}
                <button
                  type="button"
                  on:click={() => (showModelPicker = !showModelPicker)}
                  class="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-slate-800/85 hover:bg-slate-700/90 border border-slate-700/80 text-[11px] text-slate-200 transition cursor-pointer min-w-0"
                  title="Pilih LLM Provider & Model"
                >
                  <Sparkles class="w-3.5 h-3.5 text-amber-400 shrink-0" />
                  <span class="max-w-[125px] sm:max-w-[240px] truncate font-medium">
                    {aiConfig.llm_model || "Select Model"}
                  </span>
                  <ChevronDown class="w-3.5 h-3.5 text-slate-400 shrink-0 transition-transform {showModelPicker ? 'rotate-180' : ''}" />
                </button>

                {#if showModelPicker}
                  <!-- Backdrop to close on outside click -->
                  <button
                    type="button"
                    aria-label="Close model picker"
                    on:click={() => (showModelPicker = false)}
                    class="fixed inset-0 z-30 cursor-default bg-transparent"
                  ></button>

                  <div class="absolute bottom-full left-0 mb-2 w-72 sm:w-80 rounded-2xl bg-slate-900 border border-slate-700/80 shadow-2xl p-3 space-y-2.5 z-40">
                    <div class="flex items-center justify-between">
                      <span class="text-[11px] font-bold text-slate-200 flex items-center gap-1.5">
                        <Sparkles class="w-3.5 h-3.5 text-amber-400" />
                        <span>LLM Provider &amp; Model</span>
                      </span>
                      {#if aiConfig.llm_provider.startsWith("bridge:") || aiConfig.llm_provider.startsWith("peer:")}
                        <button
                          type="button"
                          disabled={fetchingChatModels}
                          on:click={() => aiConfig && fetchChatModelsForProvider(aiConfig.llm_provider, true)}
                          class="text-[10px] text-cyan-400 hover:text-cyan-300 flex items-center gap-1 cursor-pointer disabled:opacity-50"
                          title="Refresh models from bridge"
                        >
                          <RefreshCw class="w-3 h-3 {fetchingChatModels ? 'animate-spin' : ''}" />
                          <span>{fetchingChatModels ? "Fetching..." : "Refresh"}</span>
                        </button>
                      {/if}
                    </div>

                    <div>
                      <label for="raybot-popup-provider" class="block text-[10px] text-slate-400 mb-1">Provider</label>
                      <select
                        id="raybot-popup-provider"
                        value={aiConfig.llm_provider}
                        on:change={onChatProviderChange}
                        class="w-full px-2.5 py-1.5 rounded-xl bg-slate-950 border border-slate-700 text-xs text-slate-100 outline-none cursor-pointer"
                      >
                        {#each Object.entries(CHAT_PROVIDER_PRESETS) as [key, p]}
                          <option value={key}>{p.label}</option>
                        {/each}
                        {#if localBridges.length > 0 || peerProxies.length > 0}
                          <optgroup label="Raydrop LLM Bridges">
                            {#each localBridges as b}
                              <option value={`bridge:${b.id}`}>
                                Bridge: {b.name} {b.running ? "(ON)" : "(OFF)"}
                              </option>
                            {/each}
                            {#each peerProxies as px}
                              <option value={`peer:${px.id}`}>
                                Peer: {px.peer_alias} ({px.provider_id})
                              </option>
                            {/each}
                          </optgroup>
                        {/if}
                        {#if localAiServices.some((s) => s.running)}
                          <optgroup label="Local AI">
                            {#each localAiServices.filter((s) => s.running && s.id !== "comfyui") as svc}
                              <option value={svc.id}>● {svc.name}</option>
                            {/each}
                          </optgroup>
                        {/if}
                      </select>
                    </div>

                    <div>
                      <span class="block text-[10px] text-slate-400 mb-1">Model</span>
                      {#if chatModelError}
                        <p class="mb-1 text-xs text-rose-300" role="alert">{chatModelError}</p>
                      {/if}
                      <div class="max-h-44 overflow-y-auto space-y-1 pr-0.5">
                        {#each (aiConfig.llm_provider === "bridge:codex" || chatAvailableModels.includes(aiConfig.llm_model) ? chatAvailableModels : [aiConfig.llm_model, ...chatAvailableModels].filter(Boolean)) as m}
                          <button
                            type="button"
                            on:click={() => selectChatModel(m)}
                            class="w-full px-2.5 py-1.5 rounded-xl text-left text-xs font-mono flex items-center justify-between gap-2 transition cursor-pointer {aiConfig.llm_model === m
                              ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-500/40'
                              : 'bg-slate-950/60 hover:bg-slate-800 text-slate-300 border border-transparent'}"
                          >
                            <span class="truncate">{chatCodexModels.find((model) => model.model === m)?.displayName ?? m}</span>
                            {#if aiConfig.llm_model === m}
                              <Check class="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                            {/if}
                          </button>
                        {/each}
                      </div>
                    </div>
                    {#if selectedCodexModel?.supportedReasoningEfforts.length}
                      <label class="block text-[10px] text-slate-400">
                        Reasoning effort
                        <select
                          value={aiConfig.llm_reasoning_effort ?? ""}
                          on:change={selectReasoningEffort}
                          class="mt-1 block w-full rounded-lg border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-200"
                        >
                          <option value="">Default ({selectedCodexModel.defaultReasoningEffort})</option>
                          {#each selectedCodexModel.supportedReasoningEfforts as effort}
                            <option value={effort.reasoningEffort}>{effort.reasoningEffort === "low" ? "Light (Low)" : effort.reasoningEffort}</option>
                          {/each}
                        </select>
                      </label>
                    {/if}
                  </div>
                {/if}
              {/if}
            </div>

            <div class="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                on:click={toggleVoiceRecord}
                title="Record Voice / Dictate"
                class="p-2 rounded-full hover:bg-slate-800 text-slate-300 transition active:scale-95 cursor-pointer"
              >
                <Mic class="w-4 h-4" />
              </button>
              <button
                type="button"
                disabled={sending || (!inputText.trim() && pendingAttachments.length === 0)}
                on:click={() => sendMessage()}
                class="p-2 sm:px-3.5 sm:py-1.5 rounded-full bg-cyan-500 hover:bg-cyan-400 disabled:opacity-50 text-slate-950 text-xs font-bold flex items-center gap-1.5 transition active:scale-[0.97] cursor-pointer"
                title="Send message"
              >
                {#if sending}
                  <Loader2 class="w-4 h-4 animate-spin" />
                {:else}
                  <Send class="w-4 h-4" />
                {/if}
                <span class="hidden sm:inline">Send</span>
              </button>
            </div>
          </div>
        </div>
      {/if}
    </div>
  </div>
</div>

{#if isVoiceSetupOpen}
  <div
    class="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
    role="dialog"
    aria-modal="true"
  >
    <div class="w-full max-w-md rounded-2xl bg-slate-900 border border-cyan-500/40 shadow-2xl p-5 space-y-4">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Radio class="w-4 h-4 text-emerald-400" />
          <h3 class="text-sm font-bold text-white">Voice Wake Setup ({personaName})</h3>
        </div>
        <button
          type="button"
          on:click={closeVoiceSetupModal}
          class="w-7 h-7 rounded-full bg-white/10 hover:bg-white/20 flex items-center justify-center text-slate-300 cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <p class="text-xs text-slate-300 leading-relaxed">
        Speak your wake phrase (e.g. <span class="font-semibold text-emerald-300">"Hey {personaName}"</span>)
        <strong>at least 3 times</strong> (up to 5x for best accuracy). Every detected STT variation is automatically saved as a trigger.
      </p>

      <div class="space-y-1.5">
        <label for="voice-setup-triggers" class="text-[11px] font-semibold text-slate-300 block">
          Active Trigger Aliases (auto-learned from voice training, comma-separated)
        </label>
        <input
          id="voice-setup-triggers"
          type="text"
          bind:value={setupTriggerInput}
          placeholder="e.g. Luna, hey luna, runa"
          class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-cyan-500"
        />
      </div>

      <div class="space-y-1.5">
        <label for="voice-setup-gender" class="text-[11px] font-semibold text-slate-300 block">
          Persona Voice &amp; Gender ({personaName})
        </label>
        <div class="flex items-center gap-2">
          <select
            id="voice-setup-gender"
            value={personaGender}
            on:change={handleSetupGenderChange}
            class="flex-1 px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-cyan-500"
          >
            <option value="neutral">Neutral (Default)</option>
            <option value="female">Female</option>
            <option value="male">Male</option>
          </select>
          <button
            type="button"
            on:click={() => {
              if ($stopRayBotVoice) $stopRayBotVoice();
              else void speakWakeReply(`Hello, I am ${personaName}. How can I help you today?`);
            }}
            class="px-3 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-cyan-300 border border-slate-700 cursor-pointer shrink-0"
          >
            {$stopRayBotVoice ? "Stop suara" : "Test TTS"}
          </button>
        </div>
      </div>

      <div class="p-3 rounded-xl bg-slate-950/70 border border-indigo-500/25 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="text-[11px] font-bold text-indigo-200">AI Voice Reply (RVC Keep-Warm Worker)</div>
            <div class="text-[10px] text-slate-400">
              Pakai model AI dari Soundboard (Cewek / Cowok) &amp; keep-warm di GPU agar balasan cepat.
            </div>
          </div>
          <button
            type="button"
            on:click={toggleRaybotAiVoice}
            class="px-2.5 py-1 rounded-lg text-[11px] font-bold border transition cursor-pointer shrink-0 {raybotAiVoiceEnabled
              ? 'bg-indigo-500 text-white border-indigo-400'
              : 'bg-slate-800 text-slate-300 border-slate-700 hover:text-white'}"
          >
            {raybotAiVoiceEnabled ? (raybotAiWarming ? "Warming..." : raybotAiReady ? "Aktif (Warm)" : "Aktif") : "Nonaktif"}
          </button>
        </div>

        {#if raybotAiModels.length > 0}
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
            <select
              value={raybotAiVoiceModelId}
              on:change={handleRaybotAiModelChange}
              class="sm:col-span-2 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs text-white outline-none"
            >
              {#each raybotAiModels as m}
                <option value={m.id}>
                  [{m.category === "male" ? "Cowok" : "Cewek"}] {m.name}
                </option>
              {/each}
            </select>
            <div class="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-xs">
              <span class="text-slate-400 text-[10px] shrink-0">Pitch</span>
              <input
                type="number"
                min="-12"
                max="12"
                step="1"
                bind:value={raybotAiVoicePitch}
                on:change={() => {
                  if (typeof localStorage !== "undefined") {
                    localStorage.setItem(RAYBOT_AI_VOICE_PITCH_KEY, String(raybotAiVoicePitch));
                  }
                }}
                class="w-full bg-transparent text-indigo-300 font-mono text-xs outline-none text-right"
              />
              <span class="text-slate-500 text-[10px]">st</span>
            </div>
          </div>
        {:else}
          <div class="text-[11px] text-amber-300/90">
            {raybotAiRuntimeReady
              ? "Download model AI (.pth) Cewek/Cowok dulu di Soundboard -> Voice Changer -> AI Voices."
              : "Siapkan AI Voice Runtime & download model di Soundboard -> Voice Changer -> AI Voices."}
          </div>
        {/if}

        {#if raybotAiError}
          <div class="text-[11px] text-rose-300">{raybotAiError}</div>
        {/if}
      </div>

      <div class="space-y-1.5">
        <label for="voice-setup-silence" class="text-[11px] font-semibold text-slate-300 block">
          Thinking Pause Threshold (Silence Before Sending)
        </label>
        <select
          id="voice-setup-silence"
          bind:value={wakeSilenceMs}
          on:change={() => {
            if (typeof localStorage !== "undefined") {
              localStorage.setItem(WAKE_SILENCE_MS_KEY, String(wakeSilenceMs));
            }
          }}
          class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white focus:outline-none focus:border-cyan-500"
        >
          <option value={1500}>1.5 sec (Fast / Short Commands)</option>
          <option value={2500}>2.5 sec (Balanced • Default)</option>
          <option value={4000}>4.0 sec (Relaxed / Thinking Pause)</option>
          <option value={5500}>5.5 sec (Long Sentences)</option>
        </select>
      </div>

      <div class="p-3.5 rounded-xl bg-slate-950/90 border {setupMatched
        ? 'border-emerald-500/50 bg-emerald-500/10'
        : 'border-slate-800'} space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div class="min-w-0">
            <span class="text-xs font-semibold block {setupMatched ? 'text-emerald-300' : 'text-slate-300'}">
              {#if setupSamples.length >= MAX_ENROLL_SAMPLES}
                5/5 Complete! All voice variations saved.
              {:else if setupMatched}
                {setupSamples.length}/5 Collected (Ready to save, or train up to 5x)
              {:else if setupListening}
                Listening ({setupSamples.length}/3 min)... say "Hey {personaName}"
              {:else}
                Voice Training ({setupSamples.length}/3 min, max 5x)
              {/if}
            </span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            {#if setupSamples.length > 0}
              <button
                type="button"
                on:click={resetVoiceSetupSamples}
                class="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-[11px] font-semibold text-slate-300 cursor-pointer"
              >
                Reset
              </button>
            {/if}
            <button
              type="button"
              on:click={startVoiceSetupTest}
              class="px-3 py-1.5 rounded-lg text-xs font-bold cursor-pointer transition {setupListening
                ? 'bg-amber-500/20 text-amber-300 border border-amber-400/40'
                : 'bg-cyan-500 hover:bg-cyan-400 text-slate-950'}"
            >
              {setupListening ? "Listening..." : setupSamples.length >= MAX_ENROLL_SAMPLES ? "Retrain" : "Start Training"}
            </button>
          </div>
        </div>

        <!-- Live Mic Audio Visualization Bars -->
        <div class="h-9 rounded-lg bg-slate-900/90 border border-slate-800/90 px-2.5 flex items-center justify-center gap-1 overflow-hidden">
          {#each setupVoiceLevels as lvl, i (i)}
            <div
              class="w-1 rounded-full transition-all duration-75 {setupListening
                ? lvl > 25
                  ? 'bg-emerald-400'
                  : 'bg-cyan-500/70'
                : 'bg-slate-700/60'}"
              style="height: {setupListening ? Math.max(12, lvl) : 12}%;"
            ></div>
          {/each}
        </div>

        <!-- 5-step progress bars -->
        <div class="grid grid-cols-5 gap-1.5">
          {#each [0, 1, 2, 3, 4] as idx}
            <div class="h-1.5 rounded-full transition-all {idx < setupSamples.length
              ? idx < 3
                ? 'bg-emerald-400'
                : 'bg-cyan-400'
              : 'bg-slate-800'}"></div>
          {/each}
        </div>

        {#if setupSamples.length > 0}
          <div class="flex flex-wrap gap-1.5 pt-0.5">
            {#each setupSamples as smp, i}
              <span class="px-2 py-0.5 rounded-md bg-emerald-500/15 border border-emerald-500/35 text-[10px] font-mono text-emerald-300">
                #{i + 1}: "{smp}"
              </span>
            {/each}
          </div>
        {/if}

        {#if setupLastHeard}
          <p class="text-[11px] text-slate-400">
            Last detected: <span class="text-slate-200 font-medium">"{setupLastHeard}"</span>
          </p>
        {/if}
        {#if setupError}
          <p class="text-[11px] text-rose-400">{setupError}</p>
        {/if}
      </div>

      <div class="flex items-center justify-end gap-2 pt-1">
        <button
          type="button"
          on:click={closeVoiceSetupModal}
          class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-300 cursor-pointer"
        >
          Cancel
        </button>
        <button
          type="button"
          disabled={!setupMatched}
          on:click={saveAndEnableVerifiedVoice}
          class="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-40 text-slate-950 text-xs font-bold cursor-pointer transition"
        >
          Save &amp; Enable
        </button>
      </div>
    </div>
  </div>
{/if}

{#if lightboxImage}
  <button
    type="button"
    on:click={() => (lightboxImage = null)}
    class="fixed inset-0 z-50 bg-black/85 flex items-center justify-center p-6 cursor-pointer"
  >
    <img src={lightboxImage} alt="Preview" class="max-w-full max-h-full rounded-xl shadow-2xl" />
  </button>
{/if}
