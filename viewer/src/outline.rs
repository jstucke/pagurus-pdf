//! The outline (see the glossary) in the sidebar: its tree, built from pdfcore's outline when a
//! document opens, with each entry open or closed as the document says; choosing an entry
//! (a click on its title, or moving the tree's cursor with the keys) jumps to its destination.
//! A run of such jumps is one place in the history (see `history`). An entry that leads to a web
//! address asks about it, as a web link does, but only on a click, Enter or Space (Ctrl+click
//! opens it at once): moving the cursor onto it with the keys does nothing.
//!
//! The sidebar shows it on its Outline tab (see `crate::sidebar`); a document that asks to open
//! with its outline shown (`/PageMode /UseOutlines`) opens the sidebar on it.
//!
//! The tree is one focus stop: it keeps the keys it uses (moving, opening and closing, typing a
//! title's first letters, Space) until Esc (which closes a comment card first) or a click on a
//! page; the rest go on to the window.

use pdfcore::{Action, Destination, OutlineEntry};
use rune::{Drag, Key, KeyEvent, Phase, Tx};
use rune_kit::{TreeKey, TreeModel};

use crate::navigation::Direction;
use crate::state::State;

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
    /// The outline again, as `entries` say now (their places moved with the pages), its entries
    /// open or closed and its cursor where they were.
    pub(crate) fn refresh_outline(&mut self, entries: Vec<OutlineEntry>) {
        let mut model = tree(entries);
        let old = &self.per_doc.outline;
        // Every entry, those under closed ones too.
        let mut todo: Vec<&str> = old.children(None).collect();
        while let Some(id) = todo.pop() {
            model.set_expanded(id, old.is_expanded(id));
            todo.extend(old.children(Some(id)));
        }
        if let Some(cursor) = old.cursor() {
            model.select(cursor);
        }
        self.per_doc.outline = model;
    }

    /// Does the open document have an outline?
    pub(crate) fn has_outline(&self) -> bool {
        self.doc.is_some() && !self.per_doc.outline.is_empty()
    }

    /// A pointer gesture on entry `id`'s row: notes a release over it, which Rune presses
    /// next (see [`State::press_outline_entry`]).
    pub(crate) fn outline_row_drag(&mut self, id: &str, d: &Drag) {
        match d.phase {
            Phase::Down => self.per_doc.outline_released = None,
            Phase::Move => {}
            Phase::Up => {
                let inside = (0.0..=d.w).contains(&d.x) && (0.0..=d.h).contains(&d.y);
                self.per_doc.outline_released = (inside && !d.cancelled()).then(|| id.to_owned());
            }
        }
    }

    /// A press on entry `id`'s row: selects it and does what it does. A web address asks,
    /// unless a pointer pressed it with Ctrl held; assistive technology's press is a plain
    /// click, whatever keys are held.
    pub(crate) fn press_outline_entry(&mut self, id: &str, tx: &mut Tx) {
        let by_pointer = self.per_doc.outline_released.take().is_some_and(|r| r == id);
        let mods = if by_pointer { tx.mods() } else { rune::Mods::default() };
        self.per_doc.outline.click(id, mods);
        self.focus_list(TREE, false, tx);
        self.choose_outline_entry(id, !mods.primary(), tx);
    }

    /// Does what entry `id` does: jumps to its destination, as part of a run of tree jumps, or
    /// asks about its web address (opens it at once if `ask` is false).
    fn choose_outline_entry(&mut self, id: &str, ask: bool, tx: &mut Tx) {
        match self.per_doc.outline.get(id).and_then(|e| e.action.clone()) {
            Some(Action::Jump(dest)) => self.tree_jump(dest, tx),
            Some(Action::Open(address)) => {
                // "Open link?" would go in the place of "Repair file?".
                let again = id.to_owned();
                let after = move |s: &mut State, tx: &mut Tx| {
                    s.commit_card_text(tx);
                    s.choose_outline_entry(&again, ask, tx);
                };
                if !self.typing_asks_to_repair(after) {
                    self.ask_or_open(address, ask);
                }
            }
            None => {}
        }
    }

    /// The tree's cursor moved onto entry `id` with the keys: jumps to its destination, if it
    /// has one. A web address doesn't open (or ask) from moving onto it.
    fn moved_onto_outline_entry(&mut self, id: &str, tx: &mut Tx) {
        if let Some(Entry { action: Some(Action::Jump(dest)), .. }) = self.per_doc.outline.get(id) {
            self.tree_jump(*dest, tx);
        }
    }

    /// Jumps to `dest` as part of a run of tree jumps.
    fn tree_jump(&mut self, dest: Destination, tx: &mut Tx) {
        self.remember_tree_jump(tx, |s, tx| s.show_destination(dest, tx));
    }

    /// Is the tree's cursor on an entry that leads to a web address?
    fn cursor_on_web_address(&self) -> bool {
        let entry = self.per_doc.outline.cursor().and_then(|id| self.per_doc.outline.get(id));
        matches!(entry, Some(Entry { action: Some(Action::Open(_)), .. }))
    }

    /// A key in the tree, which has the focus. True if the tree used it; the rest go on to the
    /// window's keys.
    pub(crate) fn outline_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let plain = e.mods == rune::Mods::default();
        if self.escape_in_list(e, tx, |_, tx| tx.blur()) {
            return true;
        }
        match e.key {
            Key::PageUp if plain => return self.outline_page(Direction::Back, tx),
            Key::PageDown if plain => return self.outline_page(Direction::Forward, tx),
            // Enter or Space on a web address asks about it, even on an entry with entries
            // under it, where the kit would open or close it.
            Key::Enter if plain && self.cursor_on_web_address() => return self.choose_cursor_entry(tx),
            Key::Text(ref t) if plain && t == " " && self.cursor_on_web_address() => {
                return self.choose_cursor_entry(tx);
            }
            _ => {}
        }
        let before = self.per_doc.outline.cursor().map(str::to_owned);
        match self.per_doc.outline.handle_key(e, |entry| &entry.title, tx) {
            TreeKey::Ignored => false,
            TreeKey::Handled => {
                let after = self.per_doc.outline.cursor().map(str::to_owned);
                if let Some(id) = after.filter(|a| before.as_ref() != Some(a)) {
                    self.moved_onto_outline_entry(&id, tx);
                }
                true
            }
            // Enter or Space on an entry without entries under it: jump there again.
            TreeKey::Open(id) => {
                self.choose_outline_entry(&id, true, tx);
                true
            }
        }
    }

    /// Enter or Space on the entry under the tree's cursor: does what it does; a web address
    /// asks.
    fn choose_cursor_entry(&mut self, tx: &mut Tx) -> bool {
        if let Some(id) = self.per_doc.outline.cursor().map(str::to_owned) {
            self.choose_outline_entry(&id, true, tx);
        }
        true
    }

    /// PageUp (back) or PageDown (forward) in the tree: moves the cursor by a screen of rows,
    /// as the kit's own tree does, and jumps there.
    fn outline_page(&mut self, direction: Direction, tx: &mut Tx) -> bool {
        let len = self.per_doc.outline.visible_len();
        if len == 0 {
            return false;
        }
        let page = self.outline_page_rows.max(1);
        let at = self.per_doc.outline.cursor().and_then(|c| self.per_doc.outline.visible_row(c));
        let row = match (at, direction) {
            (None, _) => 0,
            (Some(r), Direction::Forward) => (r + page).min(len - 1),
            (Some(r), Direction::Back) => r.saturating_sub(page),
        };
        let Some(id) = self.per_doc.outline.visible_id(row).map(str::to_owned) else { return false };
        if at != Some(row) {
            self.per_doc.outline.select(&id);
            tx.scroll_into_view_in(TREE, id.clone());
            self.moved_onto_outline_entry(&id, tx);
        }
        true
    }
}
