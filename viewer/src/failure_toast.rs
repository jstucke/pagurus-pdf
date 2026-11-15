//! The toast saying a web address didn't open, and why: it shows the last failure the openers
//! reported (see `opener`), for [`TOAST_SECS`] unless it's closed first; its Copy link copies
//! the address. Drawn by `view::link_toast`.

use std::time::Duration;

use rune::Tx;

use crate::opener::FailedOpen;
use crate::state::State;

/// Seconds the toast shows, unless it's closed first.
pub(crate) const TOAST_SECS: f64 = 10.0;

/// The toast about a web address that didn't open.
pub(crate) struct FailureToast {
    pub(crate) failed: FailedOpen,
    /// When it goes (`State::now`).
    until: f64,
}

impl State {
    /// From `poll`: shows the toast for the last failure the openers reported, and takes it away
    /// when its time is up. True if the toast changed.
    pub(crate) fn take_failed_opens(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(failed) = self.failed_opens.take().last() {
            self.failure_toast = Some(FailureToast { failed, until: self.now + TOAST_SECS });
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
        if let Some(toast) = self.failure_toast.take() {
            tx.copy(toast.failed.address.as_str().to_string());
        }
    }

    /// The toast's close button.
    pub(crate) fn close_failure_toast(&mut self) {
        self.failure_toast = None;
    }
}
