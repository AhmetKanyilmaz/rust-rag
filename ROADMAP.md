# Roadmap

This roadmap is directional. Each phase should be scoped and validated before
implementation; no large model downloads are part of the current phase.

## Phase 1 — Workspace and project foundation

- [x] Inspect the repository and Rust toolchain.
- [x] Create a modular Cargo workspace for core, ingestion, retrieval, providers,
  and CLI.
- [x] Document project requirements, architecture, and development standards.
- [x] Configure formatting, linting, and a basic CLI smoke test.

## Phase 2 — Core contracts and local configuration

- Define document, chunk, citation, embedding, retrieval, and provider contracts.
- Establish local configuration and safe user-managed API-key handling.
- Add focused tests for validation, serialization boundaries, and error behavior.

## Phase 3 — Document ingestion

- Support TXT, Markdown, PDF, and DOCX with source filename and page information
  where available.
- Validate extraction behavior on Turkish and English documents.
- Preserve useful excerpts and report malformed or unsupported inputs clearly.

## Phase 4 — Local retrieval and embeddings

- Evaluate and select a multilingual embedding model and supported inference
  backend; measure model size, quality, CPU/GPU behavior, and memory use.
- Implement chunking and a local vector index; evaluate SQLite and LanceDB for
  their respective metadata and vector-storage roles.
- Test that indexing and search work without network access after setup.

## Phase 5 — Generation providers

- Add an optional local Ollama provider and independently optional external LLM
  providers.
- Make network use explicit, protect secrets, and keep local operation available
  without external credentials.
- Add retrieval-grounded answers with filename, page number when available, and
  relevant text excerpts.

## Phase 6 — CLI and desktop integration

- Develop a usable CLI for ingestion, indexing, and cited queries.
- Design a Tauri-compatible application boundary before adding the future
  React/TypeScript desktop interface.
- Verify Windows, Linux, and macOS builds and performance against the 16 GB RAM /
  4 GB VRAM target.

## Ongoing acceptance criteria

- No mandatory cloud services, telemetry, paid dependencies, or hardcoded
  credentials.
- Local document processing and retrieval do not transmit user data.
- Dependencies and model licenses, platform support, and resource requirements
  are reviewed before adoption.
