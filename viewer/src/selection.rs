//! Text selection: carets, the select drag (with double and triple click), select all and copy,
//! and the Select tool's cursor.
//!
//! A drag selects in reading order, across columns and pages, and scrolls on past the viewport's
//! edge. A double-click selects a word, a triple-click a line; Shift+click moves the selection's
//! focus, Ctrl+A selects everything and Esc clears the selection. A copy has a line break between
//! lines and a blank line between blocks and between pages.

use std::time::Duration;

use pdfcore::Point;
use rune::{Cursor, Drag, Phase, Tx};

use crate::state::State;

/// A caret position: before glyph `idx` of page `page`'s text layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Caret {
    pub(crate) page: usize,
    pub(crate) idx: usize,
}

/// The text a reader has marked, from `anchor` (where it started) to `focus` (where it ends);
/// it can span pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) anchor: Caret,
    pub(crate) focus: Caret,
}

impl Selection {
    pub(crate) fn ordered(&self) -> (Caret, Caret) {
        (self.anchor.min(self.focus), self.anchor.max(self.focus))
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

/// The part of page `page`'s glyphs a selection from `a` to `b` covers.
pub(crate) fn page_range(page: usize, a: Caret, b: Caret, len: usize) -> std::ops::Range<usize> {
    let start = if page == a.page { a.idx.min(len) } else { 0 };
    let end = if page == b.page { b.idx.min(len) } else { len };
    start..end.max(start)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum DragMode {
    #[default]
    None,
    /// A drag from a single click: the selection follows the pointer glyph by glyph.
    Chars,
    /// After a double or triple click: the word or line stays selected.
    Fixed,
}

impl State {
    pub(crate) fn caret(&self, page: usize, p: Point) -> Option<Caret> {
        Some(Caret { page, idx: self.page_text(page)?.caret_at(p) })
    }

    pub(crate) fn on_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        if d.phase != Phase::Up && self.per_doc.drag != DragMode::Fixed {
            self.scroll_towards(d.x, d.y, tx);
        }
        let Some((page, p)) = self.hit(d.x, d.y) else { return };
        match d.phase {
            Phase::Down => {
                let Some(caret) = self.caret(page, p) else {
                    self.per_doc.sel = None;
                    self.per_doc.drag = DragMode::Chars;
                    return;
                };
                if d.clicks >= 2
                    && let Some((text, glyph)) = self.page_text(page).and_then(|t| t.glyph_at(p).map(|g| (t, g)))
                {
                    let r = if d.clicks == 2 { text.word_at(glyph) } else { text.line_at(glyph) };
                    self.per_doc.sel =
                        Some(Selection { anchor: Caret { page, idx: r.start }, focus: Caret { page, idx: r.end } });
                    self.per_doc.drag = DragMode::Fixed;
                    return;
                }
                self.per_doc.sel = match self.per_doc.sel {
                    Some(sel) if tx.mods().shift => Some(Selection { anchor: sel.anchor, focus: caret }),
                    _ => Some(Selection { anchor: caret, focus: caret }),
                };
                self.per_doc.drag = DragMode::Chars;
            }
            Phase::Move => {
                if self.per_doc.drag == DragMode::Chars
                    && let Some(caret) = self.caret(page, p)
                {
                    match &mut self.per_doc.sel {
                        Some(sel) => sel.focus = caret,
                        None => self.per_doc.sel = Some(Selection { anchor: caret, focus: caret }),
                    }
                }
            }
            Phase::Up => {
                if self.per_doc.sel.is_some_and(|s| s.is_empty()) {
                    self.per_doc.sel = None;
                }
                self.per_doc.drag = DragMode::None;
            }
        }
    }

    /// During a drag to doc point (x, y): if that's past the viewport's edge, scrolls towards
    /// it, faster the further out it is, and has the drag come again to go on.
    pub(crate) fn scroll_towards(&self, x: f32, y: f32, tx: &mut Tx) {
        let [sx, sy] = self.scroll.get();
        let [vw, vh] = self.viewport;
        let (px, py) = (x - sx, y - sy);
        let edge = |v: f32, size: f32| {
            if v < 0.0 {
                v
            } else if v > size {
                v - size
            } else {
                0.0
            }
        };
        let (dx, dy) = (edge(px, vw), edge(py, vh));
        if dx != 0.0 || dy != 0.0 {
            let step = |v: f32| v.signum() * (v.abs() * 0.4).clamp(2.0, 60.0);
            let (dx, dy) = (if dx != 0.0 { step(dx) } else { 0.0 }, if dy != 0.0 { step(dy) } else { 0.0 });
            tx.scroll_to_instant("viewport", (sx + dx).max(0.0), (sy + dy).max(0.0));
            tx.drag_repeat_after(Duration::from_millis(16));
        }
    }

    /// The pointer moved to doc point (x, y): note whether it's over a text line, an annotation or
    /// a place for a signature.
    pub(crate) fn pointer_moved(&mut self, x: f32, y: f32, tx: &mut Tx) {
        let [sx, sy] = self.scroll.get();
        self.pointer = Some([x - sx, y - sy]);
        if !self.update_hover() {
            tx.live_only();
        }
    }

    /// Hit-tests the pointer's last position again, as the content may have moved or changed
    /// under it (a scroll, a zoom, another document, a page's text and links arriving). True
    /// when `over_text`, `over_annotation` or `over_place` changed.
    pub(crate) fn update_hover(&mut self) -> bool {
        let [sx, sy] = self.scroll.get();
        let at = self.pointer.map(|[x, y]| (x + sx, y + sy));
        let hit = at.and_then(|(x, y)| self.hit(x, y));
        let over_text = hit.is_some_and(|(page, p)| self.page_text(page).is_some_and(|t| t.in_line(p)));
        let over_annotation = at.is_some_and(|(x, y)| self.annotation_at(x, y).is_some_and(|id| self.takes_clicks(id)));
        let over_place = at.is_some_and(|(x, y)| self.places_at(x, y));
        let over = (over_text, over_annotation, over_place);
        let changed = over != (self.per_doc.over_text, self.per_doc.over_annotation, self.per_doc.over_place);
        (self.per_doc.over_text, self.per_doc.over_annotation, self.per_doc.over_place) = over;
        changed
    }

    /// The Select tool's cursor: the I-beam over text lines and during a select drag, else
    /// the arrow.
    pub(crate) fn select_cursor(&self) -> Cursor {
        if self.per_doc.over_text || self.per_doc.drag != DragMode::None { Cursor::Text } else { Cursor::Default }
    }

    pub(crate) fn select_all(&mut self) {
        if self.no_pages() {
            return;
        }
        let Some(last) = self.doc.as_ref().map(|d| d.pages.len() - 1) else { return };
        // `usize::MAX` is the end of the page, whatever its length: no need to extract it now.
        self.per_doc.sel =
            Some(Selection { anchor: Caret { page: 0, idx: 0 }, focus: Caret { page: last, idx: usize::MAX } });
    }

    /// Pages of the selection whose text isn't extracted yet (and hasn't failed).
    pub(crate) fn missing_text(&self) -> Vec<usize> {
        let (Some(sel), Some(doc)) = (self.per_doc.sel, &self.doc) else { return Vec::new() };
        let (a, b) = sel.ordered();
        (a.page..=b.page).filter(|&p| doc.pages[p].text.is_none() && !doc.pages[p].text_failed).collect()
    }

    /// Ctrl+C: copy now if every selected page's text is there, else have the workers extract the
    /// rest and copy from `poll` when they're done (a select-all on a long document).
    pub(crate) fn copy(&mut self, tx: &mut Tx) {
        if self.per_doc.sel.is_none_or(|s| s.is_empty()) {
            return;
        }
        if self.missing_text().is_empty() {
            self.copy_now(tx);
        } else {
            self.per_doc.copy_pending = true;
            self.per_doc.submitted.clear();
        }
    }

    /// Copy the selection, skipping pages whose text extraction failed.
    pub(crate) fn copy_now(&mut self, tx: &mut Tx) {
        self.per_doc.copy_pending = false;
        let (Some(sel), Some(doc)) = (self.per_doc.sel, &self.doc) else { return };
        let (a, b) = sel.ordered();
        let mut out = String::new();
        for (page, slot) in doc.pages.iter().enumerate().take(b.page + 1).skip(a.page) {
            let Some(text) = &slot.text else { continue };
            let range = page_range(page, a, b, text.len());
            if range.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&text.text_of(range));
        }
        if !out.is_empty() {
            tx.copy(out);
        }
    }
}
