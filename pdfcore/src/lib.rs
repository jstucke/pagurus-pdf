//! The viewer's PDF backend. Everything PDF-specific (hayro today) stays behind this small
//! interface, so the engine can change without touching the app:
//!
//! - [`Document::open`] parses a file's bytes, and [`Document::open_with_password`] those of a
//!   password-protected one ([`Document::is_password_protected`]),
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
//!   only filling in forms and attaching files (where its permissions allow it) if encrypted,
//!   little if certified by a signature,
//! - [`Document::form_packets`] gives a dynamic form's packets ([`FormPackets`]), which the
//!   `xfa` crate makes a form of,
//! - [`Document::allows_printing`] says whether an encrypted document's permissions allow
//!   printing, and [`pages_to_print`] cuts the pages chosen in a print dialog out of the bytes,
//!   decrypted if the print service couldn't print them otherwise,
//! - [`apply_edits`] changes a document ([`Edit`]): the original bytes plus one incremental
//!   update, written by our own writer (`writer.rs`, ADR 0003); [`source_page_count`] checks a
//!   PDF to insert; [`TextMark`] is a text mark to make from a selection (its quads from
//!   [`TextPage::mark_quads`]).
//! - [`Document::signatures`] finds the document's signatures and document timestamps and
//!   checks each ([`Signature`]): intact, broken or can't be checked, and whether the document
//!   was changed after it (ADR 0009),
//! - [`Document::empty_signature_fields`] lists the signature fields nobody has signed in yet
//!   ([`EmptySignatureField`]),
//! - [`sign`] signs a document in a new signature field or an empty one with a
//!   [`SigningIdentity`], which [`signing::p12::open`] reads from a .p12 file (ADR 0010), as an
//!   incremental update;
//!   [`save_and_sign`] signs what a save writes, and [`Document::may_sign`] says which signatures
//!   the document allows ([`signing`]),
//! - [`prepare_save`] says what a save writes ([`SaveBytes`]): a document written anew with only
//!   what it still uses, as one revision (ADR 0007), once it reads back as the document did, or
//!   the bytes as given ([`SaveOutcome`] says why).
//!
//! Replies to comments and the document's own popups are never drawn on the page (see
//! `comments.rs`).
//!
//! A `Document` isn't meant to be shared between threads: each render thread opens its own from
//! the same shared bytes (parsing takes about a millisecond), and keeps a [`Renderer`] for it.
//!
//! Geometry in the text layer uses `kurbo` types (re-exported as [`Point`] and [`Rect`], and in [`text`]);
//! nothing else of hayro is part of this interface.

mod appearance;
mod area;
mod attach;
pub mod attached_files;
mod comment_edits;
pub mod comments;
mod compact;
mod edit;
mod encrypt;
mod form_packets;
mod insert;
pub mod links;
mod mark;
mod objects;
mod oids;
pub mod outline;
mod page_tree;
mod pdf_date;
mod print;
mod restrictions;
pub mod signatures;
pub mod signing;
pub mod text;
mod text_string;
mod writer;
mod xref_check;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::object::{Name, ObjectIdentifier};
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub use area::Area;
pub use attach::NewFile;
pub use attached_files::{AttachedFile, FileSize};
pub use comments::{Attachment, Comment, CommentKind, Date, Reply, ReviewState, Verdict};
pub use compact::{SaveBytes, SaveOutcome, prepare_save, repair};
pub use edit::{Edit, EditError, apply_edits, apply_edits_with_password, source_page_count};
pub use form_packets::{FormPackets, FormPacketsError};
pub use hayro::kurbo::{Point, Rect};
pub use links::{Action, Destination, Link, Quad, WebAddress};
pub use mark::{Color, LocalTime, TextMark, TextMarkKind};
pub use outline::OutlineEntry;
pub use pdf_date::ClockTime;
pub use print::{PrintError, pages_to_print};
pub use restrictions::EditRestrictions;
pub use signatures::{
    BrokenReason, CantCheckReason, CertificateFault, CertificateFileError, EmptySignatureField, NotVerifiedReason,
    Signature, SignatureFormat, SignatureKind, SignatureOutcome, SignatureSpot, SignerCertificate, SigningTime,
    TimeSource, TrustedCertificate, TrustedKind, TrustedThrough, Verification,
};
pub use signing::p12::{P12Error, P12Identity};
pub use signing::{
    CantSign, IdentitySigner, MaySign, SignError, SignaturePlace, SigningAlgorithm, SigningDetails, SigningError,
    SigningIdentity, identity_signer, save_and_sign, sign,
};
pub use text::TextPage;

use encrypt::Security;
use writer::{BaseXref, WriteError};

/// A whole PDF file in memory, shared between the UI and render threads.
pub type Bytes = Arc<Vec<u8>>;

/// The largest pixel size of either side of a rendered page.
pub const MAX_RENDER_SIDE: u32 = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// Password-protected, and no password (or the empty one) was given.
    PasswordRequired,
    /// Password-protected, and the password given is neither its user nor its owner password.
    WrongPassword,
    /// Encrypted in a way that isn't supported, or with damaged encryption data.
    UnsupportedEncryption,
    /// Not a PDF, or too damaged to read.
    Invalid,
    /// A PDF without pages.
    NoPages,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OpenError::PasswordRequired => "This PDF is password-protected.",
            OpenError::WrongPassword => "Wrong password.",
            OpenError::UnsupportedEncryption => "This PDF uses an encryption that isn't supported.",
            OpenError::Invalid => "This file isn't a PDF, or it is too damaged to open.",
            OpenError::NoPages => "This PDF has no pages.",
        })
    }
}

impl std::error::Error for OpenError {}

impl OpenError {
    /// Is it the document's encryption that keeps it from opening?
    pub(crate) fn is_encryption(&self) -> bool {
        match self {
            OpenError::PasswordRequired | OpenError::WrongPassword | OpenError::UnsupportedEncryption => true,
            OpenError::Invalid | OpenError::NoPages => false,
        }
    }
}

/// A rendered page: straight-alpha sRGB RGBA, `width * height * 4` bytes.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// How damaged a document is ([`Document::damage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// Not in a way that keeps it from being changed (wrong offsets, say, which a save mends).
    None,
    /// An edit or a save could lose some of its objects, as its cross-reference data has no entry
    /// for them, hides them or can't be read; [`repair`] writes it anew with all that's found.
    Repairable,
    /// Likewise, but it can't be written anew: it's signed, encrypted or carries usage rights, or
    /// its last cross-reference section can't be found. It takes no edits.
    Beyond,
}

pub struct Document {
    pdf: Pdf,
    settings: InterpreterSettings,
    /// Each page's index by its object id, as destinations name pages; built when first needed.
    page_index: OnceCell<HashMap<ObjectIdentifier, usize>>,
    /// Its last xref section, which an update points back to; an error if it's damaged (hayro
    /// may still open it by rebuilding its cross-reference data).
    last_xref: Result<BaseXref, WriteError>,
    /// [`Document::damage`], once it's been asked for.
    damage: OnceCell<Damage>,
    /// Its encryption and permissions.
    security: Security,
}

impl Document {
    /// The document in `bytes`, without a password (or with the empty one).
    pub fn open(bytes: Bytes) -> Result<Document, OpenError> {
        Document::open_with_password(bytes, "")
    }

    /// The document in `bytes`, opened with its user or owner password. One that opens without a
    /// password opens with any.
    pub fn open_with_password(bytes: Bytes, password: &str) -> Result<Document, OpenError> {
        let pdf = load_with_password(bytes.clone(), password)?;
        if pdf.pages().is_empty() {
            return Err(OpenError::NoPages);
        }
        let last_xref = BaseXref::read(&bytes);
        let security = Security::read(&pdf, &bytes, password, last_xref.as_ref().ok());
        let settings = InterpreterSettings {
            annotation_filter: Some(Arc::new(comments::drawn)),
            ..InterpreterSettings::default()
        };
        Ok(Document { pdf, settings, page_index: OnceCell::new(), last_xref, damage: OnceCell::new(), security })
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

    /// What the document allows to change: if it's encrypted (even with an empty user password,
    /// which opens without asking), only filling in forms and attaching files, if its
    /// permissions allow it (or its owner password opened it); else what a certifying signature
    /// allows, anything if it has approval signatures only (flagged).
    pub fn restrictions(&self) -> EditRestrictions {
        restrictions::read(self.security.permissions(), self.pdf.xref())
    }

    /// Which signatures the document allows: in an empty signature field it has, and in a new one.
    /// Worked out from every rule that applies, where [`Document::restrictions`] names only the
    /// most restrictive one. Goes through all of the document's cross-reference data each time.
    pub fn may_sign(&self) -> MaySign {
        let readable =
            self.last_xref.as_ref().is_ok_and(|xref| xref_check::leads_to_objects(self.pdf.data().as_ref(), xref));
        let damaged = !readable || self.damage() != Damage::None || !self.security.trailer_matches_encryption();
        signing::may_sign(damaged, self.security.may_sign(), self.pdf.xref())
    }

    /// Whether the document has to be repaired before it takes edits, and whether it can be. Goes
    /// through all of its cross-reference data the first time, and where that's damaged through
    /// its objects.
    pub fn damage(&self) -> Damage {
        *self.damage.get_or_init(|| self.find_damage())
    }

    fn find_damage(&self) -> Damage {
        let Ok(last) = &self.last_xref else { return Damage::Beyond };
        let loses_objects = last.next_object_number(self.pdf.data().as_ref()).is_err()
            || xref_check::leaves_out_used_objects(&self.pdf, last);
        match (loses_objects, self.can_be_rewritten()) {
            (false, _) => Damage::None,
            (true, true) => Damage::Repairable,
            (true, false) => Damage::Beyond,
        }
    }

    /// Can it be written anew (see `compact`)? Not if that would lose its encryption or break a
    /// signature or usage rights.
    pub(crate) fn can_be_rewritten(&self) -> bool {
        // Encrypted, also where only its last trailer says so, or only an earlier one that hayro
        // found when the last one wouldn't do.
        !self.security.is_encrypted()
            && self.security.trailer_matches_encryption()
            && self.restrictions() == EditRestrictions::None
    }

    /// The packets of a dynamic form: None unless the document asks to be laid out from them
    /// (`/NeedsRendering true`) instead of showing its pages, an error if it has none to read.
    pub fn form_packets(&self) -> Option<Result<FormPackets, FormPacketsError>> {
        form_packets::read(self.pdf.xref())
    }

    /// The document's signatures and document timestamps, each checked against the bytes it
    /// was opened from, oldest first, and their signers verified by the certificates the reader
    /// trusts. Empty if it has none.
    pub fn signatures(&self, trusted: &[TrustedCertificate]) -> Vec<Signature> {
        signatures::read(&self.pdf, self.pdf.data().as_ref(), trusted)
    }

    /// Where its signature fields' widgets are, by field name, without checking anything:
    /// cheap enough to read after every edit.
    pub fn signature_spots(&self) -> Vec<SignatureSpot> {
        signatures::spots(&self.pdf)
    }

    /// The document's signature fields nobody has signed in yet, in the order of its field tree.
    /// Cheap enough to read after every edit.
    pub fn empty_signature_fields(&self) -> Vec<EmptySignatureField> {
        signatures::empty_signature_fields(&self.pdf)
    }

    /// Did the document need a password (a non-empty one) to open? An encrypted one may not.
    pub fn is_password_protected(&self) -> bool {
        self.security.is_password_protected()
    }

    /// May the document be printed? Not if it's encrypted and its permissions forbid printing
    /// (as Acrobat obeys them), or can't be read, unless it was opened with its owner password
    /// (a non-empty one); unencrypted documents always may.
    pub fn allows_printing(&self) -> bool {
        self.security.allows_printing()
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
    load_with_password(bytes, "")
}

/// [`load`], with a password.
fn load_with_password(bytes: Bytes, password: &str) -> Result<Pdf, OpenError> {
    Pdf::new_with_password(bytes, password).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) if password.is_empty() => {
            OpenError::PasswordRequired
        }
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => OpenError::WrongPassword,
        LoadPdfError::Decryption(_) => OpenError::UnsupportedEncryption,
        LoadPdfError::Invalid => OpenError::Invalid,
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
