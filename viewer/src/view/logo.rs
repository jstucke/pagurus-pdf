//! The Pagurus PDF logo in the empty window. It has several colors, so it isn't a Rune icon (a
//! one-color mask): it's a pixel image drawn like a page's bitmap, from the PNGs `cargo xtask icons`
//! renders at twice its size in points, so it's crisp at a scale of 2.

use std::sync::LazyLock;

use rune::{El, Pixels, el};

/// The PNGs' pixels per point.
const SCALE: f32 = 2.0;
/// With a dark wordmark, for the light theme.
const LIGHT: &[u8] = include_bytes!("../../../assets/icons/pagurus-pdf-logo@2x.png");
/// With a light wordmark, for the dark theme.
const DARK: &[u8] = include_bytes!("../../../assets/icons/pagurus-pdf-logo-dark@2x.png");

/// Both logos, decoded the first time the empty window shows.
struct Logos {
    light: Pixels,
    dark: Pixels,
}

static LOGOS: LazyLock<Logos> = LazyLock::new(|| Logos { light: decode(LIGHT), dark: decode(DARK) });

/// The logo for the light (`dark` false) or dark theme, at its PNG's size over [`SCALE`].
pub(super) fn logo(dark: bool) -> El {
    let pixels = pixels(dark);
    let (w, h) = pixels.size();
    el().key("logo").role("img").label("Pagurus PDF").size(w as f32 / SCALE, h as f32 / SCALE).pixels(pixels)
}

/// The logo's pixels for the light (`dark` false) or dark theme.
pub(crate) fn pixels(dark: bool) -> &'static Pixels {
    if dark { &LOGOS.dark } else { &LOGOS.light }
}

/// An embedded PNG as straight-alpha RGBA. It's one of ours, rendered by `cargo xtask icons` as
/// 8-bit RGBA; anything else panics, and `both_logos_decode_and_differ` decodes both.
fn decode(png: &[u8]) -> Pixels {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().expect("the logo is a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("the logo fits in memory")];
    let info = reader.next_frame(&mut rgba).expect("the logo decodes");
    assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight), "the logo is RGBA8");
    rgba.truncate(info.buffer_size());
    let pixels = Pixels::new();
    pixels.set(info.width, info.height, rgba);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both PNGs decode at 610 × 180 px, and differ (the wordmark's color).
    #[test]
    fn both_logos_decode_and_differ() {
        for p in [&LOGOS.light, &LOGOS.dark] {
            assert_eq!(p.size(), (610, 180));
        }
        assert_ne!(LOGOS.light.to_rgba(), LOGOS.dark.to_rgba());
    }
}
