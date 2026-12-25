//! App tests for the Hand and Select tools: choosing one with its button or key, what a drag does with
//! each, the Hand tool while Space is held, and panning with the middle button.

use super::*;

/// Which tool's button the toolbar shows pressed.
fn pressed_tool(rt: &Runtime<State>) -> &'static str {
    let hand = tool_button(rt, "hand").expect("hand tool button").1;
    let select = tool_button(rt, "select").expect("select tool button").1;
    match (hand, select) {
        (true, false) => "hand",
        (false, true) => "select",
        other => panic!("exactly one tool button pressed: (hand, select) = {other:?}"),
    }
}

#[test]
fn the_viewer_starts_with_the_select_tool() {
    let rt = app();
    assert_eq!(pressed_tool(&rt), "select");
    assert_eq!(tool_button(&rt, "hand").unwrap().0, "Hand tool (H)");
    assert_eq!(tool_button(&rt, "select").unwrap().0, "Select tool (V)");
}

#[test]
fn the_toolbar_buttons_choose_the_tool() {
    let mut rt = app();
    click_on(&mut rt, "hand");
    assert_eq!(pressed_tool(&rt), "hand");
    click_on(&mut rt, "select");
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn the_tool_buttons_have_tooltips_naming_the_tool_and_its_key() {
    let mut rt = app();
    for (key, tip) in [("hand", "Hand tool (H)"), ("select", "Select tool (V)")] {
        let [x, y, w, h] = rt.presented(key).expect("drawn").0;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on {key}");
    }
}

#[test]
fn h_and_v_choose_the_tool() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(pressed_tool(&rt), "hand");
    type_key(&mut rt, "v", Mods::default());
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn h_and_v_with_a_modifier_leave_the_tool_alone() {
    let mut rt = app();
    type_key(&mut rt, "H", Mods { shift: true, ..Mods::default() });
    type_key(&mut rt, "h", Mods { alt: true, ..Mods::default() });
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn without_a_document_there_are_no_tool_buttons_and_h_does_nothing() {
    let mut rt = empty_app();
    assert!(tool_button(&rt, "hand").is_none() && tool_button(&rt, "select").is_none());
    type_key(&mut rt, "h", Mods::default());
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn the_tool_stays_when_another_document_is_opened() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
}

#[test]
fn with_the_hand_tool_a_drag_on_a_page_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(copied(&mut rt), "template", "switching tools keeps the selection");

    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x1, y1);
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0); // a new click run
    click(&mut rt, (x0, y0), 1);
    assert_eq!(copied(&mut rt), "template", "neither the drag nor the click selected");

    type_key(&mut rt, "v", Mods::default());
    assert_eq!(copied(&mut rt), "template", "and switching back keeps it too");
}

#[test]
fn a_hand_drag_moves_the_pages_with_the_pointer() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let before = drawn(&rt, 0);
    let (x, y) = (v[0] + v[2] / 2.0, v[1] + v[3] - 100.0);
    drag(&mut rt, (x, y), &[(x, y - 50.0), (x, y - 230.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 230.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
    assert_eq!(after[0], before[0], "and not sideways");
}

#[test]
fn the_hand_tool_shows_an_open_hand_and_a_closed_one_while_panning() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    let on_gray = (page[0] - 30.0, on_page.1);
    for (x, y) in [on_page, on_gray] {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.cursor(), Cursor::Grab, "over ({x}, {y})");
    }
    let (x, y) = on_page;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "while panning");
    rt.pointer_up(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grab, "after the pan");
}

#[test]
fn with_the_hand_tool_double_and_triple_clicks_keep_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    type_key(&mut rt, "h", Mods::default());
    let (first, _) = find(&rt, 0, "that a drag can select across them.");
    let other = over_glyph(&rt, 0, first + 2, 0.5);
    for times in [2, 3] {
        rt.frame(1.0); // a new click run
        click(&mut rt, other, times);
        assert_eq!(copied(&mut rt), "template", "after {times} clicks");
    }
}

#[test]
fn with_the_hand_tool_ctrl_a_ctrl_c_and_esc_work() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.starts_with("Viewer Test Document") && all.trim_end().ends_with("9813083220"), "{all:?}");
    key(&mut rt, Key::Escape);
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "", "Esc cleared the selection");
}

#[test]
fn a_drag_keeps_the_tool_it_started_with() {
    let mut rt = app();
    // A pan that sees V mid-drag keeps panning and selects nothing.
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, _) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    type_key(&mut rt, "v", Mods::default());
    rt.pointer_move(x0, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x1, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x1, y0 - 100.0);
    rt.frame(1.0 / 60.0);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 100.0)).abs() < 0.5, "kept panning: {before:?} -> {after:?}");
    assert_eq!(copied(&mut rt), "", "and selected nothing");

    // A select drag that sees H mid-drag keeps selecting.
    rt.frame(1.0); // a new click run
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    type_key(&mut rt, "h", Mods::default());
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "the I-beam until the release");
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");
}

#[test]
fn with_the_hand_tool_the_open_hand_shows_below_a_document_shorter_than_the_view() {
    let mut rt = app();
    for _ in 0..10 {
        command(&mut rt, '-');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let doc = rt.presented("doc").expect("doc drawn").0;
    let last = drawn(&rt, rt.state.doc.as_ref().unwrap().pages.len() - 1);
    assert!(last[1] + last[3] + PAD < v[1] + v[3] - 40.0, "the pages end above the view's bottom: {last:?} in {v:?}");
    let below = (v[0] + v[2] / 2.0, v[1] + v[3] - 20.0);
    assert_eq!(cursor_at(&mut rt, below), Cursor::Grab, "below the pages ({doc:?} in {v:?})");
}

#[test]
fn a_hand_drag_on_the_gray_background_pans_too() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    // Left of the first page, which is narrower than the widest one.
    let (x, y) = (before[0] - 30.0, before[1] + before[3] / 2.0);
    drag(&mut rt, (x, y), &[(x, y - 120.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 120.0)).abs() < 0.5, "{before:?} -> {after:?}");
}

#[test]
fn a_hand_drag_pans_sideways_and_stops_at_the_documents_edges() {
    let mut rt = app();
    for _ in 0..3 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    let doc = |rt: &Runtime<State>| rt.presented("doc").expect("doc drawn").0;

    let before = doc(&rt);
    drag(&mut rt, mid, &[(mid.0 + 40.0, mid.1 + 30.0)]);
    let after = doc(&rt);
    assert!(
        (after[0] - before[0] - 40.0).abs() < 0.5 && (after[1] - before[1] - 30.0).abs() < 0.5,
        "{before:?} -> {after:?}"
    );

    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    let start = doc(&rt);
    assert!(
        (start[0] - v[0]).abs() < 0.5 && (start[1] - v[1]).abs() < 0.5,
        "stops at the top left: {start:?} in {v:?}"
    );
    // Pushing on against the edge doesn't store up travel: dragging back moves at once.
    drag(&mut rt, mid, &[(mid.0 + 100.0, mid.1 + 100.0)]);
    drag(&mut rt, mid, &[(mid.0 - 40.0, mid.1 - 30.0)]);
    let back = doc(&rt);
    assert!(
        (back[0] - start[0] + 40.0).abs() < 0.5 && (back[1] - start[1] + 30.0).abs() < 0.5,
        "{start:?} -> {back:?}"
    );

    drag(&mut rt, mid, &[(mid.0 - 50000.0, mid.1 - 50000.0)]);
    let end = doc(&rt);
    let (right, bottom) = (end[0] + end[2], end[1] + end[3]);
    assert!(
        (right - (v[0] + v[2])).abs() < 0.5 && (bottom - (v[1] + v[3])).abs() < 0.5,
        "stops at the bottom right: {end:?} in {v:?}"
    );
}

#[test]
fn holding_space_makes_the_hand_tool_current_until_it_is_released() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    assert_eq!(cursor_at(&mut rt, on_page), Cursor::Grab);
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
    assert_ne!(cursor_at(&mut rt, on_page), Cursor::Grab);
}

#[test]
fn space_pressed_during_a_select_drag_lets_it_select_and_the_next_press_pans() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    space_down(&mut rt);
    assert_eq!(rt.cursor(), Cursor::Text, "the I-beam stays during the select drag");
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "still the I-beam");
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grab, "the open hand once the drag ends");
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");

    rt.frame(1.0); // a new click run
    let before = drawn(&rt, 0);
    drag(&mut rt, (x1, y1), &[(x1, y1 - 80.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 80.0)).abs() < 0.5, "the next press pans: {before:?} -> {after:?}");
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.", "and keeps the selection");
}

#[test]
fn space_released_during_a_pan_lets_it_finish_and_then_the_select_tool_is_back() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    let (x, y) = (v[0] + v[2] / 2.0, v[1] + v[3] - 100.0);
    let before = drawn(&rt, 0);
    space_down(&mut rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 50.0);
    rt.frame(1.0 / 60.0);
    space_up(&mut rt);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "still panning");
    rt.pointer_move(x, y - 150.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y - 150.0);
    rt.frame(1.0 / 60.0);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 150.0)).abs() < 0.5, "the pan went on to the release: {before:?} -> {after:?}");
    assert_eq!(pressed_tool(&rt), "select");
    assert_ne!(rt.cursor(), Cursor::Grab, "no hand after the release");
}

#[test]
fn with_the_hand_tool_chosen_holding_space_changes_nothing() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand", "releasing Space doesn't switch to the Select tool");
}

#[test]
fn losing_window_focus_while_space_is_held_brings_the_chosen_tool_back() {
    let mut rt = app();
    space_down(&mut rt);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn losing_window_focus_mid_pan_ends_the_pan() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let (x, y) = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    space_down(&mut rt);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    // The release went to the other window; back here, the pointer just moves.
    assert_ne!(cursor_at(&mut rt, (x, y - 60.0)), Cursor::Grabbing, "no pan left over");
    let before = drawn(&rt, 0);
    rt.pointer_move(x, y - 120.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(drawn(&rt, 0), before, "moving the pointer doesn't pan");
}

#[test]
fn a_space_tap_changes_neither_the_scroll_offset_nor_the_tool() {
    let mut rt = app();
    let before = drawn(&rt, 0);
    space_down(&mut rt);
    space_up(&mut rt);
    settle(&mut rt);
    assert_eq!(drawn(&rt, 0), before, "Space doesn't scroll");
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn key_repeat_while_space_is_held_is_one_press() {
    let mut rt = app();
    space_down(&mut rt);
    for _ in 0..5 {
        rt.repeat_key(space());
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select", "one release ends the hold");
}

#[test]
fn space_after_clicking_a_tool_button_still_holds_the_hand_tool() {
    let mut rt = app();
    click_on(&mut rt, "hand");
    click_on(&mut rt, "select");
    space_down(&mut rt);
    assert_eq!(pressed_tool(&rt), "hand");
    space_up(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn space_with_a_modifier_leaves_the_tool_alone() {
    let mut rt = app();
    let page = drawn(&rt, 0);
    let on_page = (page[0] + page[2] / 2.0, page[1] + page[3] / 2.0);
    // Ctrl+Space switches input methods; none of these is a Space hold.
    for mods in [
        Mods { ctrl: true, ..Mods::default() },
        Mods { alt: true, ..Mods::default() },
        Mods { cmd: true, ..Mods::default() },
        Mods { logo: true, ..Mods::default() },
        Mods { shift: true, ..Mods::default() },
    ] {
        rt.key(KeyEvent { key: Key::Text(" ".into()), mods });
        rt.frame(1.0 / 60.0);
        assert_eq!(pressed_tool(&rt), "select", "{mods:?}");
        assert_ne!(cursor_at(&mut rt, on_page), Cursor::Grab, "{mods:?}");
    }
}

#[test]
fn without_a_document_space_does_nothing() {
    let mut rt = empty_app();
    space_down(&mut rt);
    drop_sample(&mut rt);
    assert_eq!(pressed_tool(&rt), "select");
}

#[test]
fn with_the_select_tool_a_middle_drag_pans_and_keeps_the_selection() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    let before = drawn(&rt, 0);
    // Across a line of text, which a select drag would select.
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, _) = over_glyph(&rt, 0, first + n - 1, 0.9);
    middle_drag(&mut rt, (x0, y0), &[(x0, y0 - 60.0), (x1, y0 - 150.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 150.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
    assert_eq!(after[0], before[0], "and not sideways");
    assert_eq!(copied(&mut rt), "template", "the selection stayed");
}

#[test]
fn with_the_hand_tool_a_middle_drag_pans_the_same_way() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let (x, y) = (before[0] + before[2] / 2.0, before[1] + before[3] / 2.0);
    middle_drag(&mut rt, (x, y), &[(x, y - 50.0), (x, y - 230.0)]);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 230.0)).abs() < 0.5, "{before:?} -> {after:?}");
}

#[test]
fn a_middle_pan_shows_the_closed_hand_and_a_primary_drag_still_selects_after_it() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "This is the first column of the test document.");
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    rt.pointer_move(x0, y0);
    rt.button_down(x0, y0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x0, y0 - 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Grabbing, "while panning");
    rt.pointer_move(x0, y0);
    rt.frame(1.0 / 60.0);
    rt.button_up(x0, y0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Text, "back over the text after the pan");

    rt.frame(1.0); // a new click run
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    drag(&mut rt, (x0, y0), &[(x1, y1)]);
    assert_eq!(copied(&mut rt), "This is the first column of the test\ndocument.");
}
