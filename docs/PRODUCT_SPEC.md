# Product Specification

## Product summary

PixChisel is a free desktop utility that converts, compresses, and resizes image
files without sending them off-device. It serves people who want a quick,
trustworthy alternative to online image tools.

## Positioning

**Convert. Compress. Resize. Locally.**

The experience should be fast and linear: drop images, adjust options, process,
and finish. “Chisel” may be used as the primary action and in completion copy,
such as “Chisel 24 Images” and “Chiseled — 82% smaller.”

## Goals

- Make common image preparation tasks easy for non-specialists.
- Process multiple images efficiently in one operation.
- Make local-only behavior obvious and credible.
- Deliver a consistent macOS and Windows experience.
- Preserve a small, focused product surface.

## Non-goals

- Accounts, syncing, collaboration, or cloud storage
- Browser or server-based processing
- Professional image editing
- Automated asset pipelines or watched folders in V1
- Supporting every image format in V1

## V1 workflow

1. The user chooses Compress, Convert, or Resize.
2. The user adds supported images with drag and drop or a file picker.
3. PixChisel shows only settings relevant to that workflow, plus shared output controls.
4. The user starts the batch with a clearly labelled Chisel action.
5. PixChisel reports real per-image pipeline stages and allows cancellation.
6. PixChisel displays workflow-specific results and makes the output location easy to open.

Changing action is session-only and requires confirmation when it would clear a
loaded queue. All workflows adapt into the same native `BatchSettings` engine.

## Functional requirements

### Input and file list

- Accept multiple image files through drag and drop and a native file picker.
- Accept folders through drag and drop or a native directory picker, recursively
  discovering JPEG, PNG, WebP, BMP, HEIC/HEIF, AVIF, TIFF, GIF, ICO, and SVG candidates before content inspection.
- Recognize supported inputs and report unsupported or unreadable files clearly.
- Show thumbnail, filename, pixel dimensions, format, and file size.
- Allow files to be removed before processing.
- Prevent repeated native paths in the queue while allowing identical filenames
  from different directories.
- Preserve valid imports when another selected file is unsupported or corrupt,
  and show that failure on the affected queue row.
- Show a small, aspect-preserving thumbnail for each valid import after its
  metadata row appears. Thumbnail failure must not invalidate the imported image.
- Apply available orientation metadata to thumbnails, preserve transparency, and
  never crop or upscale thumbnail content.

PixChisel 1.0.0 accepts JPEG/JPG, PNG, WebP, BMP, HEIC/HEIF, AVIF, TIFF, static GIF, ICO, and static SVG input. PixChisel
checks file content before accepting an image, including files with a different
extension. Animated PNG and WebP are rejected during inspection and processing.
16-bit PNG requires Create Copies because encoding can reduce channel depth.

HEIC/HEIF support covers individual HEVC still photos, including tiled iPhone
photos. AVIF support covers individual AV1 still images, including transparency.
Collections and sequences are unsupported. Both formats have a 128 MiB input
limit. Input and output are limited to 64 million pixels and 32,768
pixels per side. Processing exports the main image at 8 bits per channel.
HDR, extra images such as depth maps, and wide-gamut profiles are not preserved.
When PixChisel detects high bit depth, HDR, or auxiliary data beyond alpha,
the batch requires Create Copies to protect the originals.

Single-page TIFF accepts `.tif` and `.tiff`. It supports 8-bit and 16-bit
grayscale, RGB, RGBA, and supported CMYK images, plus bilevel scans. The reader
rejects multiple pages and subimages. TIFF input and output are limited to
64 million pixels and 32,768 pixels per side. Create Copies is required for
16-bit or CMYK originals, associated alpha, embedded ICC profiles, and detected
Photoshop layer data. Output does not retain layers or color profiles.

GIF import accepts one frame, including interlaced images. Animated GIFs are
rejected during import and before writing. GIF input and output are limited to
64 million pixels and 32,768 pixels per side.

ICO accepts static PNG and Windows bitmap entries up to 256 pixels per side.
The file and the combined entry data are each limited to 32 MiB, with up to
64 entries. The preview shows the image with the largest pixel area. A higher
declared bit depth breaks ties. Multi-image icons require Create Copies.

SVG input is available in Convert and Resize. A static UTF-8 document can
contain paths, gradients, internal references, and text using installed fonts.
Text appearance depends on local font availability. Scripts, event handlers,
SMIL animations, document type declarations, embedded images, and linked
resources are unsupported. The file limit is 8 MiB. Intrinsic and rendered
sizes are limited to 16,384 pixels per side and 16,777,216 pixels in total.
SVG always requires Create Copies. The app never writes vector output.

Folder discovery is deterministic, does not follow directory symlinks, and
ignores dot-hidden entries. Unsupported files found inside folders are silently
omitted; explicitly supplied unsupported files retain actionable errors.
Overlapping folders and direct-file duplicates resolve to one path-based item.

### Convert

Convert offers JPEG, PNG, WebP, BMP, HEIC, AVIF, TIFF, static GIF, and ICO targets.
SVG exports render directly at the drawing size or the fitted ICO size.
Dimensions stay unchanged except when fitting a large image into ICO. JPEG
uses internal quality 92, PNG is lossless, and WebP uses the benchmarked internal
quality 75. The WebP value reduced a representative seventeen-image batch from
29.35 MB at quality 92 to 11.13 MB while remaining visually comparable to the
10.03 MB reference output. Numeric quality remains an internal implementation
detail. Transparent pixels converted to JPEG use a white background.
BMP exports use 24-bit RGB for opaque images and 32-bit BMP V4 for transparency.
HEIC and AVIF use lossy 8-bit encoding at internal quality 75.
ICO writes a 32-bit RGBA PNG inside an icon container. Larger images fit
within 256 × 256 pixels without cropping or stretching. Smaller images retain
their dimensions. Conversions that reduce resolution require Create Copies.
ICO-to-ICO conversion retains all entries. Conversion to another format
exports only the largest entry.

GIF writes one frame using up to 256 palette entries. Alpha values below 128
become transparent. Other pixels become opaque. Conversion and resize reduce
colors when the result exceeds the palette limit.

TIFF writes a single page with lossless Deflate compression. It retains
supported 8-bit and 16-bit sample depths. CMYK converts to RGB, bilevel scans
expand to 8-bit grayscale, and associated alpha converts to straight alpha.
Conversion from 16-bit TIFF to other formats uses the existing 8-bit encoders.

Transformation settings are batch-level and session-only. The Phase 1.4 defaults
are keep original format, quality 82, no resize, no upscaling, and metadata
preservation. Settings are intentionally not persisted between launches.

### Compress

SVG compression is unavailable. SVGs found in a dropped or scanned batch
show a per-file message directing users to Convert or Resize. Other supported
files in the same batch remain available.

Compress preserves source format and offers Standard and Maximum. Standard uses
internal quality 82 for JPEG/WebP and lossless PNG optimization. Maximum uses
internal quality 45 for JPEG/WebP and reduces PNGs to an RGBA-aware indexed
palette of at most 256 colors. Maximum preserves dimensions and transparency
support but may alter colors and alpha levels. A Phase 2.7 JPEG benchmark
retained quality 45 for Maximum: lowering it further gave limited savings on
smooth and graphic material while quality metrics and sharp-detail inspection
continued to deteriorate. JPEG output uses the pure-Rust `jpeg-encoder` with
4:4:4 sampling, progressive scans, and optimized Huffman tables after it measured
about 3–23% smaller than the prior image-rs encoder at comparable PSNR on the
generated benchmark corpus. Keep-original means original format, not original
bytes.

For opaque BMP images, Standard uses an exact palette of up to 256 colors
when indexing saves space. Maximum can reduce the color count to 256.
Both presets keep transparent bitmaps in 32-bit BMP V4.

HEIC and AVIF use internal quality 60 for Standard and 45 for Maximum.

Standard GIF compression removes unused palette entries and keeps exact colors
when they fit in 256 entries. Maximum also tries a 128-entry palette when
available colors exceed 128 and uses it only if it saves additional space.

Both ICO presets preserve every icon size, entry order, and decoded RGBA
pixels. Maximum tries additional lossless PNG optimization for each entry
and keeps the smaller result.

Both TIFF presets use lossless compression. Maximum tries two additional
Deflate settings and keeps the smallest result, including the Standard candidate.
TIFF-to-TIFF processing preserves supported horizontal and vertical print density.

Compress has a native never-grow guarantee for all supported formats. PixChisel
encodes and optimizes in memory first. If the candidate is not strictly smaller
than the source, it does not create or replace a file and reports Already
Optimized. Convert and Resize may legitimately produce larger output and are not
subject to this rule.

### Resize

SVG resize renders the vector at the target size and saves a transparent PNG
copy. Raster inputs keep their original format.

ICO resize exports a single size from the largest image. If the requested
result exceeds 256 pixels on either side, PixChisel asks for smaller dimensions.

- Resize to a target width or target height.
- Fit within a maximum width and maximum height.
- Resize by percentage.
- Always preserve aspect ratio in V1.
- Never produce zero or invalid dimensions.
- Width, height, and percentage modes honor the requested dimensions even when
  that enlarges the source. Fit within behaves as a maximum boundary and never
  enlarges an image that already fits.
- Preserve raster input format and use internal quality 92 for JPEG and WebP and 75
  for HEIC and AVIF. PNG remains lossless.
- Dimension values accept whole numbers from 1 through 32,768 pixels. Percentage
  accepts whole numbers from 1 through 1,000. These conservative UI limits keep
  future native requests bounded; Rust must validate them again before processing.
- Aspect-derived dimensions use half-up rounding and never become smaller than
  one pixel. WebP output has a codec-specific maximum of 16,383 pixels per axis.

### Transformation behavior

- Orientation is applied before resize calculations and pixel resampling.
- Keep original means re-encoding to the detected source format. The current
  metadata-removal policy prevents an unchanged-byte copy optimization.
- JPEG output composites transparent pixels onto white.
- PNG output preserves pixel alpha.
- Source files remain untouched during transformation.

The current re-encode pipeline does not preserve source EXIF, ICC, XMP, or PNG
textual metadata. Resize preserves JPEG, PNG, BMP, and TIFF physical-resolution metadata so
changing pixel dimensions does not silently change the source DPI. Other
transferable metadata remains removed rather than being exposed as a preservation
control the encoder pipeline cannot honor.

### Batch processing

- Apply configured options to all files in the batch.
- Display stage progress for every file and a compact batch total.
- Allow cancellation and clearly distinguish completed, cancelled, skipped, and
  failed files.
- Continue past an individual failure where safe.
- Run at most two transformations concurrently while preserving queue order in
  the interface.
- Track ready, processing, written, skipped, failed, and cancelled states
  separately from import errors.
- Cancellation stops starting files and signals active native transformations.
  Active work stops at the next safe checkpoint; WebP encoding can stop through
  libwebp's progress hook. Cancelled work never finalizes an output, and queued
  files become cancelled.
- Cancellation updates every unfinished queue row immediately. If a codec cannot
  interrupt an operation already in progress, the interface reports that safe
  cleanup is finishing instead of leaving one row indefinitely in a cancelling
  state; processing controls unlock after that native work exits without saving.
- Lock queue mutation, import, output, and transformation controls while a batch
  is active.
- Allow failed and cancelled items to be retried without reprocessing written or
  skipped items.

Per-image milestones are Preparing 5%, Decoding 20%, Optimizing 45%, Encoding
70%, Saving 90%, and Completed 100%. They are real pipeline boundaries, not ETA
or time estimates. Skipped files never report false completion, and work not
started after cancellation becomes Cancelled.

### Output

- Expose two save modes: Create Copies and Replace Originals.
- Create Copies leaves every source untouched. When all ready images share one
  parent directory, it defaults to a `PixChisel Copies` subfolder there and
  allows an optional destination override. Mixed-directory batches require one
  explicitly selected folder so all copies stay together. Re-selecting Create
  Copies clears the override and returns to the automatic default when one is
  available. Copies use the first available numbered filename when needed.
- Replace Originals requires no output folder. Every item uses its own source
  directory, including mixed-directory and recursively imported batches.
- Display a concise warning that replacing originals cannot be undone.
- Remove transferable image metadata from transformed output in the current V1
  pipeline and communicate that behavior directly. Resize retains supported
  JPEG, PNG, BMP, and TIFF physical-resolution values.
- Avoid partially written final files by writing safely and finalizing only after
  successful encoding.
- Retain the selected directory and save mode only for the current session.
- Default to Create Copies.
- Verify a selected copy destination, or the parent of an automatic destination,
  before starting a Create Copies batch.
- Create the automatic subfolder only when a transformed output will be written.
- Offer an Open Output Folder action after the resolved destination exists.

Copy filenames retain the source stem. JPEG normalizes to `.jpg`, PNG to `.png`,
WebP to `.webp`, BMP to `.bmp`, HEIC/HEIF to `.heic`, AVIF to `.avif`, TIFF to `.tiff`, GIF to `.gif`, and ICO to `.ico`.
Keep-original uses the detected source format. Create Copies
tries the original stem first, then a numbered sibling such as `photo (1).webp`
if a file already exists or another worker claims the name. Recursive
folder discovery skips PixChisel's generated `PixChisel Copies` directories so
later imports do not pull generated outputs back into the source queue.

Replace Originals never encodes directly over an existing destination. The complete
encoded output is first written to a temporary file in the destination directory
and safely finalized. If source and destination resolve to the same filename,
the source remains intact until the replacement is complete and ready.

Convert plus Replace Originals writes the converted extension beside the source
and removes the source only after the new file has been finalized. If that target
already belongs to another file, the item fails with a conflict; PixChisel does
not overwrite it or invent a numbered replacement. Compress and Resize preserve
the detected format and replace the exact source path.

### Results

Show:

- original total size;
- final total size;
- absolute amount saved; and
- percentage saved.

The summary must handle outputs larger than inputs without misleading language.
Only written files contribute to byte totals. Skipped, failed, and cancelled
counts remain visible independently. A zero-byte original total must never cause
division by zero.

Results describe one configuration snapshot. Changing any transformation or
output setting clears the previous row results and summary. Removing an item
removes its result from the summary. Clear All removes queue-specific results,
errors, and thumbnail references while retaining session settings and the output
folder.

## Privacy and offline requirements

- No image or image-derived data leaves the device.
- Image features work without an internet connection after installation.
- Starting in 1.0.0, packaged builds may check GitHub Releases at launch
  and while open, at most once per 24 hours automatically. Help → Check for
  Updates… bypasses that limit. Background failures are silent. Manual
  checks show the result and let the user retry.
- A newer version offers Update and Restart or Remind Me Later. Defer
  automatic prompts during import and processing. Disable installation while
  work is active. Show progress and verify the signed version before installing.
  Restart clears the queue. No images or file data are sent.
- No account or identity is required.
- No telemetry, analytics, crash upload, advertising, or tracking is enabled by
  default.
- Dependencies must not introduce hidden network behavior.

## Licensing model

PixChisel is free and open-source software under GNU GPL v3.0 only. People and
businesses may use, study, modify, and redistribute it under those terms,
including for commercial work. Anyone distributing a modified build must make
its corresponding source available under GPL v3.0.

Official installers are published through official PixChisel sources with the
corresponding source code, GPL license, and required third-party notices. GPL
does not grant permission to imply endorsement or use PixChisel branding for a
modified product.

## Experience requirements

- Use one primary workspace rather than dashboard navigation.
- Keep advanced choices secondary to the main flow.
- Provide keyboard-accessible controls, visible focus, semantic status updates,
  and sufficient contrast.
- Use native dialogs for file and directory selection.
- Follow the operating system's light/dark preference where practical.

## Deferred features

JPEG XL, crop, watermark, metadata inspector, presets,
watch folders, detail-enhancing upscaling, and image
comparison tools are explicitly outside V1.

## V1 success criteria

- A user can process a mixed multi-file batch without network access.
- Output follows the selected format, quality, resize, metadata, and save settings.
- Progress, cancellation, errors, and results remain understandable throughout.
- Originals remain safe when creating copies and until replace-original output
  has been fully transformed, written, synchronized, and finalized.
- Packaged builds run on supported macOS and Windows versions.

## Alpha readiness

PixChisel Alpha is ready when the macOS end-to-end workflow has been manually
verified, no known data-loss defect remains, automated tests and packaged builds
pass, branding and version metadata are correct, output safety is validated, and
major workflow blockers are closed. Windows must either pass its platform QA
checklist or be explicitly labelled not yet tested for that alpha.
