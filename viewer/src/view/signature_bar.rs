//! The signature bar (see `crate::signature_bar`): above the document, below the toolbar
//! (and placing mode's hint), the check's summary beside a "Signatures" button and a close button. A seal before an intact
//! summary, the warning icon and colors for a broken one, a question mark for one that can't be
//! checked, nothing while it checks: never green, never a check mark. Assistive technology
//! hears its text as a status, so a summary replacing "Checking signatures…" is read out.

use rune::tok::{self, space};
use rune::{Color, El, Icon, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit};

use super::icons::{QUESTION, SEAL, WARNING};
use crate::signature_bar::{Bar, BarLook};
use crate::state::State;

/// The icon's size.
const ICON: f32 = 16.0;

/// The bar showing `bar`.
pub(super) fn signature_bar(bar: Bar, k: &Kit, t: &tok::Theme) -> El {
    // The bar's fill and bottom border, its text's color, and its icon in its color.
    let (fill, border, ink, glyph): (Color, Color, Color, Option<(&'static Icon, Color)>) = match bar.look {
        BarLook::Checking => (t.card, t.separator, k.c.text_muted, None),
        BarLook::Intact => (t.card, t.separator, t.text, Some((&SEAL, t.text))),
        BarLook::Broken => (k.c.warning.bg, k.c.warning.border, k.c.warning.fg, Some((&WARNING, k.c.warning.icon))),
        BarLook::CantCheck => (t.card, t.separator, t.text, Some((&QUESTION, t.text))),
    };
    let mut e = row()
        .key("signature-bar")
        .w_full()
        .px(space::S3)
        .py(space::S1)
        .gap(space::S2)
        .center_y()
        .fill(fill)
        .border_sides([0.0, 0.0, 1.0, 0.0], border);
    if let Some((glyph, color)) = glyph {
        e = e.child(icon(glyph, ICON).key(format!("signature-bar-{}", glyph.name)).color(color).a11y_hidden());
    }
    let open = Button::new("Signatures")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(State::open_signatures)
        .build(k)
        .key("signature-bar-open");
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::Ghost)
        .label("Close")
        .on_press_tx(State::close_signature_bar)
        .build(k)
        .key("signature-bar-close");
    e.child(
        // The live region is the text alone, so the buttons aren't read out with it.
        text(bar.text).key("signature-bar-text").role("status").font(k.ty.body).color(ink).wrap().grow(1.0).min_w(0.0),
    )
    .child(open)
    .child(close)
}
