//! View modes (see the glossary): Continuous and Single page, and switching between them.

use rune::Tx;

use crate::navigation::Fit;
use crate::state::State;

/// How the pages are laid out and scrolled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ViewMode {
    /// All pages one below the other, scrolling smoothly through them.
    #[default]
    Continuous,
    /// One page at a time, the shown page being [`crate::state::PerDoc::page`].
    SinglePage,
}

impl ViewMode {
    /// The automatic zoom that opening a file, or choosing this view mode, applies.
    pub(crate) fn fit(self) -> Fit {
        match self {
            ViewMode::Continuous => Fit::Width,
            ViewMode::SinglePage => Fit::Page,
        }
    }
}

impl State {
    /// The reader chose view mode `view_mode`. Keeps the current page, and the page point at the
    /// viewport's top left (the page's top, if gray shows above it) where the scroll range
    /// allows; never touches the selection.
    /// Entering Single page, or choosing it again, applies Fit page; leaving it turns Fit page
    /// into Fit width and keeps any other zoom. Choosing Continuous while it's on does nothing.
    /// A change of view mode closes the comment card.
    pub(crate) fn set_view_mode(&mut self, view_mode: ViewMode, tx: &mut Tx) {
        if view_mode == ViewMode::Continuous && self.view_mode == view_mode {
            return;
        }
        let page = self.current_page();
        let Some(mut top) = self.position_on(page, [0.0, 0.0]) else { return };
        // Not above the page: a centered page has gray margin there, which the new zoom would
        // scale (and could make Continuous report the page before).
        top.point.y = top.point.y.max(0.0);

        if view_mode != self.view_mode {
            self.commit_and_close_card(tx);
        }
        self.view_mode = view_mode;
        self.per_doc.page = page;
        if view_mode == ViewMode::SinglePage || self.fit == Some(Fit::Page) {
            self.set_fit(view_mode.fit());
        }
        self.scroll_to_position(top, [0.0, 0.0], tx);
    }
}
