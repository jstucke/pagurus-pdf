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
//! The page actions (rotate today) act on the selected pages, or on the page the reader is on
//! when none are selected.
//!
//! A read-only document (see the glossary) takes no edit its restrictions forbid: the page
//! actions are disabled, saying why ([`State::page_edits_blocked`]), and an edit asked for
//! anyway is ignored.

use pdfcore::{Document, Edit, EditRestrictions, Point};
use rune::Tx;

use crate::position::Position;
use crate::state::{State, largest};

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
/// on disk (`saved_at`; `None` if a new edit discarded the saved redo branch).
#[derive(Debug)]
pub(crate) struct EditList {
    edits: Vec<Edit>,
    applied: usize,
    saved_at: Option<usize>,
}

impl Default for EditList {
    fn default() -> Self {
        Self { edits: Vec::new(), applied: 0, saved_at: Some(0) }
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

    /// Drops any undone edits, appends `edit`, and returns the dropped tail and prior `saved_at`
    /// so a failed rebuild can restore the list as it was.
    fn push(&mut self, edit: Edit) -> (usize, Vec<Edit>, Option<usize>) {
        let prev_saved = self.saved_at;
        if self.saved_at.is_some_and(|s| s > self.applied) {
            self.saved_at = None;
        }
        let undone = self.edits.split_off(self.applied);
        self.edits.push(edit);
        (self.edits.len(), undone, prev_saved)
    }

    /// Undoes a `push` whose rebuild failed.
    fn rollback(&mut self, undone: Vec<Edit>, prev_saved: Option<usize>) {
        self.edits.pop();
        self.edits.extend(undone);
        self.saved_at = prev_saved;
    }

    fn set_applied(&mut self, applied: usize) {
        debug_assert!(applied <= self.edits.len());
        self.applied = applied;
    }
}

/// Why the page actions are disabled on an encrypted document.
const ENCRYPTED: &str = "Can't edit pages of an encrypted PDF yet";
/// Why they are on a document whose certifying signature forbids page changes.
const SIGNED: &str = "The document's signature doesn't allow page changes";

/// Does `restrictions` allow `edit`?
fn allowed(restrictions: EditRestrictions, edit: &Edit) -> bool {
    match edit {
        Edit::RotatePages { .. } => restrictions.can_edit_pages(),
    }
}

/// The pages `edit` changes, so a rebuild drops only their cached contents.
fn changed_pages(edit: &Edit) -> &[usize] {
    match edit {
        Edit::RotatePages { pages, .. } => pages,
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
        match self.doc.as_ref()?.restrictions {
            EditRestrictions::None | EditRestrictions::HasApprovalSignature => None,
            EditRestrictions::Encrypted => Some(ENCRYPTED),
            EditRestrictions::CertifiedDocMdp { .. } => Some(SIGNED),
        }
    }

    /// The pages the page actions act on: the selected ones, or the page the reader is on if
    /// none are.
    pub(crate) fn pages_to_act_on(&self) -> Vec<usize> {
        let selected = self.selected_pages.pages();
        if selected.is_empty() { vec![self.page] } else { selected }
    }

    /// Rotates pages `pages` a quarter turn `rotation`.
    pub(crate) fn rotate_pages(&mut self, pages: Vec<usize>, rotation: Rotation, tx: &mut Tx) {
        if pages.is_empty() {
            return;
        }
        self.edit(Edit::RotatePages { pages, delta_deg: rotation.degrees() }, tx);
    }

    /// Undoes the last applied edit, if any.
    pub(crate) fn undo(&mut self, tx: &mut Tx) {
        self.step_edit(false, tx);
    }

    /// Redoes the next undone edit, if any.
    pub(crate) fn redo(&mut self, tx: &mut Tx) {
        self.step_edit(true, tx);
    }

    fn step_edit(&mut self, forward: bool, tx: &mut Tx) {
        let Some((target, changed)) = self.doc.as_ref().and_then(|d| {
            let (target, edit) = d.edits.step(forward)?;
            Some((target, changed_pages(edit).to_vec()))
        }) else {
            return;
        };
        self.rebuild(target, &changed, tx);
    }

    /// Adds `edit` after the applied edits (dropping any undone ones) and shows the result,
    /// keeping the view where it was. If the edit can't be made, or the document doesn't allow
    /// it, the document stays as it was.
    fn edit(&mut self, edit: Edit, tx: &mut Tx) {
        let Some(doc) = self.doc.as_mut() else { return };
        if !allowed(doc.restrictions, &edit) {
            return;
        }
        let changed = changed_pages(&edit).to_vec();
        let (target, undone, prev_saved) = doc.edits.push(edit);
        if !self.rebuild(target, &changed, tx)
            && let Some(doc) = self.doc.as_mut()
        {
            doc.edits.rollback(undone, prev_saved);
        }
    }

    /// Rebuilds the open document with its first `applied` edits, invalidating only `changed`
    /// pages and keeping the view where it was. Returns whether the rebuild succeeded.
    fn rebuild(&mut self, applied: usize, changed: &[usize], tx: &mut Tx) -> bool {
        let Some(doc) = &self.doc else { return false };
        let rebuilt = pdfcore::apply_edits(&doc.base_bytes, doc.edits.prefix(applied)).and_then(|bytes| {
            Ok((Document::open(bytes.clone()).map_err(pdfcore::EditError::Open)?.page_sizes(), bytes))
        });
        let (sizes, bytes) = match rebuilt {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{}: couldn't change the document: {e}", doc.name);
                return false;
            }
        };
        // Where the page the reader is on shows, to keep it there.
        let here = self.position_on(self.page, [0.0, 0.0]);
        let Some(doc) = self.doc.as_mut() else { return false };
        // Today's edits only rotate in place; structural edits (delete, reorder, insert) will
        // reconcile `doc.pages` by `PageId` here instead of zipping by index.
        debug_assert_eq!(doc.pages.len(), sizes.len());
        // The pages it changed, by id: the edits to come may move pages.
        let changed_ids: Vec<PageId> = changed.iter().filter_map(|&i| doc.pages.get(i)).map(|p| p.id).collect();
        // A new id: work the old bytes still have under way is dropped as it lands.
        let id = self.next_id;
        self.next_id += 1;
        doc.id = id;
        doc.edits.set_applied(applied);
        doc.bytes = bytes.clone();
        if let Some(w) = &self.workers {
            w.set_document(id, bytes);
        }
        for (page, size) in doc.pages.iter_mut().zip(sizes) {
            page.size = size;
            if changed_ids.contains(&page.id) {
                page.forget_contents();
            }
        }
        [doc.max_w, doc.max_h] = largest(doc.pages.iter().map(|p| p.size));
        // The text marked on a changed page is in its old geometry.
        if self.sel.as_ref().is_some_and(|sel| {
            let (a, b) = sel.ordered();
            changed.iter().any(|p| (a.page..=b.page).contains(p))
        }) {
            self.sel = None;
        }
        if self.card.is_some_and(|c| changed.contains(&c.page)) {
            self.close_card();
        }
        self.submitted.clear();
        self.title = self.window_title();
        // The widest or tallest page may have changed.
        self.refit();
        // The same place, or on the page if it changed, its top (as far left as the view was).
        if let Some(here) = here {
            let pos = if changed.contains(&here.page) {
                let width = self.page_size(here.page)[0];
                Position {
                    page: here.page,
                    point: Point::new(here.point.x.min(f64::from(width)), here.point.y.min(0.0)),
                }
            } else {
                here
            };
            self.scroll_to_position(pos, [0.0, 0.0], tx);
            // Where a thumbnail's jump landed has moved with it (see `pages`).
            if self.selected_pages.landed.is_some() {
                self.selected_pages.landed = self.here();
            }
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

        let (t, _, _) = list.push(rot(0));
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
        let (t2, _, _) = list.push(rot(1));
        list.set_applied(t2);
        assert!(list.dirty(), "new branch at same index as discarded save is dirty");

        // Undoing back to 0 is still dirty because the saved file had rot(0), not original.
        let (back, _) = list.step(false).unwrap();
        list.set_applied(back);
        assert!(list.dirty(), "original state differs from saved rot(0)");
    }
}
