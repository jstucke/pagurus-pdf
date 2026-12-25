//! App tests for the sidebar's width: dragging its grip, its limits, and what follows it.

use super::*;

#[test]
fn the_grip_sits_at_the_sidebars_edge_with_the_column_resize_cursor() {
    let mut rt = app();
    open_outline(&mut rt);
    let [x, _, w, _] = rt.presented("sidebar-grip").unwrap().0;
    assert!(x < 240.0 && x + w >= 240.0 - 0.5, "at the sidebar's right edge: {x} + {w}");
    let at = over_grip(&rt);
    assert_eq!(cursor_at(&mut rt, at), Cursor::ResizeColumn);
}

#[test]
fn dragging_the_grip_resizes_the_sidebar_and_fit_width_follows() {
    let mut rt = app();
    open_outline(&mut rt);
    let zoom = rt.state.zoom;
    drag_grip(&mut rt, 100.0);
    assert_eq!(sidebar_width(&rt), 340.0);
    assert!(rt.presented("viewport").unwrap().0[0] >= 340.0, "the pages to its right");
    assert!(rt.state.zoom < zoom, "the pages fit the narrower room: {} < {zoom}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (WINDOW.0 - 340.0 - 2.0 * PAD)).abs() < 1.5, "the landscape page fills the room left: {page:?}");
    drag_grip(&mut rt, -60.0);
    assert_eq!(sidebar_width(&rt), 280.0, "and narrower again");
}

#[test]
fn fit_page_follows_the_sidebars_width() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    resize(&mut rt, 900.0, WINDOW.1);
    open_outline(&mut rt);
    // The landscape page in the room beside a 240-point sidebar: (900 - 240 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.783).abs() < 0.002, "{}", rt.state.zoom);
    drag_grip(&mut rt, 100.0);
    // (900 - 340 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.657).abs() < 0.002, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 2), rt.presented("viewport").unwrap().0);
}

#[test]
fn the_sidebar_is_never_narrower_than_160_or_wider_than_640_points() {
    let mut rt = app();
    resize(&mut rt, 1400.0, WINDOW.1);
    open_outline(&mut rt);
    drag_grip(&mut rt, -200.0);
    assert_eq!(sidebar_width(&rt), 160.0);
    drag_grip(&mut rt, 600.0);
    assert_eq!(sidebar_width(&rt), 640.0);
    resize(&mut rt, 1800.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 640.0, "not wider in a wider window: the drag went no further");
    resize(&mut rt, 1400.0, WINDOW.1);
    drag_grip(&mut rt, -10.0);
    assert_eq!(sidebar_width(&rt), 630.0, "a drag back narrows it at once");
}

#[test]
fn in_a_narrow_window_the_sidebar_takes_at_most_half_and_widens_again_with_the_window() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    assert_eq!(sidebar_width(&rt), 400.0);
    resize(&mut rt, 600.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 300.0, "half the window");
    assert!(rt.presented("viewport").unwrap().0[0] >= 300.0);
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "its own width back");
    resize(&mut rt, 300.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 150.0, "half the window wins over 160 points");
}

#[test]
fn a_drag_in_a_narrow_window_starts_from_the_width_that_shows() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    resize(&mut rt, 600.0, WINDOW.1);
    drag_grip(&mut rt, -20.0);
    assert_eq!(sidebar_width(&rt), 280.0, "the grip follows the pointer");
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 280.0, "the width the reader chose");
}

#[test]
fn a_drag_past_half_the_window_keeps_a_width_the_reader_saw() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 160.0);
    resize(&mut rt, 600.0, WINDOW.1);
    drag_grip(&mut rt, 50.0);
    assert_eq!(sidebar_width(&rt), 300.0, "no wider than half the window");
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "the width from before the drag");

    drag_grip(&mut rt, -160.0);
    resize(&mut rt, 800.0, WINDOW.1);
    drag_grip(&mut rt, 200.0);
    assert_eq!(sidebar_width(&rt), 400.0, "stopped at half the window");
    resize(&mut rt, 1400.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 400.0, "where it stopped, not where the pointer went");
}

#[test]
fn the_sidebars_width_carries_over_to_the_next_document() {
    let mut rt = app();
    open_outline(&mut rt);
    drag_grip(&mut rt, 60.0);
    open_document(&mut rt, Path::new(OUTLINE_OPEN));
    assert_eq!(sidebar_width(&rt), 300.0);
    press_key(&mut rt, Key::Function(9));
    press_key(&mut rt, Key::Function(9));
    assert_eq!(sidebar_width(&rt), 300.0, "and when it shows again");
}

#[test]
fn escape_during_a_drag_puts_the_width_back() {
    let mut rt = app();
    open_outline(&mut rt);
    let (x, y) = over_grip(&rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 80.0, y);
    rt.frame(1.0 / 60.0);
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 320.0);
    key(&mut rt, Key::Escape);
    rt.pointer_up(x + 80.0, y);
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 240.0);
}

#[test]
fn assistive_tech_reads_the_grip_as_a_separator_with_the_width_and_steps_it() {
    let mut rt = app();
    open_outline(&mut rt);
    let grip = |rt: &Runtime<State>| {
        let tree = rt.accessibility_tree();
        let (_, n) =
            tree.nodes.iter().find(|(_, n)| n.author_id() == Some("sidebar-grip")).expect("the grip in the tree");
        (n.role(), n.label().map(str::to_string), n.numeric_value(), n.min_numeric_value(), n.max_numeric_value())
    };
    assert_eq!(
        grip(&rt),
        (rune::accesskit::Role::Splitter, Some("Resize sidebar".into()), Some(240.0), Some(160.0), Some(500.0)),
        "at most half the window"
    );
    assert!(rt.accessibility_action("sidebar-grip", rune::accesskit::Action::Increment, None));
    settle(&mut rt);
    assert_eq!(sidebar_width(&rt), 248.0);
    assert_eq!(grip(&rt).2, Some(248.0));
    resize(&mut rt, 500.0, WINDOW.1);
    assert_eq!(grip(&rt).4, Some(250.0), "at most half the window");
    assert!(rt.accessibility_action("sidebar-grip", rune::accesskit::Action::Increment, None));
    settle(&mut rt);
    resize(&mut rt, WINDOW.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 250.0, "a step stops at half the window too");
}
