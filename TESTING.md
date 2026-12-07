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
The Phase 5 workspace run passed all 57 active tests; the separate E5
model-dependent test remained ignored by default.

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
