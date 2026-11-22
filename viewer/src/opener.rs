//! Opening web addresses outside the viewer, in the system's browser or email app.
//!
//! The viewer runs the system's opener itself rather than Rune's `Tx::open_url`, which never
//! waits for it and only prints failures, so that the reader can be told why a link didn't open.
//! It sits behind [`Opener`], so tests record what would open instead, and fail as they choose.
//! An opener reports a failure through a [`Report`], from any thread, into [`FailedOpens`];
//! `poll` takes it from there for the toast (see `failure_toast`).

use std::sync::mpsc::{Receiver, Sender, TryIter, channel};

use pdfcore::WebAddress;
use rune::Waker;

use crate::state::State;

/// Opens web addresses.
pub(crate) trait Opener {
    /// Starts opening `address` in the app the system has for it, without waiting for that. A
    /// failure goes to `report`, maybe later and from another thread.
    fn open(&self, address: &WebAddress, report: &Report);
}

/// Why a web address didn't open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpenFailure {
    /// The system has no `xdg-open` (xdg-utils isn't installed).
    NoOpener,
    /// The system has no app set for the address: no default web browser, or no default email
    /// app (`xdg-open`'s exit status 3).
    NoApp,
    /// Anything else: `xdg-open`'s reason, or its exit code.
    Other(String),
    /// This system can't open links yet (only Linux can).
    #[cfg_attr(all(target_os = "linux", not(test)), expect(dead_code, reason = "made only off Linux"))]
    Unsupported,
}

/// A web address that didn't open, and why.
#[derive(Debug)]
pub(crate) struct FailedOpen {
    pub(crate) address: WebAddress,
    pub(crate) failure: OpenFailure,
}

/// Where openers report failures: the queue of [`FailedOpens`], and the waker that has it read.
#[derive(Clone)]
pub(crate) struct Report {
    sender: Sender<FailedOpen>,
    waker: Waker,
}

impl Report {
    /// `address` didn't open, for the reason `failure`.
    pub(crate) fn failed(&self, address: WebAddress, failure: OpenFailure) {
        // The app owns the receiver for as long as it runs; nothing to do once it's gone.
        if self.sender.send(FailedOpen { address, failure }).is_ok() {
            (self.waker)();
        }
    }
}

/// The failures openers report: the [`Report`] they're handed, and the queue it fills.
pub(crate) struct FailedOpens {
    report: Report,
    queue: Receiver<FailedOpen>,
}

impl FailedOpens {
    /// Reports that wake the window with `waker`.
    pub(crate) fn new(waker: Waker) -> FailedOpens {
        let (sender, queue) = channel();
        FailedOpens { report: Report { sender, waker }, queue }
    }

    /// The failures reported since the last call, oldest first.
    pub(crate) fn take(&self) -> TryIter<'_, FailedOpen> {
        self.queue.try_iter()
    }
}

/// The system's opener: `xdg-open` on Linux, on a background thread that waits for it, so a slow
/// start doesn't hold up the window. Other systems don't open links yet.
pub(crate) struct SystemOpener {
    /// The opener to run: `xdg-open`, except in this module's tests.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "run only on Linux"))]
    program: &'static str,
}

impl SystemOpener {
    pub(crate) fn new() -> SystemOpener {
        SystemOpener { program: "xdg-open" }
    }
}

impl Opener for SystemOpener {
    #[cfg(target_os = "linux")]
    fn open(&self, address: &WebAddress, report: &Report) {
        let (program, address, report) = (self.program, address.clone(), report.clone());
        std::thread::spawn(move || {
            let status =
                std::process::Command::new(program).arg(address.as_str()).stdin(std::process::Stdio::null()).status();
            if let Some(failure) = failure(status) {
                report.failed(address, failure);
            }
        });
    }

    #[cfg(not(target_os = "linux"))]
    fn open(&self, address: &WebAddress, report: &Report) {
        report.failed(address.clone(), OpenFailure::Unsupported);
    }
}

/// What went wrong running `xdg-open`, from how it ended; None if it opened the address.
#[cfg(target_os = "linux")]
fn failure(status: std::io::Result<std::process::ExitStatus>) -> Option<OpenFailure> {
    match status {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(OpenFailure::NoOpener),
        Err(e) => Some(OpenFailure::Other(e.to_string())),
        Ok(s) if s.success() => None,
        // xdg-open: "A required tool could not be found", which is the app for the address.
        Ok(s) if s.code() == Some(3) => Some(OpenFailure::NoApp),
        Ok(s) => Some(OpenFailure::Other(s.code().map_or_else(|| s.to_string(), |c| format!("exit code {c}")))),
    }
}

/// For headless runs (`--snap`, `--script`), which mustn't start a browser: says on stderr what
/// it would open.
pub(crate) struct HeadlessOpener;

impl Opener for HeadlessOpener {
    fn open(&self, address: &WebAddress, _: &Report) {
        eprintln!("would open {}", address.as_str());
    }
}

impl State {
    /// Opens `address` outside the viewer; a failure comes back to `failed_opens`.
    pub(crate) fn open_address(&self, address: &WebAddress) {
        self.opener.open(address, &self.failed_opens.report);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::time::Duration;

    use super::*;

    /// What `program`, run as the system's opener on a web address, reports.
    fn reported(program: &'static str) -> Option<OpenFailure> {
        let FailedOpens { report, queue } = FailedOpens::new(std::sync::Arc::new(|| {}));
        let address = WebAddress::new("https://example.com/").unwrap();
        SystemOpener { program }.open(&address, &report);
        drop(report);
        // Disconnected once the opener's thread is done with its copy of the report.
        queue.recv_timeout(Duration::from_secs(10)).ok().map(|f| f.failure)
    }

    #[test]
    fn an_opener_that_isnt_there_is_reported_as_missing() {
        assert_eq!(reported("/nonexistent/xdg-open"), Some(OpenFailure::NoOpener));
    }

    #[test]
    fn an_opener_that_fails_is_reported_with_its_exit_code() {
        assert_eq!(reported("false"), Some(OpenFailure::Other("exit code 1".into())));
    }

    #[test]
    fn an_opener_that_succeeds_reports_nothing() {
        assert_eq!(reported("true"), None);
    }
}
