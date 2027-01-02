//! App tests for empty signature fields (see the glossary: Signature field), on the document
//! with one signed field (`Seller`) and three empty ones: `Buyer` on page 1, `Witness` without a
//! spot to see, and `Approver` on page 2. Their rows in the sidebar's Signatures tab after the
//! signatures', with "Sign…" in the expanded one; their spots on the pages; and what asks to
//! sign in one, or why the document doesn't allow it.

use pdfcore::SignaturePlace;
use rune::a11y::{Node, Role};

use super::comments::{click_comment, tooltip_at};
use super::edits::press;
use super::marks::select_on;
use super::signature_on_page::over_spot;
use super::signatures::{
    FORM, TWICE, click_row, list_has_keys, on_signatures, row_texts, shown, spot_in_view, tab_texts,
};
use super::*;
use crate::annotations::AnnotationId;
use crate::signature_list::{RowId, SignatureFields, row_key};
use crate::signature_spots::{SpotId, element_key};

const FIELDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field.pdf");
/// The same before `Seller` was signed: only empty fields, `Seller` the first.
const UNSIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-unsigned.pdf");
/// Certified allowing no changes: `Seller` is empty too, the first of them.
const FINAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-certified-final.pdf");

const CERTIFIED: &str = "The certifying signature doesn't allow more signatures";

/// The rows of the fields of [`FIELDS`].
const BUYER: RowId = RowId::EmptyField(0);
const WITNESS: RowId = RowId::EmptyField(1);
const APPROVER: RowId = RowId::EmptyField(2);
/// `Seller` in [`UNSIGNED`] and [`FINAL`], where the others come one row later.
const SELLER: RowId = RowId::EmptyField(0);

/// The field signing was asked for, if it was.
fn signing(rt: &Runtime<State>) -> Option<(&str, usize)> {
    match rt.state.signing_place()? {
        SignaturePlace::EmptyField { field, field_order } => Some((field, *field_order)),
        place => panic!("not in an empty field: {place:?}"),
    }
}

/// The nodes assistive technology reads with role `role`.
fn nodes(rt: &Runtime<State>, role: Role) -> Vec<Node> {
    rt.accessibility_tree().nodes.into_iter().map(|(_, n)| n).filter(|n| n.role() == role).collect()
}

#[test]
fn empty_fields_have_rows_after_the_signatures_naming_the_field_and_its_page() {
    let rt = on_signatures(FIELDS);
    assert_eq!(
        tab_texts(&rt),
        [
            "Test Signer RSA",
            "14 Dec 2026 11:30 UTC+01:00",
            "Empty signature field",
            "Buyer · page 1",
            "Empty signature field",
            "Witness · page 1",
            "Empty signature field",
            "Approver · page 2",
        ]
    );
    assert!(shown(&rt, "empty-field0-phosphor-signature"), "their own icon");
    let rows: Vec<String> =
        nodes(&rt, Role::ListBoxOption).iter().map(|n| n.label().unwrap_or_default().to_string()).collect();
    assert_eq!(
        rows,
        [
            "Test Signer RSA",
            "Empty signature field · Buyer · page 1",
            "Empty signature field · Witness · page 1",
            "Empty signature field · Approver · page 2",
        ]
    );
}

#[test]
fn empty_fields_show_whatever_the_check_says() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, BUYER, 1);
    // A check whose result isn't taken yet: no polling for a frame.
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes));
    rt.frame(1.0 / 60.0);
    assert_eq!(tab_texts(&rt)[..2], ["Checking signatures…", "Empty signature field"]);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(BUYER), "the same field stays chosen");
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(WITNESS), "the keys go on working");
    let at = over_spot(&rt, BUYER);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "and so does its spot");
    rt.poll = Some(poll);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(WITNESS));
    assert!(shown(&rt, "signature0"));
}

#[test]
fn the_keys_go_through_both_kinds_of_rows() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, BUYER, 1);
    press_key(&mut rt, Key::Up);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(0)));
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(BUYER));
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(APPROVER));
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(APPROVER), "stops at the end");
    press_key(&mut rt, Key::Home);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(0)));
    assert_eq!(signing(&rt), None, "choosing a row asks for nothing");
}

#[test]
fn an_expanded_row_has_a_sign_button_that_signs_in_its_field() {
    let mut rt = on_signatures(FIELDS);
    assert!(!shown(&rt, "empty-field2-sign"), "none expanded to start with");
    click_row(&mut rt, APPROVER, 1);
    assert_eq!(row_texts(&rt, APPROVER), ["Empty signature field", "Approver · page 2", "Sign…"]);
    assert!(!shown(&rt, "empty-field0-sign"), "only in the expanded row");
    let button = nodes(&rt, Role::Button).into_iter().find(|n| n.label() == Some("Sign…"));
    assert!(button.is_some_and(|n| !n.is_disabled()), "assistive technology finds it");
    assert_eq!(signing(&rt), None);
    press(&mut rt, "empty-field2-sign");
    assert_eq!(signing(&rt), Some(("Approver", 2)));
}

#[test]
fn enter_on_an_empty_fields_row_signs_in_it_and_a_double_click_jumps_to_its_spot() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, APPROVER, 1);
    assert!(!spot_in_view(&rt, APPROVER), "on page 2, out of view: a click doesn't jump");
    press_key(&mut rt, Key::Enter);
    assert_eq!(signing(&rt), Some(("Approver", 2)));
    assert!(!spot_in_view(&rt, APPROVER), "nor does Enter");
    rt.state.cancel_signing();
    click_row(&mut rt, APPROVER, 2);
    assert!(spot_in_view(&rt, APPROVER));
    assert!(rt.state.per_doc.history.can_go_back());
    assert_eq!(signing(&rt), None, "a double-click doesn't sign");
    // An invisible field has no spot, but signs all the same.
    let before = rt.state.scroll.get();
    click_row(&mut rt, WITNESS, 2);
    assert_eq!(rt.state.scroll.get(), before);
    press_key(&mut rt, Key::Enter);
    assert_eq!(signing(&rt), Some(("Witness", 1)));
}

#[test]
fn rows_and_spots_follow_page_edits() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, APPROVER, 1);
    rt.update(|s, tx| {
        s.reorder_pages(vec![1, 0], tx);
    });
    settle(&mut rt);
    assert_eq!(row_texts(&rt, APPROVER)[1], "Approver · page 1");
    assert_eq!(row_texts(&rt, BUYER)[1], "Buyer · page 2");
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(APPROVER), "still the chosen row");
    assert!(rt.presented(&element_key(SpotId { page: 0, row: APPROVER })).is_some());
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(row_texts(&rt, APPROVER)[1], "Approver", "on no page");
    assert_eq!(row_texts(&rt, BUYER)[1], "Buyer · page 1");
    let spots = rt.state.per_doc.signature_list.spots_on(0).into_iter().map(|s| s.id.row).collect::<Vec<_>>();
    assert_eq!(spots, [RowId::Signature(0), BUYER]);
}

#[test]
fn resting_on_an_empty_field_says_a_click_signs_and_shows_the_hand_with_either_tool() {
    let mut rt = app_on(FIELDS);
    let at = over_spot(&rt, BUYER);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Empty signature field: click to sign"));
    for tool in ["v", "h"] {
        type_key(&mut rt, tool, Mods::default());
        assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "tool {tool}");
    }
    let buttons = nodes(&rt, Role::Button);
    let button = buttons.iter().find(|n| n.label() == Some("Empty signature field Buyer")).expect("its spot");
    assert_eq!((button.description(), button.is_disabled()), (Some("click to sign"), false));
}

#[test]
fn a_click_on_an_empty_field_signs_in_it_with_either_tool_and_a_drag_is_the_tools() {
    for tool in ["v", "h"] {
        let mut rt = app_on(FIELDS);
        type_key(&mut rt, tool, Mods::default());
        let (x, y) = over_spot(&rt, BUYER);
        let before = rt.state.scroll.get();
        // Up to the page's first word.
        let to = over_glyph(&rt, 0, 0, 0.1);
        drag(&mut rt, (x, y), &[(x, y - 40.0), to]);
        settle(&mut rt);
        assert_eq!(signing(&rt), None, "tool {tool}: a drag doesn't sign");
        assert_eq!(rt.state.scroll.get() != before, tool == "h", "the Hand tool panned");
        assert_eq!(rt.state.per_doc.sel.is_some(), tool == "v", "the Select tool selected");
        let at = over_spot(&rt, BUYER);
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(signing(&rt), Some(("Buyer", 0)), "tool {tool}");
        assert!(!rt.state.sidebar_shown(), "the sidebar stays as it was");
    }
}

#[test]
fn a_click_on_an_empty_field_commits_the_typing_and_closes_a_comment_card() {
    let mut rt = app_on(FIELDS);
    select_on(&mut rt, 0, "Signature fields");
    press(&mut rt, "mark");
    click_comment(&mut rt, 0, 0);
    type_key(&mut rt, "Typed before the click.", Mods::default());
    // As assistive technology presses it, without a pointer press to take the field's focus.
    let id = AnnotationId::SignatureField(SpotId { page: 0, row: BUYER });
    rt.update(|s, tx| s.press_annotation(id, tx));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, None);
    let text = rt.state.doc.as_ref().unwrap().pages[0].comments.first().and_then(|c| c.text.clone());
    assert_eq!(text.as_deref(), Some("Typed before the click."));
    assert_eq!(signing(&rt), Some(("Buyer", 0)));
}

#[test]
fn where_the_document_doesnt_allow_signing_the_row_and_the_tooltip_say_why_and_nothing_signs() {
    let mut rt = on_signatures(FINAL);
    let seller = RowId::EmptyField(0);
    click_row(&mut rt, seller, 1);
    assert_eq!(row_texts(&rt, seller), ["Empty signature field", "Seller · page 1", CERTIFIED, "Sign…"]);
    let described = nodes(&rt, Role::ListBoxOption)
        .iter()
        .any(|n| n.label() == Some("Empty signature field · Seller · page 1") && n.description() == Some(CERTIFIED));
    assert!(described, "assistive technology hears why with the row");
    let button = nodes(&rt, Role::Button).into_iter().find(|n| n.label() == Some("Sign…")).expect("the button");
    assert_eq!((button.is_disabled(), button.description()), (true, Some(CERTIFIED)));
    press_key(&mut rt, Key::Enter);
    click_on(&mut rt, "empty-field0-sign");
    settle(&mut rt);
    let at = over_spot(&rt, seller);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some(CERTIFIED));
    assert_ne!(cursor_at(&mut rt, at), Cursor::Pointer, "nothing to click");
    click(&mut rt, at, 1);
    settle(&mut rt);
    let spot = nodes(&rt, Role::Button).into_iter().find(|n| n.label() == Some("Empty signature field Seller"));
    assert!(spot.is_some_and(|n| n.is_disabled() && n.description() == Some(CERTIFIED)));
    rt.update(|s, tx| s.press_annotation(AnnotationId::SignatureField(SpotId { page: 0, row: seller }), tx));
    assert_eq!(signing(&rt), None);
}

/// Two clicks at window point `at`, the rows moving after the first as they do for a reader.
fn slow_double_click(rt: &mut Runtime<State>, at: (f32, f32)) {
    click(rt, at, 1);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    click(rt, at, 1);
    settle(rt);
}

#[test]
fn a_double_click_jumps_to_its_row_although_the_rows_move_between_its_clicks() {
    // Wherever on the row: after the first click, its "Sign…" button, another row or no row may
    // be under the pointer.
    for (path, above, row) in [
        (FIELDS, BUYER, APPROVER),
        (FIELDS, RowId::Signature(0), APPROVER),
        (UNSIGNED, BUYER, RowId::EmptyField(3)),
        (TWICE, RowId::Signature(0), RowId::Signature(1)),
    ] {
        for down in [4.0, 16.0, 28.0, 40.0, 46.0] {
            let mut rt = on_signatures(path);
            click_row(&mut rt, above, 1);
            let before = rt.state.now;
            while rt.state.now < before + 1.0 {
                rt.frame(1.0 / 60.0);
            }
            assert!(!spot_in_view(&rt, row));
            let [x, y, _, _] = rt.presented(&row_key(row)).expect("the row shows").0;
            slow_double_click(&mut rt, (x + 50.0, y + down));
            let case = format!("{row:?} of {path}, {above:?} expanded, {down} points down");
            assert_eq!(rt.state.per_doc.signature_list.selected(), Some(row), "{case}");
            assert!(spot_in_view(&rt, row), "{case}");
            assert_eq!(signing(&rt), None, "{case}");
            assert!(list_has_keys(&rt), "{case}");
        }
    }
}

#[test]
fn clicks_apart_in_time_or_place_are_no_double_click() {
    let mut rt = on_signatures(FIELDS);
    let [x, y, _, _] = rt.presented(&row_key(APPROVER)).unwrap().0;
    click(&mut rt, (x + 50.0, y + 12.0), 1);
    let before = rt.state.now;
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    // At once after the row's click, but elsewhere.
    click_on(&mut rt, "empty-field2-sign");
    assert!(rt.state.now - before < 0.4, "within a double-click's time");
    assert_eq!(signing(&rt), Some(("Approver", 2)), "the button signs");
    settle(&mut rt);
    press_key(&mut rt, Key::Escape);
    assert!(signing(&rt).is_none() && list_has_keys(&rt), "the list has the keys again after the Sign dialog");
    click_row(&mut rt, BUYER, 1);
    let [x, y, _, _] = rt.presented(&row_key(WITNESS)).unwrap().0;
    click(&mut rt, (x + 50.0, y + 40.0), 1);
    let before = rt.state.now;
    while rt.state.now < before + 1.0 {
        rt.frame(1.0 / 60.0);
    }
    assert!(list_has_keys(&rt));
    // The button the row's click brought under the pointer, a while later.
    click(&mut rt, (x + 50.0, y + 40.0), 1);
    settle(&mut rt);
    assert_eq!(signing(&rt), Some(("Witness", 1)));
}

#[test]
fn a_click_under_the_rows_gives_the_list_the_keys_and_chooses_nothing() {
    let mut rt = on_signatures(FIELDS);
    assert!(!list_has_keys(&rt));
    let [x, y, w, h] = rt.presented("signatures-scroll").expect("the list shows").0;
    click(&mut rt, (x + w / 2.0, y + h - 10.0), 1);
    settle(&mut rt);
    assert!(list_has_keys(&rt));
    assert_eq!(rt.state.per_doc.signature_list.selected(), None);
}

#[test]
fn a_click_after_the_rows_moved_for_another_reason_is_a_first_one() {
    type Move = fn(&mut Runtime<State>);
    let moves: [(&str, Move); 4] = [
        ("a key", |rt| key(rt, Key::Home)),
        ("the wheel", |rt| {
            let [x, y, w, h] = rt.presented("signatures-scroll").unwrap().0;
            rt.wheel_event(rune::WheelEvent::new(0.0, 10.0).at(x + w / 2.0, y + h / 2.0));
        }),
        ("a check", |rt| {
            let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
            rt.update(|s, _| s.check_signatures(bytes));
        }),
        ("an edit", |rt| {
            rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
        }),
    ];
    for (what, move_rows) in moves {
        let mut rt = on_signatures(FIELDS);
        click_row(&mut rt, BUYER, 1);
        let [x, y, _, _] = rt.presented(&row_key(APPROVER)).unwrap().0;
        // Where the row's "Sign…" button or another row comes after the click: a second one on
        // the row itself would be Rune's to tell.
        let at = (x + 50.0, y + 28.0);
        click(&mut rt, at, 1);
        move_rows(&mut rt);
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        let before = rt.state.scroll.get();
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(rt.state.scroll.get(), before, "{what}: no jump");
        assert!(!rt.state.per_doc.history.can_go_back(), "{what}: no jump");
        match what {
            "a key" => assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(0)), "{what}"),
            _ => assert_eq!(signing(&rt), Some(("Approver", 2)), "{what}: the button signs"),
        }
    }
}

#[test]
fn a_held_enter_asks_to_sign_once() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, BUYER, 1);
    press_key(&mut rt, Key::Enter);
    assert!(signing(&rt).is_some());
    // Nor tries a password, with a file chosen.
    rt.repeat_key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    settle(&mut rt);
    assert_eq!(rt.state.overlays.sign().and_then(|d| d.error()), None);
    rt.state.cancel_signing();
    rt.frame(1.0 / 60.0);
    rt.repeat_key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    settle(&mut rt);
    assert_eq!(signing(&rt), None);
}

#[test]
fn a_click_on_a_field_that_cant_be_signed_is_the_pages() {
    let mut rt = app_on(FINAL);
    select_on(&mut rt, 0, "Signature fields");
    assert!(rt.state.per_doc.sel.is_some());
    let at = over_spot(&rt, SELLER);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_none(), "it clears the selection, as anywhere on the page");
    assert_eq!(signing(&rt), None);
}

#[test]
fn a_field_that_cant_be_signed_is_one_unavailable_button_and_a_drag_from_it_pans() {
    let mut rt = app_on(FINAL);
    let tree = rt.accessibility_tree();
    let why = "The certifying signature doesn't allow more signatures";
    let about: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|l| l.contains("Seller")) || n.label() == Some(why))
        .map(|(_, n)| (n.role(), n.is_disabled(), n.description()))
        .collect();
    assert_eq!(about, [(Role::Button, true, Some(why))]);
    type_key(&mut rt, "h", Mods::default());
    let (x, y) = over_spot(&rt, SELLER);
    let before = rt.presented("page0").expect("drawn").0[1];
    drag(&mut rt, (x, y), &[(x, y - 40.0), (x, y - 80.0)]);
    settle(&mut rt);
    assert!(rt.presented("page0").expect("drawn").0[1] < before, "the page moved up with it");
}

#[test]
fn assistive_technology_can_press_a_field_right_after_a_pan_from_it() {
    let mut rt = app_on(FIELDS);
    type_key(&mut rt, "h", Mods::default());
    let (x, y) = over_spot(&rt, BUYER);
    drag(&mut rt, (x, y), &[(x, y - 40.0), (x, y - 80.0)]);
    settle(&mut rt);
    rt.update(|s, tx| s.press_annotation(AnnotationId::SignatureField(SpotId { page: 0, row: BUYER }), tx));
    assert_eq!(signing(&rt), Some(("Buyer", 0)));
}

#[test]
fn a_document_with_only_empty_fields_has_no_bar_and_doesnt_say_it_has_no_signatures() {
    let mut rt = on_signatures(UNSIGNED);
    let no_bar = |rt: &Runtime<State>| overlay(rt, "signature-bar").is_none();
    assert!(no_bar(&rt));
    assert_eq!(tab_texts(&rt)[..2], ["Empty signature field", "Seller · page 1"]);
    // Nor while a check runs, or after one that failed.
    rt.poll = None;
    rt.update(|s, _| s.check_signatures(Arc::new(b"not a PDF".to_vec())));
    rt.frame(1.0 / 60.0);
    assert!(no_bar(&rt));
    assert_eq!(tab_texts(&rt)[0], "Checking signatures…");
    rt.poll = Some(poll);
    settle(&mut rt);
    assert!(no_bar(&rt));
    let texts = tab_texts(&rt);
    assert_eq!(texts[0..3], ["The signatures couldn't be checked", "Empty signature field", "Seller · page 1"]);
}

#[test]
fn in_the_form_view_a_row_says_that_it_cant_be_signed_yet() {
    let mut rt = on_signatures(FORM);
    // As if the form had the other document's fields.
    let fields = SignatureFields::read(&pdfcore::Document::open(Arc::new(std::fs::read(FIELDS).unwrap())).unwrap());
    rt.update(|s, _| s.per_doc.signature_list.set_fields(fields));
    settle(&mut rt);
    click_row(&mut rt, BUYER, 2);
    assert_eq!(row_texts(&rt, BUYER)[2], "Forms shown in the form view can't be signed yet");
    press_key(&mut rt, Key::Enter);
    assert_eq!(signing(&rt), None);
}

#[test]
fn a_chosen_signature_stays_chosen_through_a_check_whatever_the_keys() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, RowId::Signature(0), 1);
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes));
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Down);
    rt.frame(1.0 / 60.0);
    rt.poll = Some(poll);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(0)));
    assert!(list_has_keys(&rt));
}

#[test]
fn another_document_forgets_the_empty_fields_and_the_signature_asked_for() {
    let mut rt = on_signatures(FIELDS);
    click_row(&mut rt, BUYER, 1);
    press_key(&mut rt, Key::Enter);
    assert!(signing(&rt).is_some());
    open_document(&mut rt, Path::new(FORM));
    assert_eq!(signing(&rt), None);
    assert_eq!(rt.state.per_doc.signature_list.selected(), None);
    assert_eq!(tab_texts(&rt), ["No signatures"]);
}
