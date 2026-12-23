//! App tests for filling in the form view (see `form`): typing committed by leaving a field and
//! stored through its picture, Esc, the limits on what a field takes, checkboxes, dropdowns, Tab
//! order, undo and redo of each change, a form that is read-only because saving it would
//! change the catalog, and encrypted forms, filled in where their permissions allow it.

use super::*;

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

/// Where element `key` is drawn: `[x, y, w, h]` in window points.
fn drawn_at(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0
}

/// A click in the middle of form node `path`'s value.
pub(super) fn click_value(rt: &mut Runtime<State>, path: &str) {
    let [x, y, w, h] = drawn_at(rt, &format!("xfa:{path}/value"));
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
}

/// A click in the middle of element `key`.
pub(super) fn click_key(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = drawn_at(rt, key);
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

/// What form node `path` holds, as the form view's model has it.
pub(super) fn value(rt: &Runtime<State>, path: &str) -> Option<String> {
    form_view(rt).value_at(path)
}

/// The datasets packet of the document's bytes as they are now.
pub(super) fn saved_data(rt: &Runtime<State>) -> String {
    let doc = pdfcore::Document::open(rt.state.doc.as_ref().unwrap().bytes.clone()).unwrap();
    let packets = doc.form_packets().unwrap().unwrap();
    String::from_utf8(packets.get("datasets").unwrap().to_vec()).unwrap()
}

/// What the text field at `path` shows.
fn shows(rt: &Runtime<State>, path: &str) -> String {
    shown_text(rt, &format!("xfa:{path}/value"))
}

/// Field `path` focused, its text selected to be typed over.
pub(super) fn typing_over(rt: &mut Runtime<State>, path: &str) {
    click_value(rt, path);
    command(rt, 'a');
}

pub(super) fn type_text(rt: &mut Runtime<State>, text: &str) {
    type_key(rt, text, Mods::default());
}

pub(super) fn undo(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.undo(tx));
    settle(rt);
}

fn redo(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.redo(tx));
    settle(rt);
}

#[test]
fn a_date_typed_in_the_forms_format_is_stored_as_iso_and_undo_restores_it() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Born");
    type_text(&mut rt, "4. Dezember 2026");
    assert!(!rt.state.can_undo(), "typing alone is no edit");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Born").as_deref(), Some("2026-12-04"));
    assert!(saved_data(&rt).contains("<Born>2026-12-04</Born>"), "in the rebuilt document's data");
    assert_eq!(shows(&rt, "Form1.Person.Born"), "4. Dezember 2026", "through its picture again");
    assert!(rt.state.dirty());
    assert!(rt.state.window_title().unwrap().starts_with("• "), "the title's dirty mark");
    undo(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Born").as_deref(), Some("1815-12-10"));
    assert_eq!(shows(&rt, "Form1.Person.Born"), "10. Dezember 1815");
    assert!(saved_data(&rt).contains("<Born>1815-12-10</Born>"));
    assert!(!rt.state.dirty());
    redo(&mut rt);
    assert_eq!(shows(&rt, "Form1.Person.Born"), "4. Dezember 2026");
}

#[test]
fn enter_commits_a_one_line_field_and_esc_throws_the_typing_away() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace Hopper");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Ada Lovelace");
    assert!(!rt.state.can_undo());
    command(&mut rt, 'a');
    type_text(&mut rt, "Grace Hopper");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    // A field bound globally to the same data shows it too.
    typing_over(&mut rt, "Form1.Person.Title");
    type_text(&mut rt, "Admiral");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(shows(&rt, "Form1.Page1.Title"), "Admiral");
}

#[test]
fn typing_is_committed_before_a_save_or_an_undo() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace Hopper");
    rt.update(|s, tx| assert!(s.commit_typing(tx)));
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "as Save commits it");
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Someone else");
    undo(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "the typing, then undone");
}

#[test]
fn a_comb_field_takes_at_most_its_cells() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Code");
    type_text(&mut rt, "9876543");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Code").as_deref(), Some("98765"));
}

#[test]
fn a_checkbox_press_is_an_edit_and_undo_turns_it_back() {
    let mut rt = app_on(FORM);
    let lunch = "Form1.Meals.Row[1].Lunch";
    assert_eq!(value(&rt, lunch).as_deref(), Some("0"));
    click_key(&mut rt, &format!("xfa:{lunch}/box"));
    assert_eq!(value(&rt, lunch).as_deref(), Some("1"));
    assert!(rt.state.can_undo());
    // A radio button turns its group to it.
    click_key(&mut rt, "xfa:Form1.Choice.Yes/box");
    assert_eq!(value(&rt, "Form1.Choice").as_deref(), Some("yes"));
    undo(&mut rt);
    assert_eq!(value(&rt, "Form1.Choice").as_deref(), Some("no"));
    undo(&mut rt);
    assert_eq!(value(&rt, lunch).as_deref(), Some("0"));
}

#[test]
fn a_dropdown_choice_saves_its_saved_item() {
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.Travel.Mode/list-trigger");
    let options: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "option").filter_map(|e| e.label).collect();
    assert_eq!(options, ["Train", "Car", "Other place"]);
    let car = rt.elements().into_iter().find(|e| e.role == "option" && e.label.as_deref() == Some("Car")).unwrap();
    let [x, y, w, h] = car.rect;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Travel.Mode").as_deref(), Some("car"));
    assert!(saved_data(&rt).contains("<Mode>car</Mode>"));
    undo(&mut rt);
    assert_eq!(value(&rt, "Form1.Travel.Mode").as_deref(), Some("other"));
}

/// Tab, and a frame for focus to move.
fn tab(rt: &mut Runtime<State>) {
    key(rt, Key::Tab);
    rt.frame(1.0 / 60.0);
}

#[test]
fn tab_goes_through_the_fields_in_the_templates_order_past_read_only_ones() {
    let mut rt = app_on(FORM);
    click_value(&mut rt, "Form1.Person.Name");
    let focused = |rt: &Runtime<State>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
    assert_eq!(focused(&rt).as_deref(), Some("xfa:Form1.Person.Name/value"));
    for next in ["xfa:Form1.Person.Title/value", "xfa:Form1.Person.Born/value", "xfa:Form1.Person.Code/value"] {
        tab(&mut rt);
        assert_eq!(focused(&rt).as_deref(), Some(next));
    }
    // Documents is read-only: from the dropdown, Tab skips it.
    click_value(&mut rt, "Form1.Person.Count");
    tab(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("xfa:Form1.Travel.Mode/list-trigger"));
    tab(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("xfa:Form1.Travel.Address.Street/value"));
    tab(&mut rt);
    assert_ne!(focused(&rt).as_deref(), Some("xfa:Form1.Travel.Documents/value"));
}

#[test]
fn a_press_or_choice_elsewhere_keeps_the_typing_in_a_field() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace Hopper");
    // As if the press reached the checkbox before the field's focus left.
    let lunch = form_view(&rt).at("Form1.Meals.Row[1].Lunch");
    rt.update(|s, tx| s.press_form_check(lunch, tx));
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "committed first");
    assert_eq!(value(&rt, "Form1.Meals.Row[1].Lunch").as_deref(), Some("1"));
    undo(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "two edits");
}

#[test]
fn an_edit_and_its_undo_keep_the_form_scrolled_where_it_was() {
    let mut rt = app_on(FORM);
    for _ in 0..4 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    // To the end of the form. (The fixture's form is shorter than its placeholder page, so this
    // doesn't reach past it, where the page's own scroll limit would have cut it short.)
    key(&mut rt, Key::End);
    settle(&mut rt);
    let before = rt.state.scroll.get();
    assert!(before[1] > 0.0, "scrolled down: {before:?}");
    let yes = form_view(&rt).at("Form1.Choice.Yes");
    rt.update(|s, tx| s.press_form_check(yes, tx));
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Choice").as_deref(), Some("yes"));
    let after = rt.state.scroll.get();
    assert!((after[1] - before[1]).abs() < 1.0, "{before:?} → {after:?}");
    undo(&mut rt);
    let undone = rt.state.scroll.get();
    assert!((undone[1] - before[1]).abs() < 1.0, "{before:?} → {undone:?}");
}

#[test]
fn a_comb_field_fills_its_box_full_or_empty() {
    // Born and Code are both 60 mm wide with a 20 mm caption: their boxes as wide as each other,
    // and Code's cells as wide as its box.
    let mut rt = app_on(FORM);
    let born = drawn_at(&rt, "xfa:Form1.Person.Born/field")[2];
    for filled in [true, false] {
        if !filled {
            typing_over(&mut rt, "Form1.Person.Code");
            key(&mut rt, Key::Backspace);
            key(&mut rt, Key::Tab);
            settle(&mut rt);
            assert_eq!(value(&rt, "Form1.Person.Code"), None);
        }
        let boxed = drawn_at(&rt, "xfa:Form1.Person.Code/field")[2];
        let cells = drawn_at(&rt, "xfa:Form1.Person.Code/cells")[2];
        assert!((born - boxed).abs() < 1.0, "Born {born}, Code {boxed} (filled: {filled})");
        assert!((boxed - cells).abs() < 1.0, "box {boxed}, cells {cells} (filled: {filled})");
    }
}

#[test]
fn a_comb_field_is_a_named_text_box() {
    let rt = app_on(FORM);
    let tree = rt.accessibility_tree();
    let named =
        tree.nodes.iter().any(|(_, n)| n.role() == rune::accesskit::Role::TextInput && n.label() == Some("Code"));
    assert!(named, "a text box named Code");
}

#[test]
fn a_currency_field_takes_the_locales_symbol_but_not_its_pictures_syntax() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Deposit");
    // `num{$ z,zz9.99}` in German: `$` shows as `€`.
    type_text(&mut rt, "€ 1.234,5num{z}$");
    assert_eq!(shows(&rt, "Form1.Deposit"), "€ 1.234,5", "only what the field shows is typed");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Deposit").as_deref(), Some("1234.5"));
    assert_eq!(shows(&rt, "Form1.Deposit"), "€ 1.234,50", "through its picture again");
}

#[test]
fn a_number_field_takes_what_numbers_are_written_with_and_a_multi_line_field_breaks_lines() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Count");
    type_text(&mut rt, "1x2");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Count").as_deref(), Some("12"));
    typing_over(&mut rt, "Form1.Note");
    type_text(&mut rt, "One");
    key(&mut rt, Key::Enter);
    type_text(&mut rt, "Two");
    assert_ne!(value(&rt, "Form1.Note").as_deref(), Some("One"), "Enter commits nothing");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Note").as_deref(), Some("One\nTwo"));
}

#[test]
fn a_form_that_cant_be_saved_without_changing_the_catalog_opens_read_only_saying_why() {
    let mut rt = app_on(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-inline.pdf"));
    assert!(rt.presented("form-read-only").is_some(), "the reason shown above the form");
    assert_eq!(form_view(&rt).inputs(), 0, "no field takes typing");
    let before = shows(&rt, "Form1.Person.Name");
    click_value(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(shows(&rt, "Form1.Person.Name"), before);
    assert!(!rt.state.can_undo() && !rt.state.dirty());
    assert!(app_on(FORM).presented("form-read-only").is_none(), "not on a form that saves");
}

/// [`FORM`] encrypted with AES-128 and an empty user password, its permissions allowing filling
/// in (bit 9 of `/P`) and changes (attached files, bit 4).
pub(super) const ENCRYPTED_FORM: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-encrypted.pdf");
/// [`FORM`] encrypted with RC4, user password `user`, owner password `owner`, its permissions
/// forbidding filling in.
const ENCRYPTED_FORM_RC4: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-encrypted-rc4.pdf");

/// The datasets packet of `bytes`, which open with `password`.
pub(super) fn data_of(bytes: &[u8], password: &str) -> String {
    let doc = pdfcore::Document::open_with_password(Arc::new(bytes.to_vec()), password).unwrap();
    String::from_utf8(doc.form_packets().unwrap().unwrap().get("datasets").unwrap().to_vec()).unwrap()
}

/// Types `name` into the name field and leaves it.
pub(super) fn fill_in_name(rt: &mut Runtime<State>, name: &str) {
    typing_over(rt, "Form1.Person.Name");
    type_text(rt, name);
    key(rt, Key::Tab);
    settle(rt);
}

#[test]
fn an_encrypted_form_whose_permissions_allow_it_is_filled_in_and_saved_encrypted() {
    let dir = super::save::TempDir::new("encrypted-form");
    let file = dir.copy_fixture(ENCRYPTED_FORM, "encrypted-form.pdf");
    let original = std::fs::read(&file).unwrap();
    let mut rt = app_on(file.to_str().unwrap());
    assert!(form_view(&rt).fillable());
    assert!(rt.state.page_edits_blocked().is_some() && rt.state.comment_edits_blocked().is_some(), "only the form");
    fill_in_name(&mut rt, "Grace Hopper");
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    assert!(data_of(&rt.state.doc.as_ref().unwrap().bytes, "").contains("<Name>Grace Hopper</Name>"));
    undo(&mut rt);
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Ada Lovelace");
    assert!(!rt.state.dirty());
    redo(&mut rt);
    assert!(rt.state.dirty());

    super::save::ctrl_s(&mut rt);
    super::edits::press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty(), "saved");
    let saved = std::fs::read(&file).unwrap();
    assert!(saved.starts_with(&original), "an incremental update");
    let doc = pdfcore::Document::open(Arc::new(saved.clone())).unwrap();
    assert_eq!(
        doc.restrictions(),
        pdfcore::EditRestrictions::Encrypted { fill_forms: true, attach_files: true, approval_signed: false },
        "still encrypted"
    );
    assert!(data_of(&saved, "").contains("<Name>Grace Hopper</Name>"));
    let again = app_on(file.to_str().unwrap());
    assert_eq!(value(&again, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "and reopens filled in");
}

#[test]
fn an_encrypted_form_is_filled_in_with_its_owner_password_where_its_permissions_forbid_it() {
    let mut rt = started_with(ENCRYPTED_FORM_RC4);
    super::password::enter(&mut rt, "user");
    assert!(!form_view(&rt).fillable(), "read-only with the user password");
    fill_in_name(&mut rt, "Grace Hopper");
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Ada Lovelace");
    assert!(!rt.state.can_undo() && !rt.state.dirty());

    let mut rt = started_with(ENCRYPTED_FORM_RC4);
    super::password::enter(&mut rt, "owner");
    assert!(form_view(&rt).fillable());
    fill_in_name(&mut rt, "Grace Hopper");
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    assert!(rt.state.dirty());
    assert!(data_of(&rt.state.doc.as_ref().unwrap().bytes, "user").contains("<Name>Grace Hopper</Name>"));
}

#[test]
fn a_form_filled_in_and_a_file_attached_in_the_form_view_save_encrypted_and_reopen_with_both() {
    let dir = super::save::TempDir::new("encrypted-form-files");
    let file = dir.copy_fixture(ENCRYPTED_FORM, "encrypted-form.pdf");
    let receipt = dir.path("receipt.txt");
    std::fs::write(&receipt, "12 km, 3.60 EUR").unwrap();
    let mut rt = app_on(file.to_str().unwrap());
    fill_in_name(&mut rt, "Grace Hopper");
    super::attached_files::open_files(&mut rt);
    super::attached_files::add_file(&mut rt, &receipt);
    assert_eq!(super::attached_files::names(&rt), ["receipt.txt, 15 B"]);
    // One undo takes the file out, the next the name.
    undo(&mut rt);
    assert!(super::attached_files::names(&rt).is_empty());
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    undo(&mut rt);
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Ada Lovelace");
    assert!(!rt.state.dirty());
    redo(&mut rt);
    redo(&mut rt);
    assert_eq!(super::attached_files::names(&rt), ["receipt.txt, 15 B"]);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));

    super::save::ctrl_s(&mut rt);
    super::edits::press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty(), "saved");
    let saved = std::fs::read(&file).unwrap();
    assert!(data_of(&saved, "").contains("<Name>Grace Hopper</Name>"));
    let doc = pdfcore::Document::open(Arc::new(saved)).unwrap();
    assert_eq!(doc.attached_file_data(0).as_deref(), Some(&b"12 km, 3.60 EUR"[..]));

    let mut again = app_on(file.to_str().unwrap());
    assert_eq!(value(&again, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "reopens filled in");
    super::attached_files::open_files(&mut again);
    assert_eq!(super::attached_files::names(&again), ["receipt.txt, 15 B"], "with the file");
}

#[test]
fn a_file_dropped_while_typing_in_a_field_keeps_the_typing() {
    let dir = super::save::TempDir::new("form-drop-typing");
    let receipt = dir.path("receipt.txt");
    std::fs::write(&receipt, "12 km, 3.60 EUR").unwrap();
    let mut rt = app_on(FORM);
    super::attached_files::open_files(&mut rt);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace Hopper");
    // Onto the Files tab's empty list.
    let [x, y, w, h] = rt.presented("files-tab").expect("the Files tab drawn").0;
    rt.drop_files(vec![receipt], Some((x + w / 2.0, y + h / 2.0)));
    settle(&mut rt);
    assert_eq!(super::attached_files::names(&rt), ["receipt.txt, 15 B"]);
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Grace Hopper", "the typing stays");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "and is committed as it's left");
}
