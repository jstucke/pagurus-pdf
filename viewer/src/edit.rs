//! Changing the open document: its edit list, and the rebuild after each edit.
//!
//! The document keeps its original bytes and the edits made since it opened. After an edit,
//! `pdfcore` builds the original bytes plus one incremental update holding every edit (ADR
//! 0003), and the viewer reopens that in memory, so the pages show exactly what other viewers
//! will show. Each page has an id for the session, so a rebuild keeps what the viewer has for
//! the pages the edit left alone (their images, thumbnails, text, links and comments) and drops
//! it only for the pages it changed. While there are edits, the window title starts with `• `.
//!
//! The page actions (rotate today) act on the selected pages, or on the page the reader is on
//! when none are selected.

use pdfcore::{Document, Edit, Point};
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

impl State {
    /// Does the open document have changes that aren't saved?
    pub(crate) fn dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| !d.edits.is_empty())
    }

    /// The window's title for the open document: its name, after `• ` while it has unsaved
    /// changes.
    pub(crate) fn window_title(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        Some(format!("{}{} – Pagurus PDF", if self.dirty() { "• " } else { "" }, doc.name))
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
        let changed = pages.clone();
        self.edit(Edit::RotatePages { pages, delta_deg: rotation.degrees() }, &changed, tx);
    }

    /// Adds `edit`, which changes pages `changed`, to the document's edits and shows the
    /// result, keeping the view where it was. If the edit can't be made, the document stays as
    /// it was.
    fn edit(&mut self, edit: Edit, changed: &[usize], tx: &mut Tx) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.edits.push(edit);
        let rebuilt = pdfcore::apply_edits(&doc.base_bytes, &doc.edits)
            .and_then(|bytes| Ok((Document::open(bytes.clone()).map_err(pdfcore::EditError::Open)?.page_sizes(), bytes)));
        let (sizes, bytes) = match rebuilt {
            Ok(r) => r,
            Err(e) => {
                doc.edits.pop();
                eprintln!("{}: couldn't change the document: {e}", doc.name);
                return;
            }
        };
        // Where the page the reader is on shows, to keep it there.
        let here = self.position_on(self.page, [0.0, 0.0]);
        let Some(doc) = self.doc.as_mut() else { return };
        // The pages it changed, by id: the edits to come may move pages.
        let changed_ids: Vec<PageId> = changed.iter().filter_map(|&i| doc.pages.get(i)).map(|p| p.id).collect();
        // A new id: work the old bytes still have under way is dropped as it lands.
        let id = self.next_id;
        self.next_id += 1;
        doc.id = id;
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
                Position { page: here.page, point: Point::new(here.point.x.min(f64::from(width)), here.point.y.min(0.0)) }
            } else {
                here
            };
            self.scroll_to_position(pos, [0.0, 0.0], tx);
            // Where a thumbnail's jump landed has moved with it (see `pages`).
            if self.selected_pages.landed.is_some() {
                self.selected_pages.landed = self.here();
            }
        }
    }
}
