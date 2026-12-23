use std::io::{BufRead, Read};

use heic_rs::boxes::BoxIter;
use image::{metadata::Orientation, DynamicImage};

use super::{
    avif, heic,
    inspect::SupportedImageFormat,
    transform::{settings::MAX_DIMENSION, TransformError},
};

// Both codecs require the whole container. Bound compressed and decoded data separately.
const MAX_BYTES: u64 = 128 * 1024 * 1024;
pub(super) const MAX_PIXELS: u64 = 64_000_000;

#[derive(Debug)]
pub(super) enum Error {
    Read(std::io::Error),
    Invalid,
    Unsupported,
    TooLarge,
}

pub(super) struct Photo {
    bytes: Vec<u8>,
    pub format: SupportedImageFormat,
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
        && matches!(
            header.get(8..12),
            Some(b"heic" | b"heix" | b"mif1" | b"avif" | b"avis")
        )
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
        let header = BoxIter::new(&bytes).find(b"ftyp")?.ok_or(Error::Invalid)?;
        let brands = heifer_isobmff::boxes::FileType::parse(header.payload)?;
        // A sequence may also contain a valid still poster. Never flatten it on export.
        if brands.has_brand(b"avis") || BoxIter::new(&bytes).find(b"moov")?.is_some() {
            return Err(Error::Unsupported);
        }
        if brands.has_brand(b"avif") {
            avif::inspect(bytes)
        } else {
            heic::inspect(bytes)
        }
    }

    pub fn new(
        bytes: Vec<u8>,
        format: SupportedImageFormat,
        width: u32,
        height: u32,
        orientation: Orientation,
        requires_copy: bool,
    ) -> Result<Self, Error> {
        if width == 0 || height == 0 {
            return Err(Error::Invalid);
        }
        if !within_limits(width, height) {
            return Err(Error::TooLarge);
        }
        let dimensions = match orientation {
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH => (height, width),
            _ => (width, height),
        };
        Ok(Self {
            bytes,
            format,
            dimensions,
            requires_copy,
            orientation,
        })
    }

    pub fn decode(self) -> Result<DynamicImage, TransformError> {
        let rgba = match self.format {
            SupportedImageFormat::Heic => heic::decode(&self.bytes)?,
            SupportedImageFormat::Avif => avif::decode(&self.bytes)?,
            _ => return Err(TransformError::UnsupportedInputFormat),
        };
        let mut image = DynamicImage::ImageRgba8(rgba);
        image.apply_orientation(self.orientation);
        if (image.width(), image.height()) != self.dimensions {
            return Err(TransformError::DecodeFailed);
        }
        Ok(image)
    }
}
