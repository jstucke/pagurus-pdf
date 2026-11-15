//! Zoom (Fit width, Fit height, steps, about a point), moving through the pages, and the wheel
//! (Ctrl+wheel zoom, page turns in Single page).

use std::time::Duration;

use rune::{Tx, WheelEvent};

use crate::layout::{GAP, PAD};
use crate::schedule::SETTLE;
use crate::state::State;
use crate::view_mode::ViewMode;

pub(crate) const MIN_ZOOM: f32 = 0.1;
pub(crate) const MAX_ZOOM: f32 = 8.0;
/// Fit width and Fit height never zoom in past this.
pub(crate) const MAX_FIT: f32 = 2.0;
/// Zoom per point of Ctrl+wheel: exp(120 * this) = 1.2 per Linux mouse notch.
pub(crate) const WHEEL_ZOOM: f32 = 0.00152;
/// Precise (touchpad) wheel travel past a page's edge that turns the page in Single page: a
/// Linux mouse notch. A mouse wheel's notch turns it at once, whatever its size (40 points on
/// macOS, 100 on Windows).
const NOTCH: f32 = 120.0;
/// Seconds after a wheel page turn during which wheel events are dropped, so that a fast spin
/// turns one page per pause.
const TURN_PAUSE: f64 = 0.2;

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

/// Single page: wheel travel past the shown page's edge, toward a page turn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct WheelBuild {
    /// Points, negative forward (as the wheel's `dy`).
    travel: f32,
    /// The page and scroll offset it built up at.
    page: usize,
    scroll: [f32; 2],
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
        let (Some(fit), Some(doc)) = (self.fit, &self.doc) else { return };
        let [vw, vh] = self.viewport;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        let width = (vw - 2.0 * PAD) / doc.max_w;
        let height = (vh - 2.0 * PAD) / doc.max_h;
        let z = match fit {
            Fit::Width => width,
            Fit::Height => height,
            Fit::Page => width.min(height),
        }
        .clamp(MIN_ZOOM, MAX_FIT);
        if (z - self.zoom).abs() > 1e-3 {
            self.zoom = z;
            self.zoom_at = self.now;
        }
    }

    /// Zoom to `zoom`, keeping the document point under viewport point `at` (default: the
    /// centre) where it is.
    pub(crate) fn set_zoom(&mut self, zoom: f32, at: Option<[f32; 2]>, tx: &mut Tx) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if (zoom - self.zoom).abs() < 1e-4 {
            return;
        }
        let at = at.unwrap_or([self.viewport[0] / 2.0, self.viewport[1] / 2.0]);
        let [sx, sy] = self.scroll.get();
        let anchor = self.hit(sx + at[0], sy + at[1]);
        self.zoom = zoom;
        self.fit = None;
        self.zoom_at = self.now;
        if let (Some((page, p)), Some(lay)) = (anchor, self.layout()) {
            let r = lay.rects[page];
            let (x, y) = ((r[0] + p.x as f32 * zoom - at[0]).max(0.0), (r[1] + p.y as f32 * zoom - at[1]).max(0.0));
            self.jump_to(x, y, tx);
        }
        tx.wake_after(Duration::from_secs_f64(SETTLE + 0.05));
    }

    /// The viewport's wheel handler: Ctrl+wheel zooms; in Single page the wheel scrolls within
    /// the page, and a mostly vertical wheel turns the page at its edge. Anything else (in
    /// Continuous, phase changes without a delta) is left to scroll (false).
    pub(crate) fn on_wheel(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        if e.mods.ctrl {
            self.wheel_zoom(e, tx)
        } else if self.view_mode == ViewMode::SinglePage && (e.dx != 0.0 || e.dy != 0.0) {
            self.wheel_turn(e, tx)
        } else {
            false
        }
    }

    /// Ctrl+wheel zooms about the pointer.
    fn wheel_zoom(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        // Wheel up (positive dy) zooms in. A Linux mouse notch is 120 points: about 1.2x.
        let dy = e.dy.clamp(-360.0, 360.0);
        self.set_zoom(self.zoom * (dy * WHEEL_ZOOM).exp(), Some([e.x, e.y]), tx);
        true
    }

    /// Single page: a mouse wheel notch past the shown page's edge turns the page; precise
    /// (touchpad) travel there builds up and turns it once it reaches a notch.
    fn wheel_turn(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        if self.page_count() == 0 {
            return false;
        }
        if self.now - self.wheel_turned_at < TURN_PAUSE {
            return true;
        }
        let direction = if e.dy < 0.0 { Direction::Forward } else { Direction::Back };
        let max = self.max_scroll();
        let [sx, sy] = self.scroll.get();
        // Scroll within the page as Rune would (1:1, at once), sideways too. Not left to Rune:
        // once this handler has taken a wheel gesture's delta, Rune drops the ones it declines.
        let x = (sx - e.dx).clamp(0.0, max[0]);
        // Only a mostly vertical wheel turns the page.
        if e.dy.abs() <= e.dx.abs() || !self.at_page_edge(direction) {
            self.wheel_build = None;
            self.jump_to(x, (sy - e.dy).clamp(0.0, max[1]), tx);
            return true;
        }
        // The build-up continues while the wheel keeps its direction and the view stays put.
        self.drop_stale_wheel_build();
        if x != sx {
            self.jump_to(x, sy, tx);
        }
        // Coasting (macOS momentum) never builds up.
        if e.momentum {
            return true;
        }
        let travel = match self.wheel_build {
            Some(b) if b.travel * e.dy > 0.0 => b.travel,
            _ => 0.0,
        } + e.dy;
        self.wheel_build = Some(WheelBuild { travel, page: self.page, scroll: self.scroll.get() });
        if !e.precise || travel.abs() >= NOTCH {
            self.wheel_build = None;
            if self.turn_to_neighbour(direction, direction.scroll_landing(), tx) {
                self.wheel_turned_at = self.now;
            }
        }
        true
    }

    /// Drops the wheel build-up if the view has moved (scrolled, turned) since it built up.
    pub(crate) fn drop_stale_wheel_build(&mut self) {
        if self.wheel_build.is_some_and(|b| b.page != self.page || b.scroll != self.scroll.get()) {
            self.wheel_build = None;
        }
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
        self.page = page;
    }

    /// Page turn (Single page): show `page` (the last one if past it), landing at its top or
    /// bottom and keeping the horizontal offset where the new page's scroll range allows.
    /// Instant, like [`State::go_to_page`].
    pub(crate) fn turn_page(&mut self, page: usize, landing: Landing, tx: &mut Tx) {
        let n = self.page_count();
        if n == 0 {
            return;
        }
        self.page = page.min(n - 1);
        let max = self.max_scroll();
        let y = match landing {
            Landing::Top => 0.0,
            Landing::Bottom => max[1],
        };
        self.jump_to(self.scroll.get()[0].min(max[0]), y, tx);
    }

    /// Page turn to the next or previous page (`direction`), landing as `landing` says.
    /// Nothing happens past the first or last page (false).
    pub(crate) fn turn_to_neighbour(&mut self, direction: Direction, landing: Landing, tx: &mut Tx) -> bool {
        let page = match direction {
            Direction::Forward => self.page + 1,
            Direction::Back => self.page.wrapping_sub(1),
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
            self.turn_to_neighbour(direction, direction.scroll_landing(), tx);
        } else {
            let [sx, sy] = self.scroll.get();
            self.jump_to(sx, (sy + dy).clamp(0.0, self.max_scroll()[1]), tx);
        }
    }

    /// Scroll the viewport to (x, y) at once. Several events (wheel steps, drag moves) can arrive
    /// in one frame, before the viewport reports where it scrolled to: `scroll` takes the new
    /// offset now, so the next one starts from here, not from the last frame's offset.
    pub(crate) fn jump_to(&mut self, x: f32, y: f32, tx: &mut Tx) {
        tx.scroll_to_instant("viewport", x, y);
        self.scroll.set([x, y]);
    }

    pub(crate) fn scroll_by(&mut self, dy: f32, tx: &mut Tx) {
        let [sx, sy] = self.scroll.get();
        tx.scroll_to("viewport", sx, (sy + dy).max(0.0));
    }
}
