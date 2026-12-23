<p align="center">
  <img src="assets/branding/pixchisel-logo.png" alt="PixChisel" width="720">
</p>

<p align="center">
  <strong>Convert. Compress. Resize. Locally.</strong>
</p>

<p align="center">
  A free desktop app for macOS and Windows. Work on a single image or a whole folder, even offline.
</p>

<p align="center">
  <strong><a href="https://github.com/beljafc7/pixchisel/releases">Download PixChisel</a></strong>
  · <a href="#supported-formats">Supported formats</a>
  · <a href="TECHNICAL_README.md">Developer guide</a>
</p>

## PixChisel 1.0.1

Turn iPhone photos into JPEGs, prepare WebP images for a website, or resize a
folder of artwork in one pass. PixChisel processes everything on your computer.
Your images stay private. No account is required.

Version 1.0.1 fixes a macOS packaging issue that could cause Apple silicon
Macs to report PixChisel 1.0.0 as damaged.
See the [release notes](https://github.com/beljafc7/pixchisel/releases/tag/v1.0.1).

![PixChisel 1.0.0 on macOS with all ten input formats queued for conversion to WebP using Create Copies](docs/images/pixchisel-convert.jpg)

## Install PixChisel

Choose the file for your computer under **Assets** on
[GitHub Releases](https://github.com/beljafc7/pixchisel/releases).

| Computer | Filename ending | Installation |
| --- | --- | --- |
| Mac with Apple silicon | `_aarch64.dmg` | Open the disk image and drag PixChisel to Applications. |
| Mac with Intel | `_x64.dmg` | Open the disk image and drag PixChisel to Applications. |
| Windows 10 or 11 on x64 | `_x64-setup.exe` | Run the installer and follow the prompts. |

If PixChisel 1.0.0 opens, choose **Help → Check for Updates…** and then
**Update and Restart**. If it won't open or you're using an older version,
download the 1.0.1 installer for your computer.

The macOS builds use ad hoc signatures and lack Apple Developer ID signing
and notarization. Gatekeeper may block downloaded copies. The Windows
installer lacks Authenticode signing and may trigger a SmartScreen warning.
PixChisel verifies signed in-app updates separately.

## Convert a folder to WebP

1. Choose **Convert**. Drag in files or use **Select Folder** to include subfolders.
2. Select **WebP** under **Format**. The same setting applies to every image in the queue.
3. Leave **Create Copies** selected. If the files come from different folders, choose one destination.
4. Click **Chisel** to start. The button shows the batch size, such as **Chisel 10 Images**.

For files from one folder, PixChisel puts copies in a **PixChisel Copies**
subfolder by default. It adds a number if a filename is already taken.
**Replace Originals** cannot be undone. Some files require copies to protect
the source, including SVGs and 16-bit PNGs.

## Compress images

Choose **Standard** to prioritize quality or **Maximum** to try for a smaller
file. Maximum can reduce colors in PNG, GIF, and opaque BMP images. Both
preserve the format and pixel dimensions.

PixChisel saves a compressed image only if it's smaller. In this example,
three files saved **196.1 KB** in total. The PNG and TIFF were marked
**Already optimized**, so PixChisel skipped them without writing extra copies.

![Standard compression results with three smaller copies and two already optimized files](docs/images/pixchisel-compress.jpg)

## Resize images

Choose **Width**, **Height**, or **Percentage** to set a target size while
keeping the original proportions. Use **Fit within** to set maximum dimensions
without enlarging smaller images.

With the **1000 × 800 px** limit below, the 1440 × 960 AVIF becomes
1000 × 667. The 900 × 600 SVG becomes a PNG at its original size.
Both Convert and Resize can produce larger files.

![Resize set to Fit within 1000 by 800 pixels with five files and the SVG to PNG copy notice](docs/images/pixchisel-resize.jpg)

## Supported formats

**Convert** accepts all ten formats below. Choose any of the first nine as
the output for the entire batch. **Compress** and **Resize** keep the original
format for raster images.

| Format | What to expect |
| --- | --- |
| JPEG / JPG | Transparent areas become white when converting to JPEG. |
| PNG | Standard compression is lossless. Use copies for 16-bit inputs. |
| WebP | Still images can include transparency. |
| BMP | Transparent images use 32-bit BMP. |
| HEIC / HEIF | Single HEVC photos, including iPhone photos. Exports use 8-bit HEIC. |
| AVIF | Single images with optional transparency. Output is 8-bit per channel. |
| TIFF / TIF | One page with lossless compression. Layers and color profiles are discarded. |
| GIF | One frame, up to 256 colors, and fully transparent or opaque pixels. |
| ICO | Compression keeps every icon size. Resize uses the largest entry. Icons fit within 256 × 256 px. |
| SVG (input only) | Convert static artwork to any raster format or resize it to a PNG copy. SVG compression is unavailable. |

Animated GIF, PNG, and WebP files are unsupported. Keep the originals if
metadata, HDR, or color profiles matter. See the
[format limits](docs/PRODUCT_SPEC.md#input-and-file-list) for details.

## Software updates

Starting with 1.0.0, PixChisel checks GitHub Releases automatically at most
once every 24 hours. Use **Help → Check for Updates…** to check at any time.
Update checks require internet access and send no images, filenames, or image
metadata.

When an update is available, choose **Update and Restart** to download,
verify, and install it. Restarting clears the queue. Choose **Remind Me Later**
if you still have work in progress.

## Project

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) ·
[Security](SECURITY.md) · [GPL v3.0 only](LICENSE) · [Trademarks](TRADEMARKS.md)
