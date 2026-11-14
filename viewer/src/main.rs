//! PDF viewer, first version: open (dialog, drag and drop, command line), scroll, zoom, and
//! select and copy text.
//!
//! `cargo run -p pdf-viewer -- file.pdf`. Headless: `pdf-viewer file.pdf --snap out.png`.
//!
//! Layout: every page sits at a known position in one scrolling "doc" element, so a point in
//! the document maps to a page and a page point without asking the layout engine (see
//! [`layout`]). Pages render on background threads at the zoom times the screen's scale; while a
//! zoom gesture runs, the old images stretch, and sharp ones replace them once it settles.

mod worker;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use pdfcore::{Bytes, Document, Point, TextPage};
use rune::tok::{self, radius, space, type_};
use rune::{
    AppSpec, Color, Cursor, Cx, Drag, El, FileDialogOptions, Key, KeyEvent, Phase, Pixels, ScrollPos, Shape, Tx, Waker,
    WheelEvent, canvas, col, el, row, text,
};
#[cfg(target_os = "macos")]
use rune::MagnifyEvent;
use worker::{Job, Workers};

/// Space around the pages and between them, in points.
const PAD: f32 = 20.0;
const GAP: f32 = 14.0;
const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;
/// Fit-width never zooms in past this.
const MAX_FIT: f32 = 2.0;
/// Pages this far beyond the visible ones are rendered ahead; twice as far, released.
const AHEAD: usize = 2;
/// How long the zoom must hold still before pages re-render at the new resolution.
const SETTLE: f64 = 0.25;
/// Zoom per point of Ctrl+wheel: exp(120 * this) = 1.2 per Linux mouse notch.
const WHEEL_ZOOM: f32 = 0.00152;
const WINDOW: (f32, f32) = (1000.0, 820.0);
const TOOLBAR_H: f32 = 44.0;
const HIGHLIGHT: Color = Color { r: 0.22, g: 0.47, b: 1.0, a: 0.32 };

/// A caret position: before glyph `idx` of page `page`'s text layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Caret {
    page: usize,
    idx: usize,
}

#[derive(Clone, Copy, Debug)]
struct Sel {
    anchor: Caret,
    focus: Caret,
}

impl Sel {
    fn ordered(&self) -> (Caret, Caret) {
        (self.anchor.min(self.focus), self.anchor.max(self.focus))
    }
    fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

/// The part of page `page`'s glyphs a selection from `a` to `b` covers.
fn page_range(page: usize, a: Caret, b: Caret, len: usize) -> std::ops::Range<usize> {
    let start = if page == a.page { a.idx.min(len) } else { 0 };
    let end = if page == b.page { b.idx.min(len) } else { len };
    start..end.max(start)
}

#[derive(Clone, Copy, PartialEq)]
enum DragMode {
    None,
    /// A drag from a single click: the selection follows the pointer glyph by glyph.
    Chars,
    /// After a double or triple click: the word or line stays selected.
    Fixed,
}

struct Slot {
    /// Size in points.
    size: [f32; 2],
    pixels: Pixels,
    text: Option<Arc<TextPage>>,
    text_failed: bool,
}

impl Slot {
    /// Pixels per point of the image now in `pixels` (0 if none).
    fn rendered_scale(&self) -> f32 {
        self.pixels.size().0 as f32 / self.size[0]
    }
}

struct Doc {
    id: u64,
    name: String,
    bytes: Bytes,
    pages: Vec<Slot>,
    /// Widest page, in points.
    max_w: f32,
}

struct Layout {
    /// Each page's [x, y, w, h] in the doc element.
    rects: Vec<[f32; 4]>,
    size: [f32; 2],
}

/// Where every page sits at `zoom` in a viewport `viewport_w` wide: centred, one under the other.
fn layout(doc: &Doc, zoom: f32, viewport_w: f32) -> Layout {
    let width = (doc.max_w * zoom + 2.0 * PAD).max(viewport_w);
    let mut y = PAD;
    let rects = doc
        .pages
        .iter()
        .map(|p| {
            let (w, h) = (p.size[0] * zoom, p.size[1] * zoom);
            let r = [((width - w) / 2.0).round(), y.round(), w.round(), h.round()];
            y += h + GAP;
            r
        })
        .collect();
    Layout { rects, size: [width, y - GAP + PAD] }
}

/// What a layout depends on: document id, zoom and viewport width (as bits).
type LayoutKey = (u64, u32, u32);

struct State {
    workers: Option<Workers>,
    doc: Option<Doc>,
    next_id: u64,
    error: Option<String>,
    zoom: f32,
    /// Zoom follows the window's width.
    fit: bool,
    /// Scroll offset, written by the viewport as it scrolls.
    scroll: Rc<Cell<[f32; 2]>>,
    viewport: [f32; 2],
    /// Device pixels per point, read from the environment by the view.
    scale: Cell<f32>,
    now: f64,
    zoom_at: f64,
    page: usize,
    sel: Option<Sel>,
    drag: DragMode,
    title: Option<String>,
    /// Jobs last handed to the workers, to resubmit only when they change.
    submitted: Vec<(usize, bool, u32)>,
    /// Ctrl+C waits for the text of selected pages that haven't been extracted yet.
    copy_pending: bool,
    /// The page layout for (document, zoom, viewport width), computed once per change.
    layout_cache: RefCell<Option<(LayoutKey, Rc<Layout>)>>,
    headless: bool,
}

fn init() -> State {
    let headless = std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--script" | "--tree" | "--strip" | "--video" | "--frames"));
    let mut s = new_state(headless);
    if let Some(path) = rune::extra_args().iter().find(|a| !a.starts_with('-')) {
        s.open(Path::new(path), None);
    }
    s
}

fn new_state(headless: bool) -> State {
    State {
        workers: None,
        doc: None,
        next_id: 1,
        error: None,
        zoom: 1.0,
        fit: true,
        scroll: Rc::new(Cell::new([0.0, 0.0])),
        // The window's opening size less the toolbar, until the first layout reports the real one.
        viewport: [WINDOW.0, WINDOW.1 - TOOLBAR_H],
        scale: Cell::new(1.0),
        now: 0.0,
        zoom_at: 0.0,
        page: 0,
        sel: None,
        drag: DragMode::None,
        title: None,
        submitted: Vec::new(),
        copy_pending: false,
        layout_cache: RefCell::new(None),
        headless,
    }
}

fn setup(s: &mut State, waker: Waker) {
    let workers = if s.headless {
        Workers::sync(waker)
    } else {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Workers::spawn(waker, (cores / 2).clamp(1, 4))
    };
    if let Some(doc) = &s.doc {
        workers.set_document(doc.id, doc.bytes.clone());
    }
    s.workers = Some(workers);
}

impl State {
    // -- Opening --------------------------------------------------------------------------------

    fn open(&mut self, path: &Path, tx: Option<&mut Tx>) {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let bytes: Bytes = match std::fs::read(path) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                self.error = Some(format!("Couldn't read {name}: {e}"));
                return;
            }
        };
        let sizes = match Document::open(bytes.clone()) {
            Ok(d) => d.page_sizes(),
            Err(e) => {
                self.error = Some(format!("{name}: {e}"));
                return;
            }
        };
        let id = self.next_id;
        self.next_id += 1;
        if let Some(w) = &self.workers {
            w.set_document(id, bytes.clone());
        }
        let max_w = sizes.iter().map(|s| s[0]).fold(1.0, f32::max);
        let pages = sizes.into_iter().map(|size| Slot { size, pixels: Pixels::new(), text: None, text_failed: false }).collect();
        self.doc = Some(Doc { id, name: name.clone(), bytes, pages, max_w });
        self.error = None;
        self.sel = None;
        self.copy_pending = false;
        self.page = 0;
        self.submitted.clear();
        self.fit = true;
        self.fit_zoom();
        self.title = Some(format!("{name} – PDF Viewer"));
        if let Some(tx) = tx {
            tx.scroll_to_instant("viewport", 0.0, 0.0);
        }
    }

    fn ask_open(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Open PDF".into(), ..Default::default() }.filter("PDF documents", &["pdf"]);
        tx.open_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(path)) => s.open(&path, Some(tx)),
            Ok(None) => {}
            Err(e) => s.error = Some(format!("Couldn't show the Open dialog: {e}")),
        });
    }

    // -- Geometry ---------------------------------------------------------------------------------

    fn layout(&self) -> Option<Rc<Layout>> {
        let doc = self.doc.as_ref()?;
        let key = (doc.id, self.zoom.to_bits(), self.viewport[0].to_bits());
        let mut cache = self.layout_cache.borrow_mut();
        match &*cache {
            Some((k, lay)) if *k == key => Some(lay.clone()),
            _ => {
                let lay = Rc::new(layout(doc, self.zoom, self.viewport[0]));
                *cache = Some((key, lay.clone()));
                Some(lay)
            }
        }
    }

    /// The page nearest to doc point (x, y), and that point in the page's own points.
    fn hit(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let lay = self.layout()?;
        let i = lay.rects.iter().position(|r| y < r[1] + r[3] + GAP / 2.0).unwrap_or(lay.rects.len() - 1);
        let r = lay.rects[i];
        Some((i, Point::new(((x - r[0]) / self.zoom) as f64, ((y - r[1]) / self.zoom) as f64)))
    }

    fn caret(&self, page: usize, p: Point) -> Option<Caret> {
        let text = self.doc.as_ref()?.pages[page].text.as_ref()?;
        Some(Caret { page, idx: text.caret_at(p) })
    }

    /// Pages that show in the viewport (first, last).
    fn visible(&self) -> Option<(usize, usize)> {
        let lay = self.layout()?;
        let [_, sy] = self.scroll.get();
        let vh = self.viewport[1].max(1.0);
        let first = lay.rects.iter().position(|r| r[1] + r[3] >= sy).unwrap_or(0);
        let last = lay.rects.iter().rposition(|r| r[1] <= sy + vh).unwrap_or(first).max(first);
        Some((first, last))
    }

    /// The page the reader is on: the one under the upper third of the viewport.
    fn current_page(&self) -> usize {
        let Some(lay) = self.layout() else { return 0 };
        let line = self.scroll.get()[1] + self.viewport[1] / 3.0;
        lay.rects.iter().position(|r| r[1] + r[3] + GAP > line).unwrap_or(lay.rects.len().saturating_sub(1))
    }

    // -- Zoom -------------------------------------------------------------------------------------

    fn fit_zoom(&mut self) {
        let (Some(doc), true) = (&self.doc, self.viewport[0] > 0.0) else { return };
        let z = ((self.viewport[0] - 2.0 * PAD) / doc.max_w).clamp(MIN_ZOOM, MAX_FIT);
        if (z - self.zoom).abs() > 1e-3 {
            self.zoom = z;
            self.zoom_at = self.now;
        }
    }

    /// Zoom to `zoom`, keeping the document point under viewport point `at` (default: the
    /// centre) where it is.
    fn set_zoom(&mut self, zoom: f32, at: Option<[f32; 2]>, tx: &mut Tx) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if (zoom - self.zoom).abs() < 1e-4 {
            return;
        }
        let at = at.unwrap_or([self.viewport[0] / 2.0, self.viewport[1] / 2.0]);
        let [sx, sy] = self.scroll.get();
        let anchor = self.hit(sx + at[0], sy + at[1]);
        self.zoom = zoom;
        self.fit = false;
        self.zoom_at = self.now;
        if let (Some((page, p)), Some(lay)) = (anchor, self.layout()) {
            let r = lay.rects[page];
            let (x, y) = ((r[0] + p.x as f32 * zoom - at[0]).max(0.0), (r[1] + p.y as f32 * zoom - at[1]).max(0.0));
            tx.scroll_to_instant("viewport", x, y);
            // Several wheel events can arrive in one frame, before the viewport reports where it
            // scrolled to: the next one must start from here, not from the last frame's offset.
            self.scroll.set([x, y]);
        }
        tx.wake_after(Duration::from_secs_f64(SETTLE + 0.05));
    }

    fn zoom_step(&mut self, up: bool, tx: &mut Tx) {
        const STEPS: [f32; 14] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0];
        let z = self.zoom;
        let next = if up { STEPS.iter().find(|&&s| s > z * 1.01) } else { STEPS.iter().rev().find(|&&s| s < z * 0.99) };
        if let Some(&n) = next {
            self.set_zoom(n, None, tx);
        }
    }

    // -- Navigation -------------------------------------------------------------------------------

    /// Jump to `page`. Instant, so the next press counts from the page it landed on (a glide
    /// would leave the page number behind until it arrives).
    fn go_to_page(&mut self, page: usize, tx: &mut Tx) {
        let Some(lay) = self.layout() else { return };
        let page = page.min(lay.rects.len() - 1);
        let [sx, _] = self.scroll.get();
        let y = (lay.rects[page][1] - GAP / 2.0).max(0.0);
        tx.scroll_to_instant("viewport", sx, y);
        self.scroll.set([sx, y]);
        self.page = page;
    }

    fn scroll_by(&mut self, dy: f32, tx: &mut Tx) {
        let [sx, sy] = self.scroll.get();
        tx.scroll_to("viewport", sx, (sy + dy).max(0.0));
    }

    // -- Selection --------------------------------------------------------------------------------

    fn on_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        // Past the viewport's edge, scroll towards the pointer, faster the further out it is.
        if d.phase != Phase::Up && self.drag != DragMode::Fixed {
            let [sx, sy] = self.scroll.get();
            let [vw, vh] = self.viewport;
            let (px, py) = (d.x - sx, d.y - sy);
            let edge = |v: f32, size: f32| if v < 0.0 { v } else if v > size { v - size } else { 0.0 };
            let (dx, dy) = (edge(px, vw), edge(py, vh));
            if dx != 0.0 || dy != 0.0 {
                let step = |v: f32| v.signum() * (v.abs() * 0.4).clamp(2.0, 60.0);
                let (dx, dy) = (if dx != 0.0 { step(dx) } else { 0.0 }, if dy != 0.0 { step(dy) } else { 0.0 });
                tx.scroll_to_instant("viewport", (sx + dx).max(0.0), (sy + dy).max(0.0));
                tx.drag_repeat_after(Duration::from_millis(16));
            }
        }
        let Some((page, p)) = self.hit(d.x, d.y) else { return };
        match d.phase {
            Phase::Down => {
                let Some(caret) = self.caret(page, p) else {
                    self.sel = None;
                    self.drag = DragMode::Chars;
                    return;
                };
                if d.clicks >= 2 {
                    let text = self.doc.as_ref().and_then(|doc| doc.pages[page].text.clone());
                    if let Some((text, glyph)) = text.and_then(|t| t.glyph_at(p).map(|g| (t, g))) {
                        let r = if d.clicks == 2 { text.word_at(glyph) } else { text.line_at(glyph) };
                        self.sel = Some(Sel { anchor: Caret { page, idx: r.start }, focus: Caret { page, idx: r.end } });
                        self.drag = DragMode::Fixed;
                        return;
                    }
                }
                self.sel = match self.sel {
                    Some(sel) if tx.mods().shift => Some(Sel { anchor: sel.anchor, focus: caret }),
                    _ => Some(Sel { anchor: caret, focus: caret }),
                };
                self.drag = DragMode::Chars;
            }
            Phase::Move => {
                if self.drag == DragMode::Chars
                    && let Some(caret) = self.caret(page, p)
                {
                    match &mut self.sel {
                        Some(sel) => sel.focus = caret,
                        None => self.sel = Some(Sel { anchor: caret, focus: caret }),
                    }
                }
            }
            Phase::Up => {
                if self.sel.is_some_and(|s| s.is_empty()) {
                    self.sel = None;
                }
                self.drag = DragMode::None;
            }
        }
    }

    fn select_all(&mut self) {
        let Some(last) = self.doc.as_ref().map(|d| d.pages.len() - 1) else { return };
        // `usize::MAX` is the end of the page, whatever its length: no need to extract it now.
        self.sel = Some(Sel { anchor: Caret { page: 0, idx: 0 }, focus: Caret { page: last, idx: usize::MAX } });
    }

    /// Pages of the selection whose text isn't extracted yet (and hasn't failed).
    fn missing_text(&self) -> Vec<usize> {
        let (Some(sel), Some(doc)) = (self.sel, &self.doc) else { return Vec::new() };
        let (a, b) = sel.ordered();
        (a.page..=b.page).filter(|&p| doc.pages[p].text.is_none() && !doc.pages[p].text_failed).collect()
    }

    /// Ctrl+C: copy now if every selected page's text is there, else have the workers extract the
    /// rest and copy from `poll` when they're done (a select-all on a long document).
    fn copy(&mut self, tx: &mut Tx) {
        if self.sel.is_none_or(|s| s.is_empty()) {
            return;
        }
        if self.missing_text().is_empty() {
            self.copy_now(tx);
        } else {
            self.copy_pending = true;
            self.submitted.clear();
        }
    }

    /// Copy the selection, skipping pages whose text extraction failed.
    fn copy_now(&mut self, tx: &mut Tx) {
        self.copy_pending = false;
        let (Some(sel), Some(doc)) = (self.sel, &self.doc) else { return };
        let (a, b) = sel.ordered();
        let mut out = String::new();
        for (page, slot) in doc.pages.iter().enumerate().take(b.page + 1).skip(a.page) {
            let Some(text) = &slot.text else { continue };
            let range = page_range(page, a, b, text.len());
            if range.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&text.text_of(range));
        }
        if !out.is_empty() {
            tx.copy(out);
        }
    }

    /// Store text layers the workers finished. True when the view must re-run.
    fn apply_texts(&mut self) -> bool {
        let Some(w) = &self.workers else { return false };
        let mut changed = false;
        for (id, page, text) in w.take_texts() {
            if let Some(doc) = self.doc.as_mut().filter(|d| d.id == id) {
                let slot = &mut doc.pages[page];
                slot.text_failed = text.is_none();
                slot.text = text;
                changed |= self.sel.is_some();
            }
        }
        changed
    }

    // -- Background work --------------------------------------------------------------------------

    /// Ask the workers for what the visible pages need, nearest first, and release images far
    /// from view. True when the view must re-run (an image was released).
    fn schedule(&mut self) -> bool {
        let Some((first, last)) = self.visible() else { return false };
        let copying = if self.copy_pending { self.missing_text() } else { Vec::new() };
        let settled = self.now - self.zoom_at >= SETTLE;
        let device = self.scale.get().max(1.0);
        let zoom = self.zoom;
        let Some(doc) = self.doc.as_mut() else { return false };
        let n = doc.pages.len();

        // Visible pages first, then the ones just past either end.
        let mut order: Vec<usize> = (first..=last).collect();
        for k in 1..=AHEAD {
            order.extend(last.checked_add(k).filter(|&p| p < n));
            order.extend(first.checked_sub(k));
        }
        let mut jobs = Vec::new();
        let mut sig = Vec::new();
        for &i in &order {
            let slot = &doc.pages[i];
            if slot.text.is_none() && !slot.text_failed {
                jobs.push(Job::Text { page: i });
                sig.push((i, true, 0));
            }
        }
        // A pending copy's pages come after what's on screen.
        for &i in copying.iter().filter(|i| !order.contains(i)) {
            jobs.push(Job::Text { page: i });
            sig.push((i, true, 0));
        }
        for &i in &order {
            let slot = &doc.pages[i];
            let want = (zoom * device).min(pdfcore::MAX_RENDER_SIDE as f32 / slot.size[0].max(slot.size[1]));
            let have = slot.rendered_scale();
            if have == 0.0 || (settled && (have - want).abs() / want > 0.15) {
                jobs.push(Job::Render { page: i, scale: want, pixels: slot.pixels.clone() });
                sig.push((i, false, (want * 100.0) as u32));
            }
        }
        if sig != self.submitted {
            let skipped = self.workers.as_ref().map_or(0, |w| w.submit(jobs));
            // Jobs for pages still being worked on were left out: forget this submission, so the
            // next poll (woken when the running job finishes) submits them again.
            self.submitted = if skipped > 0 { Vec::new() } else { sig };
        }

        // Release images and text layers well away from the viewport (text is kept while a
        // copy waits for it).
        let keep = first.saturating_sub(2 * AHEAD)..=(last + 2 * AHEAD);
        let mut released = false;
        for (i, slot) in doc.pages.iter_mut().enumerate() {
            if keep.contains(&i) {
                continue;
            }
            if slot.rendered_scale() > 0.0 {
                slot.pixels = Pixels::new();
                released = true;
            }
            if !self.copy_pending {
                slot.text = None;
            }
        }
        released
    }
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    s.now = now;
    let mut changed = false;
    if let Some(title) = s.title.take() {
        tx.set_title(title);
    }
    if let Some(w) = &s.workers {
        w.run_pending();
    }
    changed |= s.apply_texts();
    changed |= s.schedule();
    if s.headless {
        // Headless: finish this frame's work now so snapshots show it.
        if let Some(w) = &s.workers {
            w.run_pending();
        }
        changed |= s.apply_texts();
    }
    if s.copy_pending && s.missing_text().is_empty() {
        s.copy_now(tx);
        changed = true;
    }
    // Wake again once a zoom has settled, to re-render sharp.
    let since = now - s.zoom_at;
    if since < SETTLE {
        tx.wake_after(Duration::from_secs_f64(SETTLE - since + 0.01));
    }
    let page = s.current_page();
    if page != s.page {
        s.page = page;
        changed = true;
    }
    changed
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.is_command('o') {
        s.ask_open(tx);
    } else if s.doc.is_none() {
        return false;
    } else if e.is_command('c') {
        s.copy(tx);
    } else if e.is_command('a') {
        s.select_all();
    } else if e.is_command('=') || e.is_command('+') {
        s.zoom_step(true, tx);
    } else if e.is_command('-') {
        s.zoom_step(false, tx);
    } else if e.is_command('0') {
        s.fit = true;
        s.fit_zoom();
    } else {
        match e.key {
            Key::Escape if s.sel.is_some() => s.sel = None,
            Key::Home => s.go_to_page(0, tx),
            Key::End => s.go_to_page(usize::MAX, tx),
            Key::PageDown => s.scroll_by(s.viewport[1] * 0.9, tx),
            Key::PageUp => s.scroll_by(-s.viewport[1] * 0.9, tx),
            Key::Down => s.scroll_by(60.0, tx),
            Key::Up => s.scroll_by(-60.0, tx),
            Key::Right => s.go_to_page(s.page + 1, tx),
            Key::Left => s.go_to_page(s.page.saturating_sub(1), tx),
            _ => return false,
        }
    }
    true
}

// -- View -----------------------------------------------------------------------------------------

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(cx.system_dark());
    s.scale.set(cx.env().scale);
    let body = match &s.doc {
        Some(doc) => document(s, doc),
        None => empty(s, &t),
    };
    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(toolbar(s, &t))
        .child(body)
        .accepts_extensions(&["pdf"])
        .on_drop_files(|s: &mut State, files, tx| {
            if let Some(f) = files.first() {
                s.open(f, Some(tx));
            }
        })
}

fn button(label: &str, key: &str, t: &tok::Theme) -> El {
    el().key(key.to_string())
        .h(28.0)
        .min_w(28.0)
        .px(space::S2)
        .radius(radius::SM)
        .center()
        .hover(t.hover)
        .press(t.press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn toolbar(s: &State, t: &tok::Theme) -> El {
    let mut bar = row()
        .w_full()
        .h(TOOLBAR_H)
        .px(space::S3)
        .gap(space::S1)
        .center_y()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.separator)
        .child(button("Open…", "open", t).on_press_tx(|s: &mut State, tx| s.ask_open(tx)));
    let Some(doc) = &s.doc else { return bar };
    bar = bar
        .child(text(doc.name.clone()).key("name").font(type_::TITLE).color(t.text).truncate().grow(1.0).min_w(0.0).ml(space::S2))
        .child(if s.copy_pending {
            let left = s.missing_text().len();
            text(format!("Copying… {left} pages to go")).key("copying").font(type_::BODY).color(t.text_secondary).mr(space::S3)
        } else {
            el()
        })
        .child(button("‹", "prev", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page.saturating_sub(1), tx)))
        .child(text(format!("{} / {}", s.page + 1, doc.pages.len())).key("pageno").font(type_::BODY).color(t.text_secondary))
        .child(button("›", "next", t).on_press_tx(|s: &mut State, tx| s.go_to_page(s.page + 1, tx)))
        .child(el().w(space::S3))
        .child(button("−", "zoomout", t).on_press_tx(|s: &mut State, tx| s.zoom_step(false, tx)))
        .child(text(format!("{:.0} %", s.zoom * 100.0)).key("zoom").font(type_::BODY).color(t.text_secondary).min_w(48.0).align(rune::Align::Center))
        .child(button("+", "zoomin", t).on_press_tx(|s: &mut State, tx| s.zoom_step(true, tx)))
        .child(button("Fit width", "fit", t).on_press(|s: &mut State| {
            s.fit = true;
            s.fit_zoom();
        }));
    bar
}

fn empty(s: &State, t: &tok::Theme) -> El {
    let mut c = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(space::S3)
        .child(text("No document open").font(type_::TITLE).color(t.text))
        .child(text("Click Open… (Ctrl+O), or drop a PDF onto this window.").font(type_::BODY).color(t.text_secondary));
    if let Some(err) = &s.error {
        c = c.child(text(err.clone()).key("error").font(type_::BODY).color(Color { r: 0.9, g: 0.3, b: 0.3, a: 1.0 }).wrap().max_w(520.0));
    }
    c
}

fn document(s: &State, doc: &Doc) -> El {
    let lay = s.layout().expect("a document has a layout");
    let visible = s.visible().unwrap_or((0, 0));
    let sel = s.sel.filter(|x| !x.is_empty()).map(|x| x.ordered());
    let mut content = el()
        .key("doc")
        .size(lay.size[0], lay.size[1])
        .cursor(Cursor::Text)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.on_drag(d, tx));
    for (i, slot) in doc.pages.iter().enumerate() {
        let [x, y, w, h] = lay.rects[i];
        let mut page = el()
            .key(format!("page{i}"))
            .absolute(x, y)
            .size(w, h)
            .fill(Color::WHITE)
            .shadow(1.0, 6.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.28 })
            .pixels(&slot.pixels);
        // Highlights only near the viewport: a select-all must not draw 300 pages of them.
        let near = i + AHEAD >= visible.0 && i <= visible.1 + AHEAD;
        if let (Some((a, b)), Some(text), true) = (sel, &slot.text, near)
            && (a.page..=b.page).contains(&i)
        {
            let quads = text.quads(page_range(i, a, b, text.len()));
            if !quads.is_empty() {
                let shape = quads.iter().fold(Shape::new(), |shape, q| {
                    shape.fill(q.iter().map(|p| [p.x as f32, p.y as f32]).collect::<Vec<_>>(), HIGHLIGHT)
                });
                page = page.child(canvas(shape.view_box(slot.size[0], slot.size[1])).absolute(0.0, 0.0).size(w, h));
            }
        }
        content = content.child(page);
    }
    let scroll = s.scroll.clone();
    let viewport = el()
        .key("viewport")
        // Rune springs layout changes by default. Pages that grow or shrink with a zoom while
        // the scroll offset jumps would slide back into place after it; land them at once.
        .instant_changes()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_xy()
        .on_layout(|s: &mut State, r| {
            s.viewport = [r[2], r[3]];
            if s.fit {
                s.fit_zoom();
            }
        })
        .on_scroll_offset(move |p: ScrollPos| scroll.set(p.offset))
        .on_wheel(|s: &mut State, e: WheelEvent, tx| {
            if !e.mods.ctrl {
                return false; // a plain wheel scrolls
            }
            // Wheel up (positive dy) zooms in. A Linux mouse notch is 120 points: about 1.2x.
            let dy = e.dy.clamp(-360.0, 360.0);
            s.set_zoom(s.zoom * (dy * WHEEL_ZOOM).exp(), Some([e.x, e.y]), tx);
            true
        });
    // Off macOS, Rune turns Ctrl+wheel into a pinch with the opposite sign of a mouse wheel and
    // 0.6x/1.6x per notch, so only real (macOS) trackpad pinches take this path.
    #[cfg(target_os = "macos")]
    let viewport = viewport.on_magnify(|s: &mut State, e: MagnifyEvent, tx| {
        s.set_zoom(s.zoom * (1.0 + e.delta), Some([e.x, e.y]), tx);
        true
    });
    viewport.child(content)
}

fn main() {
    rune::run(AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new("PDF Viewer", WINDOW, init, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Mods, Runtime, WheelEvent};

    /// Made by `cargo run -p pdfcore --example make_fixture`.
    const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf");

    /// The viewer on the test document, headless at 2x, settled.
    fn app() -> Runtime<State> {
        let mut s = new_state(true);
        s.open(Path::new(SAMPLE), None);
        assert!(s.doc.is_some(), "{:?}", s.error);
        let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark: true, scale: 2.0 });
        rt.poll = Some(poll);
        rt.on_key = Some(on_key);
        setup(&mut rt.state, Arc::new(|| {}));
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<State>) {
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
    }

    fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
    }

    /// Glyph index where `needle` (spaces ignored) starts on `page`, and the glyph count it spans.
    fn find(rt: &Runtime<State>, page: usize, needle: &str) -> (usize, usize) {
        let text = rt.state.doc.as_ref().unwrap().pages[page].text.clone().expect("text layer");
        let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
        let mut starts = Vec::new();
        let mut flat = String::new();
        for g in &text.glyphs {
            starts.push(flat.len());
            flat.push_str(&g.text);
        }
        let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on page {page}"));
        let first = starts.iter().position(|&s| s == at).expect("starts on a glyph");
        let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
        (first, last - first + 1)
    }

    /// Window point over glyph `i` of `page`: `t` along its advance, mid-height.
    fn over_glyph(rt: &Runtime<State>, page: usize, i: usize, t: f64) -> (f32, f32) {
        let s = &rt.state;
        let g = &s.doc.as_ref().unwrap().pages[page].text.as_ref().unwrap().glyphs[i];
        let p = g.origin + g.dir * (g.advance * t) + g.up * (g.size * 0.3);
        let r = s.layout().unwrap().rects[page];
        let v = rect(rt, "viewport");
        let [sx, sy] = s.scroll.get();
        (v[0] + r[0] + p.x as f32 * s.zoom - sx, v[1] + r[1] + p.y as f32 * s.zoom - sy)
    }

    fn copied(rt: &mut Runtime<State>) -> String {
        rt.copy_request = None;
        rt.key(KeyEvent { key: Key::Command('c'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
        // A copy that waits for text lands from poll a frame or two later.
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        rt.copy_request.as_ref().map(|w| w.content().text().to_string()).unwrap_or_default()
    }

    fn key(rt: &mut Runtime<State>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
    }

    fn command(rt: &mut Runtime<State>, c: char) {
        rt.key(KeyEvent { key: Key::Command(c), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    }

    fn click(rt: &mut Runtime<State>, (x, y): (f32, f32), times: usize) {
        for _ in 0..times {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn opens_at_fit_width_and_renders_the_visible_pages() {
        let rt = app();
        let s = &rt.state;
        // The widest page (the landscape page 3) fills the width; the others are centred.
        let wide = rect(&rt, "page2");
        let v = rect(&rt, "viewport");
        assert!((wide[2] - (v[2] - 2.0 * PAD)).abs() < 2.0, "fit width: page {wide:?} in {v:?}");
        let narrow = rect(&rt, "page0");
        assert!((narrow[0] + narrow[2] / 2.0 - (v[0] + v[2] / 2.0)).abs() < 1.0, "centred: {narrow:?} in {v:?}");
        let slot = &s.doc.as_ref().unwrap().pages[0];
        assert!((slot.rendered_scale() - s.zoom * 2.0).abs() < 0.05, "sharp at 2x: {}", slot.rendered_scale());
        assert!(slot.text.is_some(), "text layer ready");
    }

    #[test]
    fn dragging_selects_and_ctrl_c_copies() {
        let mut rt = app();
        // From "This" to the end of "them." three lines down.
        let (first, n) = find(&rt, 0, "This is the first column of the test document. It wraps over several lines so that a drag can select across them.");
        let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
        let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
        rt.pointer_move(x0, y0);
        rt.pointer_down(x0, y0);
        rt.pointer_move((x0 + x1) / 2.0, y1);
        rt.pointer_move(x1, y1);
        rt.pointer_up(x1, y1);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            copied(&mut rt),
            "This is the first column of the test\ndocument. It wraps over several lines so\nthat a drag can select across them."
        );
    }

    #[test]
    fn double_click_selects_a_word() {
        let mut rt = app();
        let (first, _) = find(&rt, 0, "template");
        let (x, y) = over_glyph(&rt, 0, first + 2, 0.5);
        for _ in 0..2 {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.frame(1.0 / 60.0);
        assert_eq!(copied(&mut rt), "template");
    }

    #[test]
    fn select_all_copies_every_page_in_reading_order() {
        let mut rt = app();
        rt.key(KeyEvent { key: Key::Command('a'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
        rt.frame(1.0 / 60.0);
        let all = copied(&mut rt);
        let at = |needle: &str| all.find(needle).unwrap_or_else(|| panic!("{needle:?} in {all:?}"));
        let order = [
            at("Viewer Test Document"),
            at("The left column ends with this line."),
            at("The second column starts here"),
            at("2 Second Page"),
            at("3 Conclusions"),
        ];
        assert!(order.windows(2).all(|w| w[0] < w[1]), "columns, then pages, in order: {order:?}");
        assert!(all.trim_end().ends_with("9813083220"), "ends with the last reference: {:?}", &all[all.len() - 80..]);
    }

    #[test]
    fn ctrl_plus_zooms_in_and_rerenders_sharp() {
        let mut rt = app();
        let before = rt.state.zoom;
        rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let s = &rt.state;
        assert!(s.zoom > before && !s.fit, "{before} -> {}", s.zoom);
        let slot = &s.doc.as_ref().unwrap().pages[s.page];
        assert!((slot.rendered_scale() - s.zoom * 2.0).abs() / (s.zoom * 2.0) < 0.15, "re-rendered: {} vs {}", slot.rendered_scale(), s.zoom * 2.0);
    }

    fn ctrl_wheel(rt: &mut Runtime<State>, x: f32, y: f32, dy: f32) {
        let ctrl = Mods { ctrl: true, cmd: true, ..Mods::default() };
        rt.wheel_event(WheelEvent::new(0.0, dy).at(x, y).mods(ctrl));
    }

    #[test]
    fn ctrl_wheel_zooms_about_the_pointer_without_moving_the_page() {
        let mut rt = app();
        // Scroll down a bit first, so the anchor isn't at the top edge.
        let v = rect(&rt, "viewport");
        rt.wheel_event(WheelEvent::new(0.0, -100.0).at(v[0] + 300.0, v[1] + 300.0));
        settle(&mut rt);
        let (first, _) = find(&rt, 0, "template");
        let (x, y) = over_glyph(&rt, 0, first, 0.0);
        let before = rt.state.zoom;

        // Three notches up in one frame, as a fast wheel delivers them.
        for _ in 0..3 {
            ctrl_wheel(&mut rt, x, y, 120.0);
        }
        settle(&mut rt);
        let zoomed = rt.state.zoom;
        assert!(zoomed > before * 1.6 && zoomed < before * 1.9, "wheel up zooms in ~1.2x a notch: {before} -> {zoomed}");
        let (x2, y2) = over_glyph(&rt, 0, first, 0.0);
        assert!((x2 - x).abs() < 1.5 && (y2 - y).abs() < 1.5, "the word stays under the pointer: ({x}, {y}) -> ({x2}, {y2})");

        // And back down, one notch per frame.
        for _ in 0..3 {
            ctrl_wheel(&mut rt, x, y, -120.0);
            rt.frame(1.0 / 60.0);
        }
        settle(&mut rt);
        assert!((rt.state.zoom - before).abs() < 0.01, "back to {before}: {}", rt.state.zoom);
        let (x3, y3) = over_glyph(&rt, 0, first, 0.0);
        assert!((x3 - x).abs() < 1.5 && (y3 - y).abs() < 1.5, "still under the pointer: ({x}, {y}) -> ({x3}, {y3})");
    }

    #[test]
    fn a_plain_wheel_still_scrolls() {
        let mut rt = app();
        let v = rect(&rt, "viewport");
        rt.wheel_event(WheelEvent::new(0.0, -200.0).at(v[0] + 300.0, v[1] + 300.0));
        settle(&mut rt);
        assert!(rt.state.scroll.get()[1] > 100.0, "scrolled: {:?}", rt.state.scroll.get());
        assert_eq!(rt.state.zoom, rt.state.zoom.clamp(0.0, MAX_FIT));
    }

    /// Where page `i` is drawn, as of the last frame.
    fn drawn(rt: &Runtime<State>, i: usize) -> [f32; 4] {
        rt.presented(&format!("page{i}")).expect("page drawn").0
    }

    #[test]
    fn zooming_lands_at_once_instead_of_jumping_and_gliding_back() {
        let mut rt = app();
        let v = rect(&rt, "viewport");
        rt.wheel_event(WheelEvent::new(0.0, -300.0).at(v[0] + 300.0, v[1] + 300.0));
        settle(&mut rt);
        let (x, y) = (v[0] + 300.0, v[1] + 300.0);
        for (dy, steps) in [(120.0, 2), (-120.0, 3), (120.0, 1)] {
            for _ in 0..steps {
                ctrl_wheel(&mut rt, x, y, dy);
            }
            rt.frame(1.0 / 60.0);
            let first = drawn(&rt, 0);
            settle(&mut rt);
            let last = drawn(&rt, 0);
            let moved = first.iter().zip(&last).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(moved < 0.5, "the first frame after the zoom already shows the final layout: {first:?} then {last:?}");
        }
    }

    #[test]
    fn double_and_triple_click_on_the_right_half_of_the_last_letter() {
        let mut rt = app();
        let (first, n) = find(&rt, 0, "template");
        let at = over_glyph(&rt, 0, first + n - 1, 0.9);
        click(&mut rt, at, 2);
        assert_eq!(copied(&mut rt), "template", "double click on the right of the final 'e'");

        let (first, n) = find(&rt, 0, "that a drag can select across them.");
        rt.frame(1.0); // a new click run
        let at = over_glyph(&rt, 0, first + n - 1, 0.9);
        click(&mut rt, at, 3);
        assert_eq!(copied(&mut rt), "that a drag can select across them.", "triple click at the line's end");
    }

    #[test]
    fn copy_skips_a_page_whose_text_failed_instead_of_extracting_it_again() {
        let mut rt = app();
        {
            let page = &mut rt.state.doc.as_mut().unwrap().pages[1];
            page.text = None;
            page.text_failed = true;
        }
        command(&mut rt, 'a');
        rt.frame(1.0 / 60.0);
        let all = copied(&mut rt);
        assert!(all.contains("Viewer Test Document") && all.contains("3 Conclusions"), "{all:?}");
        assert!(!all.contains("Second Page"), "the failed page is skipped: {all:?}");
        assert!(rt.state.doc.as_ref().unwrap().pages[1].text.is_none(), "and not extracted again");
    }

    #[test]
    fn next_page_twice_in_a_row_moves_two_pages() {
        let mut rt = app();
        key(&mut rt, Key::Right);
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::Right);
        settle(&mut rt);
        assert_eq!(rt.state.page, 2);
        // The last page is short, so the view stops at the end with it in the upper part.
        let top = drawn(&rt, 2)[1];
        let v = rect(&rt, "viewport");
        assert!(top >= v[1] && top < v[1] + v[3] / 3.0, "page 3 shows at the top: {top} in {v:?}");
    }

    #[test]
    fn a_zoom_during_a_render_rerenders_once_that_render_finishes() {
        let mut rt = app();
        let page = rt.state.page;
        rt.state.workers.as_ref().unwrap().start_render_for_test(page);
        // Two steps (121% -> 150%): enough change to need a sharper render.
        command(&mut rt, '=');
        command(&mut rt, '=');
        settle(&mut rt);
        let want = rt.state.zoom * 2.0;
        let have = |rt: &Runtime<State>| rt.state.doc.as_ref().unwrap().pages[page].rendered_scale();
        assert!((have(&rt) - want).abs() / want > 0.15, "still busy with the old render");
        rt.state.workers.as_ref().unwrap().finish_render_for_test(page);
        settle(&mut rt);
        assert!((have(&rt) - want).abs() / want < 0.15, "sharp after it finished: {} vs {want}", have(&rt));
    }

    #[test]
    fn far_pages_release_their_text_unless_a_copy_waits_for_it() {
        let mut rt = app();
        // Shrink the view so that only page 1 counts as near.
        rt.state.viewport = [WINDOW.0, 200.0];
        rt.state.doc.as_mut().unwrap().pages.iter_mut().for_each(|p| p.text = None);
        command(&mut rt, 'a');
        rt.frame(1.0 / 60.0);
        let all = copied(&mut rt);
        assert!(all.ends_with("9813083220"), "the copy waited for every page: {all:?}");
    }
}
