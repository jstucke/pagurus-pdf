//! App tests for selecting text with the pointer and Ctrl+A, and copying it.

use super::*;

#[test]
fn dragging_selects_and_ctrl_c_copies() {
    let mut rt = app();
    // From "This" to the end of "them." three lines down.
    let (first, n) = find(
        &rt,
        0,
        "This is the first column of the test document. It wraps over several lines so that a drag can select across them.",
    );
    let (x0, y0) = over_glyph(&rt, 0, first, 0.1);
    let (x1, y1) = over_glyph(&rt, 0, first + n - 1, 0.9);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move((x0 + x1) / 2.0, y1);
    rt.pointer_move(x1, y1);
    rt.pointer_up(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        copied(&mut rt),
        "This is the first column of the test\ndocument. It wraps over several lines so\nthat a drag can select across them."
    );
}

#[test]
fn double_click_selects_a_word() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let (x, y) = over_glyph(&rt, 0, first + 2, 0.5);
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(copied(&mut rt), "template");
}

#[test]
fn on_a_page_turned_sideways_a_double_click_selects_a_word() {
    let mut rt = app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    let (first, _) = find(&rt, 2, "Conclusions");
    let word = over_glyph(&rt, 2, first + 3, 0.5);
    click(&mut rt, word, 2);
    assert_eq!(copied(&mut rt), "Conclusions");
}

#[test]
fn select_all_copies_every_page_in_reading_order() {
    let mut rt = app();
    rt.key(KeyEvent { key: Key::Command('a'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    let at = |needle: &str| all.find(needle).unwrap_or_else(|| panic!("{needle:?} in {all:?}"));
    let order = [
        at("Viewer Test Document"),
        at("The left column ends with this line."),
        at("The second column starts here"),
        at("2 Second Page"),
        at("3 Conclusions"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "columns, then pages, in order: {order:?}");
    assert!(all.trim_end().ends_with("9813083220"), "ends with the last reference: {:?}", &all[all.len() - 80..]);
}

#[test]
fn double_and_triple_click_on_the_right_half_of_the_last_letter() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "template");
    let at = over_glyph(&rt, 0, first + n - 1, 0.9);
    click(&mut rt, at, 2);
    assert_eq!(copied(&mut rt), "template", "double click on the right of the final 'e'");

    let (first, n) = find(&rt, 0, "that a drag can select across them.");
    rt.frame(1.0); // a new click run
    let at = over_glyph(&rt, 0, first + n - 1, 0.9);
    click(&mut rt, at, 3);
    assert_eq!(copied(&mut rt), "that a drag can select across them.", "triple click at the line's end");
}

#[test]
fn copy_skips_a_page_whose_text_failed_instead_of_extracting_it_again() {
    let mut rt = app();
    {
        let page = &mut rt.state.doc.as_mut().unwrap().pages[1];
        page.text = None;
        page.text_failed = true;
    }
    command(&mut rt, 'a');
    rt.frame(1.0 / 60.0);
    let all = copied(&mut rt);
    assert!(all.contains("Viewer Test Document") && all.contains("3 Conclusions"), "{all:?}");
    assert!(!all.contains("Second Page"), "the failed page is skipped: {all:?}");
    assert!(rt.state.doc.as_ref().unwrap().pages[1].text.is_none(), "and not extracted again");
}
