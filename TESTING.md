# Testing

The default test suite is local and deterministic. It uses mock providers and
does not require downloaded models, Ollama, API credentials, or network access.

## Workspace checks

Run these commands from the repository root:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
git diff --check
```

`cargo fmt --all` can be used instead of the format check to apply formatting.
The Phase 7 baseline passed 72 Rust tests (the separate E5 model-dependent
test was ignored), 9 frontend tests, workspace checks, Clippy, frontend
production build, and native Tauri Debian packaging. Phase 8 validation for
this implementation passed `cargo fmt --all -- --check`,
`cargo check --workspace --all-targets`,
`cargo clippy --workspace --all-targets -- -D warnings`, and
`cargo test --workspace` (76 passed, one E5 model-dependent test ignored).
Frontend typecheck, lint, all 12 tests, production build, and the native Linux
Debian package build also passed. The production JS chunk is 502.46 kB and
triggers Vite's 500 kB advisory. Full workspace commands that
compile the Tauri crate need the Linux system packages below; before installing
them, use:

```sh
cargo check --workspace --exclude rust-rag-desktop --all-targets
cargo clippy --workspace --exclude rust-rag-desktop --all-targets -- -D warnings
cargo test --workspace --exclude rust-rag-desktop
cargo build --workspace --exclude rust-rag-desktop --release
```

## Desktop application

Install Node.js and npm, then run the frontend checks from the repository root:

```sh
npm --prefix apps/desktop ci
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop run lint
npm --prefix apps/desktop test
npm --prefix apps/desktop run build
```

To preview the interface in a browser/Codespaces without a native webview:

```sh
cd apps/desktop
npm ci
npm run dev:preview
```

Vite listens on `0.0.0.0:1420` for preview. `.devcontainer/devcontainer.json`
marks the forwarded port private. The preview banner is intentional; its typed
bridge refuses inference, indexing, provider checks, and secret storage, rather
than silently returning mock results.

To run the real desktop backend, use `npm run tauri dev` in `apps/desktop`.
To produce a native Linux Debian package from the repository root, run:

```sh
npm --prefix apps/desktop run tauri -- build --bundles deb
```

Linux native builds require GTK 3 and WebKit2GTK development headers. On
Debian/Ubuntu, install:

```sh
sudo apt install build-essential curl file libayatana-appindicator3-dev \
  libgtk-3-dev librsvg2-dev libssl-dev libwebkit2gtk-4.1-dev libxdo-dev \
  patchelf wget
```

The Tauri Rust dependency chain requires both GTK 3 (`gdk-3.0`) and WebKit2GTK
(`webkit2gtk-4.1`). The current Codespaces environment initially lacked those
development packages; after installing them, desktop compilation, workspace
checks, Clippy, and tests passed. Windows and macOS native builds remain
unverified from this Linux host. This Codespaces session has no X11 or Wayland
display, so the bundled GUI was built and inspected but not launched
interactively. The verified Debian package is
`target/release/bundle/deb/rust-rag_0.1.0_amd64.deb`; keep the npm Tauri API and
plugin packages aligned with the corresponding Rust crate minor versions so
the Tauri CLI version check passes.

## Phase 7 model setup and management

The deterministic suite verifies the bilingual setup flow, explicit download
confirmation, loopback-only Ollama management, model-name validation, Ollama
metadata parsing, resumable HTTP Range transfers against a local test server,
SHA-256 manifest corruption detection, and re-embedding with a mock provider:

```sh
cargo test -p rust-rag-retrieval
cargo test -p rust-rag-desktop --lib
npm --prefix apps/desktop test
```

No model weights are needed for these checks. The desktop wizard reads host
memory/CPU/disk and local Ollama status; the model library renders model size,
parameter count, and quantization from the local Ollama tags response. Qwen3
1.7B, 4B, and 8B memory figures are approximate recommendations, not guaranteed
runtime requirements.

To try a real model download manually, finish setup, turn off offline mode in
Settings, open Models, and confirm the download. Ollama pulls are sent only to
a loopback Ollama service; Ollama itself contacts its model registry. Embedding
downloads use pinned HTTPS model assets, show per-file progress, preserve
partial files for Range resume where supported, and can be cancelled/retried.
The SHA-256 manifest is calculated from the downloaded local files and detects
subsequent changes; it is not a signed upstream checksum. Automated validation
does not download real model weights or contact model registries.

## Phase 8 persistence and workspace tests

The desktop unit tests create a temporary SQLite database and ZIP fixture,
then verify a document and conversation restore with a deterministic mock
embedding provider. They also verify cancelled-message status, timestamp and
structured-citation preservation, content hashes, and rejection of an unsafe
archive entry. These tests do not load or download model weights. Retrieval
tests cover transactional migrations, legacy-document association, workspace
isolation in semantic and lexical search, content sharing, message persistence,
editing/truncation, and case-insensitive document format filters.

Run the focused checks from the repository root:

```sh
cargo test -p rust-rag-retrieval --test retrieval
cargo test -p rust-rag-desktop --lib
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop run lint
npm --prefix apps/desktop test
npm --prefix apps/desktop run build
```

In the desktop UI, the active workspace scopes chat and document operations.
The sidebar loads conversation summaries in pages of 50; workspace backup
contains indexed source files plus chat history, and restoring documents
requires the already-downloaded embedding model to pass its local integrity
manifest check. Conversation-only backups do not require an embedding model.
Exports contain citations but no API credentials.

## Local E5 smoke test

Download embeddings explicitly; normal indexing and searching do not download
models:

```sh
RUST_RAG_MODEL_CACHE_DIR="$HOME/.local/share/rust-rag/models" \
  cargo run -p rust-rag-cli -- models download multilingual-e5-small
RUST_RAG_MODEL_CACHE_DIR="$HOME/.local/share/rust-rag/models" \
  cargo test -p rust-rag-retrieval --test model_dependent -- --ignored
```

The ignored test checks Turkish and English retrieval with the real local E5
model. Point `RUST_RAG_MODEL_CACHE_DIR` at the cache used by the download
command.

## Live local Ollama smoke test

Install/start Ollama separately and pull a model no larger than the available
test budget. For example:

```sh
ollama pull qwen3:1.7b
OLLAMA_BASE_URL=http://127.0.0.1:11434 \
OLLAMA_MODEL=qwen3:1.7b \
RUST_RAG_MODEL_CACHE_DIR="$HOME/.local/share/rust-rag/models" \
  cargo run -p rust-rag-cli -- --data-dir ./test-data \
    index ./path/to/document.pdf

OLLAMA_BASE_URL=http://127.0.0.1:11434 \
OLLAMA_MODEL=qwen3:1.7b \
RUST_RAG_MODEL_CACHE_DIR="$HOME/.local/share/rust-rag/models" \
  cargo run -p rust-rag-cli -- --data-dir ./test-data \
    ask "What does the document say?" --provider ollama \
    --model qwen3:1.7b --json
```

Check `citations` in the JSON answer against the indexed source filename,
original PDF page (when available), and excerpt. The Ollama provider requests
final-answer mode for Ollama models that support separate thinking output; it
does not expose model thinking traces as answer text.

Use a separate, empty `--data-dir` to verify the insufficient-evidence result.
The answer should set `insufficient_evidence` to `true` and return no
citations. Deterministic tests additionally verify that this path does not call
the LLM.

## Offline verification

Download models and build the CLI before disabling networking. On Linux systems
that permit unprivileged network namespaces, run Ollama and rust-rag inside a
network namespace with loopback only:

```sh
unshare -Urn bash -c '
  set -eu
  ip link set lo up
  ! curl -fsS --connect-timeout 2 --max-time 3 https://example.com
  model_cache="$HOME/.local/share/rust-rag/models"
  ollama_models="$HOME/.ollama/models"
  export HOME=/tmp/rust-rag-ollama-offline-home
  mkdir -p "$HOME"
  export OLLAMA_HOST=127.0.0.1:11434
  export OLLAMA_MODELS="$ollama_models"
  export OLLAMA_NO_CLOUD=1
  ollama serve >/tmp/rust-rag-ollama.log 2>&1 &
  server_pid=$!
  trap "kill $server_pid; wait $server_pid || true" EXIT
  until curl -fsS http://127.0.0.1:11434/api/version; do sleep 1; done
  OLLAMA_BASE_URL=http://127.0.0.1:11434 \
  OLLAMA_MODEL=qwen3:1.7b \
  RUST_RAG_MODEL_CACHE_DIR="$model_cache" \
    target/debug/rust-rag --data-dir ./test-data \
      ask "What does the document say?" --provider ollama \
      --model qwen3:1.7b --json
'
```

This proves the local loopback flow can run without an external route after
setup; it does not test the explicitly invoked model-download commands. The
Linux namespace and `ip`/`curl` utilities are environment prerequisites. If
network namespaces are unavailable, use an equivalent host firewall rule and
verify that only loopback is permitted during the test.

## Phase 5 live smoke coverage

The Phase 5 smoke run indexed synthetic Turkish, English, PDF, and
prompt-injection examples; exercised provider availability, search, JSON RAG
answers, insufficient evidence, persistence, and deletion; and repeated the
end-to-end flow with external networking disabled. Measured timings, memory,
model sizes, exact answer checks, and limitations are recorded in
[BENCHMARKS.md](BENCHMARKS.md). These small fixtures are functional smoke tests,
not a broad quality or performance benchmark.

## Phase 9.3 performance settings coverage

Frontend checks, run from the repository root:

```sh
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop run lint
npm --prefix apps/desktop test
```

Typecheck and lint passed, and the full Vitest suite passed 18 tests across 7
files. New coverage:

- `PerformancePanel.test.tsx` verifies that unreadable memory, VRAM, and GPU
  values render as "Unknown", that low disk space raises a warning, that named
  profiles and validated custom overrides reach the apply callback, that
  out-of-range custom values are rejected without applying, that an idle
  embedding model can be released, and that Turkish labels and messages render.
- `bridge.test.ts` verifies the `apply_performance_profile` and
  `release_embedding_runtime` IPC payloads.

Rust checks for the desktop crate used a separate offline target directory on
the roomy `/tmp` volume because the root filesystem had about 1.2 GB free and no
cached `deps`:

```sh
cargo fmt --all -- --check
CARGO_TARGET_DIR=/tmp/rr-target CARGO_NET_OFFLINE=true cargo check -p rust-rag-desktop --tests
CARGO_TARGET_DIR=/tmp/rr-target CARGO_NET_OFFLINE=true cargo clippy -p rust-rag-desktop --all-targets -- -D warnings
CARGO_TARGET_DIR=/tmp/rr-target CARGO_NET_OFFLINE=true cargo test -p rust-rag-desktop --lib
```

`cargo fmt`, `cargo check`, and Clippy with `-D warnings` passed. The first
desktop unit-test link attempt in the clean target could not find the ONNX
Runtime library that `fastembed` resolves from `~/.cache/ort.pyke.io`; rerunning
with `ORT_LIB_LOCATION` pointing at the cached `libonnxruntime.a` linked
successfully. `cargo test -p rust-rag-desktop --lib` then passed 27 tests
(0 failed, 0 ignored), including the new settings persistence, invalid-override
rejection, and startup batch-size restoration tests. Release builds, model
downloads, benchmarks, commits, and pushes were not run.

## Phase 10.2 Windows installer runtime packaging

GitHub Actions run `48855416907` at `bb67ef4` produced an NSIS installer and
failed its runtime audit. The log confirms the static `onnxruntime.lib`
archive and four dynamic VC++ v14 imports in `rust-rag-desktop.exe`:
`MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll`, and
`VCRUNTIME140_1.dll`. Commit `1ccd238` added app-local DLL staging and the
Windows resource overlay. The follow-up corrects the Visual Studio path lookup
and verifies the actual installer payload.

| Windows validation | Result |
| --- | --- |
| Run `bash .github/scripts/stage-msvc-runtime.sh` against local Visual Studio | Copied nine official AMD64 DLLs. Discovery worked through `vswhere` with a path containing spaces and through a versioned `VCToolsRedistDir`. |
| Audit uncompressed and solid-LZMA test NSIS installers with a small `/MD` x64 executable and the real redistributables | Both passed. 7-Zip extracted the payload and Visual Studio `dumpbin` supplied real PE imports through a local adapter for the workflow's `objdump` output. |
| Audit test installers with a missing, nested or modified DLL, embedded model weights, or an unreadable archive | Each failed. |
| `actionlint`, Bash syntax and `git diff --check` | Passed. |

Run **Build installers** with `platforms: windows` on the commit containing
the fix. In a clean Windows 10/11 x64 VM, run the resulting single
`-setup.exe` as a standard user without a separately installed VC++
Redistributable. Confirm the four DLLs are beside `rust-rag-desktop.exe`,
the app opens, and the first-run screen renders. Check WebView2 bootstrap on
a clean image without WebView2, with internet available. The installer should
open without any model weights installed. Record the Actions run and VM
results here before publishing.

## Phase 11.1 native GGUF inference

Run the model-free provider tests and the existing RAG suite:

```sh
cargo test -p rust-rag-providers --features native --locked
cargo test -p rust-rag-application --lib --locked
```

The native tests use mock workers for cache reuse, engine isolation, idle
eviction, cancellation, and streaming. They also check split Turkish UTF-8
and reasoning delimiters, local-path validation and the memory admission
limit. A malformed GGUF fixture exercises the native loader itself. The
existing Ollama and remote provider tests use an in-process loopback server.

On Windows, Rust 1.100.1, VS 2019 Build Tools and libclang 18.1.1 passed the
desktop debug type check, Clippy with warnings denied, nine provider unit
tests, and all ten HTTP regressions. The closed-connection regression uses
a mock socket close because a refused connection on Windows can outlast its
HTTP timeout. Desktop TypeScript, ESLint and nine targeted Vitest tests
passed. The separate RAG test executable failed to link with the local
VS 2019 C++ libraries because the prebuilt ONNX Runtime references newer MSVC
STL symbols. Recheck it with current Build Tools or the Linux CI job.

A solid-LZMA NSIS fixture containing the native-linked test executable and
the official staged MSVC files passed the payload audit. Removing the
native notices from the fixture failed the audit. The fixture used actual
PE import data from Visual Studio `dumpbin` in place of the runner's
`objdump` output.

An optional real-model Rust test uses a GGUF already owned by the tester:

```powershell
$env:RUST_RAG_TEST_GGUF = 'C:\models\qwen3.gguf'
cargo test -p rust-rag-providers --features native --locked local_gguf_smoke -- --ignored
```

For desktop acceptance, select an existing Qwen3 GGUF in setup or settings.
Keep offline mode on, index a local document using the installed embedding
model, and ask a Turkish question. Check the loading and generation
indicators, citation links, streamed text, cancellation, repeat-query reuse,
and subsequent idle release. Test both thinking modes with a hybrid Qwen3
model. Validate the normal CI installers on clean machines with the existing
ONNX Runtime, MSVC and WebView2 checks. The real GGUF and full installer checks
were outside the local model-free run.
