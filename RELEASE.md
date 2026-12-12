# Building and releasing rust-rag

This document describes the continuous integration, packaging, and release
infrastructure. It covers local builds, the GitHub Actions workflows, ONNX
Runtime/FastEmbed requirements, and the limitations of the unsigned installers.

GitHub Actions CI has passed. The first Windows packaging run failed at the
runtime audit. The corrected package still needs a Windows workflow run and a
clean-machine installation check.

## Workflows

| File | Trigger | Purpose |
| --- | --- | --- |
| `.github/workflows/ci.yml` | push to `main`, pull request, manual | Formatting, workspace check, Clippy with `-D warnings`, workspace tests, frontend typecheck/lint/tests/production build, repository hygiene |
| `.github/workflows/build.yml` | manual, or called by the release workflow | Windows-first build matrix and Tauri packaging (Windows NSIS, Linux AppImage, macOS Intel/ARM64 DMG), FastEmbed/ONNX Runtime verification, installer runtime audit, artifact upload |
| `.github/workflows/release.yml` | manual dispatch only | Validates the version tag, calls the build matrix, writes `SHA256SUMS.txt`, and creates a **draft** release |

### CI jobs

- `hygiene` fails when credentials (`.env`), private keys, model weights
  (`.onnx`, `.safetensors`, `.gguf`, `.pt`, `.pth`, `.ckpt`), or local SQLite
  databases are tracked in git.
- `rust` installs the GTK/WebKit development packages required by the Tauri
  desktop crate, then runs `cargo fmt --all -- --check`,
  `cargo check --workspace --all-targets --locked`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test --workspace --locked`. `RUST_RAG_MODEL_CACHE_DIR` points at an
  empty directory, so the ignored model-dependent test cannot find weights and no
  model is downloaded.
- `frontend` runs `npm ci`, `npm run typecheck`, `npm run lint`, `npm test` and
  `npm run build` in `apps/desktop`.
- Caching: Cargo registry/build output (`Swatinem/rust-cache`), the prebuilt ONNX
  Runtime archive (`~/.cache/ort.pyke.io`) and the npm store
  (`actions/setup-node` with `cache: npm`). `Cargo.lock` and
  `apps/desktop/package-lock.json` are the sources of truth: Rust builds use
  `--locked`, the frontend uses `npm ci`.

## Build matrix

| Platform | Runner label | Bundle | Artifact |
| --- | --- | --- | --- |
| Windows x64 | `windows-latest` | NSIS `-setup.exe` | `rust-rag-windows-x64-nsis` |
| Linux x64 | `ubuntu-22.04` | `.AppImage` | `rust-rag-linux-x64-appimage` |
| macOS ARM64 | `macos-15` | `.dmg` | `rust-rag-macos-arm64-dmg` |
| macOS Intel | `macos-15-intel` | `.dmg` | `rust-rag-macos-x64-dmg` |

MSI and DEB are intentionally not part of the release matrix. A `plan` job
resolves this matrix before anything builds, so the Windows job can be run alone
with the `platforms: windows` input, and Windows is always the first entry.
`fail-fast` is disabled and only the macOS Intel entry is marked experimental
(`continue-on-error`), so no other platform can block Windows packaging or the
Windows artifact.

Linux packaging targets Ubuntu 22.04 (glibc 2.35) so the AppImage stays
compatible with newer distributions. The Linux job installs these system
packages before building:

```sh
build-essential pkg-config libssl-dev libgtk-3-dev libwebkit2gtk-4.1-dev \
libayatana-appindicator3-dev librsvg2-dev libxdo-dev libfuse2
```

## Local build

Prerequisites: Rust 1.100.1 (or a compatible toolchain; MSRV is 1.88), Node.js
22, and the platform build tools listed below.

```sh
# Linux (Debian/Ubuntu)
sudo apt-get install build-essential pkg-config libssl-dev cmake clang libclang-dev libgtk-3-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libfuse2

# Windows: "Desktop development with C++" from the Visual Studio Build Tools,
#          CMake for that Visual Studio generator, and LLVM/libclang.
#         The Tauri CLI downloads WiX and NSIS automatically.
# macOS:   xcode-select --install
```

Build installers with the locked dependency graph:

```sh
cd apps/desktop
npm ci
npm run tauri -- build --bundles appimage -- --locked   # Linux
npm run tauri -- build --bundles dmg -- --locked        # macOS

# Windows (Git Bash): stage the MSVC redistributable first, the build fails fast
# if the DLLs are missing.
bash ../../.github/scripts/stage-msvc-runtime.sh
npm run tauri -- build --bundles nsis -- --locked
```

Without `--bundles`, the CLI uses the `bundle.targets` value from
`apps/desktop/src-tauri/tauri.conf.json`, which is still `all` so a developer can
build any bundle locally. The release workflows always pass an explicit bundle,
so MSI and DEB are never produced or published.

## Installer contents and runtime dependencies

The target machine needs **no Rust, Node.js, Python or Git**. The runtime pieces
are resolved at package time:

The native GGUF provider uses `llama-cpp-2` and `llama-cpp-sys-2` at exactly
`0.1.161`. Builders need CMake, a C++ compiler and libclang for bindgen.
On Linux install `cmake clang libclang-dev` alongside the other build
packages. On Windows set `LIBCLANG_PATH` to the LLVM bin directory if it is
outside the default search path. macOS uses the Xcode toolchain's libclang.
The Windows installer job checks for Visual Studio 2022 17.14 or newer with
the x64 C++ toolset, a matching CMake generator, and libclang.
The repository's Cargo and CMake configuration builds the CPU engine
statically with portable CPU settings and no CUDA, Vulkan, OpenMP or Metal
compute requirement. Apple builds may link stock macOS frameworks through
the upstream binding. An SDK host building outside this workspace controls
its own native toolchain and equivalent build flags.

Each installer carries `THIRD-PARTY-NATIVE.txt` and uses the existing
platform runtime checks. The Windows audit also checks the packaged notice
and rejects shared llama.cpp/GGML dependencies. End users select an existing
GGUF file in the app. Model weights have their own license and provenance,
independent of the inference engine. No model files are supplied in a bundle.

| Platform | Handled automatically | Still required on the host |
| --- | --- | --- |
| Windows x64 | WebView2 (`embedBootstrapper`, silent) and the official MSVC x64 redistributable DLLs (shipped as bundle resources), both inside the single NSIS installer | Windows 10/11 x64 (WebView2 is preinstalled on current Windows; the embedded bootstrapper installs it when missing, which needs internet access) |
| Linux x64 | ONNX Runtime, the app binary and its assets inside the AppImage | GTK 3 and WebKitGTK 4.1 (`libwebkit2gtk-4.1-0`, `libgtk-3-0`). AppImage cannot legally ship WebKitGTK, so a missing library stops the app from launching |
| macOS ARM64 / Intel | ONNX Runtime, all app resources and frameworks inside the `.app` in the DMG | macOS 11 or newer (`minimumSystemVersion`); Gatekeeper approval because the build is unsigned |

### How the Windows MSVC runtime is shipped

The Windows x64 executable imports the Microsoft Visual C++ v14 runtime:
`MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll`, and
`VCRUNTIME140_1.dll`. CI run `48855416907` produced a setup executable, then
failed the runtime audit on those imports. The Windows build used the static
`onnxruntime.lib` archive, and the executable still requires the dynamic MSVC
CRT. The import table identifies the runtime dependency of the final
executable.

1. `.github/scripts/stage-msvc-runtime.sh` finds the official x64
   redistributable under Visual Studio's
   `VC/Redist/MSVC/<version>/x64/Microsoft.VC14*.CRT`, honoring a versioned
   `VCToolsRedistDir` when set. It verifies the AMD64 PE headers and stages the
   four required DLLs and available companion CRT DLLs in the ignored
   `apps/desktop/src-tauri/msvc-runtime/` directory. See Microsoft's
   [app-local deployment documentation](https://learn.microsoft.com/en-us/cpp/windows/choosing-a-deployment-method).
2. The Windows-specific Tauri overlay maps `"msvc-runtime/*.dll"` to `""` in
   `bundle.resources`. NSIS installs them in the same directory as
   `rust-rag-desktop.exe`. The workflow collects exactly one `-setup.exe`.
3. The Windows audit extracts the NSIS payload with 7-Zip and reads the
   packaged executable's and CRT DLLs' import tables. Each staged DLL must
   match the copy in the install root byte for byte. The audit fails when
   extraction or inspection fails, when a required runtime DLL is missing or
   misplaced, when a shared ONNX Runtime is imported, or when model weights
   appear inside the payload.

WebView2 handling is unchanged (`embedBootstrapper`, silent) and ONNX Runtime is
still linked from the prebuilt static archive, so no runtime DLL for inference is
needed. `offlineInstaller` remains the alternative for air-gapped WebView2
deployment (about +127 MB).

ONNX Runtime linking per platform, based on `ort-sys` 2.0.0-rc.13
(`download-binaries` always links `static=onnxruntime`):

| Platform | Prebuilt archive | Result |
| --- | --- | --- |
| Linux x64 | `libonnxruntime.a` | statically linked, nothing extra to ship |
| Windows x64 | `onnxruntime.lib` (DirectML-enabled prebuilt, unused at runtime) | statically linked; `onnxruntime.dll` must not appear in the imports |
| macOS ARM64 / Intel | `libonnxruntime.a` (CoreML-enabled prebuilt) | statically linked; CoreML is an OS framework |

`bundle.linux.appimage.bundleMediaFramework` stays `false` because the app does
not play audio or video; enabling it would add 15–35 MB of GStreamer plugins.

Model weights are never downloaded or bundled. The first-run wizard keeps working
exactly as before: it detects installed Ollama models, offers an explicit model
download with consent, or lets the user choose an external API. Ollama is never
installed silently; any installation is a user-initiated action.

## Runtime dependency detection

Two scripts run in CI and in the packaging jobs, and can be run locally:

- `.github/scripts/verify-fastembed-runtime.sh` verifies the FastEmbed pin and
  features, reports which ONNX Runtime archive is used, distinguishes static and
  shared linking, and fails if model weights appear in the model cache.
- `.github/scripts/verify-installer-runtime.sh` audits the built installers:
  the expected bundle exists and is not truncated, no model weights are packaged,
  the binary's dynamic dependencies contain no shared ONNX Runtime, macOS links
  only system paths or `@executable_path`/`@rpath`, and the Linux AppImage is
  extracted to list its host library requirements. On Windows it also requires the
  WebView2 install mode, extracts the NSIS payload, and checks the packaged AMD64
  executable, its CRT dependency chain, and byte-for-byte matches with the
  official staged DLLs. It prints the WebKitGTK
  requirement when present and warns instead of failing when a platform cannot be
  inspected (for example when an AppImage cannot be extracted).
- `.github/scripts/stage-msvc-runtime.sh` (Windows only) stages the official
  Microsoft x64 redistributable DLLs from the runner's Visual Studio installation
  before the bundle is built. It is a no-op on other platforms.

Use `ldd` (Linux), `otool -L` (macOS) or `dumpbin /dependents` (Windows) if a
user reports a missing library; the CI job log already lists every dependency of
the shipped binary.

## Dependency management and the embedding runtime

- `fastembed` is pinned to an exact version (`=6.1.0`) in
  `crates/retrieval/Cargo.toml` and resolved by the committed `Cargo.lock`.
- `fastembed` enables `ort-download-binaries-rustls-tls`, which builds `ort`
  with `download-binaries`: the first build downloads a prebuilt ONNX Runtime
  archive for the host platform from the `ort` binary cache. No GPU execution
  provider (CUDA, TensorRT, DirectML, Core ML) is enabled, so no CUDA toolkit or
  vendor driver is required.
- On Linux the prebuilt archive is `libonnxruntime.a`, so ONNX Runtime is linked
  **statically** and nothing extra has to be shipped in the `.AppImage`; the
  verification scripts confirm this on every build. Windows and macOS also link
  the prebuilt archive statically. If a platform resolves a shared library
  instead (`onnxruntime.dll`, `libonnxruntime.so*`, `libonnxruntime*.dylib`),
  that file must be bundled next to the executable — either by enabling the
  `copy-dylibs` feature or by adding the library to the Tauri bundle resources —
  and `verify-installer-runtime.sh` fails until it is.
- Offline or custom-prefix builds can point `ort` at a local archive with
  `ORT_LIB_LOCATION` (used in `TESTING.md`) or `ORT_LIB_PATH`; the dynamic
  loading mode uses `ORT_DYLIB_PATH`. The committed workflow never sets these,
  and never downloads model weights: embedding and generation models are only
  fetched when the user explicitly asks the application to download them.
- `.github/scripts/verify-fastembed-runtime.sh` runs in CI and after every
  packaging build. It fails if `fastembed` is unpinned, if the prebuilt-binary
  feature is missing, if a GPU provider is enabled, or if model weights appear in
  the configured model cache. It reports the resolved ONNX Runtime archive and
  warns when a shared library would need bundling.

## Release procedure

1. Bump the version in all three places in a single commit: `[workspace.package]
   version` in `Cargo.toml`, `version` in `apps/desktop/package.json`, and
   `version` in `apps/desktop/src-tauri/tauri.conf.json`.
2. Optionally commit and push a tag, for example `v0.1.0`:
   `git tag -a v0.1.0 -m "rust-rag 0.1.0" && git push origin v0.1.0`.
   Tags are never pushed by the workflow itself.
3. Validate Windows packaging first: run **Build installers** manually with
   `platforms: windows`. This produces and publishes only the
   `rust-rag-windows-x64-nsis` artifact, so Windows can be exercised without
   waiting for or depending on the macOS or Linux jobs.
4. Run the **Release (draft)** workflow from GitHub Actions
   (`Actions → Release (draft) → Run workflow`) on the tagged commit, with
   `tag` set to `v0.1.0`. Set `prerelease` for a pre-release.
5. The workflow rejects the run when the tag format is wrong, when any tracked
   version file disagrees with the tag, or when an existing tag points at a
   different commit.
6. The build matrix produces the installers, and the release job downloads them,
   writes `SHA256SUMS.txt`, and creates a **draft** release containing every
   installer plus the checksum file.
7. A maintainer reviews the assets and publishes the draft manually. Nothing is
   published automatically. Configure a protected GitHub environment named
   `release` (Settings → Environments) with required reviewers to add a second
   approval gate before the draft job starts.

Alternatively, run **Build installers** manually to validate packaging without
creating a release; its artifacts are downloadable from the workflow run. Use
`platforms: windows|linux|macos` to limit the run to a single platform family.

### Verifying downloads

```sh
sha256sum -c SHA256SUMS.txt            # Linux/macOS
Get-FileHash -Algorithm SHA256 <file>  # Windows PowerShell
```

`SHA256SUMS.txt` is generated from the files attached to the release, sorted by
name, so the digest list can be regenerated and compared.

## Unsigned installer limitations

- The installers are **not code-signed** and **not notarized**. No certificate,
  signing key, or notarization credential is stored in this repository, and the
  workflows never receive one.
- Windows: SmartScreen and some browsers warn about an unknown publisher. The
  NSIS `.exe` installs per user and shows the warning; organization-wide
  distribution requires an Authenticode certificate for the publisher and, for
  broad trust, an EV certificate. WebView2 is installed through the embedded
  bootstrapper only when the runtime is missing, which needs internet access; use
  `offlineInstaller` if a fully offline installer is required.
- macOS: Gatekeeper blocks a quarantined, unnotarized app. Users must bypass it
  explicitly (for example confirming in System Settings → Privacy & Security, or
  `xattr -d com.apple.quarantine /Applications/rust-rag.app`). Notarization
  requires an Apple Developer ID, which is not available to the automated build.
  Apple Silicon builds are not universal binaries; Intel and ARM64 DMGs are
  produced separately.
- Linux: the `.AppImage` is unsigned and ships without a repository, so there is
  no package-manager signature verification or automatic update. The host must
  already provide GTK 3 and WebKitGTK 4.1.
- There is no auto-update channel and no update signing key, therefore the
  application never downloads or applies updates on its own.
- The desktop app requires the user to install/select an Ollama model or an
  explicitly chosen external API; model weights are never part of an installer.

## Security posture

- All workflows declare `permissions: contents: read` at the top level. Only the
  `draft-release` job in `release.yml` requests `contents: write`, which it needs
  to create the draft release and upload the artifacts.
- Third-party actions are pinned to full commit SHAs with the release tag in a
  comment: `actions/checkout`, `actions/setup-node`, `actions/cache`,
  `actions/upload-artifact`, `actions/download-artifact`,
  `Swatinem/rust-cache`, and `dtolnay/rust-toolchain`. The draft release is
  created with the preinstalled `gh` CLI rather than an extra third-party action.
- Checkouts use `persist-credentials: false` so the job token is not stored in
  the git configuration.
- No API keys or provider tokens are referenced by any workflow, and no secrets
  are passed to the build matrix. The application stores remote provider keys in
  the OS credential store only.
- Model weights are never downloaded or attached to a release. The hygiene job
  fails when weights, `.env` files, private keys, or local databases are tracked.
- Releases are always created as drafts; publishing requires a maintainer
  decision (optionally through the protected `release` environment).
- Workflows run with `concurrency` groups so duplicate CI runs are cancelled and
  two release runs for the same tag cannot overlap.

## Troubleshooting

- **`ort` cannot find ONNX Runtime while linking.** The first build downloads the
  archive into `~/.cache/ort.pyke.io`. In an offline or restricted environment,
  set `ORT_LIB_LOCATION` (or `ORT_LIB_PATH`) to a directory containing
  `libonnxruntime.a` / `onnxruntime.lib`, or restore the CI cache key
  `ort-pyke-<os>-<Cargo.lock hash>`.
- **Linux: `webkit2gtk` or `glib` not found.** Install the GTK/WebKit
  development packages listed above. Without them, validate the non-desktop Rust
  workspace with `cargo check --workspace --exclude rust-rag-desktop`.
- **Linux: AppImage tooling fails.** `libfuse2` must be installed; the workflow
  installs it explicitly.
- **`npm ci` fails.** `apps/desktop/package-lock.json` must match
  `package.json`; commit the regenerated lockfile.
- **Disk space failures on Linux runners.** The packaging job removes
  `/usr/share/dotnet`, `/usr/local/lib/android`, `/opt/ghc`, and the CodeQL
  cache before building. Avoid enabling additional caches for the packaging job.
- **A macOS Intel artifact is missing.** The Intel runner is best-effort; the
  release job emits a warning when an expected installer is absent and still
  creates the draft for the platforms that succeeded.
- **Version mismatch error on release.** `Cargo.toml`, `package.json`, and
  `tauri.conf.json` must all declare the tag version; fix them in one commit,
  then re-run the workflow from the corresponding commit.
- **`gh release create` reports that the release already exists.** A draft for
  that tag was created earlier. Delete the existing draft (or publish/replace it
  manually) before re-running; the workflow never overwrites or publishes a
  release automatically.
- **Windows: the app does not start and mentions WebView2.** Check
  `bundle.windows.webviewInstallMode` is `embedBootstrapper` (the CI audit fails
  otherwise) and that the installer was run without skipping the WebView2 step.
  For air-gapped machines switch to `offlineInstaller`.
- **Windows: a `VCRUNTIME140.dll`/`MSVCP140.dll` error appears.** The staged
  redistributable is missing next to the executable. Confirm that
  `stage-msvc-runtime.sh` ran before the build and that
  `tauri.windows.conf.json` still maps `msvc-runtime/*.dll` to `""`; the audit
  fails if a DLL is absent or nested in a subdirectory of the installer.
- **Linux: the AppImage starts but the window never appears.** A GTK 3 or
  WebKitGTK 4.1 library is missing from the host. Run `ldd` on the extracted
  binary (`./rust-rag-x.y.z.AppImage --appimage-extract`) to see the unresolved
  library; the packaging job log lists the same dependencies.
- **Linux: `verify-installer-runtime.sh` warns that the AppImage cannot be
  extracted.** FUSE is unavailable in that container; install `libfuse2`. The
  warning is not a failure, the rest of the audit still runs.

## Validation performed for Phase 10.2

All checks below were run locally in the development container. **No workflow
has been executed on GitHub Actions yet**, no release build was produced locally,
and no model weights were downloaded.

| Check | Result |
| --- | --- |
| `actionlint 1.7.12` on `ci.yml`, `build.yml`, `release.yml` | 0 errors |
| YAML parse + `bash -n` of every shell step | clean |
| Pinned action revisions (7 actions, GitHub API) | all HTTP 200 on 2026-12-11 |
| Runner labels (`actions/runner-images` README) | `windows-latest` = Windows Server 2025, `ubuntu-22.04`, `macos-15` (arm64) and `macos-15-intel` are available; `macos-14` is no longer listed, so the ARM64 job uses `macos-15` |
| Rust toolchain `1.100.1` channel manifest | reachable (HTTP 200) |
| `plan` job simulation (`all`, `windows`, `macos`, invalid input) | 4 / 1 / 2 jobs, invalid input errors out; Windows is always first |
| `verify-installer-runtime.sh` on a synthetic Linux AppImage | passes (reports `libc.so.6`) |
| same script with an injected `.onnx` and a shared-ONNX binary | fails with 2 errors and exit code 1 |
| `verify_msvc_packaging` with stubbed PE/7-Zip data | 4 cases behave correctly: DLLs staged and at install root → pass; one DLL missing next to the exe, DLLs nested in a subdirectory, DLLs absent from the payload → fail |
| `stage-msvc-runtime.sh` on Linux | exits 0 as a no-op (Windows-only script) |
| `git diff --check` | clean |

### GitHub Actions runs

Three CI runs and one Windows packaging run have executed. **All results below
are observed, not projected.**

Run 1 — commit `cdc7675` (`CI`, run `48827319645`):

| Job | Result |
| --- | --- |
| Repository hygiene | passed (no secrets, weights or databases tracked) |
| Frontend (typecheck, lint, tests, build) | passed |
| Rust (fmt, check, clippy, tests) | **failed** in `cargo check --workspace` |

Cause: `tauri-build` rejected `build.windows.staticVCRuntime` as an unknown field
for the locked `tauri-utils` 2.9.3. The key (and the unsupported
`bundle.windows.bundleVCRuntime`) was removed; see "How the Windows MSVC runtime
is shipped" above. The workflow files themselves were accepted by GitHub, the
`plan`/matrix logic and the pinned actions resolved, and no secret or model
weight was involved.

Run 2 — commit `7063061` (`CI`, run `48841874702`): **all jobs passed.**

| Job | Result | Verified steps |
| --- | --- | --- |
| Repository hygiene | passed | secret/weight/database scan |
| Frontend (typecheck, lint, tests, build) | passed | `npm ci`, typecheck, lint, Vitest, `vite build` |
| Rust (fmt, check, clippy, tests) | passed | `cargo fmt --check`, `cargo check --workspace --all-targets --locked`, `cargo clippy --all-targets --locked -D warnings`, `cargo test --workspace --locked`, FastEmbed/ONNX Runtime verification |

This is the first green CI run for the repository. It validates the locked
dependency graph, the clippy gate, the full test suite on Linux, and the
FastEmbed/ONNX Runtime assumptions without downloading model weights.

Run 3 — commit `bb67ef4` (`CI`, run `48845249612`): **all jobs passed** (docs-only
change).

Run 4 — `Build installers` with `platforms: windows`, run `48855416907`:
**the Windows job failed in the installer runtime audit.** The bundle itself was
produced, but the audit rejected the executable's imports:

```
rust-rag-desktop.exe imports:
- MSVCP140.dll
- MSVCP140_1.dll
- VCRUNTIME140.dll
- VCRUNTIME140_1.dll
```

That is a genuine packaging defect, not a false positive: the app links the
dynamic MSVC runtime and nothing shipped those DLLs. The fix is described in
"How the Windows MSVC runtime is shipped" above (staged official x64
redistributable DLLs shipped through `tauri.windows.conf.json` bundle resources,
with the audit checking the extracted NSIS files against the staged copies).

Once the verified changes are on `main`, dispatch a fresh Windows packaging
run from the Actions tab or with a token that has `actions: write`. Then follow
the clean-machine check in `TESTING.md`.

```sh
gh workflow run build.yml --ref main -f platforms=windows
```

## Repository state

Phases 9 and 10 are committed on `main` and pushed to `origin`:

| Commit | Content |
| --- | --- |
| `fe8e7a2` | `feat(perf): ...` — Phase 9.1–9.3 application, retrieval, desktop and UI changes plus their docs |
| `cdc7675` | `chore(ci): ...` — Phase 10 CI workflows, audits, `RELEASE.md`, packaging config and docs |
| `fix(ci): ...` (follow-up) | Drops the tauri config keys the locked crates reject, after the first real CI run |

Tracked content was checked before committing: `git ls-files` contains no `.env`
file, private key, model weight (`.onnx`, `.safetensors`, `.gguf`, `.pt`, `.pth`,
`.ckpt`) or SQLite database, and `target/`, `apps/desktop/dist/` and
`apps/desktop/node_modules/` remain ignored build artifacts. The CI `hygiene` job
enforces the same rule on every push and passed.

No tag was created and no release was published. To release later: bump the three
version files, run `Build installers` with `platforms: windows` first, then the
**Release (draft)** workflow as described above.

