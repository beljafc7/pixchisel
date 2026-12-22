use std::{io::Read, sync::LazyLock};

use image::{DynamicImage, RgbaImage};
use resvg::{
    tiny_skia,
    usvg::{self, roxmltree},
};

use super::transform::TransformError;

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 16_777_216;
const MAX_SIDE: u32 = 16_384;
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

#[derive(Debug)]
pub(super) enum Error {
    Invalid,
    NotSvg,
    Unsupported,
    TooLarge,
}

pub(super) fn is_candidate(header: &[u8]) -> bool {
    header
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(header)
        .trim_ascii_start()
        .starts_with(b"<")
}

fn within_limits(width: u32, height: u32) -> bool {
    width.max(height) <= MAX_SIDE && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

pub(super) struct Drawing {
    tree: usvg::Tree,
    pub dimensions: (u32, u32),
}

impl Drawing {
    pub fn read(input: impl Read) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        input
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Invalid)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| Error::Invalid)?;
        let doc = roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                allow_dtd: false,
                nodes_limit: 100_000,
                ..Default::default()
            },
        )
        .map_err(|_| Error::Invalid)?;
        let root = doc.root_element().tag_name();
        if root.name() != "svg"
            || !matches!(root.namespace(), None | Some("http://www.w3.org/2000/svg"))
        {
            return Err(Error::NotSvg);
        }
        // Fail visibly instead of silently dropping linked content or animation.
        for node in doc.descendants().filter(|n| n.is_element()) {
            let name = node.tag_name().name();
            if matches!(
                name,
                "script" | "foreignObject" | "image" | "feImage" | "set" | "discard"
            ) || name.starts_with("animate")
                || node.attributes().any(|attr| {
                    attr.name().starts_with("on")
                        || (attr.name() == "href"
                            && name != "a"
                            && !attr.value().trim().starts_with('#'))
                })
            {
                return Err(Error::Unsupported);
            }
        }
        // usvg's default resolver can open local paths. Never resolve file or data URLs.
        let resolvers = usvg::Resolvers {
            font: &*FONTS,
            image_href: usvg::ImageHrefResolver {
                resolve_string: Box::new(|_, _, _| None),
                resolve_data: Box::new(|_, _, _, _| None),
            },
        };
        let options = usvg::Options {
            max_depth: 128,
            ..Default::default()
        };
        let tree =
            usvg::Tree::from_xmltree(&doc, &options, &resolvers).map_err(|_| Error::Invalid)?;
        let size = tree.size().to_int_size();
        let dimensions = (size.width(), size.height());
        if !within_limits(dimensions.0, dimensions.1) {
            return Err(Error::TooLarge);
        }
        Ok(Self { tree, dimensions })
    }

    pub fn thumbnail(&self, bound: u32) -> Result<DynamicImage, TransformError> {
        let mut size = self.tree.size().to_int_size();
        if size.width().max(size.height()) > bound {
            size = size.scale_to(tiny_skia::IntSize::from_wh(bound, bound).unwrap());
        }
        self.render(size.width(), size.height())
    }

    pub fn render(&self, width: u32, height: u32) -> Result<DynamicImage, TransformError> {
        if !within_limits(width, height) {
            return Err(TransformError::SvgSizeLimit);
        }
        let size = self.tree.size();
        let scale = tiny_skia::Transform::from_scale(
            width as f32 / size.width(),
            height as f32 / size.height(),
        );
        let mut pixels =
            tiny_skia::Pixmap::new(width, height).ok_or(TransformError::DecodeFailed)?;
        resvg::render(&self.tree, scale, &mut pixels.as_mut());
        // The raster encoders expect straight alpha.
        RgbaImage::from_raw(width, height, pixels.take_demultiplied())
            .map(DynamicImage::ImageRgba8)
            .ok_or(TransformError::DecodeFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_and_local_references_render_with_straight_alpha() {
        let drawing = Drawing::read(br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40">
          <defs>
            <linearGradient id="g"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>
            <rect id="tile" width="40" height="40" fill="url(#g)" opacity=".5"/>
          </defs>
          <use href="#tile"/>
        </svg>"##.as_slice()).unwrap();
        assert_eq!(drawing.dimensions, (80, 40));
        let image = drawing.render(160, 80).unwrap().into_rgba8();
        let pixel = image.get_pixel(1, 20);
        assert!(pixel[0] > 240 && (127..=128).contains(&pixel[3]));
        assert!(image.get_pixel(78, 20)[2] > 240);
        assert_eq!(image.get_pixel(120, 20)[3], 0);
    }

    #[test]
    fn rejects_active_documents_and_image_references() {
        for child in [
            "<script/>",
            "<foreignObject/>",
            "<animateTransform/>",
            "<set/>",
            "<rect onclick='doSomething()'/>",
            "<image href='file:///tmp/logo.png'/>",
            "<use href='https://example.invalid/other.svg#icon'/>",
            "<image href='data:image/png;base64,AAAA'/>",
            "<image xmlns:xlink='http://www.w3.org/1999/xlink' xlink:href='logo.jpg'/>",
        ] {
            let xml = format!("<svg width='16' height='16'>{child}</svg>");
            assert!(
                matches!(Drawing::read(xml.as_bytes()), Err(Error::Unsupported)),
                "{child}"
            );
        }
        for xml in [
            "<!DOCTYPE svg [<!ENTITY label 'title'>]><svg/>",
            "<svg><path>",
            "<html/>",
            "<svg xmlns='urn:other'/>",
            "<svg width='0' height='42'/>",
        ] {
            assert!(Drawing::read(xml.as_bytes()).is_err(), "{xml}");
        }
    }

    #[test]
    fn limits_document_and_render_sizes_before_allocating_a_canvas() {
        assert!(matches!(
            Drawing::read(std::io::repeat(0)),
            Err(Error::TooLarge)
        ));
        for xml in [
            "<svg width='16385' height='1'/>",
            "<svg width='4097' height='4096'/>",
        ] {
            assert!(matches!(
                Drawing::read(xml.as_bytes()),
                Err(Error::TooLarge)
            ));
        }
        let drawing = Drawing::read(b"<svg width='1in' height='0.5in'/>".as_slice()).unwrap();
        assert_eq!(drawing.dimensions, (96, 48));
        assert_eq!(
            drawing.render(8192, 4096).unwrap_err(),
            TransformError::SvgSizeLimit
        );
    }
}
