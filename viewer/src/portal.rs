//! Printing and mailing through the desktop (ADR 0012): the print dialog, a print job and a new
//! email, each a step asked for with a callback for its answer. One step at a time, all three
//! together: asking while one is open is refused, so a double click opens one dialog.
//!
//! In a window on Linux a step goes to the XDG desktop portal (see `client`) on a thread of its
//! own, whose answer `poll` takes ([`State::poll_portal`]). A step still open as the window closes
//! ends as canceled, and its dialog with it ([`State::end_portal_step`]). Headless, nothing is
//! asked and a step stays open: tests answer it.

#![cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "only the portal client uses some of it"))]

#[cfg(target_os = "linux")]
mod client;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use pdfcore::Bytes;
use rune::{Tx, Waker};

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
    /// What the portal knows this choice by, to print with it without asking again.
    token: Option<u32>,
}

impl PrintSetup {
    pub(crate) fn new(settings: PrintSettings, page_setup: PageSetup) -> Self {
        let pages = PrintPages::from_settings(&settings);
        Self { settings, page_setup, pages, token: None }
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
    pub(crate) bytes: Bytes,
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

/// What a new email is filled in with. Addresses the portal wouldn't take (not valid by HTML's
/// rule) are left out rather than refusing the message, and so are `cc`, `bcc` and all but the first
/// address on a portal older than version 3. The subject is cut to one line of 200 characters.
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

/// A step asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// The print dialog.
    Dialog(PrintOptions),
    /// A job going to the print service.
    Job(PrintJob),
    /// A new email.
    Email(EmailMessage),
}

/// A step's answer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Answer {
    Dialog(PrintPrepared),
    Job(PrintSent),
    Email(EmailComposed),
}

impl Step {
    /// Why no other step can start while this one is open.
    fn busy(&self) -> &'static str {
        match self {
            Step::Dialog(_) => "a print dialog is already open",
            Step::Job(_) => "a print job is being sent",
            Step::Email(_) => "an email is being composed",
        }
    }

    /// The answer when this step can't happen: `why` for a dialog or an email, and not confirmed
    /// for a job.
    fn failed(&self, why: impl Into<String>) -> Answer {
        match self {
            Step::Dialog(_) => Answer::Dialog(PrintPrepared::Unavailable(why.into())),
            Step::Job(_) => Answer::Job(PrintSent::NotConfirmed),
            Step::Email(_) => Answer::Email(EmailComposed::Unavailable(why.into())),
        }
    }

    /// The answer when this step ends before it's done: a job may have gone out.
    fn canceled(&self) -> Answer {
        match self {
            Step::Dialog(_) => Answer::Dialog(PrintPrepared::Canceled),
            Step::Job(_) => Answer::Job(PrintSent::NotConfirmed),
            Step::Email(_) => Answer::Email(EmailComposed::Canceled),
        }
    }

    /// The answer on a desktop without the service.
    fn no_service(&self) -> Answer {
        match self {
            Step::Dialog(_) => Answer::Dialog(PrintPrepared::NoService),
            Step::Job(_) => Answer::Job(PrintSent::NotConfirmed),
            Step::Email(_) => Answer::Email(EmailComposed::NoService),
        }
    }
}

/// Runs with a step's answer, which is of the step's kind.
type OnAnswer = Box<dyn FnOnce(&mut State, Answer, &mut Tx)>;

/// The one step under way, if any, and what wakes the window for its answer.
pub(crate) struct Portal {
    waker: Waker,
    open: Option<OpenStep>,
}

struct OpenStep {
    step: Step,
    on_answer: OnAnswer,
    /// None headless.
    worker: Option<Worker>,
}

/// A step's thread. Dropping it ends the step, without waiting.
struct Worker {
    /// Its answer. The thread hangs up without one if it was canceled, or stopped.
    answer: Receiver<Answer>,
    /// Has the thread end the step, and its dialog; nothing once it's done.
    cancel: Box<dyn Fn()>,
}

/// How long a closing window waits for its step's thread to have the desktop close the dialog.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

impl Worker {
    /// Runs `ask` on a thread of its own, which `cancel` ends early; `waker` runs once it's done.
    fn spawn(
        waker: Waker,
        cancel: impl Fn() + 'static,
        ask: impl FnOnce() -> Option<Answer> + Send + 'static,
    ) -> std::io::Result<Worker> {
        let (sender, answer) = mpsc::channel();
        std::thread::Builder::new().name("portal".into()).spawn(move || {
            // Hung up before the window wakes, also if `ask` panics.
            let _wake = WakeOnDrop(waker);
            let sender = sender;
            if let Some(answer) = ask() {
                let _ = sender.send(answer);
            }
        })?;
        Ok(Worker { answer, cancel: Box::new(cancel) })
    }

    /// Ends the step early, and waits until its thread is done, but not for longer than
    /// [`CLOSE_WAIT`].
    fn end(self) {
        (self.cancel)();
        let _ = self.answer.recv_timeout(CLOSE_WAIT);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        (self.cancel)();
    }
}

/// Runs the waker as it's dropped.
struct WakeOnDrop(Waker);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Portal {
    /// Answers wake the window with `waker`.
    pub(crate) fn new(waker: Waker) -> Portal {
        Portal { waker, open: None }
    }

    /// The step under way.
    #[cfg(test)]
    pub(crate) fn step(&self) -> Option<&Step> {
        self.open.as_ref().map(|o| &o.step)
    }

    /// Has a thread run `ask` for the open step, as in a window, which `cancel` ends early.
    #[cfg(test)]
    pub(crate) fn run_on_thread(
        &mut self,
        cancel: impl Fn() + 'static,
        ask: impl FnOnce() -> Option<Answer> + Send + 'static,
    ) {
        let worker = Worker::spawn(self.waker.clone(), cancel, ask).unwrap();
        self.open.as_mut().expect("a step is open").worker = Some(worker);
    }
}

/// Starts `step` with the desktop's portal.
#[cfg(target_os = "linux")]
fn start(step: &Step, waker: Waker) -> Result<Worker, String> {
    client::start(step.clone(), waker).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "linux"))]
fn start(_: &Step, _: Waker) -> Result<Worker, String> {
    Err("this isn't available on this system yet".into())
}

impl State {
    /// Shows the desktop's print dialog, started from `options`. To print, hand the choice it
    /// answers to [`State::send_print_job`].
    pub(crate) fn show_print_dialog(
        &mut self,
        options: PrintOptions,
        tx: &mut Tx,
        on_answer: impl FnOnce(&mut State, PrintPrepared, &mut Tx) + 'static,
    ) {
        self.start_portal_step(Step::Dialog(options), tx, move |s, answer, tx| {
            let Answer::Dialog(prepared) = answer else { unreachable!("a step is answered in its kind") };
            on_answer(s, prepared, tx);
        });
    }

    /// Hands `job` to the print service the reader chose in the dialog.
    pub(crate) fn send_print_job(
        &mut self,
        job: PrintJob,
        tx: &mut Tx,
        on_answer: impl FnOnce(&mut State, PrintSent, &mut Tx) + 'static,
    ) {
        self.start_portal_step(Step::Job(job), tx, move |s, answer, tx| {
            let Answer::Job(sent) = answer else { unreachable!("a step is answered in its kind") };
            on_answer(s, sent, tx);
        });
    }

    /// Opens a new email in the desktop's mail program, for the reader to finish and send.
    pub(crate) fn compose_email(
        &mut self,
        message: EmailMessage,
        tx: &mut Tx,
        on_answer: impl FnOnce(&mut State, EmailComposed, &mut Tx) + 'static,
    ) {
        self.start_portal_step(Step::Email(message), tx, move |s, answer, tx| {
            let Answer::Email(composed) = answer else { unreachable!("a step is answered in its kind") };
            on_answer(s, composed, tx);
        });
    }

    /// Starts `step`, or answers it at once with why it can't.
    fn start_portal_step(
        &mut self,
        step: Step,
        tx: &mut Tx,
        on_answer: impl FnOnce(&mut State, Answer, &mut Tx) + 'static,
    ) {
        if let Some(open) = &self.portal.open {
            let refused = step.failed(open.step.busy());
            return on_answer(self, refused, tx);
        }
        let worker = match self.headless {
            true => None,
            false => match start(&step, self.portal.waker.clone()) {
                Ok(worker) => Some(worker),
                Err(why) => return on_answer(self, step.failed(why), tx),
            },
        };
        self.portal.open = Some(OpenStep { step, on_answer: Box::new(on_answer), worker });
    }

    /// Runs the open step's callback once its answer is there. True if it was.
    pub(crate) fn poll_portal(&mut self, tx: &mut Tx) -> bool {
        let Some(OpenStep { step, worker: Some(worker), .. }) = &self.portal.open else { return false };
        let answer = match worker.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => step.failed("the request to the desktop stopped"),
        };
        self.answer_portal_step(answer, tx);
        true
    }

    /// Ends the open step, if any, with `answer`.
    pub(crate) fn answer_portal_step(&mut self, answer: Answer, tx: &mut Tx) {
        if let Some(open) = self.portal.open.take() {
            (open.on_answer)(self, answer, tx);
        }
    }

    /// Ends the open step as canceled, and has the desktop close its dialog: for a window that
    /// closes (`App::on_close`, `App::on_quit`). Waits for that, as Rune ends the process right
    /// after, without dropping anything.
    pub(crate) fn end_portal_step(&mut self, tx: &mut Tx) {
        let Some(OpenStep { step, on_answer, worker }) = self.portal.open.take() else { return };
        if let Some(worker) = worker {
            worker.end();
        }
        on_answer(self, step.canceled(), tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_wakes_once_a_steps_thread_is_done_however_it_ends() {
        type Ask = fn() -> Option<Answer>;
        let asks: [(Ask, Result<Answer, TryRecvError>); 3] = [
            (|| Some(Answer::Job(PrintSent::Sent)), Ok(Answer::Job(PrintSent::Sent))),
            (|| None, Err(TryRecvError::Disconnected)),
            (|| panic!("as the test wants"), Err(TryRecvError::Disconnected)),
        ];
        for (ask, expected) in asks {
            // The waker holds the thread up, so what's there is what the woken window finds.
            let (wake, woken) = mpsc::channel();
            let (go_on, held) = mpsc::channel::<()>();
            let held = std::sync::Mutex::new(held);
            let waker: Waker = std::sync::Arc::new(move || {
                let _ = wake.send(());
                let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(30));
            });
            let worker = Worker::spawn(waker, || (), ask).unwrap();
            woken.recv_timeout(Duration::from_secs(30)).expect("it wakes the window");
            assert_eq!(worker.answer.try_recv(), expected);
            let _ = go_on.send(());
        }
    }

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
