import { useState } from "react";
import { Check, KeyRound, Link2, Save, ShieldCheck, WifiOff } from "lucide-react";

import { PerformancePanel } from "./PerformancePanel";
import { bridge } from "../lib/bridge";
import { providerLabel, translate } from "../lib/i18n";
import type {
  AppSettings,
  CustomPerformanceTuning,
  EmbeddingModelStatus,
  HardwareRecommendations,
  PerformanceProfile,
  ProviderId,
  ProviderStatus,
  SettingsResponse,
} from "../types";

type Props = {
  settings: AppSettings;
  settingsResponse: SettingsResponse | null;
  models: EmbeddingModelStatus[];
  providerStatus: ProviderStatus | null;
  hardware: HardwareRecommendations | null;
  saveError: string | null;
  saving: boolean;
  previewMode: boolean;
  onChange: (settings: AppSettings) => void;
  onSave: (settings: AppSettings, apiKey?: string) => Promise<void>;
  onRemoveApiKey: () => Promise<void>;
  onCheckProvider: (confirmRemote: boolean) => Promise<void>;
  onApplyProfile: (
    profile: PerformanceProfile,
    custom?: CustomPerformanceTuning,
  ) => Promise<void>;
  onReleaseModels: () => Promise<boolean>;
  onThemeToggle: () => void;
  isDark: boolean;
};

const providers: ProviderId[] = [
  "native",
  "ollama",
  "openai",
  "gemini",
  "anthropic",
  "openai-compatible",
];

export function SettingsPanel({
  settings,
  settingsResponse,
  models,
  providerStatus,
  hardware,
  saveError,
  saving,
  previewMode,
  onChange,
  onSave,
  onRemoveApiKey,
  onCheckProvider,
  onApplyProfile,
  onReleaseModels,
  onThemeToggle,
  isDark,
}: Props) {
  const [apiKey, setApiKey] = useState("");
  const [localMessage, setLocalMessage] = useState<string | null>(null);
  const t = (key: Parameters<typeof translate>[1]) =>
    translate(settings.locale, key);
  const isNative = settings.provider === "native";
  const usesApiKey = !isNative && settings.provider !== "ollama";
  const isRemote = !isNative && (usesApiKey || endpointIsRemote(settings.endpoint));
  const providerKeyStatus =
    settingsResponse?.provider === settings.provider ? settingsResponse : null;

  const update = <K extends keyof AppSettings>(
    key: K,
    value: AppSettings[K],
  ) => onChange({ ...settings, [key]: value });

  const submit = async (event: React.FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setLocalMessage(null);
    try {
      await onSave(settings, usesApiKey ? apiKey || undefined : undefined);
      setApiKey("");
      setLocalMessage(t("saved"));
    } catch (error) {
      setLocalMessage(error instanceof Error ? error.message : t("error"));
    }
  };

  const checkProvider = async () => {
    if (isRemote && !window.confirm(t("remoteDisclosure"))) return;
    setLocalMessage(null);
    try {
      await onCheckProvider(isRemote);
    } catch (error) {
      setLocalMessage(error instanceof Error ? error.message : t("error"));
    }
  };

  const selectModel = async () => {
    setLocalMessage(null);
    try {
      const path = await bridge.selectNativeModel();
      if (path) update("nativeModelPath", path);
    } catch (error) {
      setLocalMessage(error instanceof Error ? error.message : t("error"));
    }
  };

  return (
    <section className="page-section settings-page" aria-labelledby="settings-heading">
      <div className="page-heading-row">
        <div>
          <p className="eyebrow">{t("settings")}</p>
          <h1 id="settings-heading">{t("settingsTitle")}</h1>
        </div>
        <span className="local-only-badge">
          <ShieldCheck size={15} aria-hidden="true" />
          {t("offline")}
        </span>
      </div>

      <form className="settings-form" onSubmit={(event) => void submit(event)}>
        <section className="settings-card">
          <div className="settings-card-heading">
            <div className="settings-icon"><Link2 size={18} /></div>
            <div>
              <h2>{t("provider")}</h2>
              {!isNative && <p>{t("remoteDisclosure")}</p>}
            </div>
          </div>

          <div className="form-grid">
            <label className="field">
              <span>{t("provider")}</span>
              <select
                value={settings.provider}
                onChange={(event) =>
                  update("provider", event.target.value as ProviderId)
                }
              >
                {providers.map((provider) => (
                  <option value={provider} key={provider}>
                    {providerLabel(settings.locale, provider)}
                  </option>
                ))}
              </select>
            </label>
            {isNative ? (
              <>
                <div className="field field-wide">
                  <button type="button" className="secondary-button" onClick={() => void selectModel()} disabled={previewMode}>
                    {t("selectGguf")}
                  </button>
                  <small>{settings.nativeModelPath ?? t("noGguf")}</small>
                </div>
                <label className="field">
                  <span>{t("nativeThreads")}</span>
                  <input
                    type="number"
                    min={1}
                    max={256}
                    value={settings.nativeThreads ?? ""}
                    onChange={(event) => update("nativeThreads", event.target.value ? Number(event.target.value) : null)}
                  />
                </label>
                <label className="field">
                  <span>{t("nativeThinking")}</span>
                  <input type="checkbox" checked={settings.nativeThinking}
                    onChange={(event) => update("nativeThinking", event.target.checked)}
                  />
                </label>
              </>
            ) : <>
            <label className="field">
              <span>{t("model")}</span>
              <input
                value={settings.model}
                maxLength={256}
                onChange={(event) => update("model", event.target.value)}
                autoComplete="off"
                required
              />
            </label>
            <label className="field field-wide">
              <span>{t("endpoint")}</span>
              <input
                type="url"
                value={settings.endpoint}
                maxLength={2048}
                onChange={(event) => update("endpoint", event.target.value)}
                autoComplete="url"
                required
              />
              <small>{t("endpointRules")}</small>
            </label>
            </>}
          </div>

          {usesApiKey && (
            <div className="field key-field">
              <label htmlFor="provider-key">{t("apiKey")}</label>
              <div className="key-entry-row">
                <KeyRound size={17} aria-hidden="true" />
                <input
                  id="provider-key"
                  type="password"
                  value={apiKey}
                  maxLength={4096}
                  onChange={(event) => setApiKey(event.target.value)}
                  autoComplete="new-password"
                  aria-describedby="key-status"
                />
              </div>
              <small id="key-status">
                {providerKeyStatus?.apiKeyConfigured
                  ? t("apiKeyStored")
                  : t("apiKeyMissing")}
              </small>
              {providerKeyStatus?.credentialStoreError && (
                <small className="inline-error">
                  {providerKeyStatus.credentialStoreError}
                </small>
              )}
              {providerKeyStatus?.apiKeyConfigured && (
                <button
                  type="button"
                  className="text-button danger-text"
                  onClick={() =>
                    void onRemoveApiKey().catch((error: unknown) =>
                      setLocalMessage(
                        error instanceof Error ? error.message : t("error"),
                      ),
                    )
                  }
                >
                  {t("removeKey")}
                </button>
              )}
            </div>
          )}

          <div className="settings-actions">
            <button
              className="secondary-button"
              type="button"
              onClick={() => void checkProvider()}
              disabled={previewMode || (isNative && (!settings.nativeModelPath ||
                providerKeyStatus?.nativeModelPath !== settings.nativeModelPath))}
            >
              <Link2 size={16} aria-hidden="true" />
              {t(isNative ? "checkGguf" : "checkConnection")}
            </button>
            {providerStatus?.provider === settings.provider && (
              <span
                className={`connection-result ${
                  providerStatus.available ? "connection-success" : "inline-error"
                }`}
                role="status"
              >
                {providerStatus.available ? t(isNative ? "ggufAvailable" : "connected") : t("unavailable")}
              </span>
            )}
          </div>
        </section>

        <section className="settings-card">
          <div className="settings-card-heading">
            <div className="settings-icon"><WifiOff size={18} /></div>
            <div>
              <h2>{t("offlineMode")}</h2>
              <p>{t("offlineDescription")}</p>
            </div>
          </div>
          <label className="switch-row">
            <input
              type="checkbox"
              checked={settings.offlineMode}
              onChange={(event) => update("offlineMode", event.target.checked)}
            />
            <span>{t("offlineMode")}</span>
          </label>
          {isRemote && (
            <p className="privacy-disclosure">{t("remoteDisclosure")}</p>
          )}
        </section>

        <PerformancePanel
          settings={settings}
          recommendations={hardware}
          onApplyProfile={onApplyProfile}
          onReleaseModels={onReleaseModels}
        />

        <section className="settings-card">
          <div className="settings-card-heading">
            <div className="settings-icon"><Save size={18} /></div>
            <div>
              <h2>{t("settings")}</h2>
              <p>{t("localPreferences")}</p>
            </div>
          </div>
          <div className="form-grid">
            <label className="field">
              <span>{t("embeddingModel")}</span>
              <select
                value={settings.embeddingModel}
                onChange={(event) => update("embeddingModel", event.target.value)}
              >
                {(models.length > 0
                  ? models.map((model) => model.id)
                  : ["multilingual-e5-small", "bge-m3"]
                ).map((id) => (
                  <option value={id} key={id}>{id}</option>
                ))}
              </select>
            </label>
            <label className="field">
              <span>{t("topK")}</span>
              <input
                type="number"
                min={1}
                max={50}
                value={settings.topK}
                onChange={(event) => update("topK", Number(event.target.value))}
              />
            </label>
            <label className="field">
              <span>{t("temperature")}</span>
              <input
                type="number"
                min={0}
                max={2}
                step={0.1}
                value={settings.temperature}
                onChange={(event) =>
                  update("temperature", Number(event.target.value))
                }
              />
            </label>
            <label className="field">
              <span>{t("contextWindow")}</span>
              <input
                type="number"
                min={256}
                max={65536}
                step={256}
                value={isNative ? settings.nativeContextWindow : settings.contextWindow}
                onChange={(event) =>
                  update(isNative ? "nativeContextWindow" : "contextWindow", Number(event.target.value))
                }
              />
            </label>
            <label className="field">
              <span>{t("language")}</span>
              <select
                value={settings.locale}
                onChange={(event) =>
                  update("locale", event.target.value as AppSettings["locale"])
                }
              >
                <option value="en">{t("english")}</option>
                <option value="tr">{t("turkish")}</option>
              </select>
            </label>
            <label className="field">
              <span>{t("theme")}</span>
              <button
                type="button"
                className="secondary-button theme-button"
                onClick={onThemeToggle}
              >
                <span>{isDark ? t("dark") : t("light")}</span>
                <Check size={16} aria-hidden="true" />
              </button>
            </label>
          </div>
        </section>

        {(localMessage || saveError) && (
          <p
            className={saveError || localMessage !== t("saved") ? "inline-error form-message" : "success-message form-message"}
            role="status"
          >
            {saveError ?? localMessage}
          </p>
        )}
        <div className="settings-footer">
          <button type="submit" className="primary-button" disabled={saving}>
            <Save size={16} aria-hidden="true" />
            {saving ? t("saving") : t("save")}
          </button>
        </div>
      </form>
    </section>
  );
}

function endpointIsRemote(endpoint: string): boolean {
  try {
    const url = new URL(endpoint);
    return !["localhost", "127.0.0.1", "::1", "[::1]"].includes(url.hostname);
  } catch {
    return true;
  }
}
