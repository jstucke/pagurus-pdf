//! Inserting pages from other PDFs into the open document: Insert pages… in the Pages view's
//! action strip (after the last selected page, or the page the reader is on), Insert pages
//! before… and after… in a thumbnail's context menu, or PDFs dropped onto the Pages tab (at the
//! slot dropped on, or at the end). A PDF dropped onto the reading view still opens instead.
//!
//! The files dropped at once go in as one edit, in the order given, and one undo takes them all
//! out. If any of them can't be inserted (it can't be read, is encrypted, or isn't a PDF), none
//! is, and a toast names the one that failed. The pages inserted come with their comments,
//! links and outline entries (`pdfcore` copies them). They're new pages to the viewer, so only
//! they render; the pages already there keep what the viewer has for them, and move as for a
//! reorder (see `edit`). The pages inserted are selected, the sidebar shows them, and the view
//! jumps to the first.
//!
//! A read-only document takes no insert: Insert pages… is disabled, saying why, and a PDF
//! dropped onto its Pages tab isn't inserted (nor opened), a toast saying why.

use std::path::PathBuf;
use std::sync::Arc;

use pdfcore::{Edit, source_page_count};
use rune::{FileDialogOptions, Tx};

use crate::edit::PageId;
use crate::pages::{SCROLL, row_key};
use crate::save::file_name;
use crate::sidebar::SidebarTab;
use crate::state::State;
use crate::toast::ToastContent;

/// The slot after the last of pages `pages` (0 if there are none).
pub(crate) fn slot_after(pages: &[usize]) -> usize {
    pages.iter().max().map_or(0, |p| p + 1)
}

impl State {
    /// Where Insert pages… in the action strip puts the pages: after the last page it would act
    /// on (the selected pages, or the page the reader is on).
    pub(crate) fn insert_slot(&self) -> usize {
        slot_after(&self.pages_to_act_on())
    }

    /// Asks for a PDF and inserts its pages before page `at` of the open document, if it's still
    /// the one open when the answer comes (closer to the end if pages went meanwhile).
    pub(crate) fn ask_insert_pages(&mut self, at: usize, tx: &mut Tx) {
        let Some(doc) = &self.doc else { return };
        if self.page_edits_blocked().is_some() {
            return;
        }
        let opened = doc.opened_id;
        let options =
            FileDialogOptions { title: "Insert pages".into(), ..Default::default() }.filter("PDF documents", &["pdf"]);
        tx.open_file(options, move |s: &mut State, result, tx| match result {
            Ok(Some(path)) if s.doc.as_ref().is_some_and(|d| d.opened_id == opened) => {
                s.insert_pages(at, &[path], tx);
            }
            Ok(_) => {}
            Err(e) => s.show_toast(ToastContent::InsertFailed(format!("Couldn't show the Insert pages dialog: {e}"))),
        });
    }

    /// PDFs `files` dropped onto the Pages tab: inserted at the slot dropped on (the end if the
    /// drop has no position), unless a dialog is open.
    pub(crate) fn drop_pdfs_on_thumbnails(&mut self, files: &[PathBuf], tx: &mut Tx) {
        self.per_doc.file_drop = None;
        if self.dialog_open() {
            return;
        }
        let at = tx.drop_point().map_or(self.page_count(), |p| self.drop_target_at(p.window_x, p.window_y).slot);
        self.insert_pages(at, files, tx);
    }

    /// A file drag over the thumbnails is at window point `(wx, wy)`: the insertion indicator
    /// shows where its PDFs would go (not on a read-only document, which takes none).
    pub(crate) fn file_drop_move(&mut self, wx: f32, wy: f32) {
        let takes = self.page_edits_blocked().is_none() && !self.dialog_open();
        self.per_doc.file_drop = takes.then(|| self.drop_target_at(wx, wy));
    }

    /// Inserts every page of PDFs `paths`, in order, before page `at`, as one edit; nothing if
    /// any of them can't be inserted, a toast naming it. Selects the pages inserted and jumps to
    /// the first. Returns whether they went in.
    pub(crate) fn insert_pages(&mut self, at: usize, paths: &[PathBuf], tx: &mut Tx) -> bool {
        if paths.is_empty() || self.doc.is_none() {
            return false;
        }
        if let Some(why) = self.page_edits_blocked() {
            self.show_toast(ToastContent::InsertFailed(why.to_string()));
            return false;
        }
        let mut sources = Vec::new();
        let mut count = 0;
        for path in paths {
            let name = file_name(path);
            let bytes = match std::fs::read(path) {
                Ok(b) => Arc::new(b),
                Err(e) => {
                    self.show_toast(ToastContent::InsertFailed(format!("Couldn't read {name}: {e}")));
                    return false;
                }
            };
            match source_page_count(&bytes) {
                Ok(n) => count += n,
                Err(e) => {
                    self.show_toast(ToastContent::InsertFailed(format!("{name}: {e}")));
                    return false;
                }
            }
            sources.push(bytes);
        }
        let again = paths.to_vec();
        if self.asks_to_repair(move |s, tx| {
            s.insert_pages(at, &again, tx);
        }) {
            return false;
        }
        let new_ids = (self.next_page_id..).take(count).map(PageId).collect();
        self.next_page_id += count as u64;
        let at = at.min(self.page_count());
        if !self.edit_bringing(Edit::InsertPages { at, sources }, new_ids, tx) {
            self.show_toast(ToastContent::InsertFailed("The pages couldn't be inserted into this document.".into()));
            return false;
        }
        // An earlier insert's error no longer applies.
        self.clear_toast(|t| matches!(t, ToastContent::InsertFailed(_)));
        // The pages inserted show, even if the document now has an outline and the reader had
        // chosen it for another document.
        self.sidebar_tab = SidebarTab::Pages;
        self.jump_from_thumbnails(at, false, tx);
        let cols = self.thumbs_in_view.cols.max(1);
        tx.scroll_into_view_in(SCROLL, row_key(cols, at / cols));
        true
    }
}
