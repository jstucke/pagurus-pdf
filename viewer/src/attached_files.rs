//! The attached files (see the glossary) on the sidebar's Files tab: the open document's files,
//! read from pdfcore when it opens and after every edit (see `edit`), sorted by name ignoring
//! case (files of the same name in the document's order), with at most one selected. A file
//! still there after an edit stays selected; files added are in `attach`.
//!
//! The list is one focus stop: a click on a row selects it and gives the list the keys; Up and
//! Down move the selection a row (from nothing, Down starts at the first), Home and End to the
//! ends, Enter saves a copy of the selected file, Delete or Backspace removes it, and Esc goes back to the
//! document.
//!
//! Remove (the action strip, a row's context menu, or Delete) takes the selected file out of the
//! document at once, without asking, as one edit (see `edit`): undo brings it back. The file
//! after it, or else the one before, is selected then. A document whose files can't change
//! takes no Remove, as it takes no Add file… ([`State::files_blocked`]).
//!
//! Save a copy… (the action strip, a row's context menu, or Enter) decodes the selected file
//! from the document and, if that works, asks where to write it, suggesting its own name
//! without folders ([`default_name`]); the copy is written atomically, as a save is. The viewer
//! never opens or runs an attached file.

use std::path::Path;

use pdfcore::{AttachedFile, Document, Edit};
use rune::{FileDialogOptions, FileDialogResult, Key, KeyEvent, Mods, PointerPress, Tx};

use crate::save::{file_name, write_atomic};
use crate::state::State;

/// Why Save a copy… is disabled while no file is selected.
pub(crate) const SELECT_FIRST: &str = "Select a file to save a copy of it";
/// Why Remove is.
const SELECT_TO_REMOVE: &str = "Select a file to remove it";

/// The list's key: its element's, and the scroll area its rows are brought into view in.
pub(crate) const LIST: &str = "files";
/// The key of the list's scroll viewport.
pub(crate) const SCROLL: &str = "files-scroll";

/// The key of the row of the file at `i` in the list.
pub(crate) fn row_key(i: usize) -> String {
    format!("file{i}")
}

/// The name Save a copy… suggests for a file named `name`: its last part that has one (the
/// document can't steer where the file lands), without control characters or text direction
/// marks; `attachment` if nothing is left, or only `.` or `..`.
pub(crate) fn default_name(name: &str) -> String {
    let unsafe_char = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let clean = |part: &str| part.chars().filter(|&c| !unsafe_char(c)).collect::<String>().trim().to_string();
    // Control characters go first, so they can't hide a separator's part.
    let name = clean(name);
    let last = name.rsplit(['/', '\\']).map(clean).find(|p| !p.is_empty()).unwrap_or_default();
    match last.as_str() {
        "" | "." | ".." => "attachment".to_string(),
        _ => last,
    }
}

/// The open document's attached files, as the Files tab lists them.
#[derive(Default)]
pub(crate) struct AttachedFiles {
    /// Sorted by name, ignoring case.
    files: Vec<AttachedFile>,
    /// Each file's place in the document's order (`pdfcore::Document::attached_files`), as
    /// `files` lists them.
    places: Vec<usize>,
    /// The selected file's place in `files`; None while none is.
    selected: Option<usize>,
    /// Where the context menu opened, while it's open on the selected file's row.
    pub(crate) menu: Option<PointerPress>,
}

impl AttachedFiles {
    /// `files`, in the document's order, in the list's order, none selected.
    pub(crate) fn new(files: Vec<AttachedFile>) -> AttachedFiles {
        let mut files: Vec<(usize, AttachedFile)> = files.into_iter().enumerate().collect();
        // Stable, so files of the same name keep the document's order.
        files.sort_by_cached_key(|(_, f)| f.name.to_lowercase());
        let (places, files) = files.into_iter().unzip();
        AttachedFiles { files, places, selected: None, menu: None }
    }

    /// The files, in the list's order.
    pub(crate) fn files(&self) -> &[AttachedFile] {
        &self.files
    }

    /// The selected file's place in the list, if one is selected.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The selected file and its place in the document's order, if one is selected.
    fn selected_file(&self) -> Option<(&AttachedFile, usize)> {
        let i = self.selected?;
        Some((&self.files[i], self.places[i]))
    }

    /// The document's files now `files`, in the document's order: the file selected stays
    /// selected if it's still there (the first of equal ones), and the context menu closes.
    pub(crate) fn refresh(&mut self, files: Vec<AttachedFile>) {
        let selected = self.selected_file().map(|(f, _)| f.clone());
        *self = AttachedFiles::new(files);
        self.selected = selected.and_then(|s| self.files.iter().position(|f| *f == s));
    }

    /// After files were added to a list that was `before`: selects the first new file named
    /// `first` (the first added), or else the first new file. Returns its place in the list.
    pub(crate) fn select_added(&mut self, before: &[AttachedFile], first: &str) -> Option<usize> {
        // Each file of `before` matches one equal file in the list; the rest are new.
        let mut old: Vec<&AttachedFile> = before.iter().collect();
        let new: Vec<usize> = (0..self.files.len())
            .filter(|&i| match old.iter().position(|f| **f == self.files[i]) {
                Some(at) => {
                    old.swap_remove(at);
                    false
                }
                None => true,
            })
            .collect();
        let at = new.iter().copied().find(|&i| self.files[i].name == first).or(new.first().copied())?;
        self.selected = Some(at);
        Some(at)
    }

    /// Why Save a copy… is disabled, if it is: no file is selected.
    pub(crate) fn save_copy_blocked(&self) -> Option<&'static str> {
        self.selected.is_none().then_some(SELECT_FIRST)
    }
}

impl State {
    /// Why Remove is disabled, if it is: the document's files can't change, or no file is
    /// selected.
    pub(crate) fn remove_file_blocked(&self) -> Option<&'static str> {
        self.files_blocked().or(self.attached_files.selected.is_none().then_some(SELECT_TO_REMOVE))
    }

    /// Remove: takes the selected file out of the document as one edit, and selects the file
    /// now in its place in the list (the last if it was the last). Nothing if Remove is
    /// disabled.
    pub(crate) fn remove_selected_file(&mut self, tx: &mut Tx) {
        self.attached_files.menu = None;
        if self.remove_file_blocked().is_some() {
            return;
        }
        let (Some(at), Some((_, place))) = (self.attached_files.selected, self.attached_files.selected_file()) else {
            return;
        };
        if !self.edit_bringing(Edit::RemoveAttachedFile { index: place }, Vec::new(), tx) {
            return;
        }
        let files = &mut self.attached_files;
        files.selected = files.files.len().checked_sub(1).map(|last| at.min(last));
        if let Some(at) = files.selected {
            tx.scroll_into_view_in(LIST, row_key(at));
        }
    }

    /// A press on the row of the file at `i`: selects it alone and gives the list the keys.
    pub(crate) fn press_file(&mut self, i: usize, tx: &mut Tx) {
        if i < self.attached_files.files.len() {
            self.attached_files.selected = Some(i);
        }
        tx.focus(LIST, false);
    }

    /// A right-click on the row of the file at `i`, at window point `at`: selects it alone and
    /// opens its context menu.
    pub(crate) fn open_file_menu(&mut self, i: usize, at: PointerPress, tx: &mut Tx) {
        self.press_file(i, tx);
        if self.attached_files.selected == Some(i) {
            self.attached_files.menu = Some(at);
        }
    }

    /// Save a copy…: decodes the selected file and asks where to write it, or says it couldn't
    /// be read. Nothing without a selected file.
    pub(crate) fn save_file_copy(&mut self, tx: &mut Tx) {
        self.attached_files.menu = None;
        let (Some((file, place)), Some(doc)) = (self.attached_files.selected_file(), &self.doc) else { return };
        let name = file.name.clone();
        let data = Document::open_with_password(doc.bytes.clone(), doc.password.as_str())
            .ok()
            .and_then(|d| d.attached_file_data(place));
        let Some(data) = data else {
            self.show_copy_error(format!("Couldn't read {name} from the document"), None);
            return;
        };
        let options = FileDialogOptions {
            title: "Save a Copy".into(),
            directory: doc.path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf),
            file_name: Some(default_name(&name)),
            ..Default::default()
        };
        tx.save_file(options, move |s: &mut State, result, _| s.finish_save_copy(&name, &data, result));
    }

    /// The Save dialog's answer for a copy of file `name`, whose bytes are `data`: writes them
    /// there, or says why it couldn't.
    fn finish_save_copy(&mut self, name: &str, data: &[u8], result: FileDialogResult) {
        let why = match result {
            Ok(None) => return,
            Ok(Some(path)) => match write_atomic(&path, data) {
                Ok(()) => {
                    self.clear_copy_error();
                    return;
                }
                Err(e) => format!("{}: {e}", file_name(&path)),
            },
            Err(e) => format!("Couldn't show the Save dialog: {e}"),
        };
        self.show_copy_error(format!("Couldn't save a copy of {name}"), Some(why));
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
            (Key::Enter, ..) => {
                self.save_file_copy(tx);
                return true;
            }
            // Backspace too, as in the Pages list (it's Delete on a Mac keyboard).
            (Key::Delete | Key::Backspace, ..) => {
                self.remove_selected_file(tx);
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

#[cfg(test)]
mod tests {
    use super::default_name;

    #[test]
    fn the_default_name_is_the_files_own_name_without_folders_or_control_characters() {
        assert_eq!(default_name("budget.xlsx"), "budget.xlsx");
        assert_eq!(default_name("Zoë's notes.txt"), "Zoë's notes.txt");
        assert_eq!(default_name("../../.bashrc"), ".bashrc");
        assert_eq!(default_name("/etc/passwd"), "passwd");
        assert_eq!(default_name("C:\\Users\\me\\report.pdf"), "report.pdf");
        assert_eq!(default_name("folder/"), "folder", "the last part that has a name");
        assert_eq!(default_name("bud\u{7}get\u{0}.xlsx\u{1b}"), "budget.xlsx");
        assert_eq!(default_name("a\u{202e}txt.exe"), "atxt.exe", "no direction overrides either");
    }

    #[test]
    fn a_name_with_nothing_left_is_attachment() {
        for name in ["", "/", "\\\\", "..", ".", "../..", "\u{7}\u{8}", "  "] {
            assert_eq!(default_name(name), "attachment", "{name:?}");
        }
    }
}
