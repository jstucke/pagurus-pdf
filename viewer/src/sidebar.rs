//! The sidebar (see the glossary): whether it shows, which of its tabs, Pages, Outline or Files,
//! and its width.
//!
//! It shows while it's open and a document is; its open state and the tab the reader chose stay
//! as another document opens. The Outline tab shows only for a document with an outline: without
//! one the sidebar shows Pages, and the reader's choice comes back with the next document that
//! has one. A document that asks to open with its outline shown (`/PageMode /UseOutlines`) opens
//! the sidebar on Outline. Files is always there with a document; one that asks to open with its
//! attached files shown (`/PageMode /UseAttachments`) opens the sidebar on Files.
//!
//! Its width is the reader's, set by dragging the sidebar's edge, kept across documents. In a
//! narrow window it shows at most half the window, without changing the reader's width, so it
//! widens again with the window. The logic is after rune-kit's split view grip (`PaneState`),
//! without its collapsing and peeking.

use crate::state::State;

/// The narrowest and widest the reader can make the sidebar, in points.
pub(crate) const MIN_W: f32 = 160.0;
pub(crate) const MAX_W: f32 = 640.0;
/// Its width to start with.
const START_W: f32 = 240.0;
/// Points one increment from assistive technology widens it by.
pub(crate) const STEP: f32 = 8.0;

/// What the sidebar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SidebarTab {
    /// The pages' thumbnails (see `crate::pages`).
    #[default]
    Pages,
    /// The outline's tree (see `crate::outline`).
    Outline,
    /// The attached files (see `crate::attached_files`).
    Files,
}

impl State {
    /// Is the sidebar showing: open, with a document?
    pub(crate) fn sidebar_shown(&self) -> bool {
        self.sidebar_open && self.doc.is_some()
    }

    /// The tab the sidebar shows: the reader's, but Pages where they chose Outline for a
    /// document without an outline.
    pub(crate) fn sidebar_tab(&self) -> SidebarTab {
        // The form view has no pages to show.
        let pages = if self.form_view() { SidebarTab::Files } else { SidebarTab::Pages };
        match self.sidebar_tab {
            SidebarTab::Pages if self.form_view() && self.has_outline() => SidebarTab::Outline,
            SidebarTab::Pages => pages,
            SidebarTab::Outline if !self.has_outline() => pages,
            tab => tab,
        }
    }

    /// The sidebar button and F9: shows or hides the sidebar, if a document is open.
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.doc.is_some() {
            self.sidebar_open = !self.sidebar_open;
            self.clear_sidebar_transient();
        }
    }

    /// The reader chose `tab` in the switcher (Outline only with an outline to show).
    pub(crate) fn choose_sidebar_tab(&mut self, tab: SidebarTab) {
        let shown = match tab {
            SidebarTab::Outline => self.has_outline(),
            SidebarTab::Pages => !self.form_view(),
            SidebarTab::Files => true,
        };
        if shown {
            self.sidebar_tab = tab;
            self.clear_sidebar_transient();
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
