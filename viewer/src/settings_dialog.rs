//! The Settings dialog (see the glossary: Settings), drawn by `view::dialog` and `view::settings`:
//! so far with one section, "Signatures", which lists the reader's trusted certificates (see
//! `trusted`), imports others and removes them. Every change takes effect at once, so there's
//! nothing to save or apply: the open document's signatures are checked again.
//!
//! "Import…" asks for a file. Whether its certificate is trusted as an issuer's or a signer's
//! follows from what it is. Before that a question shows in the dialog's place, with what to
//! compare with the issuer or the signer; both its answers lead back to the dialog. A file that
//! can't be imported is said in the dialog, with the reason.
//!
//! The list's keys are those of the sidebar's lists: Up, Down, Home and End choose a certificate,
//! Delete or Backspace removes it.

use std::path::{Path, PathBuf};

use pdfcore::TrustedCertificate;
use rune::{FileDialogOptions, Key, KeyEvent, LiveRegion, Mods, Tx};

use crate::overlays::Modal;
use crate::sidebar::list_move;
use crate::sign::one_line;
use crate::state::State;
use crate::trusted::{self, Removed, TrustedFiles};

/// The key of the list of trusted certificates.
pub(crate) const LIST: &str = "trusted";

/// The key of its row `i`.
pub(crate) fn row_key(i: usize) -> String {
    format!("trusted{i}")
}

/// The Settings dialog.
pub(crate) struct SettingsDialog {
    /// Its number, by which the answer of the file dialog it opens finds it.
    number: u64,
    /// The trusted certificates' folder; None where there's no place for settings.
    folder: Option<PathBuf>,
    /// What's in it.
    trusted: TrustedFiles,
    /// The row chosen in the list.
    selected: Option<usize>,
    /// What there is to say about the last import or removal, if anything.
    note: Option<Note>,
    step: Step,
}

/// What the dialog says about an import or a removal, in sentences.
pub(crate) struct Note {
    pub(crate) text: String,
    /// It failed.
    pub(crate) failed: bool,
}

/// What the dialog waits for.
enum Step {
    /// The reader, in the dialog.
    Settings,
    /// The file dialog for the certificate to import.
    ChoosingFile,
    /// The reader, asked whether to trust this certificate.
    AskingToTrust(Box<TrustedCertificate>),
}

impl SettingsDialog {
    /// The trusted certificates' files.
    pub(crate) fn trusted(&self) -> &TrustedFiles {
        &self.trusted
    }

    /// The chosen row of the list.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(crate) fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    /// The certificate it asks about, in its place.
    pub(crate) fn asks_to_trust(&self) -> Option<&TrustedCertificate> {
        match &self.step {
            Step::AskingToTrust(certificate) => Some(certificate),
            _ => None,
        }
    }

    /// Can the chosen row be removed? Only a certificate can: any other file there isn't trusted,
    /// and may be the only one of its kind.
    pub(crate) fn can_remove(&self) -> bool {
        self.selected.and_then(|i| self.trusted.files.get(i)).is_some_and(|f| f.certificate.is_ok())
    }

    /// Reads the list again, nothing being chosen in it.
    fn reload(&mut self) {
        self.trusted = self.folder.as_deref().map(trusted::list).unwrap_or_default();
        self.selected = None;
    }

    /// Says that something failed, and `why`, in a sentence.
    fn fail(&mut self, why: String, tx: &mut Tx) {
        tx.announce(why.clone(), LiveRegion::Assertive);
        self.note = Some(Note { text: why, failed: true });
    }
}

impl State {
    /// Shows the Settings dialog (the toolbar's button, Ctrl+,), after committing any typing: that
    /// may ask to repair the document first.
    pub(crate) fn show_settings(&mut self, tx: &mut Tx) {
        if self.typing_asks_to_repair(State::show_settings) || !self.commit_typing(tx) {
            return;
        }
        let mut dialog = SettingsDialog {
            number: self.next_dialog_number(),
            folder: self.settings_file.as_deref().map(trusted::folder),
            trusted: TrustedFiles::default(),
            selected: None,
            note: None,
            step: Step::Settings,
        };
        dialog.reload();
        self.overlays.show(Modal::Settings(Box::new(dialog)));
    }

    /// Closes the Settings dialog (Close, Esc).
    pub(crate) fn close_settings(&mut self) {
        self.overlays.close_settings();
    }

    /// Chooses row `i` of the trusted certificates, and gives the list the keys.
    pub(crate) fn choose_trusted(&mut self, i: usize, tx: &mut Tx) {
        let Some(dialog) = self.overlays.settings_mut() else { return };
        if i < dialog.trusted.files.len() {
            dialog.selected = Some(i);
            tx.scroll_into_view_in(LIST, row_key(i));
        }
        tx.focus(LIST, tx.by_keys());
    }

    /// A key in the list of trusted certificates, which has the focus. True if the list used it;
    /// the rest go on to the dialog.
    pub(crate) fn trusted_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(dialog) = self.overlays.settings_mut().filter(|_| e.mods == Mods::default()) else { return false };
        match e.key {
            // Not a held key's repeats, which would remove one after the other.
            Key::Delete | Key::Backspace if tx.key_repeat() => {}
            Key::Delete | Key::Backspace => {
                let at = dialog.selected;
                self.remove_trusted(tx);
                // On to the next one, now in its place, or the last.
                let rows = self.overlays.settings_mut().map_or(0, |d| d.trusted.files.len());
                if let (Some(at), Some(last)) = (at, rows.checked_sub(1)) {
                    self.choose_trusted(at.min(last), tx);
                }
            }
            _ => match list_move(&e.key, dialog.selected, dialog.trusted.files.len()) {
                Some(Some(to)) => self.choose_trusted(to, tx),
                Some(None) => {}
                None => return false,
            },
        }
        true
    }

    /// "Import…": asks for the file of a certificate to trust.
    pub(crate) fn ask_certificate_file(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.settings_mut().filter(|d| matches!(d.step, Step::Settings)) else { return };
        dialog.note = None;
        if dialog.folder.is_none() {
            let why = "Couldn't import a certificate: there's no folder for it without a home folder.";
            return dialog.fail(why.into(), tx);
        }
        dialog.step = Step::ChoosingFile;
        let number = dialog.number;
        let options = FileDialogOptions { title: "Import a certificate".into(), ..Default::default() }
            .filter("Certificates (.cer, .crt, .pem, .der)", &["cer", "crt", "pem", "der", "CER", "CRT", "PEM", "DER"]);
        tx.open_file(options, move |s: &mut State, result, tx| {
            let Some(dialog) = s.overlays.settings_mut().filter(|d| d.number == number) else { return };
            dialog.step = Step::Settings;
            match result {
                Ok(Some(path)) => {
                    dialog.ask_to_trust(&path, tx);
                    s.recheck_signatures();
                }
                Ok(None) => {}
                Err(e) => dialog.fail(format!("Couldn't show the Open dialog: {e}"), tx),
            }
        });
    }

    /// The question's Cancel: back to the dialog.
    pub(crate) fn cancel_trust(&mut self) {
        if let Some(dialog) = self.overlays.settings_mut() {
            dialog.step = Step::Settings;
        }
    }

    /// The question's "Trust": trusts the certificate from now on, and chooses it in the list.
    pub(crate) fn confirm_trust(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.settings_mut() else { return };
        let Step::AskingToTrust(certificate) = std::mem::replace(&mut dialog.step, Step::Settings) else { return };
        let Some(folder) = &dialog.folder else { return };
        if let Err(e) = trusted::add(&certificate, folder) {
            dialog.fail(format!("Couldn't import the certificate of {}: {e}.", certificate.name()), tx);
        }
        // Also after a failure: the folder may have changed since it was read.
        dialog.reload();
        if let Some(i) = trusted::position(&dialog.trusted.files, &certificate) {
            self.choose_trusted(i, tx);
        }
        self.recheck_signatures();
    }

    /// "Remove": the chosen certificate is no longer trusted. The list has the keys after it, with
    /// nothing chosen, so that a second click removes no other.
    pub(crate) fn remove_trusted(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.settings_mut().filter(|d| d.can_remove()) else { return };
        dialog.note = None;
        let file = dialog.selected.and_then(|i| dialog.trusted.files.get(i));
        let (Some(file), Some(folder)) = (file, &dialog.folder) else { return };
        match trusted::remove(file, folder) {
            Ok(Removed::Deleted) => {}
            Ok(Removed::MovedTo(path)) => {
                let text = format!(
                    "Its file holds a private key too, so it was kept, as {}.",
                    one_line(&path.display().to_string())
                );
                tx.announce(text.clone(), LiveRegion::Polite);
                dialog.note = Some(Note { text, failed: false });
            }
            Err(why) => dialog.fail(trusted::failure("remove", &file.path, &why), tx),
        }
        // Also after a failure: the folder may have changed since it was read.
        dialog.reload();
        tx.focus(LIST, tx.by_keys());
        self.recheck_signatures();
    }
}

impl SettingsDialog {
    /// Asks whether to trust the certificate in `file`, or says why it can't be imported.
    /// The list is read again, as the folder may have changed since.
    fn ask_to_trust(&mut self, file: &Path, tx: &mut Tx) {
        self.reload();
        let Some(folder) = &self.folder else { return };
        match trusted::read_new(file, folder) {
            Ok(certificate) => self.step = Step::AskingToTrust(Box::new(certificate)),
            Err(why) => self.fail(trusted::failure("import", file, &why), tx),
        }
    }
}
