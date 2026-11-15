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
    /// One page at a time, the shown page being [`State::page`].
    SinglePage,
}

impl State {
    /// The reader chose view mode `mode`. Keeps the current page, and the page point at the
    /// viewport's top left (the page's top, if grey shows above it) where the scroll range
    /// allows; never touches the selection.
    /// Entering Single page, or choosing it again, applies Fit page; leaving it turns Fit page
    /// into Fit width and keeps any other zoom. Choosing Continuous while it's on does nothing.
    pub(crate) fn set_view_mode(&mut self, mode: ViewMode, tx: &mut Tx) {
        if mode == ViewMode::Continuous && self.view_mode == mode {
            return;
        }
        let Some(lay) = self.layout() else { return };
        let page = self.current_page();
        let [sx, sy] = self.scroll.get();
        let r = lay.rects[page];
        // Not above the page: a centred page has grey margin there, which the new zoom would
        // scale (and could make Continuous report the page before).
        let at = [(sx - r[0]) / self.zoom, ((sy - r[1]) / self.zoom).max(0.0)];

        self.view_mode = mode;
        self.page = page;
        match mode {
            ViewMode::SinglePage => self.set_fit(Fit::Page),
            ViewMode::Continuous if self.fit == Some(Fit::Page) => self.set_fit(Fit::Width),
            ViewMode::Continuous => {}
        }

        let Some(lay) = self.layout() else { return };
        let r = lay.rects[page];
        let max = [0, 1].map(|i| (lay.size[i] - self.viewport[i]).max(0.0));
        let [x, y] = [0, 1].map(|i| (r[i] + at[i] * self.zoom).clamp(0.0, max[i]));
        self.jump_to(x, y, tx);
    }
}
