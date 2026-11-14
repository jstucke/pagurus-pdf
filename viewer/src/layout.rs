//! Page geometry: where every page sits in the scrolling document, which pages show, and which
//! page and page point lie under a point of the document.

use std::rc::Rc;

use pdfcore::Point;

use crate::state::{Doc, State};

/// Space around the pages and between them, in points.
pub(crate) const PAD: f32 = 20.0;
pub(crate) const GAP: f32 = 14.0;

pub(crate) struct Layout {
    /// Each page's [x, y, w, h] in the doc element.
    pub(crate) rects: Vec<[f32; 4]>,
    pub(crate) size: [f32; 2],
}

/// Where every page sits at `zoom` in a viewport `viewport_w` wide: centred, one under the other.
pub(crate) fn layout(doc: &Doc, zoom: f32, viewport_w: f32) -> Layout {
    let width = (doc.max_w * zoom + 2.0 * PAD).max(viewport_w);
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
    Layout { rects, size: [width, y - GAP + PAD] }
}

/// What a layout depends on: document id, zoom and viewport width (as bits).
pub(crate) type LayoutKey = (u64, u32, u32);

impl State {
    pub(crate) fn layout(&self) -> Option<Rc<Layout>> {
        let doc = self.doc.as_ref()?;
        let key = (doc.id, self.zoom.to_bits(), self.viewport[0].to_bits());
        let mut cache = self.layout_cache.borrow_mut();
        match &*cache {
            Some((k, lay)) if *k == key => Some(lay.clone()),
            _ => {
                let lay = Rc::new(layout(doc, self.zoom, self.viewport[0]));
                *cache = Some((key, lay.clone()));
                Some(lay)
            }
        }
    }

    /// The page nearest to doc point (x, y), and that point in the page's own points.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let lay = self.layout()?;
        let i = lay.rects.iter().position(|r| y < r[1] + r[3] + GAP / 2.0).unwrap_or(lay.rects.len() - 1);
        let r = lay.rects[i];
        Some((i, Point::new(((x - r[0]) / self.zoom) as f64, ((y - r[1]) / self.zoom) as f64)))
    }

    /// Pages that show in the viewport (first, last).
    pub(crate) fn visible(&self) -> Option<(usize, usize)> {
        let lay = self.layout()?;
        let [_, sy] = self.scroll.get();
        let vh = self.viewport[1].max(1.0);
        let first = lay.rects.iter().position(|r| r[1] + r[3] >= sy).unwrap_or(0);
        let last = lay.rects.iter().rposition(|r| r[1] <= sy + vh).unwrap_or(first).max(first);
        Some((first, last))
    }

    /// The page the reader is on: the one under the upper third of the viewport.
    pub(crate) fn current_page(&self) -> usize {
        let Some(lay) = self.layout() else { return 0 };
        let line = self.scroll.get()[1] + self.viewport[1] / 3.0;
        lay.rects.iter().position(|r| r[1] + r[3] + GAP > line).unwrap_or(lay.rects.len().saturating_sub(1))
    }
}
