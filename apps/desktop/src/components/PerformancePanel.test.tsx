import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PerformancePanel } from "./PerformancePanel";
import type { AppSettings, HardwareRecommendations } from "../types";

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
  offlineMode: true,
  performanceProfile: "balanced",
  customContextTokens: null,
  customEmbeddingBatchSize: null,
  customGpuLayers: null,
};

const recommendations: HardwareRecommendations = {
  hardware: {
    cpu: {
      architecture: "x86_64",
      brand: "Example CPU",
      logicalCores: 8,
      physicalCores: 4,
    },
    memory: { totalBytes: 16 * 1024 ** 3, availableBytes: null },
    disk: { totalBytes: 100 * 1024 ** 3, availableBytes: 1 * 1024 ** 3 },
    gpus: [],
    detectionNotes: [],
  },
  tuning: {
    profile: "balanced",
    contextTokens: 4096,
    embeddingBatchSize: 8,
    memoryReservePercent: 25,
    gpuOffload: "auto",
    gpuLayers: null,
  },
  acceleration: "cpu",
  gpuAccelerationAvailable: false,
  gpuAccelerationGuaranteed: false,
  usableMemoryBytes: 12 * 1024 ** 3,
  usableVramBytes: null,
  unifiedMemory: false,
  recommendedEmbeddingBatchSize: 8,
  models: [
    {
      id: "qwen3:1.7b",
      displayName: "Qwen3 1.7B",
      parameterSize: "1.7B",
      quantization: "Q4_K_M",
      estimatedWeightBytes: 1400 * 1024 ** 2,
      estimatedContextBytes: 384 * 1024 ** 2,
      estimatedTotalBytes: 2 * 1024 ** 3,
      minimumTotalMemoryBytes: 4 * 1024 ** 3,
      fit: "cpuOnly",
      estimatedGpuLayers: null,
      recommended: true,
      reasons: [],
    },
  ],
  recommendedModelId: "qwen3:1.7b",
  notes: [],
};

function renderPanel(overrides: Partial<HardwareRecommendations> = {}) {
  const onApplyProfile = vi.fn().mockResolvedValue(undefined);
  const onReleaseModels = vi.fn().mockResolvedValue(true);
  render(
    <PerformancePanel
      settings={settings}
      recommendations={{ ...recommendations, ...overrides }}
      onApplyProfile={onApplyProfile}
      onReleaseModels={onReleaseModels}
    />,
  );
  return { onApplyProfile, onReleaseModels };
}

describe("PerformancePanel", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("shows unknown hardware values honestly and warns about low disk", () => {
    renderPanel();

    // Available memory, VRAM, and GPU are unknown; the panel must say so.
    expect(screen.getByText(/Available memory: Unknown/)).toBeInTheDocument();
    expect(screen.getByText("No GPU detected")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent(/Available disk space is low/);
    expect(screen.getByText(/CPU-only/)).toBeInTheDocument();
  });

  it("applies a named profile without custom overrides", async () => {
    const { onApplyProfile } = renderPanel();

    fireEvent.click(screen.getByRole("radio", { name: "Economy" }));
    fireEvent.click(screen.getByRole("button", { name: "Apply profile" }));

    await waitFor(() => expect(onApplyProfile).toHaveBeenCalledOnce());
    expect(onApplyProfile).toHaveBeenCalledWith("economy", undefined);
  });

  it("applies validated custom overrides and rejects out-of-range values", async () => {
    const { onApplyProfile } = renderPanel();

    fireEvent.click(screen.getByRole("radio", { name: "Custom" }));
    fireEvent.change(screen.getByLabelText("Context tokens"), {
      target: { value: "2048" },
    });
    fireEvent.change(screen.getByLabelText("Embedding batch size"), {
      target: { value: "4" },
    });
    fireEvent.change(screen.getByLabelText("GPU layers"), {
      target: { value: "8" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply profile" }));

    await waitFor(() => expect(onApplyProfile).toHaveBeenCalledOnce());
    expect(onApplyProfile).toHaveBeenCalledWith("custom", {
      contextTokens: 2048,
      embeddingBatchSize: 4,
      gpuLayers: 8,
    });

    fireEvent.change(screen.getByLabelText("Embedding batch size"), {
      target: { value: "999" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply profile" }));

    expect(screen.getByText("Custom limits are out of the allowed range.")).toBeInTheDocument();
    expect(onApplyProfile).toHaveBeenCalledOnce();
  });

  it("releases the idle embedding model and reports the result", async () => {
    const { onReleaseModels } = renderPanel();

    fireEvent.click(
      screen.getByRole("button", { name: "Release idle embedding model" }),
    );

    await waitFor(() => expect(onReleaseModels).toHaveBeenCalledOnce());
    expect(
      await screen.findByText("Idle embedding model released."),
    ).toBeInTheDocument();
  });

  it("localizes classifications in Turkish", () => {
    render(
      <PerformancePanel
        settings={{ ...settings, locale: "tr" }}
        recommendations={recommendations}
        onApplyProfile={vi.fn()}
        onReleaseModels={vi.fn()}
      />,
    );

    expect(screen.getAllByText(/Yalnızca CPU/).length).toBeGreaterThan(0);
    expect(screen.getByText(/Kullanılabilir disk alanı az/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Profili uygula" })).toBeInTheDocument();
  });
});

