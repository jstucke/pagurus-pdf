//! Printing and mailing through the desktop (ADR 0012): the print dialog, a print job and a new
//! email, each a step asked for with a callback for its answer. One step at a time, all three
//! together: asking while one is open is refused, so a double click opens one dialog.
//!
//! Nothing in a window starts a step yet (the XDG desktop portals' Print and Email interfaces
//! follow): there each is refused at once. Headless, a step stays open, and tests answer it.
#![cfg_attr(not(test), expect(dead_code, reason = "only the portal client makes most answers, and it follows"))]

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use rune::Tx;

use crate::state::State;

/// The print dialog's settings, GTK's `GtkPrintSettings` keys to string values (`printer`,
/// `n-copies`, `duplex`, `print-pages`, `page-ranges`, …), as the portal hands them back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PrintSettings(pub(crate) BTreeMap<String, String>);

impl PrintSettings {
    /// These settings with the page choice cleared, so a dialog started from them offers all
    /// pages again while keeping the printer, copies, duplex and the rest.
    pub(crate) fn without_pages(&self) -> Self {
        let mut settings = self.clone();
        settings.0.remove("print-pages");
        settings.0.remove("page-ranges");
        settings
    }
}

/// One page setup value: the portal's are strings (`PPDName`, `Name`, `DisplayName`,
/// `Orientation`) and numbers (`Width`, `Height` and the margins, in millimeters).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PageSetupValue {
    Text(String),
    Number(f64),
}

/// The dialog's paper and margins, kept to start the next dialog with.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PageSetup(pub(crate) BTreeMap<String, PageSetupValue>);

/// What the print dialog starts with: its title, and the settings and page setup the last one
/// returned (empty the first time).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PrintOptions {
    pub(crate) title: String,
    pub(crate) settings: PrintSettings,
    pub(crate) page_setup: PageSetup,
}

/// Which pages the reader asked for, 0-based and in the order typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrintPages {
    All,
    Ranges(Vec<RangeInclusive<u32>>),
}

impl PrintPages {
    /// From `print-pages` and `page-ranges` (`0-2,4,9-11`, 0-based). `print-pages` other than
    /// `ranges` (`all`, `current`, `selection`) is all pages, as is a range list with nothing
    /// readable in it.
    fn from_settings(settings: &PrintSettings) -> Self {
        let get = |key: &str| settings.0.get(key).map(String::as_str);
        if get("print-pages") != Some("ranges") {
            return PrintPages::All;
        }
        let page = |s: &str| s.trim().parse::<u32>().ok();
        let range = |part: &str| match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (page(a)?, page(b)?);
                Some(a.min(b)..=a.max(b))
            }
            None => page(part).map(|p| p..=p),
        };
        let ranges: Vec<_> = get("page-ranges").unwrap_or_default().split(',').filter_map(range).collect();
        if ranges.is_empty() { PrintPages::All } else { PrintPages::Ranges(ranges) }
    }
}

/// What the reader chose in the dialog.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrintSetup {
    pub(crate) settings: PrintSettings,
    pub(crate) page_setup: PageSetup,
    /// Read from `settings`.
    pub(crate) pages: PrintPages,
}

impl PrintSetup {
    pub(crate) fn new(settings: PrintSettings, page_setup: PageSetup) -> Self {
        let pages = PrintPages::from_settings(&settings);
        Self { settings, page_setup, pages }
    }
}

/// How the print dialog ended.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PrintPrepared {
    /// The reader chose to print.
    Ready(PrintSetup),
    /// The reader canceled.
    Canceled,
    /// The desktop has no print service.
    NoService,
    /// No dialog could show for another reason, and why.
    Unavailable(String),
}

/// What goes to the print service: the PDF, the job's title, and the dialog's choice.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrintJob {
    pub(crate) title: String,
    pub(crate) setup: PrintSetup,
    pub(crate) bytes: Vec<u8>,
}

/// How handing a job to the print service went; it reports nothing after that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrintSent {
    /// Handed off.
    Sent,
    /// The print service answered with an error, or couldn't be asked. KDE's answers so even
    /// when the job went through, so this doesn't mean it failed.
    NotConfirmed,
}

/// What a new email is filled in with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EmailMessage {
    pub(crate) to: Vec<String>,
    pub(crate) cc: Vec<String>,
    pub(crate) bcc: Vec<String>,
    pub(crate) subject: String,
    pub(crate) body: String,
    /// Files to attach, which must stay where they are until the message is sent.
    pub(crate) attachments: Vec<PathBuf>,
}

/// How asking for the new email went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EmailComposed {
    /// The mail program was asked to open it. Whether the reader sends it isn't reported.
    Opened,
    /// The request was canceled.
    Canceled,
    /// The desktop has no email service.
    NoService,
    /// No message could open for another reason, and why.
    Unavailable(String),
}

/// Runs with a step's answer.
type OnAnswer<A> = Box<dyn FnOnce(&mut State, A, &mut Tx)>;

/// A step asked for, and what runs with its answer.
pub(crate) enum Step {
    /// The print dialog.
    Dialog(PrintOptions, OnAnswer<PrintPrepared>),
    /// A job going to the print service.
    Job(PrintJob, OnAnswer<PrintSent>),
    /// A new email.
    Email(EmailMessage, OnAnswer<EmailComposed>),
}

impl Step {
    /// Why no other step can start while this one is open.
    fn busy(&self) -> &'static str {
        match self {
            Step::Dialog(..) => "a print dialog is already open",
            Step::Job(..) => "a print job is being sent",
            Step::Email(..) => "an email is being composed",
        }
    }

    /// Answers this step, which can't happen: `why` for a dialog or an email, and not confirmed
    /// for a job.
    fn refuse(self, why: &str, s: &mut State, tx: &mut Tx) {
        match self {
            Step::Dialog(_, on_answer) => on_answer(s, PrintPrepared::Unavailable(why.into()), tx),
            Step::Job(_, on_answer) => on_answer(s, PrintSent::NotConfirmed, tx),
            Step::Email(_, on_answer) => on_answer(s, EmailComposed::Unavailable(why.into()), tx),
        }
    }
}

impl State {
    /// Starts `step`, or answers it at once with why it can't.
    pub(crate) fn start_portal_step(&mut self, step: Step, tx: &mut Tx) {
        if let Some(open) = &self.portal_step {
            let why = open.busy();
            return step.refuse(why, self, tx);
        }
        if !self.headless {
            return step.refuse("this build can't reach the desktop's print and email services yet", self, tx);
        }
        self.portal_step = Some(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_ranges_are_read_only_when_the_reader_chose_ranges() {
        let pages = |pairs: &[(&str, &str)]| {
            PrintPages::from_settings(&PrintSettings(
                pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ))
        };
        let ranges = |typed: &str| pages(&[("print-pages", "ranges"), ("page-ranges", typed)]);
        assert_eq!(ranges("0-2,4,9-11"), PrintPages::Ranges(vec![0..=2, 4..=4, 9..=11]));
        // KDE answers with one range; spaces and a reversed range are read as meant.
        assert_eq!(ranges(" 5 - 3 , 7 "), PrintPages::Ranges(vec![3..=5, 7..=7]));
        assert_eq!(ranges("x,2,-1,"), PrintPages::Ranges(std::iter::once(2..=2).collect()));
        assert_eq!(ranges("abc"), PrintPages::All, "nothing readable");
        assert_eq!(pages(&[("print-pages", "all"), ("page-ranges", "0-2")]), PrintPages::All, "left over from before");
        assert_eq!(pages(&[("print-pages", "current")]), PrintPages::All);
        assert_eq!(pages(&[]), PrintPages::All);
    }
}
