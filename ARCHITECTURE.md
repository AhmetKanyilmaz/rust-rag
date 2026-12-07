# Architecture

## Status

This document describes the Phase 1 workspace boundaries and provisional
technology choices. The crates are scaffolding only; runtime behavior,
document models, storage, and provider integrations have not been implemented.

## Workspace boundaries

```text
rust-rag-core
rust-rag-ingestion
rust-rag-retrieval
rust-rag-providers
rust-rag-cli
```

- **Core** will own shared domain types and contracts, without depending on
  infrastructure-specific crates.
- **Ingestion** will handle supported document formats and retain source
  information needed for citations.
- **Retrieval** will own chunking, embedding/index integration, and search.
- **Providers** will isolate local Ollama and optional external LLM APIs.
- **CLI** is the initial composition root; a future desktop client should reuse
  application capabilities without making the core depend on a UI.

The scaffold intentionally declares no crate-to-crate dependencies until the
shared contracts exist. As implementation begins, keep dependencies flowing
toward core. Avoid circular dependencies and keep provider-specific and
storage-specific details out of shared contracts.

## Technology evaluation

No third-party Rust dependencies are selected or added in Phase 1. This keeps
the initial workspace small, avoids premature native/platform constraints, and
means the initial build requires no registry packages.

| Area | Candidate | Phase 1 position and evaluation criteria |
| --- | --- | --- |
| Async runtime / HTTP | Tokio / Reqwest | Defer until networked provider or async I/O boundaries are designed. Verify TLS options, cross-platform builds, offline behavior, and dependency footprint. |
| HTTP server | Axum | Not needed for the initial CLI. Reassess if a local service boundary is required by the desktop UI. |
| Serialization | Serde | Reassess with the first persisted or provider-facing data format; avoid serializing unstable internal types by default. |
| Local metadata | SQLite | Candidate for local configuration and metadata. Evaluate migration support, concurrent access, and cross-platform packaging. |
| Vector index | LanceDB | Candidate, not a commitment. Compare embedded/offline operation, platform and native-library support, memory/disk use, and compatibility with the chosen embedding pipeline. |
| Embeddings | FastEmbed | Candidate for local multilingual embeddings. Verify Turkish and English model quality, model licenses and download sizes, supported execution backends, and 4 GB VRAM / CPU-only behavior before selection. |
| Document parsing | Format-specific crates | Select only after checking PDF page extraction, DOCX support, licenses, and Windows/macOS/Linux build requirements. |
| Local LLM | Ollama HTTP API | Optional local provider; no Ollama installation or model is bundled. The application must explain that a local model is required for local generation. |
| External LLMs | User-configured APIs | Optional providers only. Keys must be user-supplied, stored locally, never committed, and never logged. |

Offline operation means runtime document processing, retrieval, and local
generation must not require a cloud service. Initial setup, explicitly chosen
external APIs, and user-initiated model downloads are separate network actions.
Do not silently download models or send document content to external services.

## Engineering constraints

- Rust 2024 edition, Rust 1.85 minimum, stable toolchain.
- `unsafe` is forbidden workspace-wide.
- Keep the default installation free of paid/cloud requirements and telemetry.
- Validate dependencies for license, maintenance, platform support, and resource
  use before adoption.
- Keep model files, local data, and credentials outside version control.
