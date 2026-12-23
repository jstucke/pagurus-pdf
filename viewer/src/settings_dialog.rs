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
//! "Import from the system…" lists the issuers' certificates added to this computer instead (see
//! `system_issuers`), in the dialog's place, and asks the same question about the chosen one; its
//! Cancel leads back to that list.
//!
//! The lists' keys are those of the sidebar's lists: Up, Down, Home and End choose a certificate,
//! Delete or Backspace removes it; Enter imports the system's.

use std::path::{Path, PathBuf};

use pdfcore::TrustedCertificate;
use rune::{FileDialogOptions, Key, KeyEvent, LiveRegion, Mods, Tx};

use crate::overlays::Modal;
use crate::sidebar::list_move;
use crate::sign::one_line;
use crate::state::State;
use crate::system_issuers;
use crate::trusted::{self, Removed, TrustedFiles};

/// The key of the list of trusted certificates.
pub(crate) const LIST: &str = "trusted";

/// The key of its row `i`.
pub(crate) fn row_key(i: usize) -> String {
    format!("trusted{i}")
}

/// The key of the list of the system's certificates.
pub(crate) const SYSTEM_LIST: &str = "system";

/// The key of its row `i`.
pub(crate) fn system_row_key(i: usize) -> String {
    format!("system{i}")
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
    /// The system's certificates to choose from, while they show in the dialog's place.
    system: Option<SystemList>,
}

/// The issuers' certificates added to this computer, to import one.
pub(crate) struct SystemList {
    certificates: Vec<SystemCertificate>,
    /// The folders and files that can't be read, each with the reason.
    unreadable: Vec<String>,
    selected: Option<usize>,
    /// It's to scroll to the chosen row: it starts at its top each time it shows.
    to_scroll: bool,
}

/// One of them.
pub(crate) struct SystemCertificate {
    pub(crate) certificate: TrustedCertificate,
    /// It's trusted already, as an issuer's.
    pub(crate) trusted: bool,
}

impl SystemList {
    pub(crate) fn certificates(&self) -> &[SystemCertificate] {
        &self.certificates
    }

    /// The folders and files that can't be read, each with the reason.
    pub(crate) fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    /// The chosen row of the list.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The chosen certificate, if it isn't trusted yet.
    pub(crate) fn to_import(&self) -> Option<&TrustedCertificate> {
        self.certificates.get(self.selected?).filter(|c| !c.trusted).map(|c| &c.certificate)
    }
}

/// What the dialog says about an import or a removal, in sentences.
pub(crate) struct Note {
    pub(crate) text: String,
    /// It failed.
    pub(crate) failed: bool,
}

/// What the dialog waits for.
enum Step {
    /// The reader, in the dialog or the list of the system's certificates.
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

    /// The system's certificates to choose from, in its place.
    pub(crate) fn system(&self) -> Option<&SystemList> {
        self.system.as_ref()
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
            system: None,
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

    /// The dialog, if a certificate can be imported now; it says so if there's no place for one.
    fn dialog_to_import(&mut self, tx: &mut Tx) -> Option<&mut SettingsDialog> {
        let dialog = self.overlays.settings_mut().filter(|d| matches!(d.step, Step::Settings))?;
        dialog.note = None;
        if dialog.folder.is_none() {
            let why = "Couldn't import a certificate: there's no folder for it without a home folder.";
            dialog.fail(why.into(), tx);
            return None;
        }
        Some(dialog)
    }

    /// "Import from the system…": lists the issuers' certificates added to this computer, the first
    /// that isn't trusted yet being chosen.
    pub(crate) fn show_system_certificates(&mut self, tx: &mut Tx) {
        if self.dialog_to_import(tx).is_none() {
            return;
        }
        let found = self.system_root.as_deref().map(system_issuers::find).unwrap_or_default();
        let Some(dialog) = self.overlays.settings_mut() else { return };
        // The folder may have changed since it was read.
        dialog.reload();
        let listed = |certificate| {
            let trusted = trusted::position(&dialog.trusted.files, &certificate).is_some();
            SystemCertificate { certificate, trusted }
        };
        let certificates: Vec<_> = found.certificates.into_iter().map(listed).collect();
        let selected = certificates.iter().position(|c| !c.trusted);
        dialog.system = Some(SystemList { certificates, unreadable: found.unreadable, selected, to_scroll: true });
        self.recheck_signatures();
    }

    /// Back from the system's certificates to the dialog (Back, Esc).
    pub(crate) fn close_system_certificates(&mut self) {
        if let Some(dialog) = self.overlays.settings_mut() {
            dialog.system = None;
        }
    }

    /// Scrolls the system's certificates to the chosen one once they show, on each frame; true if it did.
    pub(crate) fn poll_system_list(&mut self, tx: &mut Tx) -> bool {
        let dialog = self.overlays.settings_mut().filter(|d| matches!(d.step, Step::Settings));
        let Some(list) = dialog.and_then(|d| d.system.as_mut()) else { return false };
        if !std::mem::take(&mut list.to_scroll) {
            return false;
        }
        if let Some(i) = list.selected {
            tx.scroll_into_view_in(SYSTEM_LIST, system_row_key(i));
        }
        true
    }

    /// Chooses row `i` of the system's certificates, and gives the list the keys.
    pub(crate) fn choose_system_certificate(&mut self, i: usize, tx: &mut Tx) {
        let Some(list) = self.overlays.settings_mut().and_then(|d| d.system.as_mut()) else { return };
        if i < list.certificates.len() {
            list.selected = Some(i);
            tx.scroll_into_view_in(SYSTEM_LIST, system_row_key(i));
        }
        tx.focus(SYSTEM_LIST, tx.by_keys());
    }

    /// A key in the list of the system's certificates; false if it isn't one of the list's.
    pub(crate) fn system_certificates_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(list) = self.overlays.settings_mut().and_then(|d| d.system.as_ref()) else { return false };
        if e.mods != Mods::default() {
            return false;
        }
        if e.key == Key::Enter {
            // A held one may have opened the list.
            if !tx.key_repeat() {
                self.import_system_certificate();
            }
            return true;
        }
        match list_move(&e.key, list.selected, list.certificates.len()) {
            Some(Some(to)) => self.choose_system_certificate(to, tx),
            Some(None) => {}
            None => return false,
        }
        true
    }

    /// "Import…" there: asks whether to trust the chosen certificate, unless it's trusted already.
    pub(crate) fn import_system_certificate(&mut self) {
        let Some(dialog) = self.overlays.settings_mut() else { return };
        if let Some(certificate) = dialog.system.as_ref().and_then(SystemList::to_import).cloned() {
            dialog.step = Step::AskingToTrust(Box::new(certificate));
        }
    }

    /// "Import…": asks for the file of a certificate to trust.
    pub(crate) fn ask_certificate_file(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.dialog_to_import(tx) else { return };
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

    /// The question's Cancel: back to the dialog, or the list of the system's certificates.
    pub(crate) fn cancel_trust(&mut self) {
        if let Some(dialog) = self.overlays.settings_mut() {
            dialog.step = Step::Settings;
            if let Some(list) = &mut dialog.system {
                list.to_scroll = true;
            }
        }
    }

    /// The question's "Trust": trusts the certificate from now on, and chooses it in the list.
    pub(crate) fn confirm_trust(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.settings_mut() else { return };
        let Step::AskingToTrust(certificate) = std::mem::replace(&mut dialog.step, Step::Settings) else { return };
        dialog.system = None;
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
