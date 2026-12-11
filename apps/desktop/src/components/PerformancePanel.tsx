import { useEffect, useState } from "react";
import { CircleAlert, Cpu, Gauge, HardDrive, Layers, MemoryStick } from "lucide-react";

import { translate } from "../lib/i18n";
import type { TranslationKey } from "../lib/i18n";
import type {
  AppSettings,
  CustomPerformanceTuning,
  HardwareRecommendations,
  ModelFit,
  PerformanceProfile,
} from "../types";

type Props = {
  settings: AppSettings;
  recommendations: HardwareRecommendations | null;
  onApplyProfile: (
    profile: PerformanceProfile,
    custom?: CustomPerformanceTuning,
  ) => Promise<void>;
  onReleaseModels: () => Promise<boolean>;
};

const profiles: PerformanceProfile[] = [
  "economy",
  "balanced",
  "performance",
  "custom",
];

const profileLabels: Record<PerformanceProfile, TranslationKey> = {
  economy: "profileEconomy",
  balanced: "profileBalanced",
  performance: "profilePerformance",
  custom: "profileCustom",
};

const fitLabels: Record<ModelFit, TranslationKey> = {
  gpu: "compatibilityGpu",
  hybrid: "compatibilityHybrid",
  cpuOnly: "compatibilityCpuOnly",
  insufficient: "compatibilityInsufficient",
  unknown: "compatibilityUnknown",
};

const fitReasons: Record<ModelFit, TranslationKey> = {
  gpu: "fitReasonGpu",
  hybrid: "fitReasonHybrid",
  cpuOnly: "fitReasonCpuOnly",
  insufficient: "fitReasonInsufficient",
  unknown: "fitReasonUnknown",
};

const accelerationLabels = {
  gpu: "accelerationGpu",
  hybrid: "accelerationHybrid",
  cpu: "accelerationCpu",
  unknown: "accelerationUnknown",
} as const;

// Below this much free space model downloads and indexing are risky.
const DISK_WARNING_BYTES = 2 * 1024 ** 3;

const CUSTOM_CONTEXT_MIN = 512;
const CUSTOM_CONTEXT_MAX = 32_768;
const CUSTOM_BATCH_MIN = 1;
const CUSTOM_BATCH_MAX = 64;
const CUSTOM_GPU_LAYERS_MIN = 0;
const CUSTOM_GPU_LAYERS_MAX = 256;

export function PerformancePanel({
  settings,
  recommendations,
  onApplyProfile,
  onReleaseModels,
}: Props) {
  const t = (key: TranslationKey) => translate(settings.locale, key);
  const [profile, setProfile] = useState<PerformanceProfile>(
    settings.performanceProfile,
  );
  const [context, setContext] = useState(
    String(settings.customContextTokens ?? 4096),
  );
  const [batch, setBatch] = useState(
    String(settings.customEmbeddingBatchSize ?? 8),
  );
  const [gpuLayers, setGpuLayers] = useState(
    settings.customGpuLayers === null ? "" : String(settings.customGpuLayers),
  );
  const [applying, setApplying] = useState(false);
  const [releasing, setReleasing] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Mirror persisted values after a save or an external reload.
  useEffect(() => {
    setProfile(settings.performanceProfile);
  }, [settings.performanceProfile]);
  useEffect(() => {
    setContext(String(settings.customContextTokens ?? 4096));
  }, [settings.customContextTokens]);
  useEffect(() => {
    setBatch(String(settings.customEmbeddingBatchSize ?? 8));
  }, [settings.customEmbeddingBatchSize]);
  useEffect(() => {
    setGpuLayers(
      settings.customGpuLayers === null ? "" : String(settings.customGpuLayers),
    );
  }, [settings.customGpuLayers]);

  const hardware = recommendations?.hardware ?? null;
  const availableDisk = hardware?.disk.availableBytes ?? null;
  const lowDisk = availableDisk !== null && availableDisk < DISK_WARNING_BYTES;

  const apply = async () => {
    setMessage(null);
    setError(null);
    const custom = profile === "custom" ? buildCustom() : undefined;
    if (profile === "custom" && custom === null) {
      setError(t("customLimitsInvalid"));
      return;
    }
    setApplying(true);
    try {
      await onApplyProfile(profile, custom ?? undefined);
      setMessage(t("profileApplied"));
    } catch (reason) {
      setError(
        reason instanceof Error && reason.message
          ? reason.message
          : t("performanceError"),
      );
    } finally {
      setApplying(false);
    }
  };

  const release = async () => {
    setMessage(null);
    setError(null);
    setReleasing(true);
    try {
      const released = await onReleaseModels();
      setMessage(released ? t("releaseEmbeddingSuccess") : t("releaseEmbeddingNothing"));
    } catch (reason) {
      setError(
        reason instanceof Error && reason.message
          ? reason.message
          : t("releaseEmbeddingBlocked"),
      );
    } finally {
      setReleasing(false);
    }
  };

  function buildCustom(): CustomPerformanceTuning | null {
    const contextTokens = context.trim() === "" ? null : Number(context);
    const embeddingBatchSize = batch.trim() === "" ? null : Number(batch);
    const gpuLayerCount = gpuLayers.trim() === "" ? null : Number(gpuLayers);
    if (
      !withinRange(contextTokens, CUSTOM_CONTEXT_MIN, CUSTOM_CONTEXT_MAX) ||
      !withinRange(embeddingBatchSize, CUSTOM_BATCH_MIN, CUSTOM_BATCH_MAX) ||
      !withinRange(gpuLayerCount, CUSTOM_GPU_LAYERS_MIN, CUSTOM_GPU_LAYERS_MAX)
    ) {
      return null;
    }
    return {
      contextTokens,
      embeddingBatchSize,
      gpuLayers: gpuLayerCount,
    };
  }


  return (
    <section
      className="settings-card performance-panel"
      aria-labelledby="performance-heading"
    >
      <div className="settings-card-heading">
        <div className="settings-icon">
          <Gauge size={18} />
        </div>
        <div>
          <h2 id="performance-heading">{t("performanceTitle")}</h2>
          <p>{t("performanceDescription")}</p>
        </div>
      </div>

      <h3 className="performance-subheading">{t("detectedHardware")}</h3>
      {!recommendations ? (
        <p className="model-estimate-note">{t("hardwareUnavailable")}</p>
      ) : (
        <>
          <dl className="hardware-facts">
            <div className="hardware-fact">
              <dt><Cpu size={14} aria-hidden="true" /> {t("hardwareCpu")}</dt>
              <dd>
                {hardware?.cpu.architecture ?? t("hardwareUnknown")}
                {hardware?.cpu.brand ? ` · ${hardware.cpu.brand}` : ""}
                {" · "}
                {hardware?.cpu.logicalCores ?? t("hardwareUnknown")}{" "}
                {t("hardwareCores")}
              </dd>
            </div>
            <div className="hardware-fact">
              <dt><MemoryStick size={14} aria-hidden="true" /> {t("hardwareRamTotal")}</dt>
              <dd>
                {displayBytes(hardware?.memory.totalBytes ?? null, t("hardwareUnknown"))}
                {" · "}
                {t("hardwareRamAvailable")}:{" "}
                {displayBytes(hardware?.memory.availableBytes ?? null, t("hardwareUnknown"))}
              </dd>
            </div>
            <div className="hardware-fact">
              <dt><Gauge size={14} aria-hidden="true" /> {t("hardwareGpu")}</dt>
              <dd>
                {hardware && hardware.gpus.length > 0
                  ? hardware.gpus
                      .map((gpu) => {
                        const name = gpu.name ?? gpu.vendor;
                        const vram = displayBytes(gpu.vramBytes, t("hardwareUnknown"));
                        return gpu.unifiedMemory
                          ? `${name} · ${t("hardwareUnifiedMemory")}`
                          : `${name} · ${t("hardwareVram")}: ${vram}`;
                      })
                      .join(" · ")
                  : t("hardwareNoGpu")}
              </dd>
            </div>
            <div className="hardware-fact">
              <dt><HardDrive size={14} aria-hidden="true" /> {t("hardwareDiskAvailable")}</dt>
              <dd>
                {displayBytes(availableDisk, t("hardwareUnknown"))}
                {" / "}
                {displayBytes(hardware?.disk.totalBytes ?? null, t("hardwareUnknown"))}
              </dd>
            </div>
          </dl>
          {lowDisk && (
            <div className="notice-card" role="alert">
              <CircleAlert size={18} aria-hidden="true" />
              <p>{t("storageLow")}</p>
            </div>
          )}
        </>
      )}

      <fieldset className="profile-options">
        <legend className="performance-subheading">{t("performance")}</legend>
        {profiles.map((option) => (
          <label className="profile-option" key={option}>
            <input
              type="radio"
              name="performance-profile"
              value={option}
              checked={profile === option}
              onChange={() => setProfile(option)}
            />
            <span>{t(profileLabels[option])}</span>
          </label>
        ))}
      </fieldset>

      {profile === "custom" && (
        <div className="form-grid performance-custom">
          <label className="field">
            <span>{t("customContext")}</span>
            <input
              type="number"
              min={CUSTOM_CONTEXT_MIN}
              max={CUSTOM_CONTEXT_MAX}
              step={256}
              value={context}
              onChange={(event) => setContext(event.target.value)}
            />
          </label>
          <label className="field">
            <span>{t("customEmbeddingBatch")}</span>
            <input
              type="number"
              min={CUSTOM_BATCH_MIN}
              max={CUSTOM_BATCH_MAX}
              value={batch}
              onChange={(event) => setBatch(event.target.value)}
            />
          </label>
          <label className="field">
            <span>{t("customGpuLayers")}</span>
            <input
              type="number"
              min={CUSTOM_GPU_LAYERS_MIN}
              max={CUSTOM_GPU_LAYERS_MAX}
              value={gpuLayers}
              onChange={(event) => setGpuLayers(event.target.value)}
            />
          </label>
          <p className="field-wide model-estimate-note">{t("customLimitsHint")}</p>
        </div>
      )}

      <div className="settings-actions">
        <button
          type="button"
          className="primary-button"
          onClick={() => void apply()}
          disabled={applying}
        >
          {applying ? t("applyingProfile") : t("applyProfile")}
        </button>
        {(message || error) && (
          <span
            className={error ? "inline-error" : "success-message connection-result"}
            role="status"
          >
            {error ?? message}
          </span>
        )}
      </div>


      {recommendations && (
        <div className="performance-summary">
          <p className="model-estimate-note">
            {t("effectiveContext")}: {recommendations.tuning.contextTokens} ·{" "}
            {t("effectiveEmbeddingBatch")}:{" "}
            {recommendations.recommendedEmbeddingBatchSize}
            {" · "}
            {t("accelerationMode")}:{" "}
            {t(accelerationLabels[recommendations.acceleration])}
          </p>
          <p className="model-estimate-note">{t("gpuNotGuaranteed")}</p>

          <h3 className="performance-subheading">{t("modelCompatibility")}</h3>
          {recommendations.models.length === 0 ? (
            <p className="model-estimate-note">{t("modelNoRecommendation")}</p>
          ) : (
            <div className="model-list">
              {recommendations.models.map((model) => (
                <article className="model-card" key={model.id}>
                  <div className="model-card-icon">
                    <Layers size={20} aria-hidden="true" />
                  </div>
                  <div className="model-card-main">
                    <div className="model-title-row">
                      <h2>{model.displayName}</h2>
                      <span className={`fit-badge fit-${model.fit}`}>
                        {t(fitLabels[model.fit])}
                      </span>
                      {model.recommended && (
                        <span className="recommended-badge">
                          {t("recommended")}
                        </span>
                      )}
                    </div>
                    <span className="model-dimensions">
                      {model.parameterSize} · {model.quantization} ·{" "}
                      {t("modelEstimatedMemory")}: ~
                      {formatBytes(model.estimatedTotalBytes)}
                      {" · "}
                      {t("modelRecommendedContext")}:{" "}
                      {recommendations.tuning.contextTokens}
                      {model.estimatedGpuLayers !== null
                        ? ` · ${t("customGpuLayers")}: ${model.estimatedGpuLayers}`
                        : ""}
                    </span>
                    <p>{t(fitReasons[model.fit])}</p>
                  </div>
                </article>
              ))}
            </div>
          )}
        </div>
      )}

      <div className="settings-actions performance-release">
        <button
          type="button"
          className="secondary-button"
          onClick={() => void release()}
          disabled={releasing}
        >
          {releasing ? t("releasingEmbeddingModel") : t("releaseEmbeddingModel")}
        </button>
      </div>
    </section>
  );
}

function withinRange(value: number | null, min: number, max: number): boolean {
  if (value === null) return true;
  return Number.isFinite(value) && value >= min && value <= max;
}

function displayBytes(bytes: number | null, unknown: string): string {
  if (bytes === null || !Number.isFinite(bytes) || bytes <= 0) return unknown;
  return formatBytes(bytes);
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  return `${(bytes / 1024 ** 3).toFixed(1)} GiB`;
}

