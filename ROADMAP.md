# Roadmap

This roadmap is directional. Each phase should be scoped and validated before
implementation; model files are never downloaded automatically.

## Phase 1 — Workspace and project foundation

- [x] Inspect the repository and Rust toolchain.
- [x] Create a modular Cargo workspace for core, ingestion, retrieval, providers,
  and CLI.
- [x] Document project requirements, architecture, and development standards.
- [x] Configure formatting, linting, and a basic CLI smoke test.

## Phase 2 — Document ingestion and chunking

- [x] Ingest PDF, DOCX, TXT, and Markdown files fully offline.
- [x] Preserve content hashes, content-addressed document IDs, chunk IDs,
  filenames, byte offsets, and available page/section metadata.
- [x] Normalize Unicode text while preserving paragraph and heading boundaries.
- [x] Add configurable token-aware chunking with boundary preference and overlap.
- [x] Enforce input and DOCX expansion limits; report malformed, unsupported,
  empty, encrypted, and OCR-required documents.
- [x] Add a CLI `ingest` command, fixtures, and focused unit/integration tests.

## Phase 3 — Local retrieval and embeddings

- [x] Add an embedding-provider contract and local FastEmbed CPU backend.
- [x] Evaluate multilingual E5 Small and BGE-M3; select E5 Small as the
  lightweight default and expose quantized BGE-M3 as an alternative.
- [x] Add explicit, revision-pinned model downloads and configurable model/data
  directories; normal index/search commands only load local files.
- [x] Persist source-aware chunks and embeddings in SQLite; use FTS5 BM25 for
  lexical search and reciprocal-rank fusion for hybrid results.
- [x] Add CLI model, index, search, document-list, delete, and reindex commands.
- [x] Cover Turkish/English search paths, metadata, persistence, duplicate
  detection, vector dimensions, ranking, deletion, and offline model checks
  using a deterministic mock provider.
- [x] Add an opt-in model-dependent Turkish/English E5 retrieval smoke test;
  it remains ignored unless the model has been explicitly downloaded.
- [ ] Measure Turkish/English retrieval quality, CPU throughput, and peak memory
  with model-dependent datasets on target hardware.

## Phase 4 — Generation providers and grounded answers

- [x] Add an async `LlmProvider` contract with availability checks, streaming,
  cancellation, generation limits, and safe timeout/connection errors.
- [x] Integrate local Ollama model detection and generation without automatic
  model pulls.
- [x] Add optional OpenAI, Gemini, Anthropic, and OpenAI-compatible streaming
  providers with environment-only user credentials.
- [x] Make remote content transfer explicit, prevent silent provider fallback,
  and keep the Ollama path local when configured with a loopback endpoint.
- [x] Compose retrieval and generation with a configurable token budget,
  untrusted-evidence prompting, stable source IDs, and citation validation.
- [x] Add streamed `ask` and interactive `chat` CLI commands, provider
  inventory/availability commands, and JSON citation output.
- [x] Test the RAG pipeline, citation validation, insufficient evidence,
  cancellation, API error redaction, streaming, prompt-injection handling, and
  Turkish/English examples using mocks and local loopback HTTP fixtures.
- [x] Run a live CPU-only Ollama smoke test with Qwen3 1.7B; validate Turkish,
  English, PDF page citations, prompt-injection resistance, and insufficient
  evidence without external network access after setup.
- [ ] Validate optional external provider APIs without making services or
  credentials mandatory.

## Phase 5 — End-to-end validation and performance

- [x] Measure local indexing, hybrid search, generation throughput, process RAM,
  and temporary model/runtime storage on the available CPU-only Codespaces host.
- [x] Exercise live Turkish/English answers, filename/page citations, insufficient
  evidence, prompt-injection handling, persistence, and document deletion.
- [x] Verify the local RAG pipeline in a network namespace with no external
  route; keep model downloads explicit and outside the offline run.
- [x] Document measured results, commands, and limitations in `BENCHMARKS.md`
  and `TESTING.md`; link them from the README.
- [ ] Validate performance on the 16 GB RAM / 4 GB VRAM target and test Windows
  and macOS builds; Linux packaging is validated in Phase 6.

## Phase 6 — Desktop application and user interface

- [x] Add a Tauri 2 composition root that reuses the existing RAG crates.
- [x] Add typed IPC commands/events for settings, documents, models, progress,
  streaming answers, and cancellation; keep blocking tasks off the UI runtime.
- [x] Build a responsive three-column React interface with chat, source
  citations/previews, document management, model status, and provider settings.
- [x] Add English/Turkish strings, light/dark themes, and an explicitly labeled
  browser preview that never substitutes mock answers or documents.
- [x] Store remote provider API keys in the OS credential store; restrict Tauri
  capabilities and CSP, validate IPC input, and keep forwarded preview ports
  private.
- [x] Add frontend tests and document desktop/preview setup and Linux packages.
- [x] Compile the native Linux Tauri app, pass IPC tests, and produce a Debian
  release package after installing GTK/WebKit development packages.
- [ ] Launch and exercise the Linux desktop GUI, then verify native desktop
  builds on Windows and macOS.

## Phase 7 — Model management and first-run setup

- [x] Add an English/Turkish first-run wizard for local Ollama or explicitly
  selected external APIs; preserve API keys only in OS credential storage.
- [x] Detect local memory, free disk space, CPU count, Ollama installation and
  service state, plus actual installed-model metadata.
- [x] Add installed/available model library tabs for Qwen3 1.7B, 4B, 8B, custom
  Ollama tags, and actual local size/parameter/quantization metadata.
- [x] Add explicit, cancellable Ollama and embedding downloads with progress,
  retry and supported resume; require online mode and a per-download consent.
- [x] Manage E5 Small and quantized BGE-M3 caches, local SHA-256 integrity
  manifests, safe deletion, and confirmed transactional re-embedding.
- [x] Add deterministic local HTTP download-resume and mock re-embedding tests;
  no real model weights are used by the default test suite.
- [x] Run full workspace, frontend, Clippy, and native Linux release validation.

## Phase 8 — Persistent chat, workspaces, and document management

- [x] Add transactional, versioned SQLite migrations for workspaces, document
  memberships, conversations, and messages while preserving existing indexes.
- [x] Persist streamed, cancelled, interrupted, and completed messages with
  structured citations; support local titles, conversation search, rename,
  delete, retry, and edit.
- [x] Scope document membership, browsing, and both retrieval rankers to the
  active workspace without duplicating document vectors.
- [x] Add workspace CRUD and switching, confirmation before deletion, bounded
  conversation history, and citation availability for removed sources.
- [x] Add document search/filter/sort, source availability, preview, original
  file opening, reindexing, and per-workspace removal.
- [x] Export conversations to Markdown/JSON and back up/restore workspaces with
  archive/path validation, size bounds, SHA-256 checks, and safe rollback.
- [x] Add localized persistent conversation controls, workspace selection,
  document library actions, and confirmation/error states.
- [x] Run full Rust workspace check, Clippy, tests, frontend lint/typecheck/tests
  and production build, native Linux Tauri package build, and `git diff --check`.
- [x] Finalize Phase 8: re-verify desktop frontend tests (12 passed), desktop IPC
  tests (12 passed), frontend lint/typecheck, full workspace tests (76 passed,
  1 model-dependent test ignored), and `git diff --check`; reclaim build-artifact
  disk space before running validation.

## Ongoing acceptance criteria

- No mandatory cloud services, telemetry, paid dependencies, or hardcoded
  credentials.
- Local document processing and retrieval do not transmit user data.
- Dependencies and model licenses, platform support, and resource requirements
  are reviewed before adoption.
