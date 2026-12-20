//! The signature bar (see `crate::signature_bar`): above the document, below the toolbar
//! (and placing mode's hint), the check's summary beside a "Signatures" button and a close
//! button. An intact summary is a seal and who signed, then two statements, each with its sign
//! (a check mark beside "Unchanged since signing" alone); they wrap in a narrow window, sign and
//! text together. A broken one has a cross and the danger colors, one that can't be checked a
//! question mark, nothing while it checks. Never green: the signer isn't verified. Assistive
//! technology hears all of it as one status, without the signs, so a summary replacing
//! "Checking signatures…" is read out.

use rune::tok::{self, space};
use rune::{Color, El, Icon, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit};

use super::icons::SEAL;
use super::signatures::{ICON, sign_look, statement};
use crate::signature_bar::{Bar, BarLook};
use crate::signature_list::Sign;
use crate::state::State;

/// The bar showing `bar`.
pub(super) fn signature_bar(bar: Bar, k: &Kit, t: &tok::Theme) -> El {
    // The bar's fill and bottom border, its text's color, and its icon in its color.
    let (fill, border, ink, glyph): (Color, Color, Color, Option<(&'static Icon, Color)>) = match bar.look {
        BarLook::Checking => (t.card, t.separator, k.c.text_muted, None),
        BarLook::Intact => (t.card, t.separator, t.text, Some((&SEAL, t.text))),
        BarLook::Broken => {
            let c = k.c.danger;
            (c.bg, c.border, c.fg, Some(sign_look(Sign::Broken, k, c.fg)))
        }
        BarLook::CantCheck => (t.card, t.separator, t.text, Some(sign_look(Sign::Question, k, t.text))),
    };
    // The live region is the summary alone, so the buttons aren't read out with it: one status,
    // whose parts assistive technology doesn't see.
    let mut summary = row()
        .key("signature-bar-summary")
        .role("status")
        .label(bar.said())
        .flex_wrap()
        .gaps(0.0, space::S3)
        .grow(1.0)
        .min_w(0.0);
    let mut first = row().gap(space::S1).items_start().shrink().min_w(0.0).a11y_hidden();
    if let Some((glyph, color)) = glyph {
        first = first.child(icon(glyph, ICON).key(format!("signature-bar-{}", glyph.name)).color(color).mt(2.0));
    }
    let said = text(bar.text).key("signature-bar-text").font(k.ty.body).color(ink).wrap().shrink().min_w(0.0);
    summary = summary.child(first.child(said));
    for (i, s) in bar.statements.iter().enumerate() {
        summary = summary.child(statement(s, format!("signature-bar-statement{i}"), k, ink).a11y_hidden());
    }
    let e = row()
        .key("signature-bar")
        .w_full()
        .px(space::S3)
        .py(space::S1)
        .gap(space::S2)
        .center_y()
        .fill(fill)
        .border_sides([0.0, 0.0, 1.0, 0.0], border);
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
    e.child(summary).child(open).child(close)
}
