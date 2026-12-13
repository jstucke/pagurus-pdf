//! The sidebar's Signatures tab: the heading "Signatures", then the signature list (see
//! `crate::signature_list`), or a line saying the check is under way, failed, or found none.
//!
//! A row shows its result as an icon (a seal for intact, a warning in the warning color for
//! broken, a question mark for can't be checked: never green, never a check mark) beside its
//! signer, or "Document timestamp" and its service, its signing time and a "Certifying" tag on
//! a certifying signature. The selected row is filled and shows its result and details under
//! that, each line wrapping. Assistive technology reads its name (signer), then the rest; the
//! selected row is expanded to it.

use pdfcore::{Signature, SignatureOutcome};
use rune::tok::{self, radius, space};
use rune::{Color, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::Kit;

use super::SELECTED;
use super::icons::{QUESTION, SEAL, WARNING};
use crate::signature_list::{CheckState, LIST, Row, SCROLL, row_key};
use crate::state::State;

/// The result icon's size.
const ICON: f32 = 16.0;

/// The Signatures tab.
pub(super) fn signatures_tab(s: &State, k: &Kit, t: &tok::Theme) -> El {
    let heading = row()
        .key("signatures-heading")
        .w_full()
        .px(space::S1)
        .child(text("Signatures").role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong));
    let tab = col().key("signatures-tab").w_full().grow(1.0).min_h(0.0).gap(space::S1).child(heading);
    // Focus stays on the list; the selected row is what a screen reader follows. The list is
    // there whatever it shows, so that it keeps the keys through a check after a save, or as a
    // document without signatures opens (they'd go to the switcher with it).
    let list = col()
        .key(LIST)
        .role("listbox")
        .label("Signatures")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_key(|s: &mut State, e, tx| s.signature_list_key(e, tx));
    let rows = match s.signature_list.checked() {
        CheckState::Checking => return tab.child(list.child(note("Checking signatures…", k))),
        CheckState::Failed => return tab.child(list.child(note("The signatures couldn't be checked", k))),
        CheckState::Done(rows) if rows.is_empty() => return tab.child(list.child(note("No signatures", k))),
        CheckState::Done(rows) => rows,
    };
    let selected = s.signature_list.selected();
    let rows = rows.iter().enumerate().map(|(i, r)| signature_row(r, i, selected == Some(i), k, t.text));
    let viewport = col()
        .key(SCROLL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().children(rows));
    let list = match selected {
        Some(i) => list.active_descendant(row_key(i)),
        None => list,
    };
    tab.child(list.child(viewport))
}

/// A line in the list in place of its rows, `said`.
fn note(said: &str, k: &Kit) -> El {
    col()
        .key("signatures-note")
        .w_full()
        .padding(space::S2)
        .items_center()
        .child(text(said.to_string()).font(k.ty.body).color(k.c.text_muted).wrap())
}

/// The row of signature `r`, at `i` in the list; `selected`, it's filled and shows its details.
/// Its icon is in `ink`, but for a broken signature's.
fn signature_row(r: &Row, i: usize, selected: bool, k: &Kit, ink: Color) -> El {
    let key = row_key(i);
    let texts = &r.texts;
    let muted = |s: &str| text(s.to_string()).font(k.ty.body).color(k.c.text_muted).wrap().w_full();
    let mut title = row().w_full().gap(space::S2).child(
        text(texts.title.clone())
            .key(format!("{key}-title"))
            .font(k.ty.body_medium)
            .color(k.c.text_base)
            .truncate()
            .grow(1.0)
            .min_w(0.0),
    );
    if r.signature.certifying {
        title = title.child(
            text("Certifying")
                .key(format!("{key}-certifying"))
                .font(k.ty.body)
                .color(k.c.text_muted)
                .px(space::S1)
                .radius(radius::SM)
                .border(1.0, k.c.text_muted),
        );
    }
    let (color, glyph) = result_look(&r.signature, k, ink);
    let mut lines = col().w_full().grow(1.0).min_w(0.0).child(title);
    if let Some(service) = &texts.service {
        lines = lines.child(muted(service));
    }
    if let Some(time) = &texts.time {
        lines = lines.child(muted(time));
    }
    if selected {
        let mut details = col().key(format!("{key}-details")).w_full().gap(2.0).pt(space::S1).child(
            text(texts.result.clone()).key(format!("{key}-result")).font(k.ty.body).color(color).wrap().w_full(),
        );
        for line in &texts.details {
            details = details.child(muted(line));
        }
        lines = lines.child(details);
    }
    let look = row()
        .w_full()
        .gap(space::S2)
        .items_start()
        .child(icon(glyph, ICON).key(format!("{key}-{}", glyph.name)).color(color).mt(2.0))
        .child(lines);
    let mut fill = col().w_full().px(space::S2).py(space::S1).radius(radius::MD).hover(k.c.hover);
    if selected {
        fill = fill.fill(SELECTED);
    }
    col()
        .key(key)
        .role("option")
        .label(texts.name.clone())
        .description(texts.description.clone())
        .focus_selected(selected)
        .expanded(selected)
        .w_full()
        .pb(space::S1)
        .on_press_tx(move |s: &mut State, tx| s.choose_signature(i, tx))
        .on_double_press_tx(move |s: &mut State, tx| s.jump_to_signature(i, tx))
        .child(fill.child(look.a11y_hidden()))
}

/// The color of `s`'s result and its icon: the warning color and icon for a broken one, `ink`
/// and a seal for an intact one, the muted color and a question mark for one that can't be
/// checked.
fn result_look(s: &Signature, k: &Kit, ink: Color) -> (Color, &'static Icon) {
    match s.outcome {
        SignatureOutcome::Intact => (ink, &SEAL),
        SignatureOutcome::Broken { .. } => (k.c.warning.icon, &WARNING),
        SignatureOutcome::CantCheck { .. } => (k.c.text_muted, &QUESTION),
    }
}
