use std::{borrow::Cow, collections::HashMap, io::Read};

use color_quant::NeuQuant;
use gif::{DecodeOptions, Encoder, Frame, MemoryLimit};
use image::{DynamicImage, Rgba, RgbaImage};

use super::transform::{settings::MAX_DIMENSION, TransformError};

const MAX_PIXELS: u64 = 64_000_000;
const MAX_COLORS: usize = 256;
const REDUCED_COLORS: usize = 128;

pub(super) fn within_limits(width: u32, height: u32) -> bool {
    i64::from(width.max(height)) <= MAX_DIMENSION
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

#[derive(Debug)]
pub(super) enum Error {
    Animated,
    Invalid,
    TooLarge,
}

impl From<gif::DecodingError> for Error {
    fn from(_: gif::DecodingError) -> Self {
        Self::Invalid
    }
}

pub(super) struct Still {
    pub dimensions: (u32, u32),
    left: u32,
    top: u32,
    width: usize,
    background: Rgba<u8>,
    palette: Vec<Rgba<u8>>,
    indices: Vec<u8>,
}

impl Still {
    pub fn read(input: impl Read) -> Result<Self, Error> {
        let mut options = DecodeOptions::new();
        options.check_frame_consistency(true);
        options.set_memory_limit(MemoryLimit::Bytes(MAX_PIXELS.try_into().unwrap()));
        let mut decoder = options.read_info(input)?;
        let dimensions = (u32::from(decoder.width()), u32::from(decoder.height()));
        if !within_limits(dimensions.0, dimensions.1) {
            return Err(Error::TooLarge);
        }
        let frame = decoder.next_frame_info()?.ok_or(Error::Invalid)?;
        if frame.width == 0 || frame.height == 0 {
            return Err(Error::Invalid);
        }
        let (left, top, width) = (
            u32::from(frame.left),
            u32::from(frame.top),
            usize::from(frame.width),
        );
        let transparent = frame.transparent;
        let mut palette: Vec<_> = decoder
            .palette()?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[r, g, b]| Rgba([r, g, b, 255]))
            .collect();
        let background = if let Some(index) = transparent {
            *palette.get_mut(usize::from(index)).ok_or(Error::Invalid)? = Rgba([0; 4]);
            Rgba([0; 4])
        } else {
            decoder
                .bg_color()
                .and_then(|index| decoder.global_palette()?.as_chunks::<3>().0.get(index))
                .map_or(Rgba([0; 4]), |&[r, g, b]| Rgba([r, g, b, 255]))
        };
        let mut indices = vec![0; decoder.buffer_size()];
        decoder.read_into_buffer(&mut indices)?;
        // A second frame is animated even with zero delay and no loop extension.
        if decoder.next_frame_info()?.is_some() {
            return Err(Error::Animated);
        }
        if indices.iter().any(|&i| usize::from(i) >= palette.len()) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            dimensions,
            left,
            top,
            width,
            background,
            palette,
            indices,
        })
    }

    pub fn decode(self) -> DynamicImage {
        let (width, height) = self.dimensions;
        let mut image = RgbaImage::from_pixel(width, height, self.background);
        for (y, row) in self.indices.chunks_exact(self.width).enumerate() {
            for (x, &index) in row.iter().enumerate() {
                image.put_pixel(
                    self.left + x as u32,
                    self.top + y as u32,
                    self.palette[usize::from(index)],
                );
            }
        }
        DynamicImage::ImageRgba8(image)
    }
}

// GIF has one transparent index. Canonicalize hidden RGB and threshold partial alpha.
fn gif_pixel([r, g, b, alpha]: [u8; 4]) -> [u8; 4] {
    if alpha < 128 {
        [0; 4]
    } else {
        [r, g, b, 255]
    }
}

struct Indexed {
    palette: Vec<u8>,
    transparent: Option<u8>,
    indices: Vec<u8>,
}

impl Indexed {
    fn exact(
        pixels: &[[u8; 4]],
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Self>, TransformError> {
        let mut colors = HashMap::new();
        let mut palette = Vec::new();
        let mut transparent = None;
        let mut indices = Vec::with_capacity(pixels.len());
        for (offset, &pixel) in pixels.iter().enumerate() {
            if offset % 65536 == 0 && should_cancel() {
                return Err(TransformError::Cancelled);
            }
            let pixel = gif_pixel(pixel);
            let index = match colors.get(&pixel) {
                Some(&index) => index,
                None => {
                    if colors.len() == MAX_COLORS {
                        return Ok(None);
                    }
                    let index = colors.len() as u8;
                    colors.insert(pixel, index);
                    palette.extend_from_slice(&pixel[..3]);
                    if pixel[3] == 0 {
                        transparent = Some(index);
                    }
                    index
                }
            };
            indices.push(index);
        }
        Ok(Some(Self {
            palette,
            transparent,
            indices,
        }))
    }

    fn quantized(
        pixels: &[[u8; 4]],
        limit: usize,
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<Self, TransformError> {
        // Never let the quantizer map an opaque pixel to the transparency index.
        let opaque = pixels.iter().copied().map(gif_pixel).filter(|p| p[3] != 0);
        let count = opaque.clone().count();
        let transparent = (count < pixels.len()).then_some((limit - 1) as u8);
        let colors = limit - usize::from(transparent.is_some());
        // Bound training memory even when converting a large photograph.
        let samples: Vec<_> = opaque.step_by(count.div_ceil(1_000_000).max(1)).collect();
        if should_cancel() {
            return Err(TransformError::Cancelled);
        }
        let sample_factor = if samples.len() < 10_000 { 1 } else { 10 };
        let quantizer = NeuQuant::new(sample_factor, colors, samples.as_flattened());
        let mut palette = quantizer.color_map_rgb();
        if transparent.is_some() {
            palette.extend_from_slice(&[0; 3]);
        }
        let mut indices = Vec::with_capacity(pixels.len());
        for (offset, pixel) in pixels.iter().enumerate() {
            if offset % 65536 == 0 && should_cancel() {
                return Err(TransformError::Cancelled);
            }
            let pixel = gif_pixel(*pixel);
            indices.push(if pixel[3] == 0 {
                (limit - 1) as u8
            } else {
                quantizer.index_of(&pixel) as u8
            });
        }
        Ok(Self {
            palette,
            transparent,
            indices,
        })
    }

    fn write(self, width: u16, height: u16) -> Result<Vec<u8>, gif::EncodingError> {
        let mut encoder = Encoder::new(Vec::new(), width, height, &self.palette)?;
        encoder.write_frame(&Frame {
            width,
            height,
            transparent: self.transparent,
            buffer: Cow::Owned(self.indices),
            ..Frame::default()
        })?;
        encoder.into_inner()
    }
}

pub(super) fn encode(
    image: &DynamicImage,
    maximum: bool,
    should_cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, TransformError> {
    if !within_limits(image.width(), image.height()) {
        return Err(TransformError::GifSizeLimit);
    }
    if should_cancel() {
        return Err(TransformError::Cancelled);
    }
    let rgba = image
        .as_rgba8()
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(image.to_rgba8()));
    let pixels = rgba.as_raw().as_chunks::<4>().0;
    let indexed = match Indexed::exact(pixels, should_cancel)? {
        Some(indexed) => indexed,
        None => Indexed::quantized(pixels, MAX_COLORS, should_cancel)?,
    };
    let reduce = maximum && indexed.palette.len() / 3 > REDUCED_COLORS;
    let write = |indexed: Indexed| {
        indexed
            .write(image.width() as u16, image.height() as u16)
            .map_err(|_| TransformError::EncodeFailed)
    };
    let standard = write(indexed)?;
    if reduce {
        let smaller = write(Indexed::quantized(pixels, REDUCED_COLORS, should_cancel)?)?;
        if smaller.len() < standard.len() {
            return Ok(smaller);
        }
    }
    Ok(standard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_palette_and_frame_offset_use_the_logical_canvas() {
        let mut encoder = Encoder::new(Vec::new(), 4, 3, &[30, 60, 90, 0, 0, 0]).unwrap();
        encoder
            .write_frame(&Frame {
                width: 2,
                height: 1,
                left: 1,
                top: 1,
                palette: Some(vec![255, 0, 0, 0, 255, 0]),
                buffer: Cow::Borrowed(&[1, 0]),
                ..Frame::default()
            })
            .unwrap();
        let bytes = encoder.into_inner().unwrap();
        let image = Still::read(&bytes[..]).unwrap().decode().into_rgba8();
        assert_eq!(image.dimensions(), (4, 3));
        assert_eq!(image.get_pixel(0, 0).0, [30, 60, 90, 255]);
        assert_eq!(image.get_pixel(1, 1).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(2, 1).0, [255, 0, 0, 255]);
    }

    #[test]
    fn interlaced_rows_are_decoded_in_display_order() {
        let mut encoder = Encoder::new(Vec::new(), 1, 8, &[0, 0, 0, 255, 255, 255]).unwrap();
        // The four passes store rows in order 0, 4, 2, 6, 1, 3, 5, 7.
        encoder
            .write_frame(&Frame {
                width: 1,
                height: 8,
                interlaced: true,
                buffer: Cow::Borrowed(&[0, 0, 0, 0, 1, 1, 1, 1]),
                ..Frame::default()
            })
            .unwrap();
        let bytes = encoder.into_inner().unwrap();
        let image = Still::read(&bytes[..]).unwrap().decode().into_rgba8();
        for y in 0..8 {
            assert_eq!(image.get_pixel(0, y)[0], if y % 2 == 0 { 0 } else { 255 });
        }
    }

    #[test]
    fn binary_alpha_keeps_opaque_black_distinct_from_transparency() {
        let pixels =
            RgbaImage::from_fn(4, 1, |x, _| Rgba([0, 0, 0, [0, 127, 128, 255][x as usize]]));
        let bytes = encode(&pixels.into(), false, &|| false).unwrap();
        let image = Still::read(&bytes[..]).unwrap().decode().into_rgba8();
        assert_eq!(
            image.pixels().map(|p| p[3]).collect::<Vec<_>>(),
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn quantizing_many_colors_reserves_transparency_and_supports_cancellation() {
        let input = DynamicImage::ImageRgba8(RgbaImage::from_fn(128, 64, |x, y| {
            Rgba([
                x as u8,
                y as u8,
                (x * y) as u8,
                if x == 0 { 0 } else { 255 },
            ])
        }));
        assert_eq!(
            encode(&input, false, &|| true),
            Err(TransformError::Cancelled)
        );
        let bytes = encode(&input, false, &|| false).unwrap();
        let still = Still::read(&bytes[..]).unwrap();
        assert_eq!(still.palette.len(), 256);
        for (x, _, pixel) in still.decode().into_rgba8().enumerate_pixels() {
            assert_eq!(pixel[3], if x == 0 { 0 } else { 255 });
        }
    }

    #[test]
    fn maximum_only_uses_a_reduced_palette_when_smaller() {
        let input = DynamicImage::ImageRgba8(RgbaImage::from_fn(256, 1, |x, _| {
            Rgba([x as u8, 0, 50, 255])
        }));
        let standard = encode(&input, false, &|| false).unwrap();
        assert_eq!(Still::read(&standard[..]).unwrap().decode(), input);
        let maximum = encode(&input, true, &|| false).unwrap();
        assert!(maximum.len() < standard.len());
        assert_eq!(Still::read(&maximum[..]).unwrap().palette.len(), 128);
    }
}
