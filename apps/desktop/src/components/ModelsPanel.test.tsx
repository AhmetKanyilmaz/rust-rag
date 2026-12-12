import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ModelsPanel } from "./ModelsPanel";
import type { AppSettings, SystemOverview } from "../types";

const settings: AppSettings = {
  locale: "en",
  setupCompleted: true,
  provider: "ollama",
  model: "qwen3:1.7b",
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
  offlineMode: false,
  performanceProfile: "balanced",
  customContextTokens: null,
  customEmbeddingBatchSize: null,
  customGpuLayers: null,
};

const system: SystemOverview = {
  totalMemoryBytes: 16 * 1024 ** 3,
  availableMemoryBytes: 8 * 1024 ** 3,
  availableDiskBytes: 40 * 1024 ** 3,
  cpuCores: 8,
  ollamaInstalled: true,
  ollamaVersion: "ollama 0.5",
  ollamaRunning: true,
  ollamaError: null,
  installedModels: [],
};

describe("ModelsPanel", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("requests a model download only after explicit confirmation", () => {
    const onDownload = vi.fn();
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
    render(
      <ModelsPanel
        settings={settings}
        models={[]}
        system={system}
        localModels={[]}
        download={null}
        previewMode={false}
        onDownload={onDownload}
        onCancelDownload={vi.fn()}
        onDeleteLocalModel={vi.fn()}
        onDeleteEmbeddingCache={vi.fn()}
        onSelectEmbeddingModel={vi.fn()}
        onSelectGenerationModel={vi.fn()}
        onVerifyEmbeddingModel={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Available" }));
    fireEvent.click(screen.getAllByRole("button", { name: "Download" })[0]);
    expect(confirm).toHaveBeenCalledOnce();
    expect(onDownload).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    fireEvent.click(screen.getAllByRole("button", { name: "Download" })[0]);
    expect(onDownload).toHaveBeenCalledWith("qwen3:1.7b", "ollama");
  });
});
