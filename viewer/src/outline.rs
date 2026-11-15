//! The outline (see the glossary) in the sidebar: its tree, built from pdfcore's outline when a
//! document opens, with each entry open or closed as the document says; choosing an entry
//! (a click on its title, or moving the tree's cursor with the keys) jumps to its destination.
//! A run of such jumps is one place in the history (see `history`).
//!
//! The sidebar shows only while it's open and the document has an outline. Its open state
//! stays as another document opens; a document that asks to open with its outline shown
//! (`/PageMode /UseOutlines`) opens it.
//!
//! The tree is one focus stop: it keeps the keys it uses (moving, opening and closing, typing a
//! title's first letters, Space) until Esc or a click on a page; the rest go on to the window.

use pdfcore::{Action, OutlineEntry};
use rune::{Key, KeyEvent, Tx};
use rune_kit::{TreeKey, TreeModel};

use crate::navigation::Direction;
use crate::state::State;

/// The sidebar's width, in points.
pub(crate) const SIDEBAR_W: f32 = 240.0;

/// The tree's key: its element's, and the scroll area its rows are brought into view in.
pub(crate) const TREE: &str = "outline";

/// An outline entry as the tree holds it (see the glossary).
pub(crate) struct Entry {
    pub(crate) title: String,
    /// What choosing it does; None for an entry that leads nowhere.
    pub(crate) action: Option<Action>,
}

/// The tree of `entries`, each open or closed as the document says. An entry's id is its path:
/// "0", "0.1", ...
pub(crate) fn tree(entries: Vec<OutlineEntry>) -> TreeModel<Entry> {
    let mut model = TreeModel::new().key(TREE);
    add(&mut model, None, entries);
    model
}

fn add(model: &mut TreeModel<Entry>, parent: Option<&str>, entries: Vec<OutlineEntry>) {
    for (k, e) in entries.into_iter().enumerate() {
        let id = parent.map_or_else(|| k.to_string(), |p| format!("{p}.{k}"));
        model.insert(parent, id.clone(), Entry { title: e.title, action: e.action });
        if !e.children.is_empty() {
            add(model, Some(&id), e.children);
            model.set_expanded(&id, e.open);
        }
    }
}

impl State {
    /// Does the open document have an outline?
    pub(crate) fn has_outline(&self) -> bool {
        self.doc.is_some() && !self.outline.is_empty()
    }

    /// Is the sidebar showing: open, with an outline to show?
    pub(crate) fn sidebar_shown(&self) -> bool {
        self.sidebar_open && self.has_outline()
    }

    /// The sidebar button and F9: shows or hides the sidebar, if there's an outline to show.
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.has_outline() {
            self.sidebar_open = !self.sidebar_open;
        }
    }

    /// A click on entry `id`'s title: selects it and jumps to its destination.
    pub(crate) fn click_outline_entry(&mut self, id: &str, tx: &mut Tx) {
        self.outline.click(id, tx.mods());
        self.choose_outline_entry(id, tx);
    }

    /// Jumps to entry `id`'s destination, if it has one, as part of a run of tree jumps.
    fn choose_outline_entry(&mut self, id: &str, tx: &mut Tx) {
        if let Some(Entry { action: Some(Action::Jump(dest)), .. }) = self.outline.get(id) {
            let dest = *dest;
            self.remember_tree_jump(tx, |s, tx| s.show_destination(dest, tx));
        }
    }

    /// A key in the tree, which has the focus. True if the tree used it; the rest go on to the
    /// window's keys.
    pub(crate) fn outline_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let plain = e.mods == rune::Mods::default();
        match e.key {
            // Back to the document.
            Key::Escape if plain => {
                tx.blur();
                return true;
            }
            Key::PageUp if plain => return self.outline_page(Direction::Back, tx),
            Key::PageDown if plain => return self.outline_page(Direction::Forward, tx),
            _ => {}
        }
        let before = self.outline.cursor().map(str::to_owned);
        match self.outline.handle_key(e, |entry| &entry.title, tx) {
            TreeKey::Ignored => false,
            TreeKey::Handled => {
                let after = self.outline.cursor().map(str::to_owned);
                if let Some(id) = after.filter(|a| before.as_ref() != Some(a)) {
                    self.choose_outline_entry(&id, tx);
                }
                true
            }
            // Enter or Space on an entry without entries under it: jump there again.
            TreeKey::Open(id) => {
                self.choose_outline_entry(&id, tx);
                true
            }
        }
    }

    /// PageUp (back) or PageDown (forward) in the tree: moves the cursor by a screen of rows,
    /// as the kit's own tree does, and jumps there.
    fn outline_page(&mut self, direction: Direction, tx: &mut Tx) -> bool {
        let len = self.outline.visible_len();
        if len == 0 {
            return false;
        }
        let page = self.outline_page_rows.max(1);
        let at = self.outline.cursor().and_then(|c| self.outline.visible_row(c));
        let row = match (at, direction) {
            (None, _) => 0,
            (Some(r), Direction::Forward) => (r + page).min(len - 1),
            (Some(r), Direction::Back) => r.saturating_sub(page),
        };
        let Some(id) = self.outline.visible_id(row).map(str::to_owned) else { return false };
        if at != Some(row) {
            self.outline.select(&id);
            tx.scroll_into_view_in(TREE, id.clone());
            self.choose_outline_entry(&id, tx);
        }
        true
    }
}
