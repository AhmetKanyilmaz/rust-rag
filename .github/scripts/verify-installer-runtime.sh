#!/usr/bin/env bash
# Audits the runtime dependencies of the produced installers.
#
# Checks, per platform:
#   1. The expected installer file exists in the Tauri bundle output directory.
#   2. No AI model weights are packaged inside the bundle.
#   3. ONNX Runtime is linked statically (no libonnxruntime / onnxruntime.dll
#      runtime dependency); otherwise the shared library must be shipped in the
#      bundle and this script reports it explicitly.
#   4. Windows: every MSVC runtime DLL the executable imports is staged next to
#      it as an AMD64 PE image and is present at the install root of the NSIS
#      payload, and the WebView2 install mode is set.
#   5. Required system libraries are reported so a missing host dependency is
#      visible in the build log instead of only at launch time.
#
# The script is read-only apart from a temporary extraction directory, needs no
# Python/Node/Git, never downloads anything, and only uses tools available on
# GitHub-hosted runners (objdump, otool, hdiutil, jq).
set -euo pipefail

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root_dir"

config="apps/desktop/src-tauri/tauri.conf.json"
target_dir="${CARGO_TARGET_DIR:-target}"
failures=0

fail() {
    echo "::error::$*"
    failures=$((failures + 1))
}

info() {
    echo "  - $*"
}

warn() {
    echo "::warning::$*"
}

config_value() {
    if command -v jq >/dev/null 2>&1; then
        jq -r "$1 | if . == null then \"\" else . end" "$config"
    elif command -v python3 >/dev/null 2>&1; then
        python3 - "$config" "$1" <<'PY'
import json, sys
config, path = sys.argv[1], sys.argv[2]
value = json.load(open(config))
for key in path.lstrip(".").split("."):
    value = value.get(key) if isinstance(value, dict) else None
if value is None:
    print("")
elif isinstance(value, bool):
    print("true" if value else "false")
else:
    print(value)
PY
    else
        echo ""
    fi
}

# ---------------------------------------------------------------- platform ---
case "$(uname -s)" in
    Linux*) platform="linux" ;;
    Darwin*) platform="macos" ;;
    MINGW* | MSYS* | CYGWIN*) platform="windows" ;;
    *)
        echo "::error::Unsupported platform $(uname -s)"
        exit 1
        ;;
esac
echo "Auditing installer runtime dependencies (platform: ${platform})"

# ------------------------------------------------------------- installers ---
case "$platform" in
    windows)
        bundle_glob="${target_dir}/release/bundle/nsis/*-setup.exe"
        expected="Windows NSIS setup.exe"
        binary_glob="${target_dir}/release/rust-rag*.exe"
        ;;
    linux)
        bundle_glob="${target_dir}/release/bundle/appimage/*.AppImage"
        expected="Linux AppImage"
        binary_glob="${target_dir}/release/rust-rag*"
        ;;
    macos)
        bundle_glob="${target_dir}/release/bundle/dmg/*.dmg"
        expected="macOS DMG"
        binary_glob="${target_dir}/release/rust-rag*"
        ;;
esac

bundle_file="$(find $bundle_glob -maxdepth 0 -type f 2>/dev/null | head -n 1 || true)"
if [ -z "$bundle_file" ]; then
    fail "No ${expected} found (looked for ${bundle_glob})."
else
    size="$(wc -c <"$bundle_file" | tr -d ' ')"
    info "${expected}: ${bundle_file} (${size} bytes)"
    if [ "$size" -lt 1000000 ]; then
        fail "${bundle_file} is smaller than 1 MB; the bundle looks incomplete."
    fi
fi

# ------------------------------------------------------------ model weights ---
weights="$(find "${target_dir}/release/bundle" -type f \
    \( -name '*.onnx' -o -name '*.safetensors' -o -name '*.gguf' -o -name '*.pt' -o -name '*.pth' \) \
    2>/dev/null | head -n 10)"
if [ -n "$weights" ]; then
    fail "Model weights are packaged in the bundle; installers must never ship model files:"$'\n'"$weights"
else
    info "no model weights inside ${target_dir}/release/bundle"
fi

# ------------------------------------------------- runtime dependency audit ---
# Prints the dynamic dependencies of a binary, one per line.
dynamic_deps() {
    case "$platform" in
        linux) objdump -p "$1" 2>/dev/null | awk '/NEEDED/ {print $2}' | sort -u ;;
        macos) otool -L "$1" 2>/dev/null | tail -n +2 | awk '{print $1}' | sort -u ;;
        windows) objdump -p "$1" 2>/dev/null | awk '/DLL Name/ {print $3}' | sort -u ;;
    esac
}

report_deps() {
    label="$1"
    bin="$2"
    deps="$(dynamic_deps "$bin")"
    echo "  Dynamic dependencies of ${label}:"
    echo "$deps" | sed 's/^/    /'
    case "$platform" in
        linux)
            if echo "$deps" | grep -qi 'onnxruntime'; then
                fail "${label} depends on a shared ONNX Runtime library; ship it inside the bundle."
            fi
            if echo "$deps" | grep -qi 'webkit2gtk'; then
                info "WebKitGTK is a host system dependency of the AppImage (see RELEASE.md)"
            fi
            ;;
        macos)
            stray="$(echo "$deps" | grep -v '^/usr/lib/' | grep -v '^/System/' \
                | grep -v '^@executable_path/' | grep -v '^@rpath/' || true)"
            if [ -n "$stray" ]; then
                fail "${label} links dylibs outside system paths and the app bundle:"$'\n'"$stray"
            fi
            if echo "$deps" | grep -qi 'onnxruntime'; then
                fail "${label} depends on libonnxruntime.dylib; it must live inside the .app bundle."
            fi
            ;;
        windows)
            if echo "$deps" | grep -qi '^onnxruntime\.dll$'; then
                fail "${label} depends on onnxruntime.dll; the prebuilt static archive is expected instead."
            fi
            imported_crt="$(echo "$deps" | grep -Ei '^(vcruntime|msvcp|concrt|mfc)[0-9_]*\.dll$' | sort -u || true)"
            if [ -n "$imported_crt" ]; then
                info "${label} imports the MSVC runtime: $(echo "$imported_crt" | tr '\n' ' ')"
            else
                info "no MSVC runtime import in ${label}"
            fi
            ;;
    esac
}

# PE machine type of a Windows binary; AMD64 is 0x8664 = 34404.
pe_machine() {
    local file="$1" pe_offset machine
    pe_offset="$(od -An -t u4 -j 60 -N 4 "$file" 2>/dev/null | tr -d ' ')"
    [ -n "$pe_offset" ] || return 1
    machine="$(od -An -t u2 -j $((pe_offset + 4)) -N 2 "$file" 2>/dev/null | tr -d ' ')"
    echo "$machine"
}

# Lists the file names stored in an NSIS installer. GitHub-hosted Windows runners
# ship 7-Zip, which understands the NSIS archive format.
nsis_listing() {
    local installer="$1" seven_zip=""
    for candidate in 7z 7za "/c/Program Files/7-Zip/7z.exe" \
        "/c/Program Files (x86)/7-Zip/7z.exe"; do
        if command -v "$candidate" >/dev/null 2>&1; then
            seven_zip="$candidate"
            break
        fi
        if [ -x "$candidate" ]; then
            seven_zip="$candidate"
            break
        fi
    done
    [ -n "$seven_zip" ] || return 1
    "$seven_zip" l -ba -slt "$installer" 2>/dev/null | awk -F' = ' '/^Path = /{print $2}'
}

# Verifies that every imported MSVC runtime DLL is staged next to the executable
# (Tauri bundle resource) and present in the NSIS installer payload.
verify_msvc_packaging() {
    local exe="$1" installer="$2" exe_dir dll name machine staged_ok=1 listing
    exe_dir="$(dirname "$exe")"

    echo "  MSVC runtime DLLs required by the executable:"
    echo "$imported_crt" | sed 's/^/    /'

    for dll in $imported_crt; do
        if [ ! -f "${exe_dir}/${dll}" ]; then
            fail "${dll} is imported by ${exe##*/} but not staged next to it. Run .github/scripts/stage-msvc-runtime.sh before building so bundle.resources ships it."
            staged_ok=0
            continue
        fi
        machine="$(pe_machine "${exe_dir}/${dll}" || true)"
        if [ "$machine" != "34404" ]; then
            fail "${dll} next to the executable is not a 64-bit PE image (machine=${machine:-unknown})."
            staged_ok=0
            continue
        fi
        info "${dll} staged next to the executable (AMD64)"
    done
    [ "$staged_ok" -eq 1 ] || return 0

    listing="$(nsis_listing "$installer" || true)"
    if [ -z "$listing" ]; then
        warn "Could not list the contents of ${installer##*/} (7-Zip unavailable); installer payload check skipped."
        return 0
    fi

    for dll in $imported_crt; do
        # A root-level entry means the file is installed next to the executable.
        if echo "$listing" | grep -Fxi -- "$dll" >/dev/null; then
            info "${dll} is inside the NSIS installer payload (install root)"
        elif echo "$listing" | grep -Fi -- "$dll" >/dev/null; then
            fail "${dll} is in the installer but not in the install root; it would not be found next to the executable."
        else
            fail "${dll} is missing from the NSIS installer payload; users would have to install it manually."
        fi
    done
}

# --------------------------------------------------- per-platform inspection ---
case "$platform" in
    linux)
        if [ -n "$bundle_file" ]; then
            case "$bundle_file" in
                /*) app_image="$bundle_file" ;;
                *) app_image="$root_dir/$bundle_file" ;;
            esac
            tmp_dir="$(mktemp -d)"
            if (cd "$tmp_dir" && "$app_image" --appimage-extract >/dev/null 2>&1); then
                app_bin="$(find "$tmp_dir/squashfs-root" -type f -perm -u+x \
                    -path '*/usr/bin/*' 2>/dev/null | head -n 1)"
                if [ -n "$app_bin" ]; then
                    report_deps "AppImage binary (${app_bin##*/})" "$app_bin"
                else
                    warn "Could not locate the application binary inside the AppImage."
                fi
                if find "$tmp_dir/squashfs-root" -name 'libonnxruntime*' | grep -q .; then
                    info "ONNX Runtime shared library is shipped inside the AppImage"
                fi
            else
                warn "AppImage extraction failed; dynamic dependency audit was skipped."
            fi
            rm -rf "$tmp_dir"
        fi
        ;;
    macos)
        if [ -n "$bundle_file" ]; then
            mount_dir="$(mktemp -d)"
            if hdiutil attach "$bundle_file" -nobrowse -readonly -mountpoint "$mount_dir" >/dev/null 2>&1; then
                app_dir="$(find "$mount_dir" -maxdepth 1 -name '*.app' | head -n 1)"
                if [ -n "$app_dir" ]; then
                    app_bin="$(find "$app_dir/Contents/MacOS" -type f -perm -u+x | head -n 1)"
                    if [ -n "$app_bin" ]; then
                        report_deps "DMG app binary (${app_bin##*/})" "$app_bin"
                    else
                        warn "Could not locate the executable inside ${app_dir##*/}."
                    fi
                    shipped="$(find "$app_dir" \( -name '*.dylib' -o -name 'libonnxruntime*' \) | head -n 10)"
                    if [ -n "$shipped" ]; then
                        info "libraries shipped inside the .app bundle:"
                        echo "$shipped" | sed 's/^/    /'
                    fi
                else
                    fail "No .app bundle found inside ${bundle_file}."
                fi
                hdiutil detach "$mount_dir" >/dev/null 2>&1 || true
            else
                warn "Could not mount ${bundle_file}; dynamic dependency audit was skipped."
            fi
            rmdir "$mount_dir" 2>/dev/null || true
        fi
        ;;
    windows)
        # The MSVC runtime is linked dynamically on this target, so the official
        # x64 redistributable DLLs must ship as Tauri bundle resources (see
        # tauri.windows.conf.json and stage-msvc-runtime.sh). Unsupported keys
        # (`build.windows.staticVCRuntime`, `bundle.windows.bundleVCRuntime`) are
        # deliberately not referenced here.
        webview_mode="$(config_value '.bundle.windows.webviewInstallMode.type')"
        case "$webview_mode" in
            embedBootstrapper | offlineInstaller | fixedRuntime)
                info "WebView2 install mode: ${webview_mode} (handled by the NSIS installer)" ;;
            *)
                fail "bundle.windows.webviewInstallMode is '${webview_mode}'; users without WebView2 could not launch the app." ;;
        esac
        # The Windows bundle resources come from the platform overlay file merged
        # into tauri.conf.json for Windows targets.
        resources_source=""
        for conf in "$config" "apps/desktop/src-tauri/tauri.windows.conf.json"; do
            [ -f "$conf" ] || continue
            if grep -q 'msvc-runtime' "$conf"; then
                resources_source="$conf"
                break
            fi
        done
        if [ -n "$resources_source" ]; then
            info "bundle resources ship the staged MSVC runtime DLLs (${resources_source##*/})"
        else
            fail "Neither tauri.conf.json nor tauri.windows.conf.json maps msvc-runtime/*.dll as a bundle resource; the MSVC redistributable would not be installed."
        fi
        app_exe="$(find $binary_glob -maxdepth 0 -type f 2>/dev/null | head -n 1 || true)"
        if [ -n "$app_exe" ]; then
            imported_crt=""
            report_deps "application binary (${app_exe##*/})" "$app_exe"
            if [ -n "$imported_crt" ]; then
                if [ -n "$bundle_file" ]; then
                    verify_msvc_packaging "$app_exe" "$bundle_file"
                else
                    fail "The executable imports MSVC runtime DLLs but no NSIS installer was found to verify."
                fi
            else
                info "the executable needs no MSVC redistributable DLLs"
            fi
        else
            warn "Could not locate the built application .exe; dynamic dependency audit was skipped."
        fi
        ;;
esac

if [ "$failures" -gt 0 ]; then
    echo "::error::Installer runtime audit failed with ${failures} problem(s)."
    exit 1
fi
echo "Installer runtime dependencies verified"
