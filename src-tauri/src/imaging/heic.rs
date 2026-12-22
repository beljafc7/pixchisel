use heic_rs::{
    context::Context, meta::iref::RefKind, Brand, DecodeOptions, EncodeOptions, Image, PixelLayout,
    Transform,
};
use image::{metadata::Orientation, DynamicImage, RgbaImage};

use super::{
    heif::{within_limits, Error, Photo, MAX_PIXELS},
    inspect::SupportedImageFormat,
    transform::TransformError,
};

impl From<heic_rs::Error> for Error {
    fn from(error: heic_rs::Error) -> Self {
        match error {
            heic_rs::Error::Unsupported(_) => Self::Unsupported,
            heic_rs::Error::PixelLimit { .. } => Self::TooLarge,
            _ => Self::Invalid,
        }
    }
}

pub(super) fn inspect(bytes: Vec<u8>) -> Result<Photo, Error> {
    let context = Context::open(&bytes)?;
    // A grid of tiles is one photo. Never silently flatten a collection or a movie.
    if !matches!(context.brand(), Brand::Heic | Brand::Heix | Brand::Mif1)
        || context.images().len() != 1
    {
        return Err(Error::Unsupported);
    }
    let info = heic_rs::probe(&bytes)?;
    if !within_limits(info.coded_width, info.coded_height) {
        return Err(Error::TooLarge);
    }

    let primary = info.primary_item;
    let props = context.props(primary)?;
    // HEIF rotation and mirroring are applied by the decoder. EXIF is a fallback only.
    let orientation = if props
        .transforms
        .iter()
        .any(|t| matches!(t, Transform::Rotate(_) | Transform::Mirror(_)))
    {
        Orientation::NoTransforms
    } else {
        context
            .exif(primary)
            .ok()
            .flatten()
            .and_then(Orientation::from_exif_chunk)
            .unwrap_or(Orientation::NoTransforms)
    };
    let alpha = context.alpha_item(primary)?;
    let requires_copy = info.bit_depth > 8
        || context
            .declared_nclx(primary)?
            .is_some_and(|n| matches!(n.transfer, 16 | 18))
        || context
            .meta
            .refs
            .iter()
            .any(|r| r.kind == RefKind::Auxl && Some(r.from) != alpha)
        || context
            .meta
            .items
            .iter()
            .any(|item| &item.item_type == b"tmap");
    Photo::new(
        bytes,
        SupportedImageFormat::Heic,
        info.width,
        info.height,
        orientation,
        requires_copy,
    )
}

pub(super) fn decode(bytes: &[u8]) -> Result<RgbaImage, TransformError> {
    let options = DecodeOptions::default()
        .with_layout(PixelLayout::Rgba8)
        .with_max_pixels(Some(MAX_PIXELS));
    let pixels = heic_rs::decode(bytes, &options).map_err(|_| TransformError::HeicDecodeFailed)?;
    RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
        .ok_or(TransformError::HeicDecodeFailed)
}

pub(super) fn encode(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, TransformError> {
    if !(1..=100).contains(&quality) {
        return Err(TransformError::EncodeFailed);
    }
    let pixels = Image {
        width: image.width(),
        height: image.height(),
        layout: PixelLayout::Rgba8,
        data: image.to_rgba8().into_raw(),
    };
    heic_rs::encode(&pixels, &EncodeOptions::lossy(quality))
        .map_err(|_| TransformError::EncodeFailed)
}
