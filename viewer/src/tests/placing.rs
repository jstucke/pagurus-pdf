//! App tests for "Sign…" in the toolbar and placing mode (see the glossary): where the document
//! can be signed, choosing the place with a box, a click or an empty signature field; what the
//! pages do meanwhile; and why it can't be, where it can't.

use pdfcore::SignaturePlace;
use rune::accesskit::Role;

use super::comments::{click_comment, over_comment, tooltip_at};
use super::edits::{press, toolbar_button, undo_key};
use super::mark_control::right_click;
use super::marks::{comments_doc, select_on};
use super::read_only::{description, menu_entries};
use super::save::TempDir;
use super::signature_on_page::over_spot;
use super::signatures::{FORM, TWICE, list_has_keys, on_signatures, shown};
use super::*;
use crate::sidebar::SidebarTab;
use crate::signature_list::RowId;

const FIELDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field.pdf");
/// Certified allowing to fill in forms and sign: only in its empty fields.
const FIELDS_ONLY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-certified.pdf");
/// A form whose fields Acrobat builds from its template: the same, in its one field.
const FROM_TEMPLATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-xfa.pdf");
const FINAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-certified-final.pdf");
const UNSUPPORTED_FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-unsupported.pdf");
const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted.pdf");
/// Signed and encrypted, its permissions allowing to sign only in empty fields: it has none.
const NO_FIELDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-encrypted.pdf");

const HINT: &str = "Drag a box for your signature, click an empty signature field, or click anywhere to sign without \
                    a visible one · Esc cancels";
const ONLY_FIELDS: &str = "This document only allows signing its empty signature fields";

#[test]
fn sign_is_in_the_toolbar_after_print() {
    let rt = app();
    assert_eq!(toolbar_button(&rt, "sign"), (Role::Button, "Sign…".to_string(), false));
    let left = |key: &str| rt.presented(key).expect("drawn").0[0];
    assert!(left("print") < left("sign") && left("sign") < left("undo"));
    assert!(empty_app().presented("sign").is_none(), "nothing to sign without a document");
}

#[test]
fn where_the_document_cant_be_signed_the_button_is_disabled_and_says_why() {
    for (path, why) in [
        (FINAL, "The certifying signature doesn't allow more signatures"),
        (FORM, "Forms shown in the form view can't be signed yet"),
        (UNSUPPORTED_FORM, "The pages of this form aren't shown"),
        (ENCRYPTED, "The document's permissions don't allow signing"),
        (NO_FIELDS, ONLY_FIELDS),
    ] {
        let mut rt = app_on(path);
        assert_eq!(toolbar_button(&rt, "sign"), (Role::Button, "Sign…".to_string(), true), "{path}");
        assert_eq!(description(&rt, "sign").as_deref(), Some(why), "{path}");
        press(&mut rt, "sign");
        rt.update(|s, tx| s.press_sign(tx));
        settle(&mut rt);
        assert!(!rt.state.is_placing() && rt.state.signing_place().is_none(), "{path}");
        // And in the More menu.
        resize(&mut rt, 480.0, WINDOW.1);
        press(&mut rt, "more");
        let entry = menu_entries(&rt).into_iter().find(|(label, _, _)| label == "Sign…");
        assert_eq!(entry, Some(("Sign…".to_string(), Some(why.to_string()), true)), "{path}");
    }
}

/// The viewer on `path` in placing mode.
fn placing_on(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    press(&mut rt, "sign");
    assert!(rt.state.is_placing());
    rt
}

/// What the hint bar says, if it shows.
fn hint(rt: &Runtime<State>) -> Option<String> {
    overlay(rt, "placing-bar").map(|_| overlay_texts(rt, "placing-bar").join(" "))
}

/// The place signing was asked for, placing mode having ended, its box's numbers rounded to
/// points: the page, and left, top, right and bottom.
fn visible(rt: &Runtime<State>) -> (usize, [i32; 4]) {
    assert!(!rt.state.is_placing(), "a chosen place ends placing mode");
    match rt.state.signing_place() {
        Some(&SignaturePlace::Visible { page, rect: r }) => (page, [r.x0, r.y0, r.x1, r.y1].map(|v| v.round() as i32)),
        place => panic!("not in a visible new field: {place:?}"),
    }
}

/// Is nothing chosen, and placing mode still on?
fn still_placing(rt: &Runtime<State>) -> bool {
    rt.state.is_placing() && rt.state.signing_place().is_none()
}

/// Presses at page point `from` of page 1 and moves to `to`, without a release; returns where the
/// pointer is, in window points.
fn hold_drag(rt: &mut Runtime<State>, from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
    let (a, b) = (over_page(rt, 0, from.0, from.1), over_page(rt, 0, to.0, to.1));
    rt.pointer_move(a.0, a.1);
    rt.pointer_down(a.0, a.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(b.0, b.1);
    settle(rt);
    b
}

/// Presses Esc and lets go of it.
fn esc(rt: &mut Runtime<State>) {
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.key(esc.clone());
    rt.frame(1.0 / 60.0);
    rt.key_up(esc);
    settle(rt);
}

/// The box being dragged as it's drawn over page 1, in page points: left, top, right, bottom.
fn box_drawn(rt: &Runtime<State>) -> [i32; 4] {
    let [x, y, w, h] = rt.presented("placing-box").expect("the box").0;
    let ([px, py, ..], zoom) = (drawn(rt, 0), rt.state.zoom);
    [x - px, y - py, x + w - px, y + h - py].map(|v| (v / zoom).round() as i32)
}

/// A drag between page points `from` and `to` of `page`.
fn drag_on(rt: &mut Runtime<State>, page: usize, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (over_page(rt, page, from.0, from.1), over_page(rt, page, to.0, to.1));
    drag(rt, a, &[((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), b]);
    settle(rt);
}

#[test]
fn sign_turns_on_placing_mode_with_a_hint_above_the_signature_bar_and_off_again() {
    let mut rt = app_on(TWICE);
    assert_eq!(hint(&rt), None);
    press(&mut rt, "sign");
    assert_eq!(hint(&rt).as_deref(), Some(HINT));
    assert_eq!(rt.state.tool, Tool::Select, "on top of the tool");
    let bottom = |key: &str| rt.presented(key).map(|(r, ..)| r[1] + r[3]).expect("drawn");
    let top = |key: &str| rt.presented(key).map(|(r, ..)| r[1]).expect("drawn");
    assert!(bottom("toolbar") <= top("placing-bar") && bottom("placing-bar") <= top("signature-bar"));
    assert_eq!(tool_button(&rt, "sign"), Some(("Sign…".to_string(), true)), "drawn pressed");
    press(&mut rt, "sign");
    assert!(!rt.state.is_placing());
    assert_eq!(hint(&rt), None);
}

#[test]
fn the_more_menu_turns_on_placing_mode_and_the_keys_go_to_the_pages() {
    let mut rt = app();
    resize(&mut rt, 480.0, WINDOW.1);
    press(&mut rt, "more");
    press(&mut rt, "more-sign");
    assert!(rt.state.is_placing());
    space_down(&mut rt);
    settle(&mut rt);
    assert!(rt.state.space_held && !rt.state.overlays.more_menu);
    space_up(&mut rt);
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.is_placing());
}

#[test]
fn sign_takes_the_keys_from_a_list() {
    let mut rt = on_signatures(FIELDS);
    super::signatures::click_row(&mut rt, RowId::EmptyField(0), 1);
    assert!(list_has_keys(&rt));
    // Pressed by assistive technology, which leaves the focus where it is.
    rt.accessibility_action("sign", rune::accesskit::Action::Click, None);
    settle(&mut rt);
    assert!(rt.state.is_placing() && !list_has_keys(&rt));
}

#[test]
fn a_dragged_box_is_where_the_signature_shows_on_either_page_whichever_way_its_dragged() {
    for (from, to) in
        [((100.0, 300.0), (300.0, 400.0)), ((300.0, 400.0), (100.0, 300.0)), ((300.0, 300.0), (100.0, 400.0))]
    {
        for page in [0, 1] {
            // Page 2 is turned.
            let mut rt = placing_on(FIELDS);
            rt.update(|s, tx| s.go_to_page(page, tx));
            settle(&mut rt);
            drag_on(&mut rt, page, from, to);
            assert_eq!(visible(&rt), (page, [100, 300, 300, 400]), "{from:?} to {to:?}");
            assert_eq!(hint(&rt), None);
            assert!(rt.state.per_doc.sel.is_none(), "nothing selected");
        }
    }
}

#[test]
fn with_the_hand_tool_a_drag_draws_the_box_too() {
    let mut rt = placing_on(SAMPLE);
    type_key(&mut rt, "h", Mods::default());
    assert!(still_placing(&rt));
    let before = rt.state.scroll.get();
    drag_on(&mut rt, 0, (100.0, 300.0), (300.0, 400.0));
    assert_eq!(visible(&rt), (0, [100, 300, 300, 400]));
    assert_eq!(rt.state.scroll.get(), before);
}

#[test]
fn the_box_shows_while_its_dragged() {
    let mut rt = placing_on(SAMPLE);
    let (from, to) = (over_page(&rt, 0, 100.0, 300.0), over_page(&rt, 0, 300.0, 400.0));
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(from.0 + 2.0, from.1);
    settle(&mut rt);
    assert!(!shown(&rt, "placing-box"), "still a click");
    rt.pointer_move(to.0, to.1);
    settle(&mut rt);
    let [x, y, w, h] = rt.presented("placing-box").expect("the box").0;
    for (is, want) in [(x, from.0), (y, from.1), (x + w, to.0), (y + h, to.1)] {
        assert!((is - want).abs() < 1.0, "{:?}", [x, y, w, h]);
    }
    assert!(still_placing(&rt), "until the release");
    assert_eq!(rt.cursor(), Cursor::Crosshair);
    rt.pointer_up(to.0, to.1);
    settle(&mut rt);
    assert!(overlay(&rt, "placing-box").is_none());
    assert_eq!(visible(&rt), (0, [100, 300, 300, 400]));
}

#[test]
fn a_box_is_at_least_72_by_24_points_and_stays_on_its_page() {
    for (what, from, to, want) in [
        ("a short drag down right", (100.0, 300.0), (110.0, 305.0), [100, 300, 172, 324]),
        ("and up left", (300.0, 400.0), (290.0, 395.0), [228, 376, 300, 400]),
        ("at the page's right edge", (600.0, 400.0), (608.0, 404.0), [540, 400, 612, 424]),
        ("at its left edge", (20.0, 400.0), (10.0, 396.0), [0, 376, 72, 400]),
        ("past its right edge", (500.0, 400.0), (630.0, 500.0), [500, 400, 612, 500]),
        ("past its top left corner", (200.0, 100.0), (-30.0, -15.0), [0, 0, 200, 100]),
    ] {
        let mut rt = placing_on(SAMPLE);
        drag_on(&mut rt, 0, from, to);
        assert_eq!(visible(&rt), (0, want), "{what}");
    }
    // Page 2 of this document is turned: as it's seen.
    let mut rt = placing_on(FIELDS);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    drag_on(&mut rt, 1, (780.0, 300.0), (790.0, 301.0));
    assert_eq!(visible(&rt), (1, [720, 300, 792, 324]));
}

#[test]
fn a_box_grows_past_the_view_as_its_page_scrolls_and_stops_at_the_pages_edge() {
    let mut rt = placing_on(SAMPLE);
    let [x, y] = over_page(&rt, 0, 100.0, 300.0).into();
    let v = rect(&rt, "viewport");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    let below = (x + 200.0, v[1] + v[3] + 5.0);
    rt.pointer_move(below.0, below.1);
    for _ in 0..600 {
        rt.frame(1.0 / 60.0);
    }
    let page = drawn(&rt, 0);
    let bottom = page[1] + page[3];
    assert!((v[1]..=v[1] + v[3]).contains(&bottom), "scrolled to the page's end and no further: {bottom}");
    rt.pointer_up(below.0, below.1);
    settle(&mut rt);
    let (page, [left, top, _, bottom]) = visible(&rt);
    assert_eq!((page, left, top, bottom), (0, 100, 300, 792));
}

#[test]
fn a_click_signs_without_a_visible_signature_on_its_page() {
    let mut rt = placing_on(SAMPLE);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    let at = over_page(&rt, 1, 300.0, 400.0);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 1 }));
    assert!(!rt.state.is_placing());
}

#[test]
fn a_click_on_an_empty_field_signs_in_it_and_a_drag_from_it_draws_a_box() {
    let mut rt = placing_on(FIELDS);
    let at = over_spot(&rt, RowId::EmptyField(0));
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::EmptyField { field: "Buyer".into(), field_order: 0 }));
    assert!(!rt.state.is_placing());
    assert_eq!(hint(&rt), None);

    let mut rt = placing_on(FIELDS);
    drag_on(&mut rt, 0, (320.0, 210.0), (420.0, 300.0));
    assert_eq!(visible(&rt), (0, [320, 210, 420, 300]));
}

#[test]
fn signing_from_the_tab_ends_placing_mode() {
    let mut rt = on_signatures(FIELDS);
    press(&mut rt, "sign");
    rt.update(|s, tx| s.choose_signature_row(RowId::EmptyField(1), tx));
    settle(&mut rt);
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::EmptyField { field: "Witness".into(), field_order: 1 }));
    assert!(!rt.state.is_placing());
}

#[test]
fn a_press_beside_the_pages_does_nothing() {
    let mut rt = placing_on(SAMPLE);
    let gray = over_page(&rt, 0, -20.0, 300.0);
    assert_eq!(cursor_at(&mut rt, gray), Cursor::Default);
    click(&mut rt, gray, 1);
    let to = over_page(&rt, 0, 200.0, 400.0);
    drag(&mut rt, gray, &[to]);
    settle(&mut rt);
    // Between the pages too.
    let gap = over_page(&rt, 0, 300.0, 796.0);
    click(&mut rt, gap, 1);
    settle(&mut rt);
    assert!(still_placing(&rt));
    assert!(rt.state.per_doc.sel.is_none() && !shown(&rt, "placing-box"));
    assert_eq!(cursor_at(&mut rt, to), Cursor::Crosshair, "over a page");
}

#[test]
fn links_take_no_clicks_or_drags() {
    let mut rt = placing_on(SAMPLE);
    let at = over_link(&rt, 0, 0.5);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Crosshair);
    assert_eq!(super::tooltip_at(&mut rt, at), None);
    let page = rt.state.per_doc.page;
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 0 }));
    assert_eq!(rt.state.per_doc.page, page, "not followed");
    assert!(!dialog_open(&rt));
    let mut rt = placing_on(SAMPLE);
    drag(&mut rt, at, &[(at.0 + 40.0, at.1 + 40.0), (at.0 + 150.0, at.1 + 100.0)]);
    settle(&mut rt);
    assert_eq!(visible(&rt).0, 0);
}

#[test]
fn comments_take_no_clicks_and_open_no_menu_and_an_open_card_closes() {
    let mut rt = comments_doc();
    click_comment(&mut rt, 1, 0);
    assert!(rt.state.per_doc.card.is_some());
    press(&mut rt, "sign");
    assert_eq!(rt.state.per_doc.card, None);
    let at = over_comment(&rt, 1, 0, 0);
    assert_eq!(tooltip_at(&mut rt, at), None);
    right_click(&mut rt, at);
    assert!(rt.state.overlays.comment_menu.is_none());
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, None);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 1 }));
}

#[test]
fn signatures_take_no_clicks() {
    let mut rt = placing_on(FIELDS);
    let at = over_spot(&rt, RowId::Signature(0));
    assert_eq!(cursor_at(&mut rt, at), Cursor::Crosshair);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 0 }));
    assert!(!rt.state.sidebar_shown());
}

#[test]
fn scrolling_zooming_and_panning_work_while_placing() {
    let mut rt = placing_on(SAMPLE);
    let (x, y) = over_page(&rt, 0, 300.0, 500.0);
    let scroll = |rt: &Runtime<State>| rt.state.scroll.get()[1];
    middle_drag(&mut rt, (x, y), &[(x, y - 30.0), (x, y - 100.0)]);
    settle(&mut rt);
    assert!((scroll(&rt) - 100.0).abs() < 1.0, "the middle button pans");
    space_down(&mut rt);
    rt.frame(1.0 / 60.0);
    assert_eq!(cursor_at(&mut rt, (x, y)), Cursor::Grab);
    drag(&mut rt, (x, y), &[(x, y + 30.0), (x, y + 60.0)]);
    click(&mut rt, (x, y), 1);
    space_up(&mut rt);
    settle(&mut rt);
    assert!((scroll(&rt) - 40.0).abs() < 1.0, "so does Space");
    rt.wheel_event(WheelEvent::new(0.0, -60.0).at(x, y));
    settle(&mut rt);
    assert!(scroll(&rt) > 60.0, "the wheel scrolls");
    let zoom = rt.state.zoom;
    ctrl_wheel(&mut rt, x, y, 120.0);
    settle(&mut rt);
    assert!(rt.state.zoom > zoom);
    assert!(still_placing(&rt));
    assert_eq!(cursor_at(&mut rt, (x, y)), Cursor::Crosshair);
    drag_on(&mut rt, 0, (200.0, 400.0), (400.0, 450.0));
    assert_eq!(visible(&rt), (0, [200, 400, 400, 450]));
}

#[test]
fn esc_leaves_placing_mode_before_it_does_anything_else() {
    let mut rt = app_on(FIELDS);
    select_on(&mut rt, 0, "Signature fields");
    press(&mut rt, "sign");
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.is_placing() && rt.state.signing_place().is_none());
    assert!(rt.state.per_doc.sel.is_some(), "the selection stays");
    rt.repeat_key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_some(), "also while it's held");
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.per_doc.sel.is_none(), "the next one clears it");
    // Placing mode aside, a held Esc is as before.
    select_on(&mut rt, 0, "Signature fields");
    rt.repeat_key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_none());
}

#[test]
fn esc_in_a_list_leaves_placing_mode_and_not_the_list() {
    let mut rt = on_signatures(FIELDS);
    press(&mut rt, "sign");
    super::signatures::click_row(&mut rt, RowId::EmptyField(0), 1);
    assert!(list_has_keys(&rt) && rt.state.is_placing());
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.is_placing());
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Escape);
    assert!(!list_has_keys(&rt), "the next one leaves the list");
}

#[test]
fn esc_closes_a_menu_or_dialog_over_placing_mode_first() {
    let mut rt = app();
    resize(&mut rt, 480.0, WINDOW.1);
    press(&mut rt, "more");
    press(&mut rt, "more-sign");
    press(&mut rt, "more");
    let entry = menu_entries(&rt).into_iter().find(|(label, _, _)| label == "Sign…");
    assert_eq!(entry, Some(("Sign…".to_string(), None, false)));
    assert_eq!(super::toolbar_overflow::entry(&rt, "Sign…").and_then(|e| e.1), Some(true), "checked");
    esc(&mut rt);
    assert!(!rt.state.overlays.more_menu && rt.state.is_placing());
    rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
    command(&mut rt, 'w');
    settle(&mut rt);
    assert!(rt.state.dialog_open());
    esc(&mut rt);
    assert!(!rt.state.dialog_open() && rt.state.is_placing());
    esc(&mut rt);
    assert!(!rt.state.is_placing());
}

#[test]
fn esc_during_a_drag_drops_the_box_and_leaves_placing_mode() {
    for field in [false, true] {
        let mut rt = placing_on(FIELDS);
        let from = if field { over_spot(&rt, RowId::EmptyField(0)) } else { over_page(&rt, 0, 100.0, 300.0) };
        rt.pointer_move(from.0, from.1);
        rt.pointer_down(from.0, from.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(from.0 + 100.0, from.1 + 100.0);
        settle(&mut rt);
        assert!(shown(&rt, "placing-box"));
        esc(&mut rt);
        rt.pointer_move(from.0 + 120.0, from.1 + 100.0);
        rt.pointer_up(from.0 + 120.0, from.1 + 100.0);
        settle(&mut rt);
        assert!(!rt.state.is_placing() && rt.state.signing_place().is_none());
        assert!(overlay(&rt, "placing-box").is_none());
        assert!(rt.state.per_doc.sel.is_none());
    }
}

#[test]
fn where_only_empty_fields_can_be_signed_the_hint_says_so_and_the_page_takes_nothing_else() {
    let mut rt = placing_on(FIELDS_ONLY);
    assert_eq!(hint(&rt).as_deref(), Some(format!("{ONLY_FIELDS}: click one · Esc cancels").as_str()));
    let page = over_page(&rt, 0, 300.0, 400.0);
    assert_eq!(cursor_at(&mut rt, page), Cursor::Default, "nothing to place there");
    click(&mut rt, page, 1);
    drag_on(&mut rt, 0, (100.0, 300.0), (300.0, 400.0));
    drag_on(&mut rt, 0, (320.0, 210.0), (420.0, 300.0));
    assert!(still_placing(&rt));
    assert!(rt.state.per_doc.sel.is_none());
    let at = over_spot(&rt, RowId::EmptyField(0));
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::EmptyField { field: "Buyer".into(), field_order: 0 }));
    assert!(!rt.state.is_placing());
}

#[test]
fn a_form_acrobat_builds_from_its_template_is_signed_in_its_own_field_and_then_no_more() {
    let mut rt = placing_on(FROM_TEMPLATE);
    assert_eq!(hint(&rt).as_deref(), Some(format!("{ONLY_FIELDS}: click one · Esc cancels").as_str()));
    let page = over_page(&rt, 0, 300.0, 400.0);
    click(&mut rt, page, 1);
    assert!(still_placing(&rt));
    let at = over_spot(&rt, RowId::EmptyField(0));
    click(&mut rt, at, 1);
    settle(&mut rt);
    let place = SignaturePlace::EmptyField { field: "Form1[0].Approval[0]".into(), field_order: 0 };
    assert_eq!(rt.state.signing_place(), Some(&place));

    // Signed there, it has no field left, and "Sign…" says why it takes no other.
    let identity = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/test-signer-ec.p12")).unwrap();
    let identity = pdfcore::signing::p12::open(&identity, "test").unwrap();
    let details = pdfcore::SigningDetails {
        time: pdfcore::LocalTime { time: std::time::SystemTime::now(), utc_offset_minutes: 0 },
        reason: None,
        location: None,
        contact: None,
    };
    let base = std::sync::Arc::new(std::fs::read(FROM_TEMPLATE).unwrap());
    let dir = TempDir::new("placing-from-template");
    let path = dir.path("signed.pdf");
    std::fs::write(&path, pdfcore::sign(&base, "", &identity, &place, &details).unwrap().as_ref()).unwrap();
    let rt = app_on(path.to_str().unwrap());
    assert!(toolbar_button(&rt, "sign").2, "disabled");
    assert_eq!(
        description(&rt, "sign").as_deref(),
        Some("Acrobat wouldn't show a signature in this form outside its own signature fields")
    );
}

#[test]
fn where_only_empty_fields_can_be_signed_and_none_shows_sign_opens_the_tab_at_the_first() {
    // The same document, its fields without an area to see.
    let dir = TempDir::new("placing-unseen");
    let path = dir.path("unseen.pdf");
    let mut bytes = std::fs::read(FIELDS_ONLY).unwrap();
    for rect in ["[312 540 512 590]", "[100 72 150 272]"] {
        let at = bytes.windows(rect.len()).position(|w| w == rect.as_bytes()).expect("a field's /Rect");
        let hidden = format!("{:<1$}]", "[0 0 0 0", rect.len() - 1);
        bytes[at..at + rect.len()].copy_from_slice(hidden.as_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
    let mut rt = app_on(path.to_str().unwrap());
    assert_eq!(toolbar_button(&rt, "sign"), (Role::Button, "Sign…".to_string(), false));
    press(&mut rt, "sign");
    assert!(!rt.state.is_placing() && rt.state.signing_place().is_none());
    assert!(rt.state.sidebar_shown());
    assert_eq!(rt.state.sidebar_tab(), SidebarTab::Signatures);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::EmptyField(0)));
    assert!(list_has_keys(&rt) && shown(&rt, "empty-field0-sign"));
}

#[test]
fn an_edit_during_a_drag_drops_the_box_and_placing_goes_on() {
    let mut rt = app_on(SAMPLE);
    rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    press(&mut rt, "sign");
    let from = over_page(&rt, 0, 100.0, 300.0);
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(from.0 + 100.0, from.1 + 100.0);
    rt.frame(1.0 / 60.0);
    undo_key(&mut rt);
    assert!(!rt.state.dirty(), "undone");
    rt.pointer_move(from.0 + 120.0, from.1 + 100.0);
    rt.pointer_up(from.0 + 120.0, from.1 + 100.0);
    settle(&mut rt);
    assert!(still_placing(&rt));
    assert!(overlay(&rt, "placing-box").is_none());
}

#[test]
fn another_document_ends_placing_mode() {
    let mut rt = placing_on(SAMPLE);
    open_document(&mut rt, Path::new(FIELDS));
    assert!(!rt.state.is_placing());
    assert_eq!(hint(&rt), None);
}

#[test]
fn switching_windows_a_dialog_or_a_menu_during_a_drag_drops_the_box_and_placing_goes_on() {
    type Interrupt = fn(&mut Runtime<State>);
    let interrupts: [(&str, Interrupt); 3] = [
        ("another window", |rt| {
            rt.window_focus(false);
            rt.frame(1.0 / 60.0);
            rt.window_focus(true);
        }),
        ("a dialog", |rt| {
            command(rt, 'w');
            settle(rt);
            assert!(rt.state.dialog_open());
            esc(rt);
        }),
        ("a menu", |rt| {
            let at = over_glyph(rt, 0, 2, 0.5);
            right_click(rt, at);
            assert!(rt.state.overlays.has_menu());
            esc(rt);
        }),
    ];
    for (what, interrupt) in interrupts {
        let mut rt = app_on(SAMPLE);
        rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
        settle(&mut rt);
        rt.update(|s, _| s.select_all());
        press(&mut rt, "sign");
        let (x, y) = hold_drag(&mut rt, (100.0, 300.0), (300.0, 400.0));
        interrupt(&mut rt);
        settle(&mut rt);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert!(!rt.state.dialog_open() && !rt.state.overlays.has_menu());
        assert!(still_placing(&rt), "{what}");
        assert!(overlay(&rt, "placing-box").is_none(), "{what}");
    }
}

#[test]
fn esc_on_a_pressed_field_leaves_placing_mode_and_signs_nothing() {
    let mut rt = placing_on(FIELDS);
    let (x, y) = over_spot(&rt, RowId::EmptyField(0));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    esc(&mut rt);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(!rt.state.is_placing() && rt.state.signing_place().is_none());
}

#[test]
fn the_box_follows_the_pages_as_they_move_under_the_resting_pointer() {
    type Move = fn(&mut Runtime<State>, (f32, f32));
    let moves: [(&str, &str, Move); 4] = [
        ("the wheel", SAMPLE, |rt, (x, y)| rt.wheel_event(WheelEvent::new(0.0, -150.0).at(x, y))),
        ("a zoom", SAMPLE, |rt, (x, y)| ctrl_wheel(rt, x - 100.0, y + 50.0, -120.0)),
        ("the sidebar", SAMPLE, |rt, _| key(rt, Key::Function(9))),
        ("the signature bar", TWICE, |rt, _| rt.update(|s, tx| s.close_signature_bar(tx))),
    ];
    for (what, path, move_pages) in moves {
        let mut rt = placing_on(path);
        let (x, y) = hold_drag(&mut rt, (100.0, 300.0), (300.0, 400.0));
        assert_eq!(box_drawn(&rt), [100, 300, 300, 400]);
        move_pages(&mut rt, (x, y));
        settle(&mut rt);
        assert!(rt.wake_deadline().is_some(), "{what}: the window goes on drawing while it's held");
        let shown = box_drawn(&rt);
        assert_ne!(shown, [100, 300, 300, 400], "{what}: to where the pointer is now");
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(visible(&rt), (0, shown), "{what}");
    }
}

#[test]
fn in_single_page_a_box_works_and_a_page_turn_during_a_drag_drops_it() {
    let mut rt = single_page();
    press(&mut rt, "sign");
    let (x, y) = hold_drag(&mut rt, (100.0, 300.0), (300.0, 400.0));
    press_key(&mut rt, Key::Right);
    assert_eq!(rt.state.per_doc.page, 1);
    assert!(overlay(&rt, "placing-box").is_none());
    press_key(&mut rt, Key::Left);
    assert!(overlay(&rt, "placing-box").is_none(), "for good");
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(still_placing(&rt));
    press_key(&mut rt, Key::Right);
    drag_on(&mut rt, 1, (100.0, 300.0), (300.0, 400.0));
    assert_eq!(visible(&rt), (1, [100, 300, 300, 400]));
}

#[test]
fn a_drag_from_a_comment_or_signature_draws_a_box() {
    let mut rt = comments_doc();
    press(&mut rt, "sign");
    let at = over_comment(&rt, 1, 0, 0);
    drag(&mut rt, at, &[(at.0 + 50.0, at.1 + 50.0), (at.0 + 150.0, at.1 + 100.0)]);
    settle(&mut rt);
    assert_eq!(visible(&rt).0, 1);
    let mut rt = placing_on(FIELDS);
    drag_on(&mut rt, 0, (100.0, 210.0), (250.0, 300.0));
    assert_eq!(visible(&rt), (0, [100, 210, 250, 300]));
}

#[test]
fn placing_mode_ends_once_no_place_is_left() {
    let mut rt = placing_on(FIELDS_ONLY);
    // As if an edit took the page with the last field in view.
    let fields = crate::signature_list::SignatureFields::read(
        &pdfcore::Document::open(Arc::new(std::fs::read(SAMPLE).unwrap())).unwrap(),
    );
    rt.update(|s, _| s.per_doc.signature_list.set_fields(fields));
    settle(&mut rt);
    assert!(!rt.state.is_placing());
    assert_eq!(hint(&rt), None);
    assert_eq!(description(&rt, "sign").as_deref(), Some(ONLY_FIELDS));
}

#[test]
fn the_page_of_a_pressed_field_can_go_during_the_drag_and_placing_goes_on() {
    type Go = fn(&mut Runtime<State>);
    let gos: [(&str, Go); 3] = [
        ("a page turn", |rt| press_key(rt, Key::Left)),
        ("an undo", undo_key),
        ("a delete", |rt| rt.update(|s, tx| s.delete_pages(vec![1], tx))),
    ];
    for (what, go) in gos {
        let mut rt = app_on(FIELDS);
        // Page 1's field goes to page 2, in front of one that's undone.
        rt.update(|s, tx| {
            s.reorder_pages(vec![1, 0], tx);
        });
        settle(&mut rt);
        press(&mut rt, "singlepage");
        press_key(&mut rt, Key::Right);
        press(&mut rt, "sign");
        let (x, y) = over_spot(&rt, RowId::EmptyField(0));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(x + 50.0, y + 60.0);
        settle(&mut rt);
        assert!(shown(&rt, "placing-box"), "{what}");
        go(&mut rt);
        settle(&mut rt);
        rt.pointer_up(x + 50.0, y + 60.0);
        settle(&mut rt);
        assert!(still_placing(&rt), "{what}");
        assert!(overlay(&rt, "placing-box").is_none(), "{what}");
    }
}

#[test]
fn the_crosshair_stays_from_the_press_to_the_release() {
    let mut rt = placing_on(SAMPLE);
    let (x, y) = over_page(&rt, 0, 611.0, 300.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 4.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Crosshair, "just beside the page, still its click");
    space_down(&mut rt);
    assert_eq!(rt.cursor(), Cursor::Crosshair);
    rt.pointer_up(x + 4.0, y);
    space_up(&mut rt);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 0 }));
}
