<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { marked } from "marked";
  import { raydropApi, type AiMcpConfig } from "../utils/tauri-ipc";
  import { cloudMyDevices, appSettings } from "../stores/state";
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

  interface RaybotMessage {
    id: string;
    session_id: string;
    role: "user" | "assistant";
    content: string;
    attachments: RaybotAttachment[];
    created_at: number;
  }

  interface RaybotSendResult {
    user_message: RaybotMessage;
    assistant_message: RaybotMessage;
    session: RaybotSession;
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
  let sending = false;
  let errorMsg = "";

  let personaName = "RayBot";
  let personaAvatar = "";
  let personaModel = "";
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
  let localBridges: Array<{
    id: string;
    name: string;
    port: number;
    api_key: string;
    default_model: string;
    available_models?: string[];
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
          } catch (_) {}
        }
        const list = [...(found?.available_models || [])];
        if (found?.default_model && !list.includes(found.default_model)) {
          list.unshift(found.default_model);
        }
        chatAvailableModels = list;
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
    const next: AiMcpConfig = { ...aiConfig, llm_provider: providerKey };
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
      next.llm_model = chatAvailableModels[0];
    }
    await saveQuickAiConfig(next);
  }

  async function selectChatModel(model: string) {
    if (!model) return;
    if (!aiConfig) {
      aiConfig = await raydropApi.getAiMcpConfig();
    }
    showModelPicker = false;
    await saveQuickAiConfig({ ...aiConfig, llm_model: model });
  }

  function applyAiConfig(cfg: Partial<AiMcpConfig> | null | undefined) {
    if (!cfg) return;
    if ("llm_provider" in cfg && "llm_model" in cfg) {
      aiConfig = cfg as AiMcpConfig;
    }
    personaName = (cfg.persona_name || "RayBot").trim() || "RayBot";
    personaAvatar = cfg.persona_avatar || "";
    personaModel = cfg.llm_model || "";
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

  onMount(() => {
    loadSessions(true);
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
    return () => {
      window.removeEventListener("raybot-config-updated", onCfgUpdated);
      if (unlistenChatUpdated) unlistenChatUpdated();
      if (unlistenAiCfg) unlistenAiCfg();
      if (recordTimer) clearInterval(recordTimer);
    };
  });

  async function selectSession(id: string) {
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
    cancelVoiceRecord();
  });

  function removeAttachment(idx: number) {
    pendingAttachments = pendingAttachments.filter((_, i) => i !== idx);
  }

  async function sendMessage(overrideText?: string) {
    const text = (overrideText ?? inputText).trim();
    if (!text && pendingAttachments.length === 0) return;
    if (sending) return;

    if (!activeSessionId) {
      await createNewChat();
    }
    if (!activeSessionId) return;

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
    errorMsg = "";
    try {
      const useRemote =
        targetDeviceId && targetDeviceId !== $appSettings.device_id;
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
          });
      messages = [
        ...messages.filter((m) => m.id !== tempId),
        res.user_message,
        res.assistant_message,
      ];
      sessions = [
        res.session,
        ...sessions.filter((s) => s.id !== res.session.id),
      ];
      await scrollToBottom();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      sending = false;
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
          title="Daftar Chat"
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
              class="max-w-[80%] rounded-2xl px-4 py-3 text-xs space-y-2 {msg.role === 'user'
                ? 'bg-cyan-600/25 border border-cyan-500/35 text-white'
                : 'bg-slate-900/90 border border-slate-800 text-slate-100'}"
            >
              {#if msg.role === "assistant"}
                <div class="inline-flex items-center gap-1.5 text-[11px] font-extrabold tracking-wide text-emerald-300">{personaName}</div>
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

              {#if msg.content}
                {#if msg.role === "assistant"}
                  <div class="markdown-body max-w-none break-words">
                    {@html renderMarkdown(msg.content)}
                  </div>
                {:else}
                  <div class="whitespace-pre-wrap text-[13px] leading-relaxed break-words">{msg.content}</div>
                {/if}
              {/if}
              <div class="text-[10px] text-slate-400/80 text-right">{formatTime(msg.created_at)}</div>
            </div>
          </div>
        {/each}

        {#if sending}
          <div class="flex justify-start">
            <div class="px-4 py-3 rounded-2xl bg-slate-900/90 border border-slate-800 text-xs text-cyan-300 flex items-center gap-2">
              <Loader2 class="w-4 h-4 animate-spin" />
              <span>RayBot is thinking &amp; running tools...</span>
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

              {#if !targetDeviceId && aiConfig}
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
                      <div class="max-h-44 overflow-y-auto space-y-1 pr-0.5">
                        {#each (chatAvailableModels.includes(aiConfig.llm_model) ? chatAvailableModels : [aiConfig.llm_model, ...chatAvailableModels].filter(Boolean)) as m}
                          <button
                            type="button"
                            on:click={() => selectChatModel(m)}
                            class="w-full px-2.5 py-1.5 rounded-xl text-left text-xs font-mono flex items-center justify-between gap-2 transition cursor-pointer {aiConfig.llm_model === m
                              ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-500/40'
                              : 'bg-slate-950/60 hover:bg-slate-800 text-slate-300 border border-transparent'}"
                          >
                            <span class="truncate">{m}</span>
                            {#if aiConfig.llm_model === m}
                              <Check class="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                            {/if}
                          </button>
                        {/each}
                      </div>
                    </div>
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

{#if lightboxImage}
  <button
    type="button"
    on:click={() => (lightboxImage = null)}
    class="fixed inset-0 z-50 bg-black/85 flex items-center justify-center p-6 cursor-pointer"
  >
    <img src={lightboxImage} alt="Preview" class="max-w-full max-h-full rounded-xl shadow-2xl" />
  </button>
{/if}
