//! The compacted rewrite (ADR 0007): a document's bytes written anew as one revision holding
//! only what the document still uses, so that what an edit removed, earlier revisions and
//! leftover objects are gone from the file.
//!
//! What's kept is every object reachable from the trailer's `/Root` and `/Info`, read through
//! hayro, renumbered 1..n in the order they're reached (the catalog first) with generation 0.
//! Stream data is copied byte for byte, still encoded; `/Length` is written from it. Two kinds
//! of object are dead even where something still names them, as a deleted page or comment would
//! otherwise stay in the file: a page (`/Type /Page`) that isn't in the page tree (named by a
//! link's or named destination's `/Dest`, a structure element's `/Pg`), and an annotation, other
//! than a widget, that's in no page's `/Annots` and is no popup of one there (named by a reply's
//! `/IRT`). A reference to a
//! dead object, or to one that doesn't exist, is written as `null`.
//!
//! The file is written by `writer::write_whole`: the original's header line, the objects, and an
//! xref section of the original's last kind.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict as HayroDict, MaybeRef, Name, Object, ObjectIdentifier};

use crate::writer::{self, Obj, Value, WriteError};
use crate::{Bytes, Document, OpenError};

/// What a document holds, as far as a save checks that a compacted rewrite lost nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    /// How many pages it has.
    pub pages: usize,
    /// How many comments each page has ([`Document::comments`]).
    pub comments: Vec<usize>,
    /// The attached files' names, in order ([`Document::attached_files`]).
    pub attached_files: Vec<String>,
}

/// A compacted rewrite: its bytes, and what they hold, read back from them.
#[derive(Debug, Clone)]
pub struct Compacted {
    pub bytes: Bytes,
    pub inventory: Inventory,
}

/// Why a document couldn't be compacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactError {
    /// The document doesn't open.
    Open(OpenError),
    /// It's encrypted; writing encrypted objects isn't supported.
    Encrypted,
    /// Its cross-reference data is damaged (hayro may still open it by rebuilding it).
    Damaged,
    /// Its last xref section is a stream, which isn't supported yet.
    XrefStream,
    /// The compacted bytes don't open (`OpenError`): a bug in the rewrite.
    Unreadable(OpenError),
}

impl fmt::Display for CompactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompactError::Open(e) => e.fmt(f),
            CompactError::Encrypted => f.write_str("Rewriting encrypted PDFs isn't supported."),
            CompactError::Damaged => f.write_str("Its cross-reference data is damaged."),
            CompactError::XrefStream => f.write_str("Rewriting PDFs with an xref stream isn't supported yet."),
            CompactError::Unreadable(e) => write!(f, "The rewritten file doesn't open: {e}"),
        }
    }
}

impl std::error::Error for CompactError {}

impl From<WriteError> for CompactError {
    fn from(e: WriteError) -> CompactError {
        match e {
            WriteError::NoXref => CompactError::Damaged,
            WriteError::Encrypted => CompactError::Encrypted,
            WriteError::XrefStream => CompactError::XrefStream,
        }
    }
}

impl Document {
    /// What the document holds, for comparing it with a compacted rewrite of it.
    pub fn inventory(&self) -> Inventory {
        Inventory {
            pages: self.page_count(),
            comments: (0..self.page_count()).map(|i| self.comments(i).len()).collect(),
            attached_files: self.attached_files().into_iter().map(|f| f.name).collect(),
        }
    }
}

/// `bytes` as a compacted rewrite (see the module's documentation), with what it holds.
pub fn compact(bytes: &Bytes) -> Result<Compacted, CompactError> {
    if writer::encrypt(bytes).is_some() {
        return Err(CompactError::Encrypted);
    }
    let pdf = crate::load(bytes.clone()).map_err(|e| match e {
        OpenError::Encrypted => CompactError::Encrypted,
        e => CompactError::Open(e),
    })?;
    let (root, info) = writer::root_and_info(bytes)?;
    let (objects, root, info) = reachable(&pdf, root, info).ok_or(CompactError::Damaged)?;
    let out: Bytes = Arc::new(writer::write_whole(bytes, &objects, root, info)?);
    let inventory = Document::open(out.clone()).map_err(CompactError::Unreadable)?.inventory();
    Ok(Compacted { bytes: out, inventory })
}

/// The objects of `pdf` reachable from `root` and `info` (the trailer's), renumbered from 1 in
/// the order they're reached, with `root`'s and `info`'s new identifiers. None if `root` doesn't
/// exist.
fn reachable(
    pdf: &Pdf,
    root: ObjectIdentifier,
    info: Option<ObjectIdentifier>,
) -> Option<(Vec<Obj>, ObjectIdentifier, Option<ObjectIdentifier>)> {
    let xref = pdf.xref();
    let pages: HashSet<ObjectIdentifier> = pdf.pages().iter().filter_map(|p| p.raw().obj_id()).collect();
    let annots = live_annotations(pdf);
    let dead = |dict: &HayroDict<'_>, id: ObjectIdentifier| {
        let name = |key: &[u8]| dict.get::<Name<'_>>(key);
        let is = |key: &[u8], value: &[u8]| name(key).is_some_and(|n| n.as_ref() == value);
        let page = is(b"Type", b"Page") && !pages.contains(&id);
        let annotation = (is(b"Type", b"Annot") || (name(b"Subtype").is_some() && dict.contains_key(b"Rect")))
            && !is(b"Subtype", b"Widget")
            && !annots.contains(&id);
        page || annotation
    };
    let mut kept = Kept::default();
    // Gives `id` a new number and queues it, unless it's numbered, dead or missing.
    let reach = |id: ObjectIdentifier, kept: &mut Kept| {
        if kept.new.contains_key(&id) {
            return;
        }
        let Some(object) = xref.get::<Object<'_>>(id) else { return };
        let obj = match &object {
            Object::Dict(d) if dead(d, id) => return,
            Object::Stream(s) => {
                let mut dict = writer::Dict::from_hayro(s.dict());
                // Written from the data; one given by reference would keep its object.
                dict.remove(b"Length");
                Obj::Stream { dict, data: s.raw_data().into_owned() }
            }
            o => Obj::Value(Value::from_object(o)),
        };
        kept.objects.push(obj);
        kept.new.insert(id, ObjectIdentifier::new(kept.objects.len() as u32, 0));
        kept.todo.push_back(id);
    };
    reach(root, &mut kept);
    if let Some(info) = info {
        reach(info, &mut kept);
    }
    while let Some(id) = kept.todo.pop_front() {
        let mut named = Vec::new();
        match &kept.objects[kept.new[&id].obj_number as usize - 1] {
            Obj::Value(v) => writer::refs(v, &mut named),
            Obj::Stream { dict, .. } => writer::refs(&Value::Dict(dict.clone()), &mut named),
        }
        for r in named {
            reach(r, &mut kept);
        }
    }
    let Kept { new, mut objects, .. } = kept;
    for obj in &mut objects {
        match obj {
            Obj::Value(v) => renumber(v, &new),
            Obj::Stream { dict, .. } => dict.values_mut().for_each(|v| renumber(v, &new)),
        }
    }
    Some((objects, *new.get(&root)?, info.and_then(|i| new.get(&i).copied())))
}

/// The objects a compacted rewrite keeps, as they're found.
#[derive(Default)]
struct Kept {
    /// Each kept object's new identifier, by its old one.
    new: HashMap<ObjectIdentifier, ObjectIdentifier>,
    /// The kept objects, by their new number less one.
    objects: Vec<Obj>,
    /// The kept objects whose references are still to follow, by their old identifiers.
    todo: VecDeque<ObjectIdentifier>,
}

/// The annotations of `pdf`'s pages: those their `/Annots` name, and the popups those name
/// (which some files leave out of `/Annots`).
fn live_annotations(pdf: &Pdf) -> HashSet<ObjectIdentifier> {
    let xref = pdf.xref();
    let mut live = HashSet::new();
    for page in pdf.pages().iter() {
        let annots = match page.raw().get_raw::<Array<'_>>(b"Annots") {
            Some(MaybeRef::Ref(r)) => xref.get::<Array<'_>>(r.into()),
            Some(MaybeRef::NotRef(a)) => Some(a),
            None => None,
        };
        for item in annots.iter().flat_map(|a| a.raw_iter()) {
            let MaybeRef::Ref(r) = item else { continue };
            live.insert(ObjectIdentifier::from(r));
            if let Some(popup) = xref.get::<HayroDict<'_>>(r.into()).and_then(|a| a.get_ref(b"Popup")) {
                live.insert(popup.into());
            }
        }
    }
    live
}

/// Renames the objects `v` names, at any depth, as `new` says; one it doesn't name becomes
/// `null`.
fn renumber(v: &mut Value, new: &HashMap<ObjectIdentifier, ObjectIdentifier>) {
    match v {
        Value::Ref(id) => *v = new.get(id).map_or(Value::Null, |&id| Value::Ref(id)),
        Value::Array(items) => items.iter_mut().for_each(|v| renumber(v, new)),
        Value::Dict(d) => d.values_mut().for_each(|v| renumber(v, new)),
        _ => {}
    }
}
