//! The sidebar's Signatures tab: the heading "Signatures", then the signature list (see
//! `crate::signature_list`): its signatures, or a line saying the check is under way or failed,
//! then its empty signature fields; or a line saying there are neither.
//!
//! A row shows the signature as a whole as an icon (a seal for intact, with a check mark and green
//! only if its signer is verified and nothing changed after it, a cross in the danger color for
//! broken, a question mark for can't be checked) beside its signer, or "Document timestamp" and its
//! service, its signing time and a "Certifying" tag on a certifying signature. The selected row is
//! filled and shows its statements, each with its symbol, and its details under that, each line
//! wrapping. Assistive technology reads its name (signer), then the rest; the selected row is
//! expanded to it. Where the reader's trusting its signer's certificate would verify them, a "Trust
//! this certificate…" button is under the details, which assistive technology finds in the row.
//!
//! An empty signature field's row says so beside its own icon, with its name and page under it.
//! The selected one shows a "Sign…" button under that, which assistive technology finds in the
//! row; where the document doesn't allow signing in it, the button is disabled and a line says
//! why.

use pdfcore::{EmptySignatureField, Signature, SignatureOutcome};
use rune::tok::{self, radius, space};
use rune::{Color, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::SELECTED;
use super::icons::{CHECK, QUESTION, SEAL, SEAL_CHECK, SIGNATURE, WARNING, X_CIRCLE};
use crate::empty_fields;
use crate::signature_list::{CheckState, LIST, Row, RowId, SCROLL, Statement, Symbol, holds_up, row_key};
use crate::state::State;

/// The size of a row's icon and of a statement's symbol.
pub(super) const ICON: f32 = 16.0;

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
    let (signatures, empty) = (s.signature_list.rows(), s.signature_list.empty_fields());
    let status = match s.signature_list.checked() {
        CheckState::Checking => Some("Checking signatures…"),
        CheckState::Failed => Some("The signatures couldn't be checked"),
        CheckState::Done(_) if signatures.is_empty() && empty.is_empty() => Some("No signatures"),
        CheckState::Done(_) => None,
    };
    let selected = s.signature_list.selected();
    let is_selected = |id| selected == Some(id);
    let blocked = s.field_signing_blocked();
    let signatures =
        signatures.iter().enumerate().map(|(i, r)| signature_row(r, i, is_selected(RowId::Signature(i)), k, t.text));
    let empty = empty
        .iter()
        .enumerate()
        .map(|(i, f)| empty_field_row(f, i, is_selected(RowId::EmptyField(i)), blocked, k, t.text));
    let rows = status.map(|status| note(status, k)).into_iter().chain(signatures).chain(empty);
    let viewport = col()
        .key(SCROLL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        // Not on the list itself, which couldn't have the keys then.
        .on_background_press_tx(|s: &mut State, tx| s.press_beside_signature_rows(tx))
        .on_wheel(|s: &mut State, _, _| {
            s.signature_list.forget_click();
            false
        })
        .child(col().w_full().children(rows));
    // A signature's row is gone while a check runs, though it stays selected.
    let list = match selected.filter(|&id| s.signature_list.row_ids().any(|r| r == id)) {
        Some(id) => list.active_descendant(row_key(id)),
        None => list,
    };
    tab.child(list.child(viewport))
}

/// A line in the list in place of its signatures, `said`.
fn note(said: &str, k: &Kit) -> El {
    col()
        .key("signatures-note")
        .w_full()
        .padding(space::S2)
        .items_center()
        .child(text(said.to_string()).font(k.ty.body).color(k.c.text_muted).wrap())
}

/// The row of signature `r`, at `i` in the list; `selected`, it's filled and shows its details.
/// Its icon is in `ink` if the signature is intact.
fn signature_row(r: &Row, i: usize, selected: bool, k: &Kit, ink: Color) -> El {
    let id = RowId::Signature(i);
    let key = row_key(id);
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
    let (glyph, color) = signature_look(&r.signature, k, ink);
    let mut lines = col().w_full().grow(1.0).min_w(0.0).child(title);
    if let Some(service) = &texts.service {
        lines = lines.child(muted(service));
    }
    if let Some(time) = &texts.time {
        lines = lines.child(muted(time));
    }
    if selected {
        let mut details = col().key(format!("{key}-details")).w_full().gap(2.0).pt(space::S1);
        for (i, s) in texts.statements().enumerate() {
            details = details.child(statement(s, format!("{key}-statement{i}"), k, ink).w_full());
        }
        for line in &texts.details {
            details = details.child(muted(line));
        }
        lines = lines.child(details);
    }
    let mut parts = vec![row_look(id, glyph, color, lines)];
    if selected && r.signature.to_trust.is_some() {
        let button = Button::new("Trust this certificate…")
            .variant(ButtonVariant::Neutral)
            .on_press_tx(move |s: &mut State, tx| s.press_trust_button(i, tx))
            .build(k)
            .key(format!("{key}-trust"))
            // Before the list, whose Enter jumps.
            .on_key(move |s: &mut State, e, tx| s.trust_button_key(i, e, tx));
        parts.push(row_button(button));
    }
    list_row(id, selected, k, parts).label(texts.name.clone()).description(texts.description.clone())
}

/// The row of empty signature field `f`, at `i` among them; `selected`, it's filled and shows
/// its "Sign…" button, disabled if the document doesn't allow signing in it, with a line saying
/// why (`blocked`). Its icon is in `ink`.
fn empty_field_row(
    f: &EmptySignatureField,
    i: usize,
    selected: bool,
    blocked: Option<&'static str>,
    k: &Kit,
    ink: Color,
) -> El {
    let id = RowId::EmptyField(i);
    let key = row_key(id);
    let muted = |s: String| text(s).font(k.ty.body).color(k.c.text_muted).wrap().w_full();
    let title = text(empty_fields::TITLE).font(k.ty.body_medium).color(k.c.text_base).truncate().w_full();
    let mut lines = col().w_full().grow(1.0).min_w(0.0).child(title).child(muted(empty_fields::place_line(&f.spot)));
    if let (true, Some(why)) = (selected, blocked) {
        lines = lines.child(muted(why.to_string()));
    }
    let mut parts = vec![row_look(id, &SIGNATURE, ink, lines)];
    if selected {
        let mut button = Button::new("Sign…")
            .variant(ButtonVariant::Neutral)
            .disabled(blocked.is_some())
            .on_press_tx(move |s: &mut State, tx| s.press_sign_button(i, tx));
        // The kit's button gives assistive technology its own help, not the element's.
        if let Some(why) = blocked {
            button = button.help(why);
        }
        parts.push(row_button(button.build(k).key(format!("{key}-sign"))));
    }
    list_row(id, selected, k, parts).label(empty_fields::row_name(&f.spot)).description(blocked.unwrap_or_default())
}

/// What row `id` shows: its icon `glyph` in `color` beside its `lines`. Assistive technology
/// hears the row's name and description instead.
fn row_look(id: RowId, glyph: &'static Icon, color: Color, lines: El) -> El {
    row()
        .w_full()
        .gap(space::S2)
        .items_start()
        .child(icon(glyph, ICON).key(format!("{}-{}", row_key(id), glyph.name)).color(color).mt(2.0))
        .child(lines)
        .a11y_hidden()
}

/// A row's `button`, for beside the row's hidden texts, not among them, so that assistive
/// technology finds it; under them, past the icon.
fn row_button(button: El) -> El {
    row().w_full().pt(space::S1).pl(ICON + space::S2).child(button)
}

/// Row `id` of the list around `parts`, filled if it's `selected`.
fn list_row(id: RowId, selected: bool, k: &Kit, parts: impl IntoIterator<Item = El>) -> El {
    let mut fill = col().w_full().px(space::S2).py(space::S1).radius(radius::MD).hover(k.c.hover);
    if selected {
        fill = fill.fill(SELECTED);
    }
    col()
        .key(row_key(id))
        .role("option")
        .focus_selected(selected)
        .expanded(selected)
        .w_full()
        .pb(space::S1)
        .on_press_tx(move |s: &mut State, tx| s.press_signature_row(id, tx))
        .on_double_press_tx(move |s: &mut State, tx| s.jump_to_signature_row(id, tx))
        .child(fill.children(parts))
}

/// The icon standing for `s` as a whole, and its color: a green seal with a check mark for one
/// that holds up in every way, a seal in `ink` for another intact one, a cross in the danger color
/// for a broken one, a muted question mark for one that can't be checked.
fn signature_look(s: &Signature, k: &Kit, ink: Color) -> (&'static Icon, Color) {
    match s.outcome {
        SignatureOutcome::Intact if holds_up(s) => (&SEAL_CHECK, k.c.success.icon),
        SignatureOutcome::Intact => (&SEAL, ink),
        SignatureOutcome::Broken { .. } => symbol_look(Symbol::Broken, k, ink),
        SignatureOutcome::CantCheck { .. } => symbol_look(Symbol::Question, k, k.c.text_muted),
    }
}

/// `symbol`'s icon, and its color: green for good, yellow for caution, red for broken, else `ink`.
pub(super) fn symbol_look(symbol: Symbol, k: &Kit, ink: Color) -> (&'static Icon, Color) {
    match symbol {
        Symbol::Good => (&CHECK, k.c.success.icon),
        Symbol::Check => (&CHECK, ink),
        Symbol::Caution => (&WARNING, k.c.warning.icon),
        Symbol::Broken => (&X_CIRCLE, k.c.danger.icon),
        Symbol::Question => (&QUESTION, ink),
    }
}

/// `s` beside its symbol, in `ink`, but red if it says what's broken and muted if it says what
/// can't be checked; without a symbol, its text starts where the others' do. Keyed `key`, its
/// symbol with the icon's name after that. For the tab and the signature bar.
pub(super) fn statement(s: &Statement, key: String, k: &Kit, ink: Color) -> El {
    let ink = match s.symbol {
        Some(Symbol::Broken) => k.c.danger.fg,
        Some(Symbol::Question) => k.c.text_muted,
        Some(Symbol::Good | Symbol::Check | Symbol::Caution) | None => ink,
    };
    let symbol = match s.symbol.map(|symbol| symbol_look(symbol, k, ink)) {
        Some((glyph, color)) => icon(glyph, ICON).key(format!("{key}-{}", glyph.name)).color(color),
        None => row().w(ICON),
    };
    beside_icon(Some(symbol), text(s.text.clone()).font(k.ty.body).color(ink)).key(key)
}

/// `said`, a text, beside `icon`, if any, which stands at the first of its lines. It gets
/// narrower than its text, which wraps, also inside a name longer than a line.
pub(super) fn beside_icon(icon: Option<El>, said: El) -> El {
    row()
        .gap(space::S1)
        .items_start()
        .shrink()
        .min_w(0.0)
        .children(icon.map(|icon| icon.mt(2.0)))
        .child(said.wrap_anywhere().shrink().min_w(0.0))
}
