//! Background work: rendering, thumbnails and text extraction off the UI thread, and checking
//! the document's signatures.
//!
//! The UI posts the jobs it wants, most urgent first, with [`Workers::submit`], which replaces
//! whatever hadn't started yet, so scrolling through a long document never builds a backlog.
//! A finished render goes straight into the page's `rune::Pixels` (which wakes the window
//! itself); finished text layers, with the page's links and comments, wait in [`Workers::take_texts`] and
//! the waker runs `poll`.
//!
//! A signature check ([`Workers::check_signatures`]) runs on a thread of its own, as it's asked
//! for only as a document opens and after a save, and mustn't wait behind pages (nor be dropped
//! as the next scroll replaces them). Its result waits in [`Workers::take_signatures`]. So does
//! opening a .p12 file ([`Workers::open_identity`]), whose result waits in
//! [`Workers::take_identities`].
//!
//! Headless runs (`--snap`, `--script`, ...) use [`Workers::sync`]: no threads, and `poll` does the
//! work in [`Workers::run_pending`], so snapshots are deterministic.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use pdfcore::{Bytes, Comment, Document, Link, P12Error, P12Identity, Renderer, Signature, TextPage};
use rune::{Pixels, Waker};

use crate::password::Password;
use crate::sign::{self, NotOpened};
use crate::trusted;

pub enum Job {
    Render {
        page: usize,
        scale: f32,
        pixels: Pixels,
    },
    /// A page's thumbnail: a render into the thumbnail's own image.
    Thumb {
        page: usize,
        scale: f32,
        pixels: Pixels,
    },
    Text {
        page: usize,
    },
}

/// What a job makes of its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Render,
    Thumb,
    Text,
}

impl Job {
    /// What the job is for, ignoring the scale.
    fn key(&self) -> (usize, Kind) {
        match self {
            Job::Render { page, .. } => (*page, Kind::Render),
            Job::Thumb { page, .. } => (*page, Kind::Thumb),
            Job::Text { page } => (*page, Kind::Text),
        }
    }
}

/// A page's finished text layer, and its links and comments, read with it.
pub struct TextDone {
    pub doc: u64,
    pub page: usize,
    /// `None` if extraction failed.
    pub text: Option<Arc<TextPage>>,
    /// Empty if reading them failed.
    pub links: Vec<Link>,
    /// The comments that react; empty if reading them failed.
    pub comments: Vec<Comment>,
}

/// A .p12 file opened, or not.
pub struct IdentityDone {
    /// The attempt's number, as [`Workers::open_identity`] was given it.
    pub number: u64,
    /// The signing identity, or why the file doesn't open.
    pub identity: Result<Box<P12Identity>, NotOpened>,
}

/// A signature check to run.
pub struct SignatureCheck {
    /// Its number, which its result has too.
    pub number: u64,
    /// The document, and the password it opens with.
    pub bytes: Bytes,
    pub password: Password,
    /// The folder of the reader's trusted certificates, read when it runs (see `trusted`).
    pub trusted: Option<PathBuf>,
}

/// A finished signature check.
pub struct SignaturesDone {
    /// The check's number, as [`Workers::check_signatures`] was given it.
    pub check: u64,
    /// The document's signatures, checked; None if the check failed (the document didn't open,
    /// or reading its signatures panicked).
    pub signatures: Option<Vec<Signature>>,
}

#[derive(Default)]
struct Queue {
    doc: Option<(u64, Bytes, Password)>,
    jobs: VecDeque<Job>,
    /// Jobs a thread is working on now, with their document; a resubmission skips them.
    running: Vec<(u64, (usize, Kind))>,
    texts: Vec<TextDone>,
    /// Headless: the signature check asked for, which [`Workers::run_pending`] runs.
    check: Option<SignatureCheck>,
    /// Finished signature checks.
    checked: Vec<SignaturesDone>,
    /// Headless: the .p12 files to open, which [`Workers::run_pending`] opens.
    identity_files: Vec<(u64, PathBuf, Password)>,
    /// The .p12 files opened, or not.
    identities: Vec<IdentityDone>,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    /// A .p12 file was opened, or not.
    identity_ready: Condvar,
    waker: Waker,
}

impl Shared {
    fn new(waker: Waker) -> Arc<Shared> {
        Arc::new(Shared { queue: Mutex::default(), ready: Condvar::new(), identity_ready: Condvar::new(), waker })
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        // A panicking job is caught before it can poison the lock; recover anyway.
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Workers {
    shared: Arc<Shared>,
    threaded: bool,
}

impl Workers {
    /// `threads` background threads.
    pub fn spawn(waker: Waker, threads: usize) -> Workers {
        let shared = Shared::new(waker);
        for i in 0..threads.max(1) {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name(format!("pdf-render-{i}"))
                .spawn(move || worker(&shared))
                .expect("spawning a render thread");
        }
        Workers { shared, threaded: true }
    }

    /// No threads: jobs run when [`Workers::run_pending`] is called.
    pub fn sync(waker: Waker) -> Workers {
        Workers { shared: Shared::new(waker), threaded: false }
    }

    /// Switch to another document, which opens with `password`; drops the old one's pending
    /// jobs and results.
    pub fn set_document(&self, id: u64, bytes: Bytes, password: Password) {
        let mut q = self.shared.lock();
        q.doc = Some((id, bytes, password));
        q.jobs.clear();
        q.texts.clear();
        // `running` keeps the old document's jobs until they finish: each removes only its own.
    }

    /// Replace the jobs that haven't started with `jobs`, most urgent first. Jobs for a page
    /// that is already being worked on (at any scale) are left out, so one page never renders
    /// twice at once and an older render can't land over a newer one. Returns how many were left
    /// out: the caller must submit those again once the running ones finish.
    pub fn submit(&self, jobs: Vec<Job>) -> usize {
        let mut q = self.shared.lock();
        let busy = running_keys(&q);
        let total = jobs.len();
        q.jobs = jobs.into_iter().filter(|j| !busy.contains(&j.key())).collect();
        let skipped = total - q.jobs.len();
        drop(q);
        self.shared.ready.notify_all();
        skipped
    }

    /// Tests: pretend a thread started rendering `page` of the current document.
    #[cfg(test)]
    pub fn start_render_for_test(&self, page: usize) {
        let mut q = self.shared.lock();
        let id = q.doc.as_ref().expect("a document").0;
        q.running.push((id, (page, Kind::Render)));
    }

    /// Tests: the pretend render of `page` finished.
    #[cfg(test)]
    pub fn finish_render_for_test(&self, page: usize) {
        let mut q = self.shared.lock();
        let id = q.doc.as_ref().expect("a document").0;
        finish(&mut q, (id, (page, Kind::Render)));
    }

    pub fn take_texts(&self) -> Vec<TextDone> {
        std::mem::take(&mut self.shared.lock().texts)
    }

    /// Runs `check`: on a thread of its own, or headless in [`Workers::run_pending`]. The result
    /// lands in [`Workers::take_signatures`], and wakes the window.
    pub fn check_signatures(&self, check: SignatureCheck) {
        if !self.threaded {
            self.shared.lock().check = Some(check);
            return;
        }
        let number = check.number;
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new().name("pdf-signatures".into()).spawn(move || {
            let done = check_signatures(check);
            shared.lock().checked.push(done);
            (shared.waker)();
        });
        if spawned.is_err() {
            self.shared.lock().checked.push(SignaturesDone { check: number, signatures: None });
            (self.shared.waker)();
        }
    }

    pub fn take_signatures(&self) -> Vec<SignaturesDone> {
        std::mem::take(&mut self.shared.lock().checked)
    }

    /// Opens the .p12 file `file` with `password`, as attempt `number`: on a thread of its own, as
    /// it may ask for millions of rounds of key derivation, or headless in
    /// [`Workers::run_pending`]. The result lands in [`Workers::take_identities`], and wakes the
    /// window.
    pub fn open_identity(&self, number: u64, file: PathBuf, password: Password) {
        if !self.threaded {
            self.shared.lock().identity_files.push((number, file, password));
            return;
        }
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new().name("p12-open".into()).spawn(move || {
            let done = open_identity(number, &file, password);
            shared.lock().identities.push(done);
            shared.identity_ready.notify_all();
            (shared.waker)();
        });
        if let Err(e) = spawned {
            let identity = Err(NotOpened::Other(format!("Couldn't open the file: {e}")));
            self.shared.lock().identities.push(IdentityDone { number, identity });
            (self.shared.waker)();
        }
    }

    /// Waits up to `most` for the result of attempt `number` to open a .p12 file; not at all
    /// headless.
    pub fn wait_for_identity(&self, number: u64, most: Duration) {
        if self.threaded {
            let waits = |q: &mut Queue| q.identities.iter().all(|done| done.number != number);
            drop(self.shared.identity_ready.wait_timeout_while(self.shared.lock(), most, waits));
        }
    }

    pub fn take_identities(&self) -> Vec<IdentityDone> {
        std::mem::take(&mut self.shared.lock().identities)
    }

    /// Run every queued job on this thread (sync mode only).
    pub fn run_pending(&self) {
        if self.threaded {
            return;
        }
        let (doc, jobs, check, identity_files) = {
            let mut q = self.shared.lock();
            (q.doc.clone(), std::mem::take(&mut q.jobs), q.check.take(), std::mem::take(&mut q.identity_files))
        };
        for (number, file, password) in identity_files {
            let done = open_identity(number, &file, password);
            self.shared.lock().identities.push(done);
        }
        if let Some(check) = check {
            let done = check_signatures(check);
            self.shared.lock().checked.push(done);
        }
        let Some((id, bytes, password)) = doc else { return };
        // Opening takes a while with AES-256, and this runs every frame.
        if jobs.is_empty() {
            return;
        }
        let Ok(doc) = Document::open_with_password(bytes, password.as_str()) else { return };
        let renderer = doc.renderer();
        for job in jobs {
            if let Some(done) = run(&doc, &renderer, id, job) {
                self.shared.lock().texts.push(done);
            }
        }
    }
}

/// The threads outlive the workers, waiting; the document and its password go.
impl Drop for Workers {
    fn drop(&mut self) {
        let mut q = self.shared.lock();
        q.doc = None;
        q.jobs.clear();
        q.check = None;
        q.identity_files.clear();
        q.identities.clear();
    }
}

fn worker(shared: &Shared) {
    loop {
        // Wait for a document with work to do.
        let (id, bytes, password) = {
            let mut q = shared.lock();
            loop {
                if let (Some(doc), false) = (&q.doc, q.jobs.is_empty()) {
                    break doc.clone();
                }
                q = shared.ready.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Ok(doc) = Document::open_with_password(bytes, password.as_str()) else {
            // The UI opened it fine, so this can't normally happen; drop the jobs.
            shared.lock().jobs.clear();
            continue;
        };
        // The queue's copy is enough, and goes with the document.
        drop(password);
        let renderer = doc.renderer();
        loop {
            let job = {
                let mut q = shared.lock();
                loop {
                    if q.doc.as_ref().map(|d| d.0) != Some(id) {
                        break None; // another document: reopen
                    }
                    if let Some(job) = q.jobs.pop_front() {
                        q.running.push((id, job.key()));
                        break Some(job);
                    }
                    q = shared.ready.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            let Some(job) = job else { break };
            let key = (id, job.key());
            let done = run(&doc, &renderer, id, job);
            let mut q = shared.lock();
            finish(&mut q, key);
            if let Some(done) = done
                && q.doc.as_ref().map(|d| d.0) == Some(id)
            {
                q.texts.push(done);
            }
            drop(q);
            // Text lands in poll; a render already woke the window through its Pixels, but the
            // UI may be waiting to hand out the next job for a page this one blocked.
            (shared.waker)();
        }
    }
}

/// Do one job. A render lands in its `Pixels`; a text layer is returned, with the page's links
/// and comments.
fn run(doc: &Document, renderer: &Renderer<'_>, id: u64, job: Job) -> Option<TextDone> {
    match job {
        Job::Render { page, scale, pixels } | Job::Thumb { page, scale, pixels } => {
            // hayro is young: a page that makes it panic stays blank instead of killing the thread.
            if let Ok(r) = catch_unwind(AssertUnwindSafe(|| renderer.render(page, scale))) {
                pixels.set(r.width, r.height, r.rgba);
            }
            None
        }
        Job::Text { page } => {
            let text = catch_unwind(AssertUnwindSafe(|| doc.text(page))).ok().map(Arc::new);
            let links = catch_unwind(AssertUnwindSafe(|| doc.links(page))).unwrap_or_default();
            let comments = catch_unwind(AssertUnwindSafe(|| doc.comments(page))).unwrap_or_default();
            Some(TextDone { doc: id, page, text, links, comments })
        }
    }
}

/// Runs `check`; its password is dropped once the document is open, before the check itself.
/// hayro is young: a document that makes it panic fails the check instead of killing the thread.
fn check_signatures(check: SignatureCheck) -> SignaturesDone {
    let SignatureCheck { number, bytes, password, trusted } = check;
    let signatures = catch_unwind(AssertUnwindSafe(move || {
        let document = Document::open_with_password(bytes, password.as_str());
        drop(password);
        let trusted = trusted.as_deref().map(trusted::read).unwrap_or_default();
        document.ok().map(|d| d.signatures(&trusted))
    }))
    .ok()
    .flatten();
    SignaturesDone { check: number, signatures }
}

/// Attempt `number` to open the .p12 file `file` with `password`, which goes before the result is
/// handed over. One that makes the reader panic is as good as damaged.
fn open_identity(number: u64, file: &Path, password: Password) -> IdentityDone {
    let opened = catch_unwind(AssertUnwindSafe(|| sign::read_identity(file, &password)));
    drop(password);
    IdentityDone { number, identity: opened.unwrap_or_else(|_| Err(P12Error::Malformed.into())) }
}

/// Keys of the current document's jobs that are running.
fn running_keys(q: &Queue) -> Vec<(usize, Kind)> {
    let doc = q.doc.as_ref().map(|d| d.0);
    q.running.iter().filter(|(id, _)| Some(*id) == doc).map(|(_, key)| *key).collect()
}

/// A job finished: forget it (and only it: the same page of another document may be running).
fn finish(q: &mut Queue, key: (u64, (usize, Kind))) {
    if let Some(i) = q.running.iter().position(|k| *k == key) {
        q.running.swap_remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(doc: u64) -> Queue {
        Queue { doc: Some((doc, Arc::new(Vec::new()), Password::default())), ..Queue::default() }
    }

    #[test]
    fn a_page_being_rendered_is_skipped_and_reported() {
        let w = Workers::sync(Arc::new(|| {}));
        w.shared.lock().doc = Some((1, Arc::new(Vec::new()), Password::default()));
        w.shared.lock().running.push((1, (0, Kind::Render)));
        let skipped = w.submit(vec![
            Job::Render { page: 0, scale: 3.0, pixels: Pixels::new() },
            Job::Render { page: 1, scale: 3.0, pixels: Pixels::new() },
        ]);
        assert_eq!(skipped, 1, "page 0 at the new scale waits for its running render");
        assert_eq!(w.shared.lock().jobs.len(), 1);
    }

    #[test]
    fn a_pages_thumbnail_renders_alongside_its_page() {
        let w = Workers::sync(Arc::new(|| {}));
        w.shared.lock().doc = Some((1, Arc::new(Vec::new()), Password::default()));
        w.shared.lock().running.push((1, (0, Kind::Render)));
        let skipped = w.submit(vec![Job::Thumb { page: 0, scale: 0.3, pixels: Pixels::new() }]);
        assert_eq!(skipped, 0, "a thumbnail isn't the page's render");
    }

    #[test]
    fn an_old_documents_job_finishing_leaves_the_new_ones_running_entry() {
        let mut q = queue(2);
        q.running.push((1, (0, Kind::Render))); // document 1's page 0, started before the switch
        q.running.push((2, (0, Kind::Render))); // document 2's page 0
        finish(&mut q, (1, (0, Kind::Render)));
        assert_eq!(running_keys(&q), vec![(0, Kind::Render)], "document 2's page 0 still counts as running");
    }

    /// Check `number` of `bytes`, which open without a password, no certificate trusted.
    fn check(number: u64, bytes: Vec<u8>) -> SignatureCheck {
        SignatureCheck { number, bytes: Arc::new(bytes), password: Password::default(), trusted: None }
    }

    #[test]
    fn a_signature_check_runs_on_a_thread_of_its_own_without_a_page_job_and_wakes_the_window() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
        let (done, finished) = std::sync::mpsc::channel();
        let w = Workers::spawn(
            Arc::new(move || {
                let _ = done.send(());
            }),
            1,
        );
        w.check_signatures(check(7, std::fs::read(path).unwrap()));
        finished.recv_timeout(Duration::from_secs(30)).expect("the check finishes");
        let checked = w.take_signatures();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].check, 7);
        let signatures = checked[0].signatures.as_ref().expect("checked");
        assert_eq!(signatures.len(), 1);
        assert_eq!(signatures[0].outcome, pdfcore::SignatureOutcome::Intact);
    }

    #[test]
    fn a_p12_file_opens_on_a_thread_of_its_own_and_wakes_the_window() {
        let (done, finished) = std::sync::mpsc::channel();
        let w = Workers::spawn(
            Arc::new(move || {
                let _ = done.send(());
            }),
            1,
        );
        let file = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/test-signer-ec.p12"));
        let password = Password::new("test");
        w.open_identity(3, file, password.clone());
        finished.recv_timeout(Duration::from_secs(30)).expect("it opens");
        let opened = w.take_identities();
        assert_eq!((opened.len(), opened[0].number, opened[0].identity.is_ok()), (1, 3, true));
        assert_eq!(password.copies(), 1, "the thread kept no password");
    }

    #[test]
    fn a_signature_check_of_bytes_that_dont_open_fails() {
        let w = Workers::sync(Arc::new(|| {}));
        w.check_signatures(check(1, b"not a PDF".to_vec()));
        assert!(w.take_signatures().is_empty(), "headless, it waits for run_pending");
        w.run_pending();
        let checked = w.take_signatures();
        assert_eq!((checked.len(), checked[0].check, checked[0].signatures.is_none()), (1, 1, true));
    }

    #[test]
    fn a_thread_opens_a_password_protected_document_with_its_password() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-password.pdf");
        let (done, finished) = std::sync::mpsc::channel();
        let w = Workers::spawn(
            Arc::new(move || {
                let _ = done.send(());
            }),
            1,
        );
        let password = Password::new("user");
        w.set_document(1, Arc::new(std::fs::read(path).unwrap()), password.clone());
        w.submit(vec![Job::Text { page: 0 }]);
        finished.recv_timeout(Duration::from_secs(30)).expect("the job finishes");
        let texts = w.take_texts();
        let text = texts[0].text.as_ref().expect("extracted").text();
        assert!(text.contains("The first of two pages."), "{text}");
        assert_eq!(password.copies(), 2, "the queue's and this one");
        drop(w);
        assert_eq!(password.copies(), 1, "the threads outlive the workers, the password doesn't");
    }
}
