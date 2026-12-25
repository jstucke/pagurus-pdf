//! Toasts at the window's bottom right: the words and the look of each [`ToastContent`].

use rune::El;
use rune_kit::{Kit, Toast, ToastRegion};

use crate::opener::{FailedOpen, OpenFailure};
use crate::repair::Missing;
use crate::state::State;
use crate::toast::ToastContent;

/// Adds the toast for `content` to `layer`.
pub(super) fn toast(content: &ToastContent, k: &Kit, layer: &mut Vec<El>) {
    // The title has one line; what's under it wraps.
    let says = |key: &str, title: &str, text: &str| Toast::new(key, title).description(text);
    let failed = |key: &str, title: &str, why: &str| says(key, title, why).icon(k, k.glyph.circle_x);
    let toast = match content {
        ToastContent::LinkFailed(link) => {
            let (title, why) = link_texts(link);
            failed("linkfailed", title, &why).action(k, "Copy link", true, State::copy_failed_link)
        }
        ToastContent::SaveFailed { name, why } => {
            failed("savefailed", "Couldn't save the document", &format!("{name}: {why}"))
        }
        ToastContent::SavedUncompacted(name) => {
            says("saveduncompacted", name, "Saved, but removed content may still be recoverable from the file.")
        }
        ToastContent::SavedWithFlags { name, note } => says("savedwithflags", name, &format!("Saved. {note}")),
        ToastContent::InsertFailed(why) => failed("insertfailed", "Couldn't insert pages", why),
        ToastContent::AttachFailed(why) => failed("attachfailed", "Couldn't add the file", why),
        ToastContent::RepairFailed => {
            failed("repairfailed", "Couldn't repair the document", "It's too damaged to change.")
        }
        ToastContent::Repaired(missing) => {
            let found = match missing {
                Missing::Pages(1) => "1 page that was",
                Missing::Pages(n) => &format!("{n} pages that were"),
                Missing::Other => "content that was",
            };
            let text = format!("The repair found {found} missing. Your change wasn't made: make it again.");
            says("repairedpages", "Document repaired", &text)
        }
        ToastContent::AttachedUnreadable(name) => {
            Toast::new("copyfailed", format!("Couldn't read {name} from the document")).icon(k, k.glyph.circle_x)
        }
        ToastContent::CopyFailed { name, why } => failed("copyfailed", &format!("Couldn't save a copy of {name}"), why),
        ToastContent::Printed(name) => says("printsent", "Sent to the printer", name).icon(k, k.glyph.check),
        ToastContent::PrintFailed(why) => failed("printfailed", "Couldn't print", why),
        ToastContent::PrintUnconfirmed(name) => says(
            "printfailed",
            "Print not confirmed",
            &format!("The print service didn't confirm {name}; check the printer's queue."),
        ),
        ToastContent::MailFailed(why) => failed("mailfailed", "Couldn't email the form", why),
        // Without an icon: a check mark would say its signature is trusted.
        ToastContent::Signed(name) => says("signed", "Signed and saved as", name),
        ToastContent::SignFailed(why) => failed("signfailed", "Couldn't sign the document", why),
        ToastContent::TrustFailed(why) => failed("trustfailed", "Couldn't trust the certificate", why),
    };
    let toast = toast
        .on_close(State::close_toast)
        .build(k)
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
