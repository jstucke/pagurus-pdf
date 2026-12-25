//! Attaching files to the open document (see the glossary: Attached file): Add file… on the
//! Files tab (its action strip, or the empty list) picks one file in the Open dialog, which
//! takes any file; files of any type dropped onto the tab, PDFs too, go in together. (A PDF
//! dropped onto the reading view still opens, and one dropped onto Pages inserts its pages.)
//! The viewer reads the files and compresses them (`pdfcore::NewFile`) when they go in, and
//! adds them as one edit (see `edit`), so one undo takes them all out and they save like page
//! edits. If a file can't be read, none is added and a toast names it. The first file added is
//! selected and brought into view in the list; the reading view stays where it is.
//!
//! Files of more than [`ASK_ABOVE`] together go in only once the reader agrees ("Attach 3 files
//! (180 MB)?"), before any is read; there's no hard limit.
//!
//! A document whose attached files can't change (an encrypted one whose permissions forbid it,
//! a certified one) takes no files: Add file… is disabled, saying why
//! ([`State::files_blocked`]), and a drop adds nothing, a toast saying why. In the form view
//! files change as anywhere else, and save with the form's data in the same update.
//!
//! A form's script can ask for Add file… (`app.execMenuItem("AddFileAttachment")`, see `form`):
//! the Open dialog shows once the script has run and no dialog shows (its messages closed), and
//! the Files tab opens on the file added. Where files can't change, a toast says why.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use std::io::Read as _;

use pdfcore::{Edit, FileSize, NewFile};
use rune::{FileDialogOptions, Tx};

use crate::attached_files::{LIST, row_key};
use crate::overlays::Modal;
use crate::read_only::Action;
use crate::save::file_name;
use crate::sidebar::SidebarTab;
use crate::state::State;
use crate::toast::ToastContent;

/// Files of more than this many bytes together are attached only once the reader agrees: 50 MB.
pub(crate) const ASK_ABOVE: u64 = 50 * 1024 * 1024;

/// The files the "Attach files?" dialog asks about.
pub(crate) struct AttachPrompt {
    paths: Vec<PathBuf>,
    /// Their size together, in bytes.
    total: u64,
    /// Open the Files tab once they're added (a form's script asked for them).
    show: bool,
}

impl AttachPrompt {
    /// The dialog's question: "Attach 3 files (180 MB)?".
    pub(crate) fn question(&self) -> String {
        let n = self.paths.len();
        let files = if n == 1 { "file" } else { "files" };
        format!("Attach {n} {files} ({})?", FileSize(self.total))
    }
}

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
    /// they can, in the form view too (see `read_only`).
    pub(crate) fn files_blocked(&self) -> Option<&'static str> {
        self.doc.as_ref()?.block_reason(Action::EditAttachedFiles)
    }

    /// Add file…: asks for a file and attaches it, if the document it was asked for is still
    /// the one open when the answer comes.
    pub(crate) fn ask_add_file(&mut self, tx: &mut Tx) {
        self.ask_file(false, tx);
    }

    /// Add file… as a form's script asks for it: as [`State::ask_add_file`], but where the
    /// files can't change a toast says why, and the Files tab opens on the file chosen. Returns
    /// whether the dialog shows; its answer finishes the request (see `form_effects`).
    pub(crate) fn ask_add_file_for_form(&mut self, tx: &mut Tx) -> bool {
        if let Some(why) = self.files_blocked() {
            self.show_toast(ToastContent::AttachFailed(why.to_string()));
            return false;
        }
        self.ask_file(true, tx)
    }

    /// Asks for a file to attach; `for_form`: as a form's script asked (see above). Returns
    /// whether the dialog shows.
    fn ask_file(&mut self, for_form: bool, tx: &mut Tx) -> bool {
        let Some(doc) = &self.doc else { return false };
        if self.files_blocked().is_some() {
            return false;
        }
        let opened = doc.opened_id;
        let options = FileDialogOptions { title: "Add file".into(), ..Default::default() };
        tx.open_file(options, move |s: &mut State, result, tx| {
            if for_form {
                // Only this document's: one opened since has requests of its own.
                s.per_doc.form_effects.finish_add_file(opened);
            }
            // An answer for a document no longer open does nothing.
            if !s.doc.as_ref().is_some_and(|d| d.opened_id == opened) {
                return;
            }
            match result {
                Ok(Some(path)) => s.add_files_showing(&[path], for_form, tx),
                Ok(None) => {}
                Err(e) => s.show_toast(ToastContent::AttachFailed(format!("Couldn't show the Add file dialog: {e}"))),
            }
        });
        true
    }

    /// Attaches files `paths`, in order, as one edit, first asking if they're more than
    /// [`ASK_ABOVE`] together; nothing if any of them isn't a file or can't be read, a toast
    /// naming it. Nothing while a dialog is open (an Add file… answer can come meanwhile).
    pub(crate) fn add_files(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        self.add_files_showing(paths, false, tx);
    }

    /// [`State::add_files`]; `show`: the Files tab opens once they're added.
    fn add_files_showing(&mut self, paths: &[PathBuf], show: bool, tx: &mut Tx) {
        if paths.is_empty() || self.doc.is_none() || self.dialog_open() {
            return;
        }
        if let Some(why) = self.files_blocked() {
            self.show_toast(ToastContent::AttachFailed(why.to_string()));
            return;
        }
        // Their sizes as the system gives them, so nothing is read before the reader agrees.
        // Only files: reading a folder fails, and reading a pipe could wait forever.
        let mut total = 0u64;
        for path in paths {
            let why = match std::fs::metadata(path) {
                Ok(m) if m.is_file() => {
                    total = total.saturating_add(m.len());
                    continue;
                }
                Ok(m) if m.is_dir() => "It's a folder".to_string(),
                Ok(_) => "It isn't a file".to_string(),
                Err(e) => e.to_string(),
            };
            self.show_toast(ToastContent::AttachFailed(format!("{}: {why}", file_name(path))));
            return;
        }
        if total > ASK_ABOVE {
            self.overlays.show(Modal::Attach(AttachPrompt { paths: paths.to_vec(), total, show }));
            return;
        }
        self.attach(paths, show, tx);
    }

    /// "Attach files?" answered Attach: attaches them.
    pub(crate) fn confirm_attach_prompt(&mut self, tx: &mut Tx) {
        if let Some(prompt) = self.overlays.close_attach() {
            self.attach(&prompt.paths, prompt.show, tx);
        }
    }

    /// "Attach files?" canceled: attaches nothing.
    pub(crate) fn cancel_attach_prompt(&mut self) {
        self.overlays.close_attach();
    }

    /// Reads files `paths` and attaches them, in order, as one edit; nothing if any of them
    /// can't be read, a toast naming it. Selects the first file added and brings it into view,
    /// opening the Files tab if `show`.
    fn attach(&mut self, paths: &[PathBuf], show: bool, tx: &mut Tx) {
        let again = paths.to_vec();
        if self.asks_to_repair(move |s, tx| s.attach(&again, show, tx)) {
            return;
        }
        let mut files = Vec::new();
        for path in paths {
            let name = file_name(path);
            match read(path) {
                Ok((data, modified)) => files.push(NewFile::new(&name, &data, modified)),
                Err(e) => {
                    self.show_toast(ToastContent::AttachFailed(format!("{name}: {e}")));
                    return;
                }
            }
        }
        // As the list will name it.
        let first = files[0].name().to_string();
        let before = self.per_doc.attached_files.files().to_vec();
        if !self.edit_bringing(Edit::AttachFiles { files }, Vec::new(), tx) {
            self.show_toast(ToastContent::AttachFailed("The file couldn't be added to this document.".into()));
            return;
        }
        self.clear_toast(|t| matches!(t, ToastContent::AttachFailed(_)));
        if show {
            self.sidebar_open = true;
            self.sidebar_tab = SidebarTab::Files;
        }
        if let Some(at) = self.per_doc.attached_files.select_added(&before, &first) {
            tx.scroll_into_view_in(LIST, row_key(at));
        }
    }
}
