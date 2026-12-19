//! Opening a password-protected document (see the glossary): `State::open` leaves one that needs
//! a password waiting here, behind a dialog asking for it, and nothing else changes until the
//! right password opens it. A wrong one can be retried as often as needed; Cancel leaves
//! whatever was open as it was.
//!
//! The same dialog asks for the owner password before printing an open document whose
//! permissions forbid it; the right one unlocks printing until the document is closed.
//!
//! The password is kept in memory only, while the document is open, for the workers and the
//! other places that open its bytes again, and wiped with its last copy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcore::{Bytes, Document, OpenError};
use rune::{LiveRegion, TextEdit, Tx};
use zeroize::Zeroizing;

use crate::save::{PendingAction, file_name};
use crate::state::State;

/// A document's password, empty for one that opens without. Its clones share one copy, which is
/// wiped as the last of them goes. No `Debug`, so it can't be printed by accident.
#[derive(Clone, Default)]
pub(crate) struct Password(Arc<Zeroizing<String>>);

impl Password {
    pub(crate) fn new(password: &str) -> Password {
        Password(Arc::new(Zeroizing::new(password.to_string())))
    }

    /// Tests: how many clones share the password.
    #[cfg(test)]
    pub(crate) fn copies(&self) -> usize {
        Arc::strong_count(&self.0)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// The password dialog: what it asks for.
pub(crate) struct PasswordPrompt {
    /// The file's name, as the dialog shows it.
    name: String,
    purpose: Purpose,
    /// Was the last password tried wrong?
    pub(crate) wrong: bool,
}

/// What the password is for.
enum Purpose {
    /// Opening the file at `path`, whose bytes are `bytes`.
    Open {
        path: PathBuf,
        bytes: Bytes,
        /// The open document as the dialog opened (its `opened_id` and `id`): an edit since then
        /// changes it.
        over: Option<(u64, u64)>,
    },
    /// Printing the open document, whose permissions forbid it, with its owner password.
    Print,
}

impl PasswordPrompt {
    pub(crate) fn title(&self) -> &'static str {
        match self.purpose {
            Purpose::Open { .. } => "Password required",
            Purpose::Print => "Owner password required",
        }
    }

    pub(crate) fn question(&self) -> String {
        let name = &self.name;
        match self.purpose {
            Purpose::Open { .. } => format!("“{name}” is password-protected. Enter its password to open it."),
            Purpose::Print => format!("“{name}” doesn't allow printing. Enter its owner password to print it."),
        }
    }

    /// The default button's label.
    pub(crate) fn submit_label(&self) -> &'static str {
        match self.purpose {
            Purpose::Open { .. } => "Open",
            Purpose::Print => "Unlock",
        }
    }

    /// What the dialog says after a wrong password.
    pub(crate) fn wrong_text(&self) -> &'static str {
        match self.purpose {
            Purpose::Open { .. } => "Wrong password. Try again.",
            Purpose::Print => "That isn't the owner password. Try again.",
        }
    }
}

/// An empty password field.
pub(crate) fn password_field() -> TextEdit {
    TextEdit::default().secure()
}

impl State {
    /// Asks for the password of the file at `path`, whose bytes are `bytes`, in place of any
    /// other dialog or menu. An error line about an earlier file goes.
    pub(crate) fn ask_password(&mut self, path: &Path, bytes: Bytes) {
        self.error = None;
        let over = self.doc.as_ref().map(|d| (d.opened_id, d.id));
        self.show_password_prompt(file_name(path), Purpose::Open { path: path.to_path_buf(), bytes, over });
    }

    /// Asks for the owner password of the open document, named `name`, to print it.
    pub(crate) fn ask_owner_password(&mut self, name: String) {
        self.show_password_prompt(name, Purpose::Print);
    }

    fn show_password_prompt(&mut self, name: String, purpose: Purpose) {
        self.overlays.show_password(PasswordPrompt { name, purpose, wrong: false });
    }

    /// The password dialog's default button: tries the field's password. Nothing while the field
    /// is empty.
    pub(crate) fn submit_password(&mut self, tx: &mut Tx) {
        let Some((prompt, text)) = self.overlays.password() else { return };
        if text.text.is_empty() {
            return;
        }
        match &prompt.purpose {
            Purpose::Open { path, bytes, over } => {
                let (path, bytes, over) = (path.clone(), bytes.clone(), *over);
                self.open_with_typed_password(path, bytes, over, tx);
            }
            Purpose::Print => self.unlock_printing(tx),
        }
    }

    /// Opens the waiting document with the field's password, or says it's wrong. If the open
    /// document was edited behind the dialog (a text mark that waited for text, an Insert pages
    /// dialog answered late), asks about its unsaved changes first, then for the password again.
    fn open_with_typed_password(&mut self, path: PathBuf, bytes: Bytes, over: Option<(u64, u64)>, tx: &mut Tx) {
        self.commit_typing(tx);
        if self.dirty() && self.doc.as_ref().map(|d| (d.opened_id, d.id)) != over {
            return self.open_unsaved_prompt(PendingAction::OpenFile(path));
        }
        let password = self.typed_password();
        match self.open_bytes(&path, bytes, password, Some(&mut *tx)) {
            Ok(()) => {}
            Err(OpenError::WrongPassword) => self.reject_password(tx),
            Err(e) => {
                self.close_password_prompt();
                self.error = Some(format!("{}: {e}", file_name(&path)));
            }
        }
    }

    /// If the field's password is the open document's owner password, keeps it with the document,
    /// which stays as it shows but can be signed as its owner may, and prints; otherwise says
    /// it's wrong.
    fn unlock_printing(&mut self, tx: &mut Tx) {
        let password = self.typed_password();
        let Some(doc) = &mut self.doc else { return };
        // A document that opens without a password opens with any: only the permission tells.
        let unlocked = Document::open_with_password(doc.bytes.clone(), password.as_str());
        let Some(unlocked) = unlocked.ok().filter(Document::allows_printing) else {
            return self.reject_password(tx);
        };
        doc.password = password;
        doc.may_sign = unlocked.may_sign();
        doc.allows_printing = true;
        self.close_password_prompt();
        self.request_print(tx);
    }

    /// Clears the field and says that its password was wrong.
    fn reject_password(&mut self, tx: &mut Tx) {
        if let Some((prompt, text)) = self.overlays.password_mut() {
            text.clear();
            // Back from the default button, if that was pressed.
            text.focused = true;
            prompt.wrong = true;
            // Said each time: the line under the field stays the same on a second miss.
            tx.announce(prompt.wrong_text(), LiveRegion::Assertive);
        }
    }

    /// Closes the password dialog, wiping what was typed (Cancel, Esc, or the right password).
    pub(crate) fn close_password_prompt(&mut self) {
        self.overlays.close_password();
    }

    /// The password typed in the dialog's field (empty while it's closed).
    fn typed_password(&self) -> Password {
        Password::new(self.overlays.password().map_or("", |(_, text)| text.text.as_str()))
    }
}
