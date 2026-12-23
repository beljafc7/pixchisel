# PixChisel developer guide

PixChisel is a Tauri 2 desktop app. React and TypeScript manage the queue and
export settings. Rust reads, transforms, and writes images locally. The
[README](README.md) covers installation, the three workflows, and the
[supported formats](README.md#supported-formats).

## Run the desktop app

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
for your platform, stable Rust with Cargo, and Node.js with npm. The
[Windows build](.github/workflows/windows-installer.yml) uses Node.js 22.
Run these commands from the repository root.

```sh
npm ci
npm run tauri -- dev
```

Use `npm run dev` for a Vite preview of the interface. Use the desktop app
to test file dialogs, native processing, and output folders. Update checks
require a release build and, on macOS, an application bundle.

## Trace an image through the app

| Stage | Code | Responsibility |
| --- | --- | --- |
| Import | [Queue](src/features/image-import/) · [Discovery](src-tauri/src/imaging/discover.rs) · [Inspection](src-tauri/src/imaging/inspect.rs) | Find files recursively, deduplicate paths, inspect content, and report errors per file. |
| Preview | [Thumbnails](src-tauri/src/imaging/thumbnail.rs) | Build oriented previews in the session cache. A failed preview leaves the image available for processing. |
| Configure | [Workflow adapters](src/features/workflows/workflow.ts) · [Settings](src/features/image-processing/settings.ts) | Map Compress, Convert, and Resize to a shared `BatchSettings` request. |
| Process | [Batch](src/features/image-processing/batch.ts) · [Commands](src-tauri/src/commands/mod.rs) · [Transforms](src-tauri/src/imaging/transform/) | Run up to two transformations concurrently, validate settings in Rust, and report progress and cancellation. |
| Save | [Output writer](src-tauri/src/filesystem/output.rs) | Enforce copy requirements, resolve filename conflicts, and finalize completed files. |

Image bytes stay in the native pipeline. The webview uses the asset protocol
to display cached thumbnails. The [Tauri configuration](src-tauri/tauri.conf.json)
limits access to the cache and defines the content security policy.
There is no account service, image upload, analytics, or telemetry.

### Workflow checks

Use **Create Copies** with disposable inputs. The linked screenshots show
the packaged macOS app and provide reference states for manual testing.

| Workflow | Reproduce | Verify |
| --- | --- | --- |
| [Convert](docs/images/pixchisel-convert.jpg) | Queue one file from each of the ten input formats and select WebP. | All ten outputs open as WebP. The static SVG renders as a bitmap and the original remains intact. |
| [Compress](docs/images/pixchisel-compress.jpg) | Select Standard for a mix of photos and optimized graphics. | Every written file is smaller. An **Already optimized** row creates no file and leaves its source intact. |
| [Resize](docs/images/pixchisel-resize.jpg) | Fit a 1440 × 960 AVIF and a 900 × 600 SVG within 1000 × 800 px. | The AVIF becomes 1000 × 667. The SVG produces a 900 × 600 PNG without upscaling. |

The [format matrix](src-tauri/src/imaging/format_matrix.rs) exercises the
shared writer across ten inputs, nine raster targets, two compression presets
on raster inputs, and four resize modes. See the [product specification](docs/PRODUCT_SPEC.md)
for codec limits, copy requirements, and metadata handling.

## Validate changes

```sh
npm run version:check
npm test
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo check --manifest-path src-tauri/Cargo.toml --locked
cargo test --manifest-path src-tauri/Cargo.toml --locked
cargo test --manifest-path src-tauri/Cargo.toml --locked --example update_manifest
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
```

To isolate a format regression, run just the matrix.

```sh
cargo test --manifest-path src-tauri/Cargo.toml --locked imaging::format_matrix
```

Before packaging, review both dependency audits. The Rust audit requires
`cargo-audit`. Install `cargo-about` once, then regenerate the two license
inventories from the final lockfiles and review the changes.

```sh
npm audit --omit=dev
cargo audit --file src-tauri/Cargo.lock
cargo install --locked --features cli cargo-about --version 0.9.1
npm run licenses:generate
```

## Version and package a build

[package.json](package.json) is the source of truth for `MAJOR.MINOR.PATCH`.
For a new version, choose **one** of `npm run release:patch`,
`npm run release:minor`, or `npm run release:major`. These commands synchronize
the version without tagging or publishing a release. After an intentional
manual edit, use `npm run version:sync`.

The [version check](scripts/version.mjs) compares the npm manifest and lockfile,
Tauri configuration, Cargo manifest, and Cargo lockfile. It runs before
frontend builds and Tauri commands without modifying those files.

For a standalone build on the current host, run the following command.

```sh
npm run tauri -- build --ci -- --locked
```

Packages appear under `src-tauri/target/release/bundle/`, or
`src-tauri/target/<target>/release/bundle/` for an explicit Rust target.
On macOS, Tauri signs the entire app bundle ad hoc by default. Verify a
local build with the following command.

```sh
npm run verify:macos -- --local src-tauri/target/release/bundle/macos/PixChisel.app
```

For distribution, configure Developer ID and notarization, then run the
check without `--local`. See the [release guide](docs/RELEASING.md) for
architecture-specific commands and installer checks.

## Software updates

The [update controller](src/features/updates/controller.ts) handles automatic
checks and **Help → Check for Updates…**. The [native updater](src-tauri/src/updates.rs)
records the last automatic attempt, including offline attempts, in the app
configuration directory. Manual checks bypass the 24-hour interval.

Rust fetches `latest.json` from GitHub Releases, restricts downloads to the
project's versioned release assets, and keeps the pending update in memory.
The UI approves a specific version. Installation requires exclusive access
to prevent concurrent image writes. The updater verifies the signed package
before installation. The macOS app restarts itself and the Windows installer
handles relaunch.

| Platform | First installation | Signed update |
| --- | --- | --- |
| macOS Intel and Apple silicon | Architecture-specific `.dmg` | Build each `.app.tar.gz` with [the updater configuration](src-tauri/tauri.updates.conf.json) and keep its adjacent `.sig`. |
| Windows x64 | NSIS `_x64-setup.exe` | Run **Build Windows installer** manually and sign the final EXE on the release machine after any platform signing. |

Keep the updater private key outside the repository and build artifacts.
Updater signatures are independent of Apple Developer ID signing, notarization,
and Windows code signing.

Follow the [staging instructions](docs/RELEASING.md#software-updates) for
package names and signatures. With the signed packages in place, run the
[manifest generator](src-tauri/examples/update_manifest.rs).

```sh
npm run updates:manifest -- /path/to/staging
```

The generator verifies each included package and its signed version before
writing `latest.json`. Check that the manifest lists `darwin-x86_64`,
`darwin-aarch64`, and `windows-x86_64` for a three-platform release.
The release guide also covers the separate macOS installation test in a
temporary bundle. Verify a real upgrade and relaunch on each supported target.

## Project references

- [Architecture](docs/ARCHITECTURE.md) · [Project rules](docs/PROJECT_RULES.md) · [Contributing](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md) · [Roadmap](docs/ROADMAP.md) · [Release guide](docs/RELEASING.md)
- [Security policy](SECURITY.md) · [Report a vulnerability privately](https://github.com/beljafc7/pixchisel/security/advisories/new)
- [Third-party notices](THIRD_PARTY_NOTICES.md) · [Rust licenses](THIRD_PARTY_LICENSES.html) · [npm licenses](THIRD_PARTY_NPM_LICENSES.html)

## License

PixChisel is free and open-source software licensed under the
[GNU General Public License v3.0 only](LICENSE). Distributed modified versions
must provide their corresponding source code under GPL v3.0.

The GPL does not grant permission to imply endorsement or use the PixChisel name
and logo for a modified product. See [TRADEMARKS.md](TRADEMARKS.md).
