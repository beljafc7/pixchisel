use std::{
    fs, io,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{atomic::AtomicUsize, atomic::Ordering, Mutex},
    thread,
};

use super::{heif, ico, static_gif, svg, tiff, transform::TransformError};
use image::{
    codecs::{png::PngDecoder, webp::WebPDecoder},
    error::ImageError,
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SupportedImageFormat {
    Jpeg,
    Png,
    Webp,
    Bmp,
    Heic,
    Avif,
    Tiff,
    Gif,
    Ico,
    Svg,
}

impl TryFrom<ImageFormat> for SupportedImageFormat {
    type Error = ();

    fn try_from(format: ImageFormat) -> Result<Self, Self::Error> {
        match format {
            ImageFormat::Jpeg => Ok(Self::Jpeg),
            ImageFormat::Png => Ok(Self::Png),
            ImageFormat::WebP => Ok(Self::Webp),
            ImageFormat::Bmp => Ok(Self::Bmp),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImageInspection {
    pub path: String,
    pub filename: String,
    pub extension: String,
    pub format: SupportedImageFormat,
    pub width: u32,
    pub height: u32,
    pub file_size_bytes: u64,
    pub requires_copy: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ImageInspectionResult {
    Ready {
        image: ImageInspection,
    },
    Error {
        path: String,
        filename: String,
        extension: String,
        error: InspectImageError,
    },
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum InspectImageErrorCode {
    FileNotFound,
    PermissionDenied,
    ReadFailed,
    UnsupportedFormat,
    InvalidImage,
    InvalidPath,
    Internal,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectImageError {
    pub code: InspectImageErrorCode,
    pub message: String,
}

impl InspectImageError {
    fn new(code: InspectImageErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn internal() -> Self {
        Self::new(
            InspectImageErrorCode::Internal,
            "The image inspection task could not be completed.",
        )
    }
}

pub(super) enum ImageSource {
    Standard(SupportedImageFormat, Box<dyn ImageDecoder>),
    Heif(heif::Photo),
    Tiff(Box<tiff::Page>),
    Gif(static_gif::Still),
    Ico(ico::Icon),
    Svg(Box<svg::Drawing>),
}

impl ImageSource {
    pub fn read(file: fs::File) -> Result<Self, InspectImageError> {
        let mut input = BufReader::new(file);
        let header = input.fill_buf().map_err(map_io_error)?;
        if svg::is_candidate(header) {
            return svg::Drawing::read(input)
                .map(|drawing| Self::Svg(Box::new(drawing)))
                .map_err(map_svg_error);
        }
        if heif::is_candidate(header) {
            return heif::Photo::read(&mut input)
                .map(Self::Heif)
                .map_err(map_heif_error);
        }
        let reader = ImageReader::new(input)
            .with_guessed_format()
            .map_err(map_io_error)?;
        if reader.format() == Some(ImageFormat::Ico) {
            return ico::Icon::read(reader.into_inner())
                .map(Self::Ico)
                .map_err(map_ico_error);
        }
        if reader.format() == Some(ImageFormat::Gif) {
            return static_gif::Still::read(reader.into_inner())
                .map(Self::Gif)
                .map_err(map_gif_error);
        }
        if reader.format() == Some(ImageFormat::Tiff) {
            return tiff::Page::read(reader.into_inner())
                .map(|page| Self::Tiff(Box::new(page)))
                .map_err(map_tiff_error);
        }
        let format = reader
            .format()
            .and_then(|f| SupportedImageFormat::try_from(f).ok())
            .ok_or_else(unsupported_format)?;
        // Inspect the same decoder used for the write. A still export would discard animation.
        let decoder: Box<dyn ImageDecoder> = match format {
            SupportedImageFormat::Png => {
                let png = PngDecoder::with_limits(reader.into_inner(), Limits::default())
                    .map_err(map_image_error)?;
                if png.is_apng().map_err(map_image_error)? {
                    return Err(animated_image("PNG"));
                }
                Box::new(png)
            }
            SupportedImageFormat::Webp => {
                let webp = WebPDecoder::new(reader.into_inner()).map_err(map_image_error)?;
                if webp.has_animation() {
                    return Err(animated_image("WebP"));
                }
                Box::new(webp)
            }
            _ => Box::new(reader.into_decoder().map_err(map_image_error)?),
        };
        Ok(Self::Standard(format, decoder))
    }

    pub fn format(&self) -> SupportedImageFormat {
        match self {
            Self::Standard(format, _) => *format,
            Self::Heif(photo) => photo.format,
            Self::Tiff(_) => SupportedImageFormat::Tiff,
            Self::Gif(_) => SupportedImageFormat::Gif,
            Self::Ico(_) => SupportedImageFormat::Ico,
            Self::Svg(_) => SupportedImageFormat::Svg,
        }
    }

    pub fn requires_copy(&self) -> bool {
        match self {
            Self::Heif(photo) => photo.requires_copy,
            Self::Tiff(page) => page.requires_copy,
            Self::Ico(icon) => icon.images.len() > 1,
            Self::Svg(_) => true,
            Self::Standard(_, decoder) => {
                let color = decoder.color_type();
                color.bytes_per_pixel() > color.channel_count()
            }
            Self::Gif(_) => false,
        }
    }

    fn dimensions(self) -> Result<(u32, u32), InspectImageError> {
        match self {
            Self::Standard(_, decoder) => Ok(decoder.dimensions()),
            Self::Heif(photo) => Ok(photo.dimensions),
            Self::Tiff(page) => Ok(page.dimensions),
            Self::Gif(still) => Ok(still.dimensions),
            Self::Ico(icon) => Ok((icon.primary().width(), icon.primary().height())),
            Self::Svg(drawing) => Ok(drawing.dimensions),
        }
    }

    pub fn decode(self) -> Result<DynamicImage, TransformError> {
        match self {
            Self::Heif(photo) => photo.decode(),
            Self::Tiff(page) => page.decode(),
            Self::Gif(still) => Ok(still.decode()),
            Self::Ico(icon) => Ok(icon.into_primary()),
            Self::Svg(drawing) => drawing.render(drawing.dimensions.0, drawing.dimensions.1),
            Self::Standard(_, mut decoder) => {
                let orientation = decoder
                    .orientation()
                    .map_err(|_| TransformError::DecodeFailed)?;
                let mut image = DynamicImage::from_decoder(decoder)
                    .map_err(|_| TransformError::DecodeFailed)?;
                image.apply_orientation(orientation);
                Ok(image)
            }
        }
    }
}

pub fn inspect_image_file(path: &Path) -> Result<ImageInspection, InspectImageError> {
    let file = fs::File::open(path).map_err(map_io_error)?;
    let metadata = file.metadata().map_err(map_io_error)?;

    if !metadata.is_file() {
        return Err(InspectImageError::new(
            InspectImageErrorCode::ReadFailed,
            "The selected path is not a file.",
        ));
    }

    let source = ImageSource::read(file)?;
    let format = source.format();
    let requires_copy = source.requires_copy();
    let (width, height) = source.dimensions()?;

    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| {
            InspectImageError::new(
                InspectImageErrorCode::InvalidPath,
                "The selected file name cannot be represented safely.",
            )
        })?;
    let path_string = path.to_str().ok_or_else(|| {
        InspectImageError::new(
            InspectImageErrorCode::InvalidPath,
            "The selected path cannot be represented safely.",
        )
    })?;

    Ok(ImageInspection {
        path: path_string.to_owned(),
        filename: filename.to_owned(),
        extension: path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_lowercase(),
        format,
        width,
        height,
        file_size_bytes: metadata.len(),
        requires_copy,
    })
}

pub fn inspect_image_files(paths: Vec<PathBuf>) -> Vec<ImageInspectionResult> {
    if paths.is_empty() {
        return Vec::new();
    }

    let worker_count = thread::available_parallelism()
        .map(|parallelism| parallelism.get())
        .unwrap_or(1)
        .min(4)
        .min(paths.len());
    let next_index = AtomicUsize::new(0);
    let results = Mutex::new(
        std::iter::repeat_with(|| None)
            .take(paths.len())
            .collect::<Vec<Option<ImageInspectionResult>>>(),
    );

    thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| loop {
                let index = next_index.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(index) else {
                    break;
                };
                let result = inspection_result(path);
                results.lock().expect("inspection results lock")[index] = Some(result);
            });
        }
    });

    results
        .into_inner()
        .expect("inspection results lock")
        .into_iter()
        .map(|result| result.expect("every inspection produces a result"))
        .collect()
}

fn inspection_result(path: &Path) -> ImageInspectionResult {
    match inspect_image_file(path) {
        Ok(image) => ImageInspectionResult::Ready { image },
        Err(error) => ImageInspectionResult::Error {
            path: path.to_string_lossy().into_owned(),
            filename: path
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown file".to_owned()),
            extension: path
                .extension()
                .map(|value| value.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
            error,
        },
    }
}

fn animated_image(format: &str) -> InspectImageError {
    InspectImageError::new(
        InspectImageErrorCode::UnsupportedFormat,
        format!("Choose a static {format} image. Animated {format} files are not supported."),
    )
}

fn unsupported_format() -> InspectImageError {
    InspectImageError::new(
        InspectImageErrorCode::UnsupportedFormat,
        "Select a JPEG, PNG, WebP, BMP, HEIC/HEIF, AVIF, TIFF, static GIF, ICO, or SVG image.",
    )
}

fn map_io_error(error: io::Error) -> InspectImageError {
    match error.kind() {
        io::ErrorKind::NotFound => InspectImageError::new(
            InspectImageErrorCode::FileNotFound,
            "The selected file could not be found.",
        ),
        io::ErrorKind::PermissionDenied => InspectImageError::new(
            InspectImageErrorCode::PermissionDenied,
            "PixChisel does not have permission to read the selected file.",
        ),
        _ => InspectImageError::new(
            InspectImageErrorCode::ReadFailed,
            "The selected file could not be read.",
        ),
    }
}

fn map_svg_error(error: svg::Error) -> InspectImageError {
    use InspectImageErrorCode::{InvalidImage, UnsupportedFormat};
    let (code, message) = match error {
        svg::Error::NotSvg => return unsupported_format(),
        svg::Error::TooLarge => (InvalidImage, "SVG files must be at most 8 MiB, 16,384 pixels per side, and 16,777,216 pixels in total."),
        svg::Error::Unsupported => (UnsupportedFormat, "Choose a static SVG without scripts, embedded images, or external resources."),
        svg::Error::Invalid => (InvalidImage, "Choose a valid UTF-8 SVG with positive dimensions and no document type declaration."),
    };
    InspectImageError::new(code, message)
}

fn map_ico_error(error: ico::Error) -> InspectImageError {
    use InspectImageErrorCode::{InvalidImage, UnsupportedFormat};
    let (code, message) = match error {
        ico::Error::TooLarge => (
            InvalidImage,
            "ICO files are limited to 64 images and 32 MiB of icon data.",
        ),
        ico::Error::Unsupported => (
            UnsupportedFormat,
            "Choose an ICO with static images and up to 8 bits per channel.",
        ),
        ico::Error::Invalid => (
            InvalidImage,
            "The ICO file is damaged or contains an invalid icon.",
        ),
    };
    InspectImageError::new(code, message)
}

fn map_gif_error(error: static_gif::Error) -> InspectImageError {
    use InspectImageErrorCode::{InvalidImage, UnsupportedFormat};
    let (code, message) = match error {
        static_gif::Error::Animated => (
            UnsupportedFormat,
            "Choose a static GIF. Animated GIFs are not supported.",
        ),
        static_gif::Error::TooLarge => (
            InvalidImage,
            "GIF images must be at most 64 megapixels and 32,768 pixels per side.",
        ),
        static_gif::Error::Invalid => (InvalidImage, "The GIF file is damaged or incomplete."),
    };
    InspectImageError::new(code, message)
}

fn map_tiff_error(error: tiff::Error) -> InspectImageError {
    use InspectImageErrorCode::{InvalidImage, UnsupportedFormat};
    let (code, message) = match error {
        tiff::Error::MultipleImages => (UnsupportedFormat, "Choose a single-page TIFF. Multi-page TIFFs and images with subdirectories are not supported."),
        tiff::Error::Unsupported => (UnsupportedFormat, "Choose a TIFF with supported grayscale, RGB, RGBA, or CMYK samples."),
        tiff::Error::TooLarge => (InvalidImage, "TIFF images must be at most 64 megapixels and 32,768 pixels per side."),
        tiff::Error::Invalid => (InvalidImage, "The TIFF file is damaged or incomplete."),
    };
    InspectImageError::new(code, message)
}

fn map_heif_error(error: heif::Error) -> InspectImageError {
    match error {
        heif::Error::Read(error) => map_io_error(error),
        heif::Error::Invalid => InspectImageError::new(
            InspectImageErrorCode::InvalidImage,
            "The HEIC/HEIF or AVIF file is damaged or incomplete.",
        ),
        heif::Error::Unsupported => InspectImageError::new(
            InspectImageErrorCode::UnsupportedFormat,
            "Select a single HEIC/HEIF or AVIF still image. Sequences and collections are unsupported.",
        ),
        heif::Error::TooLarge => InspectImageError::new(
            InspectImageErrorCode::InvalidImage,
            "HEIC and AVIF images must be at most 128 MiB, 64 megapixels and 32,768 pixels per side.",
        ),
    }
}

fn map_image_error(error: ImageError) -> InspectImageError {
    match error {
        ImageError::Unsupported(_) => unsupported_format(),
        ImageError::IoError(error) if error.kind() != io::ErrorKind::UnexpectedEof => {
            map_io_error(error)
        }
        _ => InspectImageError::new(
            InspectImageErrorCode::InvalidImage,
            "The selected file is corrupt or is not a valid image.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    use image::{DynamicImage, ImageFormat};

    use super::{
        inspect_image_file, inspect_image_files, ImageInspectionResult, InspectImageErrorCode,
        SupportedImageFormat,
    };

    static NEXT_TEST_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let sequence = NEXT_TEST_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "pixchisel-inspection-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn inspects_supported_formats_from_file_content() {
        let directory = TestDirectory::new();
        let cases = [
            (
                "sample-bmp.dat",
                ImageFormat::Bmp,
                SupportedImageFormat::Bmp,
            ),
            (
                "sample-jpeg.dat",
                ImageFormat::Jpeg,
                SupportedImageFormat::Jpeg,
            ),
            (
                "sample-png.dat",
                ImageFormat::Png,
                SupportedImageFormat::Png,
            ),
            (
                "sample-webp.dat",
                ImageFormat::WebP,
                SupportedImageFormat::Webp,
            ),
        ];

        for (filename, encoded_format, expected_format) in cases {
            let path = directory.path().join(filename);
            DynamicImage::new_rgb8(3, 2)
                .save_with_format(&path, encoded_format)
                .expect("write tiny image fixture");

            let result = inspect_image_file(&path).expect("inspect supported image");

            assert_eq!(result.format, expected_format);
            assert_eq!((result.width, result.height), (3, 2));
            assert_eq!(result.extension, "dat");
            assert!(result.file_size_bytes > 0);
        }
    }

    #[test]
    fn inspects_heif_by_content_and_rejects_sequences_false_avif_brands_and_truncation() {
        let directory = TestDirectory::new();
        let path = directory.path().join("photo.dat");
        let mut bytes = crate::imaging::heic::encode(&DynamicImage::new_rgb8(65, 43), 75).unwrap();
        for brand in [b"heic", b"mif1", b"heix"] {
            bytes[8..12].copy_from_slice(brand);
            fs::write(&path, &bytes).unwrap();
            let image = inspect_image_file(&path).unwrap();
            assert_eq!(image.format, SupportedImageFormat::Heic);
            assert_eq!((image.width, image.height), (65, 43));
            assert!(!image.requires_copy);
        }
        for brand in [b"avif", b"msf1", b"hevc"] {
            bytes[8..12].copy_from_slice(brand);
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                inspect_image_file(&path).unwrap_err().code,
                InspectImageErrorCode::UnsupportedFormat
            );
        }
        bytes[8..12].copy_from_slice(b"heic");
        fs::write(&path, &bytes[..16]).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
        bytes.extend_from_slice(b"\x00\x00\x00\x08moov");
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::UnsupportedFormat
        );
    }

    #[test]
    fn avif_inspection_checks_content_and_rejects_truncation_and_animation() {
        let directory = TestDirectory::new();
        let path = directory.path().join("image.jpg");
        let image = heifer::Image::filled(39, 25, 8, [40, 90, 150, 255]);
        let options = heifer::EncodeOptions::new().with_codec(heifer::EncodeCodec::Av1);
        let bytes = heifer::encode(&image, &options).unwrap();
        fs::write(&path, &bytes).unwrap();
        let result = inspect_image_file(&path).unwrap();
        assert_eq!(result.format, SupportedImageFormat::Avif);
        assert_eq!((result.width, result.height), (39, 25));
        assert!(!result.requires_copy);

        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
        let frames = [image.clone(), image];
        let sequence = heifer::encode_sequence(&frames, &[0.1, 0.1], &options).unwrap();
        fs::write(&path, sequence).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::UnsupportedFormat
        );
    }

    #[test]
    fn avif_compatible_brand_and_copy_protection_distinguish_alpha_from_hdr() {
        let directory = TestDirectory::new();
        let path = directory.path().join("image.heif");
        let image = heifer::Image::filled(48, 16, 8, [65, 160, 90, 125]);
        let options = heifer::EncodeOptions::new().with_codec(heifer::EncodeCodec::Av1);
        for (transfer, protected) in [(13, false), (16, true), (18, true)] {
            let mut bytes = heifer::encode(&image, &options.with_nclx(1, transfer, 6)).unwrap();
            // Generic HEIF brand with AVIF in the compatibility list.
            bytes[8..12].copy_from_slice(b"mif1");
            fs::write(&path, bytes).unwrap();
            let result = inspect_image_file(&path).unwrap();
            assert_eq!(result.format, SupportedImageFormat::Avif);
            assert_eq!(result.requires_copy, protected);
        }
    }

    #[test]
    fn svg_inspection_recognizes_xml_by_content_and_always_requires_a_copy() {
        let dir = TestDirectory::new();
        let path = dir.path().join("drawing.dat");
        fs::write(&path, b"\xef\xbb\xbf<?xml version='1.0'?><!-- drawing --><svg viewBox='0 0 70 35'><circle r='5'/></svg>").unwrap();
        let image = inspect_image_file(&path).unwrap();
        assert_eq!(image.format, SupportedImageFormat::Svg);
        assert_eq!((image.width, image.height), (70, 35));
        assert!(image.requires_copy);
        fs::write(&path, "<svg><script/></svg>").unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::UnsupportedFormat
        );
        fs::write(&path, "<svg>").unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
    }

    #[test]
    fn ico_inspection_uses_content_and_protects_multiple_entries() {
        let directory = TestDirectory::new();
        let path = directory.path().join("logo.dat");
        let images = [
            DynamicImage::new_rgba8(24, 24),
            DynamicImage::new_rgba8(128, 64),
        ];
        for count in [1, 2] {
            let bytes = crate::imaging::ico::encode(&images[..count], false, &|| false).unwrap();
            fs::write(&path, bytes).unwrap();
            let info = inspect_image_file(&path).unwrap();
            assert_eq!(info.format, SupportedImageFormat::Ico);
            assert_eq!(info.requires_copy, count == 2);
            assert_eq!(
                (info.width, info.height),
                if count == 1 { (24, 24) } else { (128, 64) }
            );
        }
        fs::write(&path, [0, 0, 1, 0, 0, 0]).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
        fs::write(&path, [0, 0, 2, 0, 1, 0]).unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::UnsupportedFormat
        );
    }

    #[test]
    fn gif_inspection_accepts_87a_and_89a_by_content_and_rejects_corruption() {
        let directory = TestDirectory::new();
        let path = directory.path().join("drawing.png");
        let mut bytes = *b"GIF87a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;";
        for version in [b"87a", b"89a"] {
            bytes[3..6].copy_from_slice(version);
            fs::write(&path, bytes).unwrap();
            let image = inspect_image_file(&path).unwrap();
            assert_eq!(image.format, SupportedImageFormat::Gif);
            assert_eq!((image.width, image.height), (1, 1));
        }
        for len in [19, bytes.len() - 1] {
            fs::write(&path, &bytes[..len]).unwrap();
            assert_eq!(
                inspect_image_file(&path).unwrap_err().code,
                InspectImageErrorCode::InvalidImage
            );
        }
        bytes[6..10].copy_from_slice(&[255; 4]);
        fs::write(&path, bytes).unwrap();
        assert!(inspect_image_file(&path)
            .unwrap_err()
            .message
            .contains("64 megapixels"));
    }

    #[test]
    fn gif_inspection_rejects_two_frames_even_without_loop_or_delay() {
        let directory = TestDirectory::new();
        let path = directory.path().join("motion.GIF");
        let mut encoder = gif::Encoder::new(Vec::new(), 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        for index in [0, 1] {
            encoder
                .write_frame(&gif::Frame {
                    width: 1,
                    height: 1,
                    buffer: vec![index].into(),
                    ..Default::default()
                })
                .unwrap();
        }
        fs::write(&path, encoder.into_inner().unwrap()).unwrap();
        let error = inspect_image_file(&path).unwrap_err();
        assert_eq!(error.code, InspectImageErrorCode::UnsupportedFormat);
        assert!(error.message.contains("Animated GIFs"));
    }

    #[test]
    fn tiff_inspection_detects_content_and_rejects_multiple_pages_and_damaged_headers() {
        use ::tiff::encoder::{colortype, TiffEncoder};
        let directory = TestDirectory::new();
        let path = directory.path().join("scan.jpg");
        let mut bytes = std::io::Cursor::new(Vec::new());
        let mut writer = TiffEncoder::new(&mut bytes).unwrap();
        writer
            .write_image::<colortype::Gray8>(4, 3, &[40; 12])
            .unwrap();
        writer
            .write_image::<colortype::Gray8>(4, 3, &[90; 12])
            .unwrap();
        fs::write(&path, bytes.into_inner()).unwrap();
        let error = inspect_image_file(&path).unwrap_err();
        assert_eq!(error.code, InspectImageErrorCode::UnsupportedFormat);
        assert!(error.message.contains("single-page"));
        DynamicImage::new_rgb16(4, 3)
            .save_with_format(&path, ImageFormat::Tiff)
            .unwrap();
        let image = inspect_image_file(&path).unwrap();
        assert_eq!(image.format, SupportedImageFormat::Tiff);
        assert_eq!(image.extension, "jpg");
        assert!(image.requires_copy);
        fs::write(&path, b"II*\x00\x08\x00\x00\x00").unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
    }

    #[test]
    fn tiff_protects_profiles_and_associated_alpha_and_rejects_sub_images() {
        use ::tiff::{
            encoder::{colortype, TiffEncoder},
            tags::Tag,
        };
        let directory = TestDirectory::new();
        let path = directory.path().join("scan.tiff");
        for tag in [Tag::IccProfile, Tag::ExtraSamples, Tag::SubIfd] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            let mut writer = TiffEncoder::new(&mut bytes).unwrap();
            let mut page = writer.new_image::<colortype::RGBA8>(1, 1).unwrap();
            match tag {
                Tag::IccProfile => page.encoder().write_tag(tag, &[1u8, 2, 3][..]),
                Tag::ExtraSamples => page.encoder().write_tag(tag, 1u16),
                _ => page.encoder().write_tag(tag, 8u32),
            }
            .unwrap();
            page.write_data(&[50, 25, 0, 128]).unwrap();
            fs::write(&path, bytes.into_inner()).unwrap();
            if tag == Tag::SubIfd {
                assert_eq!(
                    inspect_image_file(&path).unwrap_err().code,
                    InspectImageErrorCode::UnsupportedFormat
                );
            } else {
                assert!(inspect_image_file(&path).unwrap().requires_copy);
                let decoded = super::ImageSource::read(fs::File::open(&path).unwrap())
                    .unwrap()
                    .decode()
                    .unwrap();
                let expected = if tag == Tag::ExtraSamples {
                    [100, 50, 0, 128]
                } else {
                    [50, 25, 0, 128]
                };
                assert_eq!(decoded.to_rgba8().get_pixel(0, 0).0, expected);
            }
        }
    }

    #[test]
    fn rejects_unsupported_files() {
        let directory = TestDirectory::new();
        let path = directory.path().join("notes.txt");
        fs::write(&path, b"not an image").expect("write unsupported fixture");

        let error = inspect_image_file(&path).expect_err("reject unsupported fixture");

        assert_eq!(error.code, InspectImageErrorCode::UnsupportedFormat);
    }

    #[test]
    fn rejects_corrupt_supported_images() {
        let directory = TestDirectory::new();
        let path = directory.path().join("broken.jpg");
        fs::write(&path, [0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]).expect("write corrupt JPEG fixture");

        let error = inspect_image_file(&path).expect_err("reject corrupt fixture");

        assert_eq!(error.code, InspectImageErrorCode::InvalidImage);

        let path = directory.path().join("broken.bmp");
        fs::write(&path, b"BM\x00\x00").unwrap();
        assert_eq!(
            inspect_image_file(&path).unwrap_err().code,
            InspectImageErrorCode::InvalidImage
        );
    }

    #[test]
    fn reports_missing_files() {
        let directory = TestDirectory::new();
        let path = directory.path().join("missing.png");

        let error = inspect_image_file(&path).expect_err("report missing fixture");

        assert_eq!(error.code, InspectImageErrorCode::FileNotFound);
    }

    #[test]
    fn multi_file_inspection_preserves_input_order() {
        let directory = TestDirectory::new();
        let paths = ["first.png", "second.jpg", "third.webp"].map(|filename| {
            let path = directory.path().join(filename);
            DynamicImage::new_rgb8(3, 2)
                .save(&path)
                .expect("write ordered image fixture");
            path
        });

        let results = inspect_image_files(paths.to_vec());
        let filenames = results
            .into_iter()
            .map(|result| match result {
                ImageInspectionResult::Ready { image } => image.filename,
                ImageInspectionResult::Error { .. } => panic!("expected ready result"),
            })
            .collect::<Vec<_>>();

        assert_eq!(filenames, ["first.png", "second.jpg", "third.webp"]);
    }

    #[test]
    fn multi_file_inspection_keeps_successes_and_errors() {
        let directory = TestDirectory::new();
        let valid_path = directory.path().join("valid.png");
        let invalid_path = directory.path().join("invalid.png");
        DynamicImage::new_rgb8(1, 1)
            .save(&valid_path)
            .expect("write valid fixture");
        fs::write(&invalid_path, b"not an image").expect("write invalid fixture");

        let results = inspect_image_files(vec![valid_path, invalid_path]);

        assert!(matches!(results[0], ImageInspectionResult::Ready { .. }));
        assert!(matches!(
            results[1],
            ImageInspectionResult::Error {
                error: super::InspectImageError {
                    code: InspectImageErrorCode::UnsupportedFormat,
                    ..
                },
                ..
            }
        ));
    }
}
