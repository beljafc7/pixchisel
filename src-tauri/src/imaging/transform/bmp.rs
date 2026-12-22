use std::{borrow::Cow, collections::HashMap};

use image::{codecs::bmp::BmpEncoder, DynamicImage, ExtendedColorType, RgbImage};

use super::{
    encode::quantize_rgba,
    resolution::{PhysicalResolution, ResolutionUnit},
    TransformError,
};

pub(super) fn encode_bmp(
    image: &DynamicImage,
    quality: u8,
    resolution: Option<PhysicalResolution>,
    should_cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, TransformError> {
    let mut bytes = Vec::new();
    let mut encoder = BmpEncoder::new(&mut bytes);
    let (width, height) = (image.width(), image.height());

    // Indexed BMP has no portable alpha channel. Keep transparent pixels in BMP V4.
    let rgba = image.color().has_alpha().then(|| {
        image
            .as_rgba8()
            .map(Cow::Borrowed)
            .unwrap_or_else(|| Cow::Owned(image.to_rgba8()))
    });
    if let Some(rgba) = rgba.filter(|pixels| pixels.pixels().any(|pixel| pixel[3] != 255)) {
        encoder.encode(&rgba, width, height, ExtendedColorType::Rgba8)
    } else {
        let rgb = image
            .as_rgb8()
            .map(Cow::Borrowed)
            .unwrap_or_else(|| Cow::Owned(image.to_rgb8()));
        if let Some(indexed) = smaller_palette(&rgb, quality, should_cancel)? {
            encoder.encode_with_palette(
                &indexed.indices,
                width,
                height,
                ExtendedColorType::L8,
                Some(&indexed.colors),
            )
        } else {
            encoder.encode(&rgb, width, height, ExtendedColorType::Rgb8)
        }
    }
    .map_err(|_| TransformError::EncodeFailed)?;

    // The encoder leaves both pixels-per-meter fields at zero.
    if let Some(PhysicalResolution {
        horizontal,
        vertical,
        unit: ResolutionUnit::Meters,
    }) = resolution
    {
        bytes[38..42].copy_from_slice(&horizontal.to_le_bytes());
        bytes[42..46].copy_from_slice(&vertical.to_le_bytes());
    }
    Ok(bytes)
}

struct IndexedBmp {
    indices: Vec<u8>,
    colors: Vec<[u8; 3]>,
}

fn smaller_palette(
    rgb: &RgbImage,
    quality: u8,
    should_cancel: &dyn Fn() -> bool,
) -> Result<Option<IndexedBmp>, TransformError> {
    // Convert and Resize use true color. Compress tries lossless indexing first.
    if quality > 82 {
        return Ok(None);
    }
    let width = u64::from(rgb.width());
    let saved_per_row = (width * 3).next_multiple_of(4) - width.next_multiple_of(4);
    let palette_budget = saved_per_row * u64::from(rgb.height());
    let mut lookup = HashMap::new();
    let mut colors = Vec::new();
    let mut indices = Vec::with_capacity(rgb.len() / 3);
    for (index, pixel) in rgb.pixels().enumerate() {
        if index % 16_384 == 0 && should_cancel() {
            return Err(TransformError::Cancelled);
        }
        if let Some(&entry) = lookup.get(&pixel.0) {
            indices.push(entry);
            continue;
        }
        if (colors.len() + 1).min(256) as u64 * 4 >= palette_budget {
            return Ok(None);
        }
        if colors.len() == 256 {
            if quality >= 82 {
                return Ok(None);
            }
            // Maximum can trade color fidelity for size on opaque images.
            drop(indices);
            let rgba = image::buffer::ConvertBuffer::convert(rgb);
            let (quantizer, indices) = quantize_rgba(&rgba, should_cancel)?;
            let colors = quantizer.color_map_rgb().as_chunks::<3>().0.to_vec();
            return Ok(Some(IndexedBmp { indices, colors }));
        }
        let entry = colors.len() as u8;
        colors.push(pixel.0);
        lookup.insert(pixel.0, entry);
        indices.push(entry);
    }
    Ok(Some(IndexedBmp { indices, colors }))
}
