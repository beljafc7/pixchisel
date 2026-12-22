use std::io::{Cursor, Read, Seek, SeekFrom};

use image::{
    codecs::{
        ico::{IcoDecoder, IcoEncoder, IcoFrame},
        png::PngDecoder,
    },
    DynamicImage, ExtendedColorType, GenericImageView, ImageDecoder, Limits,
};

use super::transform::TransformError;

pub(super) const MAX_SIDE: u32 = 256;
const MAX_ENTRIES: usize = 64;
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug)]
pub(super) enum Error {
    Invalid,
    TooLarge,
    Unsupported,
}

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Invalid
    }
}

impl From<image::ImageError> for Error {
    fn from(_: image::ImageError) -> Self {
        Self::Invalid
    }
}

pub(super) struct Icon {
    pub images: Vec<DynamicImage>,
    primary: usize,
}

impl Icon {
    pub fn read(mut input: impl Read + Seek) -> Result<Self, Error> {
        let length = input.seek(SeekFrom::End(0))?;
        if length > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        input.rewind()?;
        let mut header = [0; 6];
        input.read_exact(&mut header)?;
        let count = usize::from(u16::from_le_bytes([header[4], header[5]]));
        if header[..4] != [0, 0, 1, 0] || count == 0 {
            return Err(Error::Invalid);
        }
        if count > MAX_ENTRIES {
            return Err(Error::TooLarge);
        }

        let mut directory = vec![0; count * 16];
        input.read_exact(&mut directory)?;
        let start = (header.len() + directory.len()) as u64;
        let mut images = Vec::with_capacity(count);
        let mut primary = 0;
        let mut best = (0, 0);
        let mut remaining = MAX_BYTES;
        for entry in directory.as_chunks::<16>().0 {
            let dimension = |n: u8| if n == 0 { MAX_SIDE } else { u32::from(n) };
            let (width, height) = (dimension(entry[0]), dimension(entry[1]));
            let depth = u16::from_le_bytes([entry[6], entry[7]]);
            let size = u64::from(u32::from_le_bytes(entry[8..12].try_into().unwrap()));
            let offset = u64::from(u32::from_le_bytes(entry[12..16].try_into().unwrap()));
            if offset < start || size < 8 || offset + size > length {
                return Err(Error::Invalid);
            }
            // Entries may share payloads. Bound the total work even for repeated offsets.
            remaining = remaining.checked_sub(size).ok_or(Error::TooLarge)?;
            input.seek(SeekFrom::Start(offset))?;
            let mut data = vec![0; size as usize];
            input.read_exact(&mut data)?;
            let image = decode_entry(data, width, height)?;
            let score = (width * height, depth);
            if score > best {
                primary = images.len();
                best = score;
            }
            images.push(image);
        }
        Ok(Self { images, primary })
    }

    pub fn primary(&self) -> &DynamicImage {
        &self.images[self.primary]
    }

    pub fn into_primary(mut self) -> DynamicImage {
        self.images.swap_remove(self.primary)
    }
}

fn decode_entry(mut data: Vec<u8>, width: u32, height: u32) -> Result<DynamicImage, Error> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut limits = Limits::default();
        limits.max_image_width = Some(width);
        limits.max_image_height = Some(height);
        limits.max_alloc = Some(MAX_BYTES);
        let decoder = PngDecoder::with_limits(Cursor::new(data), limits)?;
        if decoder.dimensions() != (width, height) {
            return Err(Error::Invalid);
        }
        if decoder.is_apng()?
            || decoder.color_type().bytes_per_pixel() > decoder.color_type().channel_count()
        {
            return Err(Error::Unsupported);
        }
        return Ok(DynamicImage::from_decoder(decoder)?);
    }

    // Older 32-bit DIBs leave the alpha byte unused and supply an AND mask.
    // In that case let the mask alone decide which pixels are transparent.
    if data.starts_with(&40u32.to_le_bytes()) && data.get(14..20) == Some(&[32, 0, 0, 0, 0, 0]) {
        let end = 40 + (width * height * 4) as usize;
        let mask = (width.div_ceil(32) * 4 * height) as usize;
        if data.len() == end + mask && data[40..end].as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
            for pixel in data[40..end].as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
    }

    // Isolate this DIB so the ICO decoder applies its mask without selecting another size.
    let frame = IcoFrame::with_encoded(data, width, height, ExtendedColorType::Rgba8)?;
    let mut single = Vec::new();
    IcoEncoder::new(&mut single).encode_images(&[frame])?;
    let decoder = IcoDecoder::new(Cursor::new(single))?;
    if decoder.dimensions() != (width, height) {
        return Err(Error::Invalid);
    }
    Ok(DynamicImage::from_decoder(decoder)?)
}

pub(super) fn encode(
    images: &[DynamicImage],
    maximum: bool,
    should_cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, TransformError> {
    let mut frames = Vec::with_capacity(images.len());
    let presets: &[u8] = if maximum { &[2, 4] } else { &[2] };
    for image in images {
        if should_cancel() {
            return Err(TransformError::Cancelled);
        }
        let (width, height) = image.dimensions();
        if width.max(height) > MAX_SIDE {
            return Err(TransformError::IcoSizeLimit);
        }
        let rgba = image.to_rgba8();
        let mut png = super::transform::encode_lossless_png(&rgba, width, height, None)?;
        // Keep a 32-bit RGBA PNG even for fully opaque or monochrome icons.
        for &preset in presets {
            if should_cancel() {
                return Err(TransformError::Cancelled);
            }
            let mut options = oxipng::Options::from_preset(preset);
            options.color_type_reduction = false;
            options.grayscale_reduction = false;
            options.bit_depth_reduction = false;
            options.optimize_alpha = false;
            let candidate = oxipng::optimize_from_memory(&png, &options)
                .map_err(|_| TransformError::EncodeFailed)?;
            if candidate.len() < png.len() {
                png = candidate;
            }
        }
        frames.push(
            IcoFrame::with_encoded(png, width, height, ExtendedColorType::Rgba8)
                .map_err(|_| TransformError::EncodeFailed)?,
        );
    }
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes)
        .encode_images(&frames)
        .map_err(|_| TransformError::EncodeFailed)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn legacy_bitmap_mask_preserves_visible_pixels_with_unused_alpha() {
        let mut dib = vec![0; 40];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2u32.to_le_bytes());
        dib[8..12].copy_from_slice(&2u32.to_le_bytes());
        dib[12] = 1;
        dib[14] = 32;
        dib.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);
        dib.extend_from_slice(&[0x40, 0, 0, 0]);
        let pixels = decode_entry(dib, 2, 1).unwrap().into_rgba8();
        assert_eq!(pixels.get_pixel(0, 0).0, [30, 20, 10, 255]);
        assert_eq!(pixels.get_pixel(1, 0)[3], 0);
    }

    #[test]
    fn malformed_entries_are_rejected_even_when_the_largest_image_is_valid() {
        let mut bytes = encode(
            &[
                DynamicImage::new_rgba8(16, 16),
                DynamicImage::new_rgba8(4, 4),
            ],
            false,
            &|| false,
        )
        .unwrap();
        for (offset, value) in [(4, 0), (4, 65), (22, 7), (34, 0)] {
            let mut invalid = bytes.clone();
            invalid[offset] = value;
            assert!(Icon::read(Cursor::new(invalid)).is_err());
        }
        bytes.pop();
        assert!(Icon::read(Cursor::new(bytes)).is_err());
    }

    #[test]
    fn ico_presets_preserve_order_and_every_channel_and_respect_cancellation() {
        let images = [32, 256, 16].map(|side| {
            DynamicImage::ImageRgba8(RgbaImage::from_fn(side, side, |x, y| {
                Rgba([x as u8, 100, 200, y as u8])
            }))
        });
        let standard = encode(&images, false, &|| false).unwrap();
        let maximum = encode(&images, true, &|| false).unwrap();
        assert!(maximum.len() <= standard.len());
        for bytes in [standard, maximum] {
            let icon = Icon::read(Cursor::new(bytes)).unwrap();
            assert_eq!(icon.primary().dimensions(), (256, 256));
            assert_eq!(icon.images, images);
        }
        assert_eq!(
            encode(&images, true, &|| true),
            Err(TransformError::Cancelled)
        );
    }
}
