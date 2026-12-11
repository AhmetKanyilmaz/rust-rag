#!/usr/bin/env bash
# Stages the official Microsoft Visual C++ x64 redistributable DLLs so the NSIS
# installer can ship them next to rust-rag-desktop.exe.
#
# Why this is needed: on the Windows runner the executable links the *dynamic*
# MSVC runtime, so it imports MSVCP140.dll, MSVCP140_1.dll, VCRUNTIME140.dll and
# VCRUNTIME140_1.dll (the toolchain and ONNX Runtime's static archive are built
# with /MD). Tauri's `build.windows.staticVCRuntime` and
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

# CRT DLLs a C++ application may import. Copying the full set keeps the bundle
# correct if a dependency starts importing another module; the audit only
# requires the ones actually imported.
required_dlls=(
    msvcp140.dll
    msvcp140_1.dll
    msvcp140_2.dll
    msvcp140_atomic_wait.dll
    msvcp140_codecvt_ids.dll
    vcruntime140.dll
    vcruntime140_1.dll
)
optional_dlls=(
    concrt140.dll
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
pe_machine() {
    local file="$1" pe_offset machine
    pe_offset="$(od -An -t u4 -j 60 -N 4 "$file" | tr -d ' ')"
    [ -n "$pe_offset" ] || return 1
    machine="$(od -An -t u2 -j $((pe_offset + 4)) -N 2 "$file" | tr -d ' ')"
    echo "$machine"
}

echo "Staging MSVC x64 redistributable DLLs"

# ------------------------------------------------------ locate the CRT files ---
redist_dir=""
if [ -n "${VCToolsRedistDir:-}" ] && [ -d "$VCToolsRedistDir" ]; then
    redist_dir="$(cygpath -u "$VCToolsRedistDir" 2>/dev/null || echo "$VCToolsRedistDir")"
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

# Newest version directory that actually contains an x64 CRT folder.
crt_dir=""
redist_version_dir=""
for version_dir in $(ls -1d "$redist_dir"/*/ 2>/dev/null | sort -rV); do
    for crt_name in Microsoft.VC143.CRT Microsoft.VC142.CRT; do
        if [ -d "${version_dir}${crt_name}/x64" ]; then
            crt_dir="${version_dir}${crt_name}/x64"
            redist_version_dir="$version_dir"
            break 2
        fi
    done
done

[ -n "$crt_dir" ] || fail "No Microsoft.VC14* CRT x64 folder found under ${redist_dir}."
info "CRT source: ${crt_dir}"

# ----------------------------------------------------------------- stage ---
rm -rf "$dest_dir"
mkdir -p "$dest_dir"

missing=()
for dll in "${required_dlls[@]}"; do
    if [ -f "${crt_dir}/${dll}" ]; then
        cp "${crt_dir}/${dll}" "${dest_dir}/${dll}"
    else
        missing+=("$dll")
    fi
done
for dll in "${optional_dlls[@]}"; do
    if [ -f "${crt_dir}/${dll}" ]; then
        cp "${crt_dir}/${dll}" "${dest_dir}/${dll}"
    fi
done

if [ "${#missing[@]}" -gt 0 ]; then
    fail "Required redistributable DLLs are missing from ${crt_dir}: ${missing[*]}"
fi

# Redistribution eligibility: keep the license text that ships with the CRT.
license_found=0
for license in "${redist_version_dir}Redist.txt" "${redist_version_dir}License.txt" \
    "${redist_version_dir}../Redist.txt"; do
    if [ -f "$license" ]; then
        cp "$license" "${dest_dir}/MICROSOFT-REDISTRIBUTABLE-LICENSE.txt"
        license_found=1
        break
    fi
done
if [ "$license_found" -eq 0 ]; then
    echo "::warning::Redist.txt was not found next to the CRT files; the Microsoft Visual C++ redistributable license text is therefore not bundled."
fi

# --------------------------------------------------------- verify the files ---
for dll in "$dest_dir"/*.dll; do
    [ -e "$dll" ] || continue
    machine="$(pe_machine "$dll" || true)"
    if [ "$machine" != "34404" ]; then
        fail "${dll##*/} is not an AMD64 PE image (machine=${machine:-unknown}); the x64 redistributable is required."
    fi
    if [ "$(wc -c <"$dll" | tr -d ' ')" -lt 50000 ]; then
        fail "${dll##*/} looks truncated."
    fi
    info "${dll##*/}: $(wc -c <"$dll" | tr -d ' ') bytes, AMD64"
done

staged="$(ls -1 "$dest_dir"/*.dll 2>/dev/null | wc -l | tr -d ' ')"
[ "$staged" -ge "${#required_dlls[@]}" ] \
    || fail "Only ${staged} DLLs were staged; ${#required_dlls[@]} are required."

echo "Staged ${staged} MSVC x64 redistributable DLLs in ${dest_dir##*/}/"
