import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { SetupWizard } from "./SetupWizard";
import type { AppSettings, SystemOverview } from "../types";

const settings: AppSettings = {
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
  performanceProfile: "balanced",
  customContextTokens: null,
  customEmbeddingBatchSize: null,
  customGpuLayers: null,
};

const overview: SystemOverview = {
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

describe("SetupWizard", () => {
  afterEach(cleanup);

  it("completes local setup without enabling external access", async () => {
    const onComplete = vi.fn().mockResolvedValue(undefined);
    render(
      <SetupWizard
        settings={settings}
        overview={overview}
        busy={false}
        onComplete={onComplete}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Finish setup" }));

    await waitFor(() => expect(onComplete).toHaveBeenCalledOnce());
    expect(onComplete.mock.calls[0][0]).toMatchObject({
      setupCompleted: true,
      provider: "ollama",
      offlineMode: true,
    });
    expect(onComplete.mock.calls[0][1]).toBeUndefined();
  });

  it("requires explicit consent and an API key before external setup", async () => {
    const onComplete = vi.fn().mockResolvedValue(undefined);
    render(
      <SetupWizard
        settings={settings}
        overview={overview}
        busy={false}
        onComplete={onComplete}
      />,
    );

    fireEvent.click(screen.getByText("External API", { exact: true }));
    fireEvent.click(screen.getByRole("button", { name: "Finish setup" }));
    expect(onComplete).not.toHaveBeenCalled();

    fireEvent.click(
      screen.getByRole("checkbox", {
        name: /I understand that selected questions/,
      }),
    );
    fireEvent.change(screen.getByLabelText(/API key/), {
      target: { value: "example-not-a-secret" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Finish setup" }));

    await waitFor(() => expect(onComplete).toHaveBeenCalledOnce());
    expect(onComplete.mock.calls[0][0]).toMatchObject({
      setupCompleted: true,
      provider: "openai",
      offlineMode: false,
    });
    expect(onComplete.mock.calls[0][1]).toBe("example-not-a-secret");
  });
});
