//! Background page work: rendering and text extraction off the UI thread.
//!
//! The UI posts the jobs it wants, most urgent first, with [`Workers::submit`], which replaces
//! whatever hadn't started yet, so scrolling through a long document never builds a backlog.
//! A finished render goes straight into the page's `rune::Pixels` (which wakes the window
//! itself); finished text layers wait in [`Workers::take_texts`] and the waker runs `poll`.
//!
//! Headless runs (`--snap`, `--script`, ...) use [`Workers::sync`]: no threads, and `poll` does the
//! work in [`Workers::run_pending`], so snapshots are deterministic.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use pdfcore::{Bytes, Document, TextPage};
use rune::{Pixels, Waker};

pub enum Job {
    Render { page: usize, scale: f32, pixels: Pixels },
    Text { page: usize },
}

impl Job {
    /// What the job is for, ignoring the scale: (page, is text).
    fn key(&self) -> (usize, bool) {
        match self {
            Job::Render { page, .. } => (*page, false),
            Job::Text { page } => (*page, true),
        }
    }
}

/// A finished text layer: (document id, page, layer). `None` if extraction failed.
pub type TextDone = (u64, usize, Option<Arc<TextPage>>);

#[derive(Default)]
struct Queue {
    doc: Option<(u64, Bytes)>,
    jobs: VecDeque<Job>,
    /// Jobs a thread is working on now; a resubmission skips them.
    running: Vec<(usize, bool)>,
    texts: Vec<TextDone>,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    waker: Waker,
}

impl Shared {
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
        let shared = Arc::new(Shared { queue: Mutex::default(), ready: Condvar::new(), waker });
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
        Workers { shared: Arc::new(Shared { queue: Mutex::default(), ready: Condvar::new(), waker }), threaded: false }
    }

    /// Switch to another document; drops the old one's pending jobs and results.
    pub fn set_document(&self, id: u64, bytes: Bytes) {
        let mut q = self.shared.lock();
        q.doc = Some((id, bytes));
        q.jobs.clear();
        q.texts.clear();
        q.running.clear();
    }

    /// Replace the jobs that haven't started with `jobs`, most urgent first.
    pub fn submit(&self, jobs: Vec<Job>) {
        let mut q = self.shared.lock();
        let running = q.running.clone();
        q.jobs = jobs.into_iter().filter(|j| !running.contains(&j.key())).collect();
        drop(q);
        self.shared.ready.notify_all();
    }

    pub fn take_texts(&self) -> Vec<TextDone> {
        std::mem::take(&mut self.shared.lock().texts)
    }

    /// Run every queued job on this thread (sync mode only).
    pub fn run_pending(&self) {
        if self.threaded {
            return;
        }
        let (doc, jobs) = {
            let mut q = self.shared.lock();
            (q.doc.clone(), std::mem::take(&mut q.jobs))
        };
        let Some((id, bytes)) = doc else { return };
        let Ok(doc) = Document::open(bytes) else { return };
        let cache = doc.render_cache();
        for job in jobs {
            if let Some(done) = run(&doc, &cache, id, job) {
                self.shared.lock().texts.push(done);
            }
        }
    }
}

fn worker(shared: &Shared) {
    loop {
        // Wait for a document with work to do.
        let (id, bytes) = {
            let mut q = shared.lock();
            loop {
                if let (Some(doc), false) = (&q.doc, q.jobs.is_empty()) {
                    break doc.clone();
                }
                q = shared.ready.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Ok(doc) = Document::open(bytes) else {
            // The UI opened it fine, so this can't normally happen; drop the jobs.
            shared.lock().jobs.clear();
            continue;
        };
        let cache = doc.render_cache();
        loop {
            let job = {
                let mut q = shared.lock();
                loop {
                    if q.doc.as_ref().map(|d| d.0) != Some(id) {
                        break None; // another document: reopen
                    }
                    if let Some(job) = q.jobs.pop_front() {
                        q.running.push(job.key());
                        break Some(job);
                    }
                    q = shared.ready.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            let Some(job) = job else { break };
            let key = job.key();
            let done = run(&doc, &cache, id, job);
            let mut q = shared.lock();
            q.running.retain(|k| *k != key);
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

/// Do one job. A render lands in its `Pixels`; a text layer is returned.
fn run<'a>(doc: &'a Document, cache: &pdfcore::RenderCache<'a>, id: u64, job: Job) -> Option<TextDone> {
    match job {
        Job::Render { page, scale, pixels } => {
            // hayro is young: a page that makes it panic stays blank instead of killing the thread.
            if let Ok(r) = catch_unwind(AssertUnwindSafe(|| doc.render(cache, page, scale))) {
                pixels.set(r.width, r.height, r.rgba);
            }
            None
        }
        Job::Text { page } => {
            let text = catch_unwind(AssertUnwindSafe(|| doc.text(page))).ok().map(Arc::new);
            Some((id, page, text))
        }
    }
}
