import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { SettingsPanel } from "./SettingsPanel";
import type { AppSettings } from "../types";

const settings: AppSettings = {
  locale: "en",
  setupCompleted: true,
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

describe("SettingsPanel", () => {
  it("announces settings save failures", () => {
    render(
      <SettingsPanel
        settings={settings}
        settingsResponse={null}
        models={[]}
        providerStatus={null}
        hardware={null}
        saveError="Credential storage is unavailable."
        saving={false}
        previewMode={false}
        onChange={vi.fn()}
        onSave={vi.fn()}
        onRemoveApiKey={vi.fn()}
        onCheckProvider={vi.fn()}
        onApplyProfile={vi.fn()}
        onReleaseModels={vi.fn()}
        onThemeToggle={vi.fn()}
        isDark
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      "Credential storage is unavailable.",
    );
  });
});
