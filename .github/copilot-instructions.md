# Copilot instructions

## Project requirements

- Build an open-source, local-first RAG application in Rust.
- The application must work fully offline after initial setup and model downloads.
- External LLM APIs are optional and must use API keys supplied by the user.
- Support local LLMs through Ollama and local multilingual embeddings for Turkish
  and English.
- Support PDF, TXT, Markdown, and DOCX documents. Citations should include the
  filename, page number when available, and a relevant text excerpt.
- Target computers with 16 GB RAM and 4 GB VRAM; support Windows, Linux, and macOS.
- Do not require cloud services, telemetry, or paid dependencies.
- Keep the architecture compatible with a future Tauri, React, and TypeScript
  desktop interface.
- Do not download large AI models or implement future application phases unless
  specifically asked.

## Coding standards

- Keep Rust code idiomatic, modular, maintainable, and safe; `unsafe` code is
  forbidden.
- Prefer small, focused changes and the existing workspace crate boundaries.
- Avoid unnecessary dependencies and premature abstractions. Evaluate dependency
  licensing, platform support, offline behavior, native requirements, and memory
  use before adding a crate.
- Never hardcode secrets. Keep credentials local, user-provided, and out of logs.
- Return actionable errors; do not silently discard failures or substitute
  success-shaped defaults.
- Preserve cross-platform behavior and document meaningful architectural
  decisions.
- Format and validate changes with `cargo fmt --all`, `cargo check --workspace
  --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, and
  `cargo test --workspace` when applicable.
