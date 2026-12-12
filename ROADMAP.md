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

## Phase 10 — Distribution and release engineering

### Phase 10.1 — CI/CD and release infrastructure

- [x] Add a continuous integration workflow that runs Rust formatting, a
  workspace check with `--locked`, Clippy with `-D warnings`, the full workspace
  test suite, and frontend typecheck, lint, tests, and production build; the
  Tauri crate's GTK/WebKit development packages are installed on Linux and the
  model-dependent test stays ignored against an empty model cache.
- [x] Add a repository hygiene job that fails when credentials, private keys,
  model weights, or local SQLite databases are tracked in git.
- [x] Add a reusable cross-platform build matrix (Windows x64 NSIS + MSI, Linux
  x64 DEB + AppImage on the Ubuntu 22.04 glibc baseline, macOS Apple Silicon DMG,
  and a best-effort macOS Intel DMG) that collects installers into per-platform
  workflow artifacts. (Simplified to Windows NSIS, Linux AppImage and macOS
  Intel/ARM64 DMGs in Phase 10.2.)
- [x] Add a manual release workflow with version tag support: it validates the
  tag format, requires `Cargo.toml`, `package.json`, and `tauri.conf.json` to
  agree, rejects a tag that points at another commit, generates sorted SHA-256
  checksums, and creates a **draft** release only.
- [x] Manage dependencies for packaging: keep `fastembed` pinned to `=6.1.0`
  with prebuilt ONNX Runtime binaries, cache Cargo, npm, and the
  `~/.cache/ort.pyke.io` archive, and build from `Cargo.lock` plus
  `package-lock.json` with `--locked` and `npm ci`.
- [x] Add `.github/scripts/verify-fastembed-runtime.sh` to verify the FastEmbed
  pin and features, report the resolved ONNX Runtime archive and its
  static/dynamic link mode, and fail if model weights appear in the model cache.
- [x] Apply minimum GitHub Actions permissions (`contents: read` everywhere,
  `contents: write` only for the draft-release job), pin every third-party action
  to a full commit SHA, disable persisted checkout credentials, and keep all
  publishing manual without storing API keys or model weights.
- [x] Document the build and release procedure, checksum verification, ONNX
  Runtime requirements, and unsigned installer limitations in `RELEASE.md`.
- [x] Run and record CI on GitHub Actions. Run `48841874702` was the first
  successful CI run. Packaging and draft workflow verification are tracked in
  Phase 10.2.

### Phase 10.2 — Simplified distribution and real CI builds

- [x] Simplify the release matrix to four artifacts: Windows x64 NSIS
  `-setup.exe`, Linux x64 AppImage, macOS Intel DMG and macOS ARM64 DMG. MSI and
  DEB are no longer produced or published, and the workflow, release notes and
  all installer globs only accept the simplified set.
- [x] Make Windows packaging independent: a `plan` job resolves the matrix before
  any build, `platforms: windows` runs only the Windows job, Windows is always the
  first matrix entry, `fail-fast` is disabled, and only the macOS Intel entry may
  fail the run.
- [x] Bundle redistributable Windows runtime dependencies: WebView2 is installed
  by the NSIS installer through `embedBootstrapper` (silent) and the official
  Microsoft x64 VC++ redistributable DLLs are staged from the runner's Visual
  Studio installation and shipped as bundle resources
  (`tauri.windows.conf.json` → `msvc-runtime/*.dll`), so users never install
  runtime DLLs manually and there is still a single NSIS `-setup.exe`. NSIS
  installs per user with LZMA compression and English/Turkish languages. The
  unsupported `build.windows.staticVCRuntime` and
  `bundle.windows.bundleVCRuntime` keys are deliberately not used; both are
  rejected by the locked `tauri-utils` 2.9.3 / `tauri-build` 2.6.3 crates.
- [x] Set `macOS.minimumSystemVersion` to `11.0` and keep
  `appimage.bundleMediaFramework` disabled so the DMG/AppImage stay small and the
  host requirements remain explicit.
- [x] Verify ONNX Runtime linking per platform: `ort-sys` links
  `static=onnxruntime` on Linux, Windows and macOS; the new audit fails if a
  shipped binary depends on `onnxruntime.dll`/`libonnxruntime.so`/
  `libonnxruntime.dylib`, or if a macOS build links outside system paths and
  `@executable_path`/`@rpath`.
- [x] Fix Windows app-local VC++ runtime staging and audit. Run
  `48855416907` at `bb67ef4` exposed four missing VC++ v14 DLLs.
  Commit `1ccd238` added the Windows resource overlay and official DLL
  staging. The follow-up handles the actual Visual Studio x64 directory layout,
  spaces in paths, and small AMD64 redistributables. It extracts the NSIS
  installer and checks the packaged binaries and CRT imports. The workflow
  collects one installer, and Windows tests cover both valid and invalid test
  packages. See TESTING.md.
- [x] Add `.github/scripts/verify-installer-runtime.sh`: checks the expected
  installer exists and is not truncated, no model weights are packaged, the
  dynamic dependency list of the shipped binary is printed, the Windows WebView2
  mode and bundled VC++ runtime are enforced, and missing host libraries
  (GTK 3 / WebKitGTK 4.1 for the AppImage) are reported instead of failing
  silently. Warnings are used when a platform cannot be inspected.
- [x] Document that end users need no Rust, Node.js, Python or Git; the first-run
  model setup is unchanged, Ollama is only installed with user consent, and no AI
  model weights are bundled or downloaded by CI.
- [x] Validate workflows locally: `actionlint 1.7.12` reports 0 errors, every
  shell step passes `bash -n`, all seven pinned action SHAs resolve on the GitHub
  API, `windows-latest`/`ubuntu-22.04`/`macos-15`/`macos-15-intel` are listed in
  `actions/runner-images` (`macos-14` is gone), Rust `1.100.1` is published,
  `tauri.conf.json` validates against `schema.tauri.app/config/2`, the `plan` job
  was simulated for `all`/`windows`/`macos`/invalid input, the installer audit was
  exercised against synthetic good and bad Linux AppImages, and
  `git diff --check` is clean.
- [x] Prepare the repository for a first real CI run: confirm the working tree
  contains no `.env`, private key, model weight or SQLite database, keep
  `target/`, `node_modules/` and `dist/` untracked, and document exactly which
  files belong to the Phase 9.3 commit and which belong to the Phase 10.1/10.2
  packaging commit in `RELEASE.md`.
- [ ] Verify the production Windows installer on GitHub Actions and in a
  clean Windows x64 VM. CI passed in runs `48841874702` and `48845249612`.
  Windows packaging run `48855416907` is the only observed packaging run and
  predates the fix. The Windows artifact audit and the clean installation
  checklist in TESTING.md are pending for the application installer.
- [ ] Verify the remaining platform installers and draft release workflow.

## Phase 11 — On-device inference and embeddable SDK

The project owner confirmed that the Phase 10 Windows installer builds and
launches, multilingual-e5-small downloads, and PDF ingestion and indexing
work on Windows. The native engine still requires its own installer check.

### 11.1 — Native GGUF provider

- [x] Add the CPU-first llama.cpp provider behind an opt-in Rust feature. The
  desktop consumes the provider through the same RAG streaming interface as
  Ollama and external providers.
- [x] Select a local GGUF in setup or settings, configure Qwen3 thinking,
  output limits, context and threads, and show loading and generation states.
- [x] Use instance-owned workers and caches, model-load admission, idle
  eviction, cancellation and UTF-8 streaming. Document runtime and model licenses.
- [ ] Confirm a real Qwen3 GGUF run and clean-machine installation of the
  integrated native build across the supported distribution targets.

### 11.2 — Explicit local model management

- [ ] Add an optional model catalog, user-approved downloads, published hashes,
  resumable transfers, storage limits, license display and offline import.

### 11.3 — Hardware acceleration and portability

- [ ] Verify CPU compatibility and performance on x64 and ARM64. Introduce
  separately built CUDA, Vulkan and Metal backends, measure memory and install
  footprint, and keep CPU-only builds independent of GPU SDKs.

### 11.4 — Stable Rust SDK

- [ ] Publish independently selectable document processing, embeddings,
  retrieval and inference components behind a documented Rust facade.
- [ ] Specify instance lifecycle, storage ownership and migrations,
  host-supplied memory and concurrency limits, logging and network policy,
  streaming backpressure, cancellation and error contracts.
- [ ] Keep the desktop as an SDK consumer and test independent engines and
  storage roots in the same process.

### 11.5 — Kotlin and Swift SDK bindings

- [ ] Design UniFFI interfaces, lifecycle and async stream adapters. Verify
  packaging and offline execution on Android and iOS ARM64.

### 11.6 — Dart and C# SDK bindings

- [ ] Design a versioned C ABI with explicit handle and buffer ownership,
  cancellation, structured errors and Dart/C# packaging.

### 11.7 — SDK distribution and compatibility

- [ ] Publish reproducible SDK artifacts, examples, compatibility guarantees,
  third-party dependency notices and model license guidance. Validate offline
  use, upgrades, and host resource limits across the supported targets.

## Ongoing acceptance criteria

- No mandatory cloud services, telemetry, paid dependencies, or hardcoded
  credentials.
- Local document processing and retrieval do not transmit user data.
- Dependencies and model licenses, platform support, and resource requirements
  are reviewed before adoption.
