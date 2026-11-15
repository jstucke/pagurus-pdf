//! Positions: a page and a point on it, in the page's own points (y down, as the text layer
//! has them). Reading the position under a point of the viewport, and scrolling so a position
//! lands at one, in either view mode. Zoom, view-mode switches, jumps and the history build on
//! these.

use std::rc::Rc;

use pdfcore::Point;
use rune::Tx;

use crate::layout::{Layout, layout};
use crate::state::State;
use crate::view_mode::ViewMode;

/// A place in the document: page `page`, at `point` in its own points. The point can lie off
/// the page, in the grey around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Position {
    pub(crate) page: usize,
    pub(crate) point: Point,
}

impl State {
    /// The position under viewport point `at`, on the shown page nearest to it. None without a
    /// document.
    pub(crate) fn position_at(&self, at: [f32; 2]) -> Option<Position> {
        let [sx, sy] = self.scroll.get();
        let (page, point) = self.hit(sx + at[0], sy + at[1])?;
        Some(Position { page, point })
    }

    /// The position of viewport point `at` on page `page`, even where another page is nearer
    /// (in Single page, `page` must be the shown one). None without a document.
    pub(crate) fn position_on(&self, page: usize, at: [f32; 2]) -> Option<Position> {
        debug_assert!(self.view_mode == ViewMode::Continuous || page == self.page, "page {page} isn't shown");
        let lay = self.layout()?;
        let page = page.min(lay.rects.len() - 1);
        let [sx, sy] = self.scroll.get();
        Some(Position { page, point: lay.page_point(page, [sx + at[0], sy + at[1]], self.zoom) })
    }

    /// Scroll so that `pos` lands at viewport point `at`, as far as the scroll range allows.
    /// In Single page, turn to its page first. Instant.
    pub(crate) fn scroll_to_position(&mut self, pos: Position, at: [f32; 2], tx: &mut Tx) {
        if self.view_mode == ViewMode::SinglePage {
            // First, so the offset comes from the (cached) layout that shows it.
            self.page = pos.page.min(self.page_count().saturating_sub(1));
        }
        let Some([x, y]) = self.scroll_for(pos, at) else { return };
        self.jump_to(x, y, tx);
    }

    /// The scroll offset that puts `pos` at viewport point `at`, clamped to the scroll range.
    /// In Single page, the offset with `pos.page` shown. None without a document.
    pub(crate) fn scroll_for(&self, pos: Position, at: [f32; 2]) -> Option<[f32; 2]> {
        let lay = self.layout_showing(pos.page)?;
        let r = lay.rects[pos.page.min(lay.rects.len() - 1)];
        let (p, max) = ([pos.point.x as f32, pos.point.y as f32], lay.max_scroll(self.viewport));
        Some([0, 1].map(|i| (r[i] + p[i] * self.zoom - at[i]).clamp(0.0, max[i])))
    }

    /// Where `pos` shows in the viewport at the current scroll offset; in Single page, as if its
    /// page were the one shown. None without a document.
    pub(crate) fn viewport_point(&self, pos: Position) -> Option<[f32; 2]> {
        let lay = self.layout_showing(pos.page)?;
        let r = lay.rects[pos.page.min(lay.rects.len() - 1)];
        let (p, scroll) = ([pos.point.x as f32, pos.point.y as f32], self.scroll.get());
        Some([0, 1].map(|i| r[i] + p[i] * self.zoom - scroll[i]))
    }

    /// The layout with page `page` shown: today's in Continuous, or in Single page if `page` is
    /// the shown one; otherwise Single page's with `page` shown instead.
    fn layout_showing(&self, page: usize) -> Option<Rc<Layout>> {
        let doc = self.doc.as_ref()?;
        if self.view_mode == ViewMode::Continuous || page == self.page {
            return self.layout();
        }
        Some(Rc::new(layout(doc, self.zoom, self.viewport, self.view_mode, page)))
    }
}
