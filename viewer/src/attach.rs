//! Attaching files to the open document (see the glossary: Attached file): Add file… on the
//! Files tab (its action strip, or the empty list) picks one file in the Open dialog, which
//! takes any file. The viewer reads the files and compresses them (`pdfcore::NewFile`) when they
//! go in, and adds them as one edit (see `edit`), so undo takes them out and they save like page
//! edits. If a file can't be read, nothing is added and a toast names it. The first file added
//! is selected and brought into view in the list; the reading view stays where it is.
//!
//! A document whose pages can't change takes no files either: Add file… is disabled, saying
//! why ([`State::files_blocked`]).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use std::io::Read as _;

use pdfcore::{Edit, NewFile};
use rune::{FileDialogOptions, Tx};

use crate::attached_files::{LIST, row_key};
use crate::save::file_name;
use crate::state::State;

/// Why Add file… is disabled on an encrypted document.
const ENCRYPTED: &str = "Can't change attached files of an encrypted PDF yet";
/// Why it is on a document whose certifying signature forbids changes.
const SIGNED: &str = "The document's signature doesn't allow changes to attached files";

/// The data of the file at `path`, and when it was last changed if the system says.
fn read(path: &Path) -> std::io::Result<(Vec<u8>, Option<SystemTime>)> {
    let mut file = std::fs::File::open(path)?;
    let modified = file.metadata().and_then(|m| m.modified()).ok();
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok((data, modified))
}

impl State {
    /// Why the open document's attached files can't change, to show on Add file…; `None` if
    /// they can. The same rule as for its pages.
    pub(crate) fn files_blocked(&self) -> Option<&'static str> {
        self.edits_blocked(ENCRYPTED, SIGNED)
    }

    /// Add file…: asks for a file and attaches it, if the document it was asked for is still
    /// the one open when the answer comes.
    pub(crate) fn ask_add_file(&mut self, tx: &mut Tx) {
        let Some(doc) = &self.doc else { return };
        if self.files_blocked().is_some() {
            return;
        }
        let opened = doc.opened_id;
        let options = FileDialogOptions { title: "Add file".into(), ..Default::default() };
        tx.open_file(options, move |s: &mut State, result, tx| {
            // An answer for a document no longer open does nothing.
            if !s.doc.as_ref().is_some_and(|d| d.opened_id == opened) {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    s.add_files(&[path], tx);
                }
                Ok(None) => {}
                Err(e) => s.show_attach_error(format!("Couldn't show the Add file dialog: {e}")),
            }
        });
    }

    /// Attaches files `paths`, in order, as one edit; nothing if any of them can't be read, a
    /// toast naming it. Selects the first file added and brings it into view. Returns whether
    /// they went in.
    pub(crate) fn add_files(&mut self, paths: &[PathBuf], tx: &mut Tx) -> bool {
        if paths.is_empty() || self.doc.is_none() {
            return false;
        }
        if let Some(why) = self.files_blocked() {
            self.show_attach_error(why.to_string());
            return false;
        }
        let mut files = Vec::new();
        for path in paths {
            let name = file_name(path);
            match read(path) {
                Ok((data, modified)) => files.push(NewFile::new(&name, &data, modified)),
                Err(e) => {
                    self.show_attach_error(format!("{name}: {e}"));
                    return false;
                }
            }
        }
        // As the list will name it.
        let first = files[0].name().to_string();
        let before = self.attached_files.files().to_vec();
        if !self.edit_bringing(Edit::AttachFiles { files }, Vec::new(), tx) {
            self.show_attach_error("The file couldn't be added to this document.".into());
            return false;
        }
        self.clear_attach_error();
        if let Some(at) = self.attached_files.select_added(&before, &first) {
            tx.scroll_into_view_in(LIST, row_key(at));
        }
        true
    }
}
