// Exercise the shared writer, not just the codec entry points.
use super::{
    discover_image_paths, generate_thumbnail_files,
    inspect::{inspect_image_file, ImageSource, InspectImageErrorCode},
    ThumbnailCache, ThumbnailResult,
};
use crate::{
    write_transformed_image, BatchSettings, OutputFormat as Out, ResizeMode, ResizeSettings,
    SupportedImageFormat as Input, WriteDestination, WriteImageErrorCode, WriteImageRequest,
    WriteImageResult, WriteOperation,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RASTERS: [(Input, Out, &str); 9] = [
    (Input::Jpeg, Out::Jpeg, "jpg"),
    (Input::Png, Out::Png, "png"),
    (Input::Webp, Out::Webp, "webp"),
    (Input::Bmp, Out::Bmp, "bmp"),
    (Input::Heic, Out::Heic, "heic"),
    (Input::Avif, Out::Avif, "avif"),
    (Input::Tiff, Out::Tiff, "tiff"),
    (Input::Gif, Out::Gif, "gif"),
    (Input::Ico, Out::Ico, "ico"),
];

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pixchisel-matrix-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn job(source: &Path, folder: &Path, format: Out) -> WriteImageRequest {
    WriteImageRequest {
        source_path: source.to_owned(),
        operation: WriteOperation::Convert,
        destination: WriteDestination::Directory {
            path: folder.to_owned(),
        },
        settings: BatchSettings {
            output_format: format,
            quality: if matches!(format, Out::Heic | Out::Avif | Out::Webp) {
                75
            } else {
                92
            },
            resize: ResizeSettings {
                mode: ResizeMode::None,
                width: 32,
                height: 20,
                max_width: 32,
                max_height: 20,
                percentage: 50,
            },
            allow_upscaling: false,
            remove_metadata: true,
        },
    }
}

fn verify(
    result: WriteImageResult,
    input: Input,
    target: Input,
    extension: &str,
    size: (u32, u32),
) -> PathBuf {
    let WriteImageResult::Written {
        output_path,
        transformation,
        output_size_bytes,
        ..
    } = result
    else {
        panic!("expected a written file")
    };
    let path = PathBuf::from(output_path);
    assert_eq!(path.extension().unwrap(), extension);
    assert_eq!(transformation.input_format, input);
    assert_eq!(
        (transformation.output_width, transformation.output_height),
        size
    );
    assert_eq!(output_size_bytes, fs::metadata(&path).unwrap().len());
    assert_eq!(transformation.encoded_size_bytes, output_size_bytes);
    let source = ImageSource::read(fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(source.format(), target);
    let pixels = source.decode().unwrap().into_rgba8();
    assert_eq!(pixels.dimensions(), size);
    let center = pixels.get_pixel(size.0 / 2, size.1 / 2);
    assert!(
        center[1] > 150 && center[3] > 230,
        "{input:?} to {target:?}: {center:?}"
    );
    if input != Input::Jpeg && target != Input::Jpeg {
        assert!(
            pixels.get_pixel(1, 1)[3] < 20,
            "{input:?} to {target:?} lost transparency"
        );
    }
    path
}

#[test]
fn ten_inputs_cover_all_conversions_resizes_and_compression_presets() {
    let root = Workspace::new();
    let inputs = root.0.join("inputs");
    let outputs = root.0.join("outputs");
    fs::create_dir(&inputs).unwrap();
    fs::create_dir(&outputs).unwrap();
    let vector = inputs.join("Ícono.SVG");
    fs::write(&vector,r##"<svg viewBox="0 0 64 40"><rect x="12" y="8" width="40" height="24" fill="#20f050"/></svg>"##).unwrap();
    let mut sources = vec![(vector.clone(), Input::Svg, "png")];
    for (target, format, extension) in RASTERS {
        let result = write_transformed_image(job(&vector, &inputs, format)).unwrap();
        let path = verify(result, Input::Svg, target, extension, (64, 40));
        sources.push((path, target, extension));
    }
    let paths = discover_image_paths(vec![inputs]).unwrap();
    assert_eq!(paths.len(), 10);
    let cache = ThumbnailCache::new_in(root.0.join("cache")).unwrap();
    let thumbnails = generate_thumbnail_files(paths, cache);
    assert_eq!(thumbnails.len(), 10);
    for preview in thumbnails {
        assert!(
            matches!(
                preview,
                ThumbnailResult::Ready {
                    width: 64,
                    height: 40,
                    ..
                }
            ),
            "{preview:?}"
        );
    }
    for (source, input, ext) in sources {
        let before = fs::read(&source).unwrap();
        let info = inspect_image_file(&source).unwrap();
        assert_eq!((info.format, info.width, info.height), (input, 64, 40));
        if input != Input::Svg {
            for (target, format, extension) in RASTERS {
                let result = write_transformed_image(job(&source, &outputs, format)).unwrap();
                verify(result, input, target, extension, (64, 40));
            }
            for quality in [82, 45] {
                let mut request = job(&source, &outputs, Out::Original);
                request.operation = WriteOperation::Compress;
                request.settings.quality = quality;
                match write_transformed_image(request).unwrap() {
                    WriteImageResult::NotSmaller {
                        original_size_bytes,
                        candidate_size_bytes,
                        ..
                    } => assert!(candidate_size_bytes >= original_size_bytes),
                    result => {
                        let copy = verify(result, input, input, ext, (64, 40));
                        assert!(fs::metadata(copy).unwrap().len() < before.len() as u64);
                    }
                }
            }
        }
        for mode in [
            ResizeMode::Width,
            ResizeMode::Height,
            ResizeMode::Percentage,
            ResizeMode::Fit,
        ] {
            let mut request = job(&source, &outputs, Out::Original);
            request.operation = WriteOperation::Resize;
            request.settings.resize.mode = mode;
            let target = if input == Input::Svg {
                Input::Png
            } else {
                input
            };
            verify(
                write_transformed_image(request).unwrap(),
                input,
                target,
                ext,
                (32, 20),
            );
        }
        assert_eq!(fs::read(source).unwrap(), before);
    }
}

fn animated_webp() -> Vec<u8> {
    fn chunk(bytes: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
        if data.len() % 2 == 1 {
            bytes.push(0);
        }
    }
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    chunk(&mut bytes, b"VP8X", &[2, 0, 0, 0, 1, 0, 0, 1, 0, 0]);
    chunk(&mut bytes, b"ANIM", &[0; 6]);
    for value in [40, 200] {
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(2, 2, image::Rgb([value, 0, 0]))
            .write_to(&mut encoded, image::ImageFormat::WebP)
            .unwrap();
        let mut frame = vec![0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 100, 0, 0, 0];
        frame.extend_from_slice(&encoded.into_inner()[12..]);
        chunk(&mut bytes, b"ANMF", &frame);
    }
    let length = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    bytes
}

#[test]
fn animated_png_and_webp_are_rejected_before_import_or_replacement() {
    let root = Workspace::new();
    let mut apng = Vec::new();
    let mut encoder = png::Encoder::new(&mut apng, 2, 2);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[10; 4]).unwrap();
    writer.write_image_data(&[120; 4]).unwrap();
    writer.finish().unwrap();
    for (name, data) in [("animation.png", apng), ("animation.webp", animated_webp())] {
        let source = root.0.join(name);
        fs::write(&source, &data).unwrap();
        let error = inspect_image_file(&source).unwrap_err();
        assert_eq!(error.code, InspectImageErrorCode::UnsupportedFormat);
        assert!(error.message.contains("Animated"));
        let mut request = job(&source, &root.0, Out::Jpeg);
        request.destination = WriteDestination::ReplaceOriginal;
        assert!(write_transformed_image(request).is_err());
        assert_eq!(fs::read(&source).unwrap(), data);
        assert!(!source.with_extension("jpg").exists());
    }
}

#[test]
fn sixteen_bit_png_requires_a_copy_before_eight_bit_encoding() {
    let root = Workspace::new();
    let source = root.0.join("sixteen.png");
    image::DynamicImage::new_rgba16(8, 4).save(&source).unwrap();
    let before = fs::read(&source).unwrap();
    assert!(inspect_image_file(&source).unwrap().requires_copy);
    let mut request = job(&source, &root.0, Out::Png);
    request.destination = WriteDestination::ReplaceOriginal;
    assert_eq!(
        write_transformed_image(request).unwrap_err().code,
        WriteImageErrorCode::UnsafeSourceDestination
    );
    assert_eq!(fs::read(source).unwrap(), before);
}
