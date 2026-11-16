//! Comments (see the glossary): the ones that react, what the reader is told about them (their
//! name, tooltip, bylines and review states), and the comment card that a click on one opens. A click or
//! drag on one goes through `annotations`, as a link's does.

use pdfcore::{Comment, CommentKind, Date, Point, ReviewState, Verdict};

use crate::position::Position;
use crate::state::State;

/// A comment of the open document that reacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommentId {
    /// Its page.
    pub(crate) page: usize,
    /// Its index among that page's comments that react.
    pub(crate) index: usize,
}

/// How many lines of a comment's text its tooltip shows at most.
const TOOLTIP_LINES: usize = 3;
/// About how many characters of a comment's text its tooltip shows at most.
const TOOLTIP_CHARS: usize = 300;

/// What `comment` is called, for assistive tech and the card: its kind and author ("Highlight
/// by Anna"), or its kind alone.
pub(crate) fn name(comment: &Comment) -> String {
    let kind = match comment.kind {
        CommentKind::Note => "Note",
        CommentKind::TextBox => "Text box",
        CommentKind::Highlight => "Highlight",
        CommentKind::Underline => "Underline",
        CommentKind::Squiggly => "Squiggly underline",
        CommentKind::StrikeOut => "Strike-out",
    };
    match &comment.author {
        Some(author) => format!("{kind} by {author}"),
        None => kind.to_string(),
    }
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

/// The rows of `comment`'s tooltip, those there are: its byline, the start of its text (see
/// [`tooltip_text`]; not a text box's, which is on the page already), and how many replies it
/// has ("2 replies", "1 reply").
pub(crate) fn tooltip_rows(comment: &Comment) -> Vec<String> {
    let replies = match comment.replies.len() {
        0 => None,
        1 => Some("1 reply".to_string()),
        n => Some(format!("{n} replies")),
    };
    let byline = byline(comment.author.as_deref(), comment.date);
    let text = comment.text.as_deref().filter(|_| comment.kind != CommentKind::TextBox).map(tooltip_text);
    [byline, text, replies].into_iter().flatten().collect()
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

/// The key of comment `id`'s element over its quad `quad`; the card anchors to quad 0's.
pub(crate) fn element_key(id: CommentId, quad: usize) -> String {
    format!("comment{}-{}-{quad}", id.page, id.index)
}

impl State {
    /// Comment `id`, if the open document has it (and its page's comments are read).
    pub(crate) fn comment(&self, id: CommentId) -> Option<&Comment> {
        self.doc.as_ref()?.pages.get(id.page)?.comments.get(id.index)
    }

    /// Opens comment `id`'s card (closing any other).
    pub(crate) fn open_card(&mut self, id: CommentId) {
        self.card = Some(id);
    }

    /// Closes the comment card, if one is open.
    pub(crate) fn close_card(&mut self) {
        self.card = None;
    }

    /// The open card shows: its comment's top (that of its first quad) is in the viewport. Out
    /// of it, Rune would keep the card at the window's edge, over the toolbar and over pages it
    /// isn't about; it stays open and shows again when its comment scrolls back.
    pub(crate) fn card_shows(&self) -> bool {
        let Some(id) = self.card else { return false };
        let Some(top) = self.comment(id).and_then(|c| c.area.first()).map(|q| q.bounds()) else { return false };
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
}
