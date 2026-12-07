//! Changing the open document: its edit list, undo and redo, and the rebuild after each edit.
//!
//! The document keeps its original bytes, the edits made since it opened, and how many of them
//! are applied (`applied`; the ones past it are what Redo puts back). After an edit, undo, or
//! redo, `pdfcore` builds the original bytes plus one incremental update holding the applied
//! edits (ADR 0003), and the viewer reopens that in memory, so the pages show exactly what
//! other viewers will show. Each page has an id for the session, so a rebuild keeps what the
//! viewer has for the pages the step left alone (their images, thumbnails, text, links and
//! comments) and drops it only for the pages it changed. While there are applied edits, the
//! window title starts with `• `.
//!
//! The page actions (rotate, delete, reorder) act on the selected pages, or on the page the
//! reader is on when none are selected.
//!
//! Deleting or reordering pages asks nothing (undo puts them back) and never deletes the last
//! one. The pages kept keep what the viewer has for them (no re-render); their links are read
//! again, as the pages they lead to have other numbers now (a link to a deleted page leads
//! nowhere, as does an outline entry, which stays as a heading). The text selection clears, the
//! history forgets only places on deleted pages and remaps moved ones, and the comment card
//! stays on its comment (moving with its page), closing once that is gone, after this or any
//! other edit. After a delete, the page now where the first deleted one was is selected, and the view goes there if its page went; undoing a
//! delete selects the pages it brings back. After a reorder, the moved pages stay selected and
//! the view follows the current page.
//!
//! Attaching and removing files (see `attached_files`) are edits too, changing no page; so are
//! text marks (see `marks`) and the changes to comments (see `comments`), changing the pages
//! they're on. A comment delete takes places out of its page's annotations, so the open card on
//! a later comment there moves up as it's made or redone, and back as it's undone. After every
//! rebuild the Files tab lists the files the document now has.
//!
//! A read-only document (see the glossary) takes no edit its restrictions forbid: the page
//! actions are disabled, saying why ([`State::page_edits_blocked`]), and an edit asked for
//! anyway is ignored.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use pdfcore::{Document, Edit, EditRestrictions, Point};
use rune::Tx;
use xfa::FormState;

use crate::pages::{SCROLL, SelectedPages, row_key};
use crate::position::Position;
use crate::state::{Page, State, largest};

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

/// The edits made to a document, how many are applied (`applied <= edits.len()`;
/// `edits[applied..]` is the redo stack), and the applied count that matches what was last saved
/// on disk (`saved_at`; `None` if a new edit discarded the saved redo branch). Each edit has the
/// ids of the pages it brings in (`new_ids`, one list per edit: an insert's pages, in order), so
/// they keep their ids however often it's undone and redone; and the places in its page's
/// annotations that it takes out (`gone`, one list per edit: a comment delete's, see
/// [`Document::deleted_with`]), so the open card moves with the comments after them. A form
/// edit has the form state it leaves (`forms`; see `form`), which the form view takes again as
/// it's undone past or redone; the state before it is the previous form edit's, or the one the
/// form opened with.
#[derive(Debug)]
pub(crate) struct EditList {
    edits: Vec<Edit>,
    new_ids: Vec<Vec<PageId>>,
    gone: Vec<Vec<usize>>,
    forms: Vec<Option<Rc<FormState>>>,
    applied: usize,
    saved_at: Option<usize>,
}

impl Default for EditList {
    fn default() -> Self {
        Self {
            edits: Vec::new(),
            new_ids: Vec::new(),
            gone: Vec::new(),
            forms: Vec::new(),
            applied: 0,
            saved_at: Some(0),
        }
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
        self.applied < self.edits.len()
    }

    /// Marks the current applied prefix as matching what is saved on disk.
    pub(crate) fn mark_saved(&mut self) {
        self.saved_at = Some(self.applied);
    }

    /// Do the applied edits take a page, comment or attached file out of the document?
    pub(crate) fn removes_content(&self) -> bool {
        self.prefix(self.applied).iter().any(|edit| {
            matches!(edit, Edit::DeletePages { .. } | Edit::RemoveAttachedFile { .. } | Edit::DeleteComment { .. })
        })
    }

    /// The first `applied` edits.
    fn prefix(&self, applied: usize) -> &[Edit] {
        &self.edits[..applied]
    }

    /// Next cursor and the edit it steps over when undoing (`forward == false`) or redoing
    /// (`forward == true`), if a step is available.
    fn step(&self, forward: bool) -> Option<(usize, &Edit)> {
        if forward {
            (self.applied < self.edits.len()).then(|| (self.applied + 1, &self.edits[self.applied]))
        } else {
            self.applied.checked_sub(1).map(|target| (target, &self.edits[target]))
        }
    }

    /// The form state the first `applied` edits leave: the last form edit's; None if none of
    /// them is one.
    pub(crate) fn form_state(&self, applied: usize) -> Option<&Rc<FormState>> {
        self.forms[..applied].iter().rev().find_map(Option::as_ref)
    }

    /// The ids of the pages the first `applied` edits bring in, one list per edit.
    fn prefix_ids(&self, applied: usize) -> &[Vec<PageId>] {
        &self.new_ids[..applied]
    }

    /// Going from `from` applied edits to `to`, one step: the page of the comment delete stepped
    /// over, the places in its annotations that it takes out, and whether it's redone (or
    /// made) rather than undone. None for any other step.
    fn comments_moved(&self, from: usize, to: usize) -> Option<(usize, &[usize], bool)> {
        let (at, forward) = if to == from + 1 { (from, true) } else { (to, false) };
        if to.abs_diff(from) != 1 {
            return None;
        }
        match self.edits.get(at)? {
            &Edit::DeleteComment { page, .. } => Some((page, &self.gone[at], forward)),
            _ => None,
        }
    }

    /// Drops any undone edits, appends `edit` (bringing in pages `new_ids`, taking out places
    /// `gone` of its page's annotations, leaving form state `form`), and returns what a failed
    /// rebuild needs to restore the list as it was.
    fn push(
        &mut self,
        edit: Edit,
        new_ids: Vec<PageId>,
        gone: Vec<usize>,
        form: Option<Rc<FormState>>,
    ) -> (usize, Undone) {
        let prev_saved = self.saved_at;
        if self.saved_at.is_some_and(|s| s > self.applied) {
            self.saved_at = None;
        }
        let undone = Undone {
            edits: self.edits.split_off(self.applied),
            new_ids: self.new_ids.split_off(self.applied),
            gone: self.gone.split_off(self.applied),
            forms: self.forms.split_off(self.applied),
            prev_saved,
        };
        self.edits.push(edit);
        self.new_ids.push(new_ids);
        self.gone.push(gone);
        self.forms.push(form);
        (self.edits.len(), undone)
    }

    /// Undoes a `push` whose rebuild failed.
    fn rollback(&mut self, undone: Undone) {
        self.edits.pop();
        self.new_ids.pop();
        self.gone.pop();
        self.forms.pop();
        self.edits.extend(undone.edits);
        self.new_ids.extend(undone.new_ids);
        self.gone.extend(undone.gone);
        self.forms.extend(undone.forms);
        self.saved_at = undone.prev_saved;
    }

    fn set_applied(&mut self, applied: usize) {
        debug_assert!(applied <= self.edits.len());
        self.applied = applied;
    }
}

/// What [`EditList::push`] dropped, to put back if the edit fails.
#[derive(Debug)]
struct Undone {
    edits: Vec<Edit>,
    new_ids: Vec<Vec<PageId>>,
    gone: Vec<Vec<usize>>,
    forms: Vec<Option<Rc<FormState>>>,
    prev_saved: Option<usize>,
}

/// Why the page actions are disabled on an encrypted document.
const ENCRYPTED: &str = "Can't edit pages of an encrypted PDF yet";
/// Why they are on a document whose certifying signature forbids page changes.
const SIGNED: &str = "The document's signature doesn't allow page changes";
/// Why Delete is disabled when every page is selected.
const EVERY_PAGE: &str = "Can't delete every page";

/// The ids of the pages `edits` leave, the base document's pages having ids `base` and each
/// edit bringing in the pages of its list in `new_ids`.
fn page_ids(base: &[PageId], edits: &[Edit], new_ids: &[Vec<PageId>]) -> Vec<PageId> {
    let mut ids = base.to_vec();
    for (edit, new) in edits.iter().zip(new_ids) {
        edit.move_pages(&mut ids, new);
    }
    ids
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
        if self.unsupported_form() {
            return Some(crate::form::UNSUPPORTED_BLOCKED);
        }
        self.edits_blocked(EditRestrictions::can_edit_pages, ENCRYPTED, SIGNED, Some(crate::form::PAGES_BLOCKED))
    }

    /// Whether the open document takes the edits `can` allows: `None` if it does, else why
    /// not, `encrypted` for an encrypted document, `signed` for one whose signature forbids
    /// them and `form` for one in the form view, if they're among those it doesn't take (there
    /// the form is filled in, and attached files change as anywhere else).
    pub(crate) fn edits_blocked(
        &self,
        can: fn(EditRestrictions) -> bool,
        encrypted: &'static str,
        signed: &'static str,
        form: Option<&'static str>,
    ) -> Option<&'static str> {
        let doc = self.doc.as_ref()?;
        let restrictions = doc.restrictions;
        match restrictions {
            _ if doc.form.is_some() && form.is_some() => form,
            _ if can(restrictions) => None,
            EditRestrictions::Encrypted { .. } => Some(encrypted),
            _ => Some(signed),
        }
    }

    /// The pages the page actions act on: the selected ones, or the page the reader is on if
    /// none are.
    pub(crate) fn pages_to_act_on(&self) -> Vec<usize> {
        let selected = self.selected_pages.pages();
        if selected.is_empty() { vec![self.page] } else { selected }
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
        self.edit(Edit::DeletePages { pages }, tx);
        // The thumbnail selected now, in view.
        let cols = self.thumbs_in_view.cols.max(1);
        tx.scroll_into_view_in(SCROLL, row_key(cols, self.selected_pages.cursor() / cols));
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
        if !self.edit(Edit::ReorderPages { new_order }, tx) {
            return false;
        }
        let cols = self.thumbs_in_view.cols.max(1);
        tx.scroll_into_view_in(SCROLL, row_key(cols, self.selected_pages.cursor() / cols));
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

    /// After an edit, undo or redo that moved pages: the page the reader is on, the history and
    /// the comment card go with their pages (`moved` gives an old page number's new one, None
    /// for a page that went). `slot` is the page now where the first page that went was, and
    /// `came_back` the pages an undo brought back: they're selected.
    fn pages_moved(&mut self, moved: &dyn Fn(usize) -> Option<usize>, slot: Option<usize>, came_back: &[usize]) {
        let last = self.page_count().saturating_sub(1);
        self.page = moved(self.page).or(slot).unwrap_or(0).min(last);
        self.sel = None;
        self.clear_sidebar_transient();
        self.history.remap(moved);
        match self.card.map(|c| (c, moved(c.page))) {
            Some((mut c, Some(page))) => {
                c.page = page;
                self.card = Some(c);
            }
            Some((_, None)) => self.close_card(),
            None => {}
        }
        if !came_back.is_empty() {
            self.selected_pages = SelectedPages::of(came_back, self.page);
        } else if let Some(slot) = slot {
            self.selected_pages = SelectedPages::of(&[slot], self.page);
        } else {
            self.selected_pages.remap(moved, self.page);
        }
    }

    /// After a step over a comment delete on page `page` that takes out places `gone` of its
    /// annotations (made or redone if `forward`, else undone): the open card on a later comment
    /// there moves with it, and the card on one it takes out closes.
    fn card_moves(&mut self, page: usize, gone: &[usize], forward: bool) {
        let Some(mut card) = self.card.filter(|c| c.page == page) else { return };
        if forward {
            if gone.contains(&card.order) {
                return self.close_card();
            }
            card.order -= gone.iter().filter(|&&p| p < card.order).count();
        } else {
            // In order, each place that comes back at or before it moves it on one.
            for &p in gone {
                if p <= card.order {
                    card.order += 1;
                }
            }
        }
        self.card = Some(card);
    }

    /// After a rebuild to `document`, which changed pages `changed`: the card stays on its
    /// comment by id (see [`crate::comments::CommentId`]; its page moved with it already). If its
    /// page changed, that page's comments are read again at once, not with its text, so the card
    /// shows where it was; it closes if its comment is gone (an undo took its mark away).
    fn card_follows(&mut self, document: &Document, changed: &[PageId]) {
        let Some(card) = self.card else { return };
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
    /// result; see [`State::edit`]. A document in the form view takes form edits and attached
    /// file edits only (which leave the form state as it was), and only such a document takes
    /// form edits; a dynamic form that isn't supported takes attached file edits only (its pages
    /// don't show).
    fn push_edit(&mut self, edit: Edit, new_ids: Vec<PageId>, form: Option<Rc<FormState>>, tx: &mut Tx) -> bool {
        let Some(doc) = self.doc.as_mut() else { return false };
        let is_form_edit = matches!(edit, Edit::FillForm { .. });
        let is_file_edit = matches!(edit, Edit::AttachFiles { .. } | Edit::RemoveAttachedFile { .. });
        if !edit.allowed_by(doc.restrictions)
            || (doc.form.is_some() && !is_form_edit && !is_file_edit)
            || (doc.form.is_none() && is_form_edit)
            || (doc.unsupported_form.is_some() && !is_file_edit)
        {
            return false;
        }
        let changed = edit.changed_pages();
        let gone = match edit {
            Edit::DeleteComment { page, order } => {
                let opened = Document::open_with_password(doc.bytes.clone(), doc.password.as_str());
                opened.map(|d| d.deleted_with(page, order)).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let (target, undone) = doc.edits.push(edit, new_ids, gone, form);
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
    /// back). Returns whether the rebuild succeeded.
    fn rebuild(&mut self, applied: usize, changed: &[usize], tx: &mut Tx) -> bool {
        let Some(doc) = &self.doc else { return false };
        let password = doc.password.as_str();
        let rebuilt = pdfcore::apply_edits_with_password(&doc.base_bytes, password, doc.edits.prefix(applied))
            .and_then(|bytes| {
                let document = Document::open_with_password(bytes.clone(), password);
                Ok((document.map_err(pdfcore::EditError::Open)?, bytes))
            });
        let (document, bytes) = match rebuilt {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{}: couldn't change the document: {e}", doc.name);
                return false;
            }
        };
        let sizes = document.page_sizes();
        let new_ids = page_ids(&doc.base_ids, doc.edits.prefix(applied), doc.edits.prefix_ids(applied));
        if new_ids.len() != sizes.len() {
            eprintln!("{}: the rebuilt document has {} pages, not {}", doc.name, sizes.len(), new_ids.len());
            return false;
        }
        // Where the page the reader is on shows, to keep it there.
        // Without pages there is nothing to keep in place: the scroll offset stays as it is.
        let here = if self.no_pages() { None } else { self.position_on(self.page, [0.0, 0.0]) };
        let Some(doc) = self.doc.as_mut() else { return false };
        let old_ids: Vec<PageId> = doc.pages.iter().map(|p| p.id).collect();
        let old_sizes: Vec<[f32; 2]> = doc.pages.iter().map(|p| p.size).collect();
        // The pages it changed, by id: the edits to come may move pages.
        let changed_ids: Vec<PageId> = changed.iter().filter_map(|&i| old_ids.get(i)).copied().collect();
        let comments_moved = doc.edits.comments_moved(doc.edits.applied, applied).map(|(p, g, f)| (p, g.to_vec(), f));
        // A new id: work the old bytes still have under way is dropped as it lands.
        let id = self.next_id;
        self.next_id += 1;
        doc.id = id;
        // The form view's model in step, without merging again; only if the form state changed,
        // so a file edit leaves typing not yet committed, and an open list, as they are.
        let form_before = doc.edits.form_state(doc.edits.applied).cloned();
        doc.edits.set_applied(applied);
        doc.bytes = bytes.clone();
        let form_state = doc.edits.form_state(applied).cloned();
        let form_changed = match (&form_before, &form_state) {
            (Some(a), Some(b)) => !Rc::ptr_eq(a, b),
            (a, b) => a.is_some() != b.is_some(),
        };
        if form_changed && let Some(fv) = doc.form.as_mut() {
            fv.take_state(form_state.as_deref());
        }
        if let Some(w) = &self.workers {
            w.set_document(id, bytes, doc.password.clone());
        }
        let mut old: HashMap<PageId, Page> = doc.pages.drain(..).map(|p| (p.id, p)).collect();
        doc.pages = new_ids
            .iter()
            .zip(sizes)
            .map(|(&id, size)| {
                let mut page = old.remove(&id).unwrap_or_else(|| Page::new(id, size));
                page.size = size;
                if changed_ids.contains(&id) {
                    page.forget_contents();
                }
                page
            })
            .collect();
        [doc.max_w, doc.max_h] = largest(doc.pages.iter().map(|p| p.size));
        let structural = old_ids != new_ids;
        let new_index: HashMap<PageId, usize> = new_ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        // Where an old page number is now; None for a page that went.
        let moved = |page: usize| old_ids.get(page).and_then(|id| new_index.get(id)).copied();
        // The page now where the first page that went was.
        let n = new_ids.len();
        let slot = old_ids.iter().position(|id| !new_index.contains_key(id)).map(|p| p.min(n - 1));
        if structural {
            // Their links lead to pages with other numbers now: read again for every page that
            // has them (a far page keeps its links when its text goes, and a page whose text
            // failed isn't extracted again). The others read theirs with their text.
            for (i, page) in doc.pages.iter_mut().enumerate() {
                if page.text.is_some() || page.text_failed || !page.links.is_empty() {
                    page.links = document.links(i);
                }
            }
            let came_back: Vec<usize> =
                new_ids.iter().enumerate().filter(|(_, id)| !old_ids.contains(id)).map(|(i, _)| i).collect();
            self.pages_moved(&moved, slot, &came_back);
            self.refresh_outline(document.outline());
        } else {
            // The text marked on a changed page is in its old geometry.
            if self.sel.as_ref().is_some_and(|sel| {
                let (a, b) = sel.ordered();
                changed.iter().any(|p| (a.page..=b.page).contains(p))
            }) {
                self.sel = None;
            }
        }
        if let Some((page, gone, forward)) = &comments_moved {
            self.card_moves(*page, gone, *forward);
        }
        self.card_follows(&document, &changed_ids);
        // A comment's menu names its comment by place, which a page move or a delete may give
        // another; and its page's comments may be read again.
        if structural || comments_moved.is_some() || self.comment_menu.is_some_and(|m| self.comment(m.id).is_none()) {
            self.comment_menu = None;
        }
        self.submitted.clear();
        self.attached_files.refresh(document.attached_files());
        self.title = self.window_title();
        // The widest or tallest page may have changed.
        self.refit();
        // The same place; on its page's top if it changed size (as far left as the view was); on
        // the top of the page now in its place if it went.
        if let Some(here) = here {
            let top = |page: usize| {
                let width = self.page_size(page)[0];
                Position { page, point: Point::new(here.point.x.min(f64::from(width)), here.point.y.min(0.0)) }
            };
            let pos = match moved(here.page) {
                Some(page) if old_sizes.get(here.page) != Some(&self.page_size(page)) => top(page),
                Some(page) => Position { page, ..here },
                None => top(slot.unwrap_or(0)),
            };
            self.scroll_to_position(pos, [0.0, 0.0], tx);
            // The page the view says the reader is on: near the end, a page before `pos`'s
            // when the last pages share the view.
            self.page = self.current_page();
            // Where a thumbnail's jump landed has moved with it (see `pages`).
            if self.selected_pages.landed.is_some() {
                self.selected_pages.landed = self.here();
            }
        }
        if structural {
            // The pages selected now stay until the reader moves on from this page.
            self.selected_pages.on = self.page;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rot(page: usize) -> Edit {
        Edit::RotatePages { pages: vec![page], delta_deg: 90 }
    }

    #[test]
    fn saved_at_tracks_dirty_across_undo_redo_and_branch_truncation() {
        let mut list = EditList::default();
        assert!(!list.dirty(), "fresh list is clean");

        let (t, _) = list.push(rot(0), Vec::new(), Vec::new(), None);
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
        let (t2, _) = list.push(rot(1), Vec::new(), Vec::new(), None);
        list.set_applied(t2);
        assert!(list.dirty(), "new branch at same index as discarded save is dirty");

        // Undoing back to 0 is still dirty because the saved file had rot(0), not original.
        let (back, _) = list.step(false).unwrap();
        list.set_applied(back);
        assert!(list.dirty(), "original state differs from saved rot(0)");
    }
}
