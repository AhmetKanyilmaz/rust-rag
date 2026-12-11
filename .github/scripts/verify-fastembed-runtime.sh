#!/usr/bin/env bash
# Verifies the local embedding runtime requirements that packaging depends on:
#
#   1. `fastembed` stays pinned to an exact version in `Cargo.lock`.
#   2. The retrieval crate keeps the prebuilt ONNX Runtime download feature
#      (no CUDA/TensorRT, no system-wide ONNX Runtime requirement).
#   3. A prebuilt ONNX Runtime archive is actually resolvable for the host
#      platform, so linking does not silently depend on an untracked install.
#   4. Shared ONNX Runtime libraries are reported, because a dynamically linked
#      build must be shipped inside the installer.
#   5. No model weights exist in the configured model cache; models are always
#      downloaded explicitly by the user, never by CI or a release build.
#
# The script is read-only, needs no credentials and never downloads anything.
set -euo pipefail

fail() {
    echo "::error::$*" >&2
    exit 1
}

info() {
    echo "  - $*"
}

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root_dir"

expected_fastembed="6.1.0"

echo "Checking FastEmbed / ONNX Runtime runtime requirements"

# 1. Pinned fastembed version from Cargo.lock.
[ -f Cargo.lock ] || fail "Cargo.lock is missing; builds must use the committed lockfile."
lock_fastembed="$(awk '/^name = "fastembed"$/{getline; gsub(/version|"|=| /, ""); print; exit}' Cargo.lock)"
[ -n "$lock_fastembed" ] || fail "fastembed is not present in Cargo.lock."
[ "$lock_fastembed" = "$expected_fastembed" ] \
    || fail "fastembed is $lock_fastembed in Cargo.lock but $expected_fastembed is required."
info "fastembed pinned to $lock_fastembed in Cargo.lock"

# 2. Retrieval features must provide prebuilt ONNX Runtime binaries and must not
#    pull GPU execution providers that need extra drivers or CUDA toolchains.
retrieval_manifest="crates/retrieval/Cargo.toml"
[ -f "$retrieval_manifest" ] || fail "$retrieval_manifest is missing."
grep -q 'version = "=6.1.0"' "$retrieval_manifest" \
    || fail "fastembed must stay pinned with '=6.1.0' in $retrieval_manifest."
grep -q 'ort-download-binaries-rustls-tls' "$retrieval_manifest" \
    || fail "fastembed must enable 'ort-download-binaries-rustls-tls' in $retrieval_manifest."
if grep -Ei 'cuda|tensorrt|directml|coreml' "$retrieval_manifest" >/dev/null; then
    fail "$retrieval_manifest must not enable GPU execution providers."
fi
info "retrieval crate uses prebuilt ONNX Runtime binaries (CPU only)"

# 3. Resolve the ONNX Runtime archive used for linking.
candidates=()
if [ -n "${ORT_LIB_LOCATION:-}" ]; then
    candidates+=("$ORT_LIB_LOCATION")
fi
if [ -n "${ORT_LIB_PATH:-}" ]; then
    candidates+=("$ORT_LIB_PATH")
fi
candidates+=(
    "${HOME}/.cache/ort.pyke.io"
    "${HOME}/Library/Caches/ort.pyke.io"
    "${LOCALAPPDATA:-/nonexistent}/ort.pyke.io"
)

ort_lib=""
for candidate in "${candidates[@]}"; do
    if [ -d "$candidate" ]; then
        ort_lib="$(find "$candidate" -type f \
            \( -name 'libonnxruntime.a' -o -name 'onnxruntime.lib' -o -name 'libonnxruntime.dylib' \
               -o -name 'libonnxruntime.so*' -o -name 'onnxruntime.dll' \) 2>/dev/null | head -n 1)"
    fi
    if [ -n "$ort_lib" ]; then
        info "ONNX Runtime found at $ort_lib"
        break
    fi
done

if [ -z "$ort_lib" ]; then
    echo "::warning::No prebuilt ONNX Runtime archive found in the local ort cache."
    echo "           The 'ort' build script downloads it during the first build;"
    echo "           for offline builds set ORT_LIB_LOCATION (or ORT_LIB_PATH) to"
    echo "           a directory that contains libonnxruntime.a / onnxruntime.lib."
else
    case "$ort_lib" in
        *.a|*.lib) info "ONNX Runtime is linked statically; nothing extra is bundled" ;;
        *)
            echo "::warning::ONNX Runtime resolves to a shared library ($ort_lib)."
            echo "           Verify that the installer ships it next to the"
            echo "           executable, or enable the 'copy-dylibs' feature and"
            echo "           re-run the packaging job. See RELEASE.md."
            ;;
    esac
fi

# 4. Report shared libraries copied into the Cargo target directory, if any.
target_dir="${CARGO_TARGET_DIR:-target}"
if [ -d "$target_dir" ]; then
    shared_libs="$(find "$target_dir" -maxdepth 6 -type f \
        \( -name 'onnxruntime.dll' -o -name 'libonnxruntime.so*' -o -name 'libonnxruntime*.dylib' \) \
        2>/dev/null | head -n 5)"
    if [ -n "$shared_libs" ]; then
        echo "::warning::Shared ONNX Runtime libraries are present in $target_dir:"
        echo "$shared_libs"
        echo "           Confirm they are inside the produced installers."
    else
        info "no shared ONNX Runtime library in $target_dir (static link)"
    fi
fi

# 5. Never ship model weights: the configured model cache must stay empty.
model_cache="${RUST_RAG_MODEL_CACHE_DIR:-}"
if [ -n "$model_cache" ] && [ -d "$model_cache" ]; then
    weights="$(find "$model_cache" -type f \
        \( -name '*.onnx' -o -name '*.safetensors' -o -name '*.gguf' \) 2>/dev/null | head -n 5)"
    if [ -n "$weights" ]; then
        fail "Model weights found in $model_cache; CI and release builds must not bundle or download model files."
    fi
    info "model cache $model_cache contains no model weights"
fi

echo "FastEmbed / ONNX Runtime requirements verified"
