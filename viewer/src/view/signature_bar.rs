//! The signature bar (see `crate::signature_bar`): above the document, below the toolbar
//! (and placing mode's hint), the check's summary beside a "Signatures" button and a close
//! button. An intact summary is a seal and who signed, then two statements, each with its symbol;
//! they wrap in a narrow window, symbol and text together, and in a narrower one the buttons go
//! below them. One where everything is good is green, its seal with a check mark. A broken one has
//! a cross and the danger colors, one that can't be checked a question mark, nothing while it
//! checks. Assistive technology hears all of it as one status, without the symbols, so a summary
//! replacing "Checking signatures…" is read out.

use rune::tok::{self, space};
use rune::{Color, El, Icon, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit};

use super::icons::{SEAL, SEAL_CHECK};
use super::signatures::{ICON, beside_icon, statement, symbol_look};
use crate::signature_bar::{Bar, BarLook};
use crate::signature_list::Symbol;
use crate::state::State;

/// How narrow the summary gets beside the buttons, so that no word of ours breaks: in less room
/// the buttons go below it.
const MIN_SUMMARY: f32 = 150.0;

/// The most lines a signer's name takes, which may be of any length; the tab's details have all
/// of it.
const NAME_LINES: usize = 3;

/// The bar showing `bar`.
pub(super) fn signature_bar(bar: Bar, k: &Kit, t: &tok::Theme) -> El {
    // The bar's fill and bottom border, its text's color, and its icon in its color.
    let (fill, border, ink, glyph): (Color, Color, Color, Option<(&'static Icon, Color)>) = match bar.look {
        BarLook::Checking => (t.card, t.separator, k.c.text_muted, None),
        BarLook::Intact => (t.card, t.separator, t.text, Some((&SEAL, t.text))),
        BarLook::Good => {
            let c = k.c.success;
            (c.bg, c.border, c.fg, Some((&SEAL_CHECK, c.icon)))
        }
        BarLook::Broken => {
            let c = k.c.danger;
            (c.bg, c.border, c.fg, Some(symbol_look(Symbol::Broken, k, c.fg)))
        }
        BarLook::CantCheck => (t.card, t.separator, t.text, Some(symbol_look(Symbol::Question, k, t.text))),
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
        .min_w(MIN_SUMMARY);
    let glyph = glyph.map(|(glyph, color)| icon(glyph, ICON).key(format!("signature-bar-{}", glyph.name)).color(color));
    let mut first = text(bar.text).key("signature-bar-text").font(k.ty.body).color(ink);
    if matches!(bar.look, BarLook::Intact | BarLook::Good) {
        first = first.max_lines(NAME_LINES);
    }
    summary = summary.child(beside_icon(glyph, first).a11y_hidden());
    for (i, s) in bar.statements.iter().enumerate() {
        summary = summary.child(statement(s, format!("signature-bar-statement{i}"), k, ink).a11y_hidden());
    }
    let e = row()
        .key("signature-bar")
        .w_full()
        .px(space::S3)
        .py(space::S1)
        .flex_wrap()
        .gaps(space::S1, space::S2)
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
    e.child(summary).child(row().gap(space::S2).center_y().child(open).child(close))
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use super::super::app_kit;
    use super::*;

    #[test]
    fn a_very_long_signers_name_wraps_before_the_buttons_and_is_cut_after_three_lines() {
        let bar = |_: &State, _: &mut rune::Cx<State>| {
            let text = format!("Signed by {}", "x".repeat(1000));
            signature_bar(
                Bar { text, look: BarLook::Intact, statements: Vec::new() },
                &app_kit(false),
                &tok::theme(false),
            )
        };
        let mut rt = Runtime::new(crate::new_state(true), bar, (480.0, 360.0), Env { system_dark: false, scale: 2.0 });
        rt.frame(1.0 / 60.0);
        let elements = rt.elements();
        let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).expect("shown");
        let (text, open) = (find("signature-bar-text"), find("signature-bar-open"));
        let [width, height] = text.text_size.expect("a text");
        assert!(text.rect[0] + width <= open.rect[0] + 0.5, "{width} wide, drawn up to the button: {:?}", open.rect);
        assert!((50.0..70.0).contains(&height), "three lines: {height}");
        assert!(text.text_cut);
    }
}
