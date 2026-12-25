//! Zoom (Fit width, Fit height, Fit page, steps, Ctrl+wheel, about a point), moving through the
//! pages, bringing an area of a page into view, and page turns in Single page.

use std::time::Duration;

use pdfcore::{Destination, Point, Rect};
use rune::{Tx, WheelEvent};

use crate::layout::{GAP, PAD};
use crate::position::Position;
use crate::schedule::SETTLE;
use crate::state::State;
use crate::view_mode::ViewMode;

pub(crate) const MIN_ZOOM: f32 = 0.1;
/// Zooming by hand never zooms in past this. The fits do, to fit exactly: zooming in from there
/// stays where it is, zooming out works.
pub(crate) const MAX_ZOOM: f32 = 8.0;
/// Zoom per point of Ctrl+wheel: exp(120 * this) = 1.2 per Linux mouse notch.
pub(crate) const WHEEL_ZOOM: f32 = 0.00152;

/// How far below the viewport's top [`State::show_area`] brings an area, and how far from its
/// left where it moves sideways, in screen points.
const MARGIN: f32 = 16.0;

/// An automatic zoom: one that follows the window as it's resized (see the glossary).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fit {
    /// The widest page fills the window's width.
    Width,
    /// The tallest page fills the window's height.
    Height,
    /// Every page fits both ways: the lower of Fit width and Fit height.
    Page,
}

/// Where a page turn lands on the new page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Landing {
    Top,
    Bottom,
}

/// Which way through the document a page turn, or a scroll toward one, goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Direction {
    /// Toward the end: down, the next page.
    Forward,
    /// Toward the start: up, the previous page.
    Back,
}

impl Direction {
    /// Where a page turn by scrolling past the page's edge lands: going forward at the next
    /// page's top, going back at the previous page's bottom.
    pub(crate) fn scroll_landing(self) -> Landing {
        match self {
            Direction::Forward => Landing::Top,
            Direction::Back => Landing::Bottom,
        }
    }
}

impl State {
    // -- Zoom -------------------------------------------------------------------------------------

    /// Turn on the automatic zoom `fit` and apply it.
    pub(crate) fn set_fit(&mut self, fit: Fit) {
        self.fit = Some(fit);
        self.refit();
    }

    /// Recompute the automatic zoom that's on, if any, for the viewport's size.
    pub(crate) fn refit(&mut self) {
        let (Some(fit), Some(doc), Some(fit_w)) = (self.fit, &self.doc, self.fit_width()) else { return };
        let [vw, vh] = self.viewport;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        // Without pages there's no page height to fit: the form view fits its width.
        let fit = if !doc.shows_pages() { Fit::Width } else { fit };
        let width = (vw - 2.0 * PAD) / fit_w;
        let height = (vh - 2.0 * PAD) / doc.max_h;
        let z = match fit {
            Fit::Width => width,
            Fit::Height => height,
            Fit::Page => width.min(height),
        }
        .max(MIN_ZOOM);
        if (z - self.zoom).abs() > 1e-3 {
            self.zoom = z;
            self.zoom_at = self.now;
        }
    }

    /// Zoom to `zoom`, keeping the document point under viewport point `at` (default: the
    /// center) where it is. Past `MAX_ZOOM`, after a fit, it zooms in no further.
    pub(crate) fn set_zoom(&mut self, zoom: f32, at: Option<[f32; 2]>, tx: &mut Tx) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM.max(self.zoom));
        if (zoom - self.zoom).abs() < 1e-4 {
            return;
        }
        let at = at.unwrap_or([self.viewport[0] / 2.0, self.viewport[1] / 2.0]);
        // Without pages there's nothing to keep in place, but the form view's sheet.
        if self.no_pages() {
            if self.form_view() {
                self.zoom_form(zoom, at, tx);
            }
            self.zoom = zoom;
            self.fit = None;
            self.zoom_at = self.now;
            return;
        }
        let anchor = self.position_at(at);
        self.zoom = zoom;
        self.fit = None;
        self.zoom_at = self.now;
        if let Some(anchor) = anchor {
            self.scroll_to_position(anchor, at, tx);
        }
        tx.wake_after(Duration::from_secs_f64(SETTLE + 0.05));
    }

    /// Ctrl+wheel zooms about the pointer.
    pub(crate) fn wheel_zoom(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        // Wheel up (positive dy) zooms in. A Linux mouse notch is 120 points: about 1.2x.
        let dy = e.dy.clamp(-360.0, 360.0);
        self.set_zoom(self.zoom * (dy * WHEEL_ZOOM).exp(), Some([e.x, e.y]), tx);
        true
    }

    pub(crate) fn zoom_step(&mut self, up: bool, tx: &mut Tx) {
        const STEPS: [f32; 14] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0];
        let z = self.zoom;
        let next = if up { STEPS.iter().find(|&&s| s > z * 1.01) } else { STEPS.iter().rev().find(|&&s| s < z * 0.99) };
        if let Some(&n) = next {
            self.set_zoom(n, None, tx);
        }
    }

    // -- Navigation -------------------------------------------------------------------------------

    /// Jump to `dest` (see the glossary): its top (the page's top, if it has none) at the
    /// viewport's top, turning to its page in Single page; sideways only if its left edge is out
    /// of view, to put that at the viewport's left. Instant, with the zoom unchanged; remembered
    /// for Back.
    pub(crate) fn jump(&mut self, dest: Destination, tx: &mut Tx) {
        // The form view has no pages to go to (an outline's are the placeholder's), nor has a
        // dynamic form that isn't supported.
        if self.no_pages() {
            return;
        }
        self.remember_jump(tx, |s, tx| s.show_destination(dest, tx));
    }

    /// [`State::jump`]'s move, not remembered.
    pub(crate) fn show_destination(&mut self, dest: Destination, tx: &mut Tx) {
        if self.no_pages() {
            return;
        }
        let pos = Position { page: dest.page, point: Point::new(dest.left.unwrap_or(0.0), dest.top.unwrap_or(0.0)) };
        let Some([to_left, y]) = self.scroll_for(pos, [0.0, 0.0]) else { return };
        let left_in_view = self.viewport_point(pos).is_some_and(|[x, _]| (0.0..=self.viewport[0]).contains(&x));
        let x = if dest.left.is_some() && !left_in_view { to_left } else { self.scroll.get()[0] };
        if self.view_mode == ViewMode::SinglePage {
            self.show_page(pos.page, tx);
        }
        self.jump_to(x.min(self.max_scroll()[0]), y, tx);
    }

    /// Brings `area` of page `page` (in its points) into view: nothing where it's entirely in
    /// view already; otherwise its top near the viewport's top, a small margin below it, and
    /// its left into view where that's out of it sideways; in Single page it turns to its page.
    /// What matters most in it is `anchor`'s top left (a comment card opens beside it): in an
    /// area taller than the viewport, where that's further down, it's that top that comes near
    /// the viewport's top; in one wider than the viewport, where that's further right, its left
    /// near the viewport's left. Not remembered for Back.
    pub(crate) fn show_area(&mut self, page: usize, area: Rect, anchor: Rect, tx: &mut Tx) {
        let at = |x: f64, y: f64| self.viewport_point(Position { page, point: Point::new(x, y) });
        let (Some([x0, y0]), Some([x1, y1])) = (at(area.x0, area.y0), at(area.x1, area.y1)) else { return };
        let [w, h] = self.viewport;
        let shown = self.view_mode == ViewMode::Continuous || page == self.per_doc.page;
        let across = x0 >= 0.0 && x1 <= w;
        if shown && across && y0 >= 0.0 && y1 <= h {
            return;
        }
        if self.view_mode == ViewMode::SinglePage {
            self.show_page(page, tx);
        }
        let beyond = |from: f64, to: f64, size: f32| (to - from) as f32 * self.zoom + MARGIN > size;
        let left = if beyond(area.x0, anchor.x0, w) { anchor.x0 } else { area.x0 };
        let top = if beyond(area.y0, anchor.y0, h) { anchor.y0 } else { area.y0 };
        let corner = Position { page, point: Point::new(left, top) };
        let Some([to_left, y]) = self.scroll_for(corner, [MARGIN, MARGIN]) else { return };
        let x = if across { self.scroll.get()[0] } else { to_left };
        self.jump_to(x, y, tx);
    }

    /// Jump to `page` (in Single page, turn to it, landing at its top). Instant, so the next
    /// press counts from the page it landed on (a glide would leave the page number behind
    /// until it arrives).
    pub(crate) fn go_to_page(&mut self, page: usize, tx: &mut Tx) {
        if self.view_mode == ViewMode::SinglePage {
            return self.turn_page(page, Landing::Top, tx);
        }
        let Some(lay) = self.layout() else { return };
        let page = page.min(lay.rects.len() - 1);
        let [sx, _] = self.scroll.get();
        let y = (lay.rects[page][1] - GAP / 2.0).max(0.0);
        self.jump_to(sx, y, tx);
        self.per_doc.page = page;
    }

    /// Page turn (Single page): show `page` (the last one if past it), landing at its top or
    /// bottom and keeping the horizontal offset where the new page's scroll range allows.
    /// Instant, like [`State::go_to_page`].
    pub(crate) fn turn_page(&mut self, page: usize, landing: Landing, tx: &mut Tx) {
        let n = self.page_count();
        if n == 0 {
            return;
        }
        self.show_page(page, tx);
        let max = self.max_scroll();
        let y = match landing {
            Landing::Top => 0.0,
            Landing::Bottom => max[1],
        };
        self.jump_to(self.scroll.get()[0].min(max[0]), y, tx);
    }

    /// Single page: shows `page` (the last one if past it). Another page than the one shown
    /// closes the comment card, whose comment it hides, its typing committed.
    pub(crate) fn show_page(&mut self, page: usize, tx: &mut Tx) {
        let page = page.min(self.page_count().saturating_sub(1));
        if page != self.per_doc.page {
            self.commit_and_close_card(tx);
        }
        self.per_doc.page = page;
    }

    /// Page turn to the next or previous page (`direction`), landing as `landing` says.
    /// Nothing happens past the first or last page (false).
    pub(crate) fn turn_to_neighbor(&mut self, direction: Direction, landing: Landing, tx: &mut Tx) -> bool {
        let page = match direction {
            Direction::Forward => self.per_doc.page + 1,
            Direction::Back => self.per_doc.page.wrapping_sub(1),
        };
        let turns = page < self.page_count();
        if turns {
            self.turn_page(page, landing, tx);
        }
        turns
    }

    /// Single page: the view is at the shown page's edge in `direction` (its bottom going
    /// forward, its top going back), where scrolling on turns the page.
    pub(crate) fn at_page_edge(&self, direction: Direction) -> bool {
        let sy = self.scroll.get()[1];
        match direction {
            Direction::Forward => sy >= self.max_scroll()[1] - 0.5,
            Direction::Back => sy <= 0.5,
        }
    }

    /// Single page: Down (positive `dy`) or Up scrolls `dy` within the page; pressed at the
    /// page's bottom or top edge, it turns the page (Down lands at the next page's top, Up at the
    /// previous page's bottom). Instant, so each press acts on its own from where the last one
    /// left the view: no build-up, and no pause while a glide reaches the edge.
    pub(crate) fn scroll_or_turn(&mut self, dy: f32, tx: &mut Tx) {
        let direction = if dy > 0.0 { Direction::Forward } else { Direction::Back };
        if self.at_page_edge(direction) {
            self.turn_to_neighbor(direction, direction.scroll_landing(), tx);
        } else {
            let [sx, sy] = self.scroll.get();
            self.jump_to(sx, (sy + dy).clamp(0.0, self.max_scroll()[1]), tx);
        }
    }

    /// Scroll the viewport to (x, y) at once. Several events (wheel steps, drag moves) can arrive
    /// in one frame, before the viewport reports where it scrolled to: `scroll` takes the new
    /// offset now, so the next one starts from here, not from the last frame's offset.
    pub(crate) fn jump_to(&mut self, x: f32, y: f32, tx: &mut Tx) {
        // Where the viewport stops, so the view is known to be there before it reports it.
        let [mx, my] = self.max_scroll();
        let (x, y) = (x.clamp(0.0, mx), y.clamp(0.0, my));
        tx.scroll_to_instant("viewport", x, y);
        self.scroll.set([x, y]);
    }

    pub(crate) fn scroll_by(&mut self, dy: f32, tx: &mut Tx) {
        let [sx, sy] = self.scroll.get();
        tx.scroll_to("viewport", sx, (sy + dy).max(0.0));
    }
}
