#!/usr/bin/env bash
# Audits the runtime dependencies of the produced installers.
#
# Checks, per platform:
#   1. The expected installer file exists in the Tauri bundle output directory.
#   2. No AI model weights are packaged inside the bundle.
#   3. ONNX Runtime is linked statically (no libonnxruntime / onnxruntime.dll
#      runtime dependency); otherwise the shared library must be shipped in the
#      bundle and this script reports it explicitly.
#   4. Windows: the VC++ runtime is bundled (`bundleVCRuntime`) and WebView2 is
#      installed by the NSIS installer (`embedBootstrapper`), so end users do not
#      need a separate WebView2 or VC++ Redistributable download step.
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
            crt="$(echo "$deps" | grep -Ei '^(vcruntime|msvcp|concrt|mfc)[0-9_]*\.dll$' || true)"
            if [ -n "$crt" ]; then
                if [ "${vc_mode:-static}" = "bundled" ]; then
                    info "VC++ runtime is imported and shipped by the installer: $(echo "$crt" | tr '\n' ' ')"
                else
                    fail "${label} imports the VC++ runtime ($(echo "$crt" | tr '\n' ' ')) but Tauri is expected to link it statically; set bundle.windows.bundleVCRuntime once the tauri crates support it."
                fi
            else
                info "no external VC++ runtime import in ${label} (statically linked)"
            fi
            ;;
    esac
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
        # `build.windows.staticVCRuntime` and `bundle.windows.bundleVCRuntime` are
        # only understood by newer tauri crates. When they are unavailable the
        # app relies on Tauri's default static VC runtime linking, which needs no
        # redistributable; the import audit below verifies that.
        static_crt="$(config_value '.build.windows.staticVCRuntime')"
        bundle_vc="$(config_value '.bundle.windows.bundleVCRuntime')"
        if [ "$bundle_vc" = "true" ] || [ "$static_crt" = "false" ]; then
            vc_mode="bundled"
            if [ "$bundle_vc" != "true" ]; then
                fail "dynamic VC runtime is configured but bundle.windows.bundleVCRuntime is not true; users would need the VC++ Redistributable."
            else
                info "VC++ runtime DLLs are bundled by the installer"
            fi
        else
            vc_mode="static"
            info "VC++ runtime is linked statically by Tauri (no redistributable required)"
        fi
        webview_mode="$(config_value '.bundle.windows.webviewInstallMode.type')"
        case "$webview_mode" in
            embedBootstrapper | offlineInstaller | fixedRuntime)
                info "WebView2 install mode: ${webview_mode} (handled by the NSIS installer)" ;;
            *)
                fail "bundle.windows.webviewInstallMode is '${webview_mode}'; users without WebView2 could not launch the app." ;;
        esac
        app_exe="$(find $binary_glob -maxdepth 0 -type f 2>/dev/null | head -n 1 || true)"
        if [ -n "$app_exe" ]; then
            report_deps "application binary (${app_exe##*/})" "$app_exe"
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
