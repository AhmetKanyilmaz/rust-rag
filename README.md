# rust-rag

An open-source, local-first retrieval-augmented generation (RAG) application
written in Rust. Phase 2 provides offline document ingestion and source-aware
chunking. Phase 3 adds local embeddings, persistent indexing, and hybrid
retrieval. Phase 4 adds Ollama and optional remote LLM providers with grounded,
streaming answers and validated citations. Phase 5 has smoke-tested the full
local RAG path on a CPU-only Codespaces container; see
[BENCHMARKS.md](BENCHMARKS.md) for measured results and limitations. Phase 6
adds a Tauri 2 desktop application and React/TypeScript interface; Phase 7
adds first-run configuration and explicit model management. See
the desktop setup section below for browser preview and native build commands.
Phase 8 adds persistent, workspace-scoped conversations, document management,
and validated workspace backup/restore.

## Project goals

- Work fully offline after initial setup and explicitly requested model
  downloads.
- Offer optional external LLM APIs with keys supplied by the user, and local
  LLMs through Ollama.
- Support local multilingual embeddings for Turkish and English.
- Ingest PDF, TXT, Markdown, and DOCX documents, with source citations including
  filenames, page numbers when available, and relevant excerpts.
- Target modest hardware (16 GB RAM and 4 GB VRAM), and support Windows, Linux,
  and macOS.
- Require no mandatory cloud services, telemetry, or paid dependencies.
- Keep a future Tauri, React, and TypeScript desktop interface possible.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `rust-rag-core` | Shared types and application-level contracts |
| `rust-rag-ingestion` | Document loading, extraction, normalization, and chunking |
| `rust-rag-retrieval` | Local embedding providers, SQLite index, and hybrid search |
| `rust-rag-providers` | Async Ollama, OpenAI, Gemini, Anthropic, and OpenAI-compatible providers |
| `rust-rag-application` | Retrieval-grounded prompting, streaming, and citation validation |
| `rust-rag-cli` | Command-line application and composition root |

No model files are bundled. `multilingual-e5-small` is the recommended default;
the quantized `bge-m3` model is an optional alternative. The application does
not download either model on startup or during indexing/search.

## Install a model and index documents

Model downloads are explicit:

```sh
cargo run -p rust-rag-cli -- models list
cargo run -p rust-rag-cli -- models download multilingual-e5-small
```

Install an Ollama model yourself (for example a compact quantized model) and
check provider availability. rust-rag never downloads LLM models:

```sh
cargo run -p rust-rag-cli -- providers list
cargo run -p rust-rag-cli -- providers check --provider ollama --model qwen2.5:3b
```

Index, search, ask a grounded question, and inspect/delete documents:

```sh
cargo run -p rust-rag-cli -- index ./path/to/document.pdf
cargo run -p rust-rag-cli -- search "Türkçe arama sorgusu" --top-k 5
cargo run -p rust-rag-cli -- ask "Belgede ne anlatılıyor?" --provider ollama --model qwen2.5:3b --top-k 5
cargo run -p rust-rag-cli -- ask "What does this document say?" --provider ollama --json
cargo run -p rust-rag-cli -- chat --provider ollama --model qwen2.5:3b
cargo run -p rust-rag-cli -- documents list
cargo run -p rust-rag-cli -- documents delete sha256:<document-hash>
```

Use `index <FILE> --reindex` to replace a document with the same content ID.
Choose another embedding model with the global `--embedding-model` option:

```sh
cargo run -p rust-rag-cli -- --embedding-model bge-m3 models download
cargo run -p rust-rag-cli -- --embedding-model bge-m3 index ./path/to/document.docx
```

The application data directory defaults to the platform's user data location;
model files are stored under its `models` subdirectory. Override paths with
`--data-dir DIR` and `--cache-dir DIR`, or set `RUST_RAG_DATA_DIR`,
`RUST_RAG_MODEL_CACHE_DIR`, and `RUST_RAG_EMBEDDING_MODEL`. All commands other
than explicit model downloads and explicitly selected remote providers are
local-only. A missing model produces an actionable error instead of attempting
a download. `RUST_RAG_LLM_PROVIDER` selects the default generation provider;
`--provider` overrides it for one command.

## LLM providers and privacy

- Ollama is the default and remains local when its endpoint is loopback. The
  default generation model is `qwen2.5:3b`; install/pull a suitable quantized
  model separately. Set `OLLAMA_BASE_URL` and `OLLAMA_MODEL` to configure it.
  `providers check` checks Ollama's local model list and never pulls a model.
- Optional OpenAI, Gemini, Anthropic, and OpenAI-compatible providers use
  `OPENAI_API_KEY`, `GEMINI_API_KEY`, `ANTHROPIC_API_KEY`, and
  `OPENAI_COMPATIBLE_API_KEY`. Keys are read from the process environment,
  wrapped as secret values, never persisted, and excluded from error messages.
  Configure models with the corresponding `*_MODEL` variable or `--model`.
- `OPENAI_COMPATIBLE_BASE_URL` and `OPENAI_COMPATIBLE_MODEL` configure a custom
  endpoint; its API key is optional for local servers. Provider endpoints may
  be overridden with the provider-specific `*_BASE_URL` variables.
- Before sending a question to a non-loopback provider, the CLI discloses that
  the endpoint receives the question and retrieved document excerpts. Choosing
  a remote provider is explicit; there is no fallback from Ollama to a remote
  API. A user-configured non-loopback Ollama endpoint also receives that notice.
- `config/providers.example.env` contains example variable names without
  credentials. It is documentation only and is not loaded automatically.
- No telemetry is sent. Local retrieval and Ollama generation require no
  external LLM API; external API use requires explicit provider selection and
  user-supplied credentials.

The CLI supports streaming human-readable answers and `--json` structured
output. Citations contain a validated source ID, document/chunk IDs, original
filename, page number when available, and the retrieved excerpt. Unknown source
markers are removed; filenames and page numbers in structured citations are
always copied from retrieved metadata, never accepted from model output. An
empty index or context that cannot fit produces an explicit insufficient-
evidence response without calling the LLM.

Retrieval results preserve the filename, original page number when available,
section title, content excerpt, document/chunk IDs, source offsets, and semantic
and lexical ranks. The CLI displays the filename, available page, section,
excerpt, IDs, and ranks. Search supports filename, document ID, and page
filters. `ingest <FILE>` remains a local preview command and does not add the
document to the index.

Context selection is bounded by `--context-tokens` (default 4,096) and the
provider context window (`--context-window`, default 8,192); generation output
is capped by `--max-tokens` (default 512). Context sizing uses the ingestion
crate's Unicode word-boundary estimate, not the selected LLM's subword
tokenizer, so leave a safety margin for model-specific tokenization. Set
`--temperature` to tune sampling; its default is 0.2.

## Retrieval and model notes

- SQLite stores each vector as a float32 BLOB and source-aware chunk metadata.
  FTS5 BM25 handles lexical search; cosine similarity and reciprocal-rank
  fusion combine semantic and lexical rankings.
- Vector search currently scans embeddings from SQLite one row at a time. This
  avoids loading the entire corpus into RAM but is linear in the number of
  chunks; an approximate nearest-neighbor index may be needed for large corpora.
- The default embedding batch size is 16. Indexing batch size is configurable
  with `--batch-size`. The desktop app derives a hardware-bounded batch size
  from the saved performance profile and re-tunes the resident provider without
  reloading weights.
- The default automated tests use deterministic mock providers. Phase 5 also
  ran a small live CPU-only Ollama/E5 smoke test; its synthetic results are
  documented in [BENCHMARKS.md](BENCHMARKS.md) and do not establish broad model
  quality or target-hardware performance.
- To run the separate, ignored E5 quality smoke test after explicitly
  downloading the model, set `RUST_RAG_MODEL_CACHE_DIR` to the model cache and
  run `cargo test -p rust-rag-retrieval --test model_dependent -- --ignored`.

Scanned/image-only PDFs report that OCR is required; OCR is not included.
Encrypted PDFs are not supported. DOCX extraction is limited to the main
document body.

## Desktop application

The desktop shell is in `apps/desktop` and reuses the existing Rust ingestion,
retrieval, provider, and application crates. The browser preview is explicitly
labeled and uses a typed bridge that does not fabricate inference or indexed
documents. Chat inference and document indexing require the real Tauri backend.
The forwarded Vite port is configured as private in Codespaces.

Browser preview:

```sh
cd apps/desktop
npm ci
npm run dev:preview
```

Open the forwarded port 1420 in Codespaces. The preview supports the UI and
local-only appearance/settings state; it does not run indexing, model
inference, provider checks, or persistent document storage.

For a native desktop development run:

```sh
cd apps/desktop
npm ci
npm run tauri dev
```

Build the Linux release bundle with `npm run tauri -- build --bundles appimage`.
Linux builds require GTK 3 and WebKit2GTK development libraries; on
Debian/Ubuntu, install the system packages listed in [TESTING.md](TESTING.md)
first. After installing them, native Linux compilation and desktop IPC tests pass
in the current Codespaces environment, and the Linux `.deb` validation bundle
built during Phase 6. The release artifacts are the Windows NSIS installer, the
Linux AppImage and the macOS DMGs; see [RELEASE.md](RELEASE.md) for the packaging
matrix, runtime dependencies and release procedure.

On Linux hosts without those packages, validate the non-desktop Rust workspace
with `cargo check --workspace --exclude rust-rag-desktop --all-targets`,
`cargo clippy --workspace --exclude rust-rag-desktop --all-targets -- -D warnings`,
and `cargo test --workspace --exclude rust-rag-desktop`.

The Tauri UI keeps API keys in the operating-system credential store and
discloses remote provider use before network requests. There is no shell
permission, telemetry, automatic model download, or remote fallback. The
first-run wizard offers local Ollama or an explicitly selected external API.

### Hardware-aware performance settings

The Settings page shows the detected CPU, system memory, GPU/VRAM, and disk
space, and reports unreadable values as unknown instead of guessing. The
Economy, Balanced, Performance, and Custom profiles persist in
`settings.json`; applying a profile stores it, applies its effective context
budget and embedding batch size, and keeps the choice after restart. Custom
context, batch, and GPU-layer overrides are validated on both the frontend and
backend. Fetching hardware recommendations is read-only and never changes the
active profile, context budget, or model. The panel classifies each recommended
Qwen3 model as GPU, Hybrid, CPU-only, Insufficient, or Unknown with estimated
memory and a recommended context size, warns when GPU acceleration is not
guaranteed, and warns when free disk space is low. An idle embedding model can
be released to reclaim memory; a model serving an active indexing or import job
is never released, so cancellation and in-flight work are preserved.

## Persistent desktop workspaces

The desktop application stores conversations, messages, structured citations,
workspace membership, and indexed documents in the existing local SQLite
database. The sidebar can search, rename, export, and delete conversations;
editing a question truncates later turns, and retrying an answer preserves the
conversation record. Conversation history is restored from SQLite after
restart, including cancelled/interrupted response state and citation excerpts.

Workspaces isolate retrieval by membership without duplicating document
vectors. The workspace selector scopes document import, search, preview,
reindexing, and chat retrieval. Removing a document from one workspace keeps
shared content available to other workspaces; citations remain in the chat and
are marked unavailable when their source is no longer associated.

The document library supports filename search, format filters, sorting,
metadata and source availability, preview, reindexing, opening the original
file, and deletion. Workspace backups include only the selected workspace's
documents and conversations; standalone conversation export is available as
Markdown or JSON. Restore validates archive structure, names, size limits,
and SHA-256 document hashes before indexing. It never extracts archive paths
directly. Restoring documents requires the already-downloaded embedding model
to pass its local integrity check; restore does not download model weights.
Exports contain no API credentials.
System RAM, free disk space, Ollama availability, and installed model metadata
are read from the local machine/service.

The desktop model library manages local Ollama generation models and the
multilingual E5 Small / optional quantized BGE-M3 embedding models. Qwen3
1.7B, 4B, and 8B tags are recommendations; estimated memory is approximate,
and quantization/size shown for installed models comes from Ollama's actual
local metadata. Each download requires the user to turn off offline mode and
confirm the request. Embedding downloads report per-file progress, resume HTTP
Range transfers where supported, can be cancelled/retried, and write a local
SHA-256 integrity manifest. The manifest detects later file changes but is not
a signed upstream checksum. Cache deletion protects the active/indexed model;
changing an indexed embedding model requires confirmation and transactionally
re-embeds the stored text chunks without deleting document citations.

## Development

Install the stable Rust toolchain (Rust 1.88 or newer) with the `rustfmt` and
`clippy` components. From the repository root, run:

```sh
cargo fmt --all
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git diff --check
```

The ONNX Runtime native library is obtained during Cargo dependency builds.
Model files are separate and only downloaded by the explicit model command.
See [ARCHITECTURE.md](ARCHITECTURE.md) for design boundaries and technology
evaluation, [ROADMAP.md](ROADMAP.md) for phase status, and [TESTING.md](TESTING.md)
for deterministic, model-dependent, live Ollama, and offline test procedures.

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).
