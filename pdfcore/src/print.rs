//! Printing: the bytes to hand the print service ([`pages_to_print`]), and whether a document
//! allows printing at all (see [`crate::Document::allows_printing`]).
//!
//! The print portals ignore the page ranges chosen in their dialog, so the document is cut to
//! those pages first: one incremental update whose only change is the root page tree node (same
//! object, so the catalog needn't change), listing just the chosen pages. A page that hung
//! under another node than the root hangs from a new node of its own that carries what it
//! inherited (`/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`), so it shows as before; no page
//! object is rewritten. Page tree nodes hold no strings or streams, so nothing in the update
//! needs encrypting, and encrypted documents print their chosen pages too (saving them stays
//! Read-only).

use std::collections::BTreeSet;
use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use hayro::hayro_syntax::object::Dict as HayroDict;
use hayro::hayro_syntax::xref::XRef;
use hayro::hayro_syntax::{LoadPdfError, Pdf};

use crate::page_tree;
use crate::writer::{self, Dict, Obj, Update, Value, WriteError};
use crate::{Bytes, OpenError};

/// Why the pages to print can't be cut out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    /// No page of the ranges is in the document, which has `page_count` pages.
    NothingToPrint { page_count: usize },
    /// The document doesn't open.
    Open(OpenError),
    /// The document's page tree or cross-reference data is damaged, so its pages can't be picked
    /// out (all of them still print).
    Damaged,
    /// The document is encrypted and its page tree holds strings, which would need encrypting
    /// (all of its pages still print).
    Encrypted,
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
/// out; [`PrintError::NothingToPrint`] if none are left. `base` itself if that's every page.
pub fn pages_to_print(base: &Bytes, ranges: &[RangeInclusive<usize>]) -> Result<Bytes, PrintError> {
    let pdf = Pdf::new(base.clone()).map_err(|e| {
        PrintError::Open(match e {
            LoadPdfError::Decryption(_) => OpenError::Encrypted,
            _ => OpenError::Invalid,
        })
    })?;
    let page_count = pdf.pages().len();
    let chosen: BTreeSet<usize> =
        ranges.iter().flat_map(|r| *r.start()..=(*r.end()).min(page_count.saturating_sub(1))).collect();
    let chosen: Vec<usize> = chosen.into_iter().filter(|&p| p < page_count).collect();
    if chosen.is_empty() {
        return Err(PrintError::NothingToPrint { page_count });
    }
    if chosen.len() == page_count {
        return Ok(base.clone());
    }
    let tree = page_tree::read(&pdf).map_err(|_| PrintError::Damaged)?;
    let mut next = writer::next_plain_object_number(base)?;
    let mut update = Update::default();
    let mut kids = Vec::new();
    for p in chosen {
        let leaf = &tree.leaves[p];
        if leaf.under_root {
            kids.push(leaf.id);
            continue;
        }
        // A node of its own, so the page inherits from it what it inherited before.
        let id = writer::alloc(&mut next);
        let mut node = Dict::default();
        node.set(b"Type", Value::Name(b"Pages".to_vec()));
        node.set(b"Parent", Value::Ref(tree.root_id));
        node.set(b"Kids", Value::Array(vec![Value::Ref(leaf.id)]));
        node.set(b"Count", Value::Int(1));
        for (key, value) in &leaf.inherited {
            node.set(key, value.clone());
        }
        update.set(id, Obj::Value(Value::Dict(node)));
        kids.push(id);
    }
    // One page per kid, so the root's `/Count` is its number of kids.
    update.set(tree.root_id, Obj::Value(Value::Dict(tree.flat_root(kids.into_iter()))));
    Ok(Arc::new(writer::append_plain(base, &update)?))
}

/// The bit of an encrypted document's permissions (`/P`) that allows printing (bit 3, ISO
/// 32000-1 Table 22).
const PRINT_BIT: i64 = 1 << 2;

/// May document `base` (cross-reference data `xref`) be printed? Not if it's encrypted and its
/// permissions forbid it. Where they can't be read (a damaged last xref section, which hayro
/// rebuilds), it may.
pub(crate) fn allows_printing(base: &[u8], xref: &XRef) -> bool {
    let p = match writer::encrypt(base) {
        None => return true,
        Some(Value::Ref(id)) => xref.get::<HayroDict<'_>>(id).and_then(|d| d.get::<i64>(b"P")),
        Some(Value::Dict(d)) => match d.get(b"P") {
            Some(Value::Int(p)) => Some(*p),
            _ => None,
        },
        Some(_) => None,
    };
    p.is_none_or(|p| p & PRINT_BIT != 0)
}
