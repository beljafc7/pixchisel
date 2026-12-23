# Release Guide

This guide covers manual builds, package validation, and publication on GitHub.

## 1. Prepare the release

Confirm that the intended version is aligned across npm, Cargo, and Tauri:

```sh
npm run version:check
```

Install dependencies from the lockfile:

```sh
npm ci
```

Install the license inventory generator when it is not already available:

```sh
cargo install --locked --features cli cargo-about --version 0.9.1
```

Regenerate the production dependency license inventories:

```sh
npm run licenses:generate
```

Review changes to both generated inventory files before packaging.

## 2. Validate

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

Review dependency advisories, including warnings, against each target.
Resolve vulnerabilities and rerun the checks after any dependency changes.
Regenerate both inventories from the final lockfiles before packaging.

The native `imaging::format_matrix` tests exercise ten inputs, nine raster
outputs, both compression presets on nine formats, and four resize modes
on all ten inputs. Run these tests in isolation when investigating a failure.

```sh
cargo test --manifest-path src-tauri/Cargo.toml --locked imaging::format_matrix
```

## 3. Build the platform package

On macOS, install both Rust targets. By default, Tauri uses the ad hoc
identity (`-`) to seal the executable and resources together before packaging.
This supports local testing. Gatekeeper may still block downloaded copies.

For public builds, set `APPLE_SIGNING_IDENTITY` to the full Developer ID
Application identity in the release Mac's keychain. This overrides the local
default. Configure [Tauri's notarization credentials](https://v2.tauri.app/distribute/sign/macos/)
in the build environment before running either the standalone or updater
commands. Keep credentials out of the repository. Check the build log for
the expected identity and successful notarization.

Build each architecture separately.

```sh
npm run tauri -- build --ci --target x86_64-apple-darwin --bundles app,dmg -- --locked
npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg -- --locked
```

On Windows x64, run the manual Build Windows installer workflow for the
release revision or build NSIS locally.

```sh
npm run tauri -- build --ci --bundles nsis -- --locked
```

Tauri writes packages below `src-tauri/target/<target>/release/bundle/`.
Without an explicit target the path is `src-tauri/target/release/bundle/`.

### Verify macOS bundles

For local QA, verify each bundle's signature, identifier, version, and
packaged license files against the release checkout.

```sh
npm run verify:macos -- --local src-tauri/target/x86_64-apple-darwin/release/bundle/macos/PixChisel.app
npm run verify:macos -- --local src-tauri/target/aarch64-apple-darwin/release/bundle/macos/PixChisel.app
```

For distribution, mount each final DMG and extract each updater archive into
a fresh directory. Run the following check on each contained app before
staging. It also requires Gatekeeper acceptance and a valid stapled ticket.

```sh
npm run verify:macos -- /path/to/PixChisel.app
```

If a check fails, correct the build and regenerate the packages. Editing or
re-signing the app after packaging invalidates the verification results.

## Software updates

The standard build commands above produce standalone installers. To also
create updater archives, add `--config src-tauri/tauri.updates.conf.json`
before the Cargo argument separator. For example, run the following from
the repository root on the release Mac with the protected signing key.

```sh
export TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/pixchisel/updater.key"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
npm run tauri -- build --ci --target x86_64-apple-darwin --config src-tauri/tauri.updates.conf.json --bundles app,dmg -- --locked
npm run tauri -- build --ci --target aarch64-apple-darwin --config src-tauri/tauri.updates.conf.json --bundles app,dmg -- --locked
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD
```

Keep the private key outside the repository with access restricted to its
owner. Back it up securely. Existing installations trust its matching
public key in `tauri.conf.json`. Never include the private key in a package,
log, issue, or published asset. Updater signatures are independent of
Developer ID, macOS notarization, and Windows code signing.

1. Create a fresh staging directory. Copy each validated macOS
   `bundle/macos/PixChisel.app.tar.gz` and its adjacent `.sig` there. Rename
   both files using the architecture-specific base names below. Include the
   DMGs separately for first installs. Never use a DMG as an update archive.
2. For Windows, retrieve the final x64 NSIS installer from the manual build.
   Sign the final EXE on the release machine after any platform signing.
   The Windows runner does not need the private updater key.

   ```sh
   npm run tauri -- signer sign --private-key-path "$HOME/.tauri/pixchisel/updater.key" --password '' --app-version 1.0.1 /path/to/staging/PixChisel_1.0.1_x64-setup.exe
   ```

3. Use the release version in every filename. Each package needs a sibling
   with the same name followed by `.sig`.

   | Target | Package example |
   | --- | --- |
   | darwin-x86_64 | PixChisel_1.0.1_x64.app.tar.gz |
   | darwin-aarch64 | PixChisel_1.0.1_aarch64.app.tar.gz |
   | windows-x86_64 | PixChisel_1.0.1_x64-setup.exe |

4. Run `npm run updates:manifest -- /path/to/staging`. This checks the
   signature and signed version of each included package with the app's
   public key before writing `latest.json`. Stop if validation fails.
   Confirm every intended platform is present. Missing platforms cannot update.
   On the release Mac, test installation into a temporary application bundle.
   This test also checks that a changed version or damaged package is rejected.
   The staging directory must contain the package for the host architecture.

   ```sh
   cargo test --manifest-path src-tauri/Cargo.toml --locked --example update_manifest
   PIXCHISEL_UPDATE_DIR=/path/to/staging cargo test --manifest-path src-tauri/Cargo.toml --locked --example update_manifest -- --ignored
   ```

5. Upload the manifest and matching files to the same stable GitHub release
   under the lowercase `vMAJOR.MINOR.PATCH` tag. Confirm that
   `https://github.com/beljafc7/pixchisel/releases/latest/download/latest.json`
   resolves publicly. Before the first manifest is live, manual checks can
   report that updates are unavailable.
6. Verify a real upgrade from the previous updater-enabled version on each
   supported platform. Confirm automatic checks, manual checks, offline
   behavior, deferral during processing, signature rejection, and relaunch.
   Versions before 1.0.0 need a manual installation.

## 4. Validate each package on its target platform

- Verify the installer integrity, architecture, and displayed version.
  Check all seven bundled license and notice files against the release sources.
  Record SHA-256 checksums for the final artifacts after any signing.
- Install on a clean system and launch the installed application. Check the
  header, native dialogs, drag and drop, previews, and recursive folder imports.
- Process JPEG, PNG, WebP, BMP, HEIC/HEIF, AVIF, single-page TIFF, static GIF,
  ICO, and static SVG. Check conversion targets, transparency, orientation,
  output dimensions, and independent decoding using representative files.
- Check both compression modes and confirm equal or larger results are skipped.
  Verify multi-size ICO preservation, SVG compression handling, and SVG resize
  to PNG. Check that animation, multi-page TIFF, and unsafe replacements fail
  without modifying the source.
- Use disposable files to test Create Copies, Replace Originals, colliding
  filenames, mixed-source output selection, cancellation, and opening results.
- Confirm signing and notarization status. Record any warnings seen on install.
  Test uninstall on Windows. Hold each package until its platform QA passes.

## 5. Publish on GitHub

1. Date the matching changelog entry. Commit the release metadata, changelog, generated license inventories, and
   application changes.
2. Create an annotated version tag using the `vMAJOR.MINOR.PATCH` convention.
3. Create a GitHub Release from that tag.
4. Copy the matching section from `CHANGELOG.md` into the release notes.
5. Upload only the packages validated for that release.
6. Label unsigned or unnotarized preview artifacts clearly.
7. Confirm that GitHub provides the source archive for the exact release tag.
8. Download the published artifact once and perform a final clean-install test.
