# Changelog

All notable changes to PixChisel are documented in this file.

## [1.0.1] - 2026-12-23

### Fixed

- Sign the complete macOS app bundle before creating disk images and update
  archives. This fixes the missing resource seal in the 1.0.0 Apple silicon
  build. The macOS packages use ad hoc signing and may still be blocked by
  Gatekeeper.

## [1.0.0] - 2026-12-23

### Added

- Check GitHub Releases automatically once a day or use **Help → Check for
  Updates…**. Choose **Update and Restart** to install a signed update when
  the app is idle. Processing images still works offline.
- Import, preview, convert, compress, and resize BMP, HEIC/HEIF stills,
  AVIF stills, single-page TIFF, static GIF, and ICO images.
- Import static SVG, convert it to any of nine raster formats, or resize it
  directly to a PNG copy. SVG compression and vector output are unsupported.
- Preserve all icon sizes during ICO compression and ICO-to-ICO conversion.

### Changed

- Reject animated PNG and WebP during import and processing to avoid losing
  animation frames. Animated GIF and multi-page TIFF remain unsupported.
- Require Create Copies for 16-bit PNG inputs to protect the original bit depth.
- Check npm and Cargo lockfile versions before building. Refresh Rust dependencies
  and the bundled license inventory.

### Fixed

- Show the shared folder prompt only when imported images need a common destination.
- Give concurrent copies with matching output names distinct numbered filenames.

## [0.5.0] - 2026-09-30

### Added

- Local JPEG, PNG, and WebP conversion.
- Standard and Maximum image compression modes.
- Resize by width, height, percentage, or bounding box.
- Batch image and folder import with native thumbnails.
- Create Copies and Replace Originals output workflows.
- Shared output selection for batches from multiple source folders.
- Progress, cancellation, per-file results, and output-folder access.
- Automatic cleanup of temporary thumbnail sessions.
- GPL-3.0-only source distribution and trademark guidance.

### Changed

- Resize now preserves JPEG and PNG physical resolution metadata.
- Width, height, and percentage resize modes allow intentional upscaling.
- The initial application window is 1400 × 1100 pixels.
- Output destination controls and explanations were simplified.

### Security

- Added a restrictive desktop Content Security Policy.
- Restricted the asset protocol to the application thumbnail cache.

[1.0.0]: https://github.com/beljafc7/pixchisel/releases/tag/v1.0.0
[0.5.0]: https://github.com/beljafc7/pixchisel/releases/tag/V0.5.0
