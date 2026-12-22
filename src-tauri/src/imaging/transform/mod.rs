mod bmp;
mod encode;
mod resize;
mod resolution;
pub mod settings;

use std::{fs::File, path::Path};

pub use super::inspect::SupportedImageFormat;
use super::inspect::{ImageSource, InspectImageErrorCode};
use image::imageops::FilterType;
use serde::Serialize;

#[cfg(test)]
use encode::encode_image;
use encode::encode_image_with_resolution;
pub(super) use encode::encode_lossless_png;
use resize::{calculate_target, Dimensions, ResizeError};
use resolution::read_physical_resolution;
pub use settings::{
    BatchSettings, OutputFormat, ResizeMode, ResizeSettings, ValidationError, ValidationErrorCode,
};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MetadataDisposition {
    Removed,
    DiscardedUnsupported,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TransformationMetadata {
    pub input_format: SupportedImageFormat,
    pub output_format: OutputFormat,
    pub original_width: u32,
    pub original_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub encoded_size_bytes: u64,
    pub metadata_disposition: MetadataDisposition,
}

#[derive(Debug)]
pub struct EncodedTransformation {
    pub bytes: Vec<u8>,
    pub metadata: TransformationMetadata,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProcessingStage {
    Preparing,
    Decoding,
    Optimizing,
    Encoding,
    Saving,
    Completed,
}

impl ProcessingStage {
    pub const fn percent(self) -> u8 {
        match self {
            Self::Preparing => 5,
            Self::Decoding => 20,
            Self::Optimizing => 45,
            Self::Encoding => 70,
            Self::Saving => 90,
            Self::Completed => 100,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TransformError {
    Cancelled,
    InvalidSettings(Vec<settings::ValidationError>),
    FileNotFound,
    PermissionDenied,
    UnsupportedInputFormat,
    UnsupportedOutputFormat,
    DecodeFailed,
    InvalidSourceDimensions,
    DimensionLimitExceeded,
    ArithmeticOverflow,
    WebpDimensionLimitExceeded,
    HeifSizeLimit,
    HeicDecodeFailed,
    AvifDecodeFailed,
    TiffDecodeFailed,
    TiffSizeLimit,
    GifSizeLimit,
    IcoSizeLimit,
    SvgSizeLimit,
    SvgCompression,
    RequiresCopy,
    EncodeFailed,
}

pub fn transform_image(
    path: &Path,
    settings: &BatchSettings,
) -> Result<EncodedTransformation, TransformError> {
    transform_image_with_progress(path, settings, |_| {})
}

pub fn transform_image_with_progress(
    path: &Path,
    settings: &BatchSettings,
    on_stage: impl FnMut(ProcessingStage),
) -> Result<EncodedTransformation, TransformError> {
    transform_image_with_progress_and_cancellation(path, settings, false, on_stage, || false)
}

pub fn transform_image_with_progress_and_cancellation(
    path: &Path,
    settings: &BatchSettings,
    replace_original: bool,
    mut on_stage: impl FnMut(ProcessingStage),
    should_cancel: impl Fn() -> bool,
) -> Result<EncodedTransformation, TransformError> {
    settings
        .validate()
        .map_err(TransformError::InvalidSettings)?;

    if should_cancel() {
        return Err(TransformError::Cancelled);
    }

    on_stage(ProcessingStage::Decoding);
    let source = read_source(path)?;
    if replace_original && source.requires_copy() {
        return Err(TransformError::RequiresCopy);
    }
    let input_format = source.format();
    // TIFF stores rational densities. Keep them exact, including during compression.
    let tiff_density = match &source {
        ImageSource::Tiff(page) => page.density.clone(),
        _ => None,
    };
    let physical_resolution = if settings.resize.mode == ResizeMode::None {
        None
    } else {
        output_for_source(input_format).and_then(|format| read_physical_resolution(path, format))
    };
    let output_format = match settings.output_format {
        OutputFormat::Original if input_format == SupportedImageFormat::Svg => {
            if settings.resize.mode == ResizeMode::None {
                return Err(TransformError::SvgCompression);
            }
            OutputFormat::Png
        }
        OutputFormat::Original => {
            output_for_source(input_format).ok_or(TransformError::UnsupportedOutputFormat)?
        }
        selected => selected,
    };
    let target_for =
        |original| target_dimensions(original, settings, output_format, replace_original);
    if should_cancel() {
        return Err(TransformError::Cancelled);
    }
    let mut icon_set = None;
    let (original, image) = match source {
        ImageSource::Svg(drawing) => {
            let (width, height) = drawing.dimensions;
            let original = Dimensions { width, height };
            let target = target_for(original)?;
            on_stage(ProcessingStage::Optimizing);
            (original, drawing.render(target.width, target.height)?)
        }
        raster => {
            // Keep every size in order for ICO-to-ICO writes without resizing.
            let mut image = match raster {
                ImageSource::Ico(icon)
                    if output_format == OutputFormat::Ico
                        && settings.resize.mode == ResizeMode::None
                        && icon.images.len() > 1 =>
                {
                    let primary = icon.primary().clone();
                    icon_set = Some(icon);
                    primary
                }
                source => source.decode()?,
            };
            if should_cancel() {
                return Err(TransformError::Cancelled);
            }
            on_stage(ProcessingStage::Optimizing);
            let original = Dimensions {
                width: image.width(),
                height: image.height(),
            };
            let target = target_for(original)?;
            if target != original {
                image = image.resize_exact(target.width, target.height, FilterType::Lanczos3);
            }
            (original, image)
        }
    };
    if should_cancel() {
        return Err(TransformError::Cancelled);
    }

    let quality = if matches!(output_format, OutputFormat::Heic | OutputFormat::Avif)
        && settings.output_format == OutputFormat::Original
    {
        // HEVC and AV1 use different quality scales than JPEG and WebP.
        match (settings.resize.mode, settings.quality) {
            (ResizeMode::None, 82) => 60,
            (ResizeMode::None, value @ 1..=100) => value as u8,
            (ResizeMode::None, _) => return Err(TransformError::EncodeFailed),
            _ => 75,
        }
    } else if matches!(
        output_format,
        OutputFormat::Bmp | OutputFormat::Tiff | OutputFormat::Gif | OutputFormat::Ico
    ) && (settings.output_format != OutputFormat::Original
        || settings.resize.mode != ResizeMode::None)
    {
        // Only Compress uses the Maximum preset for these formats.
        92
    } else {
        u8::try_from(settings.quality).map_err(|_| TransformError::EncodeFailed)?
    };
    on_stage(ProcessingStage::Encoding);
    let bytes = if let Some(icon) = icon_set {
        super::ico::encode(&icon.images, quality == 45, &should_cancel)?
    } else {
        encode_image_with_resolution(
            &image,
            output_format,
            quality,
            physical_resolution,
            tiff_density.as_ref(),
            &should_cancel,
        )?
    };
    if should_cancel() {
        return Err(TransformError::Cancelled);
    }
    let metadata = TransformationMetadata {
        input_format,
        output_format,
        original_width: original.width,
        original_height: original.height,
        output_width: image.width(),
        output_height: image.height(),
        encoded_size_bytes: bytes.len() as u64,
        metadata_disposition: if settings.remove_metadata {
            MetadataDisposition::Removed
        } else {
            MetadataDisposition::DiscardedUnsupported
        },
    };

    Ok(EncodedTransformation { bytes, metadata })
}

fn target_dimensions(
    original: Dimensions,
    settings: &BatchSettings,
    output_format: OutputFormat,
    replace_original: bool,
) -> Result<Dimensions, TransformError> {
    let mut target = calculate_target(original, settings).map_err(map_resize_error)?;
    if matches!(output_format, OutputFormat::Heic | OutputFormat::Avif)
        && !super::heif::within_limits(target.width, target.height)
    {
        return Err(TransformError::HeifSizeLimit);
    }
    if output_format == OutputFormat::Tiff
        && u64::from(target.width) * u64::from(target.height) > super::tiff::MAX_PIXELS
    {
        return Err(TransformError::TiffSizeLimit);
    }
    if output_format == OutputFormat::Gif
        && !super::static_gif::within_limits(target.width, target.height)
    {
        return Err(TransformError::GifSizeLimit);
    }
    if output_format == OutputFormat::Ico && target.width.max(target.height) > super::ico::MAX_SIDE
    {
        if settings.resize.mode != ResizeMode::None {
            return Err(TransformError::IcoSizeLimit);
        }
        if replace_original {
            return Err(TransformError::RequiresCopy);
        }
        target = resize::fit_within(original, super::ico::MAX_SIDE, super::ico::MAX_SIDE)
            .map_err(map_resize_error)?;
    }
    Ok(target)
}

#[cfg(test)]
pub fn detect_input_format(path: &Path) -> Result<OutputFormat, TransformError> {
    output_for_source(read_source(path)?.format()).ok_or(TransformError::UnsupportedOutputFormat)
}

fn read_source(path: &Path) -> Result<ImageSource, TransformError> {
    let file = File::open(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => TransformError::FileNotFound,
        std::io::ErrorKind::PermissionDenied => TransformError::PermissionDenied,
        _ => TransformError::DecodeFailed,
    })?;
    ImageSource::read(file).map_err(|error| match error.code {
        InspectImageErrorCode::UnsupportedFormat => TransformError::UnsupportedInputFormat,
        _ => TransformError::DecodeFailed,
    })
}

fn output_for_source(format: SupportedImageFormat) -> Option<OutputFormat> {
    Some(match format {
        SupportedImageFormat::Jpeg => OutputFormat::Jpeg,
        SupportedImageFormat::Png => OutputFormat::Png,
        SupportedImageFormat::Webp => OutputFormat::Webp,
        SupportedImageFormat::Bmp => OutputFormat::Bmp,
        SupportedImageFormat::Heic => OutputFormat::Heic,
        SupportedImageFormat::Avif => OutputFormat::Avif,
        SupportedImageFormat::Tiff => OutputFormat::Tiff,
        SupportedImageFormat::Gif => OutputFormat::Gif,
        SupportedImageFormat::Ico => OutputFormat::Ico,
        SupportedImageFormat::Svg => return None,
    })
}

fn map_resize_error(error: ResizeError) -> TransformError {
    match error {
        ResizeError::InvalidSourceDimensions => TransformError::InvalidSourceDimensions,
        ResizeError::DimensionLimitExceeded => TransformError::DimensionLimitExceeded,
        ResizeError::ArithmeticOverflow => TransformError::ArithmeticOverflow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        codecs::jpeg::JpegEncoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, Rgba,
        RgbaImage,
    };
    use settings::{ResizeMode, ResizeSettings};
    use std::{
        fs,
        io::Cursor,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

    struct TestFile(PathBuf);
    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn settings(output_format: OutputFormat) -> BatchSettings {
        BatchSettings {
            output_format,
            quality: 82,
            resize: ResizeSettings {
                mode: ResizeMode::None,
                width: 1920,
                height: 1080,
                max_width: 1920,
                max_height: 1080,
                percentage: 50,
            },
            allow_upscaling: false,
            remove_metadata: false,
        }
    }

    fn test_path(extension: &str) -> TestFile {
        let number = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
        TestFile(std::env::temp_dir().join(format!(
            "pixchisel-transform-{}-{number}.{extension}",
            std::process::id()
        )))
    }

    fn write_source(format: OutputFormat, image: &RgbaImage) -> TestFile {
        let extension = match format {
            OutputFormat::Jpeg => "jpg",
            OutputFormat::Png => "png",
            OutputFormat::Webp => "webp",
            OutputFormat::Bmp => "bmp",
            OutputFormat::Heic => "heic",
            OutputFormat::Avif => "avif",
            OutputFormat::Tiff => "tiff",
            OutputFormat::Gif => "gif",
            OutputFormat::Ico => "ico",
            OutputFormat::Original => unreachable!(),
        };
        let path = test_path(extension);
        let bytes = match format {
            OutputFormat::Png => {
                let mut bytes = Cursor::new(Vec::new());
                image::codecs::png::PngEncoder::new(&mut bytes)
                    .write_image(
                        image.as_raw(),
                        image.width(),
                        image.height(),
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                bytes.into_inner()
            }
            OutputFormat::Jpeg
            | OutputFormat::Webp
            | OutputFormat::Bmp
            | OutputFormat::Heic
            | OutputFormat::Avif
            | OutputFormat::Gif
            | OutputFormat::Ico
            | OutputFormat::Tiff => encode_image(
                &DynamicImage::ImageRgba8(image.clone()),
                format,
                90,
                &|| false,
            )
            .unwrap(),
            OutputFormat::Original => unreachable!(),
        };
        fs::write(&path.0, bytes).unwrap();
        path
    }

    fn write_oriented_jpeg(image: &RgbaImage) -> TestFile {
        // Little-endian TIFF with one Orientation=6 (rotate 90° clockwise) entry.
        let exif = vec![
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0,
            0,
        ];
        let path = test_path("jpg");
        let rgb = DynamicImage::ImageRgba8(image.clone()).to_rgb8();
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 95);
        encoder.set_exif_metadata(exif).unwrap();
        encoder
            .write_image(
                rgb.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        fs::write(&path.0, bytes).unwrap();
        path
    }

    fn write_jpeg_with_density(image: &RgbaImage, dpi: u16) -> TestFile {
        let path = test_path("jpg");
        let rgb = DynamicImage::ImageRgba8(image.clone()).to_rgb8();
        let mut bytes = Vec::new();
        let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, 92);
        encoder.set_density(jpeg_encoder::PixelDensity::dpi(dpi));
        encoder
            .encode(
                rgb.as_raw(),
                u16::try_from(image.width()).unwrap(),
                u16::try_from(image.height()).unwrap(),
                jpeg_encoder::ColorType::Rgb,
            )
            .unwrap();
        fs::write(&path.0, bytes).unwrap();
        path
    }

    fn write_png_with_density(image: &RgbaImage, pixels_per_meter: u32) -> TestFile {
        let path = test_path("png");
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_pixel_dims(Some(png::PixelDimensions {
                xppu: pixels_per_meter,
                yppu: pixels_per_meter,
                unit: png::Unit::Meter,
            }));
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(image.as_raw()).unwrap();
        }
        fs::write(&path.0, bytes).unwrap();
        path
    }

    #[test]
    fn jpeg_to_jpeg_encodes_valid_requested_dimensions() {
        let source = write_source(
            OutputFormat::Jpeg,
            &RgbaImage::from_pixel(8, 4, Rgba([20, 80, 160, 255])),
        );
        let mut options = settings(OutputFormat::Jpeg);
        options.quality = 55;
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 4;
        let result = transform_image(&source.0, &options).unwrap();
        let decoded =
            image::load_from_memory_with_format(&result.bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 2));
        assert_eq!(
            (result.metadata.output_width, result.metadata.output_height),
            (4, 2)
        );
    }

    #[test]
    fn resize_preserves_jpeg_physical_resolution() {
        let source =
            write_jpeg_with_density(&RgbaImage::from_pixel(8, 4, Rgba([20, 80, 160, 255])), 300);
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Percentage;
        options.resize.percentage = 150;
        options.allow_upscaling = true;

        let result = transform_image(&source.0, &options).unwrap();
        let output = test_path("jpg");
        fs::write(&output.0, result.bytes).unwrap();

        assert_eq!(
            read_physical_resolution(&output.0, OutputFormat::Jpeg),
            Some(resolution::PhysicalResolution {
                horizontal: 300,
                vertical: 300,
                unit: resolution::ResolutionUnit::Inches,
            })
        );
    }

    #[test]
    fn resize_preserves_png_physical_resolution() {
        let source = write_png_with_density(
            &RgbaImage::from_pixel(8, 4, Rgba([20, 80, 160, 255])),
            11_811,
        );
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Percentage;
        options.resize.percentage = 150;
        options.allow_upscaling = true;

        let result = transform_image(&source.0, &options).unwrap();
        let output = test_path("png");
        fs::write(&output.0, result.bytes).unwrap();

        assert_eq!(
            read_physical_resolution(&output.0, OutputFormat::Png),
            Some(resolution::PhysicalResolution {
                horizontal: 11_811,
                vertical: 11_811,
                unit: resolution::ResolutionUnit::Meters,
            })
        );
    }

    #[test]
    fn svg_exports_to_every_raster_target_and_never_encodes_a_vector() {
        let file = test_path("svg");
        fs::write(
            &file.0,
            "<svg width='64' height='32'><rect width='32' height='32' fill='lime'/></svg>",
        )
        .unwrap();
        for format in [
            OutputFormat::Jpeg,
            OutputFormat::Png,
            OutputFormat::Webp,
            OutputFormat::Bmp,
            OutputFormat::Heic,
            OutputFormat::Avif,
            OutputFormat::Tiff,
            OutputFormat::Gif,
            OutputFormat::Ico,
        ] {
            let result = transform_image(&file.0, &settings(format)).unwrap();
            assert_eq!(result.metadata.input_format, SupportedImageFormat::Svg);
            assert_eq!(result.metadata.output_format, format);
            let out = test_path("dat");
            fs::write(&out.0, result.bytes).unwrap();
            let source = read_source(&out.0).unwrap();
            assert_eq!(output_for_source(source.format()), Some(format));
            let pixels = source.decode().unwrap().into_rgba8();
            assert_eq!(pixels.dimensions(), (64, 32));
            assert!(pixels.get_pixel(8, 8)[1] > 230);
            let empty = pixels.get_pixel(55, 8);
            if format == OutputFormat::Jpeg {
                assert!(empty.0.iter().all(|v| *v > 240));
            } else {
                assert_eq!(empty[3], 0, "{format:?}");
            }
        }
        assert_eq!(
            transform_image(&file.0, &settings(OutputFormat::Original)).unwrap_err(),
            TransformError::SvgCompression
        );
        assert!(serde_json::from_str::<OutputFormat>(r#""svg""#).is_err());
    }

    #[test]
    fn svg_resize_resolves_subpixel_detail_at_the_requested_resolution() {
        let file = test_path("svg");
        fs::write(
            &file.0,
            "<svg viewBox='0 0 2 1'><rect width='.25' height='1' fill='red'/></svg>",
        )
        .unwrap();
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 80;
        options.allow_upscaling = true;
        let result = transform_image(&file.0, &options).unwrap();
        assert_eq!(result.metadata.output_format, OutputFormat::Png);
        assert_eq!(
            (
                result.metadata.original_width,
                result.metadata.original_height
            ),
            (2, 1)
        );
        assert_eq!(
            (result.metadata.output_width, result.metadata.output_height),
            (80, 40)
        );
        let pixels = image::load_from_memory(&result.bytes).unwrap().into_rgba8();
        assert_eq!(pixels.get_pixel(9, 10).0, [255, 0, 0, 255]);
        assert_eq!(pixels.get_pixel(10, 10)[3], 0);
        options.resize.width = 8192;
        assert_eq!(
            transform_image(&file.0, &options).unwrap_err(),
            TransformError::SvgSizeLimit
        );
    }

    #[test]
    fn ico_converts_both_ways_without_enlarging_small_images() {
        let pixels = RgbaImage::from_fn(48, 32, |x, y| {
            Rgba([x as u8, y as u8, 120, if x < 16 { 0 } else { 255 }])
        });
        let source = write_source(OutputFormat::Ico, &pixels);
        for format in [
            OutputFormat::Jpeg,
            OutputFormat::Png,
            OutputFormat::Webp,
            OutputFormat::Bmp,
            OutputFormat::Heic,
            OutputFormat::Avif,
            OutputFormat::Tiff,
            OutputFormat::Gif,
        ] {
            let converted = transform_image(&source.0, &settings(format)).unwrap();
            assert_eq!(converted.metadata.input_format, SupportedImageFormat::Ico);
            let file = test_path("dat");
            fs::write(&file.0, converted.bytes).unwrap();
            let back = transform_image(&file.0, &settings(OutputFormat::Ico)).unwrap();
            assert_eq!(output_for_source(back.metadata.input_format), Some(format));
            let result = image::load_from_memory(&back.bytes).unwrap().into_rgba8();
            assert_eq!(result.dimensions(), pixels.dimensions());
            assert_eq!(
                result.get_pixel(2, 3)[3],
                if format == OutputFormat::Jpeg { 255 } else { 0 }
            );
            assert_eq!(result.get_pixel(45, 3)[3], 255);
            if format == OutputFormat::Png {
                assert_eq!(result, pixels);
            }
        }
    }

    #[test]
    fn ico_fits_large_conversions_and_rejects_oversized_resize_requests() {
        let source = write_source(OutputFormat::Png, &RgbaImage::new(300, 600));
        let converted = transform_image(&source.0, &settings(OutputFormat::Ico)).unwrap();
        assert_eq!(
            (
                converted.metadata.output_width,
                converted.metadata.output_height
            ),
            (128, 256)
        );
        let icon = test_path("ico");
        fs::write(&icon.0, converted.bytes).unwrap();
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Height;
        options.resize.height = 64;
        let resized = transform_image(&icon.0, &options).unwrap();
        assert_eq!(
            image::load_from_memory(&resized.bytes)
                .unwrap()
                .into_rgba8()
                .dimensions(),
            (32, 64)
        );
        options.allow_upscaling = true;
        options.resize.height = 257;
        assert_eq!(
            transform_image(&icon.0, &options).unwrap_err(),
            TransformError::IcoSizeLimit
        );
    }

    #[test]
    fn ico_compression_preserves_all_sizes_and_resize_exports_only_the_largest() {
        use crate::imaging::ico::{encode, Icon};
        let images = [
            DynamicImage::new_rgba8(16, 16),
            DynamicImage::new_rgba8(64, 32),
        ];
        let path = test_path("ico");
        fs::write(&path.0, encode(&images, false, &|| false).unwrap()).unwrap();
        for format in [OutputFormat::Original, OutputFormat::Ico] {
            let result = transform_image(&path.0, &settings(format)).unwrap();
            assert_eq!(
                Icon::read(Cursor::new(result.bytes)).unwrap().images,
                images
            );
        }
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 32;
        let result = transform_image(&path.0, &options).unwrap();
        assert_eq!(
            Icon::read(Cursor::new(result.bytes)).unwrap().images,
            [DynamicImage::new_rgba8(32, 16)]
        );
    }

    #[test]
    fn gif_converts_to_and_from_every_other_format_and_resizes_as_a_still() {
        let pixels = RgbaImage::from_fn(64, 32, |x, y| {
            Rgba([x as u8, (y % 3) as u8, 90, if x < 16 { 0 } else { 255 }])
        });
        let source = write_source(OutputFormat::Gif, &pixels);
        for format in [
            OutputFormat::Jpeg,
            OutputFormat::Png,
            OutputFormat::Webp,
            OutputFormat::Bmp,
            OutputFormat::Heic,
            OutputFormat::Avif,
            OutputFormat::Tiff,
        ] {
            let result = transform_image(&source.0, &settings(format)).unwrap();
            assert_eq!(result.metadata.input_format, SupportedImageFormat::Gif);
            let file = test_path("dat");
            fs::write(&file.0, result.bytes).unwrap();
            let back = transform_image(&file.0, &settings(OutputFormat::Gif)).unwrap();
            assert_eq!(output_for_source(back.metadata.input_format), Some(format));
            let image = crate::imaging::static_gif::Still::read(&back.bytes[..])
                .unwrap()
                .decode()
                .into_rgba8();
            assert_eq!(image.dimensions(), (64, 32));
            assert_eq!(
                image.get_pixel(3, 3)[3],
                if format == OutputFormat::Jpeg { 255 } else { 0 }
            );
            assert_eq!(image.get_pixel(60, 3)[3], 255);
        }
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 32;
        let result = transform_image(&source.0, &options).unwrap();
        assert_eq!(
            crate::imaging::static_gif::Still::read(&result.bytes[..])
                .unwrap()
                .dimensions,
            (32, 16)
        );
        options.resize.width = 16000;
        options.allow_upscaling = true;
        assert_eq!(
            transform_image(&source.0, &options).unwrap_err(),
            TransformError::GifSizeLimit
        );
    }

    #[test]
    fn tiff_converts_to_and_from_every_other_format() {
        let pixels = RgbaImage::from_fn(65, 41, |x, y| {
            Rgba([x as u8, y as u8, 55, if x < 32 { 0 } else { 255 }])
        });
        let source = write_source(OutputFormat::Tiff, &pixels);
        for format in [
            OutputFormat::Jpeg,
            OutputFormat::Png,
            OutputFormat::Webp,
            OutputFormat::Bmp,
            OutputFormat::Heic,
            OutputFormat::Avif,
        ] {
            let converted = transform_image(&source.0, &settings(format)).unwrap();
            assert_eq!(converted.metadata.input_format, SupportedImageFormat::Tiff);
            let file = test_path("dat");
            fs::write(&file.0, converted.bytes).unwrap();
            let back = transform_image(&file.0, &settings(OutputFormat::Tiff)).unwrap();
            assert_eq!(output_for_source(back.metadata.input_format), Some(format));
            let image = image::load_from_memory(&back.bytes).unwrap().to_rgba8();
            assert_eq!(image.dimensions(), pixels.dimensions());
            if format == OutputFormat::Png {
                assert_eq!(image, pixels);
            }
            if format != OutputFormat::Jpeg {
                assert!(image.get_pixel(6, 6)[3] < 5);
                assert!(image.get_pixel(60, 6)[3] > 250);
            }
        }
    }

    #[test]
    fn tiff_resize_preserves_16_bit_samples_and_rotates_fractional_density() {
        use tiff::{
            decoder::Decoder,
            encoder::{colortype, Rational, TiffEncoder},
            tags::{ResolutionUnit, Tag},
        };
        let source = test_path("scan");
        let mut bytes = Cursor::new(Vec::new());
        let mut encoder = TiffEncoder::new(&mut bytes).unwrap();
        let mut page = encoder.new_image::<colortype::Gray16>(80, 40).unwrap();
        page.encoder().write_tag(Tag::Orientation, 6u16).unwrap();
        page.resolution_unit(ResolutionUnit::Inch);
        page.x_resolution(Rational { n: 601, d: 2 });
        page.y_resolution(Rational { n: 400, d: 1 });
        page.write_data(&[12_345; 80 * 40]).unwrap();
        fs::write(&source.0, bytes.into_inner()).unwrap();
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 20;
        let result = transform_image(&source.0, &options).unwrap();
        let mut decoder = Decoder::new(Cursor::new(&result.bytes)).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (20, 40));
        assert_eq!(decoder.get_tag_u32_vec(Tag::XResolution).unwrap(), [400, 1]);
        assert_eq!(decoder.get_tag_u32_vec(Tag::YResolution).unwrap(), [601, 2]);
        assert_eq!(decoder.get_tag_u32(Tag::ResolutionUnit).unwrap(), 2);
        let decoded = image::load_from_memory(&result.bytes).unwrap();
        assert_eq!(decoded.as_luma16().unwrap().get_pixel(5, 5)[0], 12_345);
        options.resize.width = 8000;
        options.allow_upscaling = true;
        assert_eq!(
            transform_image(&source.0, &options).unwrap_err(),
            TransformError::TiffSizeLimit
        );
    }

    #[test]
    fn avif_converts_both_ways_and_resizes_with_alpha() {
        let pixels = RgbaImage::from_fn(65, 41, |x, _| {
            Rgba([90, 160, 35, if x < 32 { 0 } else { 255 }])
        });
        let source = write_source(OutputFormat::Avif, &pixels);
        for format in [
            OutputFormat::Jpeg,
            OutputFormat::Png,
            OutputFormat::Webp,
            OutputFormat::Bmp,
            OutputFormat::Heic,
        ] {
            let converted = transform_image(&source.0, &settings(format)).unwrap();
            assert_eq!(converted.metadata.input_format, SupportedImageFormat::Avif);
            let file = test_path("dat");
            fs::write(&file.0, converted.bytes).unwrap();
            let back = transform_image(&file.0, &settings(OutputFormat::Avif)).unwrap();
            assert_eq!(output_for_source(back.metadata.input_format), Some(format));
            let info = heifer::read_info(&back.bytes).unwrap();
            assert_eq!(info.kind, heifer::FileKind::Avif);
            assert_eq!((info.width, info.height), pixels.dimensions());
            assert_eq!(info.has_alpha, format != OutputFormat::Jpeg);
        }
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 32;
        let resized = transform_image(&source.0, &options).unwrap();
        let image = crate::imaging::avif::decode(&resized.bytes).unwrap();
        assert_eq!(image.dimensions(), (32, 20));
        assert!(image.get_pixel(3, 12)[3] < 5);
        assert!(image.get_pixel(28, 12)[3] > 250);
        options.resize.width = 12000;
        options.allow_upscaling = true;
        assert_eq!(
            transform_image(&source.0, &options).unwrap_err(),
            TransformError::HeifSizeLimit
        );
    }

    #[test]
    fn heic_converts_both_ways_and_resizes_tiled_images() {
        let pixels = RgbaImage::from_fn(521, 99, |x, y| Rgba([x as u8, y as u8, 90, 255]));
        let source = write_source(OutputFormat::Heic, &pixels);
        assert!(
            heic_rs::probe(&fs::read(&source.0).unwrap())
                .unwrap()
                .is_grid
        );
        for (format, expected) in [
            (OutputFormat::Jpeg, ImageFormat::Jpeg),
            (OutputFormat::Png, ImageFormat::Png),
            (OutputFormat::Webp, ImageFormat::WebP),
            (OutputFormat::Bmp, ImageFormat::Bmp),
        ] {
            let converted = transform_image(&source.0, &settings(format)).unwrap();
            assert_eq!(converted.metadata.input_format, SupportedImageFormat::Heic);
            assert_eq!(image::guess_format(&converted.bytes).unwrap(), expected);
            let file = test_path("dat");
            fs::write(&file.0, converted.bytes).unwrap();
            let back = transform_image(&file.0, &settings(OutputFormat::Heic)).unwrap();
            let decoded = heic_rs::decode(&back.bytes, &Default::default()).unwrap();
            assert_eq!((decoded.width, decoded.height), pixels.dimensions());
        }
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 260;
        let resized = transform_image(&source.0, &options).unwrap();
        let info = heic_rs::probe(&resized.bytes).unwrap();
        assert_eq!((info.width, info.height), (260, 49));
        assert!(!info.has_exif && !info.has_xmp);
    }

    #[test]
    fn heic_keeps_alpha_and_odd_dimensions_when_converted_to_png() {
        let pixels = RgbaImage::from_fn(65, 41, |x, _| {
            Rgba([50, 150, 30, if x < 32 { 0 } else { 255 }])
        });
        let source = write_source(OutputFormat::Heic, &pixels);
        let result = transform_image(&source.0, &settings(OutputFormat::Png)).unwrap();
        let decoded = image::load_from_memory(&result.bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), pixels.dimensions());
        assert!(decoded.get_pixel(4, 12)[3] < 5);
        assert!(decoded.get_pixel(60, 12)[3] > 250);
    }

    #[test]
    fn heic_rejects_excessive_resize_before_allocating_the_target() {
        let source = write_source(OutputFormat::Heic, &RgbaImage::new(64, 64));
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.allow_upscaling = true;
        options.resize.width = 8001;
        assert_eq!(
            transform_image(&source.0, &options).unwrap_err(),
            TransformError::HeifSizeLimit
        );
    }

    #[test]
    fn bmp_round_trip_preserves_transparency_even_at_maximum() {
        let pixels = RgbaImage::from_fn(7, 6, |x, y| Rgba([55, x as u8, y as u8, (x * 40) as u8]));
        let png = write_source(OutputFormat::Png, &pixels);
        let converted = transform_image(&png.0, &settings(OutputFormat::Bmp)).unwrap();
        assert_eq!(
            image::guess_format(&converted.bytes).unwrap(),
            ImageFormat::Bmp
        );
        let bmp = test_path("bmp");
        fs::write(&bmp.0, converted.bytes).unwrap();
        for format in [OutputFormat::Png, OutputFormat::Original] {
            let mut options = settings(format);
            if format == OutputFormat::Original {
                options.quality = 45;
            }
            let result = transform_image(&bmp.0, &options).unwrap();
            assert_eq!(result.metadata.input_format, SupportedImageFormat::Bmp);
            assert_eq!(
                image::load_from_memory(&result.bytes).unwrap().to_rgba8(),
                pixels
            );
        }
    }

    #[test]
    fn bmp_resize_keeps_physical_resolution_and_aspect_ratio() {
        let source = write_source(
            OutputFormat::Bmp,
            &RgbaImage::from_pixel(12, 6, Rgba([9, 40, 12, 255])),
        );
        let mut bytes = fs::read(&source.0).unwrap();
        bytes[38..42].copy_from_slice(&11811_i32.to_le_bytes());
        bytes[42..46].copy_from_slice(&5906_i32.to_le_bytes());
        fs::write(&source.0, &bytes).unwrap();
        let mut options = settings(OutputFormat::Original);
        options.resize.mode = ResizeMode::Width;
        options.resize.width = 6;
        let result = transform_image(&source.0, &options).unwrap();
        assert_eq!(&result.bytes[38..46], &bytes[38..46]);
        let decoded = image::load_from_memory_with_format(&result.bytes, ImageFormat::Bmp).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (6, 3));
    }

    #[test]
    fn maximum_bmp_reduces_complex_opaque_images_while_standard_preserves_pixels() {
        let pixels =
            RgbaImage::from_fn(65, 33, |x, y| Rgba([(x * 3) as u8, (y * 7) as u8, 8, 255]));
        let source = write_source(OutputFormat::Bmp, &pixels);
        let mut options = settings(OutputFormat::Original);
        let standard = transform_image(&source.0, &options).unwrap();
        assert_eq!(
            image::load_from_memory(&standard.bytes).unwrap().to_rgba8(),
            pixels
        );
        options.quality = 45;
        let maximum = transform_image(&source.0, &options).unwrap();
        assert!(maximum.bytes.len() < standard.bytes.len());
        assert_eq!(maximum.bytes[28], 8);
        let decoded = image::load_from_memory(&maximum.bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), pixels.dimensions());
        assert!(decoded.pixels().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn bmp_palette_creation_honors_cancellation() {
        let image = DynamicImage::new_rgb8(64, 32);
        assert_eq!(
            encode_image(&image, OutputFormat::Bmp, 82, &|| true).unwrap_err(),
            TransformError::Cancelled
        );
    }

    #[test]
    fn png_output_preserves_alpha_and_decodes() {
        let source = write_source(
            OutputFormat::Png,
            &RgbaImage::from_pixel(3, 2, Rgba([30, 40, 50, 40])),
        );
        let result = transform_image(&source.0, &settings(OutputFormat::Png)).unwrap();
        let decoded = image::load_from_memory_with_format(&result.bytes, ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (3, 2));
        assert_eq!(decoded.get_pixel(0, 0)[3], 40);
    }

    #[test]
    fn transparent_png_to_jpeg_uses_white_background() {
        let source = write_source(
            OutputFormat::Png,
            &RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0])),
        );
        let result = transform_image(&source.0, &settings(OutputFormat::Jpeg)).unwrap();
        let decoded = image::load_from_memory_with_format(&result.bytes, ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert!(decoded
            .get_pixel(0, 0)
            .0
            .iter()
            .all(|channel| *channel >= 250));
    }

    #[test]
    fn webp_input_decodes_and_lossy_webp_output_uses_quality() {
        let source = write_source(
            OutputFormat::Webp,
            &RgbaImage::from_pixel(4, 3, Rgba([90, 120, 180, 200])),
        );
        let result = transform_image(&source.0, &settings(OutputFormat::Webp)).unwrap();
        let decoded =
            image::load_from_memory_with_format(&result.bytes, ImageFormat::WebP).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 3));
        assert_eq!(result.metadata.output_format, OutputFormat::Webp);
    }

    #[test]
    fn original_reencodes_to_the_detected_input_format() {
        let source = write_source(
            OutputFormat::Png,
            &RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 4])),
        );
        let result = transform_image(&source.0, &settings(OutputFormat::Original)).unwrap();
        assert_eq!(result.metadata.output_format, OutputFormat::Png);
        assert_eq!(
            image::guess_format(&result.bytes).unwrap(),
            ImageFormat::Png
        );
        assert_eq!(
            result.metadata.metadata_disposition,
            MetadataDisposition::DiscardedUnsupported
        );
    }

    #[test]
    fn original_format_uses_requested_lossy_quality() {
        let mut pixels = RgbaImage::new(96, 96);
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = Rgba([x as u8 * 2, y as u8 * 2, (x ^ y) as u8 * 2, 255]);
        }
        let source = write_source(OutputFormat::Jpeg, &pixels);
        let mut high = settings(OutputFormat::Original);
        high.quality = 92;
        let mut maximum = high.clone();
        maximum.quality = 45;
        let high_result = transform_image(&source.0, &high).unwrap();
        let maximum_result = transform_image(&source.0, &maximum).unwrap();
        assert_eq!(high_result.metadata.output_format, OutputFormat::Jpeg);
        assert_eq!(maximum_result.metadata.output_format, OutputFormat::Jpeg);
        assert_ne!(high_result.bytes, maximum_result.bytes);
        assert!(maximum_result.bytes.len() < high_result.bytes.len());
    }

    #[test]
    fn remove_metadata_reports_intentional_removal() {
        let source = write_source(
            OutputFormat::Png,
            &RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255])),
        );
        let mut options = settings(OutputFormat::Png);
        options.remove_metadata = true;
        assert_eq!(
            transform_image(&source.0, &options)
                .unwrap()
                .metadata
                .metadata_disposition,
            MetadataDisposition::Removed
        );
    }

    #[test]
    fn orientation_is_applied_before_resize_and_metadata_is_not_copied() {
        let source = write_oriented_jpeg(&RgbaImage::from_pixel(2, 3, Rgba([40, 80, 120, 255])));
        let result = transform_image(&source.0, &settings(OutputFormat::Jpeg)).unwrap();
        assert_eq!(
            (
                result.metadata.original_width,
                result.metadata.original_height
            ),
            (3, 2)
        );

        let mut decoder = image::ImageReader::new(Cursor::new(&result.bytes))
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        assert!(decoder.exif_metadata().unwrap().is_none());
        assert_eq!(
            result.metadata.metadata_disposition,
            MetadataDisposition::DiscardedUnsupported
        );
    }
}
