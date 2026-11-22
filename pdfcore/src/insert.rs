//! Inserting the pages of another PDF (the source) into a document: each page's object graph
//! copied into the update under new object numbers, and the source's outline appended to the
//! document's.
//!
//! Everything a copied page reaches is copied with it (contents, resources, annotations and
//! their appearances, fonts, images), streams with their data as encoded and their `/Filter`
//! kept. What a page inherits from the source's page tree is written on it; its `/Parent` is the
//! document's root page tree node. A reference to one of the source's pages (an annotation's
//! `/P`, a link's or outline entry's destination) becomes one to the page's copy, or `null` for a
//! page not copied; a destination leading to `null` is dropped, so the link or outline entry leads
//! nowhere. Named destinations are looked up in the source and written as explicit ones, as the
//! names mean nothing in the document; a name the source doesn't have stays as it is. The
//! source's page tree nodes, catalog and structure tree aren't copied (references to them become
//! `null`), nor is its form's field tree (`/AcroForm`).

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict as HayroDict, Name, Object, ObjectIdentifier};
use hayro::hayro_syntax::page::A4;
use hayro::hayro_syntax::xref::XRef;

use crate::Bytes;
use crate::edit::EditError;
use crate::links::named_destination;
use crate::page_tree::INHERITED;
use crate::writer::{Dict, Obj, Update, Value};
use crate::{page_tree, restrictions};

/// How many top-level outline items are followed before an outline is taken as looping.
const MAX_OUTLINE_ITEMS: usize = 100_000;

/// Source PDF `bytes`, opened to copy pages from. An error if it doesn't open, is encrypted (even
/// with an empty user password), has no pages, or has a page tree its pages can't be copied from.
pub(crate) fn open_source(bytes: &Bytes) -> Result<Pdf, EditError> {
    let pdf = Pdf::new(bytes.clone()).map_err(|e| match e {
        hayro::hayro_syntax::LoadPdfError::Decryption(_) => EditError::SourceEncrypted,
        _ => EditError::SourceInvalid,
    })?;
    // It opened with the empty password; one no file has fails only if it's encrypted.
    if Pdf::new_with_password(bytes.clone(), restrictions::NO_PASSWORD).is_err() {
        return Err(EditError::SourceEncrypted);
    }
    if pdf.pages().is_empty() || page_tree::read(&pdf).is_err() {
        return Err(EditError::SourceInvalid);
    }
    Ok(pdf)
}

/// A new object's identifier: number `next`, which moves on.
fn alloc(next: &mut u32) -> ObjectIdentifier {
    let id = ObjectIdentifier::new(*next, 0);
    *next += 1;
    id
}

/// Copies objects of a source into an update under new numbers.
struct Copier<'a> {
    xref: &'a XRef,
    /// The source's catalog, for its named destinations.
    catalog: Option<HayroDict<'a>>,
    /// Each source object met so far: its copy, or None if it becomes `null`.
    map: HashMap<ObjectIdentifier, Option<ObjectIdentifier>>,
    /// Source objects with a number given but not copied yet, with it.
    todo: Vec<(ObjectIdentifier, ObjectIdentifier)>,
}

/// Is `d` a node no copy takes along: the page tree's, the catalog, or the structure tree's root?
fn left_behind(d: &HayroDict<'_>) -> bool {
    d.get::<Name<'_>>(b"Type")
        .is_some_and(|t| [b"Pages".as_slice(), b"Catalog", b"StructTreeRoot"].contains(&t.as_ref()))
}

/// Is `v` an explicit destination whose page is `null` (a page not copied)?
fn leads_to_null(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Array(a)) if matches!(a.first(), Some(Value::Null)))
}

fn is_goto(d: &Dict) -> bool {
    matches!(d.get(b"S"), Some(Value::Name(n)) if n == b"GoTo")
}

/// The name a destination `v` gives, if it's a named one.
fn name_of(v: Option<&Value>) -> Option<Vec<u8>> {
    match v? {
        Value::Name(n) | Value::String(n) => Some(n.clone()),
        _ => None,
    }
}

impl<'a> Copier<'a> {
    fn new(pdf: &'a Pdf) -> Self {
        let xref = pdf.xref();
        Copier { xref, catalog: xref.get(xref.root_id()), map: HashMap::new(), todo: Vec::new() }
    }

    /// A reference to source object `id`'s copy, numbering it from `next` the first time.
    fn map_ref(&mut self, id: ObjectIdentifier, next: &mut u32) -> Value {
        if let Some(copy) = self.map.get(&id) {
            return copy.map_or(Value::Null, Value::Ref);
        }
        let copied = match self.xref.get::<Object<'a>>(id) {
            None => false,
            Some(Object::Dict(d)) => !left_behind(&d),
            Some(_) => true,
        };
        let copy = copied.then(|| alloc(next));
        self.map.insert(id, copy);
        if let Some(copy) = copy {
            self.todo.push((id, copy));
        }
        copy.map_or(Value::Null, Value::Ref)
    }

    /// `v` with its references to source objects turned into references to their copies.
    fn remap(&mut self, v: Value, next: &mut u32) -> Value {
        match v {
            Value::Ref(id) => self.map_ref(id, next),
            Value::Array(items) => Value::Array(items.into_iter().map(|i| self.remap(i, next)).collect()),
            Value::Dict(d) => Value::Dict(self.remap_dict(d, next)),
            other => other,
        }
    }

    /// Dictionary `d` remapped (see [`Copier::remap`]), its named destinations made explicit and
    /// destinations to pages not copied dropped.
    fn remap_dict(&mut self, mut d: Dict, next: &mut u32) -> Dict {
        // Destinations and actions given by reference, written in place, so they can be told
        // apart, resolved and dropped as the ones given directly.
        let keys: &[&[u8]] = if is_goto(&d) { &[b"Dest", b"A", b"D"] } else { &[b"Dest", b"A"] };
        for &key in keys {
            if let Some(v) = self.inline(d.get(key)) {
                d.set(key, v);
            }
        }
        if let Some(dest) = name_of(d.get(b"Dest")).and_then(|n| self.named(&n)) {
            d.set(b"Dest", dest);
        }
        if is_goto(&d)
            && let Some(dest) = name_of(d.get(b"D")).and_then(|n| self.named(&n))
        {
            d.set(b"D", dest);
        }
        for v in d.values_mut() {
            *v = self.remap(std::mem::replace(v, Value::Null), next);
        }
        if leads_to_null(d.get(b"Dest")) {
            d.remove(b"Dest");
        }
        if matches!(d.get(b"A"), Some(Value::Dict(a)) if is_goto(a) && leads_to_null(a.get(b"D"))) {
            d.remove(b"A");
        }
        d
    }

    /// The object `v` refers to, if it's a reference to an array, a name, a string or a
    /// dictionary (not a stream), as a value still to remap.
    fn inline(&self, v: Option<&Value>) -> Option<Value> {
        let Some(Value::Ref(id)) = v else { return None };
        match self.xref.get::<Object<'a>>(*id)? {
            o @ (Object::Array(_) | Object::Name(_) | Object::String(_) | Object::Dict(_)) => {
                Some(Value::from_object(&o))
            }
            _ => None,
        }
    }

    /// The source's explicit destination named `name`, as a value still to remap.
    fn named(&self, name: &[u8]) -> Option<Value> {
        let arr = named_destination(self.catalog.as_ref()?, name)?;
        Some(Value::from_object(&Object::Array(arr)))
    }

    /// Copies every object numbered but not copied yet into `update`, and what they reach.
    fn run(&mut self, update: &mut Update, next: &mut u32) {
        while let Some((id, copy)) = self.todo.pop() {
            let obj = match self.xref.get::<Object<'a>>(id) {
                Some(Object::Stream(s)) => {
                    let mut dict = Dict::from_hayro(s.dict());
                    // Written from the data.
                    dict.remove(b"Length");
                    Obj::Stream { dict: self.remap_dict(dict, next), data: s.raw_data().into_owned() }
                }
                Some(o) => Obj::Value(self.remap(Value::from_object(&o), next)),
                None => Obj::Value(Value::Null),
            };
            update.set(copy, obj);
        }
    }
}

/// The new version of object `id` of `xref`'s document: as `update` has it so far, else as the
/// document has it. None if it's no dictionary.
fn current_dict(update: &Update, xref: &XRef, id: ObjectIdentifier) -> Option<Dict> {
    match update.get(id) {
        Some(Obj::Value(Value::Dict(d))) => Some(d.clone()),
        Some(_) => None,
        None => xref.get::<HayroDict<'_>>(id).map(|d| Dict::from_hayro(&d)),
    }
}

/// The top-level items of the outline whose root is `outlines` (in the document of `xref`), by
/// reference, in order.
fn top_level(xref: &XRef, outlines: &HayroDict<'_>) -> Vec<ObjectIdentifier> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut at = outlines.get_ref(b"First").map(ObjectIdentifier::from);
    while let Some(id) = at {
        let Some(item) = xref.get::<HayroDict<'_>>(id) else { break };
        if out.len() >= MAX_OUTLINE_ITEMS || !seen.insert(id) {
            break;
        }
        out.push(id);
        at = item.get_ref(b"Next").map(ObjectIdentifier::from);
    }
    out
}

/// How many entries top-level outline items `items` (of the document of `xref`) show: each, and
/// the ones under each open one that show (its positive `/Count`).
fn shown(xref: &XRef, items: &[ObjectIdentifier]) -> i64 {
    let below = |id| xref.get::<HayroDict<'_>>(id).and_then(|d| d.get::<i64>(b"Count")).unwrap_or(0).max(0);
    items.iter().map(|&id| 1 + below(id)).sum()
}

/// The document's outline root, as the sources' outlines are appended to it.
struct OutlineRoot {
    id: ObjectIdentifier,
    dict: Dict,
    /// Its last top-level item; None if it has none.
    last: Option<ObjectIdentifier>,
    /// How many entries it shows.
    shown: i64,
    /// It's new, so the catalog must be changed to name it.
    new: bool,
}

/// A source's top-level outline items to append, as copied.
struct Chain {
    first: ObjectIdentifier,
    last: ObjectIdentifier,
    /// How many entries it shows.
    shown: i64,
}

/// The document's outline, as the sources' outlines are appended to it.
pub(crate) struct OutlineAppend<'a> {
    pdf: &'a Pdf,
    /// The outline's root, once a source needs it.
    root: Option<OutlineRoot>,
    chains: Vec<Chain>,
}

impl<'a> OutlineAppend<'a> {
    /// Appending to document `pdf`'s outline.
    pub(crate) fn new(pdf: &'a Pdf) -> Self {
        OutlineAppend { pdf, root: None, chains: Vec::new() }
    }

    /// The outline root's object, numbered from `next` if the document has none of its own.
    fn root_id(&mut self, next: &mut u32) -> ObjectIdentifier {
        if let Some(root) = &self.root {
            return root.id;
        }
        let xref = self.pdf.xref();
        let catalog = xref.get::<HayroDict<'_>>(xref.root_id());
        let existing = catalog.as_ref().and_then(|c| c.get_ref(b"Outlines")).map(ObjectIdentifier::from);
        let outlines = catalog.as_ref().and_then(|c| c.get::<HayroDict<'_>>(b"Outlines"));
        let items = outlines.as_ref().map(|o| top_level(xref, o)).unwrap_or_default();
        let (last, shown) = (items.last().copied(), shown(xref, &items));
        let mut dict = outlines.as_ref().map(Dict::from_hayro).unwrap_or_default();
        dict.set(b"Type", Value::Name(b"Outlines".to_vec()));
        let (id, new) = match existing.filter(|_| outlines.is_some()) {
            Some(id) => (id, false),
            None => (alloc(next), true),
        };
        self.root = Some(OutlineRoot { id, dict, last, shown, new });
        id
    }

    /// Writes the outline's changes into `update`: the root, the item before each appended
    /// chain, each chain's first item, and the catalog if it gets an outline.
    pub(crate) fn finish(self, update: &mut Update) {
        let Some(OutlineRoot { id, dict: mut root, mut last, shown: mut count, new }) = self.root else { return };
        if self.chains.is_empty() {
            return;
        }
        let xref = self.pdf.xref();
        for Chain { first, last: chain_last, shown } in self.chains {
            match last {
                Some(prev) => {
                    if let Some(mut d) = current_dict(update, xref, prev) {
                        d.set(b"Next", Value::Ref(first));
                        update.set(prev, Obj::Value(Value::Dict(d)));
                    }
                    if let Some(mut d) = current_dict(update, xref, first) {
                        d.set(b"Prev", Value::Ref(prev));
                        update.set(first, Obj::Value(Value::Dict(d)));
                    }
                }
                None => root.set(b"First", Value::Ref(first)),
            }
            last = Some(chain_last);
            count += shown;
        }
        if let Some(last) = last {
            root.set(b"Last", Value::Ref(last));
        }
        root.set(b"Count", Value::Int(count));
        update.set(id, Obj::Value(Value::Dict(root)));
        if new && let Some(mut catalog) = current_dict(update, xref, xref.root_id()) {
            catalog.set(b"Outlines", Value::Ref(id));
            update.set(xref.root_id(), Obj::Value(Value::Dict(catalog)));
        }
    }
}

/// Copies pages `pages` (0-based, in order) of source `src` into `update`, as kids of the root
/// node of the document's page tree `target` (inheriting nothing from it), numbering new objects from `next`; `rotate` gives a
/// page's new `/Rotate`, if it changed. Appends the source's outline to `outline`. Returns the
/// copies' objects, in the order of `pages`.
pub(crate) fn copy_pages(
    src: &Pdf,
    pages: &[usize],
    target: &page_tree::Tree<'_>,
    rotate: &dyn Fn(usize) -> Option<i32>,
    next: &mut u32,
    update: &mut Update,
    outline: &mut OutlineAppend<'_>,
) -> Result<Vec<ObjectIdentifier>, EditError> {
    let tree = page_tree::read(src).map_err(|_| EditError::SourceInvalid)?;
    let src_pages = src.pages();
    let mut copier = Copier::new(src);
    // Every page first, so references between them find their copies (or `null`); the
    // catalog and root node too, should they lack their `/Type`.
    for id in tree.leaves.iter().map(|l| l.id).chain([tree.root_id, src.xref().root_id()]) {
        copier.map.insert(id, None);
    }
    let copies: Vec<ObjectIdentifier> = pages
        .iter()
        .map(|&p| {
            let copy = alloc(next);
            copier.map.insert(tree.leaves[p].id, Some(copy));
            copy
        })
        .collect();
    for (&p, &copy) in pages.iter().zip(&copies) {
        let mut dict = Dict::from_hayro(src_pages[p].raw());
        for (key, value) in &tree.leaves[p].inherited {
            dict.set(key, value.clone());
        }
        dict.remove(b"Parent");
        // What the document's root node gives its pages, this page has of its own.
        for key in INHERITED.into_iter().filter(|k| target.root_gives(k)) {
            if !matches!(dict.get(key), None | Some(Value::Null)) {
                continue;
            }
            let own = match key {
                b"MediaBox" => Value::Array([A4.x0, A4.y0, A4.x1, A4.y1].into_iter().map(Value::Real).collect()),
                // The media box, set above if the document's root gives one.
                b"CropBox" => match dict.get(b"MediaBox") {
                    Some(m) => m.clone(),
                    None => continue,
                },
                b"Rotate" => Value::Int(0),
                _ => Value::Dict(Dict::default()),
            };
            dict.set(key, own);
        }
        let mut dict = copier.remap_dict(dict, next);
        dict.set(b"Parent", Value::Ref(target.root_id));
        if let Some(r) = rotate(p) {
            dict.set(b"Rotate", Value::Int(i64::from(r)));
        }
        update.set(copy, Obj::Value(Value::Dict(dict)));
    }
    let catalog = copier.catalog.clone();
    if let Some(outlines) = catalog.as_ref().and_then(|c| c.get::<HayroDict<'_>>(b"Outlines")) {
        let items = top_level(src.xref(), &outlines);
        if let (Some(&first), Some(&last)) = (items.first(), items.last()) {
            let target = outline.root_id(next);
            if let Some(src_root) = catalog.as_ref().and_then(|c| c.get_ref(b"Outlines")) {
                copier.map.insert(src_root.into(), Some(target));
            }
            let first = copier.map_ref(first, next);
            let last = copier.map_ref(last, next);
            let shown = shown(src.xref(), &items);
            if let (Value::Ref(first), Value::Ref(last)) = (first, last) {
                outline.chains.push(Chain { first, last, shown });
            }
        }
    }
    copier.run(update, next);
    Ok(copies)
}
