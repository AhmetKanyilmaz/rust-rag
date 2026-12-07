# rust-rag

An open-source, local-first retrieval-augmented generation (RAG) application
written in Rust. This repository is currently in **Phase 1: project scaffolding**;
the application itself is not implemented yet.

## Project goals

- Work fully offline after initial setup and model downloads.
- Offer optional external LLM APIs with keys supplied by the user, and local
  LLMs through Ollama.
- Support local multilingual embeddings for Turkish and English.
- Ingest PDF, TXT, Markdown, and DOCX documents, with source citations including
  filenames, page numbers when available, and relevant excerpts.
- Target modest hardware (16 GB RAM and 4 GB VRAM), and support Windows, Linux,
  and macOS.
- Require no cloud services, telemetry, or paid dependencies.
- Keep a future Tauri, React, and TypeScript desktop interface possible.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `rust-rag-core` | Shared types and application-level contracts |
| `rust-rag-ingestion` | Document loading and text extraction |
| `rust-rag-retrieval` | Chunking, indexing, and retrieval |
| `rust-rag-providers` | Local and optional external LLM providers |
| `rust-rag-cli` | Command-line application and composition root |

Crates are intentionally skeletal in this phase. No AI models or third-party
Rust dependencies are downloaded or included.

## Development

Install the stable Rust toolchain with the `rustfmt` and `clippy` components.
From the repository root, run:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for design boundaries and technology
evaluation notes, and [ROADMAP.md](ROADMAP.md) for planned phases.

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).
