//! The sidebar's Comments tab: the heading "Comments", then the comment list (see
//! `crate::comment_list`) under a heading for each page that has comments, or a line saying the
//! document has none.
//!
//! A row shows its comment's kind as an icon beside who wrote it and when, the start of its
//! text (its kind's name without one), the file it carries, its latest review state and how many
//! replies it has. Assistive technology reads its name (kind and author), then the rest.

use pdfcore::CommentKind;
use rune::tok::{self, radius, space};
use rune::{El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::Kit;

use super::icons::{
    CARET_UP, CIRCLE, HIGHLIGHTER, LINE_SEGMENT, LINE_SEGMENTS, NOTE, PAPERCLIP, POLYGON, SCRIBBLE, SQUARE, STAMP,
    SWAP, TEXT_STRIKETHROUGH, TEXT_UNDERLINE, TEXTBOX, WAVE_SINE,
};
use crate::comment_list::{LIST, Row, SCROLL, page_key, row_key, row_texts};
use crate::comments::name;
use crate::state::State;

/// How many lines of a comment's text its row shows at most, as its tooltip does.
const TEXT_LINES: usize = 3;
/// The kind icon's size.
const ICON: f32 = 16.0;

/// The Comments tab.
pub(super) fn comments_tab(s: &State, k: &Kit, t: &tok::Theme) -> El {
    let heading = row()
        .key("comments-heading")
        .w_full()
        .px(space::S1)
        .child(text("Comments").role("heading").level(2).font(k.ty.body_medium).color(k.c.text_strong));
    let tab = col().key("comments-tab").w_full().grow(1.0).min_h(0.0).gap(space::S1).child(heading);
    let rows = s.comment_list.rows();
    if rows.is_empty() {
        return tab.child(empty(s, k));
    }
    let mut items = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        if i == 0 || rows[i - 1].id.page != r.id.page {
            items.push(page_heading(r.id.page, k));
        }
        items.push(comment_row(r, k, t));
    }
    let viewport = col()
        .key(SCROLL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().gap(space::S1).children(items));
    tab.child(col().key(LIST).role("list").label("Comments").w_full().grow(1.0).min_h(0.0).child(viewport))
}

/// The heading over page `page`'s comments.
fn page_heading(page: usize, k: &Kit) -> El {
    text(format!("Page {}", page + 1))
        .key(page_key(page))
        .role("heading")
        .level(3)
        .font(k.ty.body_medium)
        .color(k.c.text_muted)
        .px(space::S2)
        .pt(space::S1)
}

/// The row of comment `r`.
fn comment_row(r: &Row, k: &Kit, t: &tok::Theme) -> El {
    let key = row_key(r.id);
    let texts = row_texts(&r.comment);
    let muted = |s: String| text(s).font(k.ty.body).color(k.c.text_muted).truncate().w_full();
    let mut lines = col().w_full().grow(1.0).min_w(0.0);
    if let Some(byline) = &texts.byline {
        lines = lines.child(muted(byline.clone()));
    }
    lines = lines.child(
        text(texts.text.clone())
            .key(format!("{key}-text"))
            .font(k.ty.body)
            .color(k.c.text_base)
            .max_lines(TEXT_LINES)
            .w_full(),
    );
    // Assistive technology hears the author in the name, and the date on its own.
    let mut description: Vec<String> = r.comment.date.iter().map(ToString::to_string).collect();
    // Without text its kind is in the name already.
    if r.comment.text.is_some() {
        description.push(texts.text);
    }
    for line in [texts.file, texts.review, texts.replies].into_iter().flatten() {
        lines = lines.child(muted(line.clone()));
        description.push(line);
    }
    let look = row()
        .w_full()
        .gap(space::S2)
        .items_start()
        .child(icon(kind_icon(r.comment.kind), ICON).color(t.text).mt(2.0))
        .child(lines);
    col()
        .key(key)
        .role("listitem")
        .label(name(&r.comment))
        .description(description.join("\n"))
        .w_full()
        .px(space::S2)
        .py(space::S1)
        .radius(radius::MD)
        .child(look.a11y_hidden())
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
