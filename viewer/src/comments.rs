//! Comments (see the glossary): the ones that react (all but replies and hidden ones), what the
//! reader is told about them (their name, tooltip, bylines and review states), and the comment
//! card that a click on one opens. A click or drag on one goes through `annotations`, as a link's
//! does.
//!
//! Where the document takes comment edits, the card's text is a field, focused as the card opens.
//! Typing in it changes nothing until it's committed, as one edit setting the comment's text
//! ([`Edit::SetText`]): by Ctrl+Enter, by focus leaving the field (a press outside it), as the
//! close button, a page turn, jump, pan or view mode change closes the card, and before anything
//! that saves, prints, closes or replaces the document. Text that is the comment's
//! already, but for spaces around it, is no edit. Esc throws the typing away; with none, it
//! closes the card. Inside the field Ctrl+Z and Ctrl+Shift+Z undo and redo the typing, never the
//! document's edits. After any edit the field takes its comment's text again if the edit changed
//! that (an undo of its commit), and keeps the typing otherwise.
//!
//! A text mark's card has the five colours of the palette, its own one chosen (none if it's in
//! another colour, as marks from other apps may be). A press on another recolours it, as one
//! edit ([`Edit::SetColour`]) after any typing's.

use pdfcore::{Attachment, Comment, CommentKind, Date, Edit, Point, Rect, ReviewState, Verdict};
use rune::Tx;

use crate::marks::{Swatch, now};
use crate::position::Position;
use crate::state::State;

/// A comment of the open document that reacts: its page and its place in the page's
/// annotations ([`Comment::order`]). Edits keep it: page edits move its page (see `edit`), and
/// a text mark is appended to its page's annotations, after the comments there. So the open card
/// stays on its comment across rebuilds, and closes when an undo takes it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommentId {
    /// Its page.
    pub(crate) page: usize,
    /// Its place in that page's annotation order.
    pub(crate) order: usize,
}

/// How many lines of a comment's text its tooltip shows at most.
const TOOLTIP_LINES: usize = 3;
/// About how many characters of a comment's text its tooltip shows at most.
const TOOLTIP_CHARS: usize = 300;
/// How near a drawing's stroke the pointer is on it, in screen points.
const STROKE_TOLERANCE: f32 = 4.0;
/// How long a stretch of a stroke one element over the page covers at most, in page points.
const STRETCH: f64 = 24.0;

/// What `comment` is called, for assistive tech and the card: its kind and author ("Highlight
/// by Anna"), or its kind alone.
pub(crate) fn name(comment: &Comment) -> String {
    let kind = kind_name(comment.kind);
    match &comment.author {
        Some(author) => format!("{kind} by {author}"),
        None => kind.to_string(),
    }
}

/// Is a comment of `kind` a text mark, whose colour its card changes?
pub(crate) fn is_text_mark(kind: CommentKind) -> bool {
    matches!(kind, CommentKind::Highlight | CommentKind::Underline | CommentKind::Squiggly | CommentKind::StrikeOut)
}

/// What a comment of `kind` is called ("Highlight").
fn kind_name(kind: CommentKind) -> &'static str {
    match kind {
        CommentKind::Note => "Note",
        CommentKind::TextBox => "Text box",
        CommentKind::Highlight => "Highlight",
        CommentKind::Underline => "Underline",
        CommentKind::Squiggly => "Squiggly underline",
        CommentKind::StrikeOut => "Strike-out",
        CommentKind::Line => "Line",
        CommentKind::Square => "Rectangle",
        CommentKind::Circle => "Oval",
        CommentKind::Polygon => "Polygon",
        CommentKind::PolyLine => "Polyline",
        CommentKind::Ink => "Freehand drawing",
        CommentKind::Stamp => "Stamp",
        CommentKind::InsertedText => "Inserted text",
        CommentKind::ReplacedText => "Replaced text",
        CommentKind::Attachment => "Attachment",
    }
}

/// What assistive tech reads for `comment` after its [`name`]: the file it carries (see
/// [`attachment_line`]), then its text on the next line, as in the card; None if it has neither.
pub(crate) fn description(comment: &Comment) -> Option<String> {
    let lines: Vec<String> =
        [comment.attachment.as_ref().map(attachment_line), comment.text.clone()].into_iter().flatten().collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Who wrote a comment or a reply and when ("Anna · 2026-11-16 14:03"), as far as the document
/// says (`author`, `date`); None if it says neither.
pub(crate) fn byline(author: Option<&str>, date: Option<Date>) -> Option<String> {
    let parts: Vec<String> = [author.map(str::to_string), date.map(|d| d.to_string())].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A review state's line in the card: "Accepted by Anna", or "Accepted" without a reviewer.
pub(crate) fn review_line(state: &ReviewState) -> String {
    let verdict = match state.verdict {
        Verdict::Accepted => "Accepted",
        Verdict::Rejected => "Rejected",
        Verdict::Cancelled => "Cancelled",
        Verdict::Completed => "Completed",
    };
    match &state.author {
        Some(author) => format!("{verdict} by {author}"),
        None => verdict.to_string(),
    }
}

/// The rows of `comment`'s tooltip, those there are: its byline, the file it carries (see
/// [`attachment_line`]), the start of its text (see [`tooltip_text`]; not a text box's, which is
/// on the page already), and how many replies it has ("2 replies", "1 reply"). The file comes
/// before the text, as in the card. A comment with none of these says its kind.
pub(crate) fn tooltip_rows(comment: &Comment) -> Vec<String> {
    let replies = match comment.replies.len() {
        0 => None,
        1 => Some("1 reply".to_string()),
        n => Some(format!("{n} replies")),
    };
    let byline = byline(comment.author.as_deref(), comment.date);
    let attachment = comment.attachment.as_ref().map(attachment_line);
    let text = comment.text.as_deref().filter(|_| comment.kind != CommentKind::TextBox).map(tooltip_text);
    let rows: Vec<String> = [byline, attachment, text, replies].into_iter().flatten().collect();
    if rows.is_empty() { vec![kind_name(comment.kind).to_string()] } else { rows }
}

/// An attachment's line in the card, naming the file it carries: "File: budget.xlsx (12 KB)", or without
/// the size when the document doesn't give it.
pub(crate) fn attachment_line(attachment: &Attachment) -> String {
    format!("File: {attachment}")
}

/// The start of a comment's text `text` for its tooltip: at most [`TOOLTIP_LINES`] lines and
/// about [`TOOLTIP_CHARS`] characters (cut after a word where there is one), with "…" when cut.
fn tooltip_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut text = lines[..lines.len().min(TOOLTIP_LINES)].join("\n");
    let mut cut = lines.len() > TOOLTIP_LINES;
    if let Some((end, _)) = text.char_indices().nth(TOOLTIP_CHARS) {
        let word = text[..end].rfind(char::is_whitespace).filter(|&i| i > end / 2).unwrap_or(end);
        text.truncate(word);
        cut = true;
    }
    if cut {
        text = format!("{}…", text.trim_end());
    }
    text
}

/// The key of comment `id`'s element `k` (see [`State::comment_boxes`]).
pub(crate) fn element_key(id: CommentId, k: usize) -> String {
    format!("comment{}-{}-{k}", id.page, id.order)
}

/// The key of the element that comment `id`'s card opens beside (see [`card_anchor`]).
pub(crate) fn card_anchor_key(id: CommentId) -> String {
    format!("comment{}-{}-card", id.page, id.order)
}

/// What `comment`'s card opens beside, in page points: its first part (the first line of a
/// text mark's words, an icon's rect, or a drawing's first stroke as a whole), so that the card
/// covers none of it.
pub(crate) fn card_anchor(comment: &Comment) -> Option<Rect> {
    comment.area.part_bounds().first().copied()
}

impl State {
    /// Comment `id`, if the open document has it (and its page's comments are read).
    pub(crate) fn comment(&self, id: CommentId) -> Option<&Comment> {
        self.doc.as_ref()?.pages.get(id.page)?.comments.iter().find(|c| c.order == id.order)
    }

    /// How near a drawing's stroke a page point is on it at the current zoom, in page points.
    pub(crate) fn stroke_tolerance(&self) -> f64 {
        f64::from(STROKE_TOLERANCE / self.zoom)
    }

    /// Where `comment`'s elements over its page go, in page points: one per quad of its words or
    /// rect, and along a drawing's stroke one per stretch of it (about [`STRETCH`] long), grown by
    /// the tolerance, so its tooltip and presses come only near the stroke.
    pub(crate) fn comment_boxes(&self, comment: &Comment) -> Vec<Rect> {
        comment.area.boxes(self.stroke_tolerance(), STRETCH)
    }

    /// Opens comment `id`'s card, closing any other (its typing committed first), its field
    /// focused where the document takes comment edits.
    pub(crate) fn open_card(&mut self, id: CommentId, tx: &mut Tx) {
        self.commit_card_text(tx);
        self.card = Some(id);
        self.take_card_text();
        self.card_text.focused = self.comment_edits_blocked().is_none();
    }

    /// The card's field takes its comment's text as the document has it, dropping any typing.
    fn take_card_text(&mut self) {
        let text = self.card.and_then(|id| self.comment(id)).and_then(|c| c.text.clone()).unwrap_or_default();
        self.card_text.replace_text(text.clone());
        self.card_text_from = text;
    }

    /// The open card's typing to commit: its field's text, without spaces around it, where that
    /// isn't its comment's text.
    fn card_typing(&self) -> Option<&str> {
        self.card?;
        let typed = self.card_text.text.trim();
        (typed != self.card_text_from).then_some(typed)
    }

    /// Commits the open card's typing, if there is any, as one edit setting its comment's text;
    /// the card stays open on it.
    pub(crate) fn commit_card_text(&mut self, tx: &mut Tx) {
        let (Some(id), Some(text)) = (self.card, self.card_typing().map(str::to_string)) else { return };
        // Taken already, so that the rebuild leaves the field, its caret and its undo as they are.
        let from = std::mem::replace(&mut self.card_text_from, text.clone());
        if !self.edit(Edit::SetText { page: id.page, order: id.order, text, time: now() }, tx) {
            self.card_text_from = from;
        }
    }

    /// The swatches the open card shows: for a text mark, where the document takes comment
    /// edits, the one its colour is (None if no swatch is); None if it shows none.
    pub(crate) fn card_swatches(&self) -> Option<Option<Swatch>> {
        let comment = self.comment(self.card?).filter(|c| is_text_mark(c.kind))?;
        self.comment_edits_blocked()
            .is_none()
            .then(|| Swatch::ALL.into_iter().find(|s| comment.colour == Some(s.colour())))
    }

    /// A swatch pressed in the open card: commits any typing, then recolours its text mark
    /// `swatch`, unless it's that colour already.
    pub(crate) fn set_card_colour(&mut self, swatch: Swatch, tx: &mut Tx) {
        self.commit_card_text(tx);
        let (Some(id), Some(current)) = (self.card, self.card_swatches()) else { return };
        if current != Some(swatch) {
            self.edit(Edit::SetColour { page: id.page, order: id.order, colour: swatch.colour(), time: now() }, tx);
        }
    }

    /// Closes the comment card, if one is open, committing its typing first: for what closes it
    /// on the reader's behalf (a page turn, a jump, a pan), which may come without the press
    /// that would have taken focus from its field.
    pub(crate) fn commit_and_close_card(&mut self, tx: &mut Tx) {
        self.commit_card_text(tx);
        self.close_card();
    }

    /// Esc with the card open: throws its typing away, or with none closes the card.
    pub(crate) fn escape_card(&mut self) {
        if self.card_typing().is_some() {
            self.card_text.replace_text(self.card_text_from.clone());
        } else {
            self.close_card();
        }
    }

    /// After an edit, undo or redo: the open card's field takes its comment's text again if that
    /// changed, and keeps any typing otherwise.
    pub(crate) fn card_text_follows(&mut self) {
        let text = self.card.and_then(|id| self.comment(id)).map(|c| c.text.clone().unwrap_or_default());
        if text.is_some_and(|t| t != self.card_text_from) {
            self.take_card_text();
        }
    }

    /// Closes the comment card, if one is open, dropping any typing in it.
    pub(crate) fn close_card(&mut self) {
        self.card = None;
        self.card_text.focused = false;
    }

    /// The open card shows: its comment's top (that of its [`card_anchor`]) is in the viewport. Out
    /// of it, Rune would keep the card at the window's edge, over the toolbar and over pages it
    /// isn't about; it stays open and shows again when its comment scrolls back.
    pub(crate) fn card_shows(&self) -> bool {
        let Some(id) = self.card else { return false };
        let Some(top) = self.comment(id).and_then(card_anchor) else { return false };
        let at = |x: f64| self.viewport_point(Position { page: id.page, point: Point::new(x, top.y0) });
        let (Some([x0, y]), Some([x1, _])) = (at(top.x0), at(top.x1)) else { return false };
        let [w, h] = self.viewport;
        (0.0..=h).contains(&y) && x1 >= 0.0 && x0 <= w
    }

    /// Notes whether the open card shows (see [`State::card_shows`]), which a scroll changes
    /// without a handler of ours hearing it. True if that changed, so the view is built again.
    pub(crate) fn update_card_shows(&mut self) -> bool {
        let shows = self.card_shows();
        let changed = shows != self.card_showed;
        self.card_showed = shows;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tooltip_shows_three_lines_and_about_300_characters_of_the_text() {
        assert_eq!(tooltip_text("Short."), "Short.");
        assert_eq!(tooltip_text("1\n2\n3"), "1\n2\n3");
        assert_eq!(tooltip_text("1\n2\n3\n4"), "1\n2\n3…");
        // Cut after the last whole word before the 300th character.
        let long = "word ".repeat(100);
        let cut = tooltip_text(long.trim());
        assert_eq!(cut, format!("{}…", "word ".repeat(60).trim()));
        // A text without spaces is cut at 300 characters.
        let cut = tooltip_text(&"é".repeat(400));
        assert_eq!(cut, format!("{}…", "é".repeat(300)));
    }

    /// A comment of `kind` with `text`, saying nothing else.
    fn bare(kind: CommentKind, text: Option<&str>) -> Comment {
        Comment {
            kind,
            author: None,
            date: None,
            text: text.map(str::to_string),
            colour: None,
            attachment: None,
            review_states: Vec::new(),
            replies: Vec::new(),
            area: Default::default(),
            order: 0,
        }
    }

    #[test]
    fn a_comment_saying_nothing_else_has_its_kind_as_its_tooltip() {
        assert_eq!(tooltip_rows(&bare(CommentKind::Highlight, None)), ["Highlight"]);
        assert_eq!(tooltip_rows(&bare(CommentKind::Note, Some("Hi"))), ["Hi"], "a text is something to say");
        // A text box's text is on the page already, so it says its kind.
        assert_eq!(tooltip_rows(&bare(CommentKind::TextBox, Some("On the page"))), ["Text box"]);
        let by_anna = Comment { author: Some("Anna".into()), ..bare(CommentKind::Highlight, None) };
        assert_eq!(tooltip_rows(&by_anna), ["Anna"], "an author is");
    }
}
