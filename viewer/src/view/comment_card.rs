//! The comment card (see the glossary): beside the comment it belongs to, on its right, or on
//! its left when there's no room, with who wrote it and when, a close button, the file an
//! attachment carries (its name and size only: the viewer never opens or saves it), the comment's
//! whole text, its review states ("Accepted by Ben") and its replies, each with who wrote it and
//! when; the texts the reader can select and copy. Taller than the window allows, it scrolls.
//! It moves with its comment, and doesn't show while that's out of view (it stays open). It
//! isn't modal: the document keeps its keys, and a press on a page closes it.
//!
//! Where the document takes comment edits, the comment's text is a field to edit instead, named
//! "Comment text" and saying "Add a comment…" while empty (see `comments` for when the typing
//! is committed); the replies stay text to select. A text mark's card has the palette's swatches
//! under its byline, a radio group named "Colour", its colour chosen. At its bottom, Delete
//! (see `comments`).
//!
//! A comment's right-click menu is here too ([`comment_context_menu`]).

use rune::{El, Key, KeyEvent, Mods, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, MenuItem, Placement, TextArea, context_menu, popover,
};

use super::icons::TRASH;
use super::marks::swatch_color;
use crate::TOOLBAR_H;
use crate::comments;
use crate::marks::Swatch;
use crate::state::State;

/// The card's width, in points.
const WIDTH: f32 = 320.0;
/// How far it stands off its comment, in points.
const GAP: f32 = 8.0;
/// How far it stays inside the window, in points (as Rune keeps anchored surfaces).
const MARGIN: f32 = 8.0;

/// Adds the open card, if there is one and it shows, to `layer`.
pub(super) fn comment_card(s: &State, k: &Kit, layer: &mut Vec<El>) {
    if !s.card_shows() {
        return;
    }
    let Some((id, comment)) = s.card.and_then(|id| Some((id, s.comment(id)?))) else { return };
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::Ghost)
        .label("Close")
        .on_press_tx(State::commit_and_close_card)
        .build(k)
        .key("card-close");
    // Who wrote it and when, where the document says; the close button stays on the right.
    let byline = comments::byline(comment.author.as_deref(), comment.date).map(|b| byline_el(k, b, "card-byline"));
    let swatches = s.card_swatches().map(|chosen| swatches(chosen, k));
    let header = row()
        .key("card-header")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(col().grow(1.0).gap(6.0).children(byline).children(swatches))
        .child(close);
    // The file it carries, its text, the reviewers' verdicts, then the replies, each under a
    // hairline; one selection, so a drag runs from the text on through the replies, with who
    // wrote each.
    let attachment = comment.attachment.as_ref().map(|a| line_el(k, comments::attachment_line(a), "card-attachment"));
    let text = match s.comment_edits_blocked() {
        None => Some(text_field(s, k)),
        Some(_) => comment.text.clone().map(|t| text_el(k, t, "card-text")),
    };
    let mut body = col().w_full().gap(8.0).selection_group(true).children(attachment).children(text);
    for (n, state) in comment.review_states.iter().enumerate() {
        body = body.child(line_el(k, comments::review_line(state), format!("card-state-{n}")));
    }
    for (n, reply) in comment.replies.iter().enumerate() {
        let byline = comments::byline(reply.author.as_deref(), reply.date)
            .map(|b| byline_el(k, b, format!("card-reply-{n}-byline")).selectable(true));
        let reply = col()
            .key(format!("card-reply-{n}"))
            .w_full()
            .gap(4.0)
            .pt(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
            .children(byline)
            .child(text_el(k, reply.text.clone(), format!("card-reply-{n}-text")));
        body = body.child(reply);
    }
    // Under the replies, outside the part that scrolls, so that it's always at hand.
    let delete = s.comment_edits_blocked().is_none().then(|| {
        let button = Button::new(comments::delete_label(comment))
            .variant(ButtonVariant::Ghost)
            .icon(&TRASH)
            .on_press_tx(State::delete_card_comment)
            .build(k)
            .key("card-delete")
            .label(comments::delete_name(comment));
        row().w_full().child(button)
    });
    let card = col()
        .key("card")
        .role("group")
        .label(comments::name(comment))
        .w(WIDTH)
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .child(header)
        .child(popover::fit_scroll(body))
        .children(delete);
    // At most as tall as the window, inside which Rune keeps it; its text scrolls beyond that.
    let window_h = TOOLBAR_H + s.viewport[1];
    // Presses on the card stay on it, rather than reaching the page under it (which would close it).
    let surface =
        col().key("card-surface").min_h(0.0).max_h(window_h - 2.0 * MARGIN).on_press(|_: &mut State| {}).child(card);
    let anchor = comments::card_anchor_key(id);
    layer.push(popover::anchored(k, popover::raised(k, surface, k.radius.md), &anchor, Placement::RightStart, GAP));
}

/// How wide a swatch is, in points.
const SWATCH: f32 = 16.0;

/// The palette's swatches, a radio group named "Colour", `chosen` drawn and read as chosen; a
/// press on one recolours the card's mark.
fn swatches(chosen: Option<Swatch>, k: &Kit) -> El {
    let mut group = row().key("card-swatches").role("radiogroup").label("Colour").focus_group().gap(6.0);
    for (i, swatch) in Swatch::ALL.into_iter().enumerate() {
        let on = chosen == Some(swatch);
        let mut e = el()
            .key(format!("card-swatch-{}", swatch.name().to_lowercase()))
            .role("radio")
            .label_static(swatch.name())
            .help(swatch.name())
            .size(SWATCH, SWATCH)
            .radius(SWATCH / 2.0)
            .fill(swatch_color(swatch))
            .border(1.0, k.c.border_weak)
            .position_in_set(i + 1, Swatch::ALL.len())
            .focusable(true)
            .focus_selected(on)
            .checked(on)
            .on_press_tx(move |s: &mut State, tx| s.set_card_colour(swatch, tx));
        if on {
            e = e.outline(2.0, 2.0, k.c.border_strong);
        }
        group = group.child(e.focus_ring(2.0, 2.0, k.c.border_focus));
    }
    group
}

/// How many lines the card's text field shows at least.
const FIELD_MIN_ROWS: usize = 2;
/// How many it shows at most, scrolling through the rest.
const FIELD_MAX_ROWS: usize = 12;

/// The card's text field (see `comments`).
fn text_field(s: &State, k: &Kit) -> El {
    TextArea::new(&s.card_text)
        .label("Comment text")
        .placeholder("Add a comment…")
        .width(None)
        .auto_grow(FIELD_MIN_ROWS, FIELD_MAX_ROWS)
        .on_edit(|s: &mut State| &mut s.card_text)
        .on_key(|s: &mut State, e: &KeyEvent, tx: &mut Tx| match e.key {
            Key::Enter if e.mods.cmd => {
                s.commit_card_text(tx);
                true
            }
            // A line break, as Shift+Enter types one: a field's plain Enter would submit.
            Key::Enter => {
                s.card_text.key(&KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Mods::default() } }, None);
                true
            }
            // Before the field, which would only give up focus; a held Esc's repeats do nothing,
            // so that it doesn't close the card it reverted.
            Key::Escape => {
                if !tx.key_repeat() {
                    s.escape_card();
                }
                true
            }
            _ => false,
        })
        .on_blur(|s: &mut State, tx: &mut Tx| s.commit_card_text(tx))
        .build(k)
        .key("card-text")
}

/// Who wrote something in the card and when (see [`comments::byline`]).
fn byline_el(k: &Kit, byline: String, key: impl Into<String>) -> El {
    text(byline).key(key).font(k.ty.body_medium).color(k.c.text_strong).wrap()
}

/// A line in the card about the comment, as the file it carries or a review state: quieter than
/// its text, and selectable with it.
fn line_el(k: &Kit, line: String, key: impl Into<String>) -> El {
    text(line).key(key).font(k.ty.body_medium).color(k.c.text_muted).wrap().w_full().selectable(true)
}

/// A comment's or a reply's text in the card: wrapped, and selectable to copy.
fn text_el(k: &Kit, content: String, key: impl Into<String>) -> El {
    text(content).key(key).font(k.ty.body).color(k.c.text_base).wrap().w_full().selectable(true)
}

/// `area` (the document's viewport, with the Mark menu) with a comment's menu as its context
/// menu, open where the right-click on the comment landed: Edit comment, a text mark's colours
/// (its own checked), and Delete as in the card; on a read-only document Open comment alone.
pub(super) fn comment_context_menu(s: &State, area: El, k: &Kit, layer: &mut Vec<El>) -> El {
    let menu = s.comment_menu;
    let mut m = context_menu("commentmenu", area, menu.map(|m| m.at))
        .label("Comment")
        .on_close(|s: &mut State| s.comment_menu = None);
    if let Some(comment) = menu.and_then(|m| s.comment(m.id)) {
        let editable = s.comment_edits_blocked().is_none();
        let open = if editable { "Edit comment" } else { "Open comment" };
        m = m.item(MenuItem::new(open).key("commentmenu-edit").on_select_tx(State::open_menu_comment));
        if let Some(chosen) = menu.and_then(|m| s.mark_swatch_of(m.id)) {
            m = m.separator().group_label("Colour");
            for swatch in Swatch::ALL {
                let dot = el().size(12.0, 12.0).radius(6.0).fill(swatch_color(swatch)).a11y_hidden();
                let item = MenuItem::new(swatch.name())
                    .key(format!("commentmenu-swatch-{}", swatch.name().to_lowercase()))
                    .lead(dot)
                    .checked(chosen == Some(swatch))
                    .on_select_tx(move |s: &mut State, tx| s.set_menu_comment_colour(swatch, tx));
                m = m.item(item);
            }
        }
        if editable {
            let delete = MenuItem::new(comments::delete_label(comment))
                .key("commentmenu-delete")
                .icon(&TRASH)
                .on_select_tx(State::delete_menu_comment);
            m = m.separator().item(delete);
        }
    }
    // Sized as the viewport it wraps: the rest of the column.
    m.build(k, layer).w_full().grow(1.0).min_h(0.0)
}
