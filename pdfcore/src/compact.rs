//! What a save writes ([`prepare_save`]), and the compacted rewrite (ADR 0007): a document's
//! bytes written anew as one revision holding only what the document still uses, so that what an
//! edit removed, earlier revisions and leftover objects are gone from the file.
//!
//! A save writes the compacted rewrite of a document that's neither signed, certified, encrypted
//! nor carries usage rights, once reading it back shows the same pages, comments on each page,
//! attached files and form packets as the document. A rewrite would break a signature or usage
//! rights (ADR 0008), and isn't written encrypted: those documents are saved as given (their
//! edits an incremental update, ADR 0003), as is a damaged one (whose last xref section can't be
//! read, or that needs a [`repair`]: the rewrite, but of all objects found in the file), which takes
//! no edits. When the rewrite fails or loses something, the bytes as given, with why.
//!
//! What's kept is every object reachable from the trailer's `/Root` and `/Info`, read through
//! hayro, renumbered 1..n in the order they're reached (the catalog first) with generation 0.
//! Stream data is copied byte for byte, still encoded; `/Length` is written from it. Two kinds
//! of object are dead even where something still names them, as a deleted page or comment would
//! otherwise stay in the file: a page (`/Type /Page`) that isn't in the page tree (named by a
//! link's or named destination's `/Dest`, a structure element's `/Pg`), and an annotation, other
//! than a widget, that's in no page's `/Annots` and that no annotation there names as its popup or
//! as the comment it replies to (a deleted comment, named by a structure element's `/OBJR`). A reference to a
//! dead object, or to one that doesn't exist, is written as `null`.
//!
//! The file is written by `writer::write_whole`: the original's header line, the objects, and an
//! xref section of the original's last kind: after a table, plain objects and a table; after an
//! xref stream, the dictionaries and other objects that aren't streams packed into Flate object
//! streams, and an xref stream.
//!
//! An encrypted document is only rewritten for printing ([`decrypt_to_print`]): without its
//! encryption (stream data is decrypted, and the `/Crypt` filter gone), and without what printing
//! its pages doesn't need (see [`PrintCopy`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict as HayroDict, MaybeRef, Name, Object, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

use crate::writer::{self, Obj, Value};
use crate::{Bytes, Damage, Document, EditError, OpenError, objects};

/// What a save of a document writes ([`prepare_save`]).
#[derive(Debug, Clone)]
pub struct SaveBytes {
    pub bytes: Bytes,
    pub outcome: SaveOutcome,
}

/// Which bytes [`SaveBytes`] holds, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// The compacted rewrite, which reads back as the document it came from.
    Compacted,
    /// The bytes as given (an edited document's: the original plus an incremental update): the
    /// document is signed, certified, encrypted or carries usage rights.
    Incremental,
    /// The bytes as given: the document's last xref section can't be read (hayro rebuilt its
    /// cross-reference data), or it needs a [`repair`], so no edit applied to it.
    Damaged,
    /// The bytes as given, though they should have been compacted: `reason` says why they
    /// weren't, so removed content may still be in them.
    Fallback { reason: String },
}

/// What a save of `bytes`, a document's current bytes, writes (see the module's documentation).
pub fn prepare_save(bytes: &Bytes) -> SaveBytes {
    match checked_rewrite(bytes) {
        Ok(compacted) => SaveBytes { bytes: compacted, outcome: SaveOutcome::Compacted },
        Err(outcome) => SaveBytes { bytes: bytes.clone(), outcome },
    }
}

/// `bytes` as a checked compacted rewrite, or why a save writes them as given.
fn checked_rewrite(bytes: &Bytes) -> Result<Bytes, SaveOutcome> {
    let fallback = |e: &dyn fmt::Display| SaveOutcome::Fallback { reason: e.to_string() };
    let doc = match Document::open(bytes.clone()) {
        Ok(doc) => doc,
        Err(e) if e.is_encryption() => return Err(SaveOutcome::Incremental),
        Err(e) => return Err(fallback(&e)),
    };
    if !doc.can_be_rewritten() {
        return Err(SaveOutcome::Incremental);
    }
    // The rewrite would drop what doesn't show, for good; `repair` finds it.
    if doc.damage() != Damage::None {
        return Err(SaveOutcome::Damaged);
    }
    let rewritten = rewrite(bytes, &doc, false).map_err(|e| match e {
        CompactError::Damaged => SaveOutcome::Damaged,
        e => fallback(&e),
    })?;
    checked(rewritten, &doc.inventory()).map_err(|reason| SaveOutcome::Fallback { reason })
}

/// `bytes`, a document that needs a repair before it takes edits ([`Damage::Repairable`]), written
/// anew with all objects found in the file, whatever its cross-reference data says; `bytes` itself
/// if it needs none. It may have more pages than before, which didn't show. What an object is comes
/// from its last version in the file, so some content may be outdated, or not found at all.
/// [`EditError::Damaged`] if that doesn't work, or finds fewer pages than showed.
pub fn repair(bytes: &Bytes) -> Result<Bytes, EditError> {
    let doc = Document::open(bytes.clone()).map_err(EditError::Open)?;
    match doc.damage() {
        Damage::None => return Ok(bytes.clone()),
        Damage::Repairable => {}
        Damage::Beyond => return Err(EditError::Damaged),
    }
    // hayro looks for the objects itself if there's no cross-reference data where the file says.
    let mut searched = bytes.to_vec();
    searched.extend_from_slice(b"\n");
    let nowhere = searched.len();
    searched.extend_from_slice(format!("startxref\n{nowhere}\n%%EOF\n").as_bytes());
    let mut found = Document::open(Arc::new(searched)).map_err(|_| EditError::Damaged)?;
    let same_root = doc.last_xref.as_ref().is_ok_and(|last| last.root_and_info().0 == found.pdf.xref().root_id());
    if !same_root || found.page_count() < doc.page_count() {
        return Err(EditError::Damaged);
    }
    found.last_xref = doc.last_xref;
    let rewritten = rewrite(bytes, &found, false).map_err(|_| EditError::Damaged)?;
    checked(rewritten, &found.inventory()).map_err(|_| EditError::Damaged)
}

/// `compacted`'s bytes, if they hold what `expected` says the document they came from does.
fn checked(compacted: Compacted, expected: &Inventory) -> Result<Bytes, String> {
    if compacted.inventory != *expected {
        return Err(format!("the compacted document holds {:?}, not {expected:?}", compacted.inventory));
    }
    Ok(compacted.bytes)
}

/// What a document holds, as far as a save checks that a compacted rewrite lost nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inventory {
    /// How many pages it has.
    pub pages: usize,
    /// How many comments each page has ([`Document::comments`]).
    pub comments: Vec<usize>,
    /// The attached files' names, in order ([`Document::attached_files`]).
    pub attached_files: Vec<String>,
    /// A dynamic form's packets ([`Document::form_packets`]): each one's name and decoded
    /// length, in order; empty for any other document.
    pub form_packets: Vec<(String, usize)>,
}

/// A compacted rewrite: its bytes, and what they hold, read back from them.
#[derive(Debug, Clone)]
pub(crate) struct Compacted {
    pub bytes: Bytes,
    pub inventory: Inventory,
}

/// Why a document couldn't be compacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompactError {
    /// Its cross-reference data is damaged (hayro may still open it by rebuilding it).
    Damaged,
    /// The compacted bytes don't open (`OpenError`): a bug in the rewrite.
    Unreadable(OpenError),
}

impl fmt::Display for CompactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompactError::Damaged => f.write_str("Its cross-reference data is damaged."),
            CompactError::Unreadable(e) => write!(f, "The rewritten file doesn't open: {e}"),
        }
    }
}

impl Document {
    /// What the document holds, for comparing it with a compacted rewrite of it.
    pub(crate) fn inventory(&self) -> Inventory {
        Inventory {
            pages: self.page_count(),
            comments: (0..self.page_count()).map(|i| self.comments(i).len()).collect(),
            attached_files: self.attached_files().into_iter().map(|f| f.name).collect(),
            form_packets: match self.form_packets() {
                Some(Ok(p)) => p.packets.into_iter().map(|(name, bytes)| (name, bytes.len())).collect(),
                _ => Vec::new(),
            },
        }
    }
}

/// `doc`, opened from `bytes`, as a compacted rewrite without its encryption (if it has any),
/// holding only what printing its pages needs. hayro decrypts the strings and streams as it reads
/// them; a stream it can't decrypt is empty, as it is on screen.
pub(crate) fn decrypt_to_print(bytes: &Bytes, doc: &Document) -> Result<Compacted, CompactError> {
    rewrite(bytes, doc, true)
}

/// `doc`, opened from `bytes`, as a compacted rewrite, `to_print` as [`decrypt_to_print`] makes
/// it.
fn rewrite(bytes: &Bytes, doc: &Document, to_print: bool) -> Result<Compacted, CompactError> {
    let xref = doc.last_xref.as_ref().map_err(|_| CompactError::Damaged)?;
    let (root, info) = xref.root_and_info();
    let info = info.filter(|_| !to_print);
    let (objects, root, info) = reachable(&doc.pdf, root, info, to_print).ok_or(CompactError::Damaged)?;
    let out: Bytes = Arc::new(writer::write_whole(bytes, xref, &objects, root, info));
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
    to_print: bool,
) -> Option<(Vec<Obj>, ObjectIdentifier, Option<ObjectIdentifier>)> {
    let xref = pdf.xref();
    let pages: HashSet<ObjectIdentifier> = pdf.pages().iter().filter_map(|p| p.raw().obj_id()).collect();
    let annots = live_annotations(pdf);
    let print_copy = to_print.then(|| PrintCopy::of(xref, root, &annots));
    let dead = |dict: &HayroDict<'_>, id: ObjectIdentifier| {
        let name = |key: &[u8]| dict.get::<Name<'_>>(key);
        let is = |key: &[u8], value: &[u8]| name(key).is_some_and(|n| n.as_ref() == value);
        let page = is(b"Type", b"Page") && !pages.contains(&id);
        let untyped_annotation = name(b"Type").is_none() && name(b"Subtype").is_some() && dict.contains_key(b"Rect");
        let annotation =
            (is(b"Type", b"Annot") || untyped_annotation) && !is(b"Subtype", b"Widget") && !annots.contains(&id);
        page || annotation
    };
    let mut kept = Kept::default();
    // Gives `id` a new number and queues it, unless it's numbered, dead or missing.
    let reach = |id: ObjectIdentifier, kept: &mut Kept| {
        if kept.new.contains_key(&id) {
            return;
        }
        if print_copy.as_ref().is_some_and(|p| p.dead.contains(&id)) {
            return;
        }
        let Some(object) = xref.get::<Object<'_>>(id) else { return };
        let obj = match &object {
            Object::Dict(d) if dead(d, id) => return,
            // Also because hayro garbles one that the encryption leaves out, other than the catalog's.
            Object::Stream(s)
                if to_print && s.dict().get::<Name<'_>>(b"Type").is_some_and(|n| n.as_ref() == b"Metadata") =>
            {
                return;
            }
            Object::Stream(s) => {
                let mut dict = writer::Dict::from_hayro(s.dict());
                // Written from the data; one given by reference would keep its object.
                dict.remove(b"Length");
                if to_print {
                    drop_crypt_filter(xref, s.dict(), &mut dict);
                }
                Obj::Stream { dict, data: s.raw_data().into_owned() }
            }
            Object::Dict(d) if to_print => {
                let mut dict = writer::Dict::from_hayro(d);
                if let Some(p) = &print_copy {
                    p.trim(&mut dict, id == root, pages.contains(&id));
                }
                Obj::Value(Value::Dict(dict))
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
            Obj::Stream { dict, .. } => dict.values().for_each(|v| writer::refs(v, &mut named)),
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

/// What a copy made for printing leaves out, as it would hold text of pages that aren't printed or
/// of the document as a whole: of the catalog, all that doesn't change how pages draw (outline,
/// names with attached files and scripts, metadata, ...); the form fields without a widget on a
/// page; the structure tree; article threads; metadata streams. What a page's resources name stays, also if only
/// another page that shares them draws it.
struct PrintCopy {
    /// The form fields, structure elements and threads left out, wherever something names them.
    dead: HashSet<ObjectIdentifier>,
    /// The catalog's `/AcroForm`, cut to what drawing the fields needs.
    form: Option<writer::Dict>,
}

impl PrintCopy {
    /// The catalog's entries that stay.
    const CATALOG: [&[u8]; 8] = [
        b"Type",
        b"Version",
        b"Extensions",
        b"Pages",
        b"OCProperties",
        b"OutputIntents",
        b"ViewerPreferences",
        b"AcroForm",
    ];
    /// The form's entries that stay: not `/XFA`, which holds every field's value again.
    const FORM: [&[u8]; 5] = [b"Fields", b"NeedAppearances", b"DR", b"DA", b"Q"];
    /// The entries a page loses.
    const PAGE: [&[u8]; 6] = [b"B", b"PieceInfo", b"Metadata", b"AF", b"AA", b"Thumb"];

    /// For the document of `xref` with catalog `root`, whose pages' annotations are `annots`.
    fn of(xref: &XRef, root: ObjectIdentifier, annots: &HashSet<ObjectIdentifier>) -> PrintCopy {
        let catalog = xref.get::<HayroDict<'_>>(root);
        let entry = |key: &[u8]| catalog.as_ref().and_then(|c| c.get_raw::<Object<'_>>(key));
        let mut form =
            catalog.as_ref().and_then(|c| c.get::<HayroDict<'_>>(b"AcroForm")).map(|f| writer::Dict::from_hayro(&f));
        if let Some(form) = &mut form {
            form.keep_only(&PrintCopy::FORM);
        }
        let mut dead = HashSet::new();
        if let Some(fields) = form.as_ref().and_then(|f| f.get(b"Fields")) {
            named_below(xref, fields.clone(), b"Kids", &mut dead);
        }
        // The fields on a page stay: the widgets there and what they're under, also if that
        // doesn't list them.
        let mut live = HashSet::new();
        for &annot in annots {
            let mut field = Some(annot);
            while let Some(id) = field.filter(|&id| live.insert(id)) {
                field = xref.get::<HayroDict<'_>>(id).and_then(|d| d.get_ref(b"Parent")).map(Into::into);
            }
        }
        dead.retain(|id| !live.contains(id));
        for (key, below) in [(b"StructTreeRoot".as_slice(), b"K".as_slice()), (b"Threads", b"F")] {
            if let Some(v) = entry(key) {
                named_below(xref, Value::from_hayro(&v), below, &mut dead);
            }
        }
        PrintCopy { dead, form }
    }

    /// Takes out of `dict`, a copy of the catalog, of a page or of another dictionary, what the
    /// copy leaves out.
    fn trim(&self, dict: &mut writer::Dict, is_catalog: bool, is_page: bool) {
        if is_catalog {
            dict.keep_only(&PrintCopy::CATALOG);
            if let Some(mut form) = self.form.clone() {
                self.drop_dead(&mut form, b"Fields");
                dict.set(b"AcroForm", Value::Dict(form));
            }
        } else if is_page {
            PrintCopy::PAGE.iter().for_each(|key| dict.remove(key));
        } else {
            self.drop_dead(dict, b"Kids");
        }
    }

    /// Takes the dead objects out of `dict`'s array `key`, rather than leaving `null`s.
    fn drop_dead(&self, dict: &mut writer::Dict, key: &[u8]) {
        if let Some(Value::Array(items)) = dict.get(key) {
            let live = items.iter().filter(|v| !matches!(v, Value::Ref(id) if self.dead.contains(id)));
            let live = Value::Array(live.cloned().collect());
            dict.set(key, live);
        }
    }
}

/// Adds the objects `v` names to `out`, with those under them through entry `key`.
fn named_below(xref: &XRef, v: Value, key: &[u8], out: &mut HashSet<ObjectIdentifier>) {
    let mut todo = vec![v];
    while let Some(v) = todo.pop() {
        match v {
            Value::Ref(id) if out.insert(id) => {
                todo.extend(xref.get::<Object<'_>>(id).map(|o| Value::from_object(&o)));
            }
            Value::Array(items) => todo.extend(items),
            Value::Dict(d) => todo.extend(d.get(key).cloned()),
            _ => {}
        }
    }
}

/// Takes the `/Crypt` filter, which says how a stream is encrypted, and its parameters out of
/// `dict`, the copy of a decrypted `stream`'s dictionary: the copy's data has gone through it.
fn drop_crypt_filter(xref: &XRef, stream: &HayroDict<'_>, dict: &mut writer::Dict) {
    // Entries given by reference stay references: one that doesn't resolve ends hayro's `iter`.
    let values = |key: &[u8]| -> Vec<Value> {
        match stream.get::<Object<'_>>(key) {
            Some(Object::Array(a)) => a.raw_iter().map(|v| Value::from_hayro(&v)).collect(),
            Some(o) => vec![Value::from_object(&o)],
            None => Vec::new(),
        }
    };
    let is_crypt = |v: &Value| match v {
        Value::Name(n) => n == b"Crypt",
        Value::Ref(id) => xref.get::<Name<'_>>(*id).is_some_and(|n| n.as_ref() == b"Crypt"),
        _ => false,
    };
    let mut filters = values(b"Filter");
    let Some(at) = filters.iter().position(is_crypt) else { return };
    filters.remove(at);
    let mut params = values(b"DecodeParms");
    if at < params.len() {
        params.remove(at);
    }
    for (key, left) in [(b"Filter".as_slice(), filters), (b"DecodeParms", params)] {
        if left.is_empty() {
            dict.remove(key);
        } else {
            dict.set(key, Value::Array(left));
        }
    }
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

/// The annotations of `pdf`'s pages: those their `/Annots` name, and the popups and the
/// comments replied to (`/IRT`) that those name, and so on (some files leave popups out of
/// `/Annots`, and a reply whose comment is on no page is still a reply, not drawn).
fn live_annotations(pdf: &Pdf) -> HashSet<ObjectIdentifier> {
    let xref = pdf.xref();
    let mut live = HashSet::new();
    // The annotations whose popups and comments replied to are still to add.
    let mut todo: Vec<HayroDict<'_>> = Vec::new();
    for page in pdf.pages().iter() {
        let annots = match page.raw().get_raw::<Array<'_>>(b"Annots") {
            Some(MaybeRef::Ref(r)) => xref.get::<Array<'_>>(r.into()),
            Some(MaybeRef::NotRef(a)) => Some(a),
            None => None,
        };
        for (id, annot) in annots.into_iter().flat_map(|a| objects::dicts(a, xref)) {
            if id.is_none_or(|id| live.insert(id)) {
                todo.push(annot);
            }
        }
    }
    while let Some(annot) = todo.pop() {
        for key in [b"Popup".as_slice(), b"IRT"] {
            let Some(r) = annot.get_ref(key) else { continue };
            if live.insert(r.into())
                && let Some(next) = xref.get::<HayroDict<'_>>(r.into())
            {
                todo.push(next);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn inventory(comments: Vec<usize>) -> Inventory {
        Inventory { pages: comments.len(), comments, attached_files: vec!["a.txt".into()], form_packets: Vec::new() }
    }

    #[test]
    fn a_rewrite_that_reads_back_with_less_than_its_document_isnt_saved() {
        let bytes: Bytes = Arc::new(b"rewritten".to_vec());
        let compacted = |comments| Compacted { bytes: bytes.clone(), inventory: inventory(comments) };
        assert_eq!(checked(compacted(vec![1, 0]), &inventory(vec![1, 0])), Ok(bytes.clone()));
        let lost_a_comment = checked(compacted(vec![0, 0]), &inventory(vec![1, 0])).unwrap_err();
        assert!(
            lost_a_comment.contains("comments: [0, 0]") && lost_a_comment.contains("comments: [1, 0]"),
            "{lost_a_comment}"
        );
    }
}
