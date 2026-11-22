//! The toast saying a web link didn't open: why, and how to fix it, in the kit's toast at the
//! window's bottom right, with Copy link (so the reader can paste the address into a browser)
//! and a close button. It goes on its own after `failure_toast::TOAST_SECS`.

use rune::El;
use rune_kit::{Kit, Toast, ToastRegion};

use crate::opener::{FailedOpen, OpenFailure};
use crate::state::State;

/// Adds the toast about `failed` to `layer`.
pub(super) fn link_toast(failed: &FailedOpen, k: &Kit, layer: &mut Vec<El>) {
    let (title, why) = texts(failed);
    let toast = Toast::new("linkfailed", title)
        .icon(k, k.glyph.circle_x)
        .description(why)
        .action(k, "Copy link", true, State::copy_failed_link)
        .on_close(State::close_failure_toast)
        .build(k)
        // Presses on the toast are its own: they don't select or follow links behind it.
        .on_background_press(|_: &mut State| {})
        .preserve_focus_on_press(true);
    layer.push(ToastRegion::new().toast(toast).build(k));
}

/// The toast's title, which fits on its one line, and the reason under it.
fn texts(failed: &FailedOpen) -> (&'static str, String) {
    const LINK: &str = "Couldn't open the link";
    const SETTINGS: &str = "Choose one in your system settings under Default Applications.";
    match &failed.failure {
        OpenFailure::NoOpener => {
            (LINK, "xdg-open is missing. Install the xdg-utils package with your system's package manager.".into())
        }
        OpenFailure::NoApp if failed.address.is_email() => {
            ("Couldn't open the email address", format!("No default email app is set. {SETTINGS}"))
        }
        OpenFailure::NoApp => (LINK, format!("No default web browser is set. {SETTINGS}")),
        OpenFailure::Other(reason) => (LINK, format!("xdg-open: {reason}.")),
        OpenFailure::Unsupported => (LINK, "Opening links isn't supported on this system yet.".into()),
    }
}
