export type Page = "chat" | "documents" | "models" | "settings";

export type ProviderId =
  | "ollama"
  | "openai"
  | "gemini"
  | "anthropic"
  | "openai-compatible";

export type AppSettings = {
  locale: "en" | "tr";
  setupCompleted: boolean;
  provider: ProviderId;
  model: string;
  endpoint: string;
  embeddingModel: string;
  topK: number;
  contextTokenBudget: number;
  contextWindow: number;
  maxOutputTokens: number;
  temperature: number;
  offlineMode: boolean;
};

export type SettingsResponse = AppSettings & {
  apiKeyConfigured: boolean;
  credentialStoreError: string | null;
};

export type IndexedDocument = {
  documentId: string;
  filename: string;
  fileType: string;
  fileHash: string;
  chunkCount: number;
  fileSize: number;
  sourceAvailable: boolean;
  importedAt: string;
};

export type Workspace = {
  id: string;
  name: string;
  createdAt: string;
};

export type ConversationSummary = {
  id: string;
  workspaceId: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  messageCount: number;
};

export type ConversationMessage = {
  id: string;
  conversationId: string;
  position: number;
  role: "user" | "assistant";
  content: string;
  status: "complete" | "streaming" | "cancelled" | "error" | "interrupted";
  citations: Citation[];
  insufficientEvidence: boolean;
  error: string | null;
  createdAt: string;
};

export type DocumentChunkPreview = {
  chunkId: string;
  pageNumber: number | null;
  sectionTitle: string | null;
  text: string;
};

export type EmbeddingModelStatus = {
  id: string;
  dimensions: number;
  description: string;
  recommended: boolean;
  downloaded: boolean;
  integrityManifestAvailable: boolean;
  selected: boolean;
};

export type LocalModelInfo = {
  name: string;
  model: string;
  size: number;
  digest: string;
  modifiedAt: string;
  details: {
    parentModel: string;
    format: string;
    family: string;
    families: string[] | null;
    parameterSize: string;
    quantizationLevel: string;
  };
};

export type SystemOverview = {
  totalMemoryBytes: number;
  availableMemoryBytes: number;
  availableDiskBytes: number | null;
  cpuCores: number;
  ollamaInstalled: boolean;
  ollamaVersion: string | null;
  ollamaRunning: boolean;
  ollamaError: string | null;
  installedModels: LocalModelInfo[];
};

export type ModelDownloadEvent = {
  requestId: string;
  modelId: string;
  status: string;
  completedBytes: number | null;
  totalBytes: number | null;
  asset: string | null;
  error?: string;
};

export type IndexStatus =
  | "indexing"
  | "indexed"
  | "alreadyIndexed"
  | "reindexed"
  | "failed";

export type IndexProgress = {
  requestId: string;
  filename: string;
  completed: number;
  total: number;
  status: IndexStatus;
  error: string | null;
};

export type IndexFileResult = {
  filename: string;
  documentId: string | null;
  chunks: number;
  status: IndexStatus;
  error: string | null;
};

export type Citation = {
  sourceId: string;
  documentId: string;
  chunkId: string;
  filename: string;
  pageNumber: number | null;
  excerpt: string;
  sourceAvailable: boolean;
};

export type RagAnswer = {
  answer: string;
  citations: Citation[];
  insufficientEvidence: boolean;
};

export type ChatTurn = {
  question: string;
  answer: string;
};

export type ChatRequest = {
  generationId: string;
  workspaceId: string;
  conversationId: string;
  userMessageId: string;
  assistantMessageId: string;
  editMessageId: string | null;
  question: string;
  confirmRemote: boolean;
  model: string;
};

export type ChatEvent =
  | { generationId: string; kind: "text"; text: string }
  | { generationId: string; kind: "completed"; answer: RagAnswer }
  | { generationId: string; kind: "stopped" }
  | { generationId: string; kind: "error"; error: string };

export type ProviderStatus = {
  provider: string;
  model: string;
  available: boolean;
  remote: boolean;
};
