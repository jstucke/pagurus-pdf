//! Signing the open document (see the glossary: Signature, Signing identity): what follows once
//! the reader chose a place for the signature (see `placing` and `empty_fields`).
//!
//! The Sign dialog ([`SignDialog`], drawn by `view::dialog`) asks for the .p12 file that holds the
//! signing identity, and an optional reason, location and contact. The file, reason and location
//! start as they were for the last signature (see `settings`).
//!
//! As soon as there's a file, it's opened with an empty password. If it needs another, the
//! password dialog (see `password`) shows in the Sign dialog's place, until the file opens or the
//! reader cancels; the Sign dialog's "Unlock…" brings it back. What else is wrong with the file
//! shows in the Sign dialog, where another can be chosen. Files are opened in the background (see
//! `worker`), as trying a password may take seconds. Once open, the Sign dialog shows the
//! certificate and can sign as who that names. The password is wiped as soon as it's tried, and
//! the opened identity, its key with it, when the dialog goes or another file is chosen.
//!
//! "Sign as NAME…" takes the bytes a save would write (see `save`). If they still hold pages,
//! comments or files the reader deleted, it asks first, as a signed file can't be cleaned up
//! later; then it asks where to save the signed copy, suggesting `NAME-signed.pdf`. The Sign
//! dialog stays behind these, so that Cancel leads back to it. The answer counts only for the
//! dialog that asked, on the document as it was. Then signing, checking the signature and writing
//! the copy run in one go, so nothing comes in between: only a copy whose signature reads as
//! intact is written. The window then shows the copy, opened with the document's password, a toast
//! naming it. If signing, the check or writing fails, a toast says why, no copy is left and the
//! document stays as it was, its changes unsaved.
//!
//! An edit landing behind the dialog (an Insert pages dialog answered late, say) may move or take
//! the place chosen, so it closes the dialog, a toast saying so.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pdfcore::{
    Bytes, Document, IdentitySigner, LocalTime, P12Error, SaveBytes, SaveOutcome, SignatureOutcome, SignaturePlace,
    SigningDetails, SigningIdentity,
};
use rune::{FileDialogOptions, FileDialogResult, LiveRegion, TextEdit, Tx};

use crate::overlays::Modal;
use crate::password::{Password, PasswordDialog, PasswordPrompt};
use crate::save::{file_name, write_atomic};
use crate::settings::{Settings, SigningSettings};
use crate::signature_list::utc_date;
use crate::state::State;
use crate::worker::IdentityDone;

/// The longest .p12 file read, in bytes: real ones have a few kilobytes.
const MAX_FILE_LEN: u64 = 16 * 1024 * 1024;

/// How long the window waits for a file to be opened with the empty password, which most answer
/// in a few milliseconds: else the Sign dialog would flash up before the password dialog.
const QUICK: Duration = Duration::from_millis(100);

/// The Sign dialog: where the signature goes, and what it's made with.
pub(crate) struct SignDialog {
    /// Its number, by which the answers of the dialogs it opens find it.
    number: u64,
    /// The document as the place was chosen on it ([`crate::state::Doc::id`]).
    doc: u64,
    place: SignaturePlace,
    /// The .p12 file; None until one is chosen.
    file: Option<PathBuf>,
    identity: Identity,
    /// Why the file couldn't be chosen or opened, other than for a wrong password.
    error: Option<String>,
    texts: SignTexts,
    step: Step,
}

/// What the reader may enter besides.
#[derive(Default)]
struct SignTexts {
    reason: TextEdit,
    location: TextEdit,
    contact: TextEdit,
}

/// One of the texts the reader may enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignText {
    Reason,
    Location,
    Contact,
}

impl SignText {
    /// All of them, as the dialog shows them.
    pub(crate) const ALL: [SignText; 3] = [SignText::Reason, SignText::Location, SignText::Contact];
}

/// The signing identity, before and after its file is opened.
enum Identity {
    /// There's no file, or one that no password opens.
    None,
    /// The file is being opened, this being the attempt's number: with the password typed while
    /// the password dialog shows, else with the empty one.
    Opening(u64),
    /// The file needs its password.
    Locked,
    Open {
        identity: Box<dyn SigningIdentity>,
        signer: IdentitySigner,
        /// What's wrong with its certificate's dates.
        warning: Option<String>,
    },
}

/// How far the signing identity is, as the Sign dialog shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdentityState {
    /// There's none: no file, or one that doesn't open.
    None,
    /// Its file is being opened.
    Opening,
    /// Its file needs a password.
    Locked,
    Open,
}

/// Why a .p12 file wasn't opened.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NotOpened {
    WrongPassword,
    /// Something no password helps with, in a sentence.
    Other(String),
}

impl From<P12Error> for NotOpened {
    fn from(e: P12Error) -> NotOpened {
        match e {
            P12Error::WrongPassword => NotOpened::WrongPassword,
            e => NotOpened::Other(format!("{e}.")),
        }
    }
}

/// What the dialog waits for.
enum Step {
    /// The reader, in the dialog.
    Details,
    /// The reader, in the password dialog, which shows in the Sign dialog's place.
    AskingPassword(Box<PasswordDialog>),
    /// The Open dialog for the .p12 file.
    ChoosingIdentity {
        /// Did the file so far turn out to need a password meanwhile?
        ask_password: bool,
    },
    /// The reader, asked whether to sign these bytes though deleted content stays in them.
    AskingAboutDeleted(Bytes),
    /// The Save As dialog for the signed copy of these bytes.
    ChoosingTarget(Bytes),
}

/// What's wrong with a certificate valid from `from` to `to` at `now`, in a sentence; None if
/// nothing is.
fn validity_warning(from: SystemTime, to: SystemTime, now: SystemTime) -> Option<String> {
    let what = if now > to {
        format!("This certificate expired on {}", utc_date(to))
    } else if now < from {
        format!("This certificate isn't valid before {}", utc_date(from))
    } else {
        return None;
    };
    Some(format!("{what}. You can sign with it, but other programs will warn about the signature."))
}

/// The name the signed copy of document `name` is suggested: `NAME-signed.pdf`, the same for one
/// that already ends so.
fn signed_name(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, extension)) if extension.eq_ignore_ascii_case("pdf") => stem,
        _ => name,
    };
    let stem = stem.strip_suffix("-signed").unwrap_or(stem);
    format!("{}-signed.pdf", if stem.is_empty() { "document" } else { stem })
}

/// `text` as one line, for the dialog's fields, which take no line breaks, and names shown; without
/// the marks that turn the direction of the text around it, by which a name could pass for another.
pub(crate) fn one_line(text: &str) -> String {
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let text = text.replace(turns, "");
    let words: Vec<_> = text.split(breaks).filter(|part| !part.is_empty()).collect();
    words.join(" ")
}

/// `bytes`, which open with `password`, signed by `identity` at `place`, if the signature then
/// reads as intact; else why not, in a sentence.
fn signed_copy(
    bytes: &Bytes,
    password: &Password,
    identity: &dyn SigningIdentity,
    place: &SignaturePlace,
    details: &SigningDetails,
) -> Result<Bytes, String> {
    let signed = pdfcore::sign(bytes, password.as_str(), identity, place, details).map_err(|e| e.to_string())?;
    let copy = Document::open_with_password(signed.clone(), password.as_str()).map_err(|e| e.to_string())?;
    // Only the new signature signs the whole file: the others have it after them. Those may be
    // broken, as they were before.
    if !copy.signatures(&[]).iter().any(|s| s.outcome == SignatureOutcome::Intact && !s.changed_after) {
        return Err("The new signature didn't pass its check.".into());
    }
    Ok(signed)
}

/// The signing identity in the .p12 file at `path`, opened with `password`, or why not.
pub(crate) fn read_identity(path: &Path, password: &Password) -> Result<Box<pdfcore::P12Identity>, NotOpened> {
    let read = || {
        // Only a file: reading a pipe could wait forever.
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::other("it isn't a file"));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(MAX_FILE_LEN + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|e| NotOpened::Other(format!("Couldn't read {}: {e}", file_name(path))))?;
    if bytes.len() as u64 > MAX_FILE_LEN {
        return Err(P12Error::Malformed.into());
    }
    Ok(Box::new(pdfcore::signing::p12::open(&bytes, password.as_str())?))
}

impl SignDialog {
    /// The .p12 file.
    pub(crate) fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The password dialog showing in its place, if it does.
    pub(crate) fn password(&self) -> Option<&PasswordDialog> {
        match &self.step {
            Step::AskingPassword(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// [`SignDialog::password`], to change.
    pub(crate) fn password_mut(&mut self) -> Option<&mut PasswordDialog> {
        match &mut self.step {
            Step::AskingPassword(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// Shows the password dialog in its place, the field empty and focused.
    fn ask_password(&mut self) {
        let Some(file) = &self.file else { return };
        let prompt = PasswordPrompt::identity(file_name(file));
        self.step = Step::AskingPassword(Box::new(PasswordDialog::new(prompt)));
        // A field typed in so far doesn't take the keys back once the Sign dialog shows again.
        for which in SignText::ALL {
            self.text_mut(which).focused = false;
        }
    }

    /// Back from the password dialog, if that shows, the file still locked; what was typed is
    /// wiped, and the attempt under way counts no more.
    pub(crate) fn close_password(&mut self) {
        if matches!(self.step, Step::AskingPassword(_)) {
            self.step = Step::Details;
            self.identity = Identity::Locked;
        }
    }

    pub(crate) fn identity_state(&self) -> IdentityState {
        match self.identity {
            Identity::None => IdentityState::None,
            Identity::Opening(_) => IdentityState::Opening,
            Identity::Locked => IdentityState::Locked,
            Identity::Open { .. } => IdentityState::Open,
        }
    }

    /// Who signs, once the file is open, and what's wrong with their certificate's dates.
    pub(crate) fn signer(&self) -> Option<(&IdentitySigner, Option<&str>)> {
        match &self.identity {
            Identity::Open { signer, warning, .. } => Some((signer, warning.as_deref())),
            _ => None,
        }
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn text(&self, which: SignText) -> &TextEdit {
        match which {
            SignText::Reason => &self.texts.reason,
            SignText::Location => &self.texts.location,
            SignText::Contact => &self.texts.contact,
        }
    }

    fn text_mut(&mut self, which: SignText) -> &mut TextEdit {
        match which {
            SignText::Reason => &mut self.texts.reason,
            SignText::Location => &mut self.texts.location,
            SignText::Contact => &mut self.texts.contact,
        }
    }

    /// Does it ask whether to sign though deleted content stays in the file?
    pub(crate) fn asks_about_deleted(&self) -> bool {
        matches!(self.step, Step::AskingAboutDeleted(_))
    }

    /// The main button's label: "Sign as NAME…" once the file is open.
    pub(crate) fn sign_label(&self) -> String {
        match self.signer().and_then(|(signer, _)| signer.name.as_deref()) {
            Some(name) => format!("Sign as {name}…"),
            None => "Sign…".to_string(),
        }
    }
}

impl State {
    /// Starts signing at `place`, which ends placing mode: shows the Sign dialog, or the password
    /// dialog for the file last signed with, any typing in the comment card committed first.
    pub(crate) fn sign_at(&mut self, place: SignaturePlace, tx: &mut Tx) {
        self.placing = None;
        self.commit_and_close_card(tx);
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let last = self.settings_file.as_deref().map(Settings::read).unwrap_or_default().signing;
        // As the Open dialog gives it; whatever else is there counts as none.
        let file = last.p12_file.map(PathBuf::from).filter(|f| f.is_absolute());
        let mut texts = SignTexts::default();
        texts.reason.replace_text(one_line(&last.reason));
        texts.location.replace_text(one_line(&last.location));
        let dialog = SignDialog {
            number: self.next_dialog_number(),
            doc,
            place,
            identity: Identity::None,
            file,
            error: None,
            texts,
            step: Step::Details,
        };
        self.overlays.show(Modal::Sign(Box::new(dialog)));
        self.open_chosen_identity(tx);
    }

    /// Tests: the place the Sign dialog is for, while it shows.
    #[cfg(test)]
    pub(crate) fn signing_place(&self) -> Option<&SignaturePlace> {
        self.overlays.sign().map(|d| &d.place)
    }

    /// Tests: names the signer of the opened identity `name`.
    #[cfg(test)]
    pub(crate) fn rename_signer(&mut self, name: String) {
        let Some(Identity::Open { signer, .. }) = self.overlays.sign_mut().map(|d| &mut d.identity) else {
            panic!("no identity open")
        };
        signer.name = Some(name);
    }

    /// Closes the Sign dialog without signing (Cancel, Esc): what was typed and the opened
    /// identity are wiped.
    pub(crate) fn cancel_signing(&mut self) {
        self.overlays.close_sign();
    }

    /// What the dialog's field for `which` edits; one nothing reads once the dialog closed (an
    /// edit arriving late).
    pub(crate) fn sign_text_mut(&mut self, which: SignText) -> &mut TextEdit {
        match self.overlays.sign_mut() {
            Some(dialog) => dialog.text_mut(which),
            None => &mut self.stray_text,
        }
    }

    /// The dialog's "Choose…": asks for the .p12 file.
    pub(crate) fn ask_identity_file(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.sign_mut().filter(|d| matches!(d.step, Step::Details)) else { return };
        dialog.step = Step::ChoosingIdentity { ask_password: false };
        let number = dialog.number;
        let options = FileDialogOptions {
            title: "Choose a signing identity".into(),
            directory: dialog.file.as_deref().and_then(Path::parent).map(Path::to_path_buf),
            ..Default::default()
        }
        .filter("Signing identities (.p12, .pfx)", &["p12", "pfx", "P12", "PFX"]);
        tx.open_file(options, move |s: &mut State, result, tx| {
            let Some(dialog) = s.overlays.sign_mut().filter(|d| d.number == number) else { return };
            let ask_password = matches!(dialog.step, Step::ChoosingIdentity { ask_password: true });
            dialog.step = Step::Details;
            match result {
                Ok(Some(path)) => {
                    dialog.file = Some(path);
                    s.open_chosen_identity(tx);
                }
                Ok(None) if ask_password => dialog.ask_password(),
                Ok(None) => s.focus_opening(tx),
                Err(e) => dialog.error = Some(format!("Couldn't show the Open dialog: {e}")),
            }
        });
    }

    /// Opens the Sign dialog's .p12 file, if it has one, with the empty password, in place of the
    /// identity opened so far; the password dialog follows if it needs another.
    fn open_chosen_identity(&mut self, tx: &mut Tx) {
        let Some(number) = self.open_identity(Password::default()) else { return };
        if let Some(w) = &self.workers {
            w.wait_for_identity(number, QUICK);
        }
        self.apply_identities(tx);
        self.focus_opening(tx);
    }

    /// While the Sign dialog's file is being opened, takes the keys from "Choose…", so that a
    /// password typed too early doesn't press it.
    fn focus_opening(&self, tx: &mut Tx) {
        if self.overlays.sign().is_some_and(|d| d.identity_state() == IdentityState::Opening) {
            tx.focus("sign-locked", false);
        }
    }

    /// The Sign dialog's "Unlock…": shows the password dialog again.
    pub(crate) fn ask_identity_password(&mut self) {
        let dialog = self.overlays.sign_mut();
        if let Some(dialog) = dialog.filter(|d| matches!((&d.step, &d.identity), (Step::Details, Identity::Locked))) {
            dialog.error = None;
            dialog.ask_password();
        }
    }

    /// The password dialog's "Unlock" for a .p12 file: tries the password typed; the field is
    /// wiped at once.
    pub(crate) fn unlock_identity(&mut self) {
        let password = self.typed_password();
        let Some(PasswordDialog { prompt, text }) = self.overlays.password_mut() else { return };
        (prompt.trying, prompt.wrong) = (true, false);
        text.clear();
        self.open_identity(password);
    }

    /// Opens the Sign dialog's .p12 file, if it has one, with `password`, in the background;
    /// returns the attempt's number.
    fn open_identity(&mut self, password: Password) -> Option<u64> {
        let number = self.next_dialog_number();
        let dialog = self.overlays.sign_mut()?;
        let file = dialog.file.clone()?;
        dialog.identity = Identity::Opening(number);
        dialog.error = None;
        if let Some(w) = &self.workers {
            w.open_identity(number, file, password);
        }
        Some(number)
    }

    /// Takes the signing identity the workers opened, or why they couldn't, if the dialog still
    /// waits for it. True when the view must re-run.
    pub(crate) fn apply_identities(&mut self, tx: &mut Tx) -> bool {
        // Nothing is said about a dialog that's about to close.
        let mut changed = self.close_stale_sign_dialog();
        let Some(w) = &self.workers else { return changed };
        for IdentityDone { number, identity } in w.take_identities() {
            let Some(dialog) = self.overlays.sign_mut() else { continue };
            if !matches!(dialog.identity, Identity::Opening(n) if n == number) {
                continue;
            }
            changed = true;
            let opened = identity.and_then(|identity| match pdfcore::identity_signer(&*identity) {
                Some(signer) => Ok((identity, signer)),
                None => Err(P12Error::NoCertificate.into()),
            });
            let (identity, signer) = match opened {
                Ok(opened) => opened,
                Err(NotOpened::WrongPassword) => {
                    dialog.identity = Identity::Locked;
                    match &mut dialog.step {
                        Step::AskingPassword(_) => self.reject_password(tx),
                        Step::ChoosingIdentity { ask_password } => *ask_password = true,
                        _ => dialog.ask_password(),
                    }
                    continue;
                }
                Err(NotOpened::Other(why)) => {
                    dialog.close_password();
                    dialog.identity = Identity::None;
                    tx.announce(why.clone(), LiveRegion::Assertive);
                    dialog.error = Some(why);
                    continue;
                }
            };
            let dates = (signer.certificate.valid_from, signer.certificate.valid_to);
            let warning = validity_warning(dates.0, dates.1, (self.clock)().time);
            if let Some(warning) = &warning {
                tx.announce(warning.clone(), LiveRegion::Polite);
            }
            // Typing that went on in the Sign dialog meanwhile keeps the keys there.
            let typing = SignText::ALL.into_iter().any(|t| dialog.text(t).focused);
            if !typing {
                tx.focus("sign-submit", true);
            }
            dialog.close_password();
            dialog.identity = Identity::Open { identity, signer, warning };
        }
        changed
    }

    /// From `poll`: closes the Sign dialog once an edit landed behind it, as its place may be
    /// another now, a toast saying so. True if it did.
    pub(crate) fn close_stale_sign_dialog(&mut self) -> bool {
        let doc = self.doc.as_ref().map(|d| d.id);
        if self.overlays.sign().is_none_or(|d| Some(d.doc) == doc) {
            return false;
        }
        self.overlays.close_sign();
        self.show_sign_error("It was changed meanwhile. Choose the place for your signature again.".into());
        true
    }

    /// "Sign as NAME…": asks where to save the signed copy, or first whether to sign though
    /// deleted content stays in it.
    pub(crate) fn request_signature(&mut self, tx: &mut Tx) {
        self.close_stale_sign_dialog();
        let (Some(dialog), Some(doc)) = (self.overlays.sign_mut(), &self.doc) else { return };
        if !matches!((&dialog.step, &dialog.identity), (Step::Details, Identity::Open { .. })) {
            return;
        }
        let SaveBytes { bytes, outcome } = (self.prepare_save)(&doc.bytes);
        if let SaveOutcome::Fallback { reason } = &outcome {
            eprintln!("Signing {} without compacting it: {reason}", doc.name);
        }
        if doc.edits.removes_content() && outcome != SaveOutcome::Compacted {
            dialog.step = Step::AskingAboutDeleted(bytes);
        } else {
            self.ask_signed_copy(bytes, tx);
        }
    }

    /// "Sign anyway", asked about deleted content: asks where to save the signed copy.
    pub(crate) fn sign_anyway(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.overlays.sign_mut() else { return };
        if let Step::AskingAboutDeleted(bytes) = &dialog.step {
            let bytes = bytes.clone();
            self.ask_signed_copy(bytes, tx);
        }
    }

    /// Cancel, asked about deleted content: back to the Sign dialog.
    pub(crate) fn back_to_sign_dialog(&mut self) {
        if let Some(dialog) = self.overlays.sign_mut().filter(|d| d.asks_about_deleted()) {
            dialog.step = Step::Details;
        }
    }

    /// Asks where to save the signed copy of `bytes`, then signs them.
    fn ask_signed_copy(&mut self, bytes: Bytes, tx: &mut Tx) {
        let (Some(dialog), Some(doc)) = (self.overlays.sign_mut(), &self.doc) else { return };
        dialog.step = Step::ChoosingTarget(bytes);
        let number = dialog.number;
        let options = FileDialogOptions {
            title: "Save signed copy".into(),
            directory: doc.path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf),
            file_name: Some(signed_name(&doc.name)),
            ..Default::default()
        }
        .filter("PDF documents", &["pdf"]);
        tx.save_file(options, move |s: &mut State, result, tx| s.finish_signing(number, result, tx));
    }

    /// The answer where to save the signed copy, for Sign dialog `number`: signs, checks, writes
    /// and opens it.
    fn finish_signing(&mut self, number: u64, result: FileDialogResult, tx: &mut Tx) {
        self.close_stale_sign_dialog();
        let Some(dialog) = self.overlays.sign_mut().filter(|d| d.number == number) else { return };
        let Step::ChoosingTarget(bytes) = std::mem::replace(&mut dialog.step, Step::Details) else { return };
        let path = match result {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(e) => {
                self.overlays.close_sign();
                return self.show_sign_error(format!("Couldn't show the Save dialog: {e}"));
            }
        };
        // The identity goes with it, however this ends.
        let (Some(dialog), Some(doc)) = (self.overlays.close_sign(), &self.doc) else { return };
        let Identity::Open { identity, .. } = &dialog.identity else { return };
        let texts = &dialog.texts;
        let entered = |text: &TextEdit| Some(text.text.clone());
        let details = SigningDetails {
            time: (self.clock)(),
            reason: entered(&texts.reason),
            location: entered(&texts.location),
            contact: entered(&texts.contact),
        };
        let password = doc.password.clone();
        let signed = signed_copy(&bytes, &password, &**identity, &dialog.place, &details).and_then(|signed| {
            write_atomic(&path, &signed).map_err(|e| format!("{}: {e}", file_name(&path)))?;
            Ok(signed)
        });
        let signed = match signed {
            Ok(signed) => signed,
            Err(why) => return self.show_sign_error(why),
        };
        self.remember_signing(&dialog);
        if let Err(e) = self.open_bytes(&path, signed, password, Some(tx)) {
            return self.show_sign_error(format!("The signed copy was saved, but doesn't open: {e}"));
        }
        if let Some(doc) = &mut self.doc {
            doc.saved_as_new_file = true;
        }
        self.show_signed(file_name(&path));
    }

    /// Keeps what `dialog` signed with for the next signature (see `settings`).
    fn remember_signing(&self, dialog: &SignDialog) {
        let Some(file) = &self.settings_file else { return };
        let mut settings = Settings::read(file);
        settings.signing = SigningSettings {
            p12_file: dialog.file.as_deref().and_then(Path::to_str).map(str::to_string),
            reason: dialog.texts.reason.text.clone(),
            location: dialog.texts.location.text.clone(),
        };
        if let Err(e) = settings.write(file) {
            eprintln!("Couldn't write {}: {e}", file.display());
        }
    }
}

/// Now, as `State::clock` gives it.
pub(crate) type Clock = fn() -> LocalTime;

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/");

    #[test]
    fn the_signed_copys_name_says_so_once() {
        assert_eq!(signed_name("contract.pdf"), "contract-signed.pdf");
        assert_eq!(signed_name("contract-signed.PDF"), "contract-signed.pdf");
        assert_eq!(signed_name("v1.2 final"), "v1.2 final-signed.pdf");
        assert_eq!(signed_name("Vertrag (Köln).Pdf"), "Vertrag (Köln)-signed.pdf");
        assert_eq!(signed_name(""), "document-signed.pdf");
    }

    /// The test identity, but for signing something else than it's given.
    struct Faulty(Box<pdfcore::P12Identity>);

    impl SigningIdentity for Faulty {
        fn certificates(&self) -> &[Vec<u8>] {
            self.0.certificates()
        }

        fn algorithm(&self) -> pdfcore::SigningAlgorithm {
            self.0.algorithm()
        }

        fn sign(&self, _: &[u8]) -> Result<Vec<u8>, pdfcore::SigningError> {
            self.0.sign(b"something else")
        }
    }

    #[test]
    fn a_signature_that_doesnt_read_as_intact_makes_no_copy_whatever_earlier_ones_do() {
        let identity = read_identity(&Path::new(DIR).join("test-signer-rsa.p12"), &Password::new("test")).unwrap();
        let identity = Faulty(identity);
        let time = LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_800_000_000), utc_offset_minutes: 60 };
        let details = SigningDetails { time, reason: None, location: None, contact: None };
        for document in ["viewer-test.pdf", "viewer-test-signed.pdf", "viewer-test-signed-byterange.pdf"] {
            let bytes = std::sync::Arc::new(fs::read(Path::new(DIR).join(document)).unwrap());
            let copy = |identity: &dyn SigningIdentity| {
                signed_copy(&bytes, &Password::default(), identity, &SignaturePlace::Invisible { page: 0 }, &details)
            };
            assert_eq!(copy(&identity), Err("The new signature didn't pass its check.".into()), "{document}");
            assert!(copy(&*identity.0).is_ok(), "{document}");
        }
    }

    #[test]
    fn a_certificate_warns_only_outside_its_dates() {
        let day = |n: u64| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        let at = |n| validity_warning(day(10), day(20), day(n));
        assert_eq!((at(10), at(15), at(20)), (None, None, None));
        let after = "You can sign with it, but other programs will warn about the signature.";
        assert_eq!(at(21), Some(format!("This certificate expired on 21 Jan 1970. {after}")));
        assert_eq!(at(9), Some(format!("This certificate isn't valid before 11 Jan 1970. {after}")));
    }
}
