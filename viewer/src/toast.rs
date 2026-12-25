//! Toasts at the bottom right of the window: how something went, mostly that it failed (see
//! [`ToastContent`]). One shows at a time, for [`TOAST_SECS`] unless it's closed first. `view::toast`
//! draws it and has its words, but for the reasons things failed.

use std::time::Duration;

use rune::Tx;

use crate::opener::FailedOpen;
use crate::repair::Missing;
use crate::state::State;

/// Seconds a toast shows, unless it's closed first.
pub(crate) const TOAST_SECS: f64 = 10.0;

/// What a toast reports.
pub(crate) enum ToastContent {
    /// A web address didn't open. This toast has a button besides, Copy link.
    LinkFailed(FailedOpen),
    /// The document `name` couldn't be saved: why.
    SaveFailed { name: String, why: String },
    /// The document `name` was saved, but with its incremental bytes: the compacted rewrite
    /// didn't hold the same content. What was removed may still be recoverable from it.
    SavedUncompacted(String),
    /// The form `name` was saved with fields flagged (required ones empty, values that don't
    /// fit): what the flags say.
    SavedWithFlags { name: String, note: String },
    /// Pages couldn't be inserted: why, naming the file if it's one of them.
    InsertFailed(String),
    /// A file couldn't be attached: why, naming the file if it's the reason.
    AttachFailed(String),
    /// A document that has to be repaired before it takes edits couldn't be.
    RepairFailed,
    /// The document was repaired, but the change it was for wasn't made: the repair found this, which
    /// didn't show before.
    Repaired(Missing),
    /// The attached file of this name couldn't be read from the document, to save a copy of it.
    AttachedUnreadable(String),
    /// A copy of the attached file `name` couldn't be saved: why.
    CopyFailed { name: String, why: String },
    /// A print job was handed to the print service: the document's name.
    Printed(String),
    /// A print didn't happen: why.
    PrintFailed(String),
    /// The print service didn't confirm a job, which may still print: the document's name. Not
    /// shown as a failure: KDE's doesn't confirm even jobs that print.
    PrintUnconfirmed(String),
    /// A form couldn't be mailed: why.
    MailFailed(String),
    /// The document was signed and the signed copy saved, under this name.
    Signed(String),
    /// The document couldn't be signed: why.
    SignFailed(String),
    /// A signer's certificate couldn't be trusted: why.
    TrustFailed(String),
}

/// The toast showing.
pub(crate) struct Toast {
    pub(crate) content: ToastContent,
    /// When it goes (`State::now`).
    until: f64,
}

impl State {
    /// Shows the toast reporting `content`, in place of any other.
    pub(crate) fn show_toast(&mut self, content: ToastContent) {
        self.toast = Some(Toast { content, until: self.now + TOAST_SECS });
    }

    /// Takes the toast away if it's one that `outdated` says no longer applies, as after a later try
    /// that succeeded.
    pub(crate) fn clear_toast(&mut self, outdated: fn(&ToastContent) -> bool) {
        self.toast.take_if(|toast| outdated(&toast.content));
    }

    /// From `poll`: shows the toast for the last failure the openers reported, and takes any
    /// toast away when its time is up. True if the toast changed.
    pub(crate) fn poll_toast(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(failed) = self.failed_opens.take().last() {
            self.show_toast(ToastContent::LinkFailed(failed));
            changed = true;
        }
        if let Some(toast) = &self.toast {
            let left = toast.until - self.now;
            if left <= 0.0 {
                self.toast = None;
                return true;
            }
            tx.wake_after(Duration::from_secs_f64(left));
        }
        changed
    }

    /// The toast's Copy link: copies the address that didn't open, and closes the toast.
    pub(crate) fn copy_failed_link(&mut self, tx: &mut Tx) {
        if let Some(Toast { content: ToastContent::LinkFailed(failed), .. }) = self.toast.take() {
            tx.copy(failed.address.as_str().to_string());
        }
    }

    /// The toast's close button.
    pub(crate) fn close_toast(&mut self) {
        self.toast = None;
    }
}
