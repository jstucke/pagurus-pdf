//! Toasts at the bottom right of the window, mostly about what failed: a web address that didn't
//! open (with Copy link), a document that couldn't be saved or was saved without compacting it (or
//! a form saved with fields flagged), pages that couldn't be inserted, a file that couldn't be
//! attached, a copy of an attached file that couldn't be saved, a print: sent, or why not, a form
//! that couldn't be mailed, a document that couldn't be repaired or that a repair found more
//! pages in, a document signed, or why not, or a signer's certificate that couldn't be trusted. Each
//! stays for [`TOAST_SECS`] unless closed first. Drawn by `view::failure_toast`.

use std::time::Duration;

use rune::Tx;

use crate::opener::FailedOpen;
use crate::repair::Missing;
use crate::state::State;

/// Seconds the toast shows, unless it's closed first.
pub(crate) const TOAST_SECS: f64 = 10.0;

/// What the error toast reports.
pub(crate) enum ToastContent {
    Link(FailedOpen),
    Save {
        name: String,
        error: String,
    },
    /// The document `name` was saved, but with its incremental bytes: the compacted rewrite
    /// didn't hold the same content.
    SavedUncompacted(String),
    /// The form `name` was saved with fields flagged (required ones empty, values that don't
    /// fit): what the flags say.
    SavedWithFlags {
        name: String,
        note: String,
    },
    /// Pages couldn't be inserted: why, naming the file if it's one of them.
    Insert(String),
    /// A file couldn't be attached: why, naming the file if it's the reason.
    Attach(String),
    /// A document that has to be repaired before it takes edits couldn't be.
    RepairFailed,
    /// The document was repaired, but the change it was for wasn't made: the repair found this, which
    /// didn't show before.
    Repaired(Missing),
    /// A copy of an attached file couldn't be saved: what failed, and why if there's more to say.
    Copy {
        title: String,
        why: Option<String>,
    },
    /// A print job was handed to the print service: the document's name.
    Printed(String),
    /// A print didn't happen, or the print service didn't confirm it: what, and why. Shown
    /// without the error icon when `failed` is false: KDE's print service doesn't confirm even
    /// jobs that print.
    Print {
        title: &'static str,
        why: String,
        failed: bool,
    },
    /// A form couldn't be mailed: why.
    Mail(String),
    /// The document was signed and the signed copy saved, under this name.
    Signed(String),
    /// The document couldn't be signed: why.
    Sign(String),
    /// A signer's certificate couldn't be trusted: why.
    Trust(String),
}

/// The error toast showing at the bottom right.
pub(crate) struct FailureToast {
    pub(crate) content: ToastContent,
    /// When it goes (`State::now`).
    until: f64,
}

impl State {
    /// Shows a toast explaining why saving `name` failed.
    pub(crate) fn show_save_error(&mut self, name: String, error: String) {
        self.show_toast(ToastContent::Save { name, error });
    }

    /// Shows a toast saying `name` was saved, but what was removed may still be recoverable from
    /// it.
    pub(crate) fn show_saved_uncompacted(&mut self, name: String) {
        self.show_toast(ToastContent::SavedUncompacted(name));
    }

    /// Shows a toast saying form `name` was saved with fields flagged, as `note` says.
    pub(crate) fn show_saved_with_flags(&mut self, name: String, note: String) {
        self.show_toast(ToastContent::SavedWithFlags { name, note });
    }

    /// Shows the toast reporting `content`, for [`TOAST_SECS`].
    fn show_toast(&mut self, content: ToastContent) {
        self.failure_toast = Some(FailureToast { content, until: self.now + TOAST_SECS });
    }

    /// Shows a toast explaining why pages couldn't be inserted.
    pub(crate) fn show_insert_error(&mut self, why: String) {
        self.show_toast(ToastContent::Insert(why));
    }

    /// Shows a toast explaining why a file couldn't be attached.
    pub(crate) fn show_attach_error(&mut self, why: String) {
        self.show_toast(ToastContent::Attach(why));
    }

    /// Shows a toast saying the document couldn't be repaired.
    pub(crate) fn show_repair_failed(&mut self) {
        self.show_toast(ToastContent::RepairFailed);
    }

    /// Shows a toast saying the repair found what was `missing`, so the change wasn't made.
    pub(crate) fn show_repaired(&mut self, missing: Missing) {
        self.show_toast(ToastContent::Repaired(missing));
    }

    /// Dismisses the toast of a file that couldn't be attached, after one is.
    pub(crate) fn clear_attach_error(&mut self) {
        if matches!(&self.failure_toast, Some(FailureToast { content: ToastContent::Attach(_), .. })) {
            self.failure_toast = None;
        }
    }

    /// Shows a toast saying a copy of an attached file couldn't be saved: `title`, and `why`.
    pub(crate) fn show_copy_error(&mut self, title: String, why: Option<String>) {
        self.show_toast(ToastContent::Copy { title, why });
    }

    /// Shows a toast saying document `name` went to the printer.
    pub(crate) fn show_printed(&mut self, name: String) {
        self.show_toast(ToastContent::Printed(name));
    }

    /// Shows a toast saying a print didn't happen or wasn't confirmed: `title`, and `why`.
    pub(crate) fn show_print_error(&mut self, title: &'static str, why: String) {
        self.show_toast(ToastContent::Print { title, why, failed: true });
    }

    /// Shows a toast saying why a form couldn't be mailed.
    pub(crate) fn show_mail_error(&mut self, why: String) {
        self.show_toast(ToastContent::Mail(why));
    }

    /// Shows a toast saying the signed copy was saved as `name`.
    pub(crate) fn show_signed(&mut self, name: String) {
        self.show_toast(ToastContent::Signed(name));
    }

    /// Shows a toast saying why the document wasn't signed.
    pub(crate) fn show_sign_error(&mut self, why: String) {
        self.show_toast(ToastContent::Sign(why));
    }

    /// Shows a toast saying why a signer's certificate couldn't be trusted.
    pub(crate) fn show_trust_error(&mut self, why: String) {
        self.show_toast(ToastContent::Trust(why));
    }

    /// Shows a toast saying the print service didn't confirm a job, which may still print:
    /// `title`, and `why`.
    pub(crate) fn show_print_unconfirmed(&mut self, title: &'static str, why: String) {
        self.show_toast(ToastContent::Print { title, why, failed: false });
    }

    /// Dismisses the toast of a signer's certificate that couldn't be trusted, after one is.
    pub(crate) fn clear_trust_error(&mut self) {
        if matches!(&self.failure_toast, Some(FailureToast { content: ToastContent::Trust(_), .. })) {
            self.failure_toast = None;
        }
    }

    /// Dismisses the toast of a copy that couldn't be saved, after one is.
    pub(crate) fn clear_copy_error(&mut self) {
        if matches!(&self.failure_toast, Some(FailureToast { content: ToastContent::Copy { .. }, .. })) {
            self.failure_toast = None;
        }
    }

    /// Dismisses a save-error toast, or one saying a save wasn't compacted, after a later save
    /// succeeds.
    pub(crate) fn clear_save_error(&mut self) {
        if matches!(
            &self.failure_toast,
            Some(FailureToast {
                content: ToastContent::Save { .. }
                    | ToastContent::SavedUncompacted(_)
                    | ToastContent::SavedWithFlags { .. },
                ..
            })
        ) {
            self.failure_toast = None;
        }
    }

    /// From `poll`: shows the toast for the last failure the openers reported, and takes any
    /// failure toast away when its time is up. True if the toast changed.
    pub(crate) fn poll_failure_toast(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(failed) = self.failed_opens.take().last() {
            self.failure_toast =
                Some(FailureToast { content: ToastContent::Link(failed), until: self.now + TOAST_SECS });
            changed = true;
        }
        if let Some(toast) = &self.failure_toast {
            let left = toast.until - self.now;
            if left <= 0.0 {
                self.failure_toast = None;
                return true;
            }
            tx.wake_after(Duration::from_secs_f64(left));
        }
        changed
    }

    /// The toast's Copy link: copies the address that didn't open, and closes the toast.
    pub(crate) fn copy_failed_link(&mut self, tx: &mut Tx) {
        if let Some(FailureToast { content: ToastContent::Link(failed), .. }) = self.failure_toast.take() {
            tx.copy(failed.address.as_str().to_string());
        }
    }

    /// The toast's close button.
    pub(crate) fn close_failure_toast(&mut self) {
        self.failure_toast = None;
    }
}
