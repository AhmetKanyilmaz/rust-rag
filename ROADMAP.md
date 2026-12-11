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

## Phase 9 — Hardware-aware performance tuning

### Phase 9.1 — Hardware detection and model recommendations

- [x] Add cross-platform hardware detection for total/available system memory,
  CPU architecture and logical/physical cores, and available disk space.
- [x] Detect GPU vendor, name, and VRAM where the platform exposes it reliably
  (Linux `nvidia-smi` plus PCI sysfs for AMD/Intel, Windows WMI, Apple Silicon
  unified memory); leave unreadable values as unknown and fall back to CPU-only.
- [x] Add hardware-aware Qwen3 1.7B/4B/8B (Q4_K_M) recommendations that account
  for weights, context memory, system memory, and available VRAM, distinguishing
  CPU, GPU, and hybrid inference without guaranteeing GPU acceleration.
- [x] Define Economy, Balanced, Performance, and Custom performance profiles with
  validated custom overrides and memory-budgeted embedding batch sizes.
- [x] Expose hardware profiles and recommendations through typed Tauri IPC
  (`get_hardware_profile`, `get_hardware_recommendations`) and typed frontend
  bridge bindings; reuse the existing `sysinfo`/model-management code.
- [x] Add targeted unit tests with mock hardware profiles (CPU-only, discrete GPU,
  small VRAM/hybrid, unified memory, unknown memory, profile and input
  validation, batch bounds, Linux probe parsing); no models are downloaded and
  no administrator permissions are required.

### Phase 9.2 — Retrieval and context assembly performance

- [x] Compute similarity directly from stored little-endian embedding blobs
  instead of decoding a `Vec<f32>` per scanned chunk, skip rejected rows before
  allocating identifiers, short-circuit zero candidate limits, and keep the
  deterministic chunk-identifier tie-break at the heap cut-off.
- [x] Load semantic candidates with one batched `IN` query instead of one
  `SELECT` per candidate, preserving the existing ranking and result fields.
- [x] Assemble prompt context in linear time: track the encoded evidence array
  length incrementally, skip duplicate chunk evidence, and build the retained
  history prefix once instead of re-serializing the whole prompt per candidate.
- [x] Add a reusable, hardware-bounded embedding runtime with single-flight
  initialization, serialized inference, idle release, and batch re-tuning
  without reloading model weights; the cache never downloads weights.
- [x] Add a deterministic in-process retrieval performance harness (synthetic
  corpus, latency percentiles, peak RSS, database size) that is `#[ignore]`d by
  default and requires no model download.
- [x] Validate Phase 9.2 with `cargo check --workspace`, Clippy with
  `-D warnings` for the application and retrieval crates, application and
  retrieval tests (39 passed, 2 ignored), one manual harness run (4000 chunks,
  20 searches, ~21 ms median search latency in an unoptimized debug build), and
  `git diff --check`.
- [x] Reuse the embedding runtime in the desktop Tauri commands so one model
  stays resident per process: indexing, document reindexing, chat retrieval,
  workspace restore, and embedding-model switching all borrow the shared
  provider through an exclusive lease instead of opening one per operation.
- [x] Apply existing hardware-aware batch settings: startup detection seeds the
  batch size once, hardware recommendation requests refresh it for the chosen
  performance profile, and the resident provider is re-tuned without reloading
  weights; zero or missing values fall back to the safe minimum.
- [x] Handle model changes and cache invalidation safely: selecting another
  embedding model releases the resident provider after reindexing, deleting a
  non-indexed model cache releases it too, failed loads never leave a cached
  model behind, and a lease cannot be invalidated while in use.
- [x] Preserve concurrency and cancellation behaviour: leases serialize
  inference but are dropped before answer streaming starts, so a chat turn never
  blocks imports or cache release for the length of the answer, and the existing
  cancellation token, job registry, and per-workspace search filters are
  unchanged.
- [x] Add targeted integration tests: desktop runtime sharing and batch-size
  bounds, hardware batch-size bounds for unknown and roomy memory, plus
  model-free retrieval runtime tests for failed-load cache invalidation and
  invalid batch rejection.
- [x] Finalize Phase 9.2 validation with `cargo clippy --all-targets -D warnings`
  for the desktop, retrieval, and application crates, desktop unit tests (24
  passed), retrieval unit and integration tests (27 passed, 2 model-dependent
  or manual tests ignored), `cargo fmt --check`, and `git diff --check`; the
  manual performance harness was not re-run.

### Phase 9.3 — Performance settings UI and integration

- [x] Add a performance settings panel that shows detected CPU architecture,
  brand, and cores, total/available system memory, GPU vendor/name/VRAM (or
  unified memory), and total/available disk space; unreadable values are shown
  as unknown instead of placeholders that imply a measurement.
- [x] Offer Economy, Balanced, Performance, and Custom profiles with Turkish and
  English labels inside the existing settings cards, reusing current styles.
  Custom context (512–32768 tokens), embedding batch (1–64), and GPU layer
  (0–256) inputs are validated before applying.
- [x] Persist the selected profile and custom overrides in desktop settings and
  restore them on startup: `AppState::new` resolves the embedding batch size
  from the saved profile (invalid profiles fall back to Balanced), and
  `save_settings` re-applies the bounded batch size to the resident provider.
- [x] Add `apply_performance_profile`, which validates overrides, persists the
  profile, applies the effective context budget and embedding batch size, and
  never changes the provider or generation model. Hardware recommendation
  requests are now read-only and no longer mutate active settings.
- [x] Add `release_embedding_runtime` to release an idle embedding model; an
  active lease is never released, so indexing, import, restore, and
  cancellation behaviour is unchanged.
- [x] Display GPU, Hybrid, CPU-only, Insufficient, and Unknown compatibility
  classifications with estimated model memory, recommended context size,
  per-classification explanations, an explicit "GPU acceleration is never
  guaranteed" notice, and a low-disk warning below 2 GiB of free space.
- [x] Add targeted frontend tests for unknown hardware values, low-disk warning,
  named and custom profile application, custom range rejection, idle model
  release, Turkish localization, and the new bridge commands.
- [x] Add targeted backend tests for settings persistence across reload, invalid
  profile/override rejection, startup batch-size restoration from a saved custom
  profile, fallback for an invalid profile, and safe runtime release.
- [x] Phase 9.3 validation: frontend typecheck, lint, and all 18 Vitest tests
  passed. Rust `cargo fmt --check`, `cargo check -p rust-rag-desktop --tests`,
  and Clippy with `-D warnings` passed; desktop unit tests passed 27 tests
  (0 failed) after pointing `ORT_LIB_LOCATION` at the cached ONNX Runtime
  library. A separate offline target directory on the roomy `/tmp` volume was
  used because the root filesystem had ~1.2 GB free and no cached `deps`. See
  TESTING.md. No release build, model download, benchmark, commit, or push was
  performed.

## Ongoing acceptance criteria

- No mandatory cloud services, telemetry, paid dependencies, or hardcoded
  credentials.
- Local document processing and retrieval do not transmit user data.
- Dependencies and model licenses, platform support, and resource requirements
  are reviewed before adoption.
