//! The comment list (see the glossary) on the sidebar's Comments tab: every comment of the open
//! document that reacts (no replies, no hidden ones, a group as its head), read from all its
//! pages when it opens and after every edit (see `edit`), as the attached files are.
//!
//! The list goes by page, and on a page from the top of a comment's area down, then from its
//! left, as the reader sees the page (page points are after its rotation); comments level with
//! each other go in the page's annotation order. What each row says is worked out as the list
//! is read, so a frame only builds the rows in view (the list may be long).
//!
//! Choosing a row (a click on it, or a key) selects it, jumps to its comment and opens its card,
//! the list keeping the keys. The view stays put where the comment's area is entirely in view
//! already; otherwise it brings the area's top near the viewport's top, a small margin below
//! it, and its left into view where that's out of it sideways; in Single page it turns to the
//! comment's page. A run of such jumps is one place in the history, as the outline tree's are
//! (see `history`). The card opens even where its page's comments, read with the page's text,
//! aren't yet: they're taken from the list.
//!
//! While the sidebar shows the Comments tab, the list follows the card: a card opened on the
//! page selects its row and scrolls it into view, as switching to the tab (or showing the
//! sidebar on it) does with a card open. The selected comment stays selected after the card
//! closes, and follows edits as the card does (see `edit`); it goes with its comment.
//!
//! The list is one focus stop, as the Files list (see `attached_files`): a click on a row gives
//! it the keys; Up and Down choose the previous or next comment (from nothing, the first), Home
//! and End the first and last; Delete or Backspace deletes the selected comment, as the card's
//! Delete does, where the document takes comment edits; Esc closes the card (or drops its
//! typing), else goes back to the document. After a delete from the list the next row (else the one before) is selected,
//! without a jump or its card. A right-click on a row selects it and opens its comment's menu
//! there (see `view::comment_menu`); its Edit comment chooses the comment, its field taking the
//! keys, and its Delete deletes as the Delete key does.

use pdfcore::{Comment, Document, Point, Rect};
use rune::{Key, KeyEvent, Mods, PointerPress, Tx};

use crate::comments::{
    CommentId, CommentMenu, MenuFrom, attachment_line, byline, card_anchor, kind_name, name, reply_count, review_line,
    tooltip_text,
};
use crate::position::Position;
use crate::sidebar::{SidebarTab, list_move};
use crate::state::State;
use crate::view_mode::ViewMode;

/// The list's key.
pub(crate) const LIST: &str = "comments";
/// The key of the list's scroll viewport.
pub(crate) const SCROLL: &str = "comments-scroll";

/// How far below the viewport's top a jump brings a comment's area, and how far from its left
/// where it moves sideways, in screen points.
const MARGIN: f32 = 16.0;

/// The key of the row of comment `id`.
pub(crate) fn row_key(id: CommentId) -> String {
    format!("comment-row{}-{}", id.page, id.order)
}

/// The key of the heading over page `page`'s comments.
pub(crate) fn page_key(page: usize) -> String {
    format!("comments-page{page}")
}

/// One comment of the list.
pub(crate) struct Row {
    pub(crate) id: CommentId,
    pub(crate) comment: Comment,
    /// What its row says.
    pub(crate) texts: RowTexts,
}

/// A line of the list as it shows: the heading over a page's comments, or a comment's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// The heading over this page's comments.
    Page(usize),
    /// The row of the comment at this place in [`CommentList::rows`].
    Comment(usize),
}

/// The open document's comments, as the Comments tab lists them.
#[derive(Default)]
pub(crate) struct CommentList {
    /// In the list's order.
    rows: Vec<Row>,
    /// The rows with a heading before each page's first.
    lines: Vec<Line>,
    /// The selected comment; None while none is.
    selected: Option<CommentId>,
}

impl CommentList {
    /// Every comment of `document` that reacts, in the list's order.
    pub(crate) fn read(document: &Document) -> CommentList {
        let rows = (0..document.page_count())
            .flat_map(|page| {
                document.comments(page).into_iter().map(move |comment| Row {
                    id: CommentId { page, order: comment.order },
                    comment,
                    texts: Default::default(),
                })
            })
            .collect();
        CommentList::new(rows)
    }

    /// `rows` in the list's order.
    fn new(rows: Vec<Row>) -> CommentList {
        let mut placed: Vec<(Place, Row)> =
            rows.into_iter().map(|r| (Place::of(r.id, bounds(&r.comment)), r)).collect();
        placed.sort_by(|(a, _), (b, _)| a.cmp(b));
        let rows: Vec<Row> =
            placed.into_iter().map(|(_, r)| Row { texts: row_texts(r.id.page, &r.comment), ..r }).collect();
        let mut lines = Vec::with_capacity(rows.len());
        for (i, r) in rows.iter().enumerate() {
            if i == 0 || rows[i - 1].id.page != r.id.page {
                lines.push(Line::Page(r.id.page));
            }
            lines.push(Line::Comment(i));
        }
        CommentList { rows, lines, selected: None }
    }

    /// The document's comments now those of `document`: the selected comment stays selected if
    /// it's still there (its id moved with any edit already, see [`CommentList::follow`]).
    pub(crate) fn refresh(&mut self, document: &Document) {
        let selected = self.selected;
        *self = CommentList::read(document);
        self.selected = selected.filter(|&id| self.row(id).is_some());
    }

    /// The selected comment follows an edit: `moved` gives where it is now, None if it went.
    pub(crate) fn follow(&mut self, moved: impl Fn(CommentId) -> Option<CommentId>) {
        self.selected = self.selected.and_then(moved);
    }

    /// The selected comment, if one is.
    pub(crate) fn selected(&self) -> Option<CommentId> {
        self.selected
    }

    /// The row of comment `id`, if the list has it.
    pub(crate) fn row(&self, id: CommentId) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Page `page`'s comments, in the page's annotation order, as it reads them with its text.
    fn comments_on(&self, page: usize) -> Vec<Comment> {
        let mut comments: Vec<Comment> =
            self.rows.iter().filter(|r| r.id.page == page).map(|r| r.comment.clone()).collect();
        comments.sort_by_key(|c| c.order);
        comments
    }

    /// The comments, in the list's order.
    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The lines of the list, top to bottom.
    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The key of the list's line at `i` (see [`CommentList::lines`]); empty past the end.
    pub(crate) fn line_key(&self, i: usize) -> String {
        match self.lines.get(i) {
            Some(Line::Page(page)) => page_key(*page),
            Some(&Line::Comment(r)) => row_key(self.rows[r].id),
            None => String::new(),
        }
    }
}

impl State {
    /// Chooses comment `id` in the list: [`State::open_listed_comment`], the list keeping (or
    /// taking) the keys rather than the card's field.
    pub(crate) fn choose_comment(&mut self, id: CommentId, tx: &mut Tx) {
        if self.open_listed_comment(id, tx) {
            self.card_text.focused = false;
            tx.focus(LIST, false);
        }
    }

    /// Selects comment `id` in the list, jumps to it (see the module's doc) as part of a run of
    /// tree jumps, and opens its card. False if the list hasn't got it.
    pub(crate) fn open_listed_comment(&mut self, id: CommentId, tx: &mut Tx) -> bool {
        if self.no_pages() || self.comment_list.row(id).is_none() {
            return false;
        }
        self.comment_list.selected = Some(id);
        self.remember_tree_jump(tx, |s, tx| s.show_comment(id, tx));
        self.take_listed_comments(id.page);
        self.open_card(id, tx);
        true
    }

    /// Deletes comment `id` (see [`State::delete_comment`]) and selects the row after its own,
    /// else the one before, scrolled into view, without a jump or its card. After the last one,
    /// the keys go back to the document.
    pub(crate) fn delete_listed_comment(&mut self, id: CommentId, tx: &mut Tx) {
        let Some(at) = self.comment_list.rows.iter().position(|r| r.id == id) else { return };
        self.take_listed_comments(id.page);
        if !self.delete_comment(id, tx) {
            return;
        }
        // One row went (a group and replies are in their head's row), so the next is at `at`.
        let rows = &self.comment_list.rows;
        let next = rows.get(at).or_else(|| rows.get(at.checked_sub(1)?)).map(|r| r.id);
        self.comment_list.selected = next;
        match next {
            Some(next) => tx.scroll_into_view_in(LIST, row_key(next)),
            // The list goes, and the keys with it to the document (not to whatever's near it).
            None => tx.blur(),
        }
    }

    /// A right-click on comment `id`'s row, at window point `at`: selects it, the list taking the
    /// keys (they come back to it as the menu closes), and opens its comment's menu there. The
    /// card's typing is committed first, as on the page (see `comments`).
    pub(crate) fn open_comment_row_menu(&mut self, id: CommentId, at: PointerPress, tx: &mut Tx) {
        if self.comment_list.row(id).is_none() {
            return;
        }
        self.commit_card_text(tx);
        self.comment_list.selected = Some(id);
        self.take_listed_comments(id.page);
        // The card's field gives up the keys too where its comment is out of view (and the field
        // with it), so as not to take them back as it shows again.
        self.card_text.focused = false;
        tx.focus(LIST, false);
        if self.comment(id).is_some() {
            self.overlays.comment_menu = Some(CommentMenu { id, at, from: MenuFrom::List });
        }
    }

    /// A key in the list, which has the focus. True if the list used it; the rest go on to the
    /// window's keys.
    pub(crate) fn comment_list_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if e.mods != Mods::default() {
            return false;
        }
        match e.key {
            // A held Esc's repeats do nothing, so that it doesn't leave the list after closing
            // the card.
            Key::Escape if tx.key_repeat() => {}
            // Esc closes the comment card (its typing first, there while its comment is out of
            // view) before it does anything else, as the window's Esc does.
            Key::Escape if self.card.is_some() => self.escape_card(),
            Key::Escape => tx.blur(),
            // Backspace too, as in the Files list.
            Key::Delete | Key::Backspace => {
                if let Some(id) = self.comment_list.selected {
                    self.delete_listed_comment(id, tx);
                }
            }
            _ => {
                let rows = &self.comment_list.rows;
                let at = self.comment_list.selected.and_then(|id| rows.iter().position(|r| r.id == id));
                let Some(to) = list_move(&e.key, at, rows.len()) else { return false };
                if let Some(to) = to {
                    self.choose_comment(rows[to].id, tx);
                }
            }
        }
        true
    }

    /// Brings comment `id` into view: nothing where its area is entirely in view; otherwise its
    /// top near the viewport's top and, where it's out of view sideways, its left near the
    /// viewport's left. In Single page it turns to its page. The card shows only while the top
    /// of what it opens beside does (see [`State::card_shows`]): in an area taller than the
    /// viewport, where that's further down, it's that top that comes near the viewport's top;
    /// in one wider than the viewport, where that's further right, its left near the viewport's
    /// left.
    fn show_comment(&mut self, id: CommentId, tx: &mut Tx) {
        let Some((area, anchor)) =
            self.comment_list.row(id).and_then(|r| Some((bounds(&r.comment)?, card_anchor(&r.comment)?)))
        else {
            return self.go_to_page(id.page, tx);
        };
        let at = |x: f64, y: f64| self.viewport_point(Position { page: id.page, point: Point::new(x, y) });
        let (Some([x0, y0]), Some([x1, y1])) = (at(area.x0, area.y0), at(area.x1, area.y1)) else { return };
        let [w, h] = self.viewport;
        let shown = self.view_mode == ViewMode::Continuous || id.page == self.page;
        let across = x0 >= 0.0 && x1 <= w;
        if shown && across && y0 >= 0.0 && y1 <= h {
            return;
        }
        if self.view_mode == ViewMode::SinglePage {
            self.show_page(id.page, tx);
        }
        let beyond = |from: f64, to: f64, size: f32| (to - from) as f32 * self.zoom + MARGIN > size;
        let left = if beyond(area.x0, anchor.x0, w) { anchor.x0 } else { area.x0 };
        let top = if beyond(area.y0, anchor.y0, h) { anchor.y0 } else { area.y0 };
        let corner = Position { page: id.page, point: Point::new(left, top) };
        let Some([to_left, y]) = self.scroll_for(corner, [MARGIN, MARGIN]) else { return };
        let x = if across { self.scroll.get()[0] } else { to_left };
        self.jump_to(x, y, tx);
    }

    /// Page `page`'s comments, taken from the list where they aren't read yet (they come with the
    /// page's text), so a card, a comment's menu or a delete can act on them there.
    fn take_listed_comments(&mut self, page: usize) {
        let comments = self.comment_list.comments_on(page);
        if let Some(p) = self.doc.as_mut().and_then(|d| d.pages.get_mut(page))
            && p.comments.is_empty()
        {
            p.comments = comments;
        }
    }

    /// While the sidebar shows the Comments tab, the open card's row is selected and scrolled
    /// into view.
    pub(crate) fn list_follows_card(&mut self, tx: &mut Tx) {
        let Some(id) = self.card.filter(|&id| self.comment_list.row(id).is_some()) else { return };
        if self.sidebar_shown() && self.sidebar_tab() == SidebarTab::Comments {
            self.comment_list.selected = Some(id);
            tx.scroll_into_view_in(LIST, row_key(id));
        }
    }
}

/// What a comment's row says, besides its kind's icon.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct RowTexts {
    /// Who wrote it and when, as far as the document says (see [`byline`]).
    pub(crate) byline: Option<String>,
    /// The start of its text, as its tooltip shows it (see [`tooltip_text`]); its kind's name
    /// without one.
    pub(crate) text: String,
    /// The file it carries (see [`attachment_line`]).
    pub(crate) file: Option<String>,
    /// Its latest review state (see [`review_line`]).
    pub(crate) review: Option<String>,
    /// How many replies it has (see [`reply_count`]).
    pub(crate) replies: Option<String>,
    /// What assistive technology reads as its name: its kind and author (see [`name`]).
    pub(crate) name: String,
    /// And then: its page (the headings are only shown, so the list holds only its rows), its
    /// date, its text, and the lines under it, each on a line of its own.
    pub(crate) description: String,
}

/// What the row of `comment`, on page `page`, says. A text box's text shows too, unlike in its
/// tooltip: the list has no page showing it.
pub(crate) fn row_texts(page: usize, comment: &Comment) -> RowTexts {
    let text = comment.text.as_deref().map_or_else(|| kind_name(comment.kind).to_string(), tooltip_text);
    let file = comment.attachment.as_ref().map(attachment_line);
    // In date order: the last is the latest.
    let review = comment.review_states.last().map(review_line);
    let replies = reply_count(comment);
    // Without text its kind is in the name already.
    let said = comment.text.is_some().then(|| text.clone());
    let description: Vec<String> = [
        Some(format!("Page {}", page + 1)),
        comment.date.map(|d| d.to_string()),
        said,
        file.clone(),
        review.clone(),
        replies.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    RowTexts {
        byline: byline(comment.author.as_deref(), comment.date),
        text,
        file,
        review,
        replies,
        name: name(comment),
        description: description.join("\n"),
    }
}

/// The bounds of `comment`'s area, in page points; None if it has none.
pub(crate) fn bounds(comment: &Comment) -> Option<Rect> {
    comment.area.part_bounds().into_iter().reduce(|a, b| a.union(b))
}

/// Where a comment goes in the list: its page, the top and the left of its area (`bounds`; one
/// without an area before the others of its page), then its place in the page's annotation
/// order.
#[derive(Debug, PartialEq)]
struct Place {
    page: usize,
    /// The top and the left of its area.
    at: Option<(f64, f64)>,
    order: usize,
}

impl Place {
    fn of(id: CommentId, bounds: Option<Rect>) -> Place {
        Place { page: id.page, at: bounds.map(|b| (b.y0, b.x0)), order: id.order }
    }

    fn cmp(&self, other: &Place) -> std::cmp::Ordering {
        let at = match (self.at, other.at) {
            (Some((top, left)), Some((other_top, other_left))) => {
                top.total_cmp(&other_top).then(left.total_cmp(&other_left))
            }
            (a, b) => a.is_some().cmp(&b.is_some()),
        };
        self.page.cmp(&other.page).then(at).then(self.order.cmp(&other.order))
    }
}

#[cfg(test)]
mod tests {
    use pdfcore::{Attachment, CommentKind, Reply, ReviewState, Verdict};

    use super::*;
    use crate::comments::tests::bare;

    /// A comment's page, its place in the page's annotation order, and the top-left corner of
    /// its area if it has one.
    type At = (usize, usize, Option<(f64, f64)>);

    /// The comments at `places` in the list's order, as (page, order).
    fn listed(places: &[At]) -> Vec<(usize, usize)> {
        let mut places: Vec<Place> = places
            .iter()
            .map(|&(page, order, at)| {
                Place::of(CommentId { page, order }, at.map(|(x, y)| Rect::new(x, y, x + 10.0, y + 10.0)))
            })
            .collect();
        places.sort_by(Place::cmp);
        places.into_iter().map(|p| (p.page, p.order)).collect()
    }

    #[test]
    fn comments_go_by_page_then_top_to_bottom_then_left_to_right() {
        let at = |x, y| Some((x, y));
        assert_eq!(
            listed(&[
                (1, 0, at(10.0, 10.0)),
                (0, 0, at(10.0, 500.0)),
                (0, 1, at(300.0, 100.0)),
                (0, 2, at(20.0, 100.0))
            ]),
            [(0, 2), (0, 1), (0, 0), (1, 0)],
        );
    }

    #[test]
    fn comments_level_with_each_other_go_in_annotation_order_and_one_without_an_area_goes_first() {
        let at = |x, y| Some((x, y));
        assert_eq!(listed(&[(0, 3, at(50.0, 50.0)), (0, 1, at(50.0, 50.0)), (0, 2, None)]), [(0, 2), (0, 1), (0, 3)]);
        // Even before one reaching above the page.
        assert_eq!(listed(&[(0, 0, at(-5.0, -5.0)), (0, 1, None)]), [(0, 1), (0, 0)]);
    }

    /// A PDF of one page, 200 points wide and 100 high, turned a quarter clockwise, with a note
    /// at its bottom left ("A") and one at its top right ("B"), "B" first in its annotations.
    fn turned_page() -> Document {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate 90 /Annots [4 0 R 5 0 R] >>",
            "<< /Type /Annot /Subtype /Text /Rect [180 80 190 90] /Contents (B) >>",
            "<< /Type /Annot /Subtype /Text /Rect [10 10 20 20] /Contents (A) >>",
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes(),
        );
        Document::open(std::sync::Arc::new(pdf)).expect("a valid PDF")
    }

    #[test]
    fn the_list_reads_a_turned_page_as_the_reader_sees_it_not_in_annotation_order() {
        // Turned a quarter clockwise, the page's bottom left is its top left, and its top
        // right its bottom right.
        let list = CommentList::read(&turned_page());
        let texts: Vec<_> = list.rows().iter().map(|r| r.comment.text.as_deref()).collect();
        assert_eq!(texts, [Some("A"), Some("B")]);
    }

    fn reply(text: &str) -> Reply {
        Reply { author: None, date: None, text: text.to_string() }
    }

    fn state(verdict: Verdict, author: &str) -> ReviewState {
        ReviewState { verdict, author: Some(author.to_string()) }
    }

    #[test]
    fn a_row_says_who_wrote_the_comment_and_when_its_texts_first_lines_its_latest_review_state_and_its_replies() {
        let note = Comment {
            author: Some("Anna".into()),
            review_states: vec![state(Verdict::Rejected, "Ben"), state(Verdict::Accepted, "Zoë")],
            replies: vec![reply("Yes"), reply("No")],
            ..bare(CommentKind::Note, Some("1\n2\n3\n4"))
        };
        assert_eq!(
            row_texts(2, &note),
            RowTexts {
                byline: Some("Anna".into()),
                text: "1\n2\n3…".into(),
                file: None,
                review: Some("Accepted by Zoë".into()),
                replies: Some("2 replies".into()),
                name: "Note by Anna".into(),
                description: "Page 3\n1\n2\n3…\nAccepted by Zoë\n2 replies".into(),
            }
        );
        let one = Comment { replies: vec![reply("Yes")], ..bare(CommentKind::Note, Some("Hi")) };
        assert_eq!(row_texts(0, &one).replies.as_deref(), Some("1 reply"));
    }

    #[test]
    fn a_row_without_text_says_the_kind_and_an_attachments_row_names_its_file() {
        let plain = row_texts(0, &bare(CommentKind::Highlight, None));
        let page = "Page 1".to_string();
        let highlight = "Highlight".to_string();
        assert_eq!(
            plain,
            RowTexts { text: highlight.clone(), name: highlight, description: page, ..Default::default() }
        );
        let attachment = Comment {
            attachment: Some(Attachment { name: "notes.txt".into(), size: None }),
            ..bare(CommentKind::Attachment, None)
        };
        let attachment = row_texts(0, &attachment);
        assert_eq!((attachment.text.as_str(), attachment.file.as_deref()), ("Attachment", Some("File: notes.txt")));
        assert_eq!(attachment.description, "Page 1\nFile: notes.txt");
    }

    #[test]
    fn a_text_boxs_row_shows_its_text_which_the_list_has_no_page_for() {
        assert_eq!(row_texts(0, &bare(CommentKind::TextBox, Some("On the page"))).text, "On the page");
    }
}
