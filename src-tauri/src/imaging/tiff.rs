use std::{
    fs::File,
    io::{BufReader, Cursor, Seek},
};

use image::{codecs::tiff::TiffDecoder, metadata::Orientation, DynamicImage, ImageDecoder};
use tiff::{
    decoder::{ifd::Value, Decoder},
    encoder::{colortype, Compression, DeflateLevel, Predictor, Rational, TiffEncoder, TiffValue},
    tags::{ExtraSamples, ResolutionUnit, Tag},
    ColorType, TiffError, TiffResult,
};

use super::transform::{settings::MAX_DIMENSION, TransformError};

type Reader = BufReader<File>;
pub(super) const MAX_PIXELS: u64 = 64_000_000;

#[derive(Debug)]
pub(super) enum Error {
    MultipleImages,
    Unsupported,
    Invalid,
    TooLarge,
}

impl From<TiffError> for Error {
    fn from(error: TiffError) -> Self {
        match error {
            TiffError::UnsupportedError(_) => Self::Unsupported,
            TiffError::LimitsExceeded => Self::TooLarge,
            _ => Self::Invalid,
        }
    }
}

#[derive(Clone)]
pub(super) struct Density {
    unit: ResolutionUnit,
    x: Rational,
    y: Rational,
}

pub(super) struct Page {
    decoder: TiffDecoder<Reader>,
    orientation: Orientation,
    associated_alpha: bool,
    pub dimensions: (u32, u32),
    pub requires_copy: bool,
    pub density: Option<Density>,
}

impl Page {
    pub fn read(mut reader: Reader) -> Result<Self, Error> {
        // Inspect the directory on the same file handle used for pixel decoding.
        let mut tags = Decoder::new(&mut reader)?;
        if tags.more_images() || tags.image_ifd().find_entry(Tag::SubIfd).is_some() {
            return Err(Error::MultipleImages);
        }
        let (w, h) = tags.dimensions()?;
        if w == 0 || h == 0 {
            return Err(Error::Invalid);
        }
        if w > MAX_DIMENSION as u32
            || h > MAX_DIMENSION as u32
            || u64::from(w) * u64::from(h) > MAX_PIXELS
        {
            return Err(Error::TooLarge);
        }
        let color = tags.colortype()?;
        let depth = match color {
            ColorType::Gray(bits @ (1 | 8 | 16))
            | ColorType::RGB(bits @ (8 | 16))
            | ColorType::RGBA(bits @ (8 | 16))
            | ColorType::CMYK(bits @ (8 | 16)) => bits,
            _ => return Err(Error::Unsupported),
        };
        let extra = tags
            .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)?
            .unwrap_or_default();
        if extra.len() > 1 || (!extra.is_empty() && !matches!(color, ColorType::RGBA(_))) {
            return Err(Error::Unsupported);
        }
        let associated_alpha = extra.first() == Some(&ExtraSamples::AssociatedAlpha.to_u16());
        // TIFF color profiles and Photoshop layer data are not reproduced by the pixel encoder.
        let requires_copy = depth > 8
            || matches!(color, ColorType::CMYK(_))
            || associated_alpha
            || extra.contains(&0)
            || tags.image_ifd().find_entry(Tag::IccProfile).is_some()
            || tags.image_ifd().find_entry(Tag::Unknown(37724)).is_some();
        let mut density = read_density(&mut tags);
        reader.rewind().map_err(|_| Error::Invalid)?;
        let mut decoder = TiffDecoder::new(reader).map_err(|_| Error::Unsupported)?;
        decoder
            .set_limits(image::Limits::default())
            .map_err(|_| Error::TooLarge)?;
        let orientation = decoder.orientation().map_err(|_| Error::Invalid)?;
        let dimensions = match orientation {
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH => {
                if let Some(d) = &mut density {
                    std::mem::swap(&mut d.x, &mut d.y);
                }
                (h, w)
            }
            _ => (w, h),
        };
        Ok(Self {
            decoder,
            dimensions,
            orientation,
            associated_alpha,
            requires_copy,
            density,
        })
    }

    pub fn decode(self) -> Result<DynamicImage, TransformError> {
        let mut image = DynamicImage::from_decoder(self.decoder)
            .map_err(|_| TransformError::TiffDecodeFailed)?;
        if self.associated_alpha {
            match &mut image {
                DynamicImage::ImageRgba8(pixels) => unpremultiply(pixels.as_mut(), u8::MAX),
                DynamicImage::ImageRgba16(pixels) => unpremultiply(pixels.as_mut(), u16::MAX),
                _ => return Err(TransformError::TiffDecodeFailed),
            }
        }
        image.apply_orientation(self.orientation);
        Ok(image)
    }
}

// DynamicImage uses straight alpha. Undo TIFF's associated alpha before conversion.
fn unpremultiply<T: Copy + Into<u64> + TryFrom<u64>>(samples: &mut [T], maximum: T) {
    let max = maximum.into();
    for pixel in samples.as_chunks_mut::<4>().0 {
        let alpha = pixel[3].into();
        if alpha > 0 && alpha < max {
            for channel in &mut pixel[..3] {
                let value = ((*channel).into() * max + alpha / 2) / alpha;
                *channel = T::try_from(value).unwrap_or(maximum);
            }
        }
    }
}

fn read_density(tags: &mut Decoder<&mut Reader>) -> Option<Density> {
    let unit = ResolutionUnit::from_u16(
        tags.find_tag_unsigned(Tag::ResolutionUnit)
            .ok()?
            .unwrap_or(2),
    )?;
    let mut rational = |tag| match tags.get_tag(tag).ok()? {
        Value::Rational(n, d) if n > 0 && d > 0 => Some(Rational { n, d }),
        _ => None,
    };
    Some(Density {
        unit,
        x: rational(Tag::XResolution)?,
        y: rational(Tag::YResolution)?,
    })
}

pub(super) fn encode(
    image: &DynamicImage,
    maximum: bool,
    density: Option<&Density>,
    should_cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, TransformError> {
    let candidate = |level, predictor| {
        if should_cancel() {
            return Err(TransformError::Cancelled);
        }
        compress(image, density, level, predictor).map_err(|_| TransformError::EncodeFailed)
    };
    let mut best = candidate(DeflateLevel::Balanced, Predictor::Horizontal)?;
    if maximum {
        for predictor in [Predictor::Horizontal, Predictor::None] {
            let bytes = candidate(DeflateLevel::Best, predictor)?;
            if bytes.len() < best.len() {
                best = bytes;
            }
        }
    }
    Ok(best)
}

fn compress(
    image: &DynamicImage,
    density: Option<&Density>,
    level: DeflateLevel,
    predictor: Predictor,
) -> TiffResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = TiffEncoder::new(Cursor::new(&mut bytes))?
        .with_compression(Compression::Deflate(level))
        .with_predictor(predictor);
    let size = (image.width(), image.height());
    match image {
        DynamicImage::ImageLuma8(p) => write::<colortype::Gray8>(&mut encoder, size, p, density),
        DynamicImage::ImageLuma16(p) => write::<colortype::Gray16>(&mut encoder, size, p, density),
        DynamicImage::ImageRgb8(p) => write::<colortype::RGB8>(&mut encoder, size, p, density),
        DynamicImage::ImageRgb16(p) => write::<colortype::RGB16>(&mut encoder, size, p, density),
        DynamicImage::ImageRgba8(p) => write::<colortype::RGBA8>(&mut encoder, size, p, density),
        DynamicImage::ImageRgba16(p) => write::<colortype::RGBA16>(&mut encoder, size, p, density),
        DynamicImage::ImageLumaA16(_) => {
            write::<colortype::RGBA16>(&mut encoder, size, &image.to_rgba16(), density)
        }
        _ => write::<colortype::RGBA8>(&mut encoder, size, &image.to_rgba8(), density),
    }?;
    Ok(bytes)
}

fn write<C: colortype::ColorType>(
    encoder: &mut TiffEncoder<Cursor<&mut Vec<u8>>>,
    (width, height): (u32, u32),
    pixels: &[C::Inner],
    density: Option<&Density>,
) -> TiffResult<()>
where
    [C::Inner]: TiffValue,
{
    let mut page = encoder.new_image::<C>(width, height)?;
    if C::BITS_PER_SAMPLE.len() == 4 {
        page.encoder().write_tag(
            Tag::ExtraSamples,
            &[ExtraSamples::UnassociatedAlpha.to_u16()][..],
        )?;
    }
    if let Some(d) = density {
        page.resolution_unit(d.unit);
        page.x_resolution(d.x.clone());
        page.y_resolution(d.y.clone());
    }
    page.write_data(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn associated_alpha_is_converted_to_straight_alpha_at_each_depth() {
        let mut eight = [50, 25, 0, 128, 12, 34, 56, 255];
        unpremultiply(&mut eight, u8::MAX);
        assert_eq!(eight, [100, 50, 0, 128, 12, 34, 56, 255]);
        let mut sixteen = [20000, 1000, 0, 32768];
        unpremultiply(&mut sixteen, u16::MAX);
        // 32768 is slightly more than half of 65535.
        assert_eq!(sixteen, [39999, 2000, 0, 32768]);
    }

    #[test]
    fn maximum_checks_cancellation_between_candidates() {
        let calls = std::cell::Cell::new(0);
        let result = encode(&DynamicImage::new_rgb8(32, 16), true, None, &|| {
            calls.set(calls.get() + 1);
            calls.get() == 2
        });
        assert_eq!(result.unwrap_err(), TransformError::Cancelled);
    }
}
