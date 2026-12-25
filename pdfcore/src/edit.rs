//! The edit list: changes to a document ([`Edit`]), which [`apply_edits`] replays over the
//! original bytes into one incremental update (see `writer`), so that a save writes one
//! revision and undo is a shorter list. First it replays them into a [`Plan`] of what they come
//! to, which writes nothing; then the plan is written as the update.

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
    let plan = Plan::of(&pdf, edits)?;
    let last_xref = last_xref?;
    let update = plan.write(&pdf, last_xref.next_object_number(base)?)?;
    Ok(Arc::new(writer::append(base, &last_xref, &update, encryption.as_ref())?.bytes))
}

/// What a list of edits comes to, replayed over a document but not written yet: the pages and
/// what changes on them, and the document's files and form.
struct Plan<'e> {
    /// The inserted PDFs, in edit order.
    sources: Vec<Pdf>,
    /// The pages, in the order the edits leave them.
    order: Vec<PageKey>,
    /// Each page's rotation in degrees, inherited ones resolved, as the edits leave it.
    rotation: HashMap<PageKey, i32>,
    /// The pages an edit turned.
    rotated: BTreeSet<PageKey>,
    /// The changes to the pages' comments, a page at a time, in edit order: a comment's place in
    /// its page's annotations counts the marks the edits before it added.
    comments: Vec<CommentChange<'e>>,
    /// The attached files' name tree, once an edit changes it.
    files: Option<FileTree<'e>>,
    /// The datasets and form packets the last form edit leaves.
    form_packets: Option<(&'e Bytes, &'e Bytes)>,
}

impl<'e> Plan<'e> {
    /// The plan of `edits`, in order, for `pdf`: the first error if one can't be made. What's
    /// wrong with the comments they change, the page tree or the form only shows in
    /// [`Plan::write`].
    fn of(pdf: &Pdf, edits: &[&'e Edit]) -> Result<Self, EditError> {
        let pages = pdf.pages();
        let mut plan = Plan {
            sources: Vec::new(),
            order: (0..pages.len()).map(PageKey::Base).collect(),
            rotation: pages.iter().enumerate().map(|(i, p)| (PageKey::Base(i), degrees(p.rotation()))).collect(),
            rotated: BTreeSet::new(),
            comments: Vec::new(),
            files: None,
            form_packets: None,
        };
        for edit in edits {
            plan.replay(pdf, edit)?;
        }
        Ok(plan)
    }

    /// Takes in `edit`, the next one for `pdf`.
    fn replay(&mut self, pdf: &Pdf, edit: &'e Edit) -> Result<(), EditError> {
        match edit {
            Edit::RotatePages { pages, delta_deg } => self.rotate(pages, *delta_deg)?,
            Edit::DeletePages { pages } => self.delete(pages)?,
            Edit::ReorderPages { new_order } => self.reorder(new_order)?,
            Edit::InsertPages { at, sources } => self.insert(*at, sources)?,
            Edit::AttachFiles { files } if files.is_empty() => {}
            Edit::AttachFiles { files } => self.files(pdf).attach(files),
            Edit::RemoveAttachedFile { index } => self.files(pdf).remove(*index)?,
            Edit::AddTextMark(mark) => {
                for (page, quads) in mark.marked_pages() {
                    self.change_comments(page, Change::Mark { mark, quads })?;
                }
            }
            &Edit::SetText { page, order, ref text, time } => {
                self.change_comments(page, Change::Text { page_number: page, order, text, time })?;
            }
            &Edit::SetColor { page, order, color, time } => {
                self.change_comments(page, Change::Color { page_number: page, order, color, time })?;
            }
            &Edit::DeleteComment { page, order } => {
                self.change_comments(page, Change::Delete { page_number: page, order })?;
            }
            Edit::FillForm { datasets, form } => self.form_packets = Some((datasets, form)),
        }
        Ok(())
    }

    /// The page that is number `page` now.
    fn page(&self, page: usize) -> Result<PageKey, EditError> {
        self.order.get(page).copied().ok_or(EditError::NoSuchPage(page))
    }

    fn rotate(&mut self, pages: &[usize], delta_deg: i32) -> Result<(), EditError> {
        if delta_deg % 90 != 0 {
            return Err(EditError::BadRotation(delta_deg));
        }
        let delta = delta_deg.rem_euclid(360);
        // A page named twice turns once.
        for p in pages.iter().copied().collect::<BTreeSet<usize>>() {
            let key = self.page(p)?;
            let r = self.rotation.entry(key).or_default();
            *r = (*r + delta) % 360;
            self.rotated.insert(key);
        }
        Ok(())
    }

    fn delete(&mut self, pages: &[usize]) -> Result<(), EditError> {
        let pages: BTreeSet<usize> = pages.iter().copied().collect();
        for &p in &pages {
            self.page(p)?;
        }
        if pages.len() >= self.order.len() {
            return Err(EditError::NoPagesLeft);
        }
        let mut number = 0..;
        self.order.retain(|_| number.next().is_some_and(|n| !pages.contains(&n)));
        Ok(())
    }

    fn reorder(&mut self, new_order: &[usize]) -> Result<(), EditError> {
        let order = new_order.iter().map(|&p| self.page(p)).collect::<Result<Vec<_>, _>>()?;
        if order.len() != self.order.len() || order.iter().collect::<BTreeSet<_>>().len() != order.len() {
            return Err(EditError::BadOrder);
        }
        self.order = order;
        Ok(())
    }

    fn insert(&mut self, at: usize, sources: &[Bytes]) -> Result<(), EditError> {
        if at > self.order.len() {
            return Err(EditError::NoSuchPage(at));
        }
        let mut keys = Vec::new();
        for bytes in sources {
            let src = insert::open_source(bytes)?;
            let source = self.sources.len();
            for (page, p) in src.pages().iter().enumerate() {
                let key = PageKey::Inserted { source, page };
                self.rotation.insert(key, degrees(p.rotation()));
                keys.push(key);
            }
            self.sources.push(src);
        }
        self.order.splice(at..at, keys);
        Ok(())
    }

    /// The attached files of `pdf` as the edits so far leave them, to change.
    fn files(&mut self, pdf: &Pdf) -> &mut FileTree<'e> {
        self.files.get_or_insert_with(|| FileTree::read(pdf.xref()))
    }

    fn change_comments(&mut self, page: usize, change: Change<'e>) -> Result<(), EditError> {
        self.comments.push(CommentChange { page: self.page(page)?, change });
        Ok(())
    }

    /// The update that makes `pdf`, which the plan is for, what the plan says, its new objects
    /// numbered from `first`. An error if the document can't take it, or if a comment the edits
    /// change isn't there or can't be changed so.
    fn write(self, pdf: &Pdf, first: u32) -> Result<Update, EditError> {
        let mut writing = Writing::new(pdf, first);
        let kept: BTreeSet<PageKey> = self.order.iter().copied().collect();
        if !self.order.iter().copied().eq((0..pdf.pages().len()).map(PageKey::Base)) {
            writing.page_tree(&self, &kept)?;
        }
        for &key in self.rotated.intersection(&kept) {
            writing.turn_to(key, self.rotation[&key]);
        }
        for CommentChange { page, change } in self.comments.iter().filter(|c| kept.contains(&c.page)) {
            writing.write_comment_change(*page, change, &self.sources)?;
        }
        writing.base_pages()?;
        let Writing { mut next, mut update, .. } = writing;
        // After the outline, which may have changed the catalog.
        if let Some(files) = self.files {
            files.write(pdf.xref(), &mut next, &mut update)?;
        }
        // After the outline and the files, which may have changed the catalog.
        if let Some((datasets, form)) = self.form_packets {
            crate::form_packets::write(pdf.xref(), &[("datasets", datasets), ("form", form)], &mut next, &mut update)?;
        }
        update.drop_unreferenced(first);
        Ok(update)
    }
}

/// A [`Plan`]'s pages being written into an update.
struct Writing<'a> {
    /// The document it updates.
    pdf: &'a Pdf,
    update: Update,
    /// The number the next new object gets.
    next: u32,
    /// The base page dictionaries to write, by base page number.
    changed: BTreeMap<usize, Dict>,
    /// The inserted pages' copies.
    copies: HashMap<PageKey, ObjectIdentifier>,
    /// How many marks are written: the next one's place among those the update writes, for its
    /// name.
    marks: usize,
}

impl<'a> Writing<'a> {
    fn new(pdf: &'a Pdf, first: u32) -> Self {
        let (changed, copies) = (BTreeMap::new(), HashMap::new());
        Writing { pdf, update: Update::default(), next: first, changed, copies, marks: 0 }
    }

    /// Writes the pages of `plan`, `kept`, as the page tree: the inserted ones' copies, with
    /// their sources' outlines, and every page under the root node. The outline items that lead
    /// to a deleted page become headings.
    fn page_tree(&mut self, plan: &Plan<'_>, kept: &BTreeSet<PageKey>) -> Result<(), EditError> {
        let pdf = self.pdf;
        let pages = pdf.pages();
        let tree = page_tree::read(pdf)?;
        let mut outline = OutlineAppend::new(pdf);
        for (source, src) in plan.sources.iter().enumerate() {
            let key = |page| PageKey::Inserted { source, page };
            let which: Vec<usize> = (0..src.pages().len()).filter(|&p| kept.contains(&key(p))).collect();
            if which.is_empty() {
                continue;
            }
            let rotate = |p: usize| plan.rotated.contains(&key(p)).then(|| plan.rotation[&key(p)]);
            let ids = insert::copy_pages(src, &which, &tree, &rotate, &mut self.next, &mut self.update, &mut outline)?;
            self.copies.extend(which.iter().map(|&p| key(p)).zip(ids));
        }
        let kids = plan.order.iter().map(|k| match k {
            PageKey::Base(p) => tree.leaves[*p].id,
            PageKey::Inserted { .. } => self.copies[k],
        });
        self.update.set(tree.root_id, Obj::Value(Value::Dict(tree.flat_root(kids))));
        for &k in &plan.order {
            if let PageKey::Base(p) = k
                && let Some(dict) = tree.flat_page(&tree.leaves[p], pages[p].raw())
            {
                self.changed.insert(p, dict);
            }
        }
        let deleted: BTreeSet<usize> = (0..pages.len()).filter(|&p| !kept.contains(&PageKey::Base(p))).collect();
        if !deleted.is_empty() {
            headings_for_deleted(pdf, &deleted, &mut self.update);
        }
        // After the headings, which may have rewritten the item the source's outline follows.
        outline.finish(&mut self.update);
        Ok(())
    }

    /// Writes page `key` turned to `rotation` degrees, if it's one of the document's own: an inserted one's copy
    /// is written turned (see [`Writing::page_tree`]).
    fn turn_to(&mut self, key: PageKey, rotation: i32) {
        let PageKey::Base(p) = key else { return };
        let dict = self.changed.entry(p).or_insert_with(|| Dict::from_hayro(self.pdf.pages()[p].raw()));
        // On the page itself, which overrides one it inherits.
        dict.set(b"Rotate", Value::Int(i64::from(rotation)));
    }

    /// Writes `change` to the comments of page `key`, which may be one of `sources`.
    fn write_comment_change(&mut self, key: PageKey, change: &Change<'_>, sources: &[Pdf]) -> Result<(), EditError> {
        let xref = self.pdf.xref();
        let (id, mut dict) = self.page_dict(key)?;
        let mut annots = mark::annots(&dict, &self.update, xref);
        // Whether the page's `/Annots` changed, so that the page is written anew.
        let annots_changed = match *change {
            Change::Mark { mark, quads } => {
                mark::write(mark, quads, self.marks, id, &mut annots, &mut self.next, &mut self.update);
                self.marks += 1;
                true
            }
            Change::Text { page_number, order, text, time } => {
                comment_edits::set_text(&mut annots, order, text, time, &mut self.update, xref)
                    .map_err(|m| missing(m, page_number, order))?
            }
            Change::Color { page_number, order, color, time } => {
                // As the file turns the page, which tells which way its words read.
                let rotation = degrees(match key {
                    PageKey::Base(p) => self.pdf.pages()[p].rotation(),
                    PageKey::Inserted { source, page } => sources[source].pages()[page].rotation(),
                });
                let on = OnPage { rotation, xref };
                comment_edits::set_color(&mut annots, order, color, time, on, &mut self.next, &mut self.update)
                    .map_err(|m| missing(m, page_number, order))?
            }
            Change::Delete { page_number, order } => {
                comment_edits::delete(&mut annots, order, &self.update, xref)
                    .map_err(|m| missing(m, page_number, order))?;
                true
            }
        };
        if annots_changed {
            dict.set(b"Annots", Value::Array(annots));
            match key {
                PageKey::Base(p) => {
                    self.changed.insert(p, dict);
                }
                PageKey::Inserted { .. } => self.update.set(id, Obj::Value(Value::Dict(dict))),
            }
        }
        Ok(())
    }

    /// Page `key`'s object and its dictionary as written so far.
    fn page_dict(&self, key: PageKey) -> Result<(ObjectIdentifier, Dict), EditError> {
        match key {
            PageKey::Base(p) => {
                let raw = self.pdf.pages()[p].raw();
                let id = raw.obj_id().ok_or(EditError::Damaged)?;
                Ok((id, self.changed.get(&p).cloned().unwrap_or_else(|| Dict::from_hayro(raw))))
            }
            PageKey::Inserted { .. } => {
                let id = self.copies[&key];
                let dict = writer::current_dict(&self.update, self.pdf.xref(), id).ok_or(EditError::SourceInvalid)?;
                Ok((id, dict))
            }
        }
    }

    /// Writes the document's own pages that changed.
    fn base_pages(&mut self) -> Result<(), EditError> {
        for (p, dict) in std::mem::take(&mut self.changed) {
            let id = self.pdf.pages()[p].raw().obj_id().ok_or(EditError::Damaged)?;
            self.update.set(id, Obj::Value(Value::Dict(dict)));
        }
        Ok(())
    }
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

    fn fixture(name: &str) -> Bytes {
        Arc::new(std::fs::read(format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap())
    }

    /// Two pages, the second turned by an inherited `/Rotate 90`.
    const TWO_PAGES: &str = "viewer-test-xref-stream.pdf";

    /// What `check` finds in the plan of `edits` for the main fixture: three pages, the third
    /// turned by `/Rotate 90`.
    fn planned<T>(edits: &[Edit], check: impl FnOnce(Plan<'_>) -> T) -> Result<T, EditError> {
        let pdf = crate::Document::open(fixture("viewer-test.pdf")).unwrap().pdf;
        Plan::of(&pdf, &edits.iter().collect::<Vec<_>>()).map(check)
    }

    #[test]
    fn a_plan_holds_the_pages_in_the_order_the_edits_leave_them() {
        use PageKey::{Base, Inserted};
        let source = fixture(TWO_PAGES);
        let edits = [
            Edit::ReorderPages { new_order: vec![2, 0, 1] },
            Edit::InsertPages { at: 1, sources: vec![source.clone(), source] },
            Edit::DeletePages { pages: vec![2, 5, 2] },
        ];
        let order = planned(&edits, |plan| plan.order).unwrap();
        let inserted = |source, page| Inserted { source, page };
        assert_eq!(order, [Base(2), inserted(0, 0), inserted(1, 0), inserted(1, 1), Base(1)]);
    }

    #[test]
    fn a_plan_takes_pages_at_the_very_end_and_a_page_deleted_twice_once() {
        let insert = Edit::InsertPages { at: 3, sources: vec![fixture(TWO_PAGES)] };
        let order = planned(&[insert], |plan| plan.order).unwrap();
        assert_eq!(order[3..], [0, 1].map(|page| PageKey::Inserted { source: 0, page }));
        let delete = Edit::DeletePages { pages: vec![0, 0, 1] };
        assert_eq!(planned(&[delete], |plan| plan.order), Ok(vec![PageKey::Base(2)]));
    }

    #[test]
    fn a_plan_turns_pages_from_the_rotation_the_file_gives_them_wherever_they_moved() {
        let edits = [
            Edit::RotatePages { pages: vec![2, 2], delta_deg: 90 },
            Edit::ReorderPages { new_order: vec![2, 0, 1] },
            Edit::RotatePages { pages: vec![0, 1], delta_deg: -90 },
        ];
        let (rotation, rotated) = planned(&edits, |plan| (plan.rotation, plan.rotated)).unwrap();
        assert_eq!([0, 1, 2].map(|p| rotation[&PageKey::Base(p)]), [270, 0, 90]);
        assert_eq!(rotated, BTreeSet::from([PageKey::Base(0), PageKey::Base(2)]));
    }

    #[test]
    fn a_plan_turns_an_inserted_page_from_the_rotation_its_source_gives_it() {
        let edits = [
            Edit::InsertPages { at: 0, sources: vec![fixture(TWO_PAGES)] },
            Edit::RotatePages { pages: vec![1], delta_deg: 90 },
        ];
        let (rotation, rotated) = planned(&edits, |plan| (plan.rotation, plan.rotated)).unwrap();
        let second = PageKey::Inserted { source: 0, page: 1 };
        assert_eq!((rotation[&second], rotated), (180, BTreeSet::from([second])));
    }

    #[test]
    fn a_plan_keeps_the_last_form_packets_and_each_comment_change_with_its_page() {
        let packet = |s: &str| Bytes::new(s.as_bytes().to_vec());
        let edits = [
            Edit::FillForm { datasets: packet("old"), form: packet("old") },
            Edit::DeleteComment { page: 0, order: 4 },
            Edit::ReorderPages { new_order: vec![1, 0, 2] },
            Edit::DeleteComment { page: 0, order: 7 },
            Edit::FillForm { datasets: packet("data"), form: packet("form") },
        ];
        planned(&edits, |plan| {
            assert_eq!(plan.form_packets, Some((&packet("data"), &packet("form"))));
            let deleted = plan.comments.iter().map(|c| match c.change {
                Change::Delete { page_number, order } => (c.page, page_number, order),
                _ => panic!("only deletes"),
            });
            assert_eq!(deleted.collect::<Vec<_>>(), [(PageKey::Base(0), 0, 4), (PageKey::Base(1), 0, 7)]);
        })
        .unwrap();
    }

    #[test]
    fn a_plan_refuses_an_edit_the_pages_it_finds_dont_allow() {
        let refused = |edits: &[Edit]| planned(edits, |_| ()).unwrap_err();
        let delete = |pages: &[usize]| Edit::DeletePages { pages: pages.to_vec() };
        let reorder = |new_order: &[usize]| Edit::ReorderPages { new_order: new_order.to_vec() };
        assert_eq!(refused(&[delete(&[0]), delete(&[2])]), EditError::NoSuchPage(2));
        assert_eq!(refused(&[delete(&[0]), delete(&[0, 1])]), EditError::NoPagesLeft);
        assert_eq!(refused(&[delete(&[0, 1, 2, 3])]), EditError::NoSuchPage(3), "rather than no pages left");
        assert_eq!(refused(&[reorder(&[0, 1])]), EditError::BadOrder);
        assert_eq!(refused(&[reorder(&[0, 1, 1])]), EditError::BadOrder);
        assert_eq!(refused(&[reorder(&[0, 3])]), EditError::NoSuchPage(3), "rather than a bad order");
        assert_eq!(refused(&[Edit::InsertPages { at: 4, sources: Vec::new() }]), EditError::NoSuchPage(4));
        assert_eq!(refused(&[Edit::RotatePages { pages: vec![0], delta_deg: 45 }]), EditError::BadRotation(45));
        assert_eq!(refused(&[Edit::DeleteComment { page: 3, order: 0 }]), EditError::NoSuchPage(3));
        assert_eq!(refused(&[Edit::RemoveAttachedFile { index: 99 }]), EditError::NoSuchFile(99));
    }
}
