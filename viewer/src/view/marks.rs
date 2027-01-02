//! The Mark controls (see `crate::marks`): the toolbar's joined Mark and Mark options buttons,
//! and the Mark menu, which opens under Mark options or where a right-click inside the selection
//! landed.

use pdfcore::TextMarkKind;
use rune::{Color, El, Icon, Tx, el, icon, row};
use rune_kit::{Kit, Menu, MenuItem, context_menu};

use super::icons::{CARET_DOWN, HIGHLIGHTER, TEXT_STRIKETHROUGH, TEXT_UNDERLINE, WAVE_SINE};
use super::theme::Theme;
use super::toolbar::{DISABLED_OPACITY, button_base, button_shape};
use crate::marks::{MarkMenu, Swatch, kind_name};
use crate::state::State;

/// How wide the menu is on a read-only document, so the reason under each entry shows whole.
const BLOCKED_MENU_W: f32 = 330.0;

/// Swatch `swatch`'s color, to draw: the sRGB color its marks are written in (Rune's colors
/// are linear).
pub(super) fn swatch_color(swatch: Swatch) -> Color {
    let c = swatch.color();
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    Color { r: linear(c.r), g: linear(c.g), b: linear(c.b), a: 1.0 }
}

/// A menu entry's dot in `swatch`'s color, edged so that the yellow shows on white.
pub(super) fn swatch_dot(swatch: Swatch, k: &Kit) -> El {
    el().size(12.0, 12.0).radius(6.0).fill(swatch_color(swatch)).border(1.0, k.c.border_weak).a11y_hidden()
}

/// The icon of text marks of `kind`.
pub(super) fn mark_icon(kind: TextMarkKind) -> &'static Icon {
    match kind {
        TextMarkKind::Highlight => &HIGHLIGHTER,
        TextMarkKind::Underline => &TEXT_UNDERLINE,
        TextMarkKind::Squiggly => &WAVE_SINE,
        TextMarkKind::StrikeOut => &TEXT_STRIKETHROUGH,
    }
}

/// A toolbar button of the Mark pair, `key`, `w` points wide, showing `content`, named `name`
/// with tooltip `tip`: lit on hover and press while `enabled`, else dimmed and disabled (as
/// the toolbar's other buttons).
fn mark_button(key: &str, w: f32, name: &'static str, tip: String, enabled: bool, content: El, t: &Theme) -> El {
    let b =
        if enabled { button_base(key, t) } else { button_shape(key).disabled(true).layer_opacity(DISABLED_OPACITY) };
    b.min_w(w).w(w).role("button").label_static(name).help(tip).child(content)
}

/// Mark, which makes the last kind of mark in the current color (the bar under its icon), and
/// Mark options beside it, which opens the Mark menu under it. Mark is disabled without a
/// selection; Mark options isn't, so the kind and color can be chosen first. Both are disabled
/// on a read-only document, saying why.
pub(super) fn mark_buttons(s: &State, t: &Theme, k: &Kit, layer: &mut Vec<El>) -> El {
    let blocked = s.comment_edits_blocked();
    let enabled = s.can_mark();
    let choosable = blocked.is_none();
    let content = rune::col()
        .center()
        .gap(1.0)
        .a11y_hidden()
        .child(icon(&HIGHLIGHTER, 16.0).color(t.text))
        .child(el().w(14.0).h(3.0).radius(1.0).fill(swatch_color(s.mark_swatch)));
    let mark = mark_button(
        "mark",
        28.0,
        "Mark",
        blocked.map_or_else(|| s.mark_tooltip(), str::to_string),
        enabled,
        content,
        t,
    );
    let mark = if enabled { mark.on_press(|s: &mut State, tx: &mut Tx| s.mark_again(tx)) } else { mark };
    let caret = icon(&CARET_DOWN, 12.0).color(t.text).a11y_hidden();
    let options = mark_button(
        "mark-options",
        16.0,
        "Mark options",
        blocked.unwrap_or("Mark options").into(),
        choosable,
        caret,
        t,
    );
    let options = if choosable {
        options.on_press(|s: &mut State| s.overlays.mark_menu = Some(MarkMenu::Toolbar))
    } else {
        options
    };
    let menu = Menu::new("markmenu").trigger(options).open(s.overlays.mark_menu == Some(MarkMenu::Toolbar));
    row().key("mark-controls").child(mark).child(with_mark_entries(menu, s, k).build(k, layer))
}

/// `area` (the document's viewport) with the Mark menu as its context menu, open where a
/// right-click inside the selection landed.
pub(super) fn mark_context_menu(s: &State, area: El, k: &Kit, layer: &mut Vec<El>) -> El {
    let at = match s.overlays.mark_menu {
        Some(MarkMenu::At(at)) => Some(at),
        _ => None,
    };
    // Sized as the viewport it wraps: the rest of the column.
    with_mark_entries(context_menu("markctx", area, at), s, k).build(k, layer).w_full().grow(1.0).min_h(0.0)
}

/// `menu` with the Mark menu's entries: the four kinds, which mark the selection (or, without
/// one, choose the kind Mark makes), then the five colors, the current one checked, which
/// choose the color. On a read-only document they're
/// disabled, a line under each saying why (a menu entry has no tooltip).
fn with_mark_entries(menu: Menu, s: &State, k: &Kit) -> Menu {
    let blocked = s.comment_edits_blocked();
    let with_reason = |item: MenuItem| match blocked {
        Some(why) => item.disabled(true).description(why),
        None => item,
    };
    let mut menu = menu.label("Mark").on_close(|s: &mut State| s.overlays.mark_menu = None);
    if blocked.is_some() {
        menu = menu.min_width(BLOCKED_MENU_W);
    }
    for kind in TextMarkKind::ALL {
        let item = MenuItem::new(kind_name(kind))
            .icon(mark_icon(kind))
            .key(format!("mark-{}", kind_name(kind).to_lowercase()))
            .on_select_tx(move |s: &mut State, tx| s.choose_mark_kind(kind, tx));
        let item = if kind == TextMarkKind::Highlight { item.shortcut("Ctrl+H") } else { item };
        menu = menu.item(with_reason(item));
    }
    menu = menu.separator().group_label("Color");
    for swatch in Swatch::ALL {
        let item = MenuItem::new(swatch.name())
            .key(format!("swatch-{}", swatch.name().to_lowercase()))
            .lead(swatch_dot(swatch, k))
            .checked(s.mark_swatch == swatch)
            .on_select(move |s: &mut State| s.choose_mark_color(swatch));
        menu = menu.item(with_reason(item));
    }
    menu
}
