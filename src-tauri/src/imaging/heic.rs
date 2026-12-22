use std::io::{BufRead, Read};

use heic_rs::{
    boxes::BoxIter, context::Context, meta::iref::RefKind, Brand, DecodeOptions, EncodeOptions,
    Image, PixelLayout, Transform,
};
use image::{metadata::Orientation, DynamicImage, RgbaImage};

use super::transform::{settings::MAX_DIMENSION, TransformError};

// The codec needs the whole container in memory. Bound compressed and decoded data separately.
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PIXELS: u64 = 64_000_000;

#[derive(Debug)]
pub(super) enum Error {
    Read(std::io::Error),
    Invalid,
    Unsupported,
    TooLarge,
}

impl From<heic_rs::Error> for Error {
    fn from(error: heic_rs::Error) -> Self {
        match error {
            heic_rs::Error::Unsupported(_) => Self::Unsupported,
            heic_rs::Error::PixelLimit { .. } => Self::TooLarge,
            _ => Self::Invalid,
        }
    }
}

pub(super) struct Photo {
    bytes: Vec<u8>,
    pub dimensions: (u32, u32),
    pub requires_copy: bool,
    orientation: Orientation,
}

pub(super) fn within_limits(width: u32, height: u32) -> bool {
    width <= MAX_DIMENSION as u32
        && height <= MAX_DIMENSION as u32
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

pub(super) fn is_candidate(header: &[u8]) -> bool {
    header.get(4..8) == Some(b"ftyp")
        && matches!(header.get(8..12), Some(b"heic" | b"heix" | b"mif1"))
}

impl Photo {
    pub fn read(reader: &mut impl BufRead) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(Error::Read)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        let context = Context::open(&bytes)?;
        // A grid of tiles is one photo. Never silently flatten a collection or a movie.
        if !matches!(context.brand(), Brand::Heic | Brand::Heix | Brand::Mif1)
            || context.images().len() != 1
            || BoxIter::new(&bytes).find(b"moov")?.is_some()
        {
            return Err(Error::Unsupported);
        }
        let info = heic_rs::probe(&bytes)?;
        if !within_limits(info.coded_width, info.coded_height)
            || !within_limits(info.width, info.height)
        {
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
        let dimensions = match orientation {
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH => (info.height, info.width),
            _ => (info.width, info.height),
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
        Ok(Self {
            bytes,
            dimensions,
            requires_copy,
            orientation,
        })
    }

    pub fn decode(self) -> Result<DynamicImage, TransformError> {
        let options = DecodeOptions::default()
            .with_layout(PixelLayout::Rgba8)
            .with_max_pixels(Some(MAX_PIXELS));
        let pixels =
            heic_rs::decode(&self.bytes, &options).map_err(|_| TransformError::HeicDecodeFailed)?;
        let rgba = RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
            .ok_or(TransformError::HeicDecodeFailed)?;
        let mut image = DynamicImage::ImageRgba8(rgba);
        image.apply_orientation(self.orientation);
        if (image.width(), image.height()) != self.dimensions {
            return Err(TransformError::HeicDecodeFailed);
        }
        Ok(image)
    }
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
