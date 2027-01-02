//! The app's state: the open document and its pages, view settings, the selection and the tool;
//! opening a file.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use pdfcore::{
    AttachedFile, Bytes, Comment, Damage, Document, EditRestrictions, Link, MaySign, OpenError, OutlineEntry,
    SaveBytes, TextMarkKind, TextPage,
};
use rune::{FileDialogOptions, Pixels, TextEdit, Tx};
use rune_kit::TreeModel;
use xfa::Message;

use crate::annotations::AnnotationGesture;
use crate::attached_files::AttachedFiles;
use crate::comment_list::CommentList;
use crate::comments::CommentId;
use crate::edit::{EditList, PageId};
use crate::form::FormView;
use crate::form_effects::FormEffects;
use crate::history::History;
use crate::layout::{Layout, LayoutKey};
use crate::marks::{PendingMark, Swatch};
use crate::navigation::Fit;
use crate::opener::{FailedOpens, HeadlessOpener, Opener, SystemOpener};
use crate::outline::{self, Entry};
use crate::overlays::Overlays;
use crate::pages::{DropTarget, SelectedPages, ThumbGesture, ThumbsInView};
use crate::password::Password;
use crate::placing::Placing;
use crate::portal::Portal;
use crate::print::PrintMemory;
use crate::save::file_name;
use crate::selection::{DragMode, Selection};
use crate::sidebar::{SidebarTab, SidebarWidth};
use crate::sign::Clock;
use crate::signature_list::{SignatureFields, SignatureList};
use crate::toast::Toast;
use crate::tool::Tool;
use crate::view_mode::ViewMode;
use crate::wheel::WheelBuild;
use crate::worker::{Kind, Workers};
use crate::{TOOLBAR_H, WINDOW};

/// The viewer's state for one page of the open document.
pub(crate) struct Page {
    /// Which page it is, as pages move (see `edit`).
    pub(crate) id: PageId,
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
    /// Page `id`, `size` points big, with nothing made of it yet.
    pub(crate) fn new(id: PageId, size: [f32; 2]) -> Page {
        Page {
            id,
            size,
            pixels: Pixels::new(),
            thumb: Pixels::new(),
            text: None,
            text_failed: false,
            links: Vec::new(),
            comments: Vec::new(),
        }
    }

    /// Drops what the viewer has made of the page (images, text, links, comments), for a page
    /// an edit changed; it comes again as for a page never shown.
    pub(crate) fn forget_contents(&mut self) {
        self.pixels = Pixels::new();
        self.thumb = Pixels::new();
        self.text = None;
        self.text_failed = false;
        self.links.clear();
        self.comments.clear();
    }

    /// Pixels per point of the image now in `pixels` (0 if none).
    pub(crate) fn rendered_scale(&self) -> f32 {
        self.pixels.size().0 as f32 / self.size[0]
    }
}

/// The open document.
pub(crate) struct Doc {
    pub(crate) id: u64,
    /// Identifies this opened document across edits (unlike `id`, which bumps on each rebuild),
    /// so an async Save As… answer knows whether the same document is still open.
    pub(crate) opened_id: u64,
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    /// The file's bytes as opened, or as repaired (see `repair`), which the edits apply to (see
    /// `edit`).
    pub(crate) base_bytes: Bytes,
    /// The edits made since it opened and the undo/redo cursor (see `edit`).
    pub(crate) edits: EditList,
    /// The ids of the pages of `base_bytes`, in order (see `edit`).
    pub(crate) base_ids: Vec<PageId>,
    /// The bytes the pages show: the original ones with the edits applied.
    pub(crate) bytes: Bytes,
    /// What `bytes` open with (see `password`): the owner password once it unlocked printing.
    pub(crate) password: Password,
    pub(crate) pages: Vec<Page>,
    /// What the document allows to change (encrypted and certified ones are read-only, but
    /// for filling in forms where they allow it).
    pub(crate) restrictions: EditRestrictions,
    /// False when it's encrypted and its permissions forbid printing, until its owner password
    /// unlocks it (see `password`).
    pub(crate) allows_printing: bool,
    /// True once saved to a path via Save As…, suppressing the first-save overwrite warning for it.
    pub(crate) saved_as_new_file: bool,
    /// True once the reader confirmed saving this approval-signed document in place.
    pub(crate) warned_signed: bool,
    /// True once that confirmation was given with the note that deleted pages and comments stay
    /// recoverable from the signed version.
    pub(crate) warned_signed_removals: bool,
    /// Widest page, in points.
    pub(crate) max_w: f32,
    /// Tallest page, in points.
    pub(crate) max_h: f32,
    /// Whether it has to be repaired before it takes edits (see `repair`).
    pub(crate) damage: Damage,
    /// Which signatures it allows.
    pub(crate) may_sign: MaySign,
    /// What the main area shows: the pages, or for a dynamic form the form view or why it can't.
    pub(crate) content: DocContent,
}

/// What an open document shows in the main area (see `form`).
pub(crate) enum DocContent {
    /// Its pages.
    Pages,
    /// The form view, in place of the pages of a dynamic form.
    Form(Box<FormView>),
    /// For a dynamic form that can't show in the form view, why, in one line: the main area
    /// says so in place of the pages.
    UnsupportedForm(String),
}

/// What's read of a document as it opens.
struct Opened {
    /// Each page's size, in points.
    sizes: Vec<[f32; 2]>,
    restrictions: EditRestrictions,
    damage: Damage,
    allows_printing: bool,
    may_sign: MaySign,
    content: DocContent,
    /// The messages its form's opening scripts showed.
    messages: Vec<Message>,
    outline: Vec<OutlineEntry>,
    attached_files: Vec<AttachedFile>,
    comment_list: CommentList,
    signature_fields: SignatureFields,
    /// The sidebar tab it asks to open with; Outline only if it has an outline.
    asks_for_tab: Option<SidebarTab>,
}

impl Opened {
    fn read(document: &Document) -> Opened {
        let outline = document.outline();
        let (content, messages) = DocContent::of(document);
        let asks_for_tab = if document.opens_with_attached_files() {
            Some(SidebarTab::Files)
        } else if document.opens_with_outline() && !outline.is_empty() {
            Some(SidebarTab::Outline)
        } else {
            None
        };
        Opened {
            sizes: document.page_sizes(),
            restrictions: document.restrictions(),
            damage: document.damage(),
            allows_printing: document.allows_printing(),
            may_sign: document.may_sign(),
            content,
            messages,
            outline,
            attached_files: document.attached_files(),
            comment_list: CommentList::read(document),
            signature_fields: SignatureFields::read(document),
            asks_for_tab,
        }
    }
}

impl DocContent {
    /// What `doc` shows, with any messages its form's opening scripts showed.
    pub(crate) fn of(doc: &Document) -> (DocContent, Vec<Message>) {
        match FormView::of(doc) {
            Some(Ok((fv, messages))) => (DocContent::Form(Box::new(fv)), messages),
            Some(Err(why)) => (DocContent::UnsupportedForm(why), Vec::new()),
            None => (DocContent::Pages, Vec::new()),
        }
    }
}

impl Doc {
    /// The form view it shows, if it's a dynamic form that does.
    pub(crate) fn form(&self) -> Option<&FormView> {
        match &self.content {
            DocContent::Form(fv) => Some(fv),
            _ => None,
        }
    }

    /// Does it show its pages (it isn't a dynamic form)?
    pub(crate) fn shows_pages(&self) -> bool {
        matches!(self.content, DocContent::Pages)
    }

    /// [`Doc::form`], to change.
    pub(crate) fn form_mut(&mut self) -> Option<&mut FormView> {
        match &mut self.content {
            DocContent::Form(fv) => Some(fv),
            _ => None,
        }
    }

    /// The folder its file is in, where the dialogs that save something of it start; None if its
    /// path doesn't say.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        self.path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf)
    }
}

/// The widest and tallest of page sizes `sizes`, in points (at least 1).
pub(crate) fn largest(sizes: impl Iterator<Item = [f32; 2]>) -> [f32; 2] {
    sizes.fold([1.0, 1.0], |[w, h], [pw, ph]| [w.max(pw), h.max(ph)])
}

/// What the app keeps about the open document besides [`Doc`]: where the reader is in it, what's
/// selected, the gestures on it, and the sidebar's lists of what it has. Replaced as a whole when a
/// document opens, so nothing of the last one stays. Without a document it's the default.
///
/// It isn't part of [`Doc`] because much of the code that uses it (the sidebar, the gestures)
/// runs without a document too.
#[derive(Default)]
pub(crate) struct PerDoc {
    /// The page the reader is on.
    pub(crate) page: usize,
    /// Single page: wheel travel past the shown page's edge, toward a page turn.
    pub(crate) wheel_build: Option<WheelBuild>,
    pub(crate) sel: Option<Selection>,
    pub(crate) drag: DragMode,
    /// The pointer is over a text line (in an extracted text layer), as of its last move.
    pub(crate) over_text: bool,
    /// The pointer is over an annotation that takes clicks (a link or a comment, say), as of its
    /// last move.
    pub(crate) over_annotation: bool,
    /// The pointer is where a press would choose a place for a signature (see `placing`), as of
    /// its last move.
    pub(crate) over_place: bool,
    /// The scroll offset where the pan under way started; `None` when not panning.
    pub(crate) pan_from: Option<[f32; 2]>,
    /// A pointer gesture that started on an annotation (see `annotations`).
    pub(crate) annotation_gesture: Option<AnnotationGesture>,
    /// Where Back and Forward go (see `history`).
    pub(crate) history: History,
    /// The pages selected in the Pages view (see `pages`).
    pub(crate) selected_pages: SelectedPages,
    /// A pointer press or drag-reorder gesture under way on a thumbnail.
    pub(crate) thumb_gesture: Option<ThumbGesture>,
    /// Where the PDFs of a file drag over the thumbnails would be inserted (see `insert`).
    pub(crate) file_drop: Option<DropTarget>,
    /// The open document's outline, as the sidebar's tree shows it (empty without one).
    pub(crate) outline: TreeModel<Entry>,
    /// The entry whose row a pointer was just released over, which Rune presses next; a press
    /// without one is assistive technology's.
    pub(crate) outline_released: Option<String>,
    /// The open document's attached files, as the sidebar's Files tab lists them.
    pub(crate) attached_files: AttachedFiles,
    /// The open document's comments, as the sidebar's Comments tab lists them.
    pub(crate) comment_list: CommentList,
    /// The open document's signatures and empty signature fields, as the sidebar's Signatures tab
    /// lists them.
    pub(crate) signature_list: SignatureList,
    /// Placing mode, while it's on (see `placing`).
    pub(crate) placing: Option<Placing>,
    /// The comment whose card is open (see `comments`); None while none is.
    pub(crate) card: Option<CommentId>,
    /// Whether the open card showed as of the last frame (see [`State::card_shows`]).
    pub(crate) card_showed: bool,
    /// The open card's text field, where the document takes comment edits: its comment's text
    /// and the reader's typing (see `comments`).
    pub(crate) card_text: TextEdit,
    /// The comment's text as the field last took it from the document; the field's text differs
    /// from it while there's typing to commit.
    pub(crate) card_text_from: String,
    /// What the form's scripts asked for: their messages, Add file… and an email (see
    /// `form_effects`).
    pub(crate) form_effects: FormEffects,
    /// Jobs last handed to the workers, to resubmit only when they change.
    pub(crate) submitted: Vec<(usize, Kind, u32)>,
    /// Ctrl+C waits for the text of selected pages that haven't been extracted yet.
    pub(crate) copy_pending: bool,
    /// A text mark waits for it likewise (see `marks`).
    pub(crate) mark_pending: Option<PendingMark>,
}

pub(crate) struct State {
    pub(crate) workers: Option<Workers>,
    pub(crate) doc: Option<Doc>,
    /// The rest of what's about the open document. The other fields stay when another one opens,
    /// but for those [`State::open_bytes`] sets: the zoom, the scroll offset, the error, the title,
    /// the dialog and menus, and the sidebar if the document asks for one of its tabs.
    pub(crate) per_doc: PerDoc,
    pub(crate) next_id: u64,
    /// Incremented once per `open`, for [`Doc::opened_id`].
    pub(crate) next_opened_id: u64,
    /// The next page's id (see `edit`).
    pub(crate) next_page_id: u64,
    pub(crate) error: Option<String>,
    pub(crate) view_mode: ViewMode,
    pub(crate) zoom: f32,
    /// The automatic zoom that's on; `None` for a zoom chosen by hand.
    pub(crate) fit: Option<Fit>,
    /// Scroll offset, written by the viewport as it scrolls.
    pub(crate) scroll: Rc<Cell<[f32; 2]>>,
    pub(crate) viewport: [f32; 2],
    /// The height of what the form view shows above its sheet (notes), in points, as laid out.
    pub(crate) form_above: f32,
    /// Device pixels per point, read from the environment by the view.
    pub(crate) scale: Cell<f32>,
    pub(crate) now: f64,
    pub(crate) zoom_at: f64,
    /// When the wheel last turned the page (`now`), to drop wheel events for a pause after.
    pub(crate) wheel_turned_at: f64,
    /// Where the pointer last moved over the document, in viewport points.
    pub(crate) pointer: Option<[f32; 2]>,
    /// The tool the reader chose; [`State::current_tool`] is the one in use.
    pub(crate) tool: Tool,
    /// Space is held: the Hand tool is the current tool until it's released.
    pub(crate) space_held: bool,
    /// The sidebar is open (see `sidebar`).
    pub(crate) sidebar_open: bool,
    /// The sidebar tab the reader chose (see [`State::sidebar_tab`]).
    pub(crate) sidebar_tab: SidebarTab,
    /// The sidebar's width (see `sidebar`).
    pub(crate) sidebar_width: SidebarWidth,
    /// The thumbnails' rows in view, as the grid last reported them. It reports only changes, and
    /// another document with as many rows is none, so this stays when one opens.
    pub(crate) thumbs_in_view: ThumbsInView,
    /// The thumbnails' scroll viewport rect `[x, y, w, h]` in window points.
    pub(crate) thumb_viewport: [f32; 4],
    /// The thumbnails' scroll offset, written by its viewport as it scrolls.
    pub(crate) thumb_scroll: Rc<Cell<[f32; 2]>>,
    /// How many of the outline tree's rows a PageUp or PageDown moves by: a screen of them.
    pub(crate) outline_page_rows: usize,
    /// The last key was the Esc that left placing mode: it may still be held, also while another
    /// document opens.
    pub(crate) placing_escaped: bool,
    /// The last number given to a Sign dialog, an attempt to open its file (see `sign`) or a
    /// Settings dialog (see `settings_dialog`).
    pub(crate) last_dialog_number: u64,
    /// The number of the last check of a document's signatures (see `signature_list`). It counts
    /// on when another document opens, so that a late result for the last one isn't taken for the
    /// open one's.
    pub(crate) last_signature_check: u64,
    /// The settings file (see `settings`); None where there's no place for one.
    pub(crate) settings_file: Option<PathBuf>,
    /// The folder with the system's folders, `/`, in which its certificates are looked for (see
    /// `system_issuers`); None in tests, which set one of their own.
    pub(crate) system_root: Option<PathBuf>,
    /// The time, for signing: now, unless a test sets another.
    pub(crate) clock: Clock,
    /// What a form field's text input edits when its field is gone (the document closed under
    /// it), or the Sign dialog's when the dialog is; never shown.
    pub(crate) stray_text: TextEdit,
    /// The dialog and the menus showing (see `overlays`).
    pub(crate) overlays: Overlays,
    /// True once the reader confirmed an in-place overwrite warning in this session.
    pub(crate) warned_overwrite_session: bool,
    /// Opens web addresses (see `opener`).
    pub(crate) opener: Box<dyn Opener>,
    /// The web addresses that didn't open, as the opener reports them.
    pub(crate) failed_opens: FailedOpens,
    /// The toast showing (see `toast`).
    pub(crate) toast: Option<Toast>,
    /// The last print dialog's choice this session, without the pages (see `print`).
    pub(crate) print_memory: PrintMemory,
    /// The print dialog, print job or new email under way (see `portal`).
    pub(crate) portal: Portal,
    /// Whether this system can print (only Linux, through the XDG desktop portal, so far).
    pub(crate) print_supported: bool,
    pub(crate) title: Option<String>,
    /// Where copies of the form to mail go, each in a folder of its own (see `mail`).
    pub(crate) mail_root: PathBuf,
    /// What a save writes (see `save`): `pdfcore::prepare_save`, which tests swap for one whose
    /// compacted rewrite fails.
    pub(crate) prepare_save: fn(&Bytes) -> SaveBytes,
    /// The kind of text mark the Mark button makes (see `marks`): the last one picked this
    /// session.
    pub(crate) mark_kind: TextMarkKind,
    /// The color of new marks: the last one picked this session.
    pub(crate) mark_swatch: Swatch,
    /// Did the last view show the More button: were some toolbar buttons moved into its menu?
    pub(crate) more_shown: Cell<bool>,
    /// Did the last view show the sidebar's dropdown: were its tabs too wide for it?
    pub(crate) sidebar_dropdown_shown: Cell<bool>,
    /// Who makes comments here (see `marks`), read once.
    pub(crate) author: Option<String>,
    /// The page layout and what it was computed for, computed once per change.
    pub(crate) layout_cache: RefCell<Option<(LayoutKey, Rc<Layout>)>>,
    pub(crate) headless: bool,
}

pub(crate) fn new_state(headless: bool) -> State {
    State {
        workers: None,
        doc: None,
        per_doc: PerDoc::default(),
        next_id: 1,
        next_opened_id: 1,
        next_page_id: 0,
        error: None,
        view_mode: ViewMode::Continuous,
        zoom: 1.0,
        fit: Some(Fit::Width),
        scroll: Rc::new(Cell::new([0.0, 0.0])),
        // The window's opening size less the toolbar, until the first layout reports the real one.
        viewport: [WINDOW.0, WINDOW.1 - TOOLBAR_H],
        form_above: 0.0,
        scale: Cell::new(1.0),
        now: 0.0,
        zoom_at: 0.0,
        wheel_turned_at: f64::NEG_INFINITY,
        pointer: None,
        tool: Tool::Select,
        space_held: false,
        stray_text: TextEdit::default(),
        sidebar_open: false,
        sidebar_tab: SidebarTab::default(),
        sidebar_width: SidebarWidth::default(),
        thumbs_in_view: ThumbsInView::default(),
        thumb_viewport: [0.0; 4],
        thumb_scroll: Rc::new(Cell::new([0.0, 0.0])),
        outline_page_rows: 1,
        placing_escaped: false,
        last_dialog_number: 0,
        last_signature_check: 0,
        settings_file: crate::settings::default_file(),
        system_root: crate::system_issuers::default_root(),
        clock: crate::marks::now,
        overlays: Overlays::default(),
        warned_overwrite_session: false,
        opener: if headless { Box::new(HeadlessOpener) } else { Box::new(SystemOpener::new()) },
        // Wakes nothing until `setup` has the window's waker.
        failed_opens: FailedOpens::new(Arc::new(|| {})),
        toast: None,
        print_memory: PrintMemory::default(),
        // Wakes nothing until `setup` has the window's waker.
        portal: Portal::new(Arc::new(|| {})),
        print_supported: cfg!(target_os = "linux"),
        title: None,
        mail_root: crate::mail::default_root(),
        prepare_save: pdfcore::prepare_save,
        mark_kind: TextMarkKind::Highlight,
        mark_swatch: Swatch::Yellow,
        more_shown: Cell::new(false),
        sidebar_dropdown_shown: Cell::new(false),
        author: crate::marks::os_author(),
        layout_cache: RefCell::new(None),
        headless,
    }
}

impl State {
    /// Opens the file at `path` in place of the open document. One that needs a password is
    /// asked about instead (see `password`); one that can't open leaves everything but the error
    /// line as it was.
    pub(crate) fn open(&mut self, path: &Path, tx: Option<&mut Tx>) {
        let name = file_name(path);
        let bytes: Bytes = match std::fs::read(path) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                self.error = Some(format!("Couldn't read {name}: {e}"));
                return;
            }
        };
        match self.open_bytes(path, bytes.clone(), Password::default(), tx) {
            Ok(()) => {}
            Err(OpenError::PasswordRequired) => self.ask_password(path, bytes),
            Err(e) => self.error = Some(format!("{name}: {e}")),
        }
    }

    /// Opens `bytes`, the file at `path`, with `password` in place of the open document; on an
    /// error nothing changes.
    pub(crate) fn open_bytes(
        &mut self,
        path: &Path,
        bytes: Bytes,
        password: Password,
        tx: Option<&mut Tx>,
    ) -> Result<(), OpenError> {
        let opened = Opened::read(&Document::open_with_password(bytes.clone(), password.as_str())?);
        let id = self.next_id;
        self.next_id += 1;
        let opened_id = self.next_opened_id;
        self.next_opened_id += 1;
        if let Some(w) = &self.workers {
            w.set_document(id, bytes.clone(), password.clone());
        }
        let [max_w, max_h] = largest(opened.sizes.iter().copied());
        let first_id = self.next_page_id;
        self.next_page_id += opened.sizes.len() as u64;
        let pages: Vec<Page> = (first_id..).zip(opened.sizes).map(|(id, size)| Page::new(PageId(id), size)).collect();
        let base_ids = pages.iter().map(|p| p.id).collect();
        self.doc = Some(Doc {
            id,
            opened_id,
            path: path.to_path_buf(),
            name: file_name(path),
            base_bytes: bytes.clone(),
            edits: EditList::default(),
            base_ids,
            bytes: bytes.clone(),
            password,
            pages,
            restrictions: opened.restrictions,
            allows_printing: opened.allows_printing,
            saved_as_new_file: false,
            warned_signed: false,
            warned_signed_removals: false,
            max_w,
            max_h,
            damage: opened.damage,
            may_sign: opened.may_sign,
            content: opened.content,
        });
        self.per_doc = PerDoc {
            selected_pages: SelectedPages::only(0),
            outline: outline::tree(opened.outline),
            attached_files: AttachedFiles::new(opened.attached_files),
            comment_list: opened.comment_list,
            signature_list: SignatureList::new(opened.signature_fields),
            form_effects: FormEffects::new(opened.messages),
            ..PerDoc::default()
        };
        self.check_signatures(bytes);
        if let Some(tab) = opened.asks_for_tab {
            self.sidebar_open = true;
            self.sidebar_tab = tab;
        }
        self.error = None;
        self.overlays.dismiss_all();
        // Without pages there are no view modes: the form view fits its width.
        let fit = if self.no_pages() { Fit::Width } else { self.view_mode.fit() };
        self.set_fit(fit);
        self.title = self.window_title();
        // Also without a viewport to report it (a dynamic form that isn't supported).
        self.scroll.set([0.0, 0.0]);
        if let Some(tx) = tx {
            tx.scroll_to_instant("viewport", 0.0, 0.0);
            tx.scroll_to_instant(crate::pages::SCROLL, 0.0, 0.0);
            tx.scroll_to_instant(crate::attached_files::SCROLL, 0.0, 0.0);
            tx.scroll_to_instant(crate::comment_list::SCROLL, 0.0, 0.0);
            tx.scroll_to_instant(crate::signature_list::SCROLL, 0.0, 0.0);
        }
        Ok(())
    }

    /// Is a modal dialog open (see `overlays`), or a form script's message? Nothing behind it
    /// takes keys or dropped files meanwhile.
    pub(crate) fn dialog_open(&self) -> bool {
        self.overlays.has_modal() || self.per_doc.form_effects.shows_message()
    }

    /// A number no Sign or Settings dialog, nor an attempt to open a .p12 file, had yet.
    pub(crate) fn next_dialog_number(&mut self) -> u64 {
        self.last_dialog_number += 1;
        self.last_dialog_number
    }

    /// How many pages the open document has (0 without one).
    pub(crate) fn page_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.pages.len())
    }

    /// Page `page`'s size in points (0 by 0 without a document).
    pub(crate) fn page_size(&self, page: usize) -> [f32; 2] {
        self.doc.as_ref().and_then(|d| d.pages.get(page)).map_or([0.0, 0.0], |p| p.size)
    }

    /// Page `page`'s text layer, if a document is open and the text is extracted.
    pub(crate) fn page_text(&self, page: usize) -> Option<&Arc<TextPage>> {
        self.doc.as_ref()?.pages[page].text.as_ref()
    }

    pub(crate) fn ask_open(&mut self, discarded_doc: Option<(u64, u64)>, tx: &mut Tx) {
        let options =
            FileDialogOptions { title: "Open PDF".into(), ..Default::default() }.filter("PDF documents", &["pdf"]);
        tx.open_file(options, move |s: &mut State, result, tx| match result {
            Ok(Some(path)) => {
                // Re-check dirty state in case edits happened while the async dialog was open;
                // skip only when the reader already chose Discard for this exact document state.
                let already_discarded =
                    discarded_doc.is_some() && s.doc.as_ref().map(|d| (d.opened_id, d.id)) == discarded_doc;
                if already_discarded {
                    s.open(&path, Some(tx));
                } else {
                    s.request_open_path(path, tx);
                }
            }
            Ok(None) => {}
            Err(e) => s.error = Some(format!("Couldn't show the Open dialog: {e}")),
        });
    }
}
