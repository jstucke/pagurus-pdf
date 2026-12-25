//! App tests for what's left of a gesture on the pages, a card or the wheel's travel as another
//! document opens (as the Open dialog's answer or a signed copy can make it, with the pointer
//! held): nothing.

use super::comments::{card, click_comment};
use super::*;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Presses `button` at `from`, moves it to `to` and keeps it held.
fn hold(rt: &mut Runtime<State>, button: PointerButton, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_move(from.0, from.1);
    rt.frame(1.0 / 60.0);
    rt.button_down(from.0, from.1, button);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(to.0, to.1);
    rt.frame(1.0 / 60.0);
}

/// Moves the held `button` to `to` and releases it there.
fn go_on_and_release(rt: &mut Runtime<State>, button: PointerButton, to: (f32, f32)) {
    rt.pointer_move(to.0, to.1);
    rt.frame(1.0 / 60.0);
    rt.button_up(to.0, to.1, button);
    settle(rt);
}

#[test]
fn a_select_drag_under_way_selects_nothing_in_the_document_that_opens() {
    let mut rt = app();
    let (from, to) = (over_glyph(&rt, 0, 0, 0.5), over_glyph(&rt, 0, 8, 0.5));
    hold(&mut rt, PointerButton::Primary, from, to);
    assert!(rt.state.per_doc.sel.is_some(), "selecting");
    open_document(&mut rt, Path::new(SAMPLE));
    let on = over_glyph(&rt, 0, 4, 0.5);
    rt.pointer_move(on.0, on.1);
    rt.frame(1.0 / 60.0);
    let end = over_glyph(&rt, 0, 12, 0.5);
    go_on_and_release(&mut rt, PointerButton::Primary, end);
    assert_eq!(rt.state.per_doc.sel, None);
    // The next drag selects as ever.
    drag(&mut rt, from, &[to]);
    assert!(rt.state.per_doc.sel.is_some());
}

#[test]
fn a_pan_under_way_leaves_the_document_that_opens_at_its_top() {
    let mut rt = app();
    let v = rect(&rt, "viewport");
    let (x, y) = (v[0] + v[2] / 2.0, v[1] + v[3] - 50.0);
    hold(&mut rt, PointerButton::Middle, (x, y), (x, y - 200.0));
    assert!(rt.state.panning() && rt.state.scroll.get()[1] > 0.0, "panning");
    open_document(&mut rt, Path::new(SAMPLE));
    rt.pointer_move(x, y - 250.0);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.cursor(), Cursor::Grabbing);
    go_on_and_release(&mut rt, PointerButton::Middle, (x, y - 300.0));
    assert_eq!(rt.state.scroll.get(), [0.0, 0.0]);
}

#[test]
fn a_link_pressed_before_another_document_opens_isnt_followed_in_it() {
    let mut rt = app();
    let at = over_link(&rt, TO_PAGE_2, 0.5);
    hold(&mut rt, PointerButton::Primary, at, at);
    open_document(&mut rt, Path::new(SAMPLE));
    assert_eq!(over_link(&rt, TO_PAGE_2, 0.5), at, "a link under the pointer in this one too");
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3");
    // A click there follows it.
    click_link(&mut rt, TO_PAGE_2);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
}

#[test]
fn the_wheels_travel_toward_a_page_turn_starts_over_in_the_document_that_opens() {
    let mut rt = single_page();
    precise_settled(&mut rt, -NOTCH / 2.0);
    open_document(&mut rt, Path::new(SAMPLE));
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 0, "half a notch in this document");
    precise_settled(&mut rt, -NOTCH / 2.0);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn typing_in_a_card_as_another_document_opens_goes_nowhere_in_it() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, 0);
    let text = card(&rt).expect("a card").1;
    type_key(&mut rt, "Late", Mods::default());
    // Without the question about unsaved changes, as a signed copy opens.
    open_document(&mut rt, Path::new(COMMENTS));
    assert_eq!(card(&rt), None);
    let field = &rt.state.per_doc.card_text;
    assert!(!field.focused && field.text.is_empty(), "the field is a new one: {:?}", field.text);
    type_key(&mut rt, "Later", Mods::default());
    settle(&mut rt);
    assert!(!rt.state.dirty() && !rt.state.can_undo());
    click_comment(&mut rt, 0, 0);
    assert_eq!(card(&rt).expect("a card").1, text, "the comment's own text");
}
