//! The edit list: changes to a document ([`Edit`]), which [`apply_edits`] replays over the
//! original bytes into one incremental update (see `writer`), so that a save writes one
//! revision and undo is a shorter list.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict as HayroDict, Name, ObjectIdentifier};
use hayro::hayro_syntax::page::Rotation;

use crate::links::{Action, Resolver};
use crate::writer::{self, Dict, Obj, Update, Value, WriteError};
use crate::{Bytes, OpenError};
use crate::{outline, page_tree};

/// A change to a document. Page numbers count from 0 in the document as the edits before
/// this one left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Turn pages `pages` by `delta_deg` degrees clockwise (a multiple of 90; negative turns
    /// counter-clockwise).
    RotatePages { pages: Vec<usize>, delta_deg: i32 },
    /// Delete pages `pages`. At least one page must remain. Outline entries that lead to a
    /// deleted page stay as headings, leading nowhere; links to one lead nowhere either.
    DeletePages { pages: Vec<usize> },
    /// Put the pages in the order `new_order`: a permutation of `0..page_count`, where page `i`
    /// of the result was page `new_order[i]`. Every page keeps its object reference, so outline
    /// entries and links follow their pages.
    ReorderPages { new_order: Vec<usize> },
}

impl Edit {
    /// Does it change nothing (no pages named)?
    fn is_empty(&self) -> bool {
        match self {
            Edit::RotatePages { pages, .. } | Edit::DeletePages { pages } => pages.is_empty(),
            Edit::ReorderPages { .. } => false,
        }
    }
}

/// Why edits couldn't be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The base document doesn't open.
    Open(OpenError),
    /// An edit names a page the document doesn't have.
    NoSuchPage(usize),
    /// A rotation that isn't a multiple of 90 degrees.
    BadRotation(i32),
    /// Deleting the pages would leave none.
    NoPagesLeft,
    /// A reorder isn't a permutation of the document's pages.
    BadOrder,
    /// The document is encrypted; editing encrypted documents isn't supported.
    Encrypted,
    /// The document's cross-reference data is damaged, so an update can't be appended to it.
    Damaged,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Open(e) => e.fmt(f),
            EditError::NoSuchPage(p) => write!(f, "The document has no page {}.", p + 1),
            EditError::BadRotation(d) => write!(f, "Pages turn in quarter turns, not by {d}°."),
            EditError::NoPagesLeft => f.write_str("A document keeps at least one page."),
            EditError::BadOrder => f.write_str("A page reorder must list every page once."),
            EditError::Encrypted => f.write_str("Editing encrypted PDFs isn't supported yet."),
            EditError::Damaged => f.write_str("This PDF is too damaged to change."),
        }
    }
}

impl std::error::Error for EditError {}

impl From<WriteError> for EditError {
    fn from(e: WriteError) -> EditError {
        match e {
            WriteError::NoXref => EditError::Damaged,
            WriteError::Encrypted => EditError::Encrypted,
        }
    }
}

/// `base` with `edits` applied, as `base` plus one incremental update holding them all; `base`
/// itself if there are none.
pub fn apply_edits(base: &Bytes, edits: &[Edit]) -> Result<Bytes, EditError> {
    if edits.iter().all(Edit::is_empty) {
        return Ok(base.clone());
    }
    let pdf = Pdf::new(base.clone()).map_err(|e| match e {
        hayro::hayro_syntax::LoadPdfError::Decryption(_) => EditError::Encrypted,
        _ => EditError::Open(OpenError::Invalid),
    })?;
    let pages = pdf.pages();
    // Each page's rotation in degrees, inherited ones resolved, as the edits leave it; by the
    // page's number in the base document, as everything below.
    let mut rotation: Vec<i32> = pages.iter().map(|p| degrees(p.rotation())).collect();
    let mut rotated = BTreeSet::new();
    // The base document's pages, in the order the edits leave them.
    let mut order: Vec<usize> = (0..pages.len()).collect();
    for edit in edits {
        match edit {
            Edit::RotatePages { pages: which, delta_deg } => {
                if delta_deg % 90 != 0 {
                    return Err(EditError::BadRotation(*delta_deg));
                }
                let delta = delta_deg.rem_euclid(360);
                // A page named twice turns once.
                for p in which.iter().copied().collect::<BTreeSet<usize>>() {
                    let base_page = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                    let r = &mut rotation[base_page];
                    *r = (*r + delta) % 360;
                    rotated.insert(base_page);
                }
            }
            Edit::DeletePages { pages: which } => {
                let which: BTreeSet<usize> = which.iter().copied().collect();
                if let Some(&p) = which.iter().find(|&&p| p >= order.len()) {
                    return Err(EditError::NoSuchPage(p));
                }
                if which.len() >= order.len() {
                    return Err(EditError::NoPagesLeft);
                }
                order = order.into_iter().enumerate().filter(|(i, _)| !which.contains(i)).map(|(_, p)| p).collect();
            }
            Edit::ReorderPages { new_order } => {
                if let Some(&p) = new_order.iter().find(|&&p| p >= order.len()) {
                    return Err(EditError::NoSuchPage(p));
                }
                if new_order.len() != order.len() || new_order.iter().collect::<BTreeSet<_>>().len() != order.len() {
                    return Err(EditError::BadOrder);
                }
                order = new_order.iter().map(|&p| order[p]).collect();
            }
        }
    }
    let structural = !order.iter().copied().eq(0..pages.len());
    let kept: BTreeSet<usize> = order.iter().copied().collect();
    let mut update = Update::default();
    // The page dictionaries to write, by base page number.
    let mut changed: BTreeMap<usize, Dict> = BTreeMap::new();
    if structural {
        let tree = page_tree::read(&pdf)?;
        update.set(tree.root_id, Obj::Value(Value::Dict(tree.flat_root(order.iter().map(|&p| tree.leaves[p].id)))));
        for &p in &order {
            if let Some(dict) = tree.flat_page(&tree.leaves[p], pages[p].raw()) {
                changed.insert(p, dict);
            }
        }
        let deleted: BTreeSet<usize> = (0..pages.len()).filter(|p| !kept.contains(p)).collect();
        if !deleted.is_empty() {
            headings_for_deleted(&pdf, &deleted, &mut update);
        }
    }
    for p in rotated.intersection(&kept) {
        let dict = changed.entry(*p).or_insert_with(|| Dict::from_hayro(pages[*p].raw()));
        // On the page itself, which overrides one it inherits.
        dict.set(b"Rotate", Value::Int(i64::from(rotation[*p])));
    }
    for (p, dict) in changed {
        let id = pages[p].raw().obj_id().ok_or(EditError::Damaged)?;
        update.set(id, Obj::Value(Value::Dict(dict)));
    }
    Ok(Arc::new(writer::append(base, &update)?))
}

/// Writes into `update` every outline item of `pdf` that leads to one of base pages `deleted`
/// as a heading: without its `/Dest` or GoTo `/A`, its items under it and after it kept.
fn headings_for_deleted(pdf: &Pdf, deleted: &BTreeSet<usize>, update: &mut Update) {
    let pages = pdf.pages();
    let index_of: HashMap<ObjectIdentifier, usize> =
        pages.iter().enumerate().filter_map(|(i, p)| Some((p.raw().obj_id()?, i))).collect();
    let xref = pdf.xref();
    let catalog = xref.get::<HayroDict<'_>>(xref.root_id());
    let Some(outlines) = catalog.as_ref().and_then(|c| c.get::<HayroDict<'_>>(b"Outlines")) else { return };
    let resolver = Resolver { pages, index_of: &index_of, catalog };
    for item in outline::items(&outlines) {
        let Some(Action::Jump(dest)) = resolver.action(&item) else { continue };
        let Some(id) = item.obj_id().filter(|_| deleted.contains(&dest.page)) else { continue };
        let mut dict = Dict::from_hayro(&item);
        dict.remove(b"Dest");
        if item.get::<HayroDict<'_>>(b"A").and_then(|a| a.get::<Name<'_>>(b"S")).is_some_and(|s| s.as_ref() == b"GoTo")
        {
            dict.remove(b"A");
        }
        update.set(id, Obj::Value(Value::Dict(dict)));
    }
}

fn degrees(r: Rotation) -> i32 {
    match r {
        Rotation::None => 0,
        Rotation::Horizontal => 90,
        Rotation::Flipped => 180,
        Rotation::FlippedHorizontal => 270,
    }
}
