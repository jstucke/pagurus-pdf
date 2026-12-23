//! Repairing a damaged document: one whose index (its cross-reference data) leaves out objects the
//! document uses, so that an edit or a save could lose them (`pdfcore::Damage`). It opens as any
//! other does; the first change asked for shows "Repair file?" instead, with the change waiting.
//! "Repair and edit" writes the document anew in memory with all that's found in the file
//! (`pdfcore::repair`), shows that, and makes the change; Cancel leaves everything as it was, the
//! change (and typing that was to be committed) dropped. The file itself changes only as the
//! document is saved; until then the repaired document counts as changed, also with every edit
//! undone.
//!
//! A repair may find pages that didn't show. The change waiting may then have meant others than
//! it now would, so it isn't made, and a toast says so.
//!
//! A document that can't be repaired takes no edits: what would change it is disabled, saying
//! why (see `read_only`).

use pdfcore::{Damage, Document};
use rune::Tx;

use crate::edit::PageId;
use crate::overlays::Modal;
use crate::pages::SelectedPages;
use crate::state::State;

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

    /// "Repair file?" canceled: the change isn't made, and typing in the card is thrown away, or
    /// leaving its field would ask again.
    pub(crate) fn cancel_repair(&mut self) {
        self.overlays.close_repair();
        self.drop_card_typing();
    }

    /// "Repair file?" answered "Repair and edit".
    pub(crate) fn confirm_repair(&mut self, tx: &mut Tx) {
        let Some(RepairPrompt { then }) = self.overlays.close_repair() else { return };
        let pages = self.page_count();
        if let Err(e) = self.repair(tx) {
            if let Some(doc) = &mut self.doc {
                eprintln!("{}: couldn't repair the document: {e}", doc.name);
                doc.damage = Damage::Beyond;
            }
            self.drop_card_typing();
            self.show_repair_failed();
            return;
        }
        if self.page_count() == pages {
            then(self, tx);
        } else {
            self.show_repaired_pages(self.page_count() - pages);
        }
    }

    /// Puts the repaired document in place of the open one, which has no edits yet, and shows it
    /// where the view was.
    fn repair(&mut self, tx: &mut Tx) -> Result<(), pdfcore::EditError> {
        let Some(doc) = &mut self.doc else { return Ok(()) };
        let repaired = pdfcore::repair(&doc.base_bytes)?;
        let document = Document::open(repaired.clone()).map_err(pdfcore::EditError::Open)?;
        doc.base_bytes = repaired;
        doc.damage = document.damage();
        doc.restrictions = document.restrictions();
        doc.may_sign = document.may_sign();
        doc.edits.mark_changed();
        let (before, after) = (doc.pages.len(), document.page_count());
        if after != before {
            // Which ones showed isn't known.
            doc.base_ids = (self.next_page_id..).take(after).map(PageId).collect();
            self.next_page_id += after as u64;
        }
        let all: Vec<usize> = (0..before).collect();
        self.rebuild(0, &all, tx);
        if after != before {
            self.selected_pages = SelectedPages::only(self.page);
        }
        Ok(())
    }
}
