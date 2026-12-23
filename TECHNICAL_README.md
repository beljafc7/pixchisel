# PixChisel Technical Documentation

This document contains development, validation, architecture, versioning, and
release information for PixChisel contributors.

## Project status

PixChisel 1.0.0 is in release preparation. It processes ten input formats
locally and offers nine raster outputs. Each package needs runtime and
installer QA on its target platform before publication.

JPEG, PNG, WebP, BMP, HEIC/HEIF, AVIF, single-page TIFF, static GIF, and ICO
support import, conversion, compression, and resize. Animated PNG and WebP
are rejected. 16-bit PNG requires Create Copies.
HEIC and AVIF exports are 8-bit.
TIFF supports 8-bit and 16-bit output with lossless Deflate compression.
GIF supports up to 256 colors and binary transparency. Animated GIFs are rejected.
ICO compression retains every size. Conversion to another format and resize
use the largest image. ICO exports fit within 256 × 256 pixels.
Static SVG is an input for Convert and Resize. It renders locally via resvg
at the requested size. Resize writes PNG copies and preserves the source SVG.
See the
[format roadmap](docs/ROADMAP.md#100-format-expansion).

## Technology

- Tauri 2 and Rust for native integration and image processing
- React and TypeScript for the interface and local state
- Vite for frontend development and production builds
- npm for JavaScript dependency management

## Prerequisites

Install the current prerequisites from the
[Tauri setup guide](https://v2.tauri.app/start/prerequisites/) for your operating
system, plus:

- Node.js with npm
- Rust with Cargo

## Development

Install dependencies and start the desktop application:

```sh
npm install
npm run tauri dev
```

Run only the browser-based interface during frontend work:

```sh
npm run dev
```

Create a production package for the current operating system:

```sh
npm run tauri build
```

## Validation

```sh
npm test
npm run build
npm run version:check
npm audit --omit=dev
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo test --manifest-path src-tauri/Cargo.toml --locked
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
cargo check --manifest-path src-tauri/Cargo.toml --locked
cargo audit --file src-tauri/Cargo.lock
```

## Versioning

PixChisel uses semantic versions in `MAJOR.MINOR.PATCH` form. `package.json` is
the canonical version source. Explicit synchronization also updates
`package-lock.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and
`src-tauri/Cargo.lock`. Use only the command for the intended increment.

```sh
npm run release:patch
npm run release:minor
npm run release:major
```

These commands update version metadata but deliberately create no Git tag or
GitHub Release. Use `npm run version:check` to verify alignment or
`npm run version:sync` after intentionally editing the canonical version.

## Dependency licenses

Release packages include the PixChisel license, trademark notice, third-party
notice, generated Rust and npm dependency license inventories, and notices for
vendored native libraries.

Install `cargo-about` and regenerate the version-specific inventories before a
release:

```sh
cargo install --locked --features cli cargo-about --version 0.9.1
npm run licenses:generate
```

## Privacy and security architecture

- Images are processed locally and never uploaded.
- The native updater contacts GitHub Releases for a public manifest and, on
  approval, a signed package. See [release signing](docs/RELEASING.md#software-updates).
- The application has no account, backend, cloud storage, analytics, or
  telemetry.
- Thumbnail sessions are cleaned automatically.
- The desktop webview uses a restrictive Content Security Policy.
- The asset protocol is limited to the application thumbnail cache.
- Native capabilities are restricted to required desktop operations.

Report suspected vulnerabilities privately through
[GitHub Security Advisories](https://github.com/beljafc7/pixchisel/security/advisories/new).

## Project documentation

- [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md)
- [Security policy](SECURITY.md)
- [Release guide](docs/RELEASING.md)
- [Project rules](docs/PROJECT_RULES.md)
- [Product specification](docs/PRODUCT_SPEC.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)
- [Rust dependency licenses](THIRD_PARTY_LICENSES.html)
- [npm dependency licenses](THIRD_PARTY_NPM_LICENSES.html)

## License

PixChisel is free and open-source software licensed under the
[GNU General Public License v3.0 only](LICENSE). Distributed modified versions
must provide their corresponding source code under GPL v3.0.

The GPL does not grant permission to imply endorsement or use the PixChisel name
and logo for a modified product. See [TRADEMARKS.md](TRADEMARKS.md).
