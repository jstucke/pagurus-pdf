//! App tests for zooming: Ctrl+plus, Ctrl+wheel about the pointer, and Fit width and Fit height, which
//! follow the window until a zoom chosen by hand, also past the zoom limit.

use super::*;
use crate::navigation::MAX_ZOOM;

#[test]
fn ctrl_plus_zooms_in_and_rerenders_sharp() {
    let mut rt = app();
    let before = rt.state.zoom;
    rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let s = &rt.state;
    assert!(s.zoom > before && s.fit.is_none(), "{before} -> {}", s.zoom);
    let slot = &s.doc.as_ref().unwrap().pages[s.per_doc.page];
    assert!(
        (slot.rendered_scale() - s.zoom * 2.0).abs() / (s.zoom * 2.0) < 0.15,
        "re-rendered: {} vs {}",
        slot.rendered_scale(),
        s.zoom * 2.0
    );
}

#[test]
fn ctrl_wheel_zooms_about_the_pointer_without_moving_the_page() {
    let mut rt = app();
    // Scroll down a bit first, so the anchor isn't at the top edge.
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -100.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first, 0.0);
    let before = rt.state.zoom;

    // Three notches up in one frame, as a fast wheel delivers them.
    for _ in 0..3 {
        ctrl_wheel(&mut rt, x, y, 120.0);
    }
    settle(&mut rt);
    let zoomed = rt.state.zoom;
    assert!(zoomed > before * 1.6 && zoomed < before * 1.9, "wheel up zooms in ~1.2x a notch: {before} -> {zoomed}");
    let (x2, y2) = over_glyph(&rt, 0, first, 0.0);
    assert!(
        (x2 - x).abs() < 1.5 && (y2 - y).abs() < 1.5,
        "the word stays under the pointer: ({x}, {y}) -> ({x2}, {y2})"
    );

    // And back down, one notch per frame.
    for _ in 0..3 {
        ctrl_wheel(&mut rt, x, y, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!((rt.state.zoom - before).abs() < 0.01, "back to {before}: {}", rt.state.zoom);
    let (x3, y3) = over_glyph(&rt, 0, first, 0.0);
    assert!((x3 - x).abs() < 1.5 && (y3 - y).abs() < 1.5, "still under the pointer: ({x}, {y}) -> ({x3}, {y3})");
}

#[test]
fn in_single_page_ctrl_wheel_zooms_about_the_pointer_without_moving_the_page() {
    let mut rt = single_page_zoomed_in();
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first, 0.0);
    // 167 %, 200 %, 240 %: the page stays wider than the view, so nothing centers it.
    for dy in [-120.0, 120.0, 120.0] {
        ctrl_wheel(&mut rt, x, y, dy);
        settle(&mut rt);
        let (x2, y2) = over_glyph(&rt, 0, first, 0.0);
        assert!(
            (x2 - x).abs() < 1.5 && (y2 - y).abs() < 1.5,
            "the word stays under the pointer at zoom {}: ({x}, {y}) -> ({x2}, {y2})",
            rt.state.zoom
        );
    }
}

#[test]
fn a_plain_wheel_still_scrolls() {
    let mut rt = app();
    let (v, zoom) = (rect(&rt, "viewport"), rt.state.zoom);
    rt.wheel_event(WheelEvent::new(0.0, -200.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > 100.0, "scrolled: {:?}", rt.state.scroll.get());
    assert_eq!(rt.state.zoom, zoom, "no zoom");
}

#[test]
fn zooming_lands_at_once_instead_of_jumping_and_gliding_back() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -300.0).at(v[0] + 300.0, v[1] + 300.0));
    settle(&mut rt);
    let (x, y) = (v[0] + 300.0, v[1] + 300.0);
    for (dy, steps) in [(120.0, 2), (-120.0, 3), (120.0, 1)] {
        for _ in 0..steps {
            ctrl_wheel(&mut rt, x, y, dy);
        }
        rt.frame(1.0 / 60.0);
        let first = drawn(&rt, 0);
        settle(&mut rt);
        let last = drawn(&rt, 0);
        let moved = first.iter().zip(&last).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(moved < 0.5, "the first frame after the zoom already shows the final layout: {first:?} then {last:?}");
    }
}

/// The fixture's pages are 612 x 792 points, page 3 792 x 612: the widest and the tallest page
/// are both 792 points. The viewport is the window less the 44-point toolbar.
const VIEWPORT: (f32, f32) = (WINDOW.0, WINDOW.1 - 44.0);

#[test]
fn fit_height_fits_the_tallest_page_into_the_window_height() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    settle(&mut rt);
    // (776 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!((page[3] - (VIEWPORT.1 - 2.0 * PAD)).abs() < 1.0, "a portrait page fills the height less PAD: {page:?}");
}

#[test]
fn the_fit_that_is_on_has_its_button_pressed() {
    let mut rt = app();
    assert_eq!(pressed_fits(&rt), (true, false), "a document opens at Fit width");
    click_on(&mut rt, "fitheight");
    assert_eq!(pressed_fits(&rt), (false, true));
    click_on(&mut rt, "fitwidth");
    assert_eq!(pressed_fits(&rt), (true, false));
    // (1000 - 2 * 20) / 792
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
}

#[test]
fn the_fit_height_button_follows_fit_width() {
    let rt = app();
    let width = rt.presented("fitwidth").expect("Fit width drawn").0;
    let height = rt.presented("fitheight").expect("Fit height drawn").0;
    assert!(height[0] > width[0] + width[2] - 1.0 && (height[1] - width[1]).abs() < 0.5, "{width:?} then {height:?}");
}

#[test]
fn fit_height_zooms_in_past_200_percent() {
    let mut rt = app();
    resize(&mut rt, 1000.0, 2000.0);
    click_on(&mut rt, "fitheight");
    settle(&mut rt);
    // (2000 - 44 - 2 * 20) / 792
    assert!((rt.state.zoom - 2.419).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(pressed_fits(&rt), (false, true), "still on, so it follows the window");
}

/// A window so wide that Fit width zooms past `MAX_ZOOM`: (7000 - 2 * 20) / 792 = 879 %.
fn fit_width_past_the_zoom_limit() -> Runtime<State> {
    let mut rt = app();
    resize(&mut rt, 7000.0, 1000.0);
    assert!((rt.state.zoom - 8.788).abs() < 0.001, "Fit width isn't capped at MAX_ZOOM: {}", rt.state.zoom);
    rt
}

#[test]
fn past_the_zoom_limit_zooming_in_stays_where_it_is() {
    let mut rt = fit_width_past_the_zoom_limit();
    let zoom = rt.state.zoom;
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, 120.0);
    settle(&mut rt);
    assert_eq!(rt.state.zoom, zoom, "Ctrl+wheel up doesn't pull the zoom back to MAX_ZOOM");
    command(&mut rt, '=');
    settle(&mut rt);
    assert_eq!(rt.state.zoom, zoom, "Ctrl+plus has no step above");
}

#[test]
fn past_the_zoom_limit_zooming_out_works() {
    let mut rt = fit_width_past_the_zoom_limit();
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, -120.0);
    settle(&mut rt);
    // 879 % / 1.2
    assert!((rt.state.zoom - 7.32).abs() < 0.01, "{}", rt.state.zoom);

    let mut rt = fit_width_past_the_zoom_limit();
    command(&mut rt, '-');
    settle(&mut rt);
    assert_eq!(rt.state.zoom, MAX_ZOOM, "Ctrl+minus steps down to the highest step");
}

#[test]
fn fit_width_follows_the_window_as_it_is_resized() {
    let mut rt = app();
    resize(&mut rt, 800.0, WINDOW.1);
    // (800 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.960).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (800.0 - 2.0 * PAD)).abs() < 1.0, "the landscape page fills the width less PAD: {page:?}");
}

#[test]
fn fit_height_follows_the_window_as_it_is_resized() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    resize(&mut rt, WINDOW.0, 620.0);
    // (620 - 44 - 2 * 20) / 792
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!((page[3] - (620.0 - 44.0 - 2.0 * PAD)).abs() < 1.0, "a portrait page fills the height less PAD: {page:?}");
}

#[test]
fn a_manual_zoom_turns_the_fit_off() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    let v = rect(&rt, "viewport");
    ctrl_wheel(&mut rt, v[0] + 300.0, v[1] + 300.0, 120.0);
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false));
    let zoom = rt.state.zoom;
    resize(&mut rt, 840.0, 620.0);
    assert_eq!(rt.state.zoom, zoom, "the zoom no longer follows the window");

    click_on(&mut rt, "fitwidth");
    command(&mut rt, '=');
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false), "a zoom step turns it off too");
}

#[test]
fn ctrl_0_applies_fit_width() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    command(&mut rt, '0');
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (true, false));
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
}

#[test]
fn without_a_document_there_are_no_fit_buttons() {
    let rt = empty_app();
    assert!(tool_button(&rt, "fitwidth").is_none() && tool_button(&rt, "fitheight").is_none());
}
