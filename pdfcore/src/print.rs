//! Printing: the bytes to hand the print service ([`pages_to_print`]). Whether a document allows
//! printing at all its security says (see [`crate::Document::allows_printing`]).
//!
//! The print portals ignore the page ranges chosen in their dialog, so the document is cut to
//! those pages first: one incremental update that prunes the page tree in place
//! (`page_tree::Tree::pruned`). Each node that loses pages is rewritten as the same object
//! with only the kids that lead to a chosen page; the catalog, the pages and what they inherit
//! (`/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`) stay as they are, and every `/Parent`
//! stays true. Page tree nodes hold no strings or streams, so nothing in the update needs
//! encrypting, and encrypted documents print their chosen pages too.
//!
//! The print service can't open a password-protected document, and CUPS refuses one whose
//! permissions forbid printing, also where the owner password lifts that. Of these it gets a
//! decrypted copy (`compact::decrypt_to_print`) of the chosen pages.

use std::collections::BTreeSet;
use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::compact;
use crate::page_tree;
use crate::writer::{self, Obj, Update, Value, WriteError};
use crate::{Bytes, Damage, Document, OpenError};

/// Why there are no bytes to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    /// No page of the ranges is in the document, which has `page_count` pages.
    NothingToPrint { page_count: usize },
    /// The document doesn't open.
    Open(OpenError),
    /// The document's page tree or cross-reference data is damaged, so its pages can't be picked
    /// out; the whole document may still print.
    Damaged,
    /// The document is encrypted and its page tree holds strings, which would need encrypting;
    /// the whole document's bytes can still be printed.
    Encrypted,
    /// The document can only be printed decrypted, and is too damaged for that.
    NotDecrypted,
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrintError::NothingToPrint { page_count: 1 } => f.write_str("Nothing to print: the document has 1 page"),
            PrintError::NothingToPrint { page_count } => {
                write!(f, "Nothing to print: the document has {page_count} pages")
            }
            PrintError::Open(e) => e.fmt(f),
            PrintError::Damaged => f.write_str("This PDF is too damaged to print only some of its pages."),
            PrintError::Encrypted => f.write_str("Only all pages of this encrypted PDF can be printed."),
            PrintError::NotDecrypted => f.write_str("This encrypted PDF is too damaged to print."),
        }
    }
}

impl std::error::Error for PrintError {}

impl From<WriteError> for PrintError {
    fn from(e: WriteError) -> PrintError {
        match e {
            WriteError::NoXref => PrintError::Damaged,
            WriteError::Encrypted => PrintError::Encrypted,
        }
    }
}

/// The bytes to print pages `ranges` (0-based, inclusive) of document `base`: in document order,
/// each page once, as the print dialogs themselves print ranges. Pages past the end are left
/// out; [`PrintError::NothingToPrint`] if none are left. `base` itself if that's every page and
/// the print service can print it.
///
/// `password` opens `base` (empty if it opens without). Of a password-protected document, or one
/// whose print permission only the owner password lifts, the bytes are a decrypted copy, if
/// printing is allowed with `password`; otherwise they stay encrypted.
pub fn pages_to_print(base: &Bytes, password: &str, ranges: &[RangeInclusive<usize>]) -> Result<Bytes, PrintError> {
    let doc = Document::open_with_password(base.clone(), password).map_err(PrintError::Open)?;
    let pdf = &doc.pdf;
    let page_count = pdf.pages().len();
    let chosen: BTreeSet<usize> =
        ranges.iter().flat_map(|r| *r.start()..r.end().saturating_add(1).min(page_count)).collect();
    if chosen.is_empty() {
        return Err(PrintError::NothingToPrint { page_count });
    }
    let prints_encrypted = !doc.is_password_protected() && doc.security.permissions_allow_printing();
    if prints_encrypted || !doc.allows_printing() {
        return cut(base, &doc, &chosen);
    }
    // The last trailer doesn't name the encryption hayro found, so the file can't be rewritten.
    if !doc.security.trailer_matches_encryption() {
        return Err(PrintError::NotDecrypted);
    }
    let copy = print_copy(base, &doc, page_count)?;
    if chosen.len() == page_count {
        return Ok(copy);
    }
    // Cut once decrypted, as page tree nodes may hold strings; then written anew once more, so
    // that nothing of the other pages is left.
    let open = |bytes: &Bytes| Document::open(bytes.clone()).map_err(|_| PrintError::NotDecrypted);
    let cut = cut(&copy, &open(&copy)?, &chosen)?;
    print_copy(&cut, &open(&cut)?, chosen.len())
}

/// The copy for printing of `doc`, opened from `bytes`, which has `page_count` pages.
fn print_copy(bytes: &Bytes, doc: &Document, page_count: usize) -> Result<Bytes, PrintError> {
    match compact::decrypt_to_print(bytes, doc) {
        Ok(copy) if copy.inventory.pages == page_count => Ok(copy.bytes),
        _ => Err(PrintError::NotDecrypted),
    }
}

/// `base`, which `doc` was opened from, with only its pages `chosen`; `base` itself if that's all.
fn cut(base: &Bytes, doc: &Document, chosen: &BTreeSet<usize>) -> Result<Bytes, PrintError> {
    if chosen.len() == doc.page_count() {
        return Ok(base.clone());
    }
    // The writer carries over the `/Encrypt` of the trailer it appends to; one that doesn't name
    // the encryption hayro found (a damaged or unusual file) would lose it.
    if !doc.security.trailer_matches_encryption() {
        return Err(PrintError::Damaged);
    }
    // The cut could lose objects that the cross-reference data has no entry for.
    if doc.damage() != Damage::None {
        return Err(PrintError::Damaged);
    }
    let xref = doc.last_xref.as_ref().map_err(|e| e.clone())?;
    let tree = page_tree::read(&doc.pdf).map_err(|_| PrintError::Damaged)?;
    let mut update = Update::default();
    for (id, node) in tree.pruned(chosen).map_err(|_| PrintError::Damaged)? {
        update.set(id, Obj::Value(Value::Dict(node)));
    }
    Ok(Arc::new(writer::append_plain(base, xref, &update)?))
}
