//! App tests for the wheel and the touchpad in Single page: scrolling within the page, and turning it
//! at its edges.

use super::*;

#[test]
fn in_single_page_a_wheel_notch_turns_a_page_that_fits_the_window() {
    let mut rt = single_page();
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1);
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 2);
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1);
    assert_centered(drawn(&rt, 1), rect(&rt, "viewport"));
}

#[test]
fn in_single_page_a_fast_spin_turns_a_page_that_fits_the_window_once_per_notch() {
    // No pause after a turn: with nothing to scroll on the new page, each notch turns.
    let mut rt = single_page();
    for _ in 0..2 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(0.02);
        rt.frame(0.02);
    }
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 2, "two notches 40 ms apart");
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    rt.frame(0.02);
    wheel(&mut rt, WheelEvent::new(0.0, NOTCH));
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "and back");
}

#[test]
fn in_single_page_a_mouse_wheel_notch_of_any_size_turns_the_page_at_its_edge() {
    let mut rt = single_page();
    // A notch is 40 points on macOS and 100 on Windows.
    for (dy, page) in [(-40.0, 1), (-100.0, 2), (40.0, 1), (100.0, 0)] {
        wheel_settled(&mut rt, dy);
        assert_eq!(shown_page(&rt), page, "a notch of {dy}");
    }
}

/// How far below the viewport's top the shown page's top is drawn, and how far above its
/// bottom the page's bottom is (negative: beyond the edge).
fn page_margins(rt: &Runtime<State>) -> (f32, f32) {
    let (page, v) = (drawn(rt, shown_page(rt)), rect(rt, "viewport"));
    (page[1] - v[1], v[1] + v[3] - (page[1] + page[3]))
}

#[test]
fn in_single_page_the_wheel_scrolls_a_zoomed_page_then_turns_it_after_a_notch_at_its_edge() {
    let mut rt = zoomed_single_page();
    wheel_settled(&mut rt, -NOTCH);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (0, PAD - NOTCH), "scrolled within the page");
    // On to the bottom: 1624 points of page and PAD in a 776 point view.
    for _ in 0..7 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");

    // Half a notch of touchpad travel past the edge doesn't turn; the other half does, landing
    // at the top.
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD));
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD), "the next page from its top");
    assert_eq!(rt.state.scroll.get()[0], 100.0, "the horizontal offset kept");

    // Back: a notch at the top turns to the previous page, landing at its bottom.
    wheel_settled(&mut rt, NOTCH);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "the previous page from its bottom");
    assert_eq!(rt.state.scroll.get()[0], 100.0, "the horizontal offset kept");

    // A scroll inside the page starts the build-up over.
    precise_settled(&mut rt, -NOTCH / 2.0);
    wheel_settled(&mut rt, NOTCH);
    wheel_settled(&mut rt, -NOTCH);
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "half a notch since the scroll");
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn in_single_page_a_fast_spin_turns_a_zoomed_page_once_per_200_ms() {
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");
    // Three notches in one frame, as a fast wheel delivers them: one turn, to the page's top.
    for _ in 0..3 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    }
    rt.frame(1.0 / 60.0);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD));
    // More notches about 40 ms apart: dropped until 200 ms after the turn.
    for _ in 0..4 {
        rt.frame(0.025);
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(1.0 / 60.0);
        assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD));
    }
    rt.frame(0.05);
    wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), page_margins(&rt).0), (1, PAD - NOTCH), "200 ms after the turn, it scrolls");
}

#[test]
fn in_single_page_a_wheel_spinning_on_after_a_turn_scrolls_the_new_page_once_the_pause_is_over() {
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), page_margins(&rt).1), (0, PAD), "at the bottom");
    // Notches 40 ms apart for 400 ms: one wheel gesture to Rune.
    for _ in 0..10 {
        wheel(&mut rt, WheelEvent::new(0.0, -NOTCH));
        rt.frame(0.02);
        rt.frame(0.02);
    }
    settle(&mut rt);
    let top = page_margins(&rt).0;
    assert_eq!(shown_page(&rt), 1);
    assert!((PAD - 6.0 * NOTCH..=PAD - 3.0 * NOTCH).contains(&top), "scrolled within the page after 200 ms: {top}");
}

/// A touchpad gesture: began, moved by `steps` precise deltas of `dy` a frame apart, ended.
fn touchpad(rt: &mut Runtime<State>, dy: f32, steps: usize) {
    use rune::GesturePhase::{Began, Ended, Moved};
    wheel(rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for _ in 0..steps {
        wheel(rt, WheelEvent::new(0.0, dy).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
}

#[test]
fn in_single_page_small_touchpad_steps_add_up_to_a_page_turn() {
    let mut rt = single_page();
    touchpad(&mut rt, -10.0, 11);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "110 points");
    touchpad(&mut rt, -5.0, 2);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 1, "120 points");
}

#[test]
fn in_single_page_the_coasting_after_a_touchpad_flick_never_turns_the_page() {
    let mut rt = single_page();
    touchpad(&mut rt, -10.0, 5);
    // The momentum begins as the fingers lift (macOS), and coasts on for a second.
    touchpad(&mut rt, -30.0, 60);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0);
}

#[test]
fn in_single_page_a_sideways_wheel_scrolls_within_the_page_and_never_turns_it() {
    use rune::GesturePhase::{Began, Ended, Moved};
    let mut rt = zoomed_single_page();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [100.0, 0.0]), "at the top of page 2");
    // Mostly sideways, a little up: 128 points up in all.
    for _ in 0..32 {
        wheel(&mut rt, WheelEvent::new(-5.0, 4.0));
        settle(&mut rt);
    }
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [260.0, 0.0]));
    // A touchpad swipe to the left.
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for _ in 0..5 {
        wheel(&mut rt, WheelEvent::new(10.0, 0.0).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (1, [210.0, 0.0]));
}

#[test]
fn in_single_page_a_wheel_gesture_that_starts_vertical_scrolls_sideways_too() {
    use rune::GesturePhase::{Began, Ended, Moved};
    let mut rt = zoomed_single_page();
    wheel_settled(&mut rt, -NOTCH);
    assert_eq!(rt.state.scroll.get(), [100.0, 120.0]);
    // One touchpad gesture: down, down and to the right, then right only.
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Began).precise(true));
    for (dx, dy) in [(0.0, -10.0), (-10.0, -20.0), (-30.0, 0.0)] {
        wheel(&mut rt, WheelEvent::new(dx, dy).phase(Moved).precise(true));
        rt.frame(1.0 / 60.0);
    }
    wheel(&mut rt, WheelEvent::new(0.0, 0.0).phase(Ended).precise(true));
    settle(&mut rt);
    assert_eq!((shown_page(&rt), rt.state.scroll.get()), (0, [140.0, 150.0]));
}

#[test]
fn in_single_page_the_wheel_does_nothing_past_the_first_and_last_page() {
    let mut rt = single_page();
    let before = drawn(&rt, 0);
    for _ in 0..3 {
        wheel_settled(&mut rt, NOTCH);
    }
    assert_eq!((shown_page(&rt), drawn(&rt, 0)), (0, before));
    key(&mut rt, Key::End);
    settle(&mut rt);
    let before = drawn(&rt, 2);
    for _ in 0..3 {
        wheel_settled(&mut rt, -NOTCH);
    }
    assert_eq!((shown_page(&rt), drawn(&rt, 2)), (2, before));
}

#[test]
fn in_single_page_ctrl_wheel_zooms_and_never_turns_the_page() {
    let mut rt = single_page();
    let (before, v) = (rt.state.zoom, rect(&rt, "viewport"));
    ctrl_wheel(&mut rt, v[0] + v[2] / 2.0, v[1] + v[3] / 2.0, -NOTCH);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0);
    assert!((rt.state.zoom - before / 1.2).abs() < 0.01, "zoomed out a notch: {before} -> {}", rt.state.zoom);
}

#[test]
fn in_single_page_turning_the_wheel_back_starts_the_build_up_over() {
    let mut rt = single_page();
    wheel_settled(&mut rt, -NOTCH);
    precise_settled(&mut rt, -100.0);
    precise_settled(&mut rt, 30.0);
    precise_settled(&mut rt, -100.0);
    assert_eq!(shown_page(&rt), 1, "100 points forward since the wheel turned back");
    precise_settled(&mut rt, -20.0);
    assert_eq!(shown_page(&rt), 2);
}

#[test]
fn in_single_page_moving_by_other_means_starts_the_build_up_over() {
    let mut rt = single_page();
    precise_settled(&mut rt, -NOTCH / 2.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 1, "half a notch on this page");

    // A pan away from the bottom and back.
    let mut rt = zoomed_single_page();
    for _ in 0..8 {
        wheel_settled(&mut rt, -NOTCH);
    }
    precise_settled(&mut rt, -NOTCH / 2.0);
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0, mid.1 + 50.0)]);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 100.0)]);
    assert_eq!(page_margins(&rt).1, PAD, "back at the bottom");
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 0, "half a notch since the pan");
}
