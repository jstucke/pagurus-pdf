//! App tests for the toolbar's overflow: in a window too narrow for every button, groups of them
//! move, the least needed first, into the More menu at the toolbar's end, which does what they do.

use rune::accesskit::Role;

use super::edits::press;
use super::read_only::menu_entries;
use super::*;
use crate::view_mode::ViewMode;

/// The toolbar buttons a narrow window keeps: they never go into the More menu.
const KEPT: [&str; 4] = ["sidebar", "open", "save", "mark"];

/// The buttons that go into the More menu, as their keys.
const MOVABLE: [&str; 18] = [
    "save-as",
    "print",
    "sign",
    "undo",
    "redo",
    "hand",
    "select",
    "continuous",
    "singlepage",
    "back",
    "forward",
    "prev",
    "next",
    "zoomout",
    "zoomin",
    "fitwidth",
    "fitheight",
    "settings",
];

/// Is the element keyed `key` drawn?
fn drawn_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.presented(key).is_some()
}

/// The right edge of the toolbar's rightmost button or text.
fn toolbar_right(rt: &Runtime<State>) -> f32 {
    KEPT.iter()
        .chain(MOVABLE.iter())
        .chain(["more", "pageno", "zoom", "mark-options"].iter())
        .filter_map(|k| rt.presented(k))
        .map(|p| p.0[0] + p.0[2])
        .fold(0.0, f32::max)
}

/// The open menu's entry `label`, as assistive technology reads it: its role and whether it's
/// checked.
pub(super) fn entry(rt: &Runtime<State>, label: &str) -> Option<(Role, Option<bool>)> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label) && n.role() != Role::Button)
        .map(|(_, n)| (n.role(), n.toggled().map(|t| t == rune::accesskit::Toggled::True)))
}

#[test]
fn a_wide_window_shows_every_button_and_no_more_menu() {
    let rt = app();
    for key in KEPT.iter().chain(MOVABLE.iter()) {
        assert!(drawn_key(&rt, key), "{key} drawn");
    }
    assert!(!drawn_key(&rt, "more"), "no More button");
}

#[test]
fn the_toolbar_fits_every_window_width_down_to_the_smallest() {
    let mut rt = app();
    for sidebar in [false, true] {
        if sidebar {
            click_on(&mut rt, "sidebar");
        }
        let mut w = 1000.0;
        while w >= 480.0 {
            resize(&mut rt, w, WINDOW.1);
            assert!(toolbar_right(&rt) <= w, "fits at {w} (sidebar {sidebar}): ends at {}", toolbar_right(&rt));
            for key in KEPT {
                assert!(drawn_key(&rt, key), "{key} kept at {w}");
            }
            let hidden = MOVABLE.iter().any(|k| !drawn_key(&rt, k));
            assert_eq!(drawn_key(&rt, "more"), hidden, "More shows at {w} only when something moved");
            w -= 20.0;
        }
    }
}

#[test]
fn the_more_menu_offers_what_moved_and_its_entries_work() {
    let mut rt = app();
    resize(&mut rt, 480.0, WINDOW.1);
    assert!(!drawn_key(&rt, "continuous"), "the view modes moved first");
    press(&mut rt, "more");
    assert!(rt.state.overlays.more_menu);
    let labels: Vec<_> = menu_entries(&rt).into_iter().map(|(l, _, _)| l).collect();
    for want in ["Continuous", "Single page", "Fit width", "Fit height", "Back", "Forward"] {
        assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
    }
    assert_eq!(entry(&rt, "Continuous").and_then(|e| e.1), Some(true), "the view mode is checked");
    assert_eq!(entry(&rt, "Single page").and_then(|e| e.1), Some(false));
    let back = menu_entries(&rt).into_iter().find(|(l, _, _)| l == "Back").expect("Back");
    assert!(back.2, "Back is disabled with no history");
    press(&mut rt, "more-singlepage");
    assert_eq!(rt.state.view_mode, ViewMode::SinglePage, "the entry did what the button does");
    assert!(!rt.state.overlays.more_menu, "and closed the menu");
}

#[test]
fn the_more_menu_closes_once_the_window_is_wide_enough_for_every_button() {
    let mut rt = app();
    resize(&mut rt, 480.0, WINDOW.1);
    press(&mut rt, "more");
    assert!(rt.state.overlays.more_menu);
    resize(&mut rt, 1000.0, WINDOW.1);
    assert!(!rt.state.overlays.more_menu, "no More button, so no More menu");
    resize(&mut rt, 480.0, WINDOW.1);
    assert!(menu_entries(&rt).is_empty(), "it doesn't open again by itself");
}

#[test]
fn escape_closes_the_more_menu() {
    let mut rt = app();
    resize(&mut rt, 480.0, WINDOW.1);
    press(&mut rt, "more");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.overlays.more_menu);
}
