//! The edit list: changes to a document ([`Edit`]), which [`apply_edits`] replays over the
//! original bytes into one incremental update (see `writer`), so that a save writes one
//! revision and undo is a shorter list.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Rotation;

use crate::writer::{self, Dict, Obj, Update, Value, WriteError};
use crate::{Bytes, OpenError};

/// A change to a document. Page numbers count from 0 in the document as the edits before
/// this one left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Turn pages `pages` by `delta_deg` degrees clockwise (a multiple of 90; negative turns
    /// counter-clockwise).
    RotatePages { pages: Vec<usize>, delta_deg: i32 },
}

impl Edit {
    /// Does it change nothing (no pages named)?
    fn is_empty(&self) -> bool {
        match self {
            Edit::RotatePages { pages, .. } => pages.is_empty(),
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
    // Each page's rotation in degrees, inherited ones resolved, as the edits leave it.
    let mut rotation: Vec<i32> = pages.iter().map(|p| degrees(p.rotation())).collect();
    let mut rotated = BTreeSet::new();
    for edit in edits {
        match edit {
            Edit::RotatePages { pages: which, delta_deg } => {
                if delta_deg % 90 != 0 {
                    return Err(EditError::BadRotation(*delta_deg));
                }
                let delta = delta_deg.rem_euclid(360);
                // A page named twice turns once.
                for p in which.iter().copied().collect::<BTreeSet<usize>>() {
                    let r = rotation.get_mut(p).ok_or(EditError::NoSuchPage(p))?;
                    *r = (*r + delta) % 360;
                    rotated.insert(p);
                }
            }
        }
    }
    let mut update = Update::default();
    for p in rotated {
        let page = pages[p].raw();
        let id = page.obj_id().ok_or(EditError::Damaged)?;
        let mut dict = Dict::from_hayro(page);
        // On the page itself, which overrides one it inherits.
        dict.set(b"Rotate", Value::Int(i64::from(rotation[p])));
        update.set(id, Obj::Value(Value::Dict(dict)));
    }
    Ok(Arc::new(writer::append(base, &update)?))
}

fn degrees(r: Rotation) -> i32 {
    match r {
        Rotation::None => 0,
        Rotation::Horizontal => 90,
        Rotation::Flipped => 180,
        Rotation::FlippedHorizontal => 270,
    }
}
