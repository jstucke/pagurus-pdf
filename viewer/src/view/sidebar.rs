//! The sidebar: the switcher between its tabs (a dropdown where they don't fit), then the
//! pages' thumbnails (`pages.rs`), the outline's tree (`outline.rs`), the comment list
//! (`comment_list.rs`), the attached files (`files.rs`) or the signatures (`signatures.rs`), and
//! the grip at its right edge that drags it wider or narrower (its width is in
//! `crate::sidebar`).

use rune::tok::space;
use rune::{Cursor, Drag, El, Phase, PointerButton, col, el, row};
use rune_kit::{Kit, Menu, MenuItem, Placement, SegmentedControl, SegmentedMetrics, Select};

use super::comment_list::comments_tab;
use super::files::files_tab;
use super::kit::tabs_kit;
use super::outline::tree;
use super::pages::pages_tab;
use super::signatures::signatures_tab;
use super::theme::Theme;
use crate::sidebar::{MAX_W, MIN_W, STEP, SidebarTab};
use crate::state::State;

/// The grip's width: it sits inside the sidebar's edge, as rune-kit's does.
const GRIP: f32 = 6.0;

/// How wide the dropdown's menu is where a tab can't show, so the reason under it shows whole.
const BLOCKED_MENU_W: f32 = 330.0;

/// The tabs, in the switcher's order, with their labels.
const TABS: [(SidebarTab, &str); 5] = [
    (SidebarTab::Pages, "Pages"),
    (SidebarTab::Outline, "Outline"),
    (SidebarTab::Comments, "Comments"),
    (SidebarTab::Files, "Files"),
    (SidebarTab::Signatures, "Signatures"),
];

/// The sidebar, in a window `window_w` points wide; its overlays (a thumbnail's context menu)
/// go in `layer`.
pub(super) fn sidebar(s: &State, window_w: f32, k: &Kit, t: &Theme, layer: &mut Vec<El>) -> El {
    let shown = s.sidebar_width.shown(window_w);
    // The room inside the padding.
    let room = shown - 2.0 * space::S2;
    col()
        // Not "sidebar": that's the toolbar button's.
        .key("sidebar-pane")
        .w(shown)
        .h_full()
        // As far from the edges as the rows' own padding; the grip fits in it.
        .padding(space::S2)
        .fill(t.card)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.separator)
        .gap(space::S2)
        // It hears of every press in the window. The other buttons do nothing here, and leave a
        // field its keys.
        .on_any_press(move |s: &mut State, button, p, tx| {
            let acts = matches!(button, PointerButton::Primary | PointerButton::Secondary);
            if acts && (0.0..shown).contains(&p.x) && p.y >= 0.0 {
                s.sidebar_pressed(tx);
            }
        })
        .child(switcher(s, room, k, layer))
        .child(match s.sidebar_tab() {
            SidebarTab::Pages => pages_tab(s, room, k, t, layer),
            SidebarTab::Outline => tree(s, k),
            SidebarTab::Comments => comments_tab(s, k, t, layer),
            SidebarTab::Files => files_tab(s, k, t, layer),
            SidebarTab::Signatures => signatures_tab(s, k, t),
        })
        .child(grip(shown, window_w))
}

/// The switcher between the tabs, Pages, Outline, Comments, Files and Signatures, always all
/// five, `room` points wide: the tabs where their labels fit (see [`tabs_fit`]), else a dropdown naming the
/// chosen one, whose menu goes into `layer`. A tab that can't show is disabled, saying why (see
/// [`State::sidebar_tab_blocked`]).
fn switcher(s: &State, room: f32, k: &Kit, layer: &mut Vec<El>) -> El {
    let fits = tabs_fit(room, k);
    s.sidebar_dropdown_shown.set(!fits);
    let chosen = TABS.iter().position(|&(t, _)| t == s.sidebar_tab()).unwrap_or(0);
    let blocked = TABS.map(|(tab, _)| s.sidebar_tab_blocked(tab));
    let switcher = if fits { tabs(chosen, blocked, k) } else { dropdown(s, chosen, blocked, k, layer) };
    // As tall as the tabs either way, so what's under it stays put as it changes.
    row().key("sidebar-switcher").h(switcher_metrics(k).height).center_y().child(switcher)
}

/// The segmented control's metrics, as rune-kit takes them.
fn switcher_metrics(k: &Kit) -> SegmentedMetrics {
    k.metrics.segmented.unwrap_or_else(|| SegmentedMetrics::kit(k))
}

/// About how wide a tab's label draws in text `size` points tall, erring wide: narrow letters
/// (i, j, l, t, f, r, I) 0.4 of the size, m and w 1, the rest 0.7. Not the toolbar's estimate
/// (7 points a character), which is for its digits. The font is the desktop's: at 13 points
/// "Comments" draws 66.3 points wide in Inter and about 74 in DejaVu Sans, one of the widest,
/// "Signatures" about 70 there; this allows 76.7 and 79.3. A count of characters alone would
/// allow "Signatures" 97.5, and the five tabs would need a sidebar 90 points wider.
fn label_width(label: &str, size: f32) -> f32 {
    let em: f32 = label
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 't' | 'f' | 'r' | 'I' => 0.4,
            'm' | 'w' | 'M' | 'W' => 1.0,
            _ => 0.7,
        })
        .sum();
    em * size
}

/// Do the five tabs' labels fit a switcher `room` points wide? Its segments are equally wide,
/// so each must take the widest label and its padding.
fn tabs_fit(room: f32, k: &Kit) -> bool {
    let m = switcher_metrics(k);
    let n = TABS.len() as f32;
    let widest = TABS.iter().map(|(_, l)| label_width(l, k.ty.ui.size)).fold(0.0, f32::max);
    2.0 * m.inset + (n - 1.0) * m.gap + n * (widest + 2.0 * m.padding_x) <= room
}

/// The tabs: a segmented control, the tab at `chosen` chosen, those with a reason in `blocked`
/// disabled with it as their tooltip.
fn tabs(chosen: usize, blocked: [Option<&str>; 5], k: &Kit) -> El {
    let mut control = SegmentedControl::new(&TABS.map(|(_, n)| n), Some(chosen))
        .label("Sidebar")
        .width(None)
        .on_pick(|s: &mut State, i, tx| s.choose_sidebar_tab(TABS[i].0, tx));
    for (i, why) in blocked.into_iter().enumerate() {
        if let Some(why) = why {
            control = control.segment_state(i, rune_kit::State::Disabled).help(i, why);
        }
    }
    control.build(&tabs_kit(k)).key("sidebar-tabs")
}

/// The dropdown: rune-kit's select naming the tab at `chosen` ("Comments ▾"), opening a menu of
/// the five, the chosen one checked; those with a reason in `blocked` are disabled with it under
/// them (a menu has no tooltips).
fn dropdown(s: &State, chosen: usize, blocked: [Option<&str>; 5], k: &Kit, layer: &mut Vec<El>) -> El {
    let open = s.overlays.sidebar_menu;
    // Only the trigger: the menu below lists the tabs.
    let trigger = Select::new::<&str>("sidebar-select", &[])
        .label("Sidebar")
        .current(Some(TABS[chosen].1))
        .open(open)
        // While the menu is open, its scrim takes the presses.
        .on_toggle(|s: &mut State| s.overlays.sidebar_menu = true)
        .trigger(k);
    let mut menu = Menu::new("sidebar-menu")
        .label("Sidebar")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomStart)
        .on_close(|s: &mut State| s.overlays.sidebar_menu = false);
    if blocked.iter().any(Option::is_some) {
        menu = menu.min_width(BLOCKED_MENU_W);
    }
    for (i, ((tab, name), why)) in TABS.into_iter().zip(blocked).enumerate() {
        let item = MenuItem::new(name).key(format!("sidebar-menu-{}", name.to_lowercase())).checked(i == chosen);
        menu = menu.item(match why {
            Some(why) => item.disabled(true).description(why),
            None => item.on_select_tx(move |s: &mut State, tx| {
                s.overlays.sidebar_menu = false;
                s.choose_sidebar_tab(tab, tx);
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
