//! The viewer's PDF backend. Everything PDF-specific (hayro today) stays behind this small
//! interface, so the engine can change without touching the app:
//!
//! - [`Document::open`] parses a file's bytes,
//! - [`Document::page_sizes`] gives every page's size in points (after rotation and crop box),
//! - [`Document::render`] rasterizes a page to RGBA,
//! - [`Document::text`] builds a page's text layer for selection ([`text::TextPage`]),
//! - [`Document::links`] reads a page's links and where they lead ([`links::Link`]): places in
//!   the document, or web addresses,
//! - [`Document::comments`] reads a page's comments that react ([`comments::Comment`]), with
//!   their replies and review states,
//! - [`Document::outline`] reads the outline ([`outline::OutlineEntry`]), and
//!   [`Document::opens_with_outline`] whether the document asks to show it,
//! - [`Document::attached_files`] lists the files the document carries ([`AttachedFile`]), and
//!   [`Document::opens_with_attached_files`] whether it asks to show them,
//! - [`Document::restrictions`] says what the document allows to change ([`EditRestrictions`]):
//!   nothing if encrypted, little if certified by a signature,
//! - [`Document::allows_printing`] says whether an encrypted document's permissions allow
//!   printing, and [`pages_to_print`] cuts the pages chosen in a print dialog out of the bytes,
//! - [`apply_edits`] changes a document ([`Edit`]): the original bytes plus one incremental
//!   update, written by our own writer (`writer.rs`, ADR 0003); [`source_page_count`] checks a
//!   PDF to insert; [`TextMark`] is a text mark to make from a selection (its quads from
//!   [`TextPage::mark_quads`]).
//! - [`compact`] writes a document anew with only what it still uses, as one revision (ADR
//!   0007), and [`Document::inventory`] says what a save compares to check it.
//!
//! Replies to comments and the document's own popups are never drawn on the page (see
//! `comments.rs`).
//!
//! A `Document` isn't meant to be shared between threads: each render thread opens its own from
//! the same shared bytes (parsing takes about a millisecond), and keeps a [`Renderer`] for it.
//!
//! Geometry in the text layer uses `kurbo` types (re-exported as [`Point`] and [`Rect`], and in [`text`]);
//! nothing else of hayro is part of this interface.

mod area;
mod attach;
pub mod attached_files;
mod comment_edits;
pub mod comments;
mod compact;
mod edit;
mod insert;
pub mod links;
mod mark;
mod objects;
pub mod outline;
mod page_tree;
mod pdf_date;
mod print;
mod restrictions;
pub mod text;
mod text_string;
mod writer;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::object::{Name, ObjectIdentifier};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub use area::Area;
pub use attach::NewFile;
pub use attached_files::{AttachedFile, FileSize};
pub use comments::{Attachment, Comment, CommentKind, Date, Reply, ReviewState, Verdict};
pub use compact::{CompactError, Compacted, Inventory, compact};
pub use edit::{Edit, EditError, apply_edits, source_page_count};
pub use hayro::kurbo::{Point, Rect};
pub use links::{Action, Destination, Link, Quad, WebAddress};
pub use mark::{Color, LocalTime, TextMark, TextMarkKind};
pub use outline::OutlineEntry;
pub use print::{PrintError, pages_to_print};
pub use restrictions::EditRestrictions;
pub use text::TextPage;

/// A whole PDF file in memory, shared between the UI and render threads.
pub type Bytes = Arc<Vec<u8>>;

/// The largest pixel size of either side of a rendered page.
pub const MAX_RENDER_SIDE: u32 = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// Encrypted with a password we don't have (password entry isn't supported yet).
    Encrypted,
    /// Not a PDF, or too damaged to read.
    Invalid,
    /// A PDF without pages.
    NoPages,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OpenError::Encrypted => "This PDF is password-protected, which isn't supported yet.",
            OpenError::Invalid => "This file isn't a PDF, or it is too damaged to open.",
            OpenError::NoPages => "This PDF has no pages.",
        })
    }
}

impl std::error::Error for OpenError {}

/// A rendered page: straight-alpha sRGB RGBA, `width * height * 4` bytes.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Document {
    pdf: Pdf,
    settings: InterpreterSettings,
    /// Each page's index by its object id, as destinations name pages; built when first needed.
    page_index: OnceCell<HashMap<ObjectIdentifier, usize>>,
}

impl Document {
    pub fn open(bytes: Bytes) -> Result<Document, OpenError> {
        let pdf = load(bytes)?;
        if pdf.pages().is_empty() {
            return Err(OpenError::NoPages);
        }
        let settings = InterpreterSettings {
            annotation_filter: Some(Arc::new(comments::drawn)),
            ..InterpreterSettings::default()
        };
        Ok(Document { pdf, settings, page_index: OnceCell::new() })
    }

    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Every page's `[width, height]` in points, as it displays (rotation and crop box applied).
    pub fn page_sizes(&self) -> Vec<[f32; 2]> {
        self.pdf
            .pages()
            .iter()
            .map(|p| {
                let (w, h) = p.render_dimensions();
                [w.max(1.0), h.max(1.0)]
            })
            .collect()
    }

    /// A renderer for this document, keeping fonts and images cached across its renders.
    pub fn renderer(&self) -> Renderer<'_> {
        Renderer { doc: self, cache: RenderCache::new() }
    }

    /// Rasterize page `index` once (see [`Document::renderer`] for several pages).
    pub fn render(&self, index: usize, scale: f32) -> Rendered {
        self.renderer().render(index, scale)
    }

    /// The text layer of page `index`.
    pub fn text(&self, index: usize) -> TextPage {
        text::extract(&self.pdf.pages()[index], &self.settings)
    }

    /// The links of page `index` that lead somewhere, in the page's own points.
    pub fn links(&self, index: usize) -> Vec<Link> {
        self.resolver().links(index)
    }

    /// The comments of page `index` that react (every one not hidden and not a reply; grouped
    /// ones as one), with their replies, in its annotation order, in the page's own points.
    pub fn comments(&self, index: usize) -> Vec<Comment> {
        comments::read(&self.pdf.pages()[index], self.pdf.xref())
    }

    /// The places in page `index`'s annotations that [`Edit::DeleteComment`] of the one at
    /// `order` takes out, in order: it, its popup, its replies and theirs (review states and
    /// replies without text too), and for a group's head its members, with their popups. Empty
    /// if there's no annotation at `order`. The viewer's own places for comments move by them.
    pub fn deleted_with(&self, index: usize, order: usize) -> Vec<usize> {
        let Some(page) = self.pdf.pages().get(index) else { return Vec::new() };
        let update = writer::Update::default();
        let annots = mark::annots(&writer::Dict::from_hayro(page.raw()), &update, self.pdf.xref());
        comment_edits::deleted_with(&annots, order, &update, self.pdf.xref())
    }

    /// The outline's top-level entries, in order (empty if the document has none).
    pub fn outline(&self) -> Vec<OutlineEntry> {
        outline::read(&self.resolver())
    }

    /// Does the document ask to open with its outline shown (`/PageMode /UseOutlines`)?
    pub fn opens_with_outline(&self) -> bool {
        self.page_mode_is(b"UseOutlines")
    }

    /// The files the document carries, in its name tree's order (empty if it carries none).
    pub fn attached_files(&self) -> Vec<AttachedFile> {
        attached_files::read(self.pdf.xref())
    }

    /// The decoded bytes of the attached file at `index` in [`Document::attached_files`]' order.
    /// None if there's no such file, it carries no data, or its data can't be decoded.
    pub fn attached_file_data(&self, index: usize) -> Option<Vec<u8>> {
        attached_files::data(self.pdf.xref(), index)
    }

    /// Does the document ask to open with its attached files shown (`/PageMode /UseAttachments`)?
    pub fn opens_with_attached_files(&self) -> bool {
        self.page_mode_is(b"UseAttachments")
    }

    /// Is the catalog's `/PageMode` `mode`?
    fn page_mode_is(&self, mode: &[u8]) -> bool {
        let catalog = self.resolver().catalog;
        catalog.and_then(|c| c.get::<Name<'_>>(b"PageMode")).is_some_and(|m| m.as_ref() == mode)
    }

    /// What the document allows to change: nothing if it's encrypted (even with an empty user
    /// password, which opens without asking), what a certifying signature allows, anything if
    /// it has approval signatures only (flagged).
    pub fn restrictions(&self) -> EditRestrictions {
        restrictions::read(restrictions::is_encrypted(&self.pdf), self.pdf.xref())
    }

    /// May the document be printed? Not if it's encrypted and its permissions forbid printing
    /// (as Acrobat obeys them), or can't be read; unencrypted documents always may.
    pub fn allows_printing(&self) -> bool {
        print::allows_printing(&self.pdf)
    }

    /// What turns destinations into places in this document.
    fn resolver(&self) -> links::Resolver<'_> {
        let pages = self.pdf.pages();
        let page_index = self
            .page_index
            .get_or_init(|| pages.iter().enumerate().filter_map(|(i, p)| Some((p.raw().obj_id()?, i))).collect());
        let xref = self.pdf.xref();
        links::Resolver { pages, index_of: page_index, xref, catalog: xref.get(xref.root_id()) }
    }
}

/// `bytes` parsed by hayro, with what keeps it from opening.
pub(crate) fn load(bytes: Bytes) -> Result<Pdf, OpenError> {
    Pdf::new(bytes).map_err(|e| match e {
        LoadPdfError::Decryption(_) => OpenError::Encrypted,
        _ => OpenError::Invalid,
    })
}

/// Renders pages of one [`Document`], reusing parsed fonts and images between them.
pub struct Renderer<'a> {
    doc: &'a Document,
    cache: RenderCache<'a>,
}

impl Renderer<'_> {
    /// Rasterize page `index` at `scale` pixels per point, on white. The scale is reduced if the
    /// result would exceed [`MAX_RENDER_SIDE`] pixels on a side.
    pub fn render(&self, index: usize, scale: f32) -> Rendered {
        let page = &self.doc.pdf.pages()[index];
        let (w, h) = page.render_dimensions();
        let scale = scale.min(MAX_RENDER_SIDE as f32 / w.max(h).max(1.0)).max(0.01);
        let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let pixmap = hayro::render(page, &self.cache, &self.doc.settings, &RenderSettings::default(), &settings);
        // Rendered over opaque white, so premultiplied and straight alpha are the same bytes.
        Rendered {
            width: pixmap.width() as u32,
            height: pixmap.height() as u32,
            rgba: pixmap.data_as_u8_slice().to_vec(),
        }
    }
}
