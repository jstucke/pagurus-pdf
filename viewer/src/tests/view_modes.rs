//! App tests for the view modes: Continuous and Single page, what switching between them keeps, and the
//! keys, page buttons, drags and fits in each (the wheel in Single page: `wheel`).

use super::*;

/// Which view mode's button the toolbar shows pressed.
fn pressed_view_mode(rt: &Runtime<State>) -> &'static str {
    let continuous = tool_button(rt, "continuous").expect("Continuous button");
    let single = tool_button(rt, "singlepage").expect("Single page button");
    assert_eq!((continuous.0.as_str(), single.0.as_str()), ("Continuous", "Single page"));
    match (continuous.1, single.1) {
        (true, false) => "continuous",
        (false, true) => "single page",
        other => panic!("exactly one view mode button pressed: (continuous, single page) = {other:?}"),
    }
}

#[test]
fn the_viewer_starts_in_continuous() {
    let rt = app();
    assert_eq!(pressed_view_mode(&rt), "continuous");
}

#[test]
fn single_page_shows_only_the_page_the_reader_is_on_whole_and_centered() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "single page");
    assert_eq!(drawn_pages(&rt), [1]);
    // Fit page: the lower of Fit width (1000 - 2 * 20) / 792 and Fit height (776 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 1), rect(&rt, "viewport"));
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
}

#[test]
fn leaving_single_page_turns_fit_page_into_fit_width_on_the_same_page() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, false), "Fit page has no button");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "continuous");
    assert_eq!(pressed_fits(&rt), (true, false));
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(drawn_pages(&rt), [0, 1, 2]);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let (top, v) = (drawn(&rt, 1)[1], rect(&rt, "viewport"));
    assert!((top - v[1]).abs() < 0.5, "page 2's top at the view's: {top} in {v:?}");
}

#[test]
fn leaving_single_page_with_gray_above_the_page_lands_at_the_pages_top() {
    let mut rt = app();
    // A wide, low window: Fit page (316 - 2 * 20) / 792 leaves PAD above the page, and Fit
    // width (2000 - 2 * 20) / 792 is about seven times that zoom.
    resize(&mut rt, 2000.0, 360.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert!((rt.state.zoom - 2.475).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let (top, v) = (drawn(&rt, 1)[1], rect(&rt, "viewport"));
    assert!((top - v[1]).abs() < 0.5, "page 2's top at the view's: {top} in {v:?}");
}

/// The point of page `page` at the viewport's top left, in page points.
fn page_point_at_top(rt: &Runtime<State>, page: usize) -> (f32, f32) {
    let (d, v, z) = (drawn(rt, page), rect(rt, "viewport"), rt.state.zoom);
    ((v[0] - d[0]) / z, (v[1] - d[1]) / z)
}

#[test]
fn leaving_single_page_keeps_a_zoom_chosen_by_hand_and_the_page_point_at_the_top() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    for _ in 0..4 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 1.5);
    // Down into the page, and right a little: wider than the view in Continuous.
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 300.0)]);
    let before = page_point_at_top(&rt, 1);
    assert!(before.1 > 150.0, "{before:?}");

    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 1.5, "the zoom stays");
    assert_eq!(pressed_fits(&rt), (false, false));
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
    let after = page_point_at_top(&rt, 1);
    assert!((after.0 - before.0).abs() < 1.0 && (after.1 - before.1).abs() < 1.0, "{before:?} -> {after:?}");
}

#[test]
fn entering_single_page_always_applies_fit_page() {
    let mut rt = app();
    click_on(&mut rt, "fitheight");
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!(
        (rt.state.zoom - 0.929).abs() < 0.001 && pressed_fits(&rt) == (false, false),
        "after Fit height: {}",
        rt.state.zoom
    );

    click_on(&mut rt, "continuous");
    command(&mut rt, '=');
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "after a manual zoom: {}", rt.state.zoom);

    // Choosing Single page again while it's on gets back to Fit page.
    command(&mut rt, '=');
    settle(&mut rt);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "chosen again: {}", rt.state.zoom);
    assert_eq!(pressed_view_mode(&rt), "single page");
}

#[test]
fn choosing_continuous_while_it_is_on_does_nothing() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -300.0).at(v[0] + 300.0, v[1] + 300.0));
    command(&mut rt, '=');
    settle(&mut rt);
    let (zoom, before) = (rt.state.zoom, drawn(&rt, 0));
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!((rt.state.zoom, drawn(&rt, 0)), (zoom, before));
    assert_eq!(pressed_view_mode(&rt), "continuous");
}

#[test]
fn fit_width_or_height_chosen_in_single_page_is_kept_when_leaving_it() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitheight");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (false, true));
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitwidth");
    settle(&mut rt);
    assert!((rt.state.zoom - 1.212).abs() < 0.001, "Fit width in Single page: {}", rt.state.zoom);
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(pressed_fits(&rt), (true, false));
}

#[test]
fn the_view_mode_stays_when_another_document_is_opened_which_in_single_page_applies_fit_page() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    command(&mut rt, '=');
    settle(&mut rt);
    drop_sample(&mut rt);
    assert_eq!(pressed_view_mode(&rt), "single page");
    assert!((rt.state.zoom - 0.929).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(drawn_pages(&rt), [0]);
    assert_centered(drawn(&rt, 0), rect(&rt, "viewport"));
}

#[test]
fn in_single_page_the_arrows_the_page_buttons_and_home_end_turn_the_page_landing_at_its_top() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0, "wider and taller than the view");
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    drag(&mut rt, mid, &[(mid.0 - 100.0, mid.1 - 300.0)]);
    assert_eq!(rt.state.scroll.get(), [100.0, 300.0]);

    /// What turns the page, and to which page.
    type Turn = (&'static str, fn(&mut Runtime<State>), usize);
    let turns: [Turn; 6] = [
        ("Right", |rt| key(rt, Key::Right), 1),
        ("›", |rt| click_on(rt, "next"), 2),
        ("‹", |rt| click_on(rt, "prev"), 1),
        ("Left", |rt| key(rt, Key::Left), 0),
        ("End", |rt| key(rt, Key::End), 2),
        ("Home", |rt| key(rt, Key::Home), 0),
    ];
    for (name, turn, page) in turns {
        turn(&mut rt);
        rt.frame(1.0 / 60.0);
        assert_eq!(drawn_pages(&rt), [page], "{name}");
        assert_eq!(shown_text(&rt, "pageno"), format!("{} / 3", page + 1), "{name}");
        assert!(
            (drawn(&rt, page)[1] - (v[1] + PAD)).abs() < 0.5,
            "{name} lands at the page's top: {:?}",
            drawn(&rt, page)
        );
        assert_eq!(rt.state.scroll.get()[0], 100.0, "{name} keeps the horizontal offset");
    }
}

/// Asserts that the reader sees only page `page`, drawn with its top `top` points below the
/// viewport's top, and the view scrolled `x` points right.
#[track_caller]
fn assert_shows(rt: &Runtime<State>, page: usize, top: f32, x: f32, what: &str) {
    assert_eq!(drawn_pages(rt), [page], "{what}");
    assert_eq!(shown_text(rt, "pageno"), format!("{} / 3", page + 1), "{what}");
    let (d, v) = (drawn(rt, page), rect(rt, "viewport"));
    assert!((d[1] - (v[1] + top)).abs() < 0.5, "{what}: page top at {top} below the view's: {d:?} in {v:?}");
    assert_eq!(rt.state.scroll.get()[0], x, "{what} keeps the horizontal offset");
}

/// How far below the viewport's top page `page`'s top is drawn when the view is at its bottom.
fn top_at_bottom(rt: &Runtime<State>, page: usize) -> f32 {
    let (d, v) = (drawn(rt, page), rect(rt, "viewport"));
    v[3] - PAD - d[3]
}

#[test]
fn in_single_page_page_down_and_page_up_turn_the_page_landing_at_its_top_even_zoomed_in() {
    let mut rt = single_page_zoomed_in();
    for (k, page) in [(Key::PageDown, 1), (Key::PageDown, 2), (Key::PageUp, 1), (Key::PageUp, 0)] {
        let what = format!("{k:?} to page {}", page + 1);
        key(&mut rt, k);
        rt.frame(1.0 / 60.0);
        assert_shows(&rt, page, PAD, 100.0, &what);
    }
    // A page that fits the window turns the same way.
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    key(&mut rt, Key::PageDown);
    rt.frame(1.0 / 60.0);
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

#[test]
fn in_single_page_down_and_up_scroll_60_points_within_the_page_and_turn_it_at_its_edges() {
    let mut rt = single_page_zoomed_in();
    press(&mut rt, Key::Down, 1);
    assert_shows(&rt, 0, PAD - 360.0, 100.0, "Down scrolls");
    press(&mut rt, Key::Up, 6);
    assert_shows(&rt, 0, PAD, 100.0, "Up scrolls to the top");
    press(&mut rt, Key::Up, 1);
    assert_shows(&rt, 0, PAD, 100.0, "Up at the top of the first page");

    // (1584 + 2 * 20 - 776) / 60: 14 presses and a short one to the bottom.
    press(&mut rt, Key::Down, 14);
    assert_shows(&rt, 0, PAD - 840.0, 100.0, "Down scrolls to near the bottom");
    press(&mut rt, Key::Down, 1);
    let bottom = top_at_bottom(&rt, 0);
    assert_shows(&rt, 0, bottom, 100.0, "Down stops at the bottom");
    press(&mut rt, Key::Down, 1);
    assert_shows(&rt, 1, PAD, 100.0, "Down at the bottom turns to the next page's top");
    press(&mut rt, Key::Up, 1);
    assert_shows(&rt, 0, bottom, 100.0, "Up at the top turns to the previous page's bottom");

    key(&mut rt, Key::End);
    press(&mut rt, Key::Down, 20);
    let bottom = top_at_bottom(&rt, 2);
    assert_shows(&rt, 2, bottom, 100.0, "Down at the bottom of the last page");
}

#[test]
fn in_single_page_each_key_press_acts_on_its_own() {
    let mut rt = single_page_zoomed_in();
    for _ in 0..3 {
        key(&mut rt, Key::Down);
    }
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 0, PAD - 480.0, 100.0, "three Downs in one frame");

    // Pages that fit the window: each press is a turn, without waiting for the last one.
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    for k in [Key::Down, Key::Down, Key::Up] {
        key(&mut rt, k);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

#[test]
fn in_continuous_page_down_page_up_down_and_up_scroll_as_before() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    for (k, y) in
        [(Key::PageDown, 0.9 * v[3]), (Key::Down, 0.9 * v[3] + 60.0), (Key::Up, 0.9 * v[3]), (Key::PageUp, 0.0)]
    {
        let what = format!("{k:?}");
        key(&mut rt, k);
        settle(&mut rt);
        assert!((rt.state.scroll.get()[1] - y).abs() < 0.5, "{what} scrolls to {y}: {:?}", rt.state.scroll.get());
    }
}

#[test]
fn next_page_twice_in_a_row_moves_two_pages() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 2);
    // The last page is short, so the view stops at the end with it in the upper part.
    let top = drawn(&rt, 2)[1];
    let v = rect(&rt, "viewport");
    assert!(top >= v[1] && top < v[1] + v[3] / 3.0, "page 3 shows at the top: {top} in {v:?}");
}

#[test]
fn in_single_page_page_up_and_page_down_do_nothing_past_the_first_and_last_page() {
    let mut rt = single_page_zoomed_in();
    key(&mut rt, Key::PageUp);
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 0, PAD - 300.0, 100.0, "PageUp on the first page");
    key(&mut rt, Key::End);
    key(&mut rt, Key::Down);
    settle(&mut rt);
    let top = drawn(&rt, 2)[1] - rect(&rt, "viewport")[1];
    key(&mut rt, Key::PageDown);
    rt.frame(1.0 / 60.0);
    assert_shows(&rt, 2, top, 100.0, "PageDown on the last page");
}

#[test]
fn switching_view_mode_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(copied(&mut rt), "template");
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(copied(&mut rt), "template");
}

#[test]
fn a_pan_in_single_page_stops_at_the_pages_edges_with_pad_around_it_and_never_turns_the_page() {
    let mut rt = app();
    key(&mut rt, Key::Right);
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);

    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    let page = drawn(&rt, 1);
    assert!(
        (page[0] - (v[0] + PAD)).abs() < 0.5 && (page[1] - (v[1] + PAD)).abs() < 0.5,
        "PAD at the top left: {page:?} in {v:?}"
    );
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));

    drag(&mut rt, mid, &[(mid.0 - 5000.0, mid.1 - 5000.0)]);
    let page = drawn(&rt, 1);
    let (right, bottom) = (page[0] + page[2], page[1] + page[3]);
    assert!(
        (right + PAD - (v[0] + v[2])).abs() < 0.5 && (bottom + PAD - (v[1] + v[3])).abs() < 0.5,
        "PAD at the bottom right: {page:?} in {v:?}"
    );
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![1], "2 / 3".into()));
}

#[test]
fn a_select_drag_in_single_page_autoscrolls_to_the_pages_edge_and_no_further() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    key(&mut rt, Key::Home);
    rt.frame(1.0 / 60.0);
    let v = rect(&rt, "viewport");
    let (first, _) = find(&rt, 0, "This is the first column");
    let (x, y) = over_glyph(&rt, 0, first, 0.1);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    // Far below the view, held there for 5 s.
    rt.pointer_move(x, v[1] + v[3] + 200.0);
    for _ in 0..300 {
        rt.frame(1.0 / 60.0);
    }
    let page = drawn(&rt, 0);
    assert!((page[1] + page[3] + PAD - (v[1] + v[3])).abs() < 0.5, "at the page's bottom: {page:?} in {v:?}");
    assert_eq!((drawn_pages(&rt), shown_text(&rt, "pageno")), (vec![0], "1 / 3".into()));
    rt.pointer_up(x, v[1] + v[3] + 200.0);
    rt.frame(1.0 / 60.0);
    assert!(copied(&mut rt).starts_with("This is the first column"), "it selected down the page");
}

#[test]
fn in_single_page_shift_click_after_a_page_turn_extends_the_selection_across_pages() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    let (first, _) = find(&rt, 0, "template");
    let at = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, at, 2);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    let (first, n) = find(&rt, 1, "2 Second Page");
    let at = over_glyph(&rt, 1, first + n - 1, 0.9);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods { shift: true, ..Mods::default() }));
    rt.frame(1.0); // a new click run
    click(&mut rt, at, 1);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    let text = copied(&mut rt);
    assert!(text.starts_with("template.\nThe left column ends") && text.ends_with("2 Second Page"), "{text:?}");
}

#[test]
fn in_single_page_ctrl_a_and_ctrl_c_copy_the_whole_document() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(
        all.starts_with("Viewer Test Document")
            && all.contains("2 Second Page")
            && all.trim_end().ends_with("9813083220"),
        "{all:?}"
    );
}

#[test]
fn fit_page_follows_the_window_and_fits_the_widest_page_in_a_narrow_one() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::End);
    resize(&mut rt, 600.0, WINDOW.1);
    // Fit width (600 - 2 * 20) / 792 is now the lower one: the landscape page fills the width.
    assert!((rt.state.zoom - 0.707).abs() < 0.001, "{}", rt.state.zoom);
    let page = drawn(&rt, 2);
    assert!((page[2] - (600.0 - 2.0 * PAD)).abs() < 1.0, "{page:?}");
    assert_centered(page, rect(&rt, "viewport"));
    // Fit page, neither Fit width nor Fit height (their buttons are in the More menu here).
    assert_eq!(rt.state.fit, Some(Fit::Page));

    resize(&mut rt, WINDOW.0, 620.0);
    // Fit height (620 - 44 - 2 * 20) / 792.
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    assert_centered(drawn(&rt, 2), rect(&rt, "viewport"));
}

#[test]
fn fit_width_and_fit_height_follow_the_window_in_single_page_too() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    click_on(&mut rt, "fitwidth");
    resize(&mut rt, 840.0, WINDOW.1);
    assert!((rt.state.zoom - 1.010).abs() < 0.001, "{}", rt.state.zoom);
    click_on(&mut rt, "fitheight");
    resize(&mut rt, 840.0, 620.0);
    assert!((rt.state.zoom - 0.677).abs() < 0.001, "{}", rt.state.zoom);
    assert_eq!(pressed_fits(&rt), (false, true));
}

#[test]
fn without_a_document_there_are_no_view_mode_buttons() {
    let rt = empty_app();
    assert!(tool_button(&rt, "continuous").is_none() && tool_button(&rt, "singlepage").is_none());
}

#[test]
fn the_view_mode_buttons_follow_the_tool_buttons_after_a_gap_and_have_tooltips() {
    let mut rt = app();
    let select = rt.presented("select").expect("drawn").0;
    let continuous = rt.presented("continuous").expect("drawn").0;
    let single = rt.presented("singlepage").expect("drawn").0;
    let prev = rt.presented("prev").expect("drawn").0;
    assert!(continuous[0] > select[0] + select[2] + 4.0, "a gap after the tools: {select:?} {continuous:?}");
    assert!(
        single[0] >= continuous[0] + continuous[2] - 0.5 && prev[0] > single[0] + single[2] + 4.0,
        "{continuous:?} {single:?} {prev:?}"
    );
    for (key, tip) in [("continuous", "Continuous"), ("singlepage", "Single page")] {
        let [x, y, w, h] = rt.presented(key).expect("drawn").0;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on {key}");
    }
}

#[test]
fn single_page_has_the_neighboring_pages_rendered_ahead() {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    // Rendered at Fit page, not still at the Fit width they had in Continuous.
    let s = &rt.state;
    for page in [0, 2] {
        let have = s.doc.as_ref().unwrap().pages[page].rendered_scale();
        assert!((have - s.zoom * 2.0).abs() / (s.zoom * 2.0) < 0.15, "page {page} ready at {}: {have}", s.zoom * 2.0);
    }
    key(&mut rt, Key::Right);
    rt.frame(1.0 / 60.0);
    assert_eq!(drawn_pages(&rt), [2]);
}
