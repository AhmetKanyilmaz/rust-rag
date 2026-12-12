import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { DocumentsPanel } from "./DocumentsPanel";
import type { AppSettings, IndexedDocument } from "../types";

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

const document: IndexedDocument = {
  documentId: "sha256:example",
  filename: "report.txt",
  fileType: "TXT",
  fileHash: "sha256:example",
  chunkCount: 2,
  fileSize: 1536,
  sourceAvailable: false,
  importedAt: "2026-01-02T03:04:05Z",
};

describe("DocumentsPanel", () => {
  afterEach(cleanup);

  it("shows source availability and disables actions for a missing original file", () => {
    render(
      <DocumentsPanel
        settings={settings}
        documents={[document]}
        selectedDocumentId={null}
        progress={null}
        previewMode={false}
        search=""
        sortBy="filename"
        fileType=""
        onChooseFiles={vi.fn()}
        onPreviewFile={vi.fn()}
        onSearchChange={vi.fn()}
        onSortChange={vi.fn()}
        onFileTypeChange={vi.fn()}
        onSelectDocument={vi.fn()}
        onDeleteDocument={vi.fn()}
        onReindexDocument={vi.fn()}
        onOpenOriginal={vi.fn()}
      />,
    );

    expect(screen.getByText("Original source file is unavailable")).toBeVisible();
    expect(screen.getByText(/1\.5 KiB/)).toBeVisible();
    expect(
      screen.getByRole("button", { name: "Open original file report.txt" }),
    ).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "Reindex document report.txt" }),
    ).toBeDisabled();
  });

  it("forwards document search changes", () => {
    const onSearchChange = vi.fn();
    const { container } = render(
      <DocumentsPanel
        settings={settings}
        documents={[]}
        selectedDocumentId={null}
        progress={null}
        previewMode={false}
        search=""
        sortBy="filename"
        fileType=""
        onChooseFiles={vi.fn()}
        onPreviewFile={vi.fn()}
        onSearchChange={onSearchChange}
        onSortChange={vi.fn()}
        onFileTypeChange={vi.fn()}
        onSelectDocument={vi.fn()}
        onDeleteDocument={vi.fn()}
        onReindexDocument={vi.fn()}
        onOpenOriginal={vi.fn()}
      />,
    );
    fireEvent.change(
      within(container).getByRole("textbox", { name: "Search documents" }),
      { target: { value: "report" } },
    );

    expect(onSearchChange).toHaveBeenCalledWith("report");
  });
});
