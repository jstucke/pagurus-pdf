//! The viewer's own look: the colors of the light and the dark theme and the text styles that
//! `rune::tok` doesn't have. Everything drawn here takes its colors from a [`Theme`], and
//! rune-kit's widgets take theirs from the same one (see `kit`), so both change together.
//!
//! The surfaces are layered by lightness: the desk the pages lie on, then the chrome (toolbar,
//! sidebar, bars), then what floats over both (menus, dialogs, the comment card, toasts), which
//! is never darker than what it covers. One accent, blue, stands for what's chosen or on, for the
//! focus, and for a dialog's default button.
//!
//! Rune's own theme has its translucent colors tuned for blending in linear light, while its
//! windows blend in sRGB by default, where they come out too faint on dark and too heavy on
//! light: ours are for sRGB.

use rune::tok::{self, type_};
use rune::{Color, TextStyle, oklch, oklcha};

/// The hue of the accent, and of the hint of blue in the grays.
const ACCENT_H: f32 = 257.0;
const GRAY_H: f32 = 265.0;

/// The colors of one theme.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Theme {
    /// The desk behind the pages.
    pub(crate) bg: Color,
    /// The chrome: toolbar, sidebar, bars, and a field to type in.
    pub(crate) card: Color,
    /// What floats over the window: menus, dialogs, the comment card, toasts.
    pub(crate) overlay: Color,
    /// The hairline around what floats, and around a button.
    pub(crate) overlay_border: Color,
    /// The same for the comment card: opaque, as rune-kit draws it at half opacity, whatever its own.
    pub(crate) card_border: Color,
    /// Under what floats.
    pub(crate) shadow: Color,
    /// Over the window behind a modal dialog.
    pub(crate) scrim: Color,
    /// A plain button.
    pub(crate) button: Color,
    pub(crate) text: Color,
    pub(crate) text_secondary: Color,
    /// Hairlines between parts of the window.
    pub(crate) separator: Color,
    /// Over what the pointer is on, and over what it presses.
    pub(crate) hover: Color,
    pub(crate) press: Color,
    /// The accent as ink: an icon that's on, the focus ring.
    pub(crate) accent: Color,
    /// The accent as a fill that white text goes on.
    pub(crate) accent_fill: Color,
    /// Under what's chosen or on: a list's row, a thumbnail, a toolbar button.
    pub(crate) selected: Color,
}

/// The light (`dark` false) or dark theme.
pub(crate) fn theme(dark: bool) -> Theme {
    let t = tok::theme(dark);
    if dark {
        Theme {
            bg: oklch(0.175, 0.004, GRAY_H),
            card: oklch(0.232, 0.005, GRAY_H),
            overlay: oklch(0.272, 0.006, GRAY_H),
            overlay_border: oklcha(1.0, 0.0, 0.0, 0.13),
            card_border: oklch(0.48, 0.006, GRAY_H),
            shadow: oklcha(0.0, 0.0, 0.0, 0.45),
            scrim: oklcha(0.0, 0.0, 0.0, 0.5),
            button: oklch(0.345, 0.008, GRAY_H),
            text: t.text,
            text_secondary: t.text_secondary,
            separator: oklcha(1.0, 0.0, 0.0, 0.09),
            hover: oklcha(1.0, 0.0, 0.0, 0.07),
            press: oklcha(1.0, 0.0, 0.0, 0.12),
            accent: oklch(0.76, 0.12, ACCENT_H),
            accent_fill: oklch(0.56, 0.17, ACCENT_H),
            selected: oklcha(0.66, 0.17, ACCENT_H, 0.2),
        }
    } else {
        Theme {
            bg: oklch(0.945, 0.004, GRAY_H),
            card: oklch(1.0, 0.0, 0.0),
            overlay: oklch(1.0, 0.0, 0.0),
            overlay_border: oklcha(0.2, 0.01, GRAY_H, 0.14),
            card_border: oklch(0.8, 0.006, GRAY_H),
            shadow: oklcha(0.2, 0.02, GRAY_H, 0.16),
            scrim: oklcha(0.2, 0.01, GRAY_H, 0.36),
            button: oklch(1.0, 0.0, 0.0),
            text: t.text,
            text_secondary: t.text_secondary,
            separator: oklcha(0.2, 0.01, GRAY_H, 0.11),
            hover: oklcha(0.2, 0.01, GRAY_H, 0.055),
            press: oklcha(0.2, 0.01, GRAY_H, 0.1),
            accent: oklch(0.52, 0.18, ACCENT_H),
            accent_fill: oklch(0.54, 0.18, ACCENT_H),
            selected: oklcha(0.6, 0.17, ACCENT_H, 0.12),
        }
    }
}

/// A page's shadow on the desk, and a thumbnail's: how far down, how soft, and its color.
pub(super) const PAGE_SHADOW: (f32, f32, Color) = (1.0, 8.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.22 });

/// The title of what fills the window in place of a document.
pub(super) const HEADLINE: TextStyle = TextStyle::new(17.0, 600.0).lh(24.0);

/// Body text whose digits are all equally wide, so that a number that changes stays put.
pub(super) const NUMBERS: TextStyle = type_::BODY.features("'tnum' 1");

#[cfg(test)]
pub(super) mod tests {
    use super::theme;
    use rune::Color;

    /// The WCAG contrast of `a` on `b`, both opaque (Rune's colors are linear).
    pub(in crate::view) fn contrast(a: Color, b: Color) -> f32 {
        let y = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let (hi, lo) = (y(a).max(y(b)), y(a).min(y(b)));
        (hi + 0.05) / (lo + 0.05)
    }

    fn lightness(c: Color) -> f32 {
        c.r + c.g + c.b
    }

    #[test]
    fn text_reads_well_on_every_surface_in_light_and_dark() {
        for dark in [false, true] {
            let t = theme(dark);
            for on in [t.bg, t.card, t.overlay] {
                assert!(contrast(t.text, on) >= 7.0, "text, dark {dark}: {}", contrast(t.text, on));
                let second = contrast(t.text_secondary, on);
                assert!(second >= 4.5, "secondary text, dark {dark}: {second}");
            }
            let on_accent = contrast(Color::WHITE, t.accent_fill);
            assert!(on_accent >= 4.5, "white on the accent, dark {dark}: {on_accent}");
            assert!(contrast(t.accent, t.card) >= 4.5, "the accent's ink, dark {dark}");
        }
    }

    #[test]
    fn what_floats_is_never_darker_than_what_it_covers() {
        for dark in [false, true] {
            let t = theme(dark);
            assert!(lightness(t.bg) < lightness(t.card), "the desk under the chrome, dark {dark}");
            assert!(lightness(t.card) <= lightness(t.overlay), "the chrome under a menu, dark {dark}");
        }
    }
}
