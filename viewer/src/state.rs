//! The app's state: the open document and its pages, view settings, the selection and the tool;
//! opening a file.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use pdfcore::{Bytes, Comment, Document, Link, TextPage, WebAddress};
use rune_kit::TreeModel;
use rune::{FileDialogOptions, Pixels, Tx};

use crate::annotations::AnnotationGesture;
use crate::comments::CommentId;
use crate::failure_toast::FailureToast;
use crate::history::History;
use crate::layout::{Layout, LayoutKey};
use crate::navigation::Fit;
use crate::opener::{FailedOpens, HeadlessOpener, Opener, SystemOpener};
use crate::outline::{self, Entry};
use crate::pages::{SelectedPages, ThumbsInView};
use crate::selection::{DragMode, Selection};
use crate::sidebar::{SidebarTab, SidebarWidth};
use crate::tool::Tool;
use crate::view_mode::ViewMode;
use crate::wheel::WheelBuild;
use crate::worker::{Kind, Workers};
use crate::{TOOLBAR_H, WINDOW};

/// The viewer's state for one page of the open document.
pub(crate) struct Page {
    /// Size in points.
    pub(crate) size: [f32; 2],
    pub(crate) pixels: Pixels,
    /// Its thumbnail's image (see `pages`), at the thumbnail's size.
    pub(crate) thumb: Pixels,
    pub(crate) text: Option<Arc<TextPage>>,
    pub(crate) text_failed: bool,
    /// The page's links, read with its text (and kept: they're small).
    pub(crate) links: Vec<Link>,
    /// The page's comments that react, read with its text (and kept, as links are).
    pub(crate) comments: Vec<Comment>,
}

impl Page {
    /// Pixels per point of the image now in `pixels` (0 if none).
    pub(crate) fn rendered_scale(&self) -> f32 {
        self.pixels.size().0 as f32 / self.size[0]
    }
}

/// The open document.
pub(crate) struct Doc {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) bytes: Bytes,
    pub(crate) pages: Vec<Page>,
    /// Widest page, in points.
    pub(crate) max_w: f32,
    /// Tallest page, in points.
    pub(crate) max_h: f32,
}

pub(crate) struct State {
    pub(crate) workers: Option<Workers>,
    pub(crate) doc: Option<Doc>,
    pub(crate) next_id: u64,
    pub(crate) error: Option<String>,
    /// Kept when another document opens.
    pub(crate) view_mode: ViewMode,
    pub(crate) zoom: f32,
    /// The automatic zoom that's on; `None` for a zoom chosen by hand.
    pub(crate) fit: Option<Fit>,
    /// Scroll offset, written by the viewport as it scrolls.
    pub(crate) scroll: Rc<Cell<[f32; 2]>>,
    pub(crate) viewport: [f32; 2],
    /// Device pixels per point, read from the environment by the view.
    pub(crate) scale: Cell<f32>,
    pub(crate) now: f64,
    pub(crate) zoom_at: f64,
    pub(crate) page: usize,
    /// Single page: wheel travel past the shown page's edge, toward a page turn.
    pub(crate) wheel_build: Option<WheelBuild>,
    /// When the wheel last turned the page (`now`), to drop wheel events for a pause after.
    pub(crate) wheel_turned_at: f64,
    pub(crate) sel: Option<Selection>,
    pub(crate) drag: DragMode,
    /// The pointer is over a text line (in an extracted text layer), as of its last move.
    pub(crate) over_text: bool,
    /// The pointer is over an annotation that reacts to it (a link or a comment), as of its last
    /// move.
    pub(crate) over_annotation: bool,
    /// Where the pointer last moved over the document, in viewport points.
    pub(crate) pointer: Option<[f32; 2]>,
    /// The tool the reader chose; [`State::current_tool`] is the one in use.
    pub(crate) tool: Tool,
    /// Space is held: the Hand tool is the current tool until it's released.
    pub(crate) space_held: bool,
    /// The scroll offset where the pan under way started; `None` when not panning.
    pub(crate) pan_from: Option<[f32; 2]>,
    /// A pointer gesture that started on an annotation (see `annotations`).
    pub(crate) annotation_gesture: Option<AnnotationGesture>,
    /// Where Back and Forward go (see `history`).
    pub(crate) history: History,
    /// The sidebar is open (see `sidebar`); kept when another document opens.
    pub(crate) sidebar_open: bool,
    /// The sidebar tab the reader chose (see [`State::sidebar_tab`]); kept when another
    /// document opens.
    pub(crate) sidebar_tab: SidebarTab,
    /// The sidebar's width (see `sidebar`); kept when another document opens.
    pub(crate) sidebar_width: SidebarWidth,
    /// The pages selected in the Pages view (see `pages`).
    pub(crate) selected_pages: SelectedPages,
    /// The thumbnails' rows in view, as the grid last reported them.
    pub(crate) thumbs_in_view: ThumbsInView,
    /// The open document's outline, as the sidebar's tree shows it (empty without one).
    pub(crate) outline: TreeModel<Entry>,
    /// How many of the tree's rows a PageUp or PageDown moves by: a screen of them.
    pub(crate) outline_page_rows: usize,
    /// The entry whose row a pointer was just released over, which Rune presses next; a press
    /// without one is assistive technology's.
    pub(crate) outline_released: Option<String>,
    /// The comment whose card is open (see `comments`); None while none is.
    pub(crate) card: Option<CommentId>,
    /// Whether the open card showed as of the last frame (see [`State::card_shows`]).
    pub(crate) card_showed: bool,
    /// The web address the "Open link?" dialog asks about; None while it's closed.
    pub(crate) asking_to_open: Option<WebAddress>,
    /// Opens web addresses (see `opener`).
    pub(crate) opener: Box<dyn Opener>,
    /// The web addresses that didn't open, as the opener reports them.
    pub(crate) failed_opens: FailedOpens,
    /// The toast saying a web address didn't open; None while it doesn't show.
    pub(crate) failure_toast: Option<FailureToast>,
    pub(crate) title: Option<String>,
    /// Jobs last handed to the workers, to resubmit only when they change.
    pub(crate) submitted: Vec<(usize, Kind, u32)>,
    /// Ctrl+C waits for the text of selected pages that haven't been extracted yet.
    pub(crate) copy_pending: bool,
    /// The page layout and what it was computed for, computed once per change.
    pub(crate) layout_cache: RefCell<Option<(LayoutKey, Rc<Layout>)>>,
    pub(crate) headless: bool,
}

pub(crate) fn new_state(headless: bool) -> State {
    State {
        workers: None,
        doc: None,
        next_id: 1,
        error: None,
        view_mode: ViewMode::Continuous,
        zoom: 1.0,
        fit: Some(Fit::Width),
        scroll: Rc::new(Cell::new([0.0, 0.0])),
        // The window's opening size less the toolbar, until the first layout reports the real one.
        viewport: [WINDOW.0, WINDOW.1 - TOOLBAR_H],
        scale: Cell::new(1.0),
        now: 0.0,
        zoom_at: 0.0,
        page: 0,
        wheel_build: None,
        wheel_turned_at: f64::NEG_INFINITY,
        sel: None,
        drag: DragMode::None,
        over_text: false,
        over_annotation: false,
        pointer: None,
        tool: Tool::Select,
        space_held: false,
        pan_from: None,
        card: None,
        card_showed: false,
        annotation_gesture: None,
        history: History::default(),
        sidebar_open: false,
        sidebar_tab: SidebarTab::default(),
        sidebar_width: SidebarWidth::default(),
        selected_pages: SelectedPages::default(),
        thumbs_in_view: ThumbsInView::default(),
        outline: outline::tree(Vec::new()),
        outline_page_rows: 1,
        outline_released: None,
        asking_to_open: None,
        opener: if headless { Box::new(HeadlessOpener) } else { Box::new(SystemOpener::new()) },
        // Wakes nothing until `setup` has the window's waker.
        failed_opens: FailedOpens::new(Arc::new(|| {})),
        failure_toast: None,
        title: None,
        submitted: Vec::new(),
        copy_pending: false,
        layout_cache: RefCell::new(None),
        headless,
    }
}

impl State {
    pub(crate) fn open(&mut self, path: &Path, tx: Option<&mut Tx>) {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let bytes: Bytes = match std::fs::read(path) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                self.error = Some(format!("Couldn't read {name}: {e}"));
                return;
            }
        };
        let (sizes, entries, asks_for_outline) = match Document::open(bytes.clone()) {
            Ok(d) => (d.page_sizes(), d.outline(), d.opens_with_outline()),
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
        let max_h = sizes.iter().map(|s| s[1]).fold(1.0, f32::max);
        let pages = sizes.into_iter().map(|size| Page { size, pixels: Pixels::new(), thumb: Pixels::new(), text: None, text_failed: false, links: Vec::new(), comments: Vec::new() }).collect();
        self.doc = Some(Doc { id, name: name.clone(), bytes, pages, max_w, max_h });
        self.error = None;
        self.sel = None;
        self.history = History::default();
        self.outline = outline::tree(entries);
        if asks_for_outline && !self.outline.is_empty() {
            self.sidebar_open = true;
            self.sidebar_tab = SidebarTab::Outline;
        }
        self.asking_to_open = None;
        self.card = None;
        self.copy_pending = false;
        self.page = 0;
        self.selected_pages = SelectedPages::only(0);
        // The grid reports the new document's rows once it's laid out.
        self.thumbs_in_view = ThumbsInView::default();
        self.submitted.clear();
        self.set_fit(self.view_mode.fit());
        self.title = Some(format!("{name} – Pagurus PDF"));
        if let Some(tx) = tx {
            tx.scroll_to_instant("viewport", 0.0, 0.0);
            tx.scroll_to_instant(crate::pages::SCROLL, 0.0, 0.0);
        }
    }

    /// How many pages the open document has (0 without one).
    pub(crate) fn page_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.pages.len())
    }

    /// Page `page`'s text layer, if a document is open and the text is extracted.
    pub(crate) fn page_text(&self, page: usize) -> Option<&Arc<TextPage>> {
        self.doc.as_ref()?.pages[page].text.as_ref()
    }

    pub(crate) fn ask_open(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Open PDF".into(), ..Default::default() }.filter("PDF documents", &["pdf"]);
        tx.open_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(path)) => s.open(&path, Some(tx)),
            Ok(None) => {}
            Err(e) => s.error = Some(format!("Couldn't show the Open dialog: {e}")),
        });
    }
}
