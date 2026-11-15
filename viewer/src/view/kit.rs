//! rune-kit's theme (`Kit`) built from our own tokens, so its composite widgets (the outline
//! tree, the link dialog, toasts) look like the rest of the viewer. ADR 0001: no rune-kit
//! styling is set anywhere else.

use rune::TextStyle;
use rune::tok::{radius, type_};
use rune_kit::{Kit, Radius, Type};

/// The kit for the light (`dark` false) or dark theme. rune-kit's neutral kit already takes its
/// colours from `rune::tok`, as our controls do. Its text and corners differ from ours, so they
/// come from our type and radius tokens: our body text (13 points) for its UI and body sizes, our
/// label (12 points, medium) for its smallest medium text, and our three corner sizes with a
/// step below and above them.
#[cfg_attr(not(test), expect(dead_code, reason = "the outline sidebar, link dialog and toasts use it (tickets 06-08)"))]
pub(crate) fn kit(dark: bool) -> Kit {
    let k = Kit::neutral(dark);
    let medium = |s: TextStyle| TextStyle { weight: type_::LABEL.weight, ..s };
    let (body, label) = (type_::BODY.lh(20.0), type_::LABEL.lh(18.0));
    let ty = Type {
        ui: body,
        ui_medium: medium(body),
        ui_compact: body.lh(16.0),
        body,
        body_medium: medium(body),
        text_small: body,
        text_small_medium: medium(body),
        text_xsmall: TextStyle { weight: type_::BODY.weight, ..label },
        text_xsmall_medium: label,
        ..k.ty
    };
    let radius = Radius { xs: radius::SM - 2.0, sm: radius::SM, md: radius::MD, lg: radius::LG, xl: radius::LG + 4.0 };
    Kit { ty, radius, ..k }
}

#[cfg(test)]
mod tests {
    use rune::tok::{self, radius, type_};

    use super::kit;

    #[test]
    fn the_kit_takes_its_colours_text_and_corners_from_our_tokens_in_light_and_dark() {
        for dark in [false, true] {
            let (k, t) = (kit(dark), tok::theme(dark));
            assert_eq!(k.dark, dark);
            assert_eq!(k.c.page, t.bg);
            assert_eq!(k.c.bg_base, t.card);
            assert_eq!(k.c.text_base, t.text);
            assert_eq!(k.c.text_muted, t.text_secondary);
            assert_eq!(k.c.icon_base, t.text);
            assert_eq!(k.c.hover, t.hover);
            assert_eq!(k.c.pressed, t.press);
            assert_eq!(k.c.border_muted, t.separator);
            assert_eq!((k.radius.sm, k.radius.md, k.radius.lg), (radius::SM, radius::MD, radius::LG));
            assert!(k.radius.xs < k.radius.sm && k.radius.xl > k.radius.lg, "an even scale: {:?}", (k.radius.xs, k.radius.xl));
            // Its text matches ours: 13-point body, 12-point medium labels.
            for s in [k.ty.ui, k.ty.body, k.ty.text_small] {
                assert_eq!((s.size, s.weight), (type_::BODY.size, type_::BODY.weight));
            }
            for s in [k.ty.ui_medium, k.ty.body_medium] {
                assert_eq!((s.size, s.weight), (type_::BODY.size, type_::LABEL.weight));
            }
            assert_eq!((k.ty.text_xsmall_medium.size, k.ty.text_xsmall_medium.weight), (type_::LABEL.size, type_::LABEL.weight));
        }
    }
}
