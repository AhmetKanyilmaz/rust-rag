import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ChatEvent, ChatRequest } from "../types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauri: vi.fn(),
  listen: vi.fn(),
  open: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
  isTauri: mocks.isTauri,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listen,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: mocks.open,
}));

const request: ChatRequest = {
  generationId: "generation-1",
  question: "What is in this document?",
  history: [],
  confirmRemote: false,
  model: "qwen2.5:3b",
};

describe("desktop bridge", () => {
  beforeEach(() => {
    vi.resetModules();
    vi.clearAllMocks();
    vi.stubEnv("VITE_PREVIEW_MODE", "false");
    mocks.isTauri.mockReturnValue(true);
  });

  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("streams only matching generation events and releases its listener", async () => {
    let dispatch: ((event: { payload: ChatEvent }) => void) | undefined;
    const unlisten = vi.fn();
    mocks.listen.mockImplementation(
      async (
        _name: string,
        handler: (event: { payload: ChatEvent }) => void,
      ) => {
        dispatch = handler;
        return unlisten;
      },
    );
    mocks.invoke.mockResolvedValue(request.generationId);
    const { bridge } = await import("./bridge");
    const received: ChatEvent[] = [];

    await bridge.startChat(request, (event) => received.push(event));
    dispatch?.({
      payload: {
        generationId: "another-generation",
        kind: "text",
        text: "ignored",
      },
    });
    dispatch?.({
      payload: { generationId: request.generationId, kind: "text", text: "Answer" },
    });
    dispatch?.({
      payload: {
        generationId: request.generationId,
        kind: "completed",
        answer: { answer: "Answer", citations: [], insufficientEvidence: false },
      },
    });

    expect(received).toHaveLength(2);
    expect(received[0]).toMatchObject({ kind: "text", text: "Answer" });
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it("forwards cancellation to the Rust IPC command", async () => {
    const { bridge } = await import("./bridge");

    await bridge.cancelChat("generation-1");

    expect(mocks.invoke).toHaveBeenCalledWith("cancel_chat", {
      generationId: "generation-1",
    });
  });

  it("labels browser preview and never returns a mock answer", async () => {
    mocks.isTauri.mockReturnValue(false);
    vi.stubEnv("VITE_PREVIEW_MODE", "true");
    const { bridge, isBrowserPreview } = await import("./bridge");

    expect(isBrowserPreview).toBe(true);
    expect(await bridge.listDocuments()).toEqual([]);
    await expect(
      bridge.startChat(request, () => undefined),
    ).rejects.toThrow("browser preview never runs mock inference");
    expect(mocks.invoke).not.toHaveBeenCalled();
  });
});
