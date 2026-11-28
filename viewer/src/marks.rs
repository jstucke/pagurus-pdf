//! Text marks (see the glossary) made from the selection: Ctrl+H highlights it in yellow.
//!
//! A mark covers exactly the selected words, a quad per line, and one across pages is a mark on
//! each page, made as one edit (one undo step; see `edit`). After it the selection clears, and
//! only the marked pages and their thumbnails are drawn again. The mark's author is the OS
//! account's real name, else its login name; its time is now, in the local time zone.
//!
//! Like a copy, a mark over pages whose text isn't extracted yet (a select-all on a long
//! document) waits for it, and is made from `poll` once it's there; a new selection meanwhile
//! drops it.
//!
//! A document whose restrictions forbid comments takes no mark: Ctrl+H does nothing there
//! ([`State::comment_edits_blocked`] says why).

use std::time::SystemTime;

use pdfcore::{Colour, Edit, EditRestrictions, LocalTime, TextMark, TextMarkKind};
use rune::Tx;

use crate::selection::page_range;
use crate::state::State;

/// The colour of a highlight.
pub(crate) const YELLOW: Colour = Colour { r: 255, g: 230, b: 0 };

/// Why comments can't change on an encrypted document.
const ENCRYPTED: &str = "Can't add comments to an encrypted PDF yet";
/// Why they can't on a document whose certifying signature forbids comments.
const SIGNED: &str = "The document's signature doesn't allow comments";

/// Who makes comments here: the OS account's real name (its first field, as Unix keeps more in
/// it after commas), else its login name; None if neither is known.
pub(crate) fn os_author() -> Option<String> {
    let real = whoami::realname().ok().map(|n| n.split(',').next().unwrap_or_default().trim().to_string());
    real.filter(|n| !n.is_empty()).or_else(|| whoami::username().ok().filter(|n| !n.trim().is_empty()))
}

/// Now, in the local time zone (UTC if it can't be found).
fn now() -> LocalTime {
    let time = SystemTime::now();
    let offset = jiff::Timestamp::try_from(time).map_or(0, |t| jiff::tz::TimeZone::system().to_offset(t).seconds());
    LocalTime { time, utc_offset_minutes: offset / 60 }
}

impl State {
    /// Why the open document's comments can't change; `None` if they can.
    pub(crate) fn comment_edits_blocked(&self) -> Option<&'static str> {
        self.edits_blocked(EditRestrictions::can_edit_comments, ENCRYPTED, SIGNED)
    }

    /// Ctrl+H: highlights the selection, now if every selected page's text is there, else once
    /// it is (see the module's doc). Nothing without a selection or on a read-only document.
    pub(crate) fn highlight(&mut self, tx: &mut Tx) {
        if self.sel.is_none_or(|s| s.is_empty()) || self.comment_edits_blocked().is_some() {
            return;
        }
        if self.missing_text().is_empty() {
            self.highlight_now(tx);
        } else {
            self.highlight_pending = self.sel;
            self.submitted.clear();
        }
    }

    /// From `poll`: makes the highlight that waits for text once the text is there, or drops it
    /// if the selection changed. True if either happened.
    pub(crate) fn poll_highlight(&mut self, tx: &mut Tx) -> bool {
        let Some(waiting) = self.highlight_pending else { return false };
        if self.sel != Some(waiting) {
            self.highlight_pending = None;
        } else if self.missing_text().is_empty() {
            self.highlight_now(tx);
        } else {
            return false;
        }
        true
    }

    /// Highlights the selection on every page whose text is there, as one edit, and clears it.
    fn highlight_now(&mut self, tx: &mut Tx) {
        self.highlight_pending = None;
        let (Some(sel), Some(doc)) = (self.sel, &self.doc) else { return };
        let (a, b) = sel.ordered();
        let pages: Vec<_> = (a.page..=b.page)
            .filter_map(|page| {
                let text = doc.pages.get(page)?.text.as_ref()?;
                let quads = text.mark_quads(page_range(page, a, b, text.len()));
                (!quads.is_empty()).then_some((page, quads))
            })
            .collect();
        if pages.is_empty() {
            return;
        }
        let mark =
            TextMark { kind: TextMarkKind::Highlight, colour: YELLOW, author: self.author.clone(), time: now(), pages };
        if self.edit(Edit::AddTextMark(mark), tx) {
            self.sel = None;
        }
    }
}
