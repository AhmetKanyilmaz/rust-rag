import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent } from "react";
import {
  ArrowUp,
  Check,
  Clipboard,
  Download,
  FolderPlus,
  FilePlus2,
  Menu,
  Paperclip,
  PanelRight,
  Pencil,
  RotateCcw,
  ShieldCheck,
  Sun,
  Moon,
  Trash2,
  X,
} from "lucide-react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

import { DocumentsPanel } from "./components/DocumentsPanel";
import { MarkdownAnswer } from "./components/MarkdownAnswer";
import { ModelsPanel } from "./components/ModelsPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { SetupWizard } from "./components/SetupWizard";
import { Sidebar } from "./components/Sidebar";
import { SourcePanel } from "./components/SourcePanel";
import { bridge, isBrowserPreview } from "./lib/bridge";
import { providerLabel, translate } from "./lib/i18n";
import type {
  AppSettings,
  ChatEvent,
  Citation,
  ConversationMessage,
  CustomPerformanceTuning,
  DocumentChunkPreview,
  EmbeddingModelStatus,
  HardwareRecommendations,
  IndexProgress,
  IndexedDocument,
  LocalModelInfo,
  ModelDownloadEvent,
  Page,
  PerformanceProfile,
  ProviderStatus,
  SettingsResponse,
  SystemOverview,
  Workspace,
} from "./types";

type ConversationTurn = {
  id: string;
  userMessageId: string;
  question: string;
  answer: string;
  citations: Citation[];
  insufficientEvidence: boolean;
  streaming: boolean;
  status: ConversationMessage["status"];
  error: string | null;
  generationId: string;
  nativeStage?: "nativeLoading" | "nativeGenerating";
};

type Conversation = {
  id: string;
  title: string;
  turns: ConversationTurn[];
};

const initialSettings: AppSettings = {
  locale: "en",
  setupCompleted: false,
  provider: "ollama",
  model: "qwen2.5:3b",
  endpoint: "http://127.0.0.1:11434",
  nativeModelPath: null,
  nativeThreads: null,
  nativeThinking: false,
  nativeContextWindow: 4096,
  embeddingModel: "multilingual-e5-small",
  topK: 5,
  contextTokenBudget: 4096,
  contextWindow: 8192,
  maxOutputTokens: 512,
  temperature: 0.2,
  offlineMode: true,
  performanceProfile: "balanced",
  customContextTokens: null,
  customEmbeddingBatchSize: null,
  customGpuLayers: null,
};

export default function App() {
  const [settings, setSettings] = useState(initialSettings);
  const [settingsResponse, setSettingsResponse] =
    useState<SettingsResponse | null>(null);
  const [documents, setDocuments] = useState<IndexedDocument[]>([]);
  const [models, setModels] = useState<EmbeddingModelStatus[]>([]);
  const [systemOverview, setSystemOverview] = useState<SystemOverview | null>(
    null,
  );
  const [hardware, setHardware] = useState<HardwareRecommendations | null>(null);
  const [localModels, setLocalModels] = useState<LocalModelInfo[]>([]);
  const [modelDownload, setModelDownload] =
    useState<ModelDownloadEvent | null>(null);
  const [page, setPage] = useState<Page>("chat");
  const [collapsed, setCollapsed] = useState(false);
  const [dark, setDark] = useState(true);
  const [chats, setChats] = useState<Conversation[]>([]);
  const [activeChatId, setActiveChatId] = useState<string | null>(null);
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string | null>(
    null,
  );
  const [conversationSearch, setConversationSearch] = useState("");
  const [documentSearch, setDocumentSearch] = useState("");
  const [documentSort, setDocumentSort] = useState("filename");
  const [documentType, setDocumentType] = useState("");
  const [question, setQuestion] = useState("");
  const [activeModel, setActiveModel] = useState(initialSettings.model);
  const [availableProviderModels, setAvailableProviderModels] = useState<
    string[]
  >([]);
  const [remoteConfirmed, setRemoteConfirmed] = useState(false);
  const [selectedDocument, setSelectedDocument] =
    useState<IndexedDocument | null>(null);
  const [documentPreview, setDocumentPreview] = useState<
    DocumentChunkPreview[]
  >([]);
  const [selectedSourceId, setSelectedSourceId] = useState<string | null>(null);
  const [indexProgress, setIndexProgress] = useState<IndexProgress | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [providerStatus, setProviderStatus] =
    useState<ProviderStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [modelError, setModelError] = useState<string | null>(null);
  const [showSources, setShowSources] = useState(true);
  const [copiedTurnId, setCopiedTurnId] = useState<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const documentRequestId = useRef(0);
  const conversationRequestId = useRef(0);
  const conversationLoadId = useRef(0);
  const activeWorkspaceRef = useRef(activeWorkspaceId);
  activeWorkspaceRef.current = activeWorkspaceId;

  const activeChat = chats.find((chat) => chat.id === activeChatId) ?? null;
  const isGenerating = chats.some((chat) =>
    chat.turns.some((turn) => turn.streaming),
  );
  const t = useCallback(
    (key: Parameters<typeof translate>[1]) => translate(settings.locale, key),
    [settings.locale],
  );

  const refreshDocuments = useCallback(async () => {
    const requestId = ++documentRequestId.current;
    if (!activeWorkspaceId) {
      setDocuments([]);
      return;
    }
    try {
      const nextDocuments = await bridge.listDocuments(
          activeWorkspaceId,
          documentSearch,
          documentSort,
          false,
          documentType || null,
        );
      if (requestId === documentRequestId.current) setDocuments(nextDocuments);
    } catch (reason) {
      if (requestId === documentRequestId.current) {
        setError(messageOf(reason, t("error")));
      }
    }
  }, [activeWorkspaceId, documentSearch, documentSort, documentType, t]);

  const importPaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      if (!activeWorkspaceId) {
        setError(t("workspaceUnavailable"));
        return;
      }
      setError(null);
      try {
        const results = await bridge.indexDocuments(
          paths,
          activeWorkspaceId,
          (progress) => setIndexProgress(progress),
        );
        await refreshDocuments();
        const failed = results.filter((result) => result.status === "failed");
        if (failed.length > 0) {
          setError(
            `${t("uploadFailed")} ${failed
              .map((result) => `${result.filename}: ${result.error}`)
              .join(" · ")}`,
          );
        }
      } catch (reason) {
        setError(messageOf(reason, t("uploadFailed")));
      } finally {
        setIndexProgress(null);
      }
    },
    [activeWorkspaceId, refreshDocuments, t],
  );

  const refreshModels = useCallback(async () => {
    try {
      setModels(await bridge.listEmbeddingModels());
    } catch (reason) {
      setError(messageOf(reason, t("error")));
    }
  }, [t]);

  const refreshSystemOverview = useCallback(async () => {
    try {
      const overview = await bridge.getSystemOverview();
      setSystemOverview(overview);
      setLocalModels(overview?.installedModels ?? []);
    } catch (reason) {
      setModelError(messageOf(reason, t("modelLibraryError")));
    }
  }, [t]);

  const refreshSettings = useCallback(async () => {
    try {
      const response = await bridge.getSettings();
      setSettingsResponse(response);
      setSettings(settingsFromResponse(response));
      setActiveModel(response.model);
    } catch (reason) {
      setError(messageOf(reason, t("error")));
    }
  }, [t]);

  const refreshHardware = useCallback(async () => {
    try {
      const custom =
        settings.performanceProfile === "custom"
          ? {
              contextTokens: settings.customContextTokens,
              embeddingBatchSize: settings.customEmbeddingBatchSize,
              gpuLayers: settings.customGpuLayers,
            }
          : undefined;
      // Read-only: fetching recommendations never changes the active profile.
      setHardware(
        await bridge.getHardwareRecommendations(
          settings.performanceProfile,
          custom,
        ),
      );
    } catch (reason) {
      setModelError(messageOf(reason, t("performanceError")));
    }
  }, [
    settings.performanceProfile,
    settings.customContextTokens,
    settings.customEmbeddingBatchSize,
    settings.customGpuLayers,
    t,
  ]);

  const refreshWorkspaces = useCallback(async () => {
    try {
      const available = await bridge.listWorkspaces();
      setWorkspaces(available);
      setActiveWorkspaceId((current) =>
        current && available.some((workspace) => workspace.id === current)
          ? current
          : available.find((workspace) => workspace.id === "default")?.id ??
            available[0]?.id ??
            null,
      );
    } catch (reason) {
      setError(messageOf(reason, t("error")));
    }
  }, [t]);

  const refreshConversations = useCallback(async () => {
    const requestId = ++conversationRequestId.current;
    if (!activeWorkspaceId) {
      setChats([]);
      setActiveChatId(null);
      return;
    }
    try {
      const summaries = await bridge.listConversations(
        activeWorkspaceId,
        conversationSearch,
      );
      if (requestId !== conversationRequestId.current) return;
      setChats((current) => {
        const existing = new Map(current.map((chat) => [chat.id, chat]));
        return summaries.map((summary) => ({
          id: summary.id,
          title: summary.title,
          turns: existing.get(summary.id)?.turns ?? [],
        }));
      });
    } catch (reason) {
      if (requestId === conversationRequestId.current) {
        setError(messageOf(reason, t("error")));
      }
    }
  }, [activeWorkspaceId, conversationSearch, t]);

  useEffect(() => {
    void Promise.all([
      refreshSettings(),
      refreshModels(),
      refreshSystemOverview(),
      refreshWorkspaces(),
    ])
      .catch((reason: unknown) => setError(messageOf(reason, t("error"))))
      .finally(() => setLoading(false));
  }, [refreshModels, refreshSettings, refreshSystemOverview, refreshWorkspaces, t]);

  useEffect(() => {
    if (!activeWorkspaceId) return;
    setActiveChatId(null);
    setSelectedDocument(null);
    void refreshDocuments();
  }, [activeWorkspaceId, refreshDocuments]);

  useEffect(() => {
    const timer = window.setTimeout(() => void refreshConversations(), 180);
    return () => window.clearTimeout(timer);
  }, [conversationSearch, refreshConversations]);

  useEffect(() => {
    if (!loading) void refreshSystemOverview();
  }, [loading, settings.provider, settings.endpoint, refreshSystemOverview]);

  useEffect(() => {
    if (!loading) void refreshHardware();
  }, [loading, refreshHardware]);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  useEffect(() => {
    setActiveModel(settings.model);
    setRemoteConfirmed(false);
  }, [settings.model, settings.provider, settings.endpoint, settings.offlineMode]);

  useEffect(() => {
    if (!activeChatId || page !== "chat") return;
    setSelectedSourceId(null);
    setShowSources(true);
  }, [activeChatId, page]);

  useEffect(() => {
    if (!selectedDocument || !activeWorkspaceId) {
      setDocumentPreview([]);
      return;
    }
    let active = true;
    void bridge
      .previewDocument(activeWorkspaceId, selectedDocument.documentId)
      .then((preview) => {
        if (active) setDocumentPreview(preview);
      })
      .catch((reason: unknown) => {
        if (active) setError(messageOf(reason, t("error")));
      });
    return () => {
      active = false;
    };
  }, [activeWorkspaceId, selectedDocument, t]);

  useEffect(() => {
    if (
      page !== "chat" ||
      isBrowserPreview ||
      settings.provider !== "ollama" ||
      endpointIsRemote(settings.endpoint)
    ) {
      setAvailableProviderModels([]);
      return;
    }
    let active = true;
    void invoke<string[]>("list_provider_models", { confirmRemote: false })
      .then((available) => {
        if (active) setAvailableProviderModels(available);
      })
      .catch((reason: unknown) => {
        if (active) {
          setAvailableProviderModels([]);
          setError(messageOf(reason, t("error")));
        }
      });
    return () => {
      active = false;
    };
  }, [page, settings.endpoint, settings.provider, t]);

  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop") {
          void importPaths(event.payload.paths);
        }
      })
      .then((stop) => {
        unlisten = stop;
      })
      .catch((reason: unknown) => setError(messageOf(reason, t("error"))));
    return () => unlisten?.();
  }, [importPaths, t]);

  useEffect(() => {
    const resizeTextarea = () => {
      const textarea = textareaRef.current;
      if (!textarea) return;
      textarea.style.height = "auto";
      textarea.style.height = `${Math.min(textarea.scrollHeight, 180)}px`;
    };
    resizeTextarea();
  }, [question]);

  const updateSettings = (next: AppSettings) => {
    setSettings(next);
    setSaveError(null);
  };

  const saveSettings = async (next: AppSettings, apiKey?: string) => {
    setSaving(true);
    setSaveError(null);
    try {
      const response = await bridge.saveSettings(next, apiKey);
      setSettingsResponse(response);
      setSettings(settingsFromResponse(response));
    } catch (reason) {
      const message = isBrowserPreview
        ? t("previewUnavailable")
        : messageOf(reason, t("error"));
      setSaveError(message);
      throw new Error(message);
    } finally {
      setSaving(false);
    }
  };

  const removeApiKey = async () => {
    await bridge.removeApiKey();
    await refreshSettings();
  };

  const applyPerformanceProfile = async (
    profile: PerformanceProfile,
    custom?: CustomPerformanceTuning,
  ) => {
    const response = await bridge.applyPerformanceProfile(profile, custom);
    setHardware(response);
    // Reload so the effective context budget and saved profile are reflected.
    await refreshSettings();
  };

  const releaseEmbeddingModels = async () =>
    bridge.releaseEmbeddingRuntime();

  const checkProvider = async (confirmRemote: boolean) => {
    setProviderStatus(await bridge.checkProvider(confirmRemote));
  };

  const completeSetup = async (next: AppSettings, apiKey?: string) => {
    await saveSettings(next, apiKey);
    setPage(next.provider === "ollama" ? "models" : "chat");
    await refreshSystemOverview();
  };

  const createWorkspace = async () => {
    const name = window.prompt(t("workspaceNamePrompt"));
    if (!name?.trim()) return;
    try {
      const workspace = await bridge.createWorkspace(name.trim());
      await refreshWorkspaces();
      setActiveWorkspaceId(workspace.id);
    } catch (reason) {
      setError(messageOf(reason, t("workspaceActionFailed")));
    }
  };

  const renameWorkspace = async () => {
    const workspace = workspaces.find((item) => item.id === activeWorkspaceId);
    if (!workspace || workspace.id === "default") return;
    const name = window.prompt(t("workspaceNamePrompt"), workspace.name);
    if (!name?.trim()) return;
    try {
      await bridge.renameWorkspace(workspace.id, name.trim());
      await refreshWorkspaces();
    } catch (reason) {
      setError(messageOf(reason, t("workspaceActionFailed")));
    }
  };

  const deleteWorkspace = async () => {
    const workspace = workspaces.find((item) => item.id === activeWorkspaceId);
    if (!workspace || workspace.id === "default") return;
    if (!window.confirm(t("confirmDeleteWorkspace"))) return;
    try {
      await bridge.deleteWorkspace(workspace.id);
      await refreshWorkspaces();
    } catch (reason) {
      setError(messageOf(reason, t("workspaceActionFailed")));
    }
  };

  const backupWorkspace = async () => {
    if (!activeWorkspaceId) return;
    try {
      const path = await bridge.chooseExportPath(
        "rust-rag-workspace.zip",
        "zip",
      );
      if (path) await bridge.backupWorkspace(activeWorkspaceId, path);
    } catch (reason) {
      setError(messageOf(reason, t("backupFailed")));
    }
  };

  const restoreWorkspace = async () => {
    try {
      const path = await bridge.chooseBackupFile();
      if (!path) return;
      const name = window.prompt(t("restoreWorkspaceName"));
      if (!name?.trim()) return;
      const restored = await bridge.restoreWorkspace(
        crypto.randomUUID(),
        name.trim(),
        path,
      );
      await refreshWorkspaces();
      setActiveWorkspaceId(restored.id);
    } catch (reason) {
      setError(messageOf(reason, t("restoreFailed")));
    }
  };

  const exportConversation = async (
    conversationId: string,
    format: "markdown" | "json",
  ) => {
    if (!activeWorkspaceId) return;
    try {
      const extension = format === "markdown" ? "md" : "json";
      const path = await bridge.chooseExportPath(
        `conversation.${extension}`,
        extension,
      );
      if (!path) return;
      const contents = await bridge.exportConversation(
        activeWorkspaceId,
        conversationId,
        format,
      );
      await bridge.writeExportFile(path, contents, extension);
    } catch (reason) {
      setError(messageOf(reason, t("exportFailed")));
    }
  };

  const renameConversation = async (conversationId: string) => {
    if (!activeWorkspaceId) return;
    const conversation = chats.find((chat) => chat.id === conversationId);
    const title = window.prompt(
      t("conversationNamePrompt"),
      conversation?.title,
    );
    if (!title?.trim()) return;
    try {
      await bridge.renameConversation(
        activeWorkspaceId,
        conversationId,
        title.trim(),
      );
      await refreshConversations();
    } catch (reason) {
      setError(messageOf(reason, t("conversationActionFailed")));
    }
  };

  const deleteConversation = async (conversationId: string) => {
    if (!activeWorkspaceId || !window.confirm(t("confirmDeleteConversation"))) {
      return;
    }
    try {
      await bridge.deleteConversation(activeWorkspaceId, conversationId);
      setChats((current) => current.filter((chat) => chat.id !== conversationId));
      if (activeChatId === conversationId) setActiveChatId(null);
    } catch (reason) {
      setError(messageOf(reason, t("conversationActionFailed")));
    }
  };

  const loadConversation = async (conversationId: string) => {
    if (!activeWorkspaceId) return;
    const workspaceId = activeWorkspaceId;
    const requestId = ++conversationLoadId.current;
    setActiveChatId(conversationId);
    setPage("chat");
    const currentChat = chats.find((chat) => chat.id === conversationId);
    if (currentChat?.turns.length) return;
    try {
      const messages = await bridge.getConversationMessages(
        workspaceId,
        conversationId,
      );
      if (
        requestId !== conversationLoadId.current ||
        activeWorkspaceRef.current !== workspaceId
      ) {
        return;
      }
      setChats((current) =>
        current.map((chat) =>
          chat.id === conversationId
            ? {
                ...chat,
                turns: turnsFromMessages(messages),
              }
            : chat,
        ),
      );
    } catch (reason) {
      setError(messageOf(reason, t("conversationActionFailed")));
    }
  };

  const editTurn = async (turn: ConversationTurn) => {
    const revised = window.prompt(t("editQuestionPrompt"), turn.question);
    if (revised === null || !revised.trim()) return;
    await sendQuestion(revised, true, turn.userMessageId);
  };

  const startModelDownload = async (
    modelId: string,
    kind: "embedding" | "ollama",
  ) => {
    setModelError(null);
    if (settings.offlineMode) {
      setModelError(t("offlineDownloadBlocked"));
      return;
    }
    try {
      await bridge.startModelDownload(modelId, kind, (progress) => {
        setModelDownload(progress);
        if (progress.status === "completed") {
          if (kind === "embedding") void refreshModels();
          else void refreshSystemOverview();
        }
        if (progress.status === "error") {
          setModelError(progress.error ?? t("downloadFailed"));
        }
      });
    } catch (reason) {
      setModelError(messageOf(reason, t("downloadFailed")));
    }
  };

  const cancelModelDownload = async (requestId: string) => {
    try {
      await bridge.cancelModelDownload(requestId);
      setModelDownload((current) =>
        current?.requestId === requestId
          ? { ...current, status: "cancelled" }
          : current,
      );
    } catch (reason) {
      setModelError(messageOf(reason, t("error")));
    }
  };

  const selectGenerationModel = async (model: LocalModelInfo) => {
    const next: AppSettings = {
      ...settings,
      provider: "ollama",
      model: model.name,
      endpoint:
        settings.provider === "ollama"
          ? settings.endpoint
          : "http://127.0.0.1:11434",
      offlineMode: true,
    };
    try {
      await saveSettings(next);
      await refreshSystemOverview();
    } catch (reason) {
      setModelError(messageOf(reason, t("error")));
    }
  };

  const removeLocalModel = async (model: LocalModelInfo) => {
    if (!window.confirm(`${t("deleteModel")} ${model.name}?`)) return;
    try {
      await bridge.deleteLocalModel(model.name);
      await refreshSystemOverview();
    } catch (reason) {
      setModelError(messageOf(reason, t("error")));
    }
  };

  const removeEmbeddingCache = async (model: EmbeddingModelStatus) => {
    if (!window.confirm(t("confirmDeleteEmbedding"))) return;
    try {
      await bridge.deleteEmbeddingModelCache(model.id);
      await refreshModels();
    } catch (reason) {
      setModelError(messageOf(reason, t("error")));
    }
  };

  const selectEmbeddingModel = async (model: EmbeddingModelStatus) => {
    const confirmReindex =
      documents.length > 0 && window.confirm(t("reindexConfirm"));
    if (documents.length > 0 && !confirmReindex) return;
    try {
      await bridge.selectEmbeddingModel(model.id, confirmReindex);
      await Promise.all([refreshSettings(), refreshModels()]);
    } catch (reason) {
      setModelError(messageOf(reason, t("error")));
    }
  };

  const verifyEmbeddingModel = async (
    model: EmbeddingModelStatus,
  ): Promise<boolean> => {
    try {
      return await bridge.verifyEmbeddingModel(model.id);
    } catch (reason) {
      const message = messageOf(reason, t("error"));
      setModelError(message);
      throw new Error(message);
    }
  };

  async function chooseFiles() {
    if (isBrowserPreview) {
      setPage("documents");
      setError(t("previewNotice"));
      return;
    }
    try {
      await importPaths(await bridge.selectFiles());
    } catch (reason) {
      setError(messageOf(reason, t("uploadFailed")));
    }
  }

  function previewFileSelected() {
    setError(t("previewNotice"));
  }

  async function deleteDocument(document: IndexedDocument) {
    if (!window.confirm(t("confirmDelete"))) return;
    if (!activeWorkspaceId) return;
    setError(null);
    try {
      await bridge.deleteDocument(activeWorkspaceId, document.documentId);
      setDocuments((current) =>
        current.filter((entry) => entry.documentId !== document.documentId),
      );
      if (selectedDocument?.documentId === document.documentId) {
        setSelectedDocument(null);
      }
    } catch (reason) {
      setError(`${t("deleteFailed")} ${messageOf(reason, t("error"))}`);
    }
  }

  async function reindexDocument(document: IndexedDocument) {
    if (!activeWorkspaceId) return;
    try {
      const result = await bridge.reindexDocument(
        activeWorkspaceId,
        document.documentId,
      );
      if (result.status === "failed") {
        setError(`${t("reindexFailed")} ${result.error ?? ""}`);
      }
      await refreshDocuments();
    } catch (reason) {
      setError(messageOf(reason, t("reindexFailed")));
    }
  }

  async function openOriginalDocument(document: IndexedDocument) {
    if (!activeWorkspaceId) return;
    try {
      await bridge.openOriginalDocument(activeWorkspaceId, document.documentId);
    } catch (reason) {
      setError(messageOf(reason, t("sourceUnavailable")));
    }
  }

  function startNewChat() {
    setPage("chat");
    setActiveChatId(null);
    setSelectedSourceId(null);
    setQuestion("");
    setRemoteConfirmed(false);
    requestAnimationFrame(() => textareaRef.current?.focus());
  }

  function updateTurn(
    chatId: string,
    turnId: string,
    update: (turn: ConversationTurn) => ConversationTurn,
  ) {
    setChats((current) =>
      current.map((chat) =>
        chat.id !== chatId
          ? chat
          : {
              ...chat,
              turns: chat.turns.map((turn) =>
                turn.id === turnId ? update(turn) : turn,
              ),
            },
      ),
    );
  }

  async function sendQuestion(
    questionValue: string,
    replaceLast = false,
    editMessageId?: string,
  ) {
    const value = questionValue.trim();
    if (!value || isGenerating || !activeWorkspaceId) return;
    let priorChat = activeChat;
    if (!priorChat) {
      try {
        const created = await bridge.createConversation(activeWorkspaceId);
        priorChat = { id: created.id, title: created.title, turns: [] };
        setChats((current) => [priorChat!, ...current]);
      } catch (reason) {
        setError(messageOf(reason, t("conversationActionFailed")));
        return;
      }
    }
    const chatId = priorChat.id;
    const editIndex = editMessageId
      ? priorChat.turns.findIndex((turn) => turn.userMessageId === editMessageId)
      : -1;
    const priorTurns = editIndex >= 0
      ? priorChat.turns.slice(0, editIndex)
      : replaceLast
        ? priorChat.turns.slice(0, -1)
        : [...priorChat.turns];
    const userMessageId = editMessageId ?? crypto.randomUUID();
    const turnId = crypto.randomUUID();
    const generationId = crypto.randomUUID();
    const turn: ConversationTurn = {
      id: turnId,
      userMessageId,
      question: value,
      answer: "",
      citations: [],
      insufficientEvidence: false,
      streaming: true,
      status: "streaming",
      error: null,
      generationId,
    };
    const nextTurns = [...priorTurns, turn];
    setChats((current) => {
      const exists = current.some((chat) => chat.id === chatId);
      if (!exists) {
        return [
          {
            id: chatId,
            title: priorChat!.title === "New conversation"
              ? value.slice(0, 48)
              : priorChat!.title,
            turns: nextTurns,
          },
          ...current,
        ];
      }
      return current.map((chat) =>
        chat.id === chatId ? { ...chat, turns: nextTurns } : chat,
      );
    });
    setActiveChatId(chatId);
    setPage("chat");
    setQuestion("");
    setError(null);

    try {
      await bridge.startChat(
        {
          generationId,
          workspaceId: activeWorkspaceId,
          conversationId: chatId,
          userMessageId,
          assistantMessageId: turnId,
          editMessageId: editMessageId ?? null,
          question: value,
          confirmRemote: !endpointIsRemote(settings.endpoint) || remoteConfirmed,
          model: activeModel,
          provider: settings.provider,
        },
        (event) => handleChatEvent(event, chatId, turnId),
      );
    } catch (reason) {
      const message = messageOf(reason, t("error"));
      updateTurn(chatId, turnId, (current) => ({
        ...current,
        streaming: false,
        error: message,
      }));
      setError(message);
    }
  }

  function handleChatEvent(event: ChatEvent, chatId: string, turnId: string) {
    switch (event.kind) {
      case "nativeLoading":
      case "nativeGenerating": {
        const nativeStage = event.kind;
        updateTurn(chatId, turnId, (turn) => ({ ...turn, nativeStage }));
        break;
      }
      case "text":
        updateTurn(chatId, turnId, (turn) => ({
          ...turn,
          answer: turn.answer + event.text,
        }));
        break;
      case "completed":
        updateTurn(chatId, turnId, (turn) => ({
          ...turn,
          answer: event.answer.answer || turn.answer || t("emptyAnswer"),
          citations: event.answer.citations,
          insufficientEvidence: event.answer.insufficientEvidence,
          streaming: false,
          status: "complete",
        }));
        setRemoteConfirmed(false);
        void refreshConversations();
        break;
      case "stopped":
        updateTurn(chatId, turnId, (turn) => ({
          ...turn,
          streaming: false,
          status: "cancelled",
        }));
        setRemoteConfirmed(false);
        void refreshConversations();
        break;
      case "error":
        updateTurn(chatId, turnId, (turn) => ({
          ...turn,
          streaming: false,
          status: "error",
          error: event.error,
        }));
        setError(event.error);
        setRemoteConfirmed(false);
        void refreshConversations();
        break;
    }
  }

  async function stopGeneration() {
    const generation = chats.flatMap((chat) => chat.turns).find((turn) => turn.streaming);
    if (!generation) return;
    try {
      await bridge.cancelChat(generation.generationId);
    } catch (reason) {
      setError(messageOf(reason, t("error")));
    }
  }

  async function retryLastTurn() {
    if (!activeChat?.turns.length || isGenerating) return;
    const last = activeChat.turns.at(-1);
    if (!last) return;
    await sendQuestion(last.question, true, last.userMessageId);
  }

  async function copyAnswer(turn: ConversationTurn) {
    try {
      await navigator.clipboard.writeText(turn.answer);
      setCopiedTurnId(turn.id);
      window.setTimeout(() => setCopiedTurnId(null), 1_500);
    } catch {
      setError(t("copiedError"));
    }
  }

  function submitQuestion(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void sendQuestion(question);
  }

  const onQuestionKeyDown = (
    event: KeyboardEvent<HTMLTextAreaElement>,
  ) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void sendQuestion(question);
    }
  };

  const sourceCitations = useMemo(
    () => activeChat?.turns.at(-1)?.citations ?? [],
    [activeChat],
  );
  const selectedPreviewFilename =
    page === "documents" ? selectedDocument?.filename ?? null : null;

  if (loading) {
    return (
      <main className="loading-screen" aria-live="polite">
        <div className="brand-mark"><ShieldCheck size={19} /></div>
        <span>{t("loading")}</span>
      </main>
    );
  }

  return (
    <div
      className={`app-shell ${collapsed ? "app-shell-collapsed" : ""} ${
        showSources ? "with-sources" : ""
      }`}
    >
      <Sidebar
        page={page}
        chats={chats.map(({ id, title }) => ({ id, title }))}
        activeChatId={activeChatId}
        settings={settings}
        collapsed={collapsed}
        conversationSearch={conversationSearch}
        onPageChange={setPage}
        onConversationSearchChange={setConversationSearch}
        onNewChat={startNewChat}
        onSelectChat={(id) => {
          void loadConversation(id);
          setSelectedSourceId(null);
        }}
        onRenameChat={(id) => void renameConversation(id)}
        onDeleteChat={(id) => void deleteConversation(id)}
        onExportChat={(id, format) => void exportConversation(id, format)}
        onToggle={() => setCollapsed((value) => !value)}
      />

      <main className="main-column">
        <header className="topbar">
          <div className="topbar-left">
            <button
              type="button"
              className="icon-button mobile-menu"
              onClick={() => setCollapsed((value) => !value)}
              aria-label={t("sidebarExpand")}
            >
              <Menu size={18} />
            </button>
            <div className="topbar-title">
              <strong>{pageTitle(page, settings.locale)}</strong>
              <span>
                {settings.offlineMode ? t("offline") : t("online")}
              </span>
            </div>
          </div>
          <div className="topbar-actions">
            {workspaces.length > 0 && (
              <>
                <label className="workspace-picker">
                  <span className="sr-only">{t("workspace")}</span>
                  <select
                    value={activeWorkspaceId ?? ""}
                    onChange={(event) =>
                      setActiveWorkspaceId(event.target.value || null)
                    }
                    aria-label={t("workspace")}
                  >
                    {workspaces.map((workspace) => (
                      <option key={workspace.id} value={workspace.id}>
                        {workspace.name}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => void createWorkspace()}
                  aria-label={t("createWorkspace")}
                  title={t("createWorkspace")}
                >
                  <FolderPlus size={16} />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => void renameWorkspace()}
                  disabled={activeWorkspaceId === "default"}
                  aria-label={t("renameWorkspace")}
                  title={t("renameWorkspace")}
                >
                  <Pencil size={15} />
                </button>
                <button
                  type="button"
                  className="icon-button danger-button"
                  onClick={() => void deleteWorkspace()}
                  disabled={activeWorkspaceId === "default"}
                  aria-label={t("deleteWorkspace")}
                  title={t("deleteWorkspace")}
                >
                  <Trash2 size={15} />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => void backupWorkspace()}
                  aria-label={t("backupWorkspace")}
                  title={t("backupWorkspace")}
                >
                  <Download size={15} />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => void restoreWorkspace()}
                  aria-label={t("restoreWorkspace")}
                  title={t("restoreWorkspace")}
                >
                  <RotateCcw size={15} />
                </button>
              </>
            )}
            {isBrowserPreview && (
              <span className="preview-badge">{t("previewBadge")}</span>
            )}
            <button
              type="button"
              className="icon-button source-toggle"
              onClick={() => setShowSources((shown) => !shown)}
              aria-label={showSources ? t("sources") : t("showSources")}
              aria-pressed={showSources}
            >
              <PanelRight size={17} />
            </button>
            <button
              type="button"
              className="icon-button theme-toggle"
              onClick={() => setDark((value) => !value)}
              aria-label={dark ? t("light") : t("dark")}
            >
              {dark ? <Sun size={17} /> : <Moon size={17} />}
            </button>
          </div>
        </header>

        {isBrowserPreview && (
          <div className="preview-banner" role="status">
            <ShieldCheck size={16} aria-hidden="true" />
            <span>{t("previewNotice")}</span>
          </div>
        )}

        {error && (
          <div className="error-banner" role="alert">
            <span>{error}</span>
            <button
              type="button"
              className="icon-button"
              onClick={() => setError(null)}
              aria-label={t("error")}
            >
              <X size={16} />
            </button>
          </div>
        )}

        <div className="workspace-content">
          {page === "models" && modelError && (
            <div className="error-banner" role="alert">
              <span>{modelError}</span>
              <button
                type="button"
                className="icon-button"
                onClick={() => setModelError(null)}
                aria-label={t("error")}
              >
                <X size={16} />
              </button>
            </div>
          )}
          {page === "chat" && (
            <section className="chat-page" aria-label={t("chats")}>
              {activeChat ? (
                <div className="conversation-scroll" aria-live="polite">
                  <div className="conversation-content">
                    {activeChat.turns.map((turn, index) => (
                      <article className="message-pair" key={turn.id}>
                        <div className="user-message">
                          <span className="user-avatar">A</span>
                          <p>{turn.question}</p>
                          {!turn.streaming && (
                            <button
                              type="button"
                              className="text-icon-button edit-question-button"
                              onClick={() => void editTurn(turn)}
                              aria-label={t("editQuestion")}
                              title={t("editQuestion")}
                            >
                              <Pencil size={13} />
                            </button>
                          )}
                        </div>
                        <div className="assistant-message">
                          <span className="assistant-avatar">
                            <ShieldCheck size={16} aria-hidden="true" />
                          </span>
                          <div className="assistant-message-content">
                            {turn.answer ? (
                              <MarkdownAnswer
                                onCitationClick={(sourceId) => {
                                  setSelectedSourceId(sourceId);
                                  setShowSources(true);
                                }}
                              >
                                {turn.answer}
                              </MarkdownAnswer>
                            ) : turn.streaming ? (
                              <div className="typing-state" role="status">
                                <span />
                                <span />
                                <span />
                                <span>{t(turn.nativeStage ?? "thinking")}</span>
                              </div>
                            ) : null}
                            {turn.insufficientEvidence && (
                              <p className="evidence-notice">
                                {t("insufficientEvidence")}
                              </p>
                            )}
                            {turn.error && (
                              <p className="inline-error" role="alert">
                                {turn.error}
                              </p>
                            )}
                            {!turn.streaming &&
                              turn.status !== "complete" &&
                              !turn.error && (
                                <p className="message-status" role="status">
                                  {t(turn.status)}
                                </p>
                              )}
                            <div className="message-actions">
                              {!turn.streaming && turn.answer && (
                                <button
                                  type="button"
                                  className="text-icon-button"
                                  onClick={() => void copyAnswer(turn)}
                                >
                                  {copiedTurnId === turn.id ? (
                                    <Check size={14} />
                                  ) : (
                                    <Clipboard size={14} />
                                  )}
                                  {copiedTurnId === turn.id
                                    ? t("copied")
                                    : t("copy")}
                                </button>
                              )}
                              {index === activeChat.turns.length - 1 &&
                                !turn.streaming && (
                                  <button
                                    type="button"
                                    className="text-icon-button"
                                    onClick={() => void retryLastTurn()}
                                  >
                                    <RotateCcw size={14} />
                                    {t("retry")}
                                  </button>
                                )}
                            </div>
                          </div>
                        </div>
                      </article>
                    ))}
                  </div>
                </div>
              ) : (
                <div className="welcome-screen">
                  <div className="welcome-orb">
                    <ShieldCheck size={28} aria-hidden="true" />
                  </div>
                  <p className="eyebrow">{t("welcomeTagline")}</p>
                  <h1>{t("welcomeTitle")}</h1>
                  <p className="welcome-copy">{t("welcomeBody")}</p>
                  <button
                    type="button"
                    className="secondary-button"
                    onClick={() => setPage("documents")}
                  >
                    <FilePlus2 size={16} aria-hidden="true" />
                    {t("welcomeAction")}
                  </button>
                  {chats.length === 0 && (
                    <p className="welcome-hint">{t("noConversation")}</p>
                  )}
                </div>
              )}

              <div className="composer-wrap">
                {isRemoteSettings(settings) && (
                  <label className="remote-confirm-row">
                    <input
                      type="checkbox"
                      checked={remoteConfirmed}
                      disabled={settings.offlineMode}
                      onChange={(event) =>
                        setRemoteConfirmed(event.target.checked)
                      }
                    />
                    <span>{t("confirmRemote")}</span>
                  </label>
                )}
                <form className="composer" onSubmit={submitQuestion}>
                  <div className="composer-toolbar">
                    <label className="model-select-label">
                      <span className="model-dot" aria-hidden="true" />
                      <span className="sr-only">{t("model")}</span>
                      <input
                        list="provider-models"
                        value={settings.provider === "native"
                          ? (settings.nativeModelPath?.split(/[\\/]/).at(-1) ?? "")
                          : activeModel}
                        onChange={(event) => setActiveModel(event.target.value)}
                        aria-label={t("model")}
                        maxLength={256}
                        disabled={isGenerating || settings.provider === "native"}
                      />
                      <datalist id="provider-models">
                        {[settings.model, ...availableProviderModels]
                          .filter((model, index, all) => all.indexOf(model) === index)
                          .map((model) => (
                            <option key={model} value={model} />
                          ))}
                      </datalist>
                    </label>
                    <span className="provider-caption">
                      {providerLabel(settings.locale, settings.provider)}
                    </span>
                  </div>
                  <textarea
                    ref={textareaRef}
                    rows={1}
                    value={question}
                    onChange={(event) => setQuestion(event.target.value)}
                    onKeyDown={onQuestionKeyDown}
                    placeholder={t("askPlaceholder")}
                    aria-label={t("askPlaceholder")}
                    maxLength={10_000}
                    disabled={isGenerating}
                  />
                  <div className="composer-footer">
                    <button
                      type="button"
                      className="icon-button attach-button"
                      onClick={() => void chooseFiles()}
                      aria-label={t("attach")}
                      title={t("attach")}
                    >
                      <Paperclip size={17} aria-hidden="true" />
                    </button>
                    <span className="composer-hint">{t("enterHint")}</span>
                    {isGenerating ? (
                      <button
                        type="button"
                        className="stop-button"
                        onClick={() => void stopGeneration()}
                      >
                        <span className="stop-square" />
                        {t("stop")}
                      </button>
                    ) : (
                      <button
                        type="submit"
                        className="send-button"
                        disabled={!question.trim()}
                        aria-label={t("send")}
                        title={t("send")}
                      >
                        <ArrowUp size={18} aria-hidden="true" />
                      </button>
                    )}
                  </div>
                </form>
                <p className="composer-disclaimer">
                  <ShieldCheck size={12} aria-hidden="true" />
                  {settings.offlineMode ? t("offline") : t("remoteMode")}
                </p>
              </div>
            </section>
          )}

          {page === "documents" && (
            <DocumentsPanel
              settings={settings}
              documents={documents}
              selectedDocumentId={selectedDocument?.documentId ?? null}
              progress={indexProgress}
              previewMode={isBrowserPreview}
              search={documentSearch}
              sortBy={documentSort}
              fileType={documentType}
              onChooseFiles={() => void chooseFiles()}
              onPreviewFile={previewFileSelected}
              onSearchChange={setDocumentSearch}
              onSortChange={setDocumentSort}
              onFileTypeChange={setDocumentType}
              onSelectDocument={(document) => {
                setSelectedDocument(document);
                setSelectedSourceId(null);
              }}
              onDeleteDocument={(document) => void deleteDocument(document)}
              onReindexDocument={(document) => void reindexDocument(document)}
              onOpenOriginal={(document) => void openOriginalDocument(document)}
            />
          )}

          {page === "models" && (
            <ModelsPanel
              settings={settings}
              models={models}
              system={systemOverview}
              localModels={localModels}
              download={modelDownload}
              previewMode={isBrowserPreview}
              onDownload={(modelId, kind) =>
                void startModelDownload(modelId, kind)
              }
              onCancelDownload={(requestId) =>
                void cancelModelDownload(requestId)
              }
              onDeleteLocalModel={(model) => void removeLocalModel(model)}
              onDeleteEmbeddingCache={(model) =>
                void removeEmbeddingCache(model)
              }
              onSelectEmbeddingModel={(model) =>
                void selectEmbeddingModel(model)
              }
              onSelectGenerationModel={(model) =>
                void selectGenerationModel(model)
              }
              onVerifyEmbeddingModel={verifyEmbeddingModel}
            />
          )}

          {page === "settings" && (
            <SettingsPanel
              settings={settings}
              settingsResponse={settingsResponse}
              models={models}
              providerStatus={providerStatus}
              hardware={hardware}
              saveError={saveError}
              saving={saving}
              previewMode={isBrowserPreview}
              onChange={updateSettings}
              onSave={saveSettings}
              onRemoveApiKey={removeApiKey}
              onCheckProvider={checkProvider}
              onApplyProfile={applyPerformanceProfile}
              onReleaseModels={releaseEmbeddingModels}
              onThemeToggle={() => setDark((value) => !value)}
              isDark={dark}
            />
          )}
        </div>
      </main>

      {showSources && (
        <SourcePanel
          settings={settings}
          citations={page === "documents" ? [] : sourceCitations}
          previews={page === "documents" ? documentPreview : []}
          previewFilename={
            page === "documents"
              ? selectedPreviewFilename ?? t("sourcePreview")
              : null
          }
          selectedSourceId={selectedSourceId}
          onSelectSource={setSelectedSourceId}
        />
      )}
      {!settings.setupCompleted && !isBrowserPreview && (
        <SetupWizard
          settings={settings}
          overview={systemOverview}
          busy={saving}
          onComplete={completeSetup}
        />
      )}
    </div>
  );

}

function settingsFromResponse(response: SettingsResponse): AppSettings {
  return {
    locale: response.locale,
    setupCompleted: response.setupCompleted,
    provider: response.provider,
    model: response.model,
    endpoint: response.endpoint,
    nativeModelPath: response.nativeModelPath,
    nativeThreads: response.nativeThreads,
    nativeThinking: response.nativeThinking,
    nativeContextWindow: response.nativeContextWindow,
    embeddingModel: response.embeddingModel,
    topK: response.topK,
    contextTokenBudget: response.contextTokenBudget,
    contextWindow: response.contextWindow,
    maxOutputTokens: response.maxOutputTokens,
    temperature: response.temperature,
    offlineMode: response.offlineMode,
    performanceProfile: response.performanceProfile,
    customContextTokens: response.customContextTokens,
    customEmbeddingBatchSize: response.customEmbeddingBatchSize,
    customGpuLayers: response.customGpuLayers,
  };
}

function turnsFromMessages(messages: ConversationMessage[]): ConversationTurn[] {
  const turns: ConversationTurn[] = [];
  for (const message of messages) {
    if (message.role === "user") {
      turns.push({
        id: message.id,
        userMessageId: message.id,
        question: message.content,
        answer: "",
        citations: [],
        insufficientEvidence: false,
        streaming: false,
        status: "complete",
        error: null,
        generationId: "",
      });
      continue;
    }
    const last = turns.at(-1);
    if (!last || last.answer) {
      turns.push({
        id: message.id,
        userMessageId: "",
        question: "",
        answer: message.content,
        citations: message.citations,
        insufficientEvidence: message.insufficientEvidence,
        streaming: message.status === "streaming",
        status: message.status,
        error: message.error,
        generationId: "",
      });
      continue;
    }
    last.answer = message.content;
    last.citations = message.citations;
    last.insufficientEvidence = message.insufficientEvidence;
    last.streaming = message.status === "streaming";
    last.status = message.status;
    last.error = message.error;
  }
  return turns;
}

function messageOf(reason: unknown, fallback: string): string {
  if (reason instanceof Error) return reason.message;
  if (typeof reason === "string" && reason.trim()) return reason;
  if (
    typeof reason === "object" &&
    reason !== null &&
    "message" in reason &&
    typeof reason.message === "string"
  ) {
    return reason.message;
  }
  return fallback;
}

function endpointIsRemote(endpoint: string): boolean {
  try {
    const hostname = new URL(endpoint).hostname;
    return !["localhost", "127.0.0.1", "::1", "[::1]"].includes(hostname);
  } catch {
    return true;
  }
}

function isRemoteSettings(settings: AppSettings): boolean {
  return settings.provider !== "native" &&
    (settings.provider !== "ollama" || endpointIsRemote(settings.endpoint));
}

function pageTitle(page: Page, locale: AppSettings["locale"]): string {
  return translate(
    locale,
    page === "chat"
      ? "chats"
      : page === "documents"
        ? "documents"
        : page === "models"
          ? "models"
          : "settings",
  );
}
