//! The sidebar: the switcher between its tabs, then the pages' thumbnails (`pages.rs`), the
//! outline's tree (`outline.rs`), the comment list (`comment_list.rs`) or the attached files
//! (`files.rs`), and the grip at its right edge that drags it wider or narrower (its width is in
//! `crate::sidebar`).

use rune::tok::{self, space};
use rune::{Cursor, Drag, El, Phase, col, el};
use rune_kit::{Kit, SegmentedControl};

use super::comment_list::comments_tab;
use super::files::files_tab;
use super::outline::tree;
use super::pages::pages_tab;
use crate::sidebar::{MAX_W, MIN_W, STEP, SidebarTab};
use crate::state::State;

/// The grip's width: it sits inside the sidebar's edge, as rune-kit's does.
const GRIP: f32 = 6.0;

/// The sidebar, in a window `window_w` points wide; its overlays (a thumbnail's context menu)
/// go in `layer`.
pub(super) fn sidebar(s: &State, window_w: f32, k: &Kit, t: &tok::Theme, layer: &mut Vec<El>) -> El {
    let shown = s.sidebar_width.shown(window_w);
    col()
        // Not "sidebar": that's the toolbar button's.
        .key("sidebar-pane")
        .w(shown)
        .h_full()
        .padding(space::S1)
        // Keeps the tree out from under the grip.
        .pr(GRIP)
        .fill(t.card)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.separator)
        .gap(space::S1)
        .child(switcher(s, k))
        .child(match s.sidebar_tab() {
            // The room inside the padding and the grip.
            SidebarTab::Pages => pages_tab(s, shown - space::S1 - GRIP, k, t, layer),
            SidebarTab::Outline => tree(s, k),
            SidebarTab::Comments => comments_tab(s, k, t),
            SidebarTab::Files => files_tab(s, k, t, layer),
        })
        .child(grip(shown, window_w))
}

/// The switcher between the tabs, Pages, Outline, Comments and Files; Outline is disabled
/// without an outline, Comments without pages, saying why (see [`State::sidebar_tab_blocked`]).
/// No Pages tab without pages (the form view, a dynamic form that isn't supported).
fn switcher(s: &State, k: &Kit) -> El {
    let all = [
        (SidebarTab::Pages, "Pages"),
        (SidebarTab::Outline, "Outline"),
        (SidebarTab::Comments, "Comments"),
        (SidebarTab::Files, "Files"),
    ];
    let shown: Vec<_> = all.into_iter().filter(|(t, _)| *t != SidebarTab::Pages || !s.no_pages()).collect();
    let tabs: Vec<SidebarTab> = shown.iter().map(|(t, _)| *t).collect();
    let names: Vec<&str> = shown.iter().map(|(_, n)| *n).collect();
    let chosen = tabs.iter().position(|&t| t == s.sidebar_tab());
    let outline = tabs.iter().position(|&t| t == SidebarTab::Outline);
    let blocked: Vec<(usize, &str)> =
        tabs.iter().enumerate().filter_map(|(i, &t)| Some((i, s.sidebar_tab_blocked(t)?))).collect();
    let mut control = SegmentedControl::new(&names, chosen)
        .label("Sidebar")
        .width(None)
        .on_pick(move |s: &mut State, i, _| s.choose_sidebar_tab(tabs[i]));
    if let (false, Some(outline)) = (s.has_outline(), outline) {
        control = control.segment_state(outline, rune_kit::State::Disabled);
    }
    for (i, why) in blocked {
        control = control.segment_state(i, rune_kit::State::Disabled).help(i, why);
    }
    control.build(k).key("sidebar-tabs")
}

/// The grip, with the sidebar `shown` points wide; to assistive technology a separator whose
/// value is that width, which it can step.
fn grip(shown: f32, window_w: f32) -> El {
    // What it can be in this window.
    let (min, max) = (MIN_W.min(shown), MAX_W.min(window_w / 2.0).max(shown));
    el().key("sidebar-grip")
        .role("separator")
        .label("Resize sidebar")
        .range_value(f64::from(shown), f64::from(min), f64::from(max))
        .range_step(f64::from(STEP))
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(GRIP)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut State, d: &mut Drag, tx| match d.phase {
            Phase::Down => s.sidebar_width.press(window_w),
            Phase::Move => {
                tx.instant();
                s.sidebar_width.drag(d.dx);
            }
            Phase::Up => s.sidebar_width.release(d.cancelled()),
        })
        .on_step(move |s: &mut State, steps, _| s.sidebar_width.step(steps, window_w))
        // Not a Tab stop, as rune-kit's isn't.
        .focusable(false)
}
