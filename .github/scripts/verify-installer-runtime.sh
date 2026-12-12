#!/usr/bin/env bash
# Audits the runtime dependencies of the produced installers.
#
# Checks, per platform:
#   1. The expected installer file exists in the Tauri bundle output directory.
#   2. No AI model weights are packaged inside the bundle.
#   3. ONNX Runtime is linked statically (no libonnxruntime / onnxruntime.dll
#      runtime dependency); otherwise the shared library must be shipped in the
#      bundle and this script reports it explicitly.
#   4. Windows: the extracted application and its MSVC runtime DLLs are AMD64,
#      the imported CRT DLLs match the staged Microsoft redistributables,
#      and the WebView2 install mode is set.
#   5. Required system libraries are reported so a missing host dependency is
#      visible in the build log instead of only at launch time.
#
# The script is read-only apart from a temporary extraction directory,
# never downloads anything, and uses tools available on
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
    local python_cmd
    if command -v jq >/dev/null 2>&1; then
        jq -r "$1 | if . == null then \"\" else . end" "$config"
        return
    fi
    for python_cmd in python3 python; do
        "$python_cmd" --version >/dev/null 2>&1 || continue
        "$python_cmd" - "$config" "$1" <<'PY'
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
        return
    done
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

if [ "$platform" = windows ]; then
    shopt -s nullglob
    installers=("${target_dir}/release/bundle/nsis/"*-setup.exe)
    shopt -u nullglob
    if [ "${#installers[@]}" -eq 1 ] && [ -f "${installers[0]}" ]; then
        bundle_file="${installers[0]}"
    else
        bundle_file=""
    fi
else
    bundle_file="$(find $bundle_glob -maxdepth 0 -type f 2>/dev/null | head -n 1 || true)"
fi
if [ -z "$bundle_file" ]; then
    fail "Expected a ${expected} (looked for ${bundle_glob})."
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
    esac
}

report_deps() {
    label="$1"
    bin="$2"
    deps="$(dynamic_deps "$bin")"
    echo "  Dynamic dependencies of ${label}:"
    echo "$deps" | sed 's/^/    /'
    if echo "$deps" | grep -Eqi '(^|/|@rpath/)(libllama|libggml)[^/]*\.(so([.][0-9]+)*|dylib)$'; then
        fail "${label} depends on shared llama.cpp/GGML libraries; the CPU engine must be linked statically."
    fi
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
    esac
}

extract_nsis() {
    local installer="$1" output="$2" candidate
    for candidate in 7z "/c/Program Files/7-Zip/7z.exe" \
        "/c/Program Files (x86)/7-Zip/7z.exe"; do
        if command -v "$candidate" >/dev/null 2>&1 || [ -x "$candidate" ]; then
            "$candidate" x -y "-o$(cygpath -aw "$output")" "$(cygpath -aw "$installer")" >/dev/null
            return $?
        fi
    done
    echo "7-Zip (7z.exe) was not found." >&2
    return 1
}

verify_windows_payload() {
    local installer="$1" install_root="$2"
    local staged_dir="apps/desktop/src-tauri/msvc-runtime"
    local exe bin pe imports dependency dll staged weights
    local -a binaries=()

    if ! extract_nsis "$installer" "$install_root"; then
        fail "Could not extract the NSIS payload: ${installer##*/}."
        return
    fi

    weights="$(find "$install_root" -type f \
        \( -iname '*.onnx' -o -iname '*.safetensors' -o -iname '*.gguf' \
        -o -iname '*.pt' -o -iname '*.pth' -o -iname '*.ckpt' \) -print)"
    if [ -n "$weights" ]; then
        fail "Model weights are inside the NSIS installer:"$'\n'"$weights"
    fi

    # 7-Zip may represent the NSIS install root as a literal $INSTDIR folder.
    if [ -d "$install_root/"'$INSTDIR' ]; then
        install_root="$install_root/"'$INSTDIR'
    fi
    exe="$install_root/rust-rag-desktop.exe"
    if [ ! -f "$exe" ]; then
        fail "rust-rag-desktop.exe is missing from the NSIS install root."
        return
    fi
    if ! cmp -s apps/desktop/src-tauri/licenses/native-inference.txt "$install_root/THIRD-PARTY-NATIVE.txt"; then
        fail "The bundled native inference license notices are missing or modified."
    fi

    binaries=("$exe")
    for staged in "$staged_dir"/*.dll; do
        if [ ! -f "$staged" ]; then
            fail "No staged Microsoft redistributable DLLs were found in $staged_dir."
            break
        fi
        dll="$install_root/${staged##*/}"
        if [ ! -f "$dll" ] || ! cmp -s "$staged" "$dll"; then
            fail "${staged##*/} is missing from the NSIS install root or differs from the staged redistributable."
            continue
        fi
        binaries+=("$dll")
    done

    for bin in "${binaries[@]}"; do
        if ! pe="$(objdump -p "$bin")" || ! grep -Fq 'file format pei-x86-64' <<<"$pe"; then
            fail "Could not read ${bin##*/} as an AMD64 PE image."
            continue
        fi
        imports="$(awk '/DLL Name:/ {print tolower($3)}' <<<"$pe" | sort -u)"
        if [ "$bin" = "$exe" ]; then
            if [ -z "$imports" ]; then
                fail "Could not read the import table of ${exe##*/}."
            fi
            info "Imports of packaged ${exe##*/}: $(tr '\n' ' ' <<<"$imports")"
        fi
        while IFS= read -r dependency; do
            case "$dependency" in
                onnxruntime.dll)
                    fail "${bin##*/} imports onnxruntime.dll; the prebuilt static archive is expected."
                    ;;
                llama*.dll | ggml*.dll | libllama*.dll | libggml*.dll)
                    fail "${bin##*/} imports ${dependency}; the CPU engine must be linked statically."
                    ;;
                msvcp*.dll | vcruntime*.dll | concrt*.dll | vccorlib*.dll | mfc*.dll | atl[0-9]*.dll | vcomp*.dll)
                    if [ ! -f "$staged_dir/$dependency" ] || [ ! -f "$install_root/$dependency" ]; then
                        fail "${bin##*/} imports $dependency, which must be staged and packaged beside the executable."
                    fi
                    ;;
            esac
        done <<<"$imports"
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
        if [ -n "$bundle_file" ]; then
            payload_dir="$(mktemp -d)"
            trap 'rm -rf -- "$payload_dir"' EXIT
            verify_windows_payload "$bundle_file" "$payload_dir"
        fi
        ;;
esac

if [ "$failures" -gt 0 ]; then
    echo "::error::Installer runtime audit failed with ${failures} problem(s)."
    exit 1
fi
echo "Installer runtime dependencies verified"
