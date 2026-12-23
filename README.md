<p align="center">
  <img src="assets/branding/pixchisel-logo.png" alt="PixChisel" width="720">
</p>

<p align="center">
  <strong>Convert. Compress. Resize. Locally.</strong>
</p>

<p align="center">
  A free, private desktop app for working with images without uploading them.
</p>

<p align="center">
  <strong><a href="https://github.com/beljafc7/pixchisel/releases">Download PixChisel</a></strong>
</p>

## What's in PixChisel 1.0.0

Version 1.0.0 is in preparation. Check the release notes for the features
available in each published build.

| Image format | Convert to | Compress | Resize |
| --- | --- | --- | --- |
| JPEG, PNG, WebP, BMP | Any of the nine raster formats | Standard or Maximum | Same format |
| HEIC/HEIF, AVIF | Any raster format | Standard or Maximum | Same format |
| Single-page TIFF, static GIF, ICO | Any raster format | Standard or Maximum | Same format |
| Static SVG | Any raster format | Unsupported | PNG copy |

- Import individual files or entire folders, including subfolders.
- Choose width, height, percentage, or a bounding box when resizing.
- Keep originals with Create Copies. Replace Originals is available for eligible files.
- Compress saves a file only when the result is smaller. Processing stays on your computer.

PixChisel processes still images. HEIC and AVIF exports use 8 bits per channel.
GIF supports up to 256 colors. ICO output fits within 256 × 256 pixels.
Compress keeps all icon sizes. Resize uses the largest icon.
See the [format details](docs/PRODUCT_SPEC.md) for limitations.

## See PixChisel in action

![PixChisel compressing a local image batch](docs/images/pixchisel-compress.png)

## Software updates

Starting with 1.0.0, PixChisel checks GitHub Releases automatically at most
once every 24 hours. Use **Help → Check for Updates…** to check at any time.
Choose **Update and Restart** to download, verify, and install the new version.
**Remind Me Later** leaves the current version in place.

Checking for updates needs internet access. Image processing works offline.
Update requests contain no images, filenames, or image metadata. Restarting
clears the queue. Finish any work you want to keep before updating.

Install 1.0.0 manually if you have an earlier version. On macOS, move
PixChisel to Applications before using the updater.

## Download

Choose a package from [GitHub Releases](https://github.com/beljafc7/pixchisel/releases)
that matches your computer.

| System | Filename ending |
| --- | --- |
| macOS on Apple Silicon | `_aarch64.dmg` |
| macOS on Intel | `_x64.dmg` |
| Windows 10/11 on x64 | `_x64-setup.exe` |

Check the release notes for signing and notarization status. Preview builds
may trigger warnings from macOS Gatekeeper or Windows SmartScreen.

Developer and contributor information is available in the
[Technical README](TECHNICAL_README.md).
