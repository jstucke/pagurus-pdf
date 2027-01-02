//! Mailing the form, as a form's script asks (`event.target.mailDoc`, see `form`): once the
//! script has run and no dialog shows, a new email opens in the desktop's mail program (see
//! `portal`) with the script's addresses, subject and body, and a copy of the form as it is now
//! attached: the bytes Save would write (`State::prepare_save`), encrypted as the document is,
//! unsaved changes included and the document left unsaved, as Acrobat does. The reader always sees
//! the message before it's sent (`bUI: false` is no different).
//!
//! The portal hands the mail program the copy's path, which it reads as late as sending, so
//! the copy stays: in a folder of its own, named as the document, under
//! `$XDG_RUNTIME_DIR/pagurus-pdf/mail` (which only the reader can read, and which goes at
//! logout; without it, a folder of the reader's own in the temporary folder). A copy no mail
//! program can have got (no email service, or none opened) is removed at once; a canceled one
//! stays, as the window closing mid-request answers so too, after the mail program may have it.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rune::Tx;

use crate::portal::{EmailComposed, EmailMessage, Step};
use crate::state::State;
use crate::toast::ToastContent;

/// Where copies to mail go when no other folder is set: `$XDG_RUNTIME_DIR/pagurus-pdf/mail`, or
/// a folder of the reader's own in the temporary folder without one.
pub(crate) fn default_root() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("pagurus-pdf-test-mail-{}", std::process::id()));
    #[cfg(not(test))]
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("pagurus-pdf").join("mail"),
        None => {
            let uid = own_uid().map_or_else(|_| "user".to_string(), |uid| uid.to_string());
            std::env::temp_dir().join(format!("pagurus-pdf-mail-{uid}"))
        }
    }
}

/// The user this process runs as: the owner of its `/proc/self`.
fn own_uid() -> io::Result<u32> {
    Ok(fs::metadata("/proc/self")?.uid())
}

/// Counter so copies made in the same process never pick the same folder.
static NEXT_FOLDER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` as `name` in a new folder under `root` (made if need be, readable only by the
/// reader); returns the file's path.
fn write_copy(root: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    DirBuilder::new().recursive(true).mode(0o700).create(root)?;
    // In a shared temporary folder another user may have made it first, or as a link.
    let meta = fs::symlink_metadata(root)?;
    if !meta.is_dir() || meta.uid() != own_uid()? || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!("{} isn't a folder only you can read", root.display())));
    }
    let folder = loop {
        let n = NEXT_FOLDER.fetch_add(1, Ordering::Relaxed);
        let folder = root.join(format!("{}-{n}", std::process::id()));
        match DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => break folder,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let path = folder.join(file_name(name));
    if let Err(e) = fs::write(&path, bytes) {
        let _ = fs::remove_dir_all(&folder);
        return Err(e);
    }
    Ok(path)
}

/// The document's name as a file name: no folder separators, and a name for none.
fn file_name(name: &str) -> String {
    let name: String = name.chars().map(|c| if c == '/' || c == '\0' { '_' } else { c }).collect();
    if name.is_empty() || name == "." || name == ".." { "form.pdf".into() } else { name }
}

impl State {
    /// Opens a new email with `mail`'s addresses, subject and body and a copy of the open form
    /// attached, or a toast saying why not.
    pub(crate) fn mail_form(&mut self, mail: xfa::Mail, tx: &mut Tx) {
        let Some(doc) = &self.doc else { return };
        let saving = (self.prepare_save)(&doc.bytes);
        if let pdfcore::SaveOutcome::Fallback { reason } = &saving.outcome {
            eprintln!("Mailing a copy of {} without compacting it: {reason}", doc.name);
        }
        let path = match write_copy(&self.mail_root, &doc.name, &saving.bytes) {
            Ok(path) => path,
            Err(e) => {
                return self.show_toast(ToastContent::MailFailed(format!("Couldn't write a copy of the form: {e}.")));
            }
        };
        let message = EmailMessage {
            to: mail.to,
            cc: mail.cc,
            bcc: mail.bcc,
            subject: mail.subject,
            body: mail.body,
            attachments: vec![path.clone()],
        };
        let on_answer = move |s: &mut State, composed, _: &mut Tx| s.mail_composed(&path, composed);
        self.start_portal_step(Step::Email(message, Box::new(on_answer)), tx);
    }

    /// How asking for the email with the copy at `path` went.
    fn mail_composed(&mut self, path: &Path, composed: EmailComposed) {
        let why = match composed {
            EmailComposed::Opened | EmailComposed::Canceled => return,
            EmailComposed::NoService => "No email service found (xdg-desktop-portal).".to_string(),
            EmailComposed::Unavailable(why) => crate::print::sentence(&why),
        };
        // No mail program has the copy.
        if let Some(folder) = path.parent() {
            let _ = fs::remove_dir_all(folder);
        }
        self.show_toast(ToastContent::MailFailed(why));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn copies_go_in_folders_of_their_own_readable_only_by_the_reader() {
        let root = std::env::temp_dir().join(format!("pagurus-pdf-mail-unit-{}", std::process::id()));
        let a = write_copy(&root, "form.pdf", b"one").unwrap();
        let b = write_copy(&root, "form.pdf", b"two").unwrap();
        assert_ne!(a, b, "the same name twice");
        assert_eq!(a.file_name().unwrap(), "form.pdf");
        assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), (b"one".to_vec(), b"two".to_vec()));
        for dir in [&root, &a.parent().unwrap().to_path_buf()] {
            assert_eq!(fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700, "{dir:?}");
        }
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(write_copy(&root, "form.pdf", b"three").is_err(), "a root others can read");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let link = root.with_extension("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(write_copy(&link, "form.pdf", b"four").is_err(), "a link, which another user could make");
        fs::remove_file(&link).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_document_name_is_a_file_name() {
        assert_eq!(file_name("a/b.pdf"), "a_b.pdf");
        assert_eq!(file_name(""), "form.pdf");
        assert_eq!(file_name(".."), "form.pdf");
        assert_eq!(file_name("Trip form.pdf"), "Trip form.pdf");
    }
}
