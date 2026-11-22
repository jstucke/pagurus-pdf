//! Error toasts at the bottom right of the window: a web address that didn't open (with Copy
//! link), or a document that couldn't be saved. Each stays for [`TOAST_SECS`] unless closed
//! first. Drawn by `view::failure_toast`.

use std::time::Duration;

use rune::Tx;

use crate::opener::FailedOpen;
use crate::state::State;

/// Seconds the toast shows, unless it's closed first.
pub(crate) const TOAST_SECS: f64 = 10.0;

/// What the error toast reports.
pub(crate) enum ToastContent {
    FailedLink(FailedOpen),
    FailedSave { name: String, error: String },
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
        self.failure_toast =
            Some(FailureToast { content: ToastContent::FailedSave { name, error }, until: self.now + TOAST_SECS });
    }

    /// Dismisses a save-error toast after a later save succeeds.
    pub(crate) fn clear_save_error(&mut self) {
        if matches!(&self.failure_toast, Some(FailureToast { content: ToastContent::FailedSave { .. }, .. })) {
            self.failure_toast = None;
        }
    }

    /// From `poll`: shows the toast for the last failure the openers reported, and takes any
    /// failure toast away when its time is up. True if the toast changed.
    pub(crate) fn poll_failure_toast(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(failed) = self.failed_opens.take().last() {
            self.failure_toast =
                Some(FailureToast { content: ToastContent::FailedLink(failed), until: self.now + TOAST_SECS });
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
        if let Some(FailureToast { content: ToastContent::FailedLink(failed), .. }) = self.failure_toast.take() {
            tx.copy(failed.address.as_str().to_string());
        }
    }

    /// The toast's close button.
    pub(crate) fn close_failure_toast(&mut self) {
        self.failure_toast = None;
    }
}
