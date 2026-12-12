import { useState } from "react";
import { Cpu, ShieldCheck, Wifi, WifiOff } from "lucide-react";

import { bridge } from "../lib/bridge";
import { providerLabel, translate } from "../lib/i18n";
import type { AppSettings, ProviderId, SystemOverview } from "../types";

type Props = {
  settings: AppSettings;
  overview: SystemOverview | null;
  busy: boolean;
  onComplete: (settings: AppSettings, apiKey?: string) => Promise<void>;
};

type RemoteProvider = Exclude<ProviderId, "native" | "ollama" | "openai-compatible">;

const remoteProviders: RemoteProvider[] = ["openai", "gemini", "anthropic"];

const providerDefaults: Record<RemoteProvider, { endpoint: string; model: string }> = {
  openai: {
    endpoint: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
  },
  gemini: {
    endpoint: "https://generativelanguage.googleapis.com/v1beta",
    model: "gemini-2.5-flash",
  },
  anthropic: {
    endpoint: "https://api.anthropic.com",
    model: "claude-3-5-haiku-latest",
  },
};

export function SetupWizard({ settings, overview, busy, onComplete }: Props) {
  const [locale, setLocale] = useState(settings.locale);
  const [mode, setMode] = useState<"native" | "local" | "remote">("local");
  const [nativePath, setNativePath] = useState(settings.nativeModelPath);
  const [provider, setProvider] = useState<RemoteProvider>("openai");
  const [apiKey, setApiKey] = useState("");
  const [remoteConfirmed, setRemoteConfirmed] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const t = (key: Parameters<typeof translate>[1]) => translate(locale, key);

  const complete = async () => {
    setError(null);
    if (mode === "native" && !nativePath) {
      setError(t("noGguf"));
      return;
    }
    if (mode === "remote") {
      if (!remoteConfirmed) {
        setError(t("setupRemoteConfirm"));
        return;
      }
      if (!apiKey.trim()) {
        setError(t("setupApiKey"));
        return;
      }
    }
    const next: AppSettings =
      mode !== "remote"
        ? {
            ...settings,
            locale,
            setupCompleted: true,
            provider: mode === "native" ? "native" : "ollama",
            nativeModelPath: nativePath,
            offlineMode: true,
          }
        : {
            ...settings,
            locale,
            setupCompleted: true,
            provider,
            endpoint: providerDefaults[provider].endpoint,
            model: providerDefaults[provider].model,
            offlineMode: false,
          };
    try {
      await onComplete(next, mode === "remote" ? apiKey : undefined);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("setupError"));
    }
  };

  const selectModel = async () => {
    setError(null);
    try {
      const file = await bridge.selectNativeModel();
      if (file) setNativePath(file);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("setupError"));
    }
  };

  return (
    <div className="setup-backdrop">
      <section
        className="setup-dialog"
        aria-labelledby="setup-heading"
        aria-modal="true"
        role="dialog"
      >
        <div className="setup-heading">
          <div className="welcome-orb">
            <ShieldCheck size={25} aria-hidden="true" />
          </div>
          <p className="eyebrow">{t("settings")}</p>
          <h1 id="setup-heading">{t("setupTitle")}</h1>
          <p>{t("setupIntro")}</p>
        </div>

        <label className="field setup-language">
          <span>{t("language")}</span>
          <select
            value={locale}
            onChange={(event) => setLocale(event.target.value as AppSettings["locale"])}
          >
            <option value="en">{t("english")}</option>
            <option value="tr">{t("turkish")}</option>
          </select>
        </label>

        <div className="setup-options">
          <button
            type="button"
            className={`setup-option ${mode === "native" ? "setup-option-selected" : ""}`}
            onClick={() => setMode("native")}
            aria-pressed={mode === "native"}
          >
            <Cpu size={19} aria-hidden="true" />
            <span>
              <strong>{t("native")}</strong>
              <small>{t("nativeSetup")}</small>
            </span>
          </button>
          <button
            type="button"
            className={`setup-option ${mode === "local" ? "setup-option-selected" : ""}`}
            onClick={() => setMode("local")}
            aria-pressed={mode === "local"}
          >
            <WifiOff size={19} aria-hidden="true" />
            <span>
              <strong>{t("setupLocal")}</strong>
              <small>{t("setupLocalDescription")}</small>
            </span>
          </button>
          <button
            type="button"
            className={`setup-option ${mode === "remote" ? "setup-option-selected" : ""}`}
            onClick={() => setMode("remote")}
            aria-pressed={mode === "remote"}
          >
            <Wifi size={19} aria-hidden="true" />
            <span>
              <strong>{t("setupRemote")}</strong>
              <small>{t("setupRemoteDescription")}</small>
            </span>
          </button>
        </div>

        {mode === "native" && (
          <div className="field">
            <button type="button" className="secondary-button" onClick={() => void selectModel()}>
              {t("selectGguf")}
            </button>
            {nativePath && <small>{nativePath}</small>}
          </div>
        )}

        <section className="setup-status-card" aria-label={t("setupHardware")}>
          <div className="setup-status-heading">
            <Cpu size={17} aria-hidden="true" />
            <strong>{t("setupHardware")}</strong>
          </div>
          <div className="setup-stat-grid">
            <span>{t("setupMemory")}</span>
            <strong>
              {overview
                ? formatBytes(overview.availableMemoryBytes)
                : t("loading")}
            </strong>
            <span>{t("setupDisk")}</span>
            <strong>
              {overview?.availableDiskBytes === null ||
              overview?.availableDiskBytes === undefined
                ? "—"
                : formatBytes(overview.availableDiskBytes)}
            </strong>
            <span>{t("setupCpu")}</span>
            <strong>{overview?.cpuCores ?? "—"}</strong>
          </div>
          {mode !== "native" && <div className="setup-ollama-status">
            <span>
              {overview?.ollamaInstalled
                ? t("setupOllamaInstalled")
                : t("setupOllamaMissing")}
              {overview?.ollamaVersion ? ` · ${overview.ollamaVersion}` : ""}
            </span>
            <span>
              {overview?.ollamaRunning
                ? t("setupOllamaRunning")
                : t("setupOllamaStopped")}
            </span>
            <span>
              {t("setupInstalledModels")}:{" "}
              {overview?.installedModels.length ?? 0}
            </span>
          </div>}
          {mode !== "native" && overview && !overview.ollamaInstalled && (
            <p className="setup-guidance">{t("setupInstallGuidance")}</p>
          )}
        </section>

        {mode === "remote" && (
          <section className="setup-remote-settings">
            <label className="field">
              <span>{t("setupProvider")}</span>
              <select
                value={provider}
                onChange={(event) =>
                  setProvider(event.target.value as RemoteProvider)
                }
              >
                {remoteProviders.map((item) => (
                  <option value={item} key={item}>
                    {providerLabel(locale, item)}
                  </option>
                ))}
              </select>
            </label>
            <label className="field">
              <span>{t("setupApiKey")}</span>
              <input
                type="password"
                value={apiKey}
                onChange={(event) => setApiKey(event.target.value)}
                maxLength={4096}
                autoComplete="new-password"
              />
            </label>
            <label className="switch-row">
              <input
                type="checkbox"
                checked={remoteConfirmed}
                onChange={(event) => setRemoteConfirmed(event.target.checked)}
              />
              <span>{t("setupRemoteConfirm")}</span>
            </label>
          </section>
        )}

        {error && <p className="inline-error" role="alert">{error}</p>}
        <button
          type="button"
          className="primary-button setup-submit"
          disabled={busy}
          onClick={() => void complete()}
        >
          {busy ? t("saving") : t("setupFinish")}
        </button>
      </section>
    </div>
  );
}

function formatBytes(bytes: number): string {
  const gibibytes = bytes / 1024 ** 3;
  return `${gibibytes.toFixed(1)} GiB`;
}
