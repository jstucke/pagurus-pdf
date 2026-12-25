//! The edit list: changes to a document ([`Edit`]), which [`apply_edits`] replays over the
//! original bytes into one incremental update (see `writer`), so that a save writes one
//! revision and undo is a shorter list.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict as HayroDict, Name, ObjectIdentifier};
use hayro::hayro_syntax::page::Rotation;

use crate::attach::{FileTree, NewFile};
use crate::comment_edits;
use crate::comment_edits::Missing;
use crate::insert::{self, OutlineAppend};
use crate::links::{Action, Resolver};
use crate::mark::{self, Color, LocalTime, OnPage, TextMark};
use crate::writer::{self, Dict, Obj, Update, Value, WriteError};
use crate::{Bytes, Damage, EditRestrictions, OpenError, Point};
use crate::{outline, page_tree};

/// A change to a document. Page numbers count from 0 in the document as the edits before
/// this one left it.
#[derive(Debug, Clone, PartialEq)]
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
    /// Insert every page of each PDF of `sources`, in order, before page `at` (`page_count` puts
    /// them at the end). The pages keep their contents, resources and annotations; their links
    /// and outline entries lead to their copies, and each source's outline is appended to the
    /// document's (see `insert`). A source that's encrypted or isn't a PDF is refused.
    InsertPages { at: usize, sources: Vec<Bytes> },
    /// Attach files `files` to the document, in order, each alongside any of the same name
    /// (see `attach`). Changes no page.
    AttachFiles { files: Vec<NewFile> },
    /// Take the attached file at `index` (in [`crate::Document::attached_files`]' order) out of
    /// the document; its bytes stay in the earlier revision (see `attach`). Changes no page.
    RemoveAttachedFile { index: usize },
    /// Mark words with a text mark (see `mark`): one comment on each page they're on, appended
    /// to its comments. A mark on a page an edit after it deletes goes with it.
    AddTextMark(TextMark),
    /// Set the text of the comment at place `order` in page `page`'s annotations (see
    /// [`crate::Comment::order`]; a group's is its head's) to `text`, its lines a `\n` apart, as
    /// changed at `time`: its author stays, its rich text goes (see `comment_edits`). Changes no
    /// other page.
    SetText { page: usize, order: usize, text: String, time: LocalTime },
    /// Set the color of the text mark at place `order` in page `page`'s annotations (as for
    /// [`Edit::SetText`]) to `color`, as changed at `time`: it's drawn anew in it over its
    /// words, whichever app made it, and so are the text marks grouped with it (see
    /// `comment_edits`). Changes no other page.
    SetColor { page: usize, order: usize, color: Color, time: LocalTime },
    /// Delete the comment at place `order` in page `page`'s annotations (as for
    /// [`Edit::SetText`]) with its popup, its replies and theirs, and a group's members (see
    /// [`crate::Document::deleted_with`]): the later annotations move up by the places they
    /// took. Their objects stay in the earlier revision, unreferenced; one an edit before it
    /// made isn't written at all. Changes no other page.
    DeleteComment { page: usize, order: usize },
    /// Fill in the document's dynamic form (ADR 0008): `datasets` and `form` are the new
    /// datasets and form packets (the form state, its checksum matching the template and
    /// `datasets`), each written as a new version of its packet's stream (added to `/XFA` if it
    /// has none). Of several, the last counts. Changes no page.
    FillForm { datasets: Bytes, form: Bytes },
}

/// What each kind of edit is, for the code that keeps the edit list: everything that differs
/// between kinds, apart from making the edit (in [`apply_edits`]), is answered here.
impl Edit {
    /// Does it change nothing (no pages or files named)?
    fn is_empty(&self) -> bool {
        match self {
            Edit::RotatePages { pages, .. } | Edit::DeletePages { pages } => pages.is_empty(),
            Edit::ReorderPages { .. } => false,
            Edit::InsertPages { sources, .. } => sources.is_empty(),
            Edit::AttachFiles { files } => files.is_empty(),
            Edit::RemoveAttachedFile { .. } => false,
            Edit::AddTextMark(mark) => mark.marked_pages().next().is_none(),
            Edit::SetText { .. } | Edit::SetColor { .. } | Edit::DeleteComment { .. } | Edit::FillForm { .. } => false,
        }
    }

    /// May a document with `restrictions` take it?
    pub fn allowed_by(&self, restrictions: EditRestrictions) -> bool {
        match self {
            Edit::RotatePages { .. }
            | Edit::DeletePages { .. }
            | Edit::ReorderPages { .. }
            | Edit::InsertPages { .. } => restrictions.can_edit_pages(),
            Edit::AttachFiles { .. } | Edit::RemoveAttachedFile { .. } => restrictions.can_edit_attached_files(),
            Edit::AddTextMark(_) | Edit::SetText { .. } | Edit::SetColor { .. } | Edit::DeleteComment { .. } => {
                restrictions.can_edit_comments()
            }
            Edit::FillForm { .. } => restrictions.can_fill_forms(),
        }
    }

    /// The pages whose contents it changes, by number before it, so that whatever was drawn or
    /// read from the others still holds. Deleted, reordered and inserted pages aren't changed:
    /// they go, move, or are new (see [`Edit::move_pages`]).
    pub fn changed_pages(&self) -> Vec<usize> {
        match self {
            Edit::RotatePages { pages, .. } => pages.clone(),
            Edit::AddTextMark(mark) => mark.marked_pages().map(|(p, _)| p).collect(),
            Edit::SetText { page, .. } | Edit::SetColor { page, .. } | Edit::DeleteComment { page, .. } => {
                vec![*page]
            }
            Edit::DeletePages { .. }
            | Edit::ReorderPages { .. }
            | Edit::InsertPages { .. }
            | Edit::AttachFiles { .. }
            | Edit::RemoveAttachedFile { .. }
            | Edit::FillForm { .. } => Vec::new(),
        }
    }

    /// Moves `pages`, one item per page of the document before it, as it moves the pages, so it
    /// holds one item per page after it; `inserted` are the items for the pages it brings in,
    /// in order. Pages it names that `pages` doesn't have are passed over (on such an edit
    /// [`apply_edits`] fails anyway).
    pub fn move_pages<T: Copy>(&self, pages: &mut Vec<T>, inserted: &[T]) {
        match self {
            Edit::InsertPages { at, .. } => {
                let at = (*at).min(pages.len());
                pages.splice(at..at, inserted.iter().copied());
            }
            Edit::DeletePages { pages: gone } => {
                let gone: BTreeSet<usize> = gone.iter().copied().collect();
                let mut i = 0;
                pages.retain(|_| {
                    i += 1;
                    !gone.contains(&(i - 1))
                });
            }
            Edit::ReorderPages { new_order } => {
                *pages = new_order.iter().filter_map(|&p| pages.get(p).copied()).collect();
            }
            Edit::RotatePages { .. }
            | Edit::AttachFiles { .. }
            | Edit::RemoveAttachedFile { .. }
            | Edit::AddTextMark(_)
            | Edit::SetText { .. }
            | Edit::SetColor { .. }
            | Edit::DeleteComment { .. }
            | Edit::FillForm { .. } => {}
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
    /// The document is encrypted, and the edit isn't one that its permissions allow (only
    /// filling in forms and attaching or removing files can be), or the password that opens it
    /// wasn't given.
    Encrypted,
    /// The document is damaged so that an update could lose some of its objects; [`crate::repair()`]
    /// writes it anew, and that takes edits ([`Damage::Repairable`]).
    NeedsRepair,
    /// The document's cross-reference data is damaged, so an update can't be appended to it, and
    /// it can't be repaired.
    Damaged,
    /// A PDF to insert is encrypted (even with an empty password).
    SourceEncrypted,
    /// A file to insert isn't a PDF, or it's too damaged to copy pages from.
    SourceInvalid,
    /// An edit names an attached file the document doesn't have (by its place in the list).
    NoSuchFile(usize),
    /// An edit names a comment page `page` doesn't have: nothing at place `order` of its
    /// annotations.
    NoSuchComment { page: usize, order: usize },
    /// An edit that changes a text mark names a comment on page `page`, at place `order` of its
    /// annotations, that isn't one.
    NotATextMark { page: usize, order: usize },
    /// A form edit on a document without a dynamic form's packets (`/AcroForm /XFA`).
    NoForm,
    /// A form edit that would add a packet to an `/XFA` array written inline in the catalog:
    /// the catalog is never changed (ADR 0008).
    FormInCatalog,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Open(e) => e.fmt(f),
            EditError::NoSuchPage(p) => write!(f, "The document has no page {}.", p + 1),
            EditError::BadRotation(d) => write!(f, "Pages turn in quarter turns, not by {d}°."),
            EditError::NoPagesLeft => f.write_str("A document keeps at least one page."),
            EditError::BadOrder => f.write_str("A page reorder must list every page once."),
            EditError::Encrypted => f.write_str("This encrypted PDF can't be changed this way."),
            EditError::NeedsRepair => {
                f.write_str("This PDF is damaged and has to be repaired before it can be changed.")
            }
            EditError::Damaged => f.write_str("This PDF is too damaged to change."),
            EditError::SourceEncrypted => {
                f.write_str("It is password-protected; inserting pages from encrypted PDFs isn't supported yet.")
            }
            EditError::SourceInvalid => f.write_str("It isn't a PDF, or it is too damaged to insert pages from."),
            EditError::NoSuchFile(i) => write!(f, "The document has no attached file {}.", i + 1),
            EditError::NoSuchComment { page, order } => {
                write!(f, "Page {} has no comment at place {} of its annotations.", page + 1, order + 1)
            }
            EditError::NotATextMark { page, order } => {
                write!(f, "The comment at place {} of page {}'s annotations isn't a text mark.", order + 1, page + 1)
            }
            EditError::NoForm => f.write_str("The document has no dynamic form to fill in."),
            EditError::FormInCatalog => {
                f.write_str("The form can't be saved without changing the document's catalog, which isn't supported.")
            }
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

/// How many pages PDF `bytes` would insert (see [`Edit::InsertPages`]); an error if it can't be
/// inserted: [`EditError::SourceEncrypted`] or [`EditError::SourceInvalid`].
pub fn source_page_count(bytes: &Bytes) -> Result<usize, EditError> {
    Ok(insert::open_source(bytes)?.pages().len())
}

/// A page of the document the edits build: one of the base document's, by its number there, or
/// page `page` of `sources[source]`, the PDFs inserted in edit order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PageKey {
    Base(usize),
    Inserted { source: usize, page: usize },
}

/// A change to one page's comments, to write once the pages are in place.
struct CommentChange<'e> {
    /// The page.
    page: PageKey,
    /// What changes there.
    change: Change<'e>,
}

/// What a [`CommentChange`] does.
enum Change<'e> {
    /// Adds a text mark's annotation over `quads` (see `mark`).
    Mark { mark: &'e TextMark, quads: &'e [[Point; 4]] },
    /// Sets the text of the comment at `order` (see `comment_edits`); `page_number` is its
    /// page's number as the edit names it, for an error.
    Text { page_number: usize, order: usize, text: &'e str, time: LocalTime },
    /// Sets the color of the text mark at `order` (see `comment_edits`); `page_number` as for
    /// [`Change::Text`].
    Color { page_number: usize, order: usize, color: Color, time: LocalTime },
    /// Deletes the comment at `order` and what goes with it (see `comment_edits`);
    /// `page_number` as for [`Change::Text`].
    Delete { page_number: usize, order: usize },
}

/// `base` with `edits` applied, as `base` plus one incremental update holding them all; `base`
/// itself if there are none. `base` opens without a password (see [`apply_edits_with_password`]).
pub fn apply_edits(base: &Bytes, edits: &[Edit]) -> Result<Bytes, EditError> {
    apply_edits_with_password(base, "", edits)
}

/// [`apply_edits`] on `base`, which opens with `password` (its user or owner password; one
/// that opens without a password opens with any). Of an encrypted document only edits its
/// [`EditRestrictions`] allow are taken (filling in forms and attaching or removing files, where
/// its permissions allow it), and the update is encrypted as the document is, with the key from
/// `password`.
pub fn apply_edits_with_password<'a>(
    base: &Bytes,
    password: &str,
    edits: impl IntoIterator<Item = &'a Edit>,
) -> Result<Bytes, EditError> {
    apply(base, password, &edits.into_iter().collect::<Vec<_>>())
}

/// What [`apply_edits_with_password`] does, apart from it so it's compiled once, not for each
/// kind of iterator.
fn apply(base: &Bytes, password: &str, edits: &[&Edit]) -> Result<Bytes, EditError> {
    if edits.iter().all(|e| e.is_empty()) {
        return Ok(base.clone());
    }
    let doc = crate::Document::open_with_password(base.clone(), password).map_err(|e| match e {
        e if e.is_encryption() => EditError::Encrypted,
        e => EditError::Open(e),
    })?;
    let encryption = if doc.security.is_encrypted() {
        let restrictions = doc.restrictions();
        if !edits.iter().all(|e| e.is_empty() || e.allowed_by(restrictions)) {
            return Err(EditError::Encrypted);
        }
        Some(doc.security.encryption(password).ok_or(EditError::Encrypted)?)
    } else {
        None
    };
    match doc.damage() {
        Damage::None => {}
        Damage::Repairable => return Err(EditError::NeedsRepair),
        Damage::Beyond => return Err(EditError::Damaged),
    }
    let (pdf, last_xref) = (doc.pdf, doc.last_xref);
    let pages = pdf.pages();
    // The inserted PDFs, in edit order.
    let mut sources: Vec<Pdf> = Vec::new();
    // Each page's rotation in degrees, inherited ones resolved, as the edits leave it.
    let mut rotation: HashMap<PageKey, i32> =
        pages.iter().enumerate().map(|(i, p)| (PageKey::Base(i), degrees(p.rotation()))).collect();
    let mut rotated = BTreeSet::new();
    // The attached files' name tree, once an edit changes it.
    let mut files: Option<FileTree> = None;
    // The pages, in the order the edits leave them.
    let mut order: Vec<PageKey> = (0..pages.len()).map(PageKey::Base).collect();
    // The changes to the pages' comments, a page at a time, in edit order: a comment's place in
    // its page's annotations counts the marks the edits before it added.
    let mut comments: Vec<CommentChange<'_>> = Vec::new();
    // The datasets and form packets the last form edit leaves.
    let mut form_packets: Option<(&Bytes, &Bytes)> = None;
    for &edit in edits {
        match edit {
            Edit::RotatePages { pages: which, delta_deg } => {
                if delta_deg % 90 != 0 {
                    return Err(EditError::BadRotation(*delta_deg));
                }
                let delta = delta_deg.rem_euclid(360);
                // A page named twice turns once.
                for p in which.iter().copied().collect::<BTreeSet<usize>>() {
                    let key = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                    let r = rotation.entry(key).or_default();
                    *r = (*r + delta) % 360;
                    rotated.insert(key);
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
            Edit::InsertPages { at, sources: bytes } => {
                if *at > order.len() {
                    return Err(EditError::NoSuchPage(*at));
                }
                let mut keys = Vec::new();
                for b in bytes {
                    let src = insert::open_source(b)?;
                    let source = sources.len();
                    for (page, p) in src.pages().iter().enumerate() {
                        let key = PageKey::Inserted { source, page };
                        rotation.insert(key, degrees(p.rotation()));
                        keys.push(key);
                    }
                    sources.push(src);
                }
                order.splice(*at..*at, keys);
            }
            Edit::AttachFiles { files: new } if new.is_empty() => {}
            Edit::AttachFiles { files: new } => files.get_or_insert_with(|| FileTree::read(pdf.xref())).attach(new),
            Edit::RemoveAttachedFile { index } => {
                files.get_or_insert_with(|| FileTree::read(pdf.xref())).remove(*index)?;
            }
            Edit::AddTextMark(mark) => {
                for (p, quads) in mark.marked_pages() {
                    let page = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                    comments.push(CommentChange { page, change: Change::Mark { mark, quads } });
                }
            }
            &Edit::SetText { page: p, order: place, ref text, time } => {
                let page = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                comments
                    .push(CommentChange { page, change: Change::Text { page_number: p, order: place, text, time } });
            }
            &Edit::SetColor { page: p, order: place, color, time } => {
                let page = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                comments
                    .push(CommentChange { page, change: Change::Color { page_number: p, order: place, color, time } });
            }
            &Edit::DeleteComment { page: p, order: place } => {
                let page = *order.get(p).ok_or(EditError::NoSuchPage(p))?;
                comments.push(CommentChange { page, change: Change::Delete { page_number: p, order: place } });
            }
            Edit::FillForm { datasets, form } => form_packets = Some((datasets, form)),
        }
    }
    let structural = !order.iter().copied().eq((0..pages.len()).map(PageKey::Base));
    let kept: BTreeSet<PageKey> = order.iter().copied().collect();
    let mut update = Update::default();
    // The base page dictionaries to write, by base page number.
    let mut changed: BTreeMap<usize, Dict> = BTreeMap::new();
    let last_xref = last_xref?;
    let first = last_xref.next_object_number(base)?;
    let mut next = first;
    // The inserted pages' copies.
    let mut copies: HashMap<PageKey, ObjectIdentifier> = HashMap::new();
    if structural {
        let tree = page_tree::read(&pdf)?;
        let mut outline = OutlineAppend::new(&pdf);
        for (source, src) in sources.iter().enumerate() {
            let key = |page| PageKey::Inserted { source, page };
            let which: Vec<usize> = (0..src.pages().len()).filter(|&p| kept.contains(&key(p))).collect();
            if which.is_empty() {
                continue;
            }
            let rotate = |p: usize| rotated.contains(&key(p)).then(|| rotation[&key(p)]);
            let ids = insert::copy_pages(src, &which, &tree, &rotate, &mut next, &mut update, &mut outline)?;
            copies.extend(which.iter().map(|&p| key(p)).zip(ids));
        }
        let kids = order.iter().map(|k| match k {
            PageKey::Base(p) => tree.leaves[*p].id,
            PageKey::Inserted { .. } => copies[k],
        });
        update.set(tree.root_id, Obj::Value(Value::Dict(tree.flat_root(kids))));
        for &k in &order {
            if let PageKey::Base(p) = k
                && let Some(dict) = tree.flat_page(&tree.leaves[p], pages[p].raw())
            {
                changed.insert(p, dict);
            }
        }
        let deleted: BTreeSet<usize> = (0..pages.len()).filter(|&p| !kept.contains(&PageKey::Base(p))).collect();
        if !deleted.is_empty() {
            headings_for_deleted(&pdf, &deleted, &mut update);
        }
        // After the headings, which may have rewritten the item the source's outline follows.
        outline.finish(&mut update);
    }
    for key in rotated.intersection(&kept) {
        let PageKey::Base(p) = *key else { continue };
        let dict = changed.entry(p).or_insert_with(|| Dict::from_hayro(pages[p].raw()));
        // On the page itself, which overrides one it inherits.
        dict.set(b"Rotate", Value::Int(i64::from(rotation[key])));
    }
    // Each mark's place among those the update writes, for its name.
    let mut nth = 0;
    for CommentChange { page: key, change } in comments.into_iter().filter(|c| kept.contains(&c.page)) {
        let (id, mut dict) = match key {
            PageKey::Base(p) => {
                let id = pages[p].raw().obj_id().ok_or(EditError::Damaged)?;
                (id, changed.get(&p).cloned().unwrap_or_else(|| Dict::from_hayro(pages[p].raw())))
            }
            PageKey::Inserted { .. } => {
                let id = copies[&key];
                (id, writer::current_dict(&update, pdf.xref(), id).ok_or(EditError::SourceInvalid)?)
            }
        };
        let mut annots = mark::annots(&dict, &update, pdf.xref());
        // Whether the page's `/Annots` changed, so that the page is written anew.
        let annots_changed = match change {
            Change::Mark { mark, quads } => {
                mark::write(mark, quads, nth, id, &mut annots, &mut next, &mut update);
                nth += 1;
                true
            }
            Change::Text { page_number, order, text, time } => {
                comment_edits::set_text(&mut annots, order, text, time, &mut update, pdf.xref())
                    .map_err(|m| missing(m, page_number, order))?
            }
            Change::Color { page_number, order, color, time } => {
                // As the file turns the page, which tells which way its words read.
                let rotation = match key {
                    PageKey::Base(p) => degrees(pages[p].rotation()),
                    PageKey::Inserted { source, page } => degrees(sources[source].pages()[page].rotation()),
                };
                comment_edits::set_color(
                    &mut annots,
                    order,
                    color,
                    time,
                    OnPage { rotation, xref: pdf.xref() },
                    &mut next,
                    &mut update,
                )
                .map_err(|m| missing(m, page_number, order))?
            }
            Change::Delete { page_number, order } => {
                comment_edits::delete(&mut annots, order, &update, pdf.xref())
                    .map_err(|m| missing(m, page_number, order))?;
                true
            }
        };
        if !annots_changed {
            continue;
        }
        dict.set(b"Annots", Value::Array(annots));
        match key {
            PageKey::Base(p) => {
                changed.insert(p, dict);
            }
            PageKey::Inserted { .. } => update.set(id, Obj::Value(Value::Dict(dict))),
        }
    }
    for (p, dict) in changed {
        let id = pages[p].raw().obj_id().ok_or(EditError::Damaged)?;
        update.set(id, Obj::Value(Value::Dict(dict)));
    }
    // After the outline, which may have changed the catalog.
    if let Some(files) = files {
        files.write(pdf.xref(), &mut next, &mut update)?;
    }
    // After the outline and the files, which may have changed the catalog.
    if let Some((datasets, form)) = form_packets {
        crate::form_packets::write(pdf.xref(), &[("datasets", datasets), ("form", form)], &mut next, &mut update)?;
    }
    update.drop_unreferenced(first);
    Ok(Arc::new(writer::append(base, &last_xref, &update, encryption.as_ref())?.bytes))
}

/// The error for a change to the comment at place `order` of page `page`'s annotations that
/// didn't find what it changes.
fn missing(m: Missing, page: usize, order: usize) -> EditError {
    match m {
        Missing::Comment => EditError::NoSuchComment { page, order },
        Missing::TextMark => EditError::NotATextMark { page, order },
    }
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
    let resolver = Resolver { pages, index_of: &index_of, xref, catalog };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(edit: Edit, inserted: &[char]) -> String {
        let mut pages: Vec<char> = "abcd".chars().collect();
        edit.move_pages(&mut pages, inserted);
        pages.into_iter().collect()
    }

    #[test]
    fn each_kind_of_edit_moves_a_page_list_as_it_moves_the_pages() {
        assert_eq!(moved(Edit::InsertPages { at: 1, sources: Vec::new() }, &['x', 'y']), "axybcd");
        assert_eq!(moved(Edit::InsertPages { at: 9, sources: Vec::new() }, &['x']), "abcdx");
        assert_eq!(moved(Edit::DeletePages { pages: vec![3, 0, 3] }, &[]), "bc");
        assert_eq!(moved(Edit::ReorderPages { new_order: vec![3, 0, 1, 2] }, &[]), "dabc");
        assert_eq!(moved(Edit::RotatePages { pages: vec![0], delta_deg: 90 }, &[]), "abcd");
        assert_eq!(moved(Edit::RemoveAttachedFile { index: 0 }, &[]), "abcd");
    }

    #[test]
    fn file_edits_change_no_page_and_follow_the_attached_files_restriction() {
        let remove = Edit::RemoveAttachedFile { index: 0 };
        assert!(remove.changed_pages().is_empty());
        assert_eq!(Edit::RotatePages { pages: vec![2], delta_deg: 90 }.changed_pages(), [2]);
        for r in [
            EditRestrictions::None,
            EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: false },
            EditRestrictions::CertifiedDocMdp { p: 3 },
            EditRestrictions::HasApprovalSignature,
            EditRestrictions::UsageRights,
        ] {
            assert_eq!(remove.allowed_by(r), r.can_edit_attached_files(), "{r:?}");
            assert_eq!(Edit::DeletePages { pages: vec![0] }.allowed_by(r), r.can_edit_pages(), "{r:?}");
        }
    }
}
