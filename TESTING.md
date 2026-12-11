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

The Windows executable links the dynamic MSVC runtime (`MSVCP140.dll`,
`MSVCP140_1.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`) because the MSVC
toolchain, the `x86_64-pc-windows-msvc` Rust toolchain and ONNX Runtime's
prebuilt static archive are all built with `/MD`. GitHub Actions run
`48855416907` (`Build installers`, `platforms: windows`) produced a bundle but the
installer runtime audit failed on exactly those four imports, because nothing
shipped them.

The packaging now works like this:

```sh
bash .github/scripts/stage-msvc-runtime.sh   # Windows only, no-op elsewhere
```

- Copies the official x64 redistributable DLLs out of the runner's Visual Studio
  installation (found via `VCToolsRedistDir`, `vswhere`, or a glob over
  `VC/Redist/MSVC`), preferring the newest `Microsoft.VC14*.CRT/x64` folder.
- Fails unless the full CRT set is present, and verifies every copied file is an
  AMD64 PE image (`0x8664`) of plausible size. `Redist.txt` is copied as
  `MICROSOFT-REDISTRIBUTABLE-LICENSE.txt` when it exists.
- Output goes to `apps/desktop/src-tauri/msvc-runtime/`, which is git-ignored;
  Microsoft redistributables are never committed and nothing is downloaded.

`apps/desktop/src-tauri/tauri.windows.conf.json` (a Tauri platform overlay merged
only for Windows) then ships them:

```json
{ "bundle": { "resources": { "msvc-runtime/*.dll": "" } } }
```

`tauri-build` copies the resources next to the executable and the NSIS bundler
installs them at the install root, so a single `-setup.exe` is still the only
artifact and users never install DLLs themselves. WebView2 keeps using
`embedBootstrapper` (silent) and ONNX Runtime stays statically linked.

Verification performed locally (Linux container, no Windows build):

| Check | Result |
| --- | --- |
| `bash -n` on `stage-msvc-runtime.sh` and `verify-installer-runtime.sh` | clean |
| `stage-msvc-runtime.sh` on Linux | exits 0 as a documented no-op |
| `verify_msvc_packaging` with stubbed PE/7z data | DLLs staged and at install root → pass; missing next to the exe, nested in a subdirectory, absent from the payload → 1, 2, 2 failures respectively |
| `tauri.windows.conf.json` | valid JSON, platform overlay accepted by `tauri-build` config loading |
| `actionlint` on all workflows | 0 errors |
| `verify-installer-runtime.sh` on the Linux AppImage fixture | unchanged behaviour (pass / fail with injected `.onnx` + shared ONNX) |
| `git diff --check` | clean |

Still required: a green `Build installers` run with `platforms: windows` to
confirm the DLLs reach the installer on a real Windows runner, and to read the
real `objdump` import table and 7-Zip payload listing. The Windows branch of the
audit could not be executed in this Linux environment, and no Windows installer is
claimed as working until that run exists.
