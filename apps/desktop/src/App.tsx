import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent } from "react";
import {
  ArrowUp,
  Check,
  Clipboard,
  FilePlus2,
  Menu,
  Paperclip,
  PanelRight,
  RotateCcw,
  ShieldCheck,
  Sun,
  Moon,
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
  ChatTurn,
  Citation,
  DocumentChunkPreview,
  EmbeddingModelStatus,
  IndexProgress,
  IndexedDocument,
  LocalModelInfo,
  ModelDownloadEvent,
  Page,
  ProviderStatus,
  SettingsResponse,
  SystemOverview,
} from "./types";

type ConversationTurn = {
  id: string;
  question: string;
  answer: string;
  citations: Citation[];
  insufficientEvidence: boolean;
  streaming: boolean;
  error: string | null;
  generationId: string;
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
  embeddingModel: "multilingual-e5-small",
  topK: 5,
  contextTokenBudget: 4096,
  contextWindow: 8192,
  maxOutputTokens: 512,
  temperature: 0.2,
  offlineMode: true,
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
  const [localModels, setLocalModels] = useState<LocalModelInfo[]>([]);
  const [modelDownload, setModelDownload] =
    useState<ModelDownloadEvent | null>(null);
  const [page, setPage] = useState<Page>("chat");
  const [collapsed, setCollapsed] = useState(false);
  const [dark, setDark] = useState(true);
  const [chats, setChats] = useState<Conversation[]>([]);
  const [activeChatId, setActiveChatId] = useState<string | null>(null);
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

  const activeChat = chats.find((chat) => chat.id === activeChatId) ?? null;
  const isGenerating = chats.some((chat) =>
    chat.turns.some((turn) => turn.streaming),
  );
  const t = useCallback(
    (key: Parameters<typeof translate>[1]) => translate(settings.locale, key),
    [settings.locale],
  );

  const refreshDocuments = useCallback(async () => {
    try {
      setDocuments(await bridge.listDocuments());
    } catch (reason) {
      setError(messageOf(reason, t("error")));
    }
  }, [t]);

  const importPaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      setError(null);
      try {
        const results = await bridge.indexDocuments(paths, (progress) =>
          setIndexProgress(progress),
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
    [refreshDocuments, t],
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

  useEffect(() => {
    void Promise.all([
      refreshSettings(),
      refreshDocuments(),
      refreshModels(),
      refreshSystemOverview(),
    ])
      .catch((reason: unknown) => setError(messageOf(reason, t("error"))))
      .finally(() => setLoading(false));
  }, [refreshDocuments, refreshModels, refreshSettings, refreshSystemOverview, t]);

  useEffect(() => {
    if (!loading) void refreshSystemOverview();
  }, [loading, settings.provider, settings.endpoint, refreshSystemOverview]);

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
    if (!selectedDocument) {
      setDocumentPreview([]);
      return;
    }
    let active = true;
    void bridge
      .previewDocument(selectedDocument.documentId)
      .then((preview) => {
        if (active) setDocumentPreview(preview);
      })
      .catch((reason: unknown) => {
        if (active) setError(messageOf(reason, t("error")));
      });
    return () => {
      active = false;
    };
  }, [selectedDocument, t]);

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

  const checkProvider = async (confirmRemote: boolean) => {
    setProviderStatus(await bridge.checkProvider(confirmRemote));
  };

  const completeSetup = async (next: AppSettings, apiKey?: string) => {
    await saveSettings(next, apiKey);
    setPage(next.provider === "ollama" ? "models" : "chat");
    await refreshSystemOverview();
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
    setError(null);
    try {
      await bridge.deleteDocument(document.documentId);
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
    historyOverride?: ChatTurn[],
    replaceLast = false,
  ) {
    const value = questionValue.trim();
    if (!value || isGenerating) return;
    const priorChat = activeChat;
    const chatId = priorChat?.id ?? crypto.randomUUID();
    const priorTurns = priorChat
      ? replaceLast
        ? priorChat.turns.slice(0, -1)
        : [...priorChat.turns]
      : [];
    const turnId = crypto.randomUUID();
    const generationId = crypto.randomUUID();
    const turn: ConversationTurn = {
      id: turnId,
      question: value,
      answer: "",
      citations: [],
      insufficientEvidence: false,
      streaming: true,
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
            title: value.slice(0, 48),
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

    const history =
      historyOverride ??
      priorTurns.map((previous) => ({
        question: previous.question,
        answer: previous.answer,
      }));
    try {
      await bridge.startChat(
        {
          generationId,
          question: value,
          history,
          confirmRemote: !endpointIsRemote(settings.endpoint) || remoteConfirmed,
          model: activeModel,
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
        }));
        setRemoteConfirmed(false);
        break;
      case "stopped":
        updateTurn(chatId, turnId, (turn) => ({ ...turn, streaming: false }));
        setRemoteConfirmed(false);
        break;
      case "error":
        updateTurn(chatId, turnId, (turn) => ({
          ...turn,
          streaming: false,
          error: event.error,
        }));
        setError(event.error);
        setRemoteConfirmed(false);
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
    const history = activeChat.turns.slice(0, -1).map((turn) => ({
      question: turn.question,
      answer: turn.answer,
    }));
    await sendQuestion(last.question, history, true);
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
        onPageChange={setPage}
        onNewChat={startNewChat}
        onSelectChat={(id) => {
          setActiveChatId(id);
          setPage("chat");
          setSelectedSourceId(null);
        }}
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
                                <span>{t("thinking")}</span>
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
                        value={activeModel}
                        onChange={(event) => setActiveModel(event.target.value)}
                        aria-label={t("model")}
                        maxLength={256}
                        disabled={isGenerating}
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
              onChooseFiles={() => void chooseFiles()}
              onPreviewFile={previewFileSelected}
              onSelectDocument={(document) => {
                setSelectedDocument(document);
                setSelectedSourceId(null);
              }}
              onDeleteDocument={(document) => void deleteDocument(document)}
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
              saveError={saveError}
              saving={saving}
              previewMode={isBrowserPreview}
              onChange={updateSettings}
              onSave={saveSettings}
              onRemoveApiKey={removeApiKey}
              onCheckProvider={checkProvider}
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
    embeddingModel: response.embeddingModel,
    topK: response.topK,
    contextTokenBudget: response.contextTokenBudget,
    contextWindow: response.contextWindow,
    maxOutputTokens: response.maxOutputTokens,
    temperature: response.temperature,
    offlineMode: response.offlineMode,
  };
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
  return settings.provider !== "ollama" || endpointIsRemote(settings.endpoint);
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
