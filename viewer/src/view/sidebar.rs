//! The sidebar: the switcher between its tabs (a dropdown where they don't fit), then the pages' thumbnails (`pages.rs`), the
//! outline's tree (`outline.rs`), the comment list (`comment_list.rs`) or the attached files
//! (`files.rs`), and the grip at its right edge that drags it wider or narrower (its width is in
//! `crate::sidebar`).

use rune::tok::{self, space};
use rune::{Cursor, Drag, El, Phase, col, el, row};
use rune_kit::{Kit, Menu, MenuItem, Placement, SegmentedControl, SegmentedMetrics, Select};

use super::comment_list::comments_tab;
use super::files::files_tab;
use super::outline::tree;
use super::pages::pages_tab;
use crate::sidebar::{MAX_W, MIN_W, STEP, SidebarTab};
use crate::state::State;

/// The grip's width: it sits inside the sidebar's edge, as rune-kit's does.
const GRIP: f32 = 6.0;

/// The tabs, in the switcher's order, with their labels.
const TABS: [(SidebarTab, &str); 4] = [
    (SidebarTab::Pages, "Pages"),
    (SidebarTab::Outline, "Outline"),
    (SidebarTab::Comments, "Comments"),
    (SidebarTab::Files, "Files"),
];

/// The sidebar, in a window `window_w` points wide; its overlays (a thumbnail's context menu)
/// go in `layer`.
pub(super) fn sidebar(s: &State, window_w: f32, k: &Kit, t: &tok::Theme, layer: &mut Vec<El>) -> El {
    let shown = s.sidebar_width.shown(window_w);
    // The room inside the padding and the grip.
    let room = shown - space::S1 - GRIP;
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
        .child(switcher(s, room, k, layer))
        .child(match s.sidebar_tab() {
            SidebarTab::Pages => pages_tab(s, room, k, t, layer),
            SidebarTab::Outline => tree(s, k),
            SidebarTab::Comments => comments_tab(s, k, t),
            SidebarTab::Files => files_tab(s, k, t, layer),
        })
        .child(grip(shown, window_w))
}

/// The switcher between the tabs, Pages, Outline, Comments and Files, always all four, `room`
/// points wide: the tabs where their labels fit (see [`tabs_fit`]), else a dropdown naming the
/// chosen one, whose menu goes into `layer`. A tab that can't show is disabled, saying why (see
/// [`State::sidebar_tab_blocked`]).
fn switcher(s: &State, room: f32, k: &Kit, layer: &mut Vec<El>) -> El {
    let fits = tabs_fit(room, k);
    s.sidebar_dropdown_shown.set(!fits);
    let switcher = if fits { tabs(s, k) } else { dropdown(s, k, layer) };
    // As tall as the tabs either way, so what's under it stays put as it changes.
    row().key("sidebar-switcher").h(switcher_metrics(k).height).center_y().child(switcher)
}

/// The segmented control's metrics, as rune-kit takes them.
fn switcher_metrics(k: &Kit) -> SegmentedMetrics {
    k.metrics.segmented.unwrap_or_else(|| SegmentedMetrics::kit(k))
}

/// About how wide a tab's label draws, erring wide. The toolbar's estimate (7 points a
/// character) is for its digits; these labels' letters average up to 8.3 points ("Comments"
/// draws 66.3 points wide in our body text).
fn label_width(label: &str) -> f32 {
    8.5 * label.chars().count() as f32
}

/// How wide the dropdown's menu is at least for `reason` to show whole under a tab's name:
/// the reason, about 6 points a character in the menu's smaller text, erring wide (these draw
/// at 4.8 to 5.5), and the row's padding, its check and the menu's own padding.
fn menu_width(reason: &str) -> f32 {
    6.0 * reason.chars().count() as f32 + 12.0 + 6.0 + 8.0 + 16.0 + 2.0 * 4.0
}

/// Do the four tabs' labels fit a switcher `room` points wide? Its segments are equally wide,
/// so each must take the widest label and its padding.
fn tabs_fit(room: f32, k: &Kit) -> bool {
    let m = switcher_metrics(k);
    let n = TABS.len() as f32;
    let widest = TABS.iter().map(|(_, l)| label_width(l)).fold(0.0, f32::max);
    2.0 * m.inset + (n - 1.0) * m.gap + n * (widest + 2.0 * m.padding_x) <= room
}

/// The tabs: a segmented control.
fn tabs(s: &State, k: &Kit) -> El {
    let names = TABS.map(|(_, n)| n);
    let chosen = TABS.iter().position(|&(t, _)| t == s.sidebar_tab());
    let mut control = SegmentedControl::new(&names, chosen)
        .label("Sidebar")
        .width(None)
        .on_pick(|s: &mut State, i, _| s.choose_sidebar_tab(TABS[i].0));
    for (i, (tab, _)) in TABS.iter().enumerate() {
        if let Some(why) = s.sidebar_tab_blocked(*tab) {
            control = control.segment_state(i, rune_kit::State::Disabled).help(i, why);
        }
    }
    control.build(k).key("sidebar-tabs")
}

/// The dropdown: rune-kit's select naming the chosen tab ("Comments ▾"), opening a menu of the
/// four, the chosen one checked; one that can't show is disabled with its reason under it (a
/// menu has no tooltips).
fn dropdown(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let chosen = s.sidebar_tab();
    let names = TABS.map(|(_, n)| n);
    let current = TABS.iter().find(|&&(t, _)| t == chosen).map(|&(_, n)| n);
    let open = s.overlays.sidebar_menu;
    let trigger = Select::new("sidebar-select", &names)
        .label("Sidebar")
        .current(current)
        .open(open)
        .on_toggle(|s: &mut State| s.overlays.sidebar_menu = !s.overlays.sidebar_menu)
        .trigger(k);
    let mut menu = Menu::new("sidebar-menu")
        .label("Sidebar")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomStart)
        .on_close(|s: &mut State| s.overlays.sidebar_menu = false);
    let reasons = TABS.iter().filter_map(|&(tab, _)| s.sidebar_tab_blocked(tab));
    if let Some(widest) = reasons.map(menu_width).reduce(f32::max) {
        menu = menu.min_width(widest);
    }
    for (tab, name) in TABS {
        let item = MenuItem::new(name).key(format!("sidebar-menu-{}", name.to_lowercase())).checked(tab == chosen);
        menu = menu.item(match s.sidebar_tab_blocked(tab) {
            Some(why) => item.disabled(true).description(why),
            None => item.on_select(move |s: &mut State| {
                s.overlays.sidebar_menu = false;
                s.choose_sidebar_tab(tab);
            }),
        });
    }
    menu.build(k, layer)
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
