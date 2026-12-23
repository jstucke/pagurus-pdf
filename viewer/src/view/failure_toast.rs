//! Toasts at the window's bottom right: a web link that didn't open (with Copy link), a save that
//! failed or wasn't compacted, a form saved with fields flagged, pages that couldn't be inserted,
//! a file that couldn't be attached, a document that couldn't be repaired or that a repair found
//! more in, a copy of an attached file that couldn't be saved, a print: sent, or why not, a form
//! that couldn't be mailed, a document signed, or why not, or a signer's certificate that couldn't
//! be trusted. Each goes on its own after `failure_toast::TOAST_SECS`.

use rune::El;
use rune_kit::{Kit, Toast, ToastRegion};

use crate::failure_toast::ToastContent;
use crate::opener::{FailedOpen, OpenFailure};
use crate::repair::Missing;
use crate::state::State;

/// Adds the failure toast for `content` to `layer`.
pub(super) fn failure_toast(content: &ToastContent, k: &Kit, layer: &mut Vec<El>) {
    let toast = match content {
        ToastContent::Link(failed) => {
            let (title, why) = link_texts(failed);
            Toast::new("linkfailed", title)
                .icon(k, k.glyph.circle_x)
                .description(why)
                .action(k, "Copy link", true, State::copy_failed_link)
                .on_close(State::close_failure_toast)
                .build(k)
        }
        ToastContent::Save { name, error } => Toast::new("savefailed", "Couldn't save the document")
            .icon(k, k.glyph.circle_x)
            .description(format!("{name}: {error}"))
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::SavedUncompacted(name) => {
            // The title has one line; the sentence wraps in the description.
            Toast::new("saveduncompacted", name.clone())
                .description("Saved, but removed content may still be recoverable from the file.")
                .on_close(State::close_failure_toast)
                .build(k)
        }
        ToastContent::SavedWithFlags { name, note } => Toast::new("savedwithflags", name.clone())
            .description(format!("Saved. {note}"))
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Insert(why) => Toast::new("insertfailed", "Couldn't insert pages")
            .icon(k, k.glyph.circle_x)
            .description(why.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Attach(why) => Toast::new("attachfailed", "Couldn't add the file")
            .icon(k, k.glyph.circle_x)
            .description(why.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::RepairFailed => Toast::new("repairfailed", "Couldn't repair the document")
            .icon(k, k.glyph.circle_x)
            .description("It's too damaged to change.")
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Repaired(missing) => {
            let found = match missing {
                Missing::Pages(1) => "1 page that was",
                Missing::Pages(n) => &format!("{n} pages that were"),
                Missing::Other => "content that was",
            };
            Toast::new("repairedpages", "Document repaired")
                .description(format!("The repair found {found} missing. Your change wasn't made: make it again."))
                .on_close(State::close_failure_toast)
                .build(k)
        }
        ToastContent::Copy { title, why } => {
            let toast = Toast::new("copyfailed", title.clone()).icon(k, k.glyph.circle_x);
            match why {
                Some(why) => toast.description(why.clone()),
                None => toast,
            }
            .on_close(State::close_failure_toast)
            .build(k)
        }
        ToastContent::Printed(name) => Toast::new("printsent", "Sent to the printer")
            .icon(k, k.glyph.check)
            .description(name.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Mail(why) => Toast::new("mailfailed", "Couldn't email the form")
            .icon(k, k.glyph.circle_x)
            .description(why.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        // Without an icon: a check mark would say its signature is trusted.
        ToastContent::Signed(name) => Toast::new("signed", "Signed and saved as")
            .description(name.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Sign(why) => Toast::new("signfailed", "Couldn't sign the document")
            .icon(k, k.glyph.circle_x)
            .description(why.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Trust(why) => Toast::new("trustfailed", "Couldn't trust the certificate")
            .icon(k, k.glyph.circle_x)
            .description(why.clone())
            .on_close(State::close_failure_toast)
            .build(k),
        ToastContent::Print { title, why, failed } => {
            let toast = Toast::new("printfailed", *title);
            if *failed { toast.icon(k, k.glyph.circle_x) } else { toast }
                .description(why.clone())
                .on_close(State::close_failure_toast)
                .build(k)
        }
    };
    let toast = toast
        // Presses on the toast are its own: they don't select or follow links behind it.
        .on_background_press(|_: &mut State| {})
        .preserve_focus_on_press(true);
    layer.push(ToastRegion::new().toast(toast).build(k));
}

/// The toast's title, which fits on its one line, and the reason under it.
fn link_texts(failed: &FailedOpen) -> (&'static str, String) {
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
