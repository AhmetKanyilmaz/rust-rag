import { useState } from "react";
import {
  CircleAlert,
  Cpu,
  Download,
  HardDrive,
  ShieldCheck,
  Trash2,
} from "lucide-react";

import { translate } from "../lib/i18n";
import type {
  AppSettings,
  EmbeddingModelStatus,
  LocalModelInfo,
  ModelDownloadEvent,
  SystemOverview,
} from "../types";

type Props = {
  settings: AppSettings;
  models: EmbeddingModelStatus[];
  system: SystemOverview | null;
  localModels: LocalModelInfo[];
  download: ModelDownloadEvent | null;
  previewMode: boolean;
  onDownload: (modelId: string, kind: "embedding" | "ollama") => void;
  onCancelDownload: (requestId: string) => void;
  onDeleteLocalModel: (model: LocalModelInfo) => void;
  onDeleteEmbeddingCache: (model: EmbeddingModelStatus) => void;
  onSelectEmbeddingModel: (model: EmbeddingModelStatus) => void;
  onSelectGenerationModel: (model: LocalModelInfo) => void;
  onVerifyEmbeddingModel: (model: EmbeddingModelStatus) => Promise<boolean>;
};

const recommendedModels = [
  {
    id: "qwen3:1.7b",
    parameterSize: "1.7B",
    memory: "4 GiB",
    descriptionKey: "qwen17Description",
  },
  {
    id: "qwen3:4b",
    parameterSize: "4B",
    memory: "8 GiB",
    descriptionKey: "qwen4Description",
  },
  {
    id: "qwen3:8b",
    parameterSize: "8B",
    memory: "16 GiB",
    descriptionKey: "qwen8Description",
  },
] as const;

export function ModelsPanel({
  settings,
  models,
  system,
  localModels,
  download,
  previewMode,
  onDownload,
  onCancelDownload,
  onDeleteLocalModel,
  onDeleteEmbeddingCache,
  onSelectEmbeddingModel,
  onSelectGenerationModel,
  onVerifyEmbeddingModel,
}: Props) {
  const [section, setSection] = useState<"generation" | "embedding">(
    "generation",
  );
  const [generationTab, setGenerationTab] = useState<"installed" | "available">(
    "installed",
  );
  const [customName, setCustomName] = useState("");
  const [integrity, setIntegrity] = useState<Record<string, boolean | null>>({});
  const [integrityError, setIntegrityError] = useState<string | null>(null);
  const t = (key: Parameters<typeof translate>[1]) =>
    translate(settings.locale, key);
  const downloadActive =
    download !== null &&
    !["completed", "error", "cancelled"].includes(download.status);
  const progress =
    download?.completedBytes !== null &&
    download?.completedBytes !== undefined &&
    download.totalBytes !== null &&
    download.totalBytes !== undefined &&
    download.totalBytes > 0
      ? Math.min(
          100,
          Math.floor((download.completedBytes / download.totalBytes) * 100),
        )
      : undefined;

  const verify = async (model: EmbeddingModelStatus) => {
    setIntegrityError(null);
    setIntegrity((current) => ({ ...current, [model.id]: null }));
    try {
      const verified = await onVerifyEmbeddingModel(model);
      setIntegrity((current) => ({ ...current, [model.id]: verified }));
    } catch (reason) {
      setIntegrityError(
        reason instanceof Error ? reason.message : t("modelLibraryError"),
      );
    }
  };
  const requestDownload = (
    modelId: string,
    kind: "embedding" | "ollama",
  ) => {
    if (window.confirm(`${t("confirmDownload")}\n\n${modelId}`)) {
      onDownload(modelId, kind);
    }
  };

  return (
    <section className="page-section models-page" aria-labelledby="models-heading">
      <div className="page-heading-row">
        <div>
          <p className="eyebrow">{t("models")}</p>
          <h1 id="models-heading">{t("modelsTitle")}</h1>
        </div>
        <span className="local-only-badge">
          <Cpu size={15} aria-hidden="true" />
          {t("offline")}
        </span>
      </div>

      {previewMode ? (
        <div className="empty-card">
          <CircleAlert size={20} aria-hidden="true" />
          <p>{t("previewNotice")}</p>
        </div>
      ) : (
        <>
          <section className="hardware-card" aria-label={t("setupHardware")}>
            <div className="settings-card-heading">
              <div className="settings-icon"><HardDrive size={17} /></div>
              <div>
                <h2>{t("setupHardware")}</h2>
                <p>
                  {system
                    ? `${t("setupMemory")}: ${formatBytes(system.availableMemoryBytes)} · ${t("setupDisk")}: ${
                        system.availableDiskBytes === null
                          ? "—"
                          : formatBytes(system.availableDiskBytes)
                      } · ${system.cpuCores} ${t("setupCpu")}`
                    : t("loading")}
                </p>
              </div>
            </div>
            <p className="ollama-state" role="status">
              {system?.ollamaRunning
                ? `${t("setupOllamaRunning")}${
                    system.ollamaVersion ? ` · ${system.ollamaVersion}` : ""
                  }`
                : system?.ollamaError ?? t("setupOllamaStopped")}
            </p>
          </section>

          <div className="model-section-tabs" role="tablist" aria-label={t("modelLibrary")}>
            <button
              type="button"
              role="tab"
              aria-selected={section === "generation"}
              className={section === "generation" ? "model-tab-selected" : "model-tab"}
              onClick={() => setSection("generation")}
            >
              {t("generationModels")}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={section === "embedding"}
              className={section === "embedding" ? "model-tab-selected" : "model-tab"}
              onClick={() => setSection("embedding")}
            >
              {t("embeddingModels")}
            </button>
          </div>

          {section === "generation" ? (
            <div className="model-library-section">
              {!system?.ollamaInstalled && (
                <div className="notice-card">
                  <CircleAlert size={18} aria-hidden="true" />
                  <p>{t("modelInstallGuidance")}</p>
                </div>
              )}
              {settings.offlineMode && (
                <div className="notice-card">
                  <ShieldCheck size={18} aria-hidden="true" />
                  <p>{t("offlineDownloadBlocked")}</p>
                </div>
              )}
              {integrityError && (
                <p className="inline-error" role="alert">{integrityError}</p>
              )}
              {!settings.offlineMode && (
                <div className="notice-card">
                  <Download size={18} aria-hidden="true" />
                  <p>{t("explicitDownload")}</p>
                </div>
              )}
              <div className="model-subtabs" role="tablist" aria-label={t("generationModels")}>
                <button
                  type="button"
                  role="tab"
                  aria-selected={generationTab === "installed"}
                  onClick={() => setGenerationTab("installed")}
                >
                  {t("installedModelsTab")} ({localModels.length})
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={generationTab === "available"}
                  onClick={() => setGenerationTab("available")}
                >
                  {t("availableModelsTab")}
                </button>
              </div>

              {download && (
                <div className="model-download-card" role="status">
                  <div className="model-download-heading">
                    <span>
                      {download.status === "completed"
                        ? t("downloadComplete")
                        : download.status === "error"
                          ? t("downloadFailed")
                          : download.status === "cancelled"
                            ? t("downloadCancelled")
                          : download.status === "starting"
                            ? t("downloadStarting")
                            : `${t("downloadProgress")} · ${download.modelId}`}
                    </span>
                    {downloadActive && (
                      <button
                        type="button"
                        className="text-button"
                        onClick={() => onCancelDownload(download.requestId)}
                      >
                        {t("cancelDownload")}
                      </button>
                    )}
                  </div>
                  {download.asset && <small>{download.asset}</small>}
                  {progress !== undefined ? (
                    <progress value={progress} max={100} aria-label={`${progress}%`} />
                  ) : downloadActive ? (
                    <progress aria-label={t("downloadProgress")} />
                  ) : null}
                  {download.completedBytes !== null &&
                    download.totalBytes !== null &&
                    download.completedBytes !== undefined &&
                    download.totalBytes !== undefined && (
                      <small>
                        {formatBytes(download.completedBytes)} /{" "}
                        {formatBytes(download.totalBytes)}
                      </small>
                    )}
                  {download.error && (
                    <div className="download-error-row">
                      <p className="inline-error">{download.error}</p>
                      <button
                        type="button"
                        className="text-button"
                        onClick={() => onDownload(download.modelId, "ollama")}
                      >
                        {t("retryDownload")}
                      </button>
                    </div>
                  )}
                </div>
              )}

              {generationTab === "installed" ? (
                localModels.length === 0 ? (
                  <div className="empty-card">
                    <CircleAlert size={20} aria-hidden="true" />
                    <p>{t("noInstalledModels")}</p>
                  </div>
                ) : (
                  <div className="model-list">
                    {localModels.map((model) => (
                      <article className="model-card" key={model.digest}>
                        <div className="model-card-icon">
                          <Cpu size={20} aria-hidden="true" />
                        </div>
                        <div className="model-card-main">
                          <div className="model-title-row">
                            <h2>{model.name}</h2>
                            {settings.provider === "ollama" &&
                              settings.model === model.name && (
                                <span className="selected-badge">{t("model")}</span>
                              )}
                          </div>
                          <p>
                            {t("parameterSize")}:{" "}
                            {model.details.parameterSize || "—"} ·{" "}
                            {t("quantization")}:{" "}
                            {model.details.quantizationLevel || "—"}
                          </p>
                          <span className="model-dimensions">
                            {t("modelSize")}: {formatBytes(model.size)} ·{" "}
                            {model.details.family || model.details.format || "Ollama"}
                          </span>
                        </div>
                        <div className="model-actions">
                          <button
                            type="button"
                            className="secondary-button model-action-button"
                            onClick={() => onSelectGenerationModel(model)}
                          >
                            {t("selectModel")}
                          </button>
                          <button
                            type="button"
                            className="icon-button danger-text"
                            disabled={
                              settings.provider === "ollama" &&
                              settings.model === model.name
                            }
                            onClick={() => onDeleteLocalModel(model)}
                            aria-label={`${t("deleteModel")} ${model.name}`}
                            title={t("deleteModel")}
                          >
                            <Trash2 size={16} aria-hidden="true" />
                          </button>
                        </div>
                      </article>
                    ))}
                  </div>
                )
              ) : (
                <>
                  <p className="model-estimate-note">{t("hardwareEstimate")}</p>
                  <div className="model-list">
                    {recommendedModels.map((model) => {
                      const installed = localModels.some(
                        (entry) => entry.name === model.id || entry.model === model.id,
                      );
                      return (
                        <article className="model-card" key={model.id}>
                          <div className="model-card-icon">
                            <Cpu size={20} aria-hidden="true" />
                          </div>
                          <div className="model-card-main">
                            <div className="model-title-row">
                              <h2>{model.id}</h2>
                              <span className="recommended-badge">
                                {t("recommended")}
                              </span>
                            </div>
                            <p>{t(model.descriptionKey)}</p>
                            <span className="model-dimensions">
                              {t("parameterSize")}: {model.parameterSize} ·{" "}
                              {t("hardwareEstimate")}: ~{model.memory} ·{" "}
                              {t("recommendedQuantization")}
                              {" · "}
                              {installed ? t("downloaded") : t("notDownloaded")}
                            </span>
                          </div>
                          <button
                            type="button"
                            className="secondary-button model-action-button"
                            disabled={
                              !system?.ollamaRunning ||
                              settings.offlineMode ||
                              downloadActive ||
                              installed
                            }
                            onClick={() => requestDownload(model.id, "ollama")}
                          >
                            <Download size={15} aria-hidden="true" />
                            {t("pullModel")}
                          </button>
                        </article>
                      );
                    })}
                  </div>
                  <form
                    className="custom-model-form"
                    onSubmit={(event) => {
                      event.preventDefault();
                      if (customName.trim()) {
                        requestDownload(customName.trim(), "ollama");
                      }
                    }}
                  >
                    <label className="field">
                      <span>{t("customModelName")}</span>
                      <input
                        value={customName}
                        onChange={(event) => setCustomName(event.target.value)}
                        maxLength={128}
                        pattern="[A-Za-z0-9][A-Za-z0-9._:/-]*"
                        autoComplete="off"
                      />
                    </label>
                    <button
                      type="submit"
                      className="secondary-button model-action-button"
                      disabled={
                        !customName.trim() ||
                        !system?.ollamaRunning ||
                        settings.offlineMode ||
                        downloadActive
                      }
                    >
                      {t("downloadCustomModel")}
                    </button>
                  </form>
                </>
              )}
            </div>
          ) : (
            <div className="model-library-section">
              <div className="notice-card">
                <ShieldCheck size={18} aria-hidden="true" />
                <p>{t("explicitDownload")}</p>
              </div>
              {settings.offlineMode && (
                <div className="notice-card">
                  <CircleAlert size={18} aria-hidden="true" />
                  <p>{t("offlineDownloadBlocked")}</p>
                </div>
              )}
              <div className="model-list">
                {models.map((model) => (
                  <article className="model-card" key={model.id}>
                    <div className="model-card-icon">
                      <Cpu size={20} aria-hidden="true" />
                    </div>
                    <div className="model-card-main">
                      <div className="model-title-row">
                        <h2>{model.id}</h2>
                        {model.recommended && (
                          <span className="recommended-badge">
                            {t("recommended")}
                          </span>
                        )}
                        {model.selected && (
                          <span className="selected-badge">{t("model")}</span>
                        )}
                      </div>
                      <p>{model.description}</p>
                      <span className="model-dimensions">
                        {model.dimensions} {t("dimensions")} ·{" "}
                        {model.downloaded ? t("downloaded") : t("notDownloaded")}
                      </span>
                      <p className="model-integrity-status">
                        {integrity[model.id] === true
                          ? t("verifiedIntegrity")
                          : integrity[model.id] === false &&
                              model.integrityManifestAvailable
                            ? t("failedIntegrity")
                            : model.integrityManifestAvailable
                              ? t("integrityNotVerified")
                              : t("missingIntegrity")}
                      </p>
                    </div>
                    <div className="model-actions">
                      {model.downloaded ? (
                        <>
                          <button
                            type="button"
                            className="secondary-button model-action-button"
                            disabled={model.selected}
                            onClick={() => onSelectEmbeddingModel(model)}
                          >
                            {t("selectEmbedding")}
                          </button>
                          <button
                            type="button"
                            className="text-button"
                            onClick={() => void verify(model)}
                          >
                            {t("verifyIntegrity")}
                          </button>
                          <button
                            type="button"
                            className="text-button danger-text"
                            disabled={model.selected}
                            onClick={() => onDeleteEmbeddingCache(model)}
                          >
                            {t("deleteEmbeddingCache")}
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          className="secondary-button model-action-button"
                          disabled={settings.offlineMode || downloadActive}
                          onClick={() => requestDownload(model.id, "embedding")}
                        >
                          <Download size={15} aria-hidden="true" />
                          {download?.modelId === model.id &&
                          ["error", "cancelled"].includes(download.status)
                            ? t("retryDownload")
                            : t("pullModel")}
                        </button>
                      )}
                    </div>
                  </article>
                ))}
              </div>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  const gibibytes = bytes / 1024 ** 3;
  return `${gibibytes.toFixed(1)} GiB`;
}
