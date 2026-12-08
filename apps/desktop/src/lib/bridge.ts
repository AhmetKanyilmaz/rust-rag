import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

import type {
  AppSettings,
  ChatEvent,
  ChatRequest,
  DocumentChunkPreview,
  EmbeddingModelStatus,
  IndexFileResult,
  IndexProgress,
  IndexedDocument,
  LocalModelInfo,
  ModelDownloadEvent,
  ProviderStatus,
  SettingsResponse,
  SystemOverview,
} from "../types";

const isPreview =
  !isTauri() && import.meta.env.VITE_PREVIEW_MODE === "true";

const browserSettings: AppSettings = {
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

  async listDocuments(): Promise<IndexedDocument[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<IndexedDocument[]>("list_documents");
  },

  async previewDocument(
    documentId: string,
  ): Promise<DocumentChunkPreview[]> {
    if (isPreview) return [];
    requireTauri();
    return invoke<DocumentChunkPreview[]>("preview_document", { documentId });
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

  async indexDocuments(
    paths: string[],
    onProgress: (progress: IndexProgress) => void,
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
        paths,
      });
    } finally {
      unlisten();
    }
  },

  async deleteDocument(documentId: string): Promise<boolean> {
    requireTauri();
    return invoke<boolean>("delete_document", { documentId });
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
