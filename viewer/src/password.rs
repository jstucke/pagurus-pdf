//! Opening a password-protected document (see the glossary): `State::open` leaves one that needs
//! a password waiting here, behind a dialog asking for it, and nothing else changes until the
//! right password opens it. A wrong one can be retried as often as needed; Cancel leaves
//! whatever was open as it was.
//!
//! The same dialog asks for the owner password before printing an open document whose
//! permissions forbid it; the right one unlocks printing until the document is closed.
//!
//! Signing shows it too, in place of the Sign dialog it then leads to, for the .p12 file with the
//! signing identity; what it does there is in `sign`.
//!
//! A document's password is kept in memory only, while the document is open, for the workers and the
//! other places that open its bytes again, and wiped with its last copy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcore::{Bytes, Document, OpenError};
use rune::{LiveRegion, TextEdit, Tx};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

use crate::save::{PendingAction, file_name};
use crate::sign::one_line;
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

/// The password dialog: what it asks for, and its field. What was typed is wiped with it.
pub(crate) struct PasswordDialog {
    pub(crate) prompt: PasswordPrompt,
    pub(crate) text: TextEdit,
}

impl PasswordDialog {
    /// One asking `prompt`, its field empty and focused (the dialog's autofocus doesn't move a
    /// focus already inside the one it replaces).
    pub(crate) fn new(prompt: PasswordPrompt) -> PasswordDialog {
        let mut text = password_field();
        text.focused = true;
        PasswordDialog { prompt, text }
    }
}

/// What the password dialog asks for.
pub(crate) struct PasswordPrompt {
    /// The file's name, as the dialog shows it.
    name: String,
    purpose: Purpose,
    /// Was the last password tried wrong?
    pub(crate) wrong: bool,
    /// Is a password being tried in the background? Nothing can be typed or tried meanwhile.
    pub(crate) trying: bool,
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
    /// Opening the .p12 file the Sign dialog has chosen.
    Identity,
}

/// `name` as a dialog's title shows it after a word: the title is one line that isn't cut, so a
/// long name loses its middle. How wide it gets is estimated, on the safe side.
fn title_name(name: &str) -> String {
    /// In fifths of the font's size, as [`width`] has it; the smallest window's dialog has more.
    const ROOM: usize = 120;
    /// What's left of it at each side of the "…".
    const END: usize = 55;
    /// How wide `shown` is, one character as it's read (an "é" may be two of Unicode's).
    fn width(shown: &str) -> usize {
        let width = |c| match c {
            'a'..='l' | 'n'..='v' | 'x'..='z' | '0'..='9' | ' ' | '-' | '.' | '_' | ',' | '(' | ')' => 3,
            // Emoji, for the most part.
            '\u{2600}'..='\u{27bf}' | '\u{1f000}'.. => 7,
            _ => 5,
        };
        shown.chars().map(width).max().unwrap_or(0)
    }
    /// How many of `shown`, from the first on, fit at one side.
    fn fit<'a>(shown: impl Iterator<Item = &'a str>) -> usize {
        let widths = shown.scan(0, |sum, s| {
            *sum += width(s);
            Some(*sum)
        });
        widths.take_while(|&sum| sum <= END).count()
    }
    let name = one_line(name);
    let shown: Vec<&str> = name.graphemes(true).collect();
    if shown.iter().copied().map(width).sum::<usize>() <= ROOM {
        return name;
    }
    let (start, end) = (fit(shown.iter().copied()), fit(shown.iter().rev().copied()));
    format!("{}…{}", shown[..start].concat(), shown[shown.len() - end..].concat())
}

impl PasswordPrompt {
    /// Asks for the password of the .p12 file named `name`.
    pub(crate) fn identity(name: String) -> PasswordPrompt {
        PasswordPrompt::new(name, Purpose::Identity)
    }

    fn new(name: String, purpose: Purpose) -> PasswordPrompt {
        PasswordPrompt { name, purpose, wrong: false, trying: false }
    }

    pub(crate) fn title(&self) -> String {
        match self.purpose {
            Purpose::Open { .. } => "Password required".into(),
            Purpose::Print => "Owner password required".into(),
            Purpose::Identity => format!("Unlock {}", title_name(&self.name)),
        }
    }

    pub(crate) fn question(&self) -> String {
        let name = &self.name;
        match self.purpose {
            Purpose::Open { .. } => format!("“{name}” is password-protected. Enter its password to open it."),
            Purpose::Print => format!("“{name}” doesn't allow printing. Enter its owner password to print it."),
            Purpose::Identity => "Enter the file's password to sign with the signing identity in it.".into(),
        }
    }

    /// The default button's label.
    pub(crate) fn submit_label(&self) -> &'static str {
        match self.purpose {
            _ if self.trying => "Unlocking…",
            Purpose::Open { .. } => "Open",
            Purpose::Print | Purpose::Identity => "Unlock",
        }
    }

    /// Does a click beside the dialog close it? Not where the second click of a double-click on
    /// what opened it may land there.
    pub(crate) fn click_outside_closes(&self) -> bool {
        !matches!(self.purpose, Purpose::Identity)
    }

    /// What the dialog says after a wrong password.
    pub(crate) fn wrong_text(&self) -> &'static str {
        match self.purpose {
            Purpose::Open { .. } => "Wrong password. Try again.",
            Purpose::Print => "That isn't the owner password. Try again.",
            // As the file's reader says it (`P12Error::WrongPassword`).
            Purpose::Identity => "Wrong password, or the file is damaged.",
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
        self.overlays.show_password(PasswordPrompt::new(name, purpose));
    }

    /// The password dialog's default button: tries the field's password. Nothing while the field
    /// is empty or a password is being tried.
    pub(crate) fn submit_password(&mut self, tx: &mut Tx) {
        let Some(PasswordDialog { prompt, text }) = self.overlays.password() else { return };
        if text.text.is_empty() || prompt.trying {
            return;
        }
        match &prompt.purpose {
            Purpose::Open { path, bytes, over } => {
                let (path, bytes, over) = (path.clone(), bytes.clone(), *over);
                self.open_with_typed_password(path, bytes, over, tx);
            }
            Purpose::Print => self.unlock_printing(tx),
            Purpose::Identity => self.unlock_identity(),
        }
    }

    /// Opens the waiting document with the field's password, or says it's wrong. If the open
    /// document was edited behind the dialog (a text mark that waited for text, an Insert pages
    /// dialog answered late), asks about its unsaved changes first, then for the password again.
    fn open_with_typed_password(&mut self, path: PathBuf, bytes: Bytes, over: Option<(u64, u64)>, tx: &mut Tx) {
        if !self.commit_typing(tx) {
            return;
        }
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
    pub(crate) fn reject_password(&mut self, tx: &mut Tx) {
        if let Some(PasswordDialog { prompt, text }) = self.overlays.password_mut() {
            text.clear();
            // Back from the default button, if that was pressed.
            text.focused = true;
            (prompt.wrong, prompt.trying) = (true, false);
            // Said each time: the line under the field stays the same on a second miss.
            tx.announce(prompt.wrong_text(), LiveRegion::Assertive);
        }
    }

    /// Closes the password dialog, wiping what was typed (Cancel, Esc, or the right password); the
    /// one for a .p12 file leads to the Sign dialog.
    pub(crate) fn close_password_prompt(&mut self) {
        self.overlays.close_password();
    }

    /// The password typed in the dialog's field (empty while it's closed).
    pub(crate) fn typed_password(&self) -> Password {
        Password::new(self.overlays.password().map_or("", |dialog| dialog.text.text.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_in_a_title_loses_its_middle() {
        assert_eq!(title_name("test-signer-rsa.p12"), "test-signer-rsa.p12");
        assert_eq!(title_name(&"a".repeat(40)), "a".repeat(40));
        assert_eq!(
            title_name(&format!("{}.p12", "a".repeat(37))),
            format!("{}…{}.p12", "a".repeat(18), "a".repeat(14))
        );
        assert_eq!(title_name(&"印".repeat(25)), format!("{0}…{0}", "印".repeat(11)));
        // Accents of their own stay on their letters; a line break doesn't make it two lines.
        assert_eq!(title_name(&"e\u{301}".repeat(30)), format!("{0}…{0}", "e\u{301}".repeat(11)));
        assert_eq!(title_name("anna\n\nmüller.p12"), "anna müller.p12");
        assert_eq!(PasswordPrompt::identity("a".into()).wrong_text(), format!("{}.", pdfcore::P12Error::WrongPassword));
    }
}
