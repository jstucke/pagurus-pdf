//! Changing the open document: its edit list, undo and redo, and the rebuild after each edit.
//!
//! The document keeps its original bytes (or the repaired ones: see `repair`), the edits made since it opened, and how many of them
//! are applied (`applied`; the ones past it are what Redo puts back). After an edit, undo, or
//! redo, `pdfcore` builds the original bytes plus one incremental update holding the applied
//! edits (ADR 0003), and the viewer reopens that in memory, so the pages show exactly what
//! other viewers will show. Each page has an id for the session, so a rebuild keeps what the
//! viewer has for the pages the step left alone (their images, thumbnails, text, links and
//! comments) and drops it only for the pages it changed. While there are unsaved changes,
//! the window title starts with `• `.
//!
//! The page actions (rotate, delete, reorder) act on the selected pages, or on the page the
//! reader is on when none are selected.
//!
//! Deleting or reordering pages asks nothing (undo puts them back) and never deletes the last
//! one. The pages kept keep what the viewer has for them (no re-render); their links are read
//! again, as the pages they lead to have other numbers now (a link to a deleted page leads
//! nowhere, as does an outline entry, which stays as a heading). The text selection clears, the
//! history forgets only places on deleted pages and remaps moved ones, and the comment card
//! and the comment list's selected comment stay on their comment (moving with its page), the
//! card closing and the selected comment going once that is gone, after this or any other edit.
//! After a delete, the page now where the first deleted one was is selected, and the view goes
//! there if its page went; undoing a delete selects the pages it brings back. After a reorder,
//! the moved pages stay selected and the view follows the current page.
//!
//! Attaching and removing files (see `attached_files`) are edits too, changing no page; so are
//! text marks (see `marks`) and the changes to comments (see `comments`), changing the pages
//! they're on. A comment delete takes places out of its page's annotations, so the open card
//! and the selected comment, on a later comment there, move up as it's made or redone, and back
//! as it's undone. After every rebuild the Files and Comments tabs list what the document now
//! has.
//!
//! A read-only document (see the glossary) takes no edit it doesn't allow (see `read_only`): the
//! page actions are disabled, saying why ([`State::page_edits_blocked`]), and an edit asked for
//! anyway is ignored.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use pdfcore::{Bytes, Damage, Document, Edit, EditError, Point};
use rune::Tx;
use xfa::FormState;

use crate::comments::CommentId;
use crate::pages::{SCROLL, SelectedPages, row_key};
use crate::position::Position;
use crate::read_only::Action;
use crate::signature_list::SignatureFields;
use crate::state::{Doc, Page, State, largest};

/// A page of the open document, for as long as it's open: unlike its number, this stays the
/// same as pages move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PageId(pub(crate) u64);

/// Which way pages rotate, a quarter turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rotation {
    /// Counter-clockwise.
    Left,
    /// Clockwise.
    Right,
}

impl Rotation {
    fn degrees(self) -> i32 {
        match self {
            Rotation::Left => -90,
            Rotation::Right => 90,
        }
    }
}

/// An edit made to a document, with what undoing and redoing it needs.
#[derive(Debug)]
struct Entry {
    edit: Edit,
    /// The ids of the pages it brings in (an insert's), in order, so they keep them however
    /// often it's undone and redone.
    new_ids: Vec<PageId>,
    /// The places in its page's annotations that it takes out (a comment delete's, see
    /// [`Document::deleted_with`]), so the open card and the selected comment
    /// move with the comments after them.
    gone: Vec<usize>,
    /// The form state it leaves (a form edit's; see `form`), which the form view takes again as
    /// a later form edit is undone or this one redone; the state before it is the previous form
    /// edit's, or the one the form opened with.
    form: Option<Rc<FormState>>,
}

/// The edits made to a document, how many are applied (`applied <= entries.len()`;
/// `entries[applied..]` is the redo stack), and the applied count that matches what was last
/// saved on disk (`saved_at`; `None` if a new edit discarded the saved redo branch, or the
/// document was repaired).
#[derive(Debug)]
pub(crate) struct EditList {
    entries: Vec<Entry>,
    applied: usize,
    saved_at: Option<usize>,
}

impl Default for EditList {
    fn default() -> Self {
        Self { entries: Vec::new(), applied: 0, saved_at: Some(0) }
    }
}

impl EditList {
    /// Are there unsaved changes?
    pub(crate) fn dirty(&self) -> bool {
        self.saved_at != Some(self.applied)
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.applied > 0
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.applied < self.entries.len()
    }

    /// Marks the current applied prefix as matching what is saved on disk.
    pub(crate) fn mark_saved(&mut self) {
        self.saved_at = Some(self.applied);
    }

    /// Marks the document without edits as differing from what's on disk (it was repaired).
    pub(crate) fn mark_changed(&mut self) {
        self.saved_at = None;
    }

    /// Do the applied edits take a page, comment or attached file out of the document?
    pub(crate) fn removes_content(&self) -> bool {
        self.prefix(self.applied).iter().any(|entry| {
            matches!(
                entry.edit,
                Edit::DeletePages { .. } | Edit::RemoveAttachedFile { .. } | Edit::DeleteComment { .. }
            )
        })
    }

    /// The entries of the first `applied` edits.
    fn prefix(&self, applied: usize) -> &[Entry] {
        &self.entries[..applied]
    }

    /// Next cursor and the edit it steps over when undoing (`forward == false`) or redoing
    /// (`forward == true`), if a step is available.
    fn step(&self, forward: bool) -> Option<(usize, &Edit)> {
        if forward {
            (self.applied < self.entries.len()).then(|| (self.applied + 1, &self.entries[self.applied].edit))
        } else {
            self.applied.checked_sub(1).map(|target| (target, &self.entries[target].edit))
        }
    }

    /// The form state the first `applied` edits leave: the last form edit's; None if none of
    /// them is one.
    pub(crate) fn form_state(&self, applied: usize) -> Option<&Rc<FormState>> {
        self.prefix(applied).iter().rev().find_map(|entry| entry.form.as_ref())
    }

    /// Going from `from` applied edits to `to`, one step: the page of the comment delete stepped
    /// over, the places in its annotations that it takes out, and whether it's redone (or
    /// made) rather than undone. None for any other step.
    fn comments_moved(&self, from: usize, to: usize) -> Option<(usize, &[usize], bool)> {
        let (at, forward) = if to == from + 1 { (from, true) } else { (to, false) };
        if to.abs_diff(from) != 1 {
            return None;
        }
        let entry = self.entries.get(at)?;
        match entry.edit {
            Edit::DeleteComment { page, .. } => Some((page, &entry.gone, forward)),
            _ => None,
        }
    }

    /// Drops any undone edits, appends `entry`, and returns the new number of edits and what a
    /// failed rebuild needs to restore the list as it was.
    fn push(&mut self, entry: Entry) -> (usize, Undone) {
        let prev_saved = self.saved_at;
        if self.saved_at.is_some_and(|s| s > self.applied) {
            self.saved_at = None;
        }
        let undone = Undone { entries: self.entries.split_off(self.applied), prev_saved };
        self.entries.push(entry);
        (self.entries.len(), undone)
    }

    /// Undoes a `push` whose rebuild failed.
    fn rollback(&mut self, undone: Undone) {
        self.entries.pop();
        self.entries.extend(undone.entries);
        self.saved_at = undone.prev_saved;
    }

    fn set_applied(&mut self, applied: usize) {
        debug_assert!(applied <= self.entries.len());
        self.applied = applied;
    }
}

/// What [`EditList::push`] dropped, to put back if the edit fails.
#[derive(Debug)]
struct Undone {
    entries: Vec<Entry>,
    prev_saved: Option<usize>,
}

/// Why Delete is disabled when every page is selected.
const EVERY_PAGE: &str = "Can't delete every page";

/// The ids of the pages the edits of `entries` leave, the base document's pages having ids
/// `base`.
fn page_ids(base: &[PageId], entries: &[Entry]) -> Vec<PageId> {
    let mut ids = base.to_vec();
    for entry in entries {
        entry.edit.move_pages(&mut ids, &entry.new_ids);
    }
    ids
}

/// The open document rebuilt with some of its edits, before the viewer takes it.
struct Rebuilt {
    document: Document,
    bytes: Bytes,
    /// Each page's id.
    ids: Vec<PageId>,
    /// Each page's size, in points.
    sizes: Vec<[f32; 2]>,
}

impl Rebuilt {
    /// `doc` with its first `applied` edits, changing nothing of it; why it can't be, if so.
    fn of(doc: &Doc, applied: usize) -> Result<Rebuilt, String> {
        let password = doc.password.as_str();
        let entries = doc.edits.prefix(applied);
        let edits = entries.iter().map(|entry| &entry.edit);
        let (document, bytes) = pdfcore::apply_edits_with_password(&doc.base_bytes, password, edits)
            .and_then(|bytes| {
                let document = Document::open_with_password(bytes.clone(), password);
                Ok((document.map_err(EditError::Open)?, bytes))
            })
            .map_err(|e| format!("couldn't change the document: {e}"))?;
        let (ids, sizes) = (page_ids(&doc.base_ids, entries), document.page_sizes());
        if ids.len() != sizes.len() {
            return Err(format!("the rebuilt document has {} pages, not {}", sizes.len(), ids.len()));
        }
        Ok(Rebuilt { document, bytes, ids, sizes })
    }
}

/// What a rebuild did to the pages: which there were and are, and which it changed.
struct PageMoves {
    /// The pages before it, in order, each with its size then.
    old: Vec<(PageId, [f32; 2])>,
    /// The pages after it, in order.
    new: Vec<PageId>,
    /// Each page's number after it.
    number: HashMap<PageId, usize>,
    /// The pages it changed, by id, as it may move pages too.
    changed: Vec<PageId>,
}

impl PageMoves {
    /// From `pages` to the pages `new`; `changed` are the numbers in `pages` of those it changed.
    fn new(pages: &[Page], new: Vec<PageId>, changed: &[usize]) -> PageMoves {
        PageMoves {
            old: pages.iter().map(|p| (p.id, p.size)).collect(),
            number: new.iter().enumerate().map(|(i, &id)| (id, i)).collect(),
            new,
            changed: changed.iter().filter_map(|&i| pages.get(i)).map(|p| p.id).collect(),
        }
    }

    /// Did pages go, come or move?
    fn structural(&self) -> bool {
        !self.old.iter().map(|(id, _)| id).eq(&self.new)
    }

    /// Where old page number `page` is now; None for a page that went.
    fn moved(&self, page: usize) -> Option<usize> {
        self.old.get(page).and_then(|(id, _)| self.number.get(id)).copied()
    }

    /// The page now where the first page that went was, if one went.
    fn slot(&self) -> Option<usize> {
        let first = self.old.iter().position(|(id, _)| !self.number.contains_key(id))?;
        Some(first.min(self.new.len() - 1))
    }

    /// The pages that weren't there before: those an undo brought back, say.
    fn came(&self) -> Vec<usize> {
        let old: HashSet<PageId> = self.old.iter().map(|(id, _)| *id).collect();
        (0..self.new.len()).filter(|&i| !old.contains(&self.new[i])).collect()
    }
}

impl Doc {
    /// Makes its first `applied` edits the applied ones, with the form view's model in step,
    /// without merging again. The form view takes the form state only if it changed, so a file
    /// edit leaves typing not yet committed, and an open list, as they are.
    fn step_to(&mut self, applied: usize) {
        let before = self.edits.form_state(self.edits.applied).cloned();
        self.edits.set_applied(applied);
        let after = self.edits.form_state(applied).cloned();
        let changed = match (&before, &after) {
            (Some(a), Some(b)) => !Rc::ptr_eq(a, b),
            (a, b) => a.is_some() != b.is_some(),
        };
        if changed && let Some(fv) = self.form_mut() {
            fv.take_state(after.as_deref());
        }
    }

    /// Its pages as `moves` leaves them, of sizes `sizes`: each keeps what the viewer has for it
    /// unless it changed.
    fn move_pages(&mut self, moves: &PageMoves, sizes: Vec<[f32; 2]>) {
        let mut old: HashMap<PageId, Page> = self.pages.drain(..).map(|p| (p.id, p)).collect();
        self.pages = (moves.new.iter().zip(sizes))
            .map(|(&id, size)| {
                let mut page = old.remove(&id).unwrap_or_else(|| Page::new(id, size));
                page.size = size;
                if moves.changed.contains(&id) {
                    page.forget_contents();
                }
                page
            })
            .collect();
        [self.max_w, self.max_h] = largest(self.pages.iter().map(|p| p.size));
    }

    /// Reads the links of the pages that have theirs again, from `document`: they lead to pages
    /// with other numbers now (a far page keeps its links when its text goes, and a page whose
    /// text failed isn't extracted again). The others read theirs with their text.
    fn reread_links(&mut self, document: &Document) {
        for (i, page) in self.pages.iter_mut().enumerate() {
            if page.text.is_some() || page.text_failed || !page.links.is_empty() {
                page.links = document.links(i);
            }
        }
    }
}

impl State {
    /// Does the open document have changes that aren't saved?
    pub(crate) fn dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.edits.dirty())
    }

    /// Is there an applied edit to undo?
    pub(crate) fn can_undo(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.edits.can_undo())
    }

    /// Is there an undone edit to redo?
    pub(crate) fn can_redo(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.edits.can_redo())
    }

    /// The window's title for the open document: its name, after `• ` while it has unsaved
    /// changes.
    pub(crate) fn window_title(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        Some(format!("{}{} – Pagurus PDF", if self.dirty() { "• " } else { "" }, doc.name))
    }

    /// Why the open document's pages can't change, to show on the page actions; `None` if they
    /// can.
    pub(crate) fn page_edits_blocked(&self) -> Option<&'static str> {
        self.doc.as_ref()?.block_reason(Action::EditPages)
    }

    /// The pages the page actions act on: the selected ones, or the page the reader is on if
    /// none are.
    pub(crate) fn pages_to_act_on(&self) -> Vec<usize> {
        let selected = self.per_doc.selected_pages.pages();
        if selected.is_empty() { vec![self.per_doc.page] } else { selected }
    }

    /// Why Delete is disabled for pages `pages`: the document is read-only, or they're every
    /// page; `None` if they can go.
    pub(crate) fn delete_blocked(&self, pages: &[usize]) -> Option<&'static str> {
        let every = pages.iter().collect::<BTreeSet<_>>().len() >= self.page_count();
        self.page_edits_blocked().or(every.then_some(EVERY_PAGE))
    }

    /// Deletes pages `pages`, unless they're every page.
    pub(crate) fn delete_pages(&mut self, pages: Vec<usize>, tx: &mut Tx) {
        if pages.is_empty() || self.delete_blocked(&pages).is_some() {
            return;
        }
        if self.asks_to_repair({
            let pages = pages.clone();
            move |s, tx| s.delete_pages(pages, tx)
        }) {
            return;
        }
        self.edit(Edit::DeletePages { pages }, tx);
        // The thumbnail selected now, in view.
        let cols = self.thumbs_in_view.cols.max(1);
        tx.scroll_into_view_in(SCROLL, row_key(cols, self.per_doc.selected_pages.cursor() / cols));
    }

    /// Rotates pages `pages` a quarter turn `rotation`.
    pub(crate) fn rotate_pages(&mut self, pages: Vec<usize>, rotation: Rotation, tx: &mut Tx) {
        if pages.is_empty() {
            return;
        }
        self.edit(Edit::RotatePages { pages, delta_deg: rotation.degrees() }, tx);
    }

    /// Reorders the open document's pages to `new_order`, unless it's a no-op or read-only.
    /// Returns whether the edit succeeded.
    pub(crate) fn reorder_pages(&mut self, new_order: Vec<usize>, tx: &mut Tx) -> bool {
        if self.page_edits_blocked().is_some()
            || new_order.len() != self.page_count()
            || new_order.iter().enumerate().all(|(i, &p)| i == p)
        {
            return false;
        }
        let again = new_order.clone();
        if self.asks_to_repair(move |s, tx| {
            s.reorder_pages(again, tx);
        }) {
            return false;
        }
        if !self.edit(Edit::ReorderPages { new_order }, tx) {
            return false;
        }
        let cols = self.thumbs_in_view.cols.max(1);
        tx.scroll_into_view_in(SCROLL, row_key(cols, self.per_doc.selected_pages.cursor() / cols));
        true
    }

    /// Undoes the last applied edit, if any.
    pub(crate) fn undo(&mut self, tx: &mut Tx) {
        self.step_edit(false, tx);
    }

    /// Redoes the next undone edit, if any.
    pub(crate) fn redo(&mut self, tx: &mut Tx) {
        self.step_edit(true, tx);
    }

    /// After an edit, undo or redo that moved pages (`moves`): the page the reader is on, the
    /// history, the comment card and the comment list's selected comment go with their pages. The
    /// pages that came are selected; if none did, the page now where the first page that went
    /// was; if none went either, the selection moves with its pages.
    fn pages_moved(&mut self, moves: &PageMoves) {
        let moved = &|page| moves.moved(page);
        let (slot, came) = (moves.slot(), moves.came());
        let last = self.page_count().saturating_sub(1);
        self.per_doc.page = moved(self.per_doc.page).or(slot).unwrap_or(0).min(last);
        self.per_doc.sel = None;
        self.clear_sidebar_transient();
        self.per_doc.history.remap(moved);
        self.comments_follow(|id| id.after_pages_moved(moved));
        if !came.is_empty() {
            self.per_doc.selected_pages = SelectedPages::of(&came, self.per_doc.page);
        } else if let Some(slot) = slot {
            self.per_doc.selected_pages = SelectedPages::of(&[slot], self.per_doc.page);
        } else {
            self.per_doc.selected_pages.remap(moved, self.per_doc.page);
        }
    }

    /// The open card and the comment list's selected comment follow an edit: `moved` gives where
    /// a comment is now (see [`CommentId::after_pages_moved`], [`CommentId::after_delete`]), None
    /// if it went; the card on one that went closes, and the selected comment goes.
    fn comments_follow(&mut self, moved: impl Fn(CommentId) -> Option<CommentId>) {
        match self.per_doc.card.map(&moved) {
            Some(Some(card)) => self.per_doc.card = Some(card),
            Some(None) => self.close_card(),
            None => {}
        }
        self.per_doc.comment_list.follow(moved);
    }

    /// After a rebuild to `document`, which changed pages `changed`: the card stays on its
    /// comment by id (see [`crate::comments::CommentId`]; its page moved with it already). If its
    /// page changed, that page's comments are read again at once, not with its text, so the card
    /// shows where it was; it closes if its comment is gone (an undo took its mark away).
    fn card_follows(&mut self, document: &Document, changed: &[PageId]) {
        let Some(card) = self.per_doc.card else { return };
        if let Some(page) = self.doc.as_mut().and_then(|d| d.pages.get_mut(card.page))
            && changed.contains(&page.id)
        {
            page.comments = document.comments(card.page);
        }
        if self.comment(card).is_none() {
            self.close_card();
        }
        self.card_text_follows();
    }

    fn step_edit(&mut self, forward: bool, tx: &mut Tx) {
        // The form's typing is an edit of its own, which an undo then takes back.
        self.commit_form_texts(tx);
        let Some((target, changed)) = self.doc.as_ref().and_then(|d| {
            let (target, edit) = d.edits.step(forward)?;
            Some((target, edit.changed_pages()))
        }) else {
            return;
        };
        self.rebuild(target, &changed, tx);
    }

    /// Adds `edit` after the applied edits (dropping any undone ones) and shows the result,
    /// keeping the view where it was. If the edit can't be made, or the document doesn't allow
    /// it, the document stays as it was. Returns whether the rebuild succeeded.
    pub(crate) fn edit(&mut self, edit: Edit, tx: &mut Tx) -> bool {
        self.edit_bringing(edit, Vec::new(), tx)
    }

    /// [`State::edit`] for an edit that brings in pages, which get ids `new_ids`, in order.
    pub(crate) fn edit_bringing(&mut self, edit: Edit, new_ids: Vec<PageId>, tx: &mut Tx) -> bool {
        self.push_edit(edit, new_ids, None, tx)
    }

    /// [`State::edit`] for a form edit, which leaves the form in state `form` (see `form`).
    pub(crate) fn form_edit(&mut self, edit: Edit, form: FormState, tx: &mut Tx) -> bool {
        self.push_edit(edit, Vec::new(), Some(Rc::new(form)), tx)
    }

    /// Adds `edit` (bringing in pages `new_ids`, leaving form state `form`) and shows the
    /// result; see [`State::edit`]. Only an edit the document allows is made (see `read_only`);
    /// attached file edits leave the form state as it was.
    ///
    /// On a document that has to be repaired first it asks for that (see `repair`) and makes the
    /// edit after it; a caller with more to do once the edit is made asks itself, before.
    fn push_edit(&mut self, edit: Edit, new_ids: Vec<PageId>, form: Option<Rc<FormState>>, tx: &mut Tx) -> bool {
        if !self.doc.as_ref().is_some_and(|d| d.allows_edit(&edit)) {
            return false;
        }
        if self.doc.as_ref().is_some_and(|d| d.damage != Damage::None) {
            self.asks_to_repair(move |s, tx| {
                s.push_edit(edit, new_ids, form, tx);
            });
            return false;
        }
        let Some(doc) = self.doc.as_mut() else { return false };
        let changed = edit.changed_pages();
        let gone = match edit {
            Edit::DeleteComment { page, order } => {
                let opened = Document::open_with_password(doc.bytes.clone(), doc.password.as_str());
                opened.map(|d| d.deleted_with(page, order)).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let (target, undone) = doc.edits.push(Entry { edit, new_ids, gone, form });
        if !self.rebuild(target, &changed, tx) {
            if let Some(doc) = self.doc.as_mut() {
                doc.edits.rollback(undone);
            }
            return false;
        }
        true
    }

    /// Rebuilds the open document with its first `applied` edits, invalidating only `changed`
    /// pages and keeping the view where it was (see the module's doc for pages that went or came
    /// back). Returns whether the rebuild succeeded; if not, nothing changed.
    pub(crate) fn rebuild(&mut self, applied: usize, changed: &[usize], tx: &mut Tx) -> bool {
        let Some(doc) = &self.doc else { return false };
        let Rebuilt { document, bytes, ids, sizes } = match Rebuilt::of(doc, applied) {
            Ok(rebuilt) => rebuilt,
            Err(why) => {
                eprintln!("{}: {why}", doc.name);
                return false;
            }
        };
        // Where the page the reader is on shows, to keep it there: read before the pages change.
        // Without pages there is nothing to keep in place: the scroll offset stays as it is.
        let here = if self.no_pages() { None } else { self.position_on(self.per_doc.page, [0.0, 0.0]) };
        let Some(doc) = self.doc.as_mut() else { return false };
        let moves = PageMoves::new(&doc.pages, ids, changed);
        let structural = moves.structural();
        let comments_moved = doc.edits.comments_moved(doc.edits.applied, applied).map(|(p, g, f)| (p, g.to_vec(), f));
        doc.step_to(applied);
        doc.move_pages(&moves, sizes);
        self.take_bytes(bytes);
        if structural {
            if let Some(doc) = self.doc.as_mut() {
                doc.reread_links(&document);
            }
            self.pages_moved(&moves);
            self.refresh_outline(document.outline());
        } else {
            self.drop_selection_on(changed);
        }
        if let Some((page, gone, forward)) = &comments_moved {
            self.comments_follow(|id| id.after_delete(*page, gone, *forward));
        }
        self.card_follows(&document, &moves.changed);
        self.close_stale_menus(structural || comments_moved.is_some());
        self.refresh_lists(&document);
        self.title = self.window_title();
        // The widest or tallest page may have changed: before scrolling, which goes by the zoom.
        self.refit();
        if let Some(here) = here {
            self.scroll_back(here, &moves, tx);
        }
        if structural {
            // The pages selected now stay until the reader moves on from this page.
            self.per_doc.selected_pages.on = self.per_doc.page;
        }
        true
    }

    /// The open document's bytes are `bytes` now, for the workers too. It gets a new id: work the
    /// old bytes still have under way is dropped as it lands, and the jobs are submitted anew.
    fn take_bytes(&mut self, bytes: Bytes) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.id = self.next_id;
        self.next_id += 1;
        doc.bytes = bytes.clone();
        if let Some(w) = &self.workers {
            w.set_document(doc.id, bytes, doc.password.clone());
        }
        self.per_doc.submitted.clear();
    }

    /// Clears the text selection if it's on one of pages `changed`: the text marked there is in
    /// the page's old geometry.
    fn drop_selection_on(&mut self, changed: &[usize]) {
        if self.per_doc.sel.as_ref().is_some_and(|sel| {
            let (a, b) = sel.ordered();
            changed.iter().any(|p| (a.page..=b.page).contains(p))
        }) {
            self.per_doc.sel = None;
        }
    }

    /// Closes the menus a rebuild may have left on something else. A comment's names its comment
    /// by place, which a page move or a delete may give another (`places_moved`), and its page's
    /// comments may be read again; the file an attached file's was open on may be gone.
    fn close_stale_menus(&mut self, places_moved: bool) {
        if places_moved || self.overlays.comment_menu.is_some_and(|m| self.comment(m.id).is_none()) {
            self.overlays.comment_menu = None;
        }
        self.overlays.file_menu = None;
    }

    /// The sidebar's lists as the rebuilt `document` has them.
    fn refresh_lists(&mut self, document: &Document) {
        self.per_doc.attached_files.refresh(document.attached_files());
        self.per_doc.comment_list.refresh(document);
        self.per_doc.signature_list.set_fields(SignatureFields::read(document));
    }

    /// Back to `here`, where the reader was before a rebuild that moved pages as `moves` says: the
    /// same place; on its page's top if it changed size (as far left as the view was); on the top
    /// of the page now in its place if it went.
    fn scroll_back(&mut self, here: Position, moves: &PageMoves, tx: &mut Tx) {
        let top = |page: usize| {
            let width = self.page_size(page)[0];
            Position { page, point: Point::new(here.point.x.min(f64::from(width)), here.point.y.min(0.0)) }
        };
        let pos = match moves.moved(here.page) {
            Some(page) if moves.old[here.page].1 != self.page_size(page) => top(page),
            Some(page) => Position { page, ..here },
            None => top(moves.slot().unwrap_or(0)),
        };
        self.scroll_to_position(pos, [0.0, 0.0], tx);
        // The page the view says the reader is on: near the end, a page before `pos`'s
        // when the last pages share the view.
        self.per_doc.page = self.current_page();
        // Where a thumbnail's jump landed has moved with it (see `pages`).
        if self.per_doc.selected_pages.landed.is_some() {
            self.per_doc.selected_pages.landed = self.here();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rot(page: usize) -> Entry {
        let edit = Edit::RotatePages { pages: vec![page], delta_deg: 90 };
        Entry { edit, new_ids: Vec::new(), gone: Vec::new(), form: None }
    }

    #[test]
    fn saved_at_tracks_dirty_across_undo_redo_and_branch_truncation() {
        let mut list = EditList::default();
        assert!(!list.dirty(), "fresh list is clean");

        let (t, _) = list.push(rot(0));
        list.set_applied(t);
        assert!(list.dirty());

        // Saving at applied = 1 marks it clean.
        list.mark_saved();
        assert!(!list.dirty(), "clean right after save");

        // Undoing past saved_at marks dirty again; redoing back clears it.
        let (back, _) = list.step(false).unwrap();
        list.set_applied(back);
        assert!(list.dirty(), "dirty when undone past saved point");
        let (fwd, _) = list.step(true).unwrap();
        list.set_applied(fwd);
        assert!(!list.dirty(), "clean again when redone back to saved point");

        // Undoing past saved_at and pushing a new edit invalidates saved_at (never falsely clean).
        let (back, _) = list.step(false).unwrap();
        list.set_applied(back);
        let (t2, _) = list.push(rot(1));
        list.set_applied(t2);
        assert!(list.dirty(), "new branch at same index as discarded save is dirty");

        // Undoing back to 0 is still dirty because the saved file had rot(0), not original.
        let (back, _) = list.step(false).unwrap();
        list.set_applied(back);
        assert!(list.dirty(), "original state differs from saved rot(0)");
    }
}
