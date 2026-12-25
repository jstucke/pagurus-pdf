//! rune-kit's theme (`Kit`) built from our own (see `theme`), so its composite widgets (the
//! outline tree, dialogs, menus, toasts) look like the rest of the viewer. ADR 0001: no rune-kit
//! styling is set anywhere else.

use rune::tok::{radius, space, type_};
use rune::{Color, Shadow, TextStyle};
use rune_kit::{
    ButtonMetrics, BySize, DialogMetrics, Kit, MenuMetrics, Palette, PopupRowMetrics, Radius, SegmentedMetrics, Type,
};

use super::theme::theme;

/// The kit for the light (`dark` false) or dark theme: rune-kit's neutral one in our colors, text
/// and corners. Its text is our body text (13 points) for its UI and body sizes, our label (12
/// points, medium) for its smallest medium text, and its corners our three sizes with a step
/// below and above them. A dialog's default button is flat, in the accent.
pub(crate) fn kit(dark: bool) -> Kit {
    let k = Kit::neutral(dark);
    let t = theme(dark);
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
    let c = Palette {
        page: t.bg,
        bg_base: t.card,
        bg_deep: t.bg,
        layer_01: t.overlay,
        surface_raised: t.overlay,
        surface_raised_base: t.overlay,
        bg_button_neutral: t.button,
        bg_accent: t.accent_fill,
        bg_icon_button_contrast: t.accent_fill,
        submit_highlight: Color::TRANSPARENT,
        submit_fg: Color::WHITE,
        submit_icon: Color::WHITE,
        text_accent: t.accent,
        icon_accent: t.accent,
        border_focus: t.accent,
        border_active: t.accent,
        border_base: t.overlay_border,
        std_border: t.card_border,
        border_hover: t.overlay_border,
        border_muted: t.separator,
        border_strong: t.separator,
        border_weak: t.separator,
        border_disabled: t.separator,
        hover: t.hover,
        pressed: t.press,
        surface_hover: t.hover,
        surface_raised_hover: t.hover,
        scrim: t.scrim,
        ..k.c
    };
    let ring = Shadow { spread: 0.75, color: t.overlay_border, ..Shadow::default() };
    let drop = |y: f32, blur: f32| Shadow { y, blur, color: t.shadow, ..Shadow::default() };
    let mut elevation = k.elevation.clone();
    elevation.raised = vec![drop(1.0, 2.0), ring];
    elevation.floating = vec![drop(6.0, 20.0), ring];
    elevation.overlay = vec![drop(12.0, 36.0), ring];
    elevation.button_neutral = vec![drop(1.0, 1.5), ring];
    elevation.button_contrast = Vec::new();
    elevation.md = vec![drop(6.0, 20.0)];
    // A field is a hairline, not raised as a button is.
    let elevation = elevation.with_input([ring]);
    let mut kit = Kit { ty, radius, c, elevation, ..k };
    let title = TextStyle::new(15.0, type_::TITLE.weight).lh(20.0);
    kit.metrics.dialog = Some(DialogMetrics { radius: radius.lg, title: Some(title), ..DialogMetrics::kit(&kit) });
    // A button's corners are never rounder than those of the dialog around it.
    let buttons = ButtonMetrics::kit(&kit);
    kit.metrics.button = Some(BySize { large: ButtonMetrics { radius: radius.md, ..buttons.large }, ..buttons });
    kit.metrics.menu = Some(MenuMetrics {
        padding: space::S1,
        separator_above: space::S1,
        separator_below: space::S1,
        ..MenuMetrics::kit(&kit)
    });
    // Narrow enough for the sidebar's five tabs at half of the window as it opens.
    kit.metrics.segmented =
        Some(SegmentedMetrics { padding_x: 7.0, inset: 2.0, gap: 2.0, ..SegmentedMetrics::kit(&kit) });
    kit
}

/// The kit of a plain button that deletes: `k` with its text and icon in the danger color.
pub(super) fn deleting_kit(k: &Kit) -> Kit {
    Kit { c: Palette { text_base: k.c.danger.fg, ..k.c }, ..k.clone() }
}

/// The kit of the sidebar's tabs: `k` with their track in the desk's color, as it would be as white
/// as the chosen tab in the light theme, and that tab raised over the sidebar in the dark one.
pub(super) fn tabs_kit(k: &Kit) -> Kit {
    Kit { c: Palette { layer_01: k.c.page, bg_base: k.c.surface_raised, ..k.c }, ..k.clone() }
}

/// The kit of a form's own controls (its dropdowns): the light one, whatever the theme, as the form
/// is on its white sheet, with a closed dropdown in `field`, the color of a field that can be
/// filled in (the open list stays as it is).
pub(super) fn form_kit(field: Color) -> Kit {
    let k = kit(false);
    Kit { c: Palette { bg_base: field, ..k.c }, ..k }
}

/// The most a form's dropdown shows its text at: its box is always 28 points tall.
const DROPDOWN_TEXT: f32 = 18.0;

/// The kit of one dropdown of a form, from the form kit `k`: its text `size` points tall, as the
/// fields around it, as far as it fits, with corners nearly as square as theirs.
pub(super) fn dropdown_kit(k: &Kit, size: f32) -> Kit {
    let size = size.min(DROPDOWN_TEXT);
    let line = (size * 1.25).max(16.0);
    let mut kit = k.clone();
    kit.ty.ui_compact = TextStyle { size, ..k.ty.ui_compact }.lh(line);
    kit.radius.md = radius::SM - 2.0;
    kit.metrics.popup_row = Some(PopupRowMetrics { height: line + 8.0, ..PopupRowMetrics::kit(&kit) });
    kit
}

#[cfg(test)]
mod tests {
    use rune::tok::{radius, type_};

    use super::super::theme::tests::contrast;
    use super::super::theme::theme;
    use super::kit;

    #[test]
    fn the_status_colors_read_well_on_their_bars_and_on_buttons_in_light_and_dark() {
        for dark in [false, true] {
            let c = kit(dark).c;
            for (name, on, ink) in [
                ("success", c.success.bg, c.success.fg),
                ("danger", c.danger.bg, c.danger.fg),
                ("info", c.info.bg, c.info.fg),
                ("a button that deletes", c.bg_button_neutral, c.danger.fg),
                ("Delete in the comment card", c.surface_raised, c.danger.fg),
            ] {
                assert!(contrast(ink, on) >= 4.5, "{name}, dark {dark}: {}", contrast(ink, on));
            }
        }
    }

    #[test]
    fn the_kit_takes_its_colors_text_and_corners_from_our_theme_in_light_and_dark() {
        for dark in [false, true] {
            let (k, t) = (kit(dark), theme(dark));
            assert_eq!(k.dark, dark);
            assert_eq!(k.c.page, t.bg);
            assert_eq!(k.c.bg_base, t.card);
            assert_eq!((k.c.layer_01, k.c.surface_raised), (t.overlay, t.overlay));
            assert_eq!(k.c.border_focus, t.accent);
            assert_eq!(k.c.text_base, t.text);
            assert_eq!(k.c.text_muted, t.text_secondary);
            assert_eq!(k.c.icon_base, t.text);
            assert_eq!(k.c.hover, t.hover);
            assert_eq!(k.c.pressed, t.press);
            assert_eq!(k.c.border_muted, t.separator);
            assert_eq!((k.radius.sm, k.radius.md, k.radius.lg), (radius::SM, radius::MD, radius::LG));
            assert!(
                k.radius.xs < k.radius.sm && k.radius.xl > k.radius.lg,
                "an even scale: {:?}",
                (k.radius.xs, k.radius.xl)
            );
            // Its text matches ours: 13-point body, 12-point medium labels.
            for s in [k.ty.ui, k.ty.body, k.ty.text_small] {
                assert_eq!((s.size, s.weight), (type_::BODY.size, type_::BODY.weight));
            }
            for s in [k.ty.ui_medium, k.ty.body_medium] {
                assert_eq!((s.size, s.weight), (type_::BODY.size, type_::LABEL.weight));
            }
            assert_eq!(
                (k.ty.text_xsmall_medium.size, k.ty.text_xsmall_medium.weight),
                (type_::LABEL.size, type_::LABEL.weight)
            );
        }
    }
}
