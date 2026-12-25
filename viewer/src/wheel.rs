//! The viewport's wheel handler: Ctrl+wheel zoom, and in Single page scrolling within the page
//! and the page turn past its edge (a notch, or touchpad travel that adds up to one).

use rune::{Tx, WheelEvent};

use crate::navigation::Direction;
use crate::state::State;
use crate::view_mode::ViewMode;

/// Precise (touchpad) wheel travel past a page's edge that turns the page in Single page: a
/// Linux mouse notch. A mouse wheel's notch turns it at once, whatever its size (40 points on
/// macOS, 100 on Windows).
const NOTCH: f32 = 120.0;
/// Seconds after a wheel page turn during which wheel events are dropped, on a page taller than
/// the window: a fast spin turns one page per pause instead of scrolling on through the new page.
/// A page that fits the window's height has nothing to scroll, so there each notch turns it.
const TURN_PAUSE: f64 = 0.2;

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
    /// The viewport's wheel handler: Ctrl+wheel zooms; in Single page the wheel scrolls within
    /// the page, and a mostly vertical wheel turns the page at its edge. Anything else (in
    /// Continuous, phase changes without a delta) is left to scroll (false).
    pub(crate) fn on_wheel(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        if e.mods.ctrl {
            self.wheel_zoom(e, tx)
        } else if self.view_mode == ViewMode::SinglePage && !self.no_pages() && (e.dx != 0.0 || e.dy != 0.0) {
            self.wheel_turn(e, tx)
        } else {
            false
        }
    }

    /// Single page: a mouse wheel notch past the shown page's edge turns the page; precise
    /// (touchpad) travel there builds up and turns it once it reaches a notch.
    fn wheel_turn(&mut self, e: WheelEvent, tx: &mut Tx) -> bool {
        if self.page_count() == 0 {
            return false;
        }
        let max = self.max_scroll();
        if max[1] > 0.0 && self.now - self.wheel_turned_at < TURN_PAUSE {
            return true;
        }
        let direction = if e.dy < 0.0 { Direction::Forward } else { Direction::Back };
        let [sx, sy] = self.scroll.get();
        // Scroll within the page as Rune would (1:1, at once), sideways too. Not left to Rune:
        // once this handler has taken a wheel gesture's delta, Rune drops the ones it declines.
        let x = (sx - e.dx).clamp(0.0, max[0]);
        // Only a mostly vertical wheel turns the page.
        if e.dy.abs() <= e.dx.abs() || !self.at_page_edge(direction) {
            self.per_doc.wheel_build = None;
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
        let travel = match self.per_doc.wheel_build {
            Some(b) if b.travel * e.dy > 0.0 => b.travel,
            _ => 0.0,
        } + e.dy;
        self.per_doc.wheel_build = Some(WheelBuild { travel, page: self.per_doc.page, scroll: self.scroll.get() });
        if !e.precise || travel.abs() >= NOTCH {
            self.per_doc.wheel_build = None;
            if self.turn_to_neighbor(direction, direction.scroll_landing(), tx) {
                self.wheel_turned_at = self.now;
            }
        }
        true
    }

    /// Drops the wheel build-up if the view has moved (scrolled, turned) since it built up.
    pub(crate) fn drop_stale_wheel_build(&mut self) {
        if self.per_doc.wheel_build.is_some_and(|b| b.page != self.per_doc.page || b.scroll != self.scroll.get()) {
            self.per_doc.wheel_build = None;
        }
    }
}
