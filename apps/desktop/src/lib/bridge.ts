import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";

import type {
  AppSettings,
  ChatEvent,
  ChatRequest,
  ConversationMessage,
  ConversationSummary,
  CustomPerformanceTuning,
  DocumentChunkPreview,
  EmbeddingModelStatus,
  HardwareProfile,
  HardwareRecommendations,
  IndexFileResult,
  IndexProgress,
  IndexedDocument,
  LocalModelInfo,
  ModelDownloadEvent,
  PerformanceProfile,
  ProviderStatus,
  SettingsResponse,
  SystemOverview,
  Workspace,
} from "../types";

const isPreview =
  !isTauri() && import.meta.env.VITE_PREVIEW_MODE === "true";

const browserSettings: AppSettings = {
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

let previewSettings = { ...browserSettings };

export const isBrowserPreview = isPreview;

function requireTauri(): void {
  if (!isTauri()) {
    if (isPreview) {
      throw new Error(
        "This operation needs the desktop Rust backend; browser preview never runs mock inference.",
      );
    }
    throw new Error(
      "Tauri backend is unavailable. Start the app with `npm run dev:preview` for browser preview.",
    );
  }
}

function previewSettingsResponse(): SettingsResponse {
  return {
    ...previewSettings,
    apiKeyConfigured: false,
    credentialStoreError: null,
  };
}

export const bridge = {
  async getSettings(): Promise<SettingsResponse> {
    if (isPreview) return previewSettingsResponse();
    requireTauri();
    return invoke<SettingsResponse>("get_settings");
  },

  async saveSettings(
    settings: AppSettings,
    apiKey?: string,
  ): Promise<SettingsResponse> {
    if (isPreview) {
      if (apiKey?.trim()) {
        throw new Error(
          "API keys can only be saved to the operating-system credential store in the desktop app.",
        );
      }
      previewSettings = { ...settings };
      return previewSettingsResponse();
    }
    requireTauri();
    return invoke<SettingsResponse>("save_settings", { settings, apiKey });
  },

  async removeApiKey(): Promise<void> {
    requireTauri();
    return invoke("remove_api_key");
  },

  async listWorkspaces(): Promise<Workspace[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<Workspace[]>("list_workspaces");
  },

  async createWorkspace(name: string): Promise<Workspace> {
    requireTauri();
    return invoke<Workspace>("create_workspace", {
      workspaceId: crypto.randomUUID(),
      name,
    });
  },

  async renameWorkspace(workspaceId: string, name: string): Promise<void> {
    requireTauri();
    return invoke("rename_workspace", { workspaceId, name });
  },

  async deleteWorkspace(workspaceId: string): Promise<void> {
    requireTauri();
    return invoke("delete_workspace", {
      workspaceId,
      confirmDelete: true,
    });
  },

  async listDocuments(
    workspaceId: string,
    query = "",
    sortBy = "name",
    descending = false,
    fileType: string | null = null,
  ): Promise<IndexedDocument[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<IndexedDocument[]>("list_workspace_documents", {
      request: {
        workspaceId,
        query: query || null,
        fileType,
        sortBy,
        descending,
        limit: 500,
        offset: 0,
      },
    });
  },

  async listConversations(
    workspaceId: string,
    query = "",
  ): Promise<ConversationSummary[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<ConversationSummary[]>("list_conversations", {
      workspaceId,
      query: query || null,
      limit: 50,
      offset: 0,
    });
  },

  async createConversation(workspaceId: string): Promise<ConversationSummary> {
    requireTauri();
    return invoke<ConversationSummary>("create_conversation", {
      workspaceId,
      conversationId: crypto.randomUUID(),
    });
  },

  async getConversationMessages(
    workspaceId: string,
    conversationId: string,
  ): Promise<ConversationMessage[]> {
    requireTauri();
    return invoke<ConversationMessage[]>("get_conversation_messages", {
      workspaceId,
      conversationId,
    });
  },

  async renameConversation(
    workspaceId: string,
    conversationId: string,
    title: string,
  ): Promise<void> {
    requireTauri();
    return invoke("rename_conversation", { workspaceId, conversationId, title });
  },

  async deleteConversation(
    workspaceId: string,
    conversationId: string,
  ): Promise<void> {
    requireTauri();
    return invoke("delete_conversation", {
      workspaceId,
      conversationId,
      confirmDelete: true,
    });
  },

  async previewDocument(
    workspaceId: string,
    documentId: string,
  ): Promise<DocumentChunkPreview[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<DocumentChunkPreview[]>("preview_workspace_document", {
      workspaceId,
      documentId,
    });
  },

  async listEmbeddingModels(): Promise<EmbeddingModelStatus[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<EmbeddingModelStatus[]>("list_embedding_models");
  },

  async getSystemOverview(): Promise<SystemOverview | null> {
    if (isPreview) return null;
    requireTauri();
    return invoke<SystemOverview>("get_system_overview");
  },

  async getHardwareProfile(): Promise<HardwareProfile | null> {
    if (isPreview) return null;
    requireTauri();
    return invoke<HardwareProfile>("get_hardware_profile");
  },

  async getHardwareRecommendations(
    performanceProfile: PerformanceProfile = "balanced",
    customPerformance?: CustomPerformanceTuning,
  ): Promise<HardwareRecommendations | null> {
    if (isPreview) return null;
    requireTauri();
    return invoke<HardwareRecommendations>("get_hardware_recommendations", {
      performanceProfile,
      customPerformance: customPerformance ?? null,
    });
  },

  async applyPerformanceProfile(
    performanceProfile: PerformanceProfile,
    customPerformance?: CustomPerformanceTuning,
  ): Promise<HardwareRecommendations> {
    if (isPreview) {
      throw new Error(
        "Performance profiles need the desktop Rust backend; browser preview never applies them.",
      );
    }
    requireTauri();
    return invoke<HardwareRecommendations>("apply_performance_profile", {
      performanceProfile,
      customPerformance: customPerformance ?? null,
    });
  },

  async releaseEmbeddingRuntime(): Promise<boolean> {
    if (isPreview) return false;
    requireTauri();
    return invoke<boolean>("release_embedding_runtime");
  },

  async listLocalModels(): Promise<LocalModelInfo[]> {
    requireTauri();
    return invoke<LocalModelInfo[]>("list_local_models");
  },

  async startModelDownload(
    modelId: string,
    modelKind: "embedding" | "ollama",
    onProgress: (progress: ModelDownloadEvent) => void,
  ): Promise<string> {
    requireTauri();
    const requestId = crypto.randomUUID();
    const unlisten = await listen<ModelDownloadEvent>(
      "rust-rag://model-download",
      (event) => {
        if (event.payload.requestId === requestId) onProgress(event.payload);
      },
    );
    onProgress({
      requestId,
      modelId,
      status: "starting",
      completedBytes: null,
      totalBytes: null,
      asset: null,
    });
    const invocation =
      modelKind === "embedding"
        ? invoke("download_embedding_model", {
            requestId,
            modelId,
            confirmDownload: true,
          })
        : invoke("pull_local_model", {
            requestId,
            modelName: modelId,
            confirmDownload: true,
          });
    void invocation
      .catch((error: unknown) => {
        const message = messageOf(error);
        const cancelled = message.toLowerCase().includes("cancel");
        onProgress({
          requestId,
          modelId,
          status: cancelled ? "cancelled" : "error",
          completedBytes: null,
          totalBytes: null,
          asset: null,
          error: cancelled ? undefined : message,
        });
      })
      .finally(unlisten);
    return requestId;
  },

  async cancelModelDownload(requestId: string): Promise<void> {
    requireTauri();
    return invoke("cancel_model_download", { requestId });
  },

  async deleteLocalModel(modelName: string): Promise<void> {
    requireTauri();
    return invoke("delete_local_model", {
      modelName,
      confirmDelete: true,
    });
  },

  async deleteEmbeddingModelCache(modelId: string): Promise<void> {
    requireTauri();
    return invoke("delete_embedding_model_cache", {
      modelId,
      confirmDelete: true,
    });
  },

  async selectEmbeddingModel(
    modelId: string,
    confirmReindex: boolean,
  ): Promise<void> {
    requireTauri();
    return invoke("select_embedding_model", { modelId, confirmReindex });
  },

  async verifyEmbeddingModel(modelId: string): Promise<boolean> {
    requireTauri();
    return invoke<boolean>("verify_embedding_model", { modelId });
  },

  async selectFiles(): Promise<string[]> {
    requireTauri();
    const selection = await open({
      multiple: true,
      directory: false,
      filters: [
        {
          name: "Supported documents",
          extensions: ["pdf", "docx", "txt", "md", "markdown"],
        },
      ],
    });
    if (!selection) return [];
    return Array.isArray(selection) ? selection : [selection];
  },

  async selectNativeModel(): Promise<string | null> {
    requireTauri();
    const file = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "GGUF", extensions: ["gguf"] }],
    });
    return typeof file === "string" ? file : null;
  },

  async chooseExportPath(
    defaultName: string,
    extension: "md" | "json" | "zip",
  ): Promise<string | null> {
    requireTauri();
    return save({
      defaultPath: defaultName,
      filters: [
        {
          name: extension.toUpperCase(),
          extensions: [extension],
        },
      ],
    });
  },

  async chooseBackupFile(): Promise<string | null> {
    requireTauri();
    const selected = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "rust-rag workspace backup", extensions: ["zip"] }],
    });
    return typeof selected === "string" ? selected : null;
  },

  async indexDocuments(
    paths: string[],
    workspaceId: string,
    onProgress: (progress: IndexProgress) => void,
    reindex = false,
  ): Promise<IndexFileResult[]> {
    requireTauri();
    const requestId = crypto.randomUUID();
    const unlisten = await listen<IndexProgress>(
      "rust-rag://index-progress",
      (event) => {
        if (event.payload.requestId === requestId) onProgress(event.payload);
      },
    );
    try {
      return await invoke<IndexFileResult[]>("index_documents", {
        requestId,
        workspaceId,
        paths,
        reindex,
      });
    } finally {
      unlisten();
    }
  },

  async deleteDocument(workspaceId: string, documentId: string): Promise<void> {
    requireTauri();
    return invoke("remove_workspace_document", {
      workspaceId,
      documentId,
      confirmDelete: true,
    });
  },

  async reindexDocument(
    workspaceId: string,
    documentId: string,
  ): Promise<IndexFileResult> {
    requireTauri();
    return invoke<IndexFileResult>("reindex_workspace_document", {
      workspaceId,
      documentId,
    });
  },

  async openOriginalDocument(
    workspaceId: string,
    documentId: string,
  ): Promise<void> {
    requireTauri();
    return invoke("open_original_document", { workspaceId, documentId });
  },

  async exportConversation(
    workspaceId: string,
    conversationId: string,
    format: "markdown" | "json",
  ): Promise<string> {
    requireTauri();
    return invoke<string>("export_conversation", {
      workspaceId,
      conversationId,
      format,
    });
  },

  async writeExportFile(
    path: string,
    contents: string,
    extension: "md" | "json",
  ): Promise<void> {
    requireTauri();
    return invoke("write_export_file", { path, contents, extension });
  },

  async backupWorkspace(workspaceId: string, path: string): Promise<void> {
    requireTauri();
    return invoke("backup_workspace", { workspaceId, path });
  },

  async restoreWorkspace(
    workspaceId: string,
    name: string,
    path: string,
  ): Promise<Workspace> {
    requireTauri();
    return invoke<Workspace>("restore_workspace", { workspaceId, name, path });
  },

  async checkProvider(confirmRemote: boolean): Promise<ProviderStatus> {
    requireTauri();
    return invoke<ProviderStatus>("check_provider", { confirmRemote });
  },

  async startChat(
    request: ChatRequest,
    onEvent: (event: ChatEvent) => void,
  ): Promise<string> {
    requireTauri();
    const unlisten = await listen<ChatEvent>("rust-rag://chat", (event) => {
      if (event.payload.generationId !== request.generationId) return;
      onEvent(event.payload);
      if (
        event.payload.kind === "completed" ||
        event.payload.kind === "stopped" ||
        event.payload.kind === "error"
      ) {
        unlisten();
      }
    });
    try {
      return await invoke<string>("start_chat", { request });
    } catch (error) {
      unlisten();
      throw error;
    }
  },

  async cancelChat(generationId: string): Promise<void> {
    requireTauri();
    return invoke("cancel_chat", { generationId });
  },
};

function messageOf(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return "Model download failed.";
}
