//! The attached files (see the glossary) on the sidebar's Files tab: the open document's files,
//! read from pdfcore when it opens, sorted by name ignoring case (files of the same name in the
//! document's order), with at most one selected.
//!
//! The list is one focus stop: a click on a row selects it and gives the list the keys; Up and
//! Down move the selection a row (from nothing, Down starts at the first), Home and End to the
//! ends, and Esc goes back to the document.

use pdfcore::AttachedFile;
use rune::{Key, KeyEvent, Mods, Tx};

use crate::state::State;

/// The list's key: its element's, and the scroll area its rows are brought into view in.
pub(crate) const LIST: &str = "files";
/// The key of the list's scroll viewport.
pub(crate) const SCROLL: &str = "files-scroll";

/// The key of the row of the file at `i` in the list.
pub(crate) fn row_key(i: usize) -> String {
    format!("file{i}")
}

/// The open document's attached files, as the Files tab lists them.
#[derive(Default)]
pub(crate) struct AttachedFiles {
    /// Sorted by name, ignoring case.
    files: Vec<AttachedFile>,
    /// The selected file's place in `files`; None while none is.
    selected: Option<usize>,
}

impl AttachedFiles {
    /// `files` in the list's order, none selected.
    pub(crate) fn new(mut files: Vec<AttachedFile>) -> AttachedFiles {
        // Stable, so files of the same name keep the document's order.
        files.sort_by_cached_key(|f| f.name.to_lowercase());
        AttachedFiles { files, selected: None }
    }

    /// The files, in the list's order.
    pub(crate) fn files(&self) -> &[AttachedFile] {
        &self.files
    }

    /// The selected file's place in the list, if one is selected.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }
}

impl State {
    /// A press on the row of the file at `i`: selects it alone and gives the list the keys.
    pub(crate) fn press_file(&mut self, i: usize, tx: &mut Tx) {
        if i < self.attached_files.files.len() {
            self.attached_files.selected = Some(i);
        }
        tx.focus(LIST, false);
    }

    /// A key in the list, which has the focus. True if the list used it; the rest go on to the
    /// window's keys.
    pub(crate) fn files_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if e.mods != Mods::default() {
            return false;
        }
        let files = &mut self.attached_files;
        let last = files.files.len().checked_sub(1);
        let to = match (&e.key, files.selected, last) {
            // Esc closes the comment card before it does anything else.
            (Key::Escape, ..) if self.card.is_some() => {
                self.close_card();
                return true;
            }
            (Key::Escape, ..) => {
                tx.blur();
                return true;
            }
            (Key::Up | Key::Down | Key::Home | Key::End, _, None) => return true,
            (Key::Down, None, _) | (Key::Home, ..) => 0,
            (Key::Down, Some(at), Some(last)) => (at + 1).min(last),
            (Key::Up, at, _) => at.unwrap_or(0).saturating_sub(1),
            (Key::End, _, Some(last)) => last,
            _ => return false,
        };
        files.selected = Some(to);
        tx.scroll_into_view_in(LIST, row_key(to));
        true
    }
}
