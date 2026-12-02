//! Printing (ADR 0005): Print… (`Ctrl+P`) shows the desktop's print dialog through Rune's print
//! portal client, then sends the document as it is in memory (unsaved edits included, the dirty
//! mark left alone), cut to the pages chosen there (`pdfcore::pages_to_print`): the portals
//! ignore the page range themselves. The dialog's settings and page setup start the next print
//! of the session, without the page choice.

use rune::{PageSetup, PrintJob, PrintOptions, PrintPages, PrintPrepared, PrintSent, PrintSettings, Tx};

use crate::state::State;

/// The title of a toast saying why nothing was printed.
const COULDNT_PRINT: &str = "Couldn't print";
/// Why Print… is disabled on a system other than Linux.
const UNSUPPORTED: &str = "Printing isn't available on this system yet";
/// Why Print… is disabled on a password-protected document, whichever password opened it: the
/// print service would get the encrypted file.
const PASSWORD_PROTECTED: &str = "Printing password-protected PDFs isn't supported yet.";
/// Why Print… is disabled on an encrypted document whose permissions forbid printing.
const FORBIDDEN: &str = "This document doesn't allow printing";

/// The dialog's last choice this session, minus the pages, to start the next print from.
#[derive(Default)]
pub(crate) struct PrintMemory {
    settings: PrintSettings,
    page_setup: PageSetup,
}

impl State {
    /// Why the open document can't be printed, if it can't: on a system that can't print, when
    /// it's password-protected, or when its permissions forbid it.
    pub(crate) fn print_blocked(&self) -> Option<&'static str> {
        if !self.print_supported {
            Some(UNSUPPORTED)
        } else if self.doc.as_ref().is_some_and(|d| d.password_protected) {
            Some(PASSWORD_PROTECTED)
        } else if self.doc.as_ref().is_some_and(|d| !d.allows_printing) {
            Some(FORBIDDEN)
        } else {
            None
        }
    }

    /// Print… and `Ctrl+P`: shows the print dialog for the open document, or a toast saying why
    /// it can't be printed.
    pub(crate) fn request_print(&mut self, tx: &mut Tx) {
        if self.doc.is_none() {
            return;
        }
        // What prints is what the card shows.
        self.commit_card_text(tx);
        if let Some(why) = self.print_blocked() {
            return self.show_print_error(COULDNT_PRINT, why.to_string());
        }
        let Some(doc) = &self.doc else { return };
        let options = PrintOptions {
            title: doc.name.clone(),
            settings: self.print_memory.settings.clone(),
            page_setup: self.print_memory.page_setup.clone(),
        };
        let opened_id = doc.opened_id;
        tx.prepare_print(options, move |s: &mut State, prepared, tx| s.print_prepared(opened_id, prepared, tx));
    }

    /// The print dialog's answer, for the document opened as `opened_id`.
    fn print_prepared(&mut self, opened_id: u64, prepared: PrintPrepared, tx: &mut Tx) {
        let setup = match prepared {
            PrintPrepared::Ready(setup) => setup,
            PrintPrepared::Cancelled => return,
            PrintPrepared::NoService => {
                return self.show_print_error(COULDNT_PRINT, "No print service found (xdg-desktop-portal).".into());
            }
            PrintPrepared::Unavailable(why) => return self.show_print_error(COULDNT_PRINT, sentence(&why)),
        };
        self.print_memory =
            PrintMemory { settings: setup.settings.without_pages(), page_setup: setup.page_setup.clone() };
        let Some(doc) = self.doc.as_ref().filter(|d| d.opened_id == opened_id) else {
            let why = "Another document was opened while the print dialog showed.";
            return self.show_print_error(COULDNT_PRINT, why.into());
        };
        let name = doc.name.clone();
        let bytes = match &setup.pages {
            PrintPages::All => doc.bytes.clone(),
            PrintPages::Ranges(ranges) => {
                let ranges: Vec<_> = ranges.iter().map(|r| *r.start() as usize..=*r.end() as usize).collect();
                match pdfcore::pages_to_print(&doc.bytes, &ranges) {
                    Ok(bytes) => bytes,
                    Err(e) => return self.show_print_error(COULDNT_PRINT, e.to_string()),
                }
            }
        };
        let job = PrintJob { title: name.clone(), setup, bytes: bytes.to_vec() };
        tx.print_pdf(job, move |s: &mut State, sent, _| s.print_sent(name, sent));
    }

    /// How handing document `name` to the print service went.
    fn print_sent(&mut self, name: String, sent: PrintSent) {
        match sent {
            PrintSent::Sent => self.show_printed(name),
            PrintSent::NotConfirmed => self.show_print_unconfirmed(
                "Print not confirmed",
                format!("The print service didn't confirm {name}; check the printer's queue."),
            ),
        }
    }
}

/// Rune's reason `why` (`a print dialog is already open`) as a sentence, as the other toasts say
/// theirs.
fn sentence(why: &str) -> String {
    let mut chars = why.trim().chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}
