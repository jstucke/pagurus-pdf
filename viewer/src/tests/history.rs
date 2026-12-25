//! App tests for Back and Forward (see `history`): which jumps they remember, their keys, mouse buttons
//! and toolbar buttons.

use super::*;

#[test]
fn alt_left_goes_back_to_exactly_where_a_link_was_followed_and_alt_right_forward_again() {
    let mut rt = scrolled_in();
    let before = rt.state.scroll.get();
    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    assert_ne!(after, before);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), before, "back");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3", "and not a page turn");
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), after, "forward");
}

#[test]
fn home_and_end_are_remembered_and_back_returns_from_where_the_reader_scrolled_to() {
    let mut rt = scrolled_in();
    let start = rt.state.scroll.get();
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
    // Scrolling after the jump isn't remembered: Back goes to where End left from.
    key(&mut rt, Key::Up);
    settle(&mut rt);
    let scrolled = rt.state.scroll.get();
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start, "back to before End");
    // ...and Forward to where Back left from, not where End landed.
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), scrolled, "forward to where it was scrolled to");
    key(&mut rt, Key::Home);
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), scrolled, "Home is remembered too");
}

#[test]
fn scrolling_and_page_turns_are_not_remembered() {
    let mut rt = app();
    let start = rt.state.scroll.get();
    for k in [Key::Right, Key::PageDown, Key::Down, Key::Left] {
        key(&mut rt, k);
        settle(&mut rt);
    }
    wheel_settled(&mut rt, -NOTCH);
    click_on(&mut rt, "next");
    settle(&mut rt);
    let here = rt.state.scroll.get();
    assert_ne!(here, start);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), here, "nothing to go back to");
}

#[test]
fn a_jump_to_where_the_view_already_is_adds_nothing() {
    let mut rt = scrolled_in();
    for _ in 0..2 {
        key(&mut rt, Key::Home);
        settle(&mut rt);
    }
    // One step back: to where the first Home left; the second landed where it was.
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get()[1], 300.0);
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn a_new_jump_after_back_drops_the_way_forward() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    alt(&mut rt, Key::Left);
    assert!(rt.state.per_doc.history.can_go_forward());
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert!(!rt.state.per_doc.history.can_go_forward());
}

#[test]
fn back_remembers_the_last_100_jumps() {
    // 101 jumps: End, Home, End, ... The first left from 300 points down, the others from page
    // 1's or page 3's top.
    let mut rt = scrolled_in();
    for i in 0..101 {
        key(&mut rt, if i % 2 == 0 { Key::End } else { Key::Home });
        rt.frame(1.0 / 60.0);
    }
    let mut steps = 0;
    while rt.state.per_doc.history.can_go_back() {
        alt(&mut rt, Key::Left);
        steps += 1;
        assert!(steps <= 100, "more than 100 steps back");
    }
    assert_eq!(steps, 100);
    assert_ne!(rt.state.scroll.get()[1], 300.0, "the oldest place was dropped");
}

#[test]
fn back_returns_to_the_same_page_point_after_a_zoom_or_a_view_mode_change() {
    let mut rt = scrolled_in();
    // The page point at the view's top: 300 points of document, less the margin, at the zoom.
    let y = (300.0 - rt.state.layout().unwrap().rects[0][1]) / rt.state.zoom;
    click_link(&mut rt, TO_LAST_LINE);
    command(&mut rt, '=');
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert!(below_view_top(&rt, 0, y).abs() < 1.0, "page 1's point {y} at the top: {}", below_view_top(&rt, 0, y));

    click_link(&mut rt, TO_LAST_LINE);
    // Single page opens at Fit page, where the page has nothing to scroll; zoomed in, it does.
    click_on(&mut rt, "singlepage");
    for _ in 0..4 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    alt(&mut rt, Key::Left);
    assert_eq!(shown_page(&rt), 0, "Single page turns back to page 1");
    assert!(below_view_top(&rt, 0, y).abs() < 1.0, "page 1's point {y} at the top: {}", below_view_top(&rt, 0, y));
}

#[test]
fn opening_a_document_starts_the_history_empty() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    assert!(rt.state.per_doc.history.can_go_back());
    rt.state.open(Path::new(SAMPLE), None);
    settle(&mut rt);
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn in_single_page_back_turns_to_the_page_a_link_left() {
    let mut rt = single_page();
    click_link(&mut rt, TO_PAGE_2_AT_92);
    assert_eq!(shown_page(&rt), 1);
    alt(&mut rt, Key::Left);
    assert_eq!(shown_page(&rt), 0);
    alt(&mut rt, Key::Right);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn the_mouse_back_and_forward_buttons_work_anywhere_in_the_window() {
    let mut rt = scrolled_in();
    let before = rt.state.scroll.get();
    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    let v = rect(&rt, "viewport");
    let on_page = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    // The toolbar's empty stretch, which takes no press.
    let n = rect(&rt, "spacer");
    let on_toolbar = (n[0] + n[2] / 2.0, n[1] + n[3] / 2.0);
    mouse_button(&mut rt, on_page, PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over the page");
    mouse_button(&mut rt, on_toolbar, PointerButton::Forward);
    assert_eq!(rt.state.scroll.get(), after, "forward, over the toolbar");
    let (r, zoom) = (rect(&rt, "zoomin"), rt.state.zoom);
    mouse_button(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over a toolbar button");
    assert_eq!(rt.state.zoom, zoom, "which it didn't press");
    alt(&mut rt, Key::Right);
    // Over a link, whose element takes the middle button only.
    let (first, _) = find(&rt, 1, "Selections can continue");
    let on_text = over_glyph(&rt, 1, first, 0.5);
    mouse_button(&mut rt, on_text, PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), before, "back, over text");
}

/// Toolbar button `key` as assistive technology reads it: its name, and whether it's disabled.
fn history_button(rt: &Runtime<State>, key: &str) -> (String, bool) {
    let tree = rt.accessibility_tree();
    let (_, n) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
    (n.label().unwrap_or_default().to_string(), n.is_disabled())
}

#[test]
fn the_back_and_forward_buttons_sit_before_the_page_buttons_and_are_disabled_with_nowhere_to_go() {
    let mut rt = scrolled_in();
    let x = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0[0];
    assert!(x(&rt, "back") < x(&rt, "forward") && x(&rt, "forward") < x(&rt, "prev"), "Back, Forward, then ‹");
    assert_eq!(history_button(&rt, "back"), ("Back (Alt+Left)".to_string(), true));
    assert_eq!(history_button(&rt, "forward"), ("Forward (Alt+Right)".to_string(), true));
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get()[1], 300.0, "a disabled Back does nothing");

    click_link(&mut rt, TO_PAGE_2);
    let after = rt.state.scroll.get();
    assert!(!history_button(&rt, "back").1, "Back enabled after a jump");
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get()[1], 300.0, "Back went back");
    assert!(history_button(&rt, "back").1 && !history_button(&rt, "forward").1);
    click_on(&mut rt, "forward");
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), after, "Forward went forward");
}

#[test]
fn the_back_and_forward_buttons_name_their_keys_in_their_tooltips() {
    let mut rt = app();
    for (key, tip) in [("back", "Back (Alt+Left)"), ("forward", "Forward (Alt+Right)")] {
        let r = rect(&rt, key);
        assert_eq!(tooltip_at(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)).as_deref(), Some(tip));
    }
}

#[test]
fn without_a_document_there_are_no_back_and_forward_buttons() {
    let rt = empty_app();
    assert!(rt.elements().iter().all(|e| !matches!(e.key.as_deref(), Some("back" | "forward"))));
}

#[test]
fn once_back_is_disabled_the_keys_still_reach_the_document() {
    let mut rt = scrolled_in();
    click_link(&mut rt, TO_PAGE_2);
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert!(history_button(&rt, "back").1, "disabled");
    alt(&mut rt, Key::Right);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "Alt+Right goes forward");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3", "Right turns the page");
}
