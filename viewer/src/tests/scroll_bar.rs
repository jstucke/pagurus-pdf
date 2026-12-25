//! App tests for the document's scroll bars: shown, also at rest, while the pages don't fit the
//! view, and not at all while they do; over the viewport's edges; the thumb drags, the track
//! pages, and neither starts a selection.

use super::*;

const THUMB: &str = "scroll-bar/thumb-slot/thumb";
const THUMB_X: &str = "scroll-bar-x/thumb-slot/thumb";

/// The drawn rect of the thumb `key`, if it's drawn, visibly, with some length.
fn thumb(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.presented(key).filter(|&(r, opacity)| opacity > 0.9 && r[2] > 0.0 && r[3] > 0.0).map(|(r, _)| r)
}

fn center(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

#[test]
fn the_vertical_bar_shows_at_rest_in_the_gray_margin() {
    let mut rt = app();
    for _ in 0..3 {
        settle(&mut rt);
    }
    let bar = thumb(&rt, THUMB).expect("shown without scrolling, long after the last scroll");
    let v = rect(&rt, "viewport");
    assert!(bar[0] + bar[2] <= v[0] + v[2] && bar[0] > v[0] + v[2] - PAD, "at the right edge: {bar:?} in {v:?}");
    // Three pages in an 820-point window: the thumb is short and at the top.
    assert!(bar[3] < v[3] / 2.0 && (bar[1] - v[1]).abs() < 4.0, "{bar:?}");
    let widest = (0..3).map(|i| drawn(&rt, i)).map(|p| p[0] + p[2]).fold(0.0, f32::max);
    assert!(bar[0] >= widest, "at Fit width it covers no page: {bar:?}, pages end at {widest}");
}

#[test]
fn no_bar_shows_while_the_page_fits_the_view() {
    // Single page at Fit page: nothing to scroll either way.
    let mut rt = single_page();
    let (page, v) = (drawn(&rt, 0), rect(&rt, "viewport"));
    assert!(page[3] < v[3] && page[2] < v[2], "the page fits: {page:?} in {v:?}");
    assert_eq!((thumb(&rt, THUMB), thumb(&rt, THUMB_X)), (None, None));
    // Zoomed in past the view's height: the vertical bar shows.
    command(&mut rt, '=');
    command(&mut rt, '=');
    settle(&mut rt);
    assert!(thumb(&rt, THUMB).is_some(), "{:?} in {:?}", drawn(&rt, 0), rect(&rt, "viewport"));
}

#[test]
fn the_horizontal_bar_shows_only_while_the_pages_are_wider_than_the_view() {
    let mut rt = app();
    assert_eq!(thumb(&rt, THUMB_X), None, "Fit width: nothing to scroll sideways");
    command(&mut rt, '=');
    command(&mut rt, '=');
    settle(&mut rt);
    let bar = thumb(&rt, THUMB_X).expect("zoomed in past the window's width");
    let v = rect(&rt, "viewport");
    assert!(bar[1] + bar[3] <= v[1] + v[3] && bar[1] > v[1] + v[3] - PAD, "at the bottom edge: {bar:?} in {v:?}");
}

#[test]
fn dragging_the_thumb_scrolls_without_selecting() {
    let mut rt = app();
    let (x, y) = center(thumb(&rt, THUMB).expect("thumb"));
    // Down, then off the bar over the pages: still the thumb's drag, not a selection.
    drag(&mut rt, (x, y), &[(x, y + 100.0), (x - 400.0, y + 200.0)]);
    settle(&mut rt);
    let sy = rt.state.scroll.get()[1];
    let (content, v) = (rect(&rt, "doc")[3], rect(&rt, "viewport")[3]);
    // The thumb moves over the track as the view moves over the content.
    let expected = 200.0 * (content - v) / (v - 4.0 - thumb(&rt, THUMB).unwrap()[3]);
    assert!((sy - expected).abs() < 0.05 * expected, "scrolled {sy}, expected about {expected}");
    assert!(rt.state.per_doc.sel.is_none(), "no selection");
    let moved = thumb(&rt, THUMB).unwrap();
    assert!((moved[1] - (y - moved[3] / 2.0 + 200.0)).abs() < 2.0, "the thumb followed the pointer: {moved:?}");
}

#[test]
fn pressing_the_track_below_the_thumb_pages_down_without_selecting() {
    let mut rt = app();
    let bar = thumb(&rt, THUMB).expect("thumb");
    let v = rect(&rt, "viewport");
    click(&mut rt, (bar[0] + bar[2] / 2.0, v[1] + v[3] - 40.0), 1);
    settle(&mut rt);
    let sy = rt.state.scroll.get()[1];
    assert!(sy > v[3] / 2.0 && sy <= v[3], "one page of the view down: {sy}");
    assert!(rt.state.per_doc.sel.is_none(), "no selection");
}

#[test]
fn with_the_hand_tool_dragging_the_thumb_scrolls_instead_of_panning() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let (x, y) = center(thumb(&rt, THUMB).expect("thumb"));
    drag(&mut rt, (x, y), &[(x, y + 100.0)]);
    settle(&mut rt);
    // A pan would move the pages up with the pointer, scrolling back to the top.
    assert!(rt.state.scroll.get()[1] > 100.0, "scrolled down: {:?}", rt.state.scroll.get());
}

#[test]
fn a_wheel_over_the_bar_scrolls_the_pages() {
    let mut rt = app();
    let (x, y) = center(thumb(&rt, THUMB).expect("thumb"));
    rt.wheel_event(WheelEvent::new(0.0, -200.0).at(x, y));
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > 100.0, "scrolled: {:?}", rt.state.scroll.get());
}

#[test]
fn in_single_page_a_wheel_over_the_bar_turns_the_page_at_its_edge() {
    let mut rt = zoomed_single_page();
    let (x, y) = center(thumb(&rt, THUMB).expect("a zoomed page overflows"));
    // As over the page: scroll to its bottom, then a notch there turns it.
    for _ in 0..9 {
        rt.wheel_event(WheelEvent::new(0.0, -NOTCH).at(x, y));
        settle(&mut rt);
    }
    assert_eq!(shown_page(&rt), 1);
}
