use heifer::{EncodeCodec, EncodeOptions, EncodeSpeed, HeifFile, Options};
use heifer_isobmff::boxes::{ColorInfo, Property};
use image::{metadata::Orientation, DynamicImage, RgbaImage};

use super::{
    heif::{within_limits, Error, Photo, MAX_PIXELS},
    inspect::SupportedImageFormat,
    transform::TransformError,
};

impl From<heifer_isobmff::Error> for Error {
    fn from(_: heifer_isobmff::Error) -> Self {
        Self::Invalid
    }
}

pub(super) fn inspect(bytes: Vec<u8>) -> Result<Photo, Error> {
    let file = HeifFile::parse(&bytes)?;
    let primary = file.primary_id;
    if file.top_level_image_ids().len() != 1 {
        return Err(Error::Unsupported);
    }
    // A renamed HEVC file can have an AVIF brand. Verify the actual coded items.
    let coded = match &file.primary_item()?.item_type.0 {
        b"av01" => std::slice::from_ref(&primary),
        b"grid" => file.referenced_items(primary, b"dimg"),
        _ => return Err(Error::Unsupported),
    };
    if coded.is_empty() {
        return Err(Error::Invalid);
    }
    let mut requires_copy = false;
    for &id in coded {
        if &file.item(id)?.item_type.0 != b"av01" {
            return Err(Error::Unsupported);
        }
        let config = file.av1_config(id)?.ok_or(Error::Invalid)?;
        requires_copy |= config.bit_depth > 8;
        if file
            .image_size(id)?
            .is_some_and(|(w, h)| !within_limits(w, h))
        {
            return Err(Error::TooLarge);
        }
    }
    let info = heifer::item_info(&file, primary).map_err(|_| Error::Invalid)?;
    let auxiliaries = heifer::item_auxiliary_images(&file, primary).map_err(|_| Error::Invalid)?;
    requires_copy |= info.bit_depth > 8
        || file.properties.iter().any(|p| {
            matches!(
                p,
                Property::Color(ColorInfo::Nclx {
                    transfer: 16 | 18,
                    ..
                })
            )
        })
        || file.items.iter().any(|item| &item.item_type.0 == b"tmap")
        // Only a single, identified 8-bit alpha plane survives re-encoding.
        || file.auxiliary_items(primary).len() != auxiliaries.len()
        || auxiliaries.len() > 1
        || auxiliaries.iter().any(|aux| !aux.is_alpha() || aux.bit_depth > 8);

    // The decoder applies container transforms before returning the pixels.
    let orientation = if file
        .item_properties(primary)?
        .any(|p| matches!(p, Property::Rotation(_) | Property::Mirror(_)))
    {
        Orientation::NoTransforms
    } else {
        file.exif(primary)?
            .as_deref()
            .and_then(Orientation::from_exif_chunk)
            .unwrap_or(Orientation::NoTransforms)
    };
    Photo::new(
        bytes,
        SupportedImageFormat::Avif,
        info.width,
        info.height,
        orientation,
        requires_copy,
    )
}

pub(super) fn decode(bytes: &[u8]) -> Result<RgbaImage, TransformError> {
    let options = Options::new()
        .with_max_threads(1)
        .with_max_pixels(MAX_PIXELS);
    let pixels =
        heifer::decode_srgb_rgba8(bytes, &options).map_err(|_| TransformError::AvifDecodeFailed)?;
    RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
        .ok_or(TransformError::AvifDecodeFailed)
}

pub(super) fn encode(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, TransformError> {
    if !(1..=100).contains(&quality) {
        return Err(TransformError::EncodeFailed);
    }
    let options = EncodeOptions::new()
        .with_codec(EncodeCodec::Av1)
        .with_max_threads(1)
        .with_speed(EncodeSpeed::Fast)
        .with_quality(quality);
    let encoded = match image {
        DynamicImage::ImageRgb8(rgb) => {
            heifer::encode_rgb8(rgb.width(), rgb.height(), rgb, &options)
        }
        DynamicImage::ImageRgba8(rgba) => {
            heifer::encode_rgba8(rgba.width(), rgba.height(), rgba, &options)
        }
        _ => heifer::encode_rgba8(image.width(), image.height(), &image.to_rgba8(), &options),
    };
    encoded.map_err(|_| TransformError::EncodeFailed)
}
