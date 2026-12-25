//! The sidebar (see the glossary): whether it shows, which of its tabs, Pages, Outline, Comments,
//! Files or Signatures, and its width.
//!
//! It shows while it's open and a document is; its open state and the tab the reader chose stay
//! as another document opens. Every tab is always in the switcher; one that can't show is grayed
//! out, saying why (`State::sidebar_tab_blocked`), and the reader's choice comes back with the
//! next document where it can. Outline shows only for a document with an outline: without one
//! the sidebar shows Pages (Files without pages). A document that asks to open with its outline shown
//! (`/PageMode /UseOutlines`) opens the sidebar on Outline. Pages and Comments show wherever
//! pages do: without them (the form view, a dynamic form that isn't supported) the sidebar shows
//! Outline for Pages if there is one, else Files. Files always shows with a document; one that
//! asks to open with its attached files shown (`/PageMode /UseAttachments`) opens the sidebar on
//! Files. Signatures always shows with a document, too.
//!
//! Its width is the reader's, set by dragging the sidebar's edge, kept across documents. In a
//! narrow window it shows at most half the window, without changing the reader's width, so it
//! widens again with the window. The logic is after rune-kit's split view grip (`PaneState`),
//! without its collapsing and peeking.
//!
//! What its lists (the outline's tree too) have in common is here as well: moving the selection
//! ([`list_move`]), Esc ([`State::escape_in_list`]), and taking the keys from the comment card's
//! field ([`State::focus_list`], [`State::sidebar_pressed`], [`State::list_key`]).

use rune::{Key, KeyEvent, Mods, Tx};

use crate::state::State;

/// Why Outline is grayed out without an outline.
const NO_OUTLINE: &str = "This document has no outline";
/// Why a tab that needs pages is grayed out in the form view.
const FORM_FILLED_IN: &str = "Not available: this form is shown for filling in";
/// Why it is for a dynamic form that isn't supported.
const FORM_NOT_SHOWN: &str = "Not available: this form can't be shown";

/// The narrowest and widest the reader can make the sidebar, in points.
pub(crate) const MIN_W: f32 = 160.0;
pub(crate) const MAX_W: f32 = 640.0;
/// Its width to start with.
const START_W: f32 = 240.0;
/// Points one increment from assistive technology widens it by.
pub(crate) const STEP: f32 = 8.0;

/// Where Up, Down, Home or End moves the selection of a sidebar list of `len` rows from row `at`:
/// a row on, the first or the last, stopping at the ends; from nothing, Down and Up go to the
/// first. `Some(None)` for one of them in an empty list; None for any other key.
pub(crate) fn list_move(key: &Key, at: Option<usize>, len: usize) -> Option<Option<usize>> {
    let last = len.checked_sub(1);
    Some(match (key, at, last) {
        (Key::Up | Key::Down | Key::Home | Key::End, _, None) => None,
        (Key::Down, None, _) | (Key::Home, ..) => Some(0),
        (Key::Down, Some(at), Some(last)) => Some((at + 1).min(last)),
        (Key::Up, at, _) => Some(at.unwrap_or(0).saturating_sub(1)),
        (Key::End, _, Some(last)) => Some(last),
        _ => return None,
    })
}

impl State {
    /// Gives the sidebar's list keyed `list` the keys, with the focus ring if `ring`; the comment
    /// card's field gives them up (see [`State::leave_card_field`]).
    pub(crate) fn focus_list(&mut self, list: &'static str, ring: bool, tx: &mut Tx) {
        self.leave_card_field(tx);
        tx.focus(list, ring);
    }

    /// A press in the sidebar, before what it does there: the comment card's field gives up the
    /// keys (see [`State::leave_card_field`]) if the card's comment is out of view, and the field
    /// with it; else Rune sees to it. The focus doesn't tell that the reader turned to the
    /// sidebar: as the field goes out of view, Rune moves it here by itself.
    pub(crate) fn sidebar_pressed(&mut self, tx: &mut Tx) {
        if self.card_out_of_view() {
            self.leave_card_field(tx);
        }
    }

    /// Key `e` in one of the sidebar's lists, which has the keys and handles them with `key`: one
    /// the list uses counts as a press there (see [`State::sidebar_pressed`]). Not Esc, which is
    /// for the card first, nor one that has "Repair file?" ask, whose answer sees to the typing.
    pub(crate) fn list_key(
        &mut self,
        e: &KeyEvent,
        tx: &mut Tx,
        key: fn(&mut State, &KeyEvent, &mut Tx) -> bool,
    ) -> bool {
        // As the key found it: it may bring the card back into view.
        let out_of_view = self.card_out_of_view();
        let used = key(self, e, tx);
        if used && out_of_view && e.key != Key::Escape && !self.repair_prompt_shows() {
            self.leave_card_field(tx);
        }
        used
    }

    /// Is a comment card open whose comment is out of view?
    fn card_out_of_view(&self) -> bool {
        self.per_doc.card.is_some() && !self.card_shows()
    }

    /// Esc in one of the sidebar's lists, which has the keys: closes the comment card (its typing
    /// first, there while its comment is out of view), as the window's Esc does, else does what
    /// `leave` does. A held one's repeats do nothing, so that it doesn't leave the list after
    /// closing the card. True if `e` is a plain Esc.
    pub(crate) fn escape_in_list(
        &mut self,
        e: &KeyEvent,
        tx: &mut Tx,
        leave: impl FnOnce(&mut State, &mut Tx),
    ) -> bool {
        if e.key != Key::Escape || e.mods != Mods::default() {
            return false;
        }
        if tx.key_repeat() {
            return true;
        }
        if self.per_doc.card.is_some() {
            self.escape_card()
        } else {
            leave(self, tx)
        }
        true
    }
}

/// What the sidebar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SidebarTab {
    /// The pages' thumbnails (see `crate::pages`).
    #[default]
    Pages,
    /// The outline's tree (see `crate::outline`).
    Outline,
    /// The comment list (see `crate::comment_list`).
    Comments,
    /// The attached files (see `crate::attached_files`).
    Files,
    /// The signatures and document timestamps (see `crate::signature_list`).
    Signatures,
}

impl State {
    /// Is the sidebar showing: open, with a document?
    pub(crate) fn sidebar_shown(&self) -> bool {
        self.sidebar_open && self.doc.is_some()
    }

    /// The tab the sidebar shows: the reader's, where it can show (see
    /// [`State::sidebar_tab_blocked`]). Where it can't: for Pages, the outline if there is one;
    /// else Pages, else Files.
    pub(crate) fn sidebar_tab(&self) -> SidebarTab {
        let shows = |tab| self.sidebar_tab_blocked(tab).is_none();
        match self.sidebar_tab {
            tab if shows(tab) => tab,
            SidebarTab::Pages if shows(SidebarTab::Outline) => SidebarTab::Outline,
            _ if shows(SidebarTab::Pages) => SidebarTab::Pages,
            _ => SidebarTab::Files,
        }
    }

    /// The sidebar button and F9: shows or hides the sidebar, if a document is open. Shown on
    /// the Comments tab, the comment list follows the open card (see `comment_list`).
    pub(crate) fn toggle_sidebar(&mut self, tx: &mut Tx) {
        if self.doc.is_some() {
            self.sidebar_open = !self.sidebar_open;
            self.clear_sidebar_transient();
            self.list_follows_card(tx);
        }
    }

    /// Why `tab` can't show: Pages and Comments without pages, Outline without an outline. The
    /// switcher grays it out with this as its tooltip. None without a document (no sidebar).
    pub(crate) fn sidebar_tab_blocked(&self, tab: SidebarTab) -> Option<&'static str> {
        let doc = self.doc.as_ref()?;
        match tab {
            SidebarTab::Pages | SidebarTab::Comments if doc.form().is_some() => Some(FORM_FILLED_IN),
            SidebarTab::Pages | SidebarTab::Comments if self.no_pages() => Some(FORM_NOT_SHOWN),
            SidebarTab::Outline if !self.has_outline() => Some(NO_OUTLINE),
            _ => None,
        }
    }

    /// The reader chose `tab` in the switcher, if it can show. On Comments, the comment list
    /// follows the open card (see `comment_list`).
    pub(crate) fn choose_sidebar_tab(&mut self, tab: SidebarTab, tx: &mut Tx) {
        if self.sidebar_tab_blocked(tab).is_none() {
            self.sidebar_tab = tab;
            self.clear_sidebar_transient();
            self.list_follows_card(tx);
        }
    }
}

pub(crate) struct SidebarWidth {
    /// The reader's width, within `MIN_W..=MAX_W`.
    width: f32,
    /// A drag on the sidebar's edge under way.
    drag: Option<EdgeDrag>,
}

/// Where a drag on the sidebar's edge started.
#[derive(Clone, Copy)]
struct EdgeDrag {
    /// The reader's width before it, which Esc puts back.
    before: f32,
    /// The width that showed, which it moves from, so the edge follows the pointer.
    shown: f32,
    /// Half the window: the most the sidebar can show.
    most: f32,
}

impl Default for SidebarWidth {
    fn default() -> Self {
        SidebarWidth { width: START_W, drag: None }
    }
}

impl SidebarWidth {
    /// The width the sidebar shows at in a window `window_w` points wide: the reader's, but at
    /// most half the window, even below `MIN_W`.
    pub(crate) fn shown(&self, window_w: f32) -> f32 {
        self.width.min(window_w / 2.0)
    }

    /// A press on the sidebar's edge in a window `window_w` points wide.
    pub(crate) fn press(&mut self, window_w: f32) {
        self.drag = Some(EdgeDrag { before: self.width, shown: self.shown(window_w), most: window_w / 2.0 });
    }

    /// The drag on the sidebar's edge moved `dx` points right of where it started.
    pub(crate) fn drag(&mut self, dx: f32) {
        if let Some(d) = self.drag {
            self.resize(d.before, d.shown + dx, d.most);
        }
    }

    /// The drag on the sidebar's edge ended; a canceled one (Esc, say) puts the width back.
    /// A drag whose release never comes (the sidebar hidden mid-drag) does nothing more: only
    /// its own moves read it, and the next press starts afresh.
    pub(crate) fn release(&mut self, canceled: bool) {
        if let Some(d) = self.drag.take()
            && canceled
        {
            self.width = d.before;
        }
    }

    /// `steps` increments from assistive technology (negative ones narrow it), in a window
    /// `window_w` points wide.
    pub(crate) fn step(&mut self, steps: i32, window_w: f32) {
        self.resize(self.width, self.shown(window_w) + steps as f32 * STEP, window_w / 2.0);
    }

    /// Makes the reader's width `to`, rounded and within `MIN_W..=MAX_W`, if that shows in full.
    /// Where half the window, `most`, stops it, the width is the one `before`, or half the
    /// window if that's wider: a width the reader never saw doesn't show once the window
    /// widens.
    fn resize(&mut self, before: f32, to: f32, most: f32) {
        if !to.is_finite() {
            return;
        }
        let to = to.round().clamp(MIN_W, MAX_W);
        self.width = if to < most { to } else { before.max(most.round()).clamp(MIN_W, MAX_W) };
    }
}
