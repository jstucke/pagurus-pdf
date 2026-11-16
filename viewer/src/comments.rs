//! Comments (see the glossary): the ones that react, what the reader is told about them (their
//! name, tooltip and card header), and the comment card that a click on one opens. A click or
//! drag on one goes through `annotations`, as a link's does.

use pdfcore::{Comment, CommentKind, Point};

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

/// Who wrote `comment` and when ("Anna · 2026-11-16 14:03"), as far as the document says; None
/// if it says neither.
pub(crate) fn byline(comment: &Comment) -> Option<String> {
    let parts: Vec<String> = [comment.author.clone(), comment.date.map(|d| d.to_string())].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The start of `comment`'s text for its tooltip: at most [`TOOLTIP_LINES`] lines and about
/// [`TOOLTIP_CHARS`] characters (cut after a word where there is one), with "…" when cut.
pub(crate) fn tooltip_text(comment: &Comment) -> String {
    let lines: Vec<&str> = comment.text.lines().collect();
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

    fn comment(text: &str) -> Comment {
        Comment { kind: CommentKind::Note, author: None, date: None, text: text.into(), area: Vec::new(), order: 0 }
    }

    #[test]
    fn a_tooltip_shows_three_lines_and_about_300_characters_of_the_text() {
        assert_eq!(tooltip_text(&comment("Short.")), "Short.");
        assert_eq!(tooltip_text(&comment("1\n2\n3")), "1\n2\n3");
        assert_eq!(tooltip_text(&comment("1\n2\n3\n4")), "1\n2\n3…");
        // Cut after the last whole word before the 300th character.
        let long = "word ".repeat(100);
        let cut = tooltip_text(&comment(long.trim()));
        assert_eq!(cut, format!("{}…", "word ".repeat(60).trim()));
        // A text without spaces is cut at 300 characters.
        let cut = tooltip_text(&comment(&"é".repeat(400)));
        assert_eq!(cut, format!("{}…", "é".repeat(300)));
    }
}
