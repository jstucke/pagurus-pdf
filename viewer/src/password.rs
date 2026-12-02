//! Opening a password-protected document (see the glossary): `State::open` leaves one that needs
//! a password waiting here, behind a dialog asking for it, and nothing else changes until the
//! right password opens it. A wrong one can be retried as often as needed; Cancel leaves
//! whatever was open as it was.
//!
//! The password is kept in memory only, while the document is open, for the workers and the
//! other places that open its bytes again, and wiped with its last copy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcore::{Bytes, OpenError};
use rune::{LiveRegion, TextEdit, Tx};
use zeroize::Zeroizing;

use crate::save::{PendingAction, file_name};
use crate::state::State;

/// What the dialog says after a wrong password.
pub(crate) const WRONG_PASSWORD: &str = "Wrong password. Try again.";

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

/// The document waiting for its password.
pub(crate) struct PasswordPrompt {
    path: PathBuf,
    bytes: Bytes,
    /// The open document as the dialog opened (its `opened_id` and `id`): an edit since then
    /// changes it.
    over: Option<(u64, u64)>,
    /// Was the last password tried wrong?
    pub(crate) wrong: bool,
}

impl PasswordPrompt {
    /// The file's name, as the dialog shows it.
    pub(crate) fn name(&self) -> String {
        file_name(&self.path)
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
        self.dismiss_overlays();
        self.save_prompt = None;
        self.error = None;
        let over = self.doc.as_ref().map(|d| (d.opened_id, d.id));
        self.password_prompt = Some(PasswordPrompt { path: path.to_path_buf(), bytes, over, wrong: false });
    }

    /// Open in the password dialog: opens the waiting document with the field's password, or
    /// clears the field and says it's wrong. Nothing while the field is empty. If the open
    /// document was edited behind the dialog (a text mark that waited for text, an Insert pages
    /// dialog answered late), asks about its unsaved changes first, then for the password again.
    pub(crate) fn submit_password(&mut self, tx: &mut Tx) {
        if self.password_text.text.is_empty() {
            return;
        }
        let Some(prompt) = &self.password_prompt else { return };
        let (path, bytes, over) = (prompt.path.clone(), prompt.bytes.clone(), prompt.over);
        self.commit_card_text(tx);
        if self.dirty() && self.doc.as_ref().map(|d| (d.opened_id, d.id)) != over {
            return self.open_unsaved_prompt(PendingAction::OpenFile(path));
        }
        let password = Password::new(&self.password_text.text);
        match self.open_bytes(&path, bytes, password, Some(&mut *tx)) {
            Ok(()) => {}
            Err(OpenError::WrongPassword) => {
                self.password_text.clear();
                // Back from the Open button, if that was pressed.
                self.password_text.focused = true;
                if let Some(prompt) = &mut self.password_prompt {
                    prompt.wrong = true;
                }
                // Said each time: the line under the field stays the same on a second miss.
                tx.announce(WRONG_PASSWORD, LiveRegion::Assertive);
            }
            Err(e) => {
                self.close_password_prompt();
                self.error = Some(format!("{}: {e}", file_name(&path)));
            }
        }
    }

    /// Closes the password dialog, wiping what was typed (Cancel, Esc, or the document opened).
    pub(crate) fn close_password_prompt(&mut self) {
        self.password_prompt = None;
        self.password_text = password_field();
    }
}
