#!/usr/bin/env bash
# Stages the official Microsoft Visual C++ x64 redistributable DLLs so the NSIS
# installer can ship them next to rust-rag-desktop.exe.
#
# Why this is needed: on the Windows runner the executable links the *dynamic*
# MSVC runtime, so it imports MSVCP140.dll, MSVCP140_1.dll, VCRUNTIME140.dll and
# VCRUNTIME140_1.dll (the toolchain and ONNX Runtime's static archive are built
# against the dynamic CRT). Tauri's `build.windows.staticVCRuntime` and
# `bundle.windows.bundleVCRuntime` keys are not supported by the pinned
# tauri-build/tauri-utils crates, so the DLLs are shipped as Tauri bundle
# resources instead: `tauri.windows.conf.json` maps `msvc-runtime/*.dll` to the
# installer root, i.e. next to the executable.
#
# The DLLs are copied from the Visual Studio installation that already exists on
# the GitHub-hosted runner. They are never committed (the staging directory is
# git-ignored) and nothing is downloaded.
#
# Usage: bash .github/scripts/stage-msvc-runtime.sh [dest-dir]
set -euo pipefail

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
dest_dir="${1:-${root_dir}/apps/desktop/src-tauri/msvc-runtime}"

# Direct imports observed in the Windows packaging run.
required_dlls=(
    msvcp140.dll
    msvcp140_1.dll
    vcruntime140.dll
    vcruntime140_1.dll
)
optional_dlls=(
    msvcp140_2.dll
    msvcp140_atomic_wait.dll
    msvcp140_codecvt_ids.dll
    concrt140.dll
    vccorlib140.dll
    vcruntime140_threads.dll
)

fail() {
    echo "::error::$*" >&2
    exit 1
}

info() {
    echo "  - $*"
}

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) ;;
    *)
        echo "MSVC runtime staging only applies to Windows (running on $(uname -s))."
        exit 0
        ;;
esac

# PE machine type must be AMD64 (0x8664 = 34404) for an x64 build.
verify_x64_dll() {
    local file="$1" pe_offset header
    [ "$(od -An -t x1 -N 2 "$file" | tr -d ' \n')" = "4d5a" ] || return 1
    pe_offset="$(od -An -t u4 -j 60 -N 4 "$file" | tr -d ' ')"
    [ -n "$pe_offset" ] || return 1
    header="$(od -An -t x1 -j "$pe_offset" -N 6 "$file" | tr -d ' \n')"
    [ "$header" = "504500006486" ]
}

echo "Staging MSVC x64 redistributable DLLs"

# ------------------------------------------------------ locate the CRT files ---
redist_dir=""
if [ -n "${VCToolsRedistDir:-}" ]; then
    redist_dir="$(cygpath -u "$VCToolsRedistDir" 2>/dev/null || echo "$VCToolsRedistDir")"
    [ -d "$redist_dir" ] || fail "VCToolsRedistDir does not exist: $redist_dir"
    info "using VCToolsRedistDir"
fi

if [ -z "$redist_dir" ]; then
    vswhere="/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
    if [ -x "$vswhere" ]; then
        vs_path="$("$vswhere" -latest -products '*' \
            -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 \
            -property installationPath 2>/dev/null | tr -d '\r' || true)"
        if [ -n "$vs_path" ]; then
            vs_unix="$(cygpath -u "$vs_path" 2>/dev/null || echo "$vs_path")"
            if [ -d "$vs_unix/VC/Redist/MSVC" ]; then
                redist_dir="$vs_unix/VC/Redist/MSVC"
                info "using Visual Studio at ${vs_path}"
            fi
        fi
    fi
fi

if [ -z "$redist_dir" ]; then
    for candidate in "/c/Program Files/Microsoft Visual Studio"/*/*/VC/Redist/MSVC \
        "/c/Program Files (x86)/Microsoft Visual Studio"/*/*/VC/Redist/MSVC; do
        if [ -d "$candidate" ]; then
            redist_dir="$candidate"
            break
        fi
    done
fi

[ -n "$redist_dir" ] && [ -d "$redist_dir" ] \
    || fail "Could not locate the Visual Studio MSVC redistributable directory. Install the 'Desktop development with C++' workload."

# VCToolsRedistDir can point directly to a version directory. For the
# Visual Studio install root, inspect version directories newest first.
crt_dir=""
while IFS= read -r version_dir; do
    for candidate in "$version_dir"/x64/Microsoft.VC14*.CRT; do
        if [ -d "$candidate" ]; then
            crt_dir="$candidate"
            break 2
        fi
    done
done < <(printf '%s\n' "$redist_dir"/* | sort -rV; printf '%s\n' "$redist_dir")

[ -n "$crt_dir" ] || fail "No x64/Microsoft.VC14*.CRT folder found under ${redist_dir}."
info "CRT source: ${crt_dir}"

# ----------------------------------------------------------------- stage ---
for dll in "${required_dlls[@]}"; do
    [ -f "${crt_dir}/${dll}" ] || fail "Required redistributable DLL is missing: ${crt_dir}/${dll}"
done

mkdir -p "$dest_dir"
staged=0
for dll in "${required_dlls[@]}" "${optional_dlls[@]}"; do
    source_dll="${crt_dir}/${dll}"
    if [ ! -f "$source_dll" ]; then
        rm -f -- "${dest_dir}/${dll}"
        continue
    fi
    verify_x64_dll "$source_dll" || fail "${source_dll} is not an AMD64 PE image."
    cp "$source_dll" "${dest_dir}/${dll}"
    staged=$((staged + 1))
    info "${dll}: $(wc -c <"$source_dll" | tr -d ' ') bytes, AMD64"
done

echo "Staged ${staged} MSVC x64 redistributable DLLs in ${dest_dir##*/}/"
