//! Signing the open document (see the glossary: Signature, Signing identity): what follows once
//! the reader chose a place for the signature (see `placing` and `empty_fields`).
//!
//! The Sign dialog ([`SignDialog`], drawn by `view::dialog`) asks for the .p12 file that holds the
//! signing identity, its password, and an optional reason, location and contact. "Unlock" opens
//! the file in the background (see `worker`), as its password may take seconds to try; the
//! dialog then shows its certificate and can sign as who that names. The password is wiped as
//! soon as it's tried, and the opened identity, its key with it, when the dialog goes or another
//! file is chosen. The file, reason and location start as they were for the last signature (see
//! `settings`).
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
use std::time::SystemTime;

use pdfcore::{
    Bytes, Document, IdentitySigner, LocalTime, P12Error, SaveBytes, SaveOutcome, SignatureOutcome, SignaturePlace,
    SigningDetails, SigningIdentity,
};
use rune::{FileDialogOptions, FileDialogResult, LiveRegion, TextEdit, Tx};

use crate::overlays::Modal;
use crate::password::{Password, password_field};
use crate::save::{file_name, write_atomic};
use crate::settings::{Settings, SigningSettings};
use crate::signature_list::utc_date;
use crate::state::State;
use crate::worker::IdentityDone;

/// The longest .p12 file read, in bytes: real ones have a few kilobytes.
const MAX_FILE_LEN: u64 = 16 * 1024 * 1024;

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
    /// Why the file couldn't be chosen or opened.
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
    Locked {
        /// What was typed.
        password: Box<TextEdit>,
        /// The number of the attempt to open it that's under way.
        unlocking: Option<u64>,
    },
    Open {
        identity: Box<dyn SigningIdentity>,
        signer: IdentitySigner,
        /// What's wrong with its certificate's dates.
        warning: Option<String>,
    },
}

impl Identity {
    /// One not opened, its password field with the focus if `focused`.
    fn locked(focused: bool) -> Identity {
        let mut password = password_field();
        password.focused = focused;
        Identity::Locked { password: Box::new(password), unlocking: None }
    }
}

/// What the dialog waits for.
enum Step {
    /// The reader, in the dialog.
    Details,
    /// The Open dialog for the .p12 file.
    ChoosingIdentity,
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

/// `text` as one line, for the dialog's fields, which take no line breaks.
fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split(char::is_control).filter(|part| !part.is_empty()).collect();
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
    if !copy.signatures().iter().any(|s| s.outcome == SignatureOutcome::Intact && !s.changed_after) {
        return Err("The new signature didn't pass its check.".into());
    }
    Ok(signed)
}

/// The signing identity in the .p12 file at `path`, opened with `password`, or why not, in a
/// sentence.
pub(crate) fn read_identity(path: &Path, password: &Password) -> Result<Box<pdfcore::P12Identity>, String> {
    let read = || {
        // Only a file: reading a pipe could wait forever.
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::other("it isn't a file"));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(MAX_FILE_LEN + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|e| format!("Couldn't read {}: {e}", file_name(path)))?;
    if bytes.len() as u64 > MAX_FILE_LEN {
        return Err(format!("{}.", P12Error::Malformed));
    }
    let identity = pdfcore::signing::p12::open(&bytes, password.as_str()).map_err(|e| format!("{e}."))?;
    Ok(Box::new(identity))
}

impl SignDialog {
    /// The .p12 file.
    pub(crate) fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// What the password field holds; None once the file is open.
    pub(crate) fn password(&self) -> Option<&TextEdit> {
        match &self.identity {
            Identity::Locked { password, .. } => Some(password),
            Identity::Open { .. } => None,
        }
    }

    /// [`SignDialog::password`], to change.
    pub(crate) fn password_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.identity {
            Identity::Locked { password, .. } => Some(password),
            Identity::Open { .. } => None,
        }
    }

    /// Is the file being opened?
    pub(crate) fn is_unlocking(&self) -> bool {
        matches!(self.identity, Identity::Locked { unlocking: Some(_), .. })
    }

    /// Who signs, once the file is open, and what's wrong with their certificate's dates.
    pub(crate) fn signer(&self) -> Option<(&IdentitySigner, Option<&str>)> {
        match &self.identity {
            Identity::Open { signer, warning, .. } => Some((signer, warning.as_deref())),
            Identity::Locked { .. } => None,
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

    /// Takes the .p12 file at `path` in place of the one so far, whose opened identity goes.
    fn set_file(&mut self, path: PathBuf) {
        self.file = Some(path);
        self.identity = Identity::locked(true);
        self.error = None;
    }
}

impl State {
    /// Starts signing at `place`, which ends placing mode: shows the Sign dialog, any typing in
    /// the comment card committed first.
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
            number: self.next_sign_number(),
            doc,
            place,
            identity: Identity::locked(file.is_some()),
            file,
            error: None,
            texts,
            step: Step::Details,
        };
        self.overlays.show(Modal::Sign(Box::new(dialog)));
    }

    /// A number no Sign dialog, nor an attempt to open its file, had yet.
    fn next_sign_number(&mut self) -> u64 {
        self.last_sign_number += 1;
        self.last_sign_number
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
        dialog.step = Step::ChoosingIdentity;
        let number = dialog.number;
        let options = FileDialogOptions {
            title: "Choose a signing identity".into(),
            directory: dialog.file.as_deref().and_then(Path::parent).map(Path::to_path_buf),
            ..Default::default()
        }
        .filter("Signing identities (.p12, .pfx)", &["p12", "pfx", "P12", "PFX"]);
        tx.open_file(options, move |s: &mut State, result, _| {
            let Some(dialog) = s.overlays.sign_mut().filter(|d| d.number == number) else { return };
            dialog.step = Step::Details;
            match result {
                Ok(Some(path)) => dialog.set_file(path),
                Ok(None) => {}
                Err(e) => dialog.error = Some(format!("Couldn't show the Open dialog: {e}")),
            }
        });
    }

    /// The dialog's "Unlock", or Enter in the password field: opens the .p12 file with the
    /// password typed, an empty one too, in the background; the field is wiped at once.
    pub(crate) fn unlock_identity(&mut self, tx: &mut Tx) {
        // A held Enter that opened the dialog tries nothing.
        if tx.key_repeat() {
            return;
        }
        let number = self.next_sign_number();
        let Some(dialog) = self.overlays.sign_mut() else { return };
        let Some(file) = dialog.file.clone() else { return };
        let Identity::Locked { password, unlocking: unlocking @ None } = &mut dialog.identity else { return };
        *unlocking = Some(number);
        let typed = Password::new(&password.text);
        password.clear();
        dialog.error = None;
        if let Some(w) = &self.workers {
            w.open_identity(number, file, typed);
        }
    }

    /// Takes the signing identity the workers opened, or why they couldn't, if the dialog still
    /// waits for it. True when the view must re-run.
    pub(crate) fn apply_identities(&mut self, tx: &mut Tx) -> bool {
        let Some(w) = &self.workers else { return false };
        let mut changed = false;
        for IdentityDone { number, identity } in w.take_identities() {
            let Some(dialog) = self.overlays.sign_mut() else { continue };
            if !matches!(dialog.identity, Identity::Locked { unlocking: Some(n), .. } if n == number) {
                continue;
            }
            changed = true;
            // Typing that went on in another field meanwhile keeps the keys there.
            let typing = SignText::ALL.into_iter().any(|t| dialog.text(t).focused);
            let opened = identity.and_then(|identity| {
                let signer = pdfcore::identity_signer(&*identity);
                Ok((identity, signer.ok_or_else(|| format!("{}.", P12Error::NoCertificate))?))
            });
            match opened {
                Ok((identity, signer)) => {
                    let dates = (signer.certificate.valid_from, signer.certificate.valid_to);
                    let warning = validity_warning(dates.0, dates.1, (self.clock)().time);
                    if let Some(warning) = &warning {
                        tx.announce(warning.clone(), LiveRegion::Polite);
                    }
                    dialog.identity = Identity::Open { identity, signer, warning };
                    // What had the focus, the password field or "Unlock", goes.
                    if !typing {
                        tx.focus("sign-submit", true);
                    }
                }
                Err(why) => {
                    // Said each time: the line in the dialog stays the same on a second miss.
                    tx.announce(why.clone(), LiveRegion::Assertive);
                    dialog.error = Some(why);
                    dialog.identity = Identity::locked(!typing);
                }
            }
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
