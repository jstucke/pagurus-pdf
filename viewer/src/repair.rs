//! Repairing a damaged document: one whose index (its cross-reference data) leaves out objects the
//! document uses, so that an edit or a save could lose them (`pdfcore::Damage`). It opens as any
//! other does; the first change asked for shows "Repair file?" instead, with the change waiting.
//! "Repair and edit" writes the document anew in memory with all that's found in the file
//! (`pdfcore::repair`), shows that, and makes the change; Cancel leaves everything as it was, the
//! change (and typing that was to be committed) dropped. The file itself changes only as the
//! document is saved; until then the repaired document counts as changed, also with every edit
//! undone.
//!
//! A repair may find pages, comments, attached files or parts of a form that didn't show. The change
//! waiting may then have meant others than it now would, so it isn't made, and a toast says so.
//!
//! A document that can't be repaired takes no edits: what would change it is disabled, saying
//! why (see `read_only`).

use pdfcore::{Damage, Document};
use rune::Tx;

use crate::edit::PageId;
use crate::form::FormView;
use crate::overlays::Modal;
use crate::pages::SelectedPages;
use crate::state::{DocContent, State};
use crate::toast::ToastContent;

/// A change to the open document, to make later.
type Change = Box<dyn FnOnce(&mut State, &mut Tx)>;

/// The change waiting for the answer to "Repair file?".
pub(crate) struct RepairPrompt {
    then: Change,
}

impl State {
    /// Before a change to the open document: asks to repair it if it needs that first. True if it
    /// asks; the change then isn't to be made now, but `then` makes it once the reader agrees. A
    /// change asked for while the question shows already is dropped.
    pub(crate) fn asks_to_repair(&mut self, then: impl FnOnce(&mut State, &mut Tx) + 'static) -> bool {
        if self.doc.as_ref().is_none_or(|d| d.damage != Damage::Repairable) {
            return false;
        }
        if !self.repair_prompt_shows() {
            self.overlays.show(Modal::Repair(RepairPrompt { then: Box::new(then) }));
        }
        true
    }

    /// Does "Repair file?" show?
    pub(crate) fn repair_prompt_shows(&self) -> bool {
        matches!(self.overlays.modal(), Some(Modal::Repair(_)))
    }

    /// [`State::asks_to_repair`], for an action that commits typing before it does its own: asks
    /// only if there's typing, and `then` is the whole action again. The typing's field has given
    /// up focus by then in some cases, so that its commit asked already: `then` takes its place.
    pub(crate) fn typing_asks_to_repair(&mut self, then: impl FnOnce(&mut State, &mut Tx) + 'static) -> bool {
        if self.card_typing().is_none() && !self.form_view_ref().is_some_and(FormView::has_typing) {
            return false;
        }
        self.overlays.close_repair();
        self.asks_to_repair(then)
    }

    /// "Repair file?" canceled: the change isn't made, and typing is thrown away, or leaving its
    /// field would ask again.
    pub(crate) fn cancel_repair(&mut self) {
        self.overlays.close_repair();
        self.drop_typing();
    }

    /// Throws away the typing in the card and the form.
    fn drop_typing(&mut self) {
        self.drop_card_typing();
        if let Some(fv) = self.form_view_mut() {
            fv.sync_texts();
        }
    }

    /// "Repair file?" answered "Repair and edit".
    pub(crate) fn confirm_repair(&mut self, tx: &mut Tx) {
        let Some(RepairPrompt { then }) = self.overlays.close_repair() else { return };
        match self.repair(tx) {
            Ok(None) => then(self, tx),
            Ok(Some(missing)) => {
                self.close_card();
                self.show_toast(ToastContent::Repaired(missing));
            }
            Err(e) => {
                self.drop_typing();
                if let Some(doc) = &mut self.doc {
                    eprintln!("{}: couldn't repair the document: {e}", doc.name);
                    doc.damage = Damage::Beyond;
                    if let Some(fv) = doc.form_mut() {
                        fv.make_read_only();
                    }
                }
                self.show_toast(ToastContent::RepairFailed);
            }
        }
    }

    /// Puts the repaired document in place of the open one, which has no edits yet, and shows it
    /// where the view was; what the repair found that a change could have been about, if anything.
    fn repair(&mut self, tx: &mut Tx) -> Result<Option<Missing>, pdfcore::EditError> {
        let Some(doc) = &mut self.doc else { return Ok(None) };
        let repaired = pdfcore::repair(&doc.base_bytes)?;
        let old = Document::open(doc.base_bytes.clone()).map_err(pdfcore::EditError::Open)?;
        let document = Document::open(repaired.clone()).map_err(pdfcore::EditError::Open)?;
        doc.base_bytes = repaired;
        doc.damage = document.damage();
        doc.restrictions = document.restrictions();
        doc.may_sign = document.may_sign();
        doc.edits.mark_changed();
        let mut messages = Vec::new();
        let same_form = same_form(&old, &document);
        if !same_form {
            (doc.content, messages) = DocContent::of(&document);
        }
        let (before, after) = (doc.pages.len(), document.page_count());
        if after != before {
            // Which ones showed isn't known.
            doc.base_ids = (self.next_page_id..).take(after).map(PageId).collect();
            self.next_page_id += after as u64;
        }
        let all: Vec<usize> = (0..before).collect();
        self.rebuild(0, &all, tx);
        self.refresh_outline(document.outline());
        self.per_doc.form_effects.enqueue(messages, Vec::new());
        if after != before {
            self.per_doc.selected_pages = SelectedPages::only(self.per_doc.page);
            return Ok(Some(Missing::Pages(after - before)));
        }
        let comments = |doc: &Document| -> Vec<_> { (0..after).map(|page| doc.comments(page)).collect() };
        let same =
            same_form && old.attached_files() == document.attached_files() && comments(&old) == comments(&document);
        Ok((!same).then_some(Missing::Other))
    }
}

/// What a repair found that didn't show before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Missing {
    /// This many pages.
    Pages(usize),
    /// Comments, attached files or parts of the form.
    Other,
}

/// Do `a` and `b` have the same form, or both none, or none that can be read?
fn same_form(a: &Document, b: &Document) -> bool {
    match (a.form_packets(), b.form_packets()) {
        (Some(Ok(a)), Some(Ok(b))) => a.packets == b.packets,
        (Some(Err(_)), Some(Err(_))) | (None, None) => true,
        _ => false,
    }
}
