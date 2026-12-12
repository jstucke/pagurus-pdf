//! The sidebar's Comments tab: the heading "Comments", then the comment list (see
//! `crate::comment_list`) under a heading for each page that has comments, or a line saying the
//! document has none.
//!
//! A row shows its comment's kind as an icon beside who wrote it and when, the start of its
//! text (its kind's name without one), the file it carries, its latest review state and how many
//! replies it has. Assistive technology reads its name (kind and author), then its page and the
//! rest. The selected row is filled; a click on a row chooses it, the list taking the keys, and
//! a right-click opens its comment's menu (see `crate::comment_list`). Only the lines in and
//! near the view are built.

use std::borrow::Cow;
use std::rc::Rc;

use pdfcore::CommentKind;
use rune::tok::{self, radius, space};
use rune::{Color, El, GrowthSpec, Icon, ScrollSpec, col, el, icon, row, text};
use rune_kit::Kit;

use super::SELECTED;
use super::comment_menu::comment_context_menu;
use super::icons::{
    CARET_UP, CIRCLE, HIGHLIGHTER, LINE_SEGMENT, LINE_SEGMENTS, NOTE, PAPERCLIP, POLYGON, SCRIBBLE, SQUARE, STAMP,
    SWAP, TEXT_STRIKETHROUGH, TEXT_UNDERLINE, TEXTBOX, WAVE_SINE,
};
use crate::comment_list::{LIST, Line, Row, SCROLL, page_key, row_key};
use crate::comments::MenuFrom;
use crate::state::State;

/// How many lines of a comment's text its row shows at most, as its tooltip does.
const TEXT_LINES: usize = 3;
/// The kind icon's size.
const ICON: f32 = 16.0;
/// About how tall a line of the list is, until it's laid out.
const ESTIMATED_ROW_H: f32 = 72.0;

/// The Comments tab. A row's open menu goes in `layer`.
pub(super) fn comments_tab(s: &State, k: &Kit, t: &tok::Theme, layer: &mut Vec<El>) -> El {
    let heading = row()
        .key("comments-heading")
        .w_full()
        .px(space::S1)
        .child(text("Comments").role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong));
    let tab = col().key("comments-tab").w_full().grow(1.0).min_h(0.0).gap(space::S1).child(heading);
    if s.comment_list.rows().is_empty() {
        return tab.child(empty(s, k));
    }
    let kit = Rc::new(k.clone());
    let ink = t.text;
    let line = move |s: &State, i: usize| -> El {
        let list = &s.comment_list;
        match list.lines().get(i) {
            Some(Line::Page(page)) => page_heading(*page, &kit),
            Some(&Line::Comment(r)) => {
                let row = &list.rows()[r];
                comment_row(row, list.selected() == Some(row.id), &kit, ink)
            }
            None => el(),
        }
    };
    let lines = col().key("comment-lines").w_full().growth(GrowthSpec::default()).virtual_rows(
        s.comment_list.lines().len(),
        ESTIMATED_ROW_H,
        |s: &State, i| Cow::Owned(s.comment_list.line_key(i)),
        line,
    );
    let viewport =
        col().key(SCROLL).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(lines);
    // Focus stays on the list; the selected row is what a screen reader follows.
    let mut list = col().key(LIST).role("listbox").label("Comments").focusable(true).w_full().grow(1.0).min_h(0.0);
    if let Some(id) = s.comment_list.selected() {
        list = list.active_descendant(row_key(id));
    }
    let list = list.on_key(|s: &mut State, e, tx| s.comment_list_key(e, tx)).child(viewport);
    tab.child(comment_context_menu(s, list, MenuFrom::List, k, layer))
}

/// The heading over page `page`'s comments. Assistive technology hears the page with each row
/// instead, as a list holds only its items.
fn page_heading(page: usize, k: &Kit) -> El {
    text(format!("Page {}", page + 1))
        .key(page_key(page))
        .font(k.ty.body_medium)
        .color(k.c.text_muted)
        .w_full()
        .px(space::S2)
        .pt(space::S1)
        .pb(space::S1)
        .a11y_hidden()
}

/// The row of comment `r`, filled if it's `selected`, its icon in `ink`.
fn comment_row(r: &Row, selected: bool, k: &Kit, ink: Color) -> El {
    let key = row_key(r.id);
    let texts = &r.texts;
    let muted = |s: &str| text(s.to_string()).font(k.ty.body).color(k.c.text_muted).truncate().w_full();
    let mut lines = col().w_full().grow(1.0).min_w(0.0);
    if let Some(byline) = &texts.byline {
        lines = lines.child(muted(byline));
    }
    lines = lines.child(
        text(texts.text.clone())
            .key(format!("{key}-text"))
            .font(k.ty.body)
            .color(k.c.text_base)
            .max_lines(TEXT_LINES)
            .w_full(),
    );
    for line in [&texts.file, &texts.review, &texts.replies].into_iter().flatten() {
        lines = lines.child(muted(line));
    }
    let look = row()
        .w_full()
        .gap(space::S2)
        .items_start()
        .child(icon(kind_icon(r.comment.kind), ICON).color(ink).mt(2.0))
        .child(lines);
    let id = r.id;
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
        .w_full()
        .pb(space::S1)
        .on_press_tx(move |s: &mut State, tx| s.choose_comment(id, tx))
        .on_secondary_press(move |s: &mut State, at, tx| s.open_comment_row_menu(id, at, tx))
        .child(fill.child(look.a11y_hidden()))
}

/// The icon of a comment of `kind`.
fn kind_icon(kind: CommentKind) -> &'static Icon {
    match kind {
        CommentKind::Note => &NOTE,
        CommentKind::TextBox => &TEXTBOX,
        CommentKind::Highlight => &HIGHLIGHTER,
        CommentKind::Underline => &TEXT_UNDERLINE,
        CommentKind::Squiggly => &WAVE_SINE,
        CommentKind::StrikeOut => &TEXT_STRIKETHROUGH,
        CommentKind::Line => &LINE_SEGMENT,
        CommentKind::Square => &SQUARE,
        CommentKind::Circle => &CIRCLE,
        CommentKind::Polygon => &POLYGON,
        CommentKind::PolyLine => &LINE_SEGMENTS,
        CommentKind::Ink => &SCRIBBLE,
        CommentKind::Stamp => &STAMP,
        CommentKind::InsertedText => &CARET_UP,
        CommentKind::ReplacedText => &SWAP,
        CommentKind::Attachment => &PAPERCLIP,
    }
}

/// What the tab shows for a document without comments: a line saying so, and where it takes
/// comments, how to add one.
fn empty(s: &State, k: &Kit) -> El {
    let mut e = col()
        .key("comments-empty")
        .w_full()
        .padding(space::S2)
        .gap(space::S2)
        .items_center()
        .child(text("No comments").font(k.ty.body).color(k.c.text_muted));
    if s.comment_edits_blocked().is_none() {
        e = e.child(text("To add one, select text and right-click it").font(k.ty.body).color(k.c.text_muted).wrap());
    }
    e
}
