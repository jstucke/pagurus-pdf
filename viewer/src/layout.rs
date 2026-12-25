//! Page geometry, per view mode: where every page sits in the scrolling document, how far it
//! scrolls, which pages show, which page and page point lie under a point of the document, and
//! the current page.

use std::ops::RangeInclusive;
use std::rc::Rc;

use pdfcore::Point;

use crate::state::{Doc, State};
use crate::view_mode::ViewMode;

/// Space around the pages and between them, in points.
pub(crate) const PAD: f32 = 20.0;
pub(crate) const GAP: f32 = 14.0;

pub(crate) struct Layout {
    /// Each page's [x, y, w, h] in the doc element. In Single page, every page's is where it
    /// would sit if it were the one shown, in a doc element sized for the shown page.
    pub(crate) rects: Vec<[f32; 4]>,
    /// The pages the doc element holds: all of them, or in Single page the shown one.
    pub(crate) shown: RangeInclusive<usize>,
    pub(crate) size: [f32; 2],
}

impl Layout {
    /// The furthest a viewport of size `viewport` scrolls over this layout, right and down.
    pub(crate) fn max_scroll(&self, viewport: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (self.size[i] - viewport[i]).max(0.0))
    }

    /// Doc point `at` in page `page`'s own points, at `zoom`.
    pub(crate) fn page_point(&self, page: usize, at: [f32; 2], zoom: f32) -> Point {
        let r = self.rects[page];
        Point::new(((at[0] - r[0]) / zoom) as f64, ((at[1] - r[1]) / zoom) as f64)
    }
}

/// Where every page sits at `zoom` in a viewport of size `viewport`, in view mode `view_mode`.
/// Continuous: centered, one under the other. Single page (showing page `page`): that page alone,
/// centered in a doc element at least the viewport's size, with PAD around it where it's larger.
pub(crate) fn layout(doc: &Doc, zoom: f32, viewport: [f32; 2], view_mode: ViewMode, page: usize) -> Layout {
    match view_mode {
        ViewMode::Continuous => {
            let width = (doc.max_w * zoom + 2.0 * PAD).max(viewport[0]);
            let mut y = PAD;
            let rects = doc
                .pages
                .iter()
                .map(|p| {
                    let (w, h) = (p.size[0] * zoom, p.size[1] * zoom);
                    let r = [((width - w) / 2.0).round(), y.round(), w.round(), h.round()];
                    y += h + GAP;
                    r
                })
                .collect();
            Layout { rects, shown: 0..=doc.pages.len() - 1, size: [width, y - GAP + PAD] }
        }
        ViewMode::SinglePage => {
            let page = page.min(doc.pages.len() - 1);
            let shown = doc.pages[page].size;
            let size = [0, 1].map(|i| (shown[i] * zoom + 2.0 * PAD).max(viewport[i]));
            let rects = doc
                .pages
                .iter()
                .map(|p| {
                    let (w, h) = (p.size[0] * zoom, p.size[1] * zoom);
                    [((size[0] - w) / 2.0).round(), ((size[1] - h) / 2.0).round(), w.round(), h.round()]
                })
                .collect();
            Layout { rects, shown: page..=page, size }
        }
    }
}

/// What a layout depends on, floats as bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct LayoutKey {
    doc: u64,
    zoom: u32,
    viewport_w: u32,
    /// Single page: the shown page and the viewport height.
    single: Option<(usize, u32)>,
}

impl State {
    pub(crate) fn layout(&self) -> Option<Rc<Layout>> {
        let doc = self.doc.as_ref()?;
        let single = (self.view_mode == ViewMode::SinglePage).then(|| (self.per_doc.page, self.viewport[1].to_bits()));
        let key = LayoutKey { doc: doc.id, zoom: self.zoom.to_bits(), viewport_w: self.viewport[0].to_bits(), single };
        let mut cache = self.layout_cache.borrow_mut();
        match &*cache {
            Some((k, lay)) if *k == key => Some(lay.clone()),
            _ => {
                let lay = Rc::new(layout(doc, self.zoom, self.viewport, self.view_mode, self.per_doc.page));
                *cache = Some((key, lay.clone()));
                Some(lay)
            }
        }
    }

    /// The furthest the viewport scrolls, right and down: [0, 0] without a document.
    pub(crate) fn max_scroll(&self) -> [f32; 2] {
        self.layout().map_or([0.0, 0.0], |lay| lay.max_scroll(self.viewport))
    }

    /// The shown page nearest to doc point (x, y), and that point in the page's own points.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let lay = self.layout()?;
        let i =
            lay.shown.clone().find(|&i| y < lay.rects[i][1] + lay.rects[i][3] + GAP / 2.0).unwrap_or(*lay.shown.end());
        Some((i, lay.page_point(i, [x, y], self.zoom)))
    }

    /// The shown page under doc point (x, y), if it's on one, and that point in the page's own
    /// points.
    pub(crate) fn page_under(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let lay = self.layout()?;
        let on = |[px, py, w, h]: [f32; 4]| (px..=px + w).contains(&x) && (py..=py + h).contains(&y);
        let page = lay.shown.clone().find(|&i| on(lay.rects[i]))?;
        Some((page, lay.page_point(page, [x, y], self.zoom)))
    }

    /// Shown pages that show in the viewport (first, last).
    pub(crate) fn visible(&self) -> Option<(usize, usize)> {
        let lay = self.layout()?;
        let [_, sy] = self.scroll.get();
        let vh = self.viewport[1].max(1.0);
        let first = lay.shown.clone().find(|&i| lay.rects[i][1] + lay.rects[i][3] >= sy).unwrap_or(*lay.shown.start());
        let last = lay.shown.clone().rev().find(|&i| lay.rects[i][1] <= sy + vh).unwrap_or(first).max(first);
        Some((first, last))
    }

    /// The page the reader is on: in Single page the shown one, in Continuous the one under the
    /// upper third of the viewport; without pages (`State::no_pages`), the one it was on.
    pub(crate) fn current_page(&self) -> usize {
        if self.view_mode == ViewMode::SinglePage || self.no_pages() {
            return self.per_doc.page;
        }
        let Some(lay) = self.layout() else { return 0 };
        let line = self.scroll.get()[1] + self.viewport[1] / 3.0;
        lay.rects.iter().position(|r| r[1] + r[3] + GAP > line).unwrap_or(lay.rects.len().saturating_sub(1))
    }
}
