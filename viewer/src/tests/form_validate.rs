//! App tests for required and invalid fields in the form view (see `form`, story 6): required
//! fields carry a mark, a field's problem is flagged once it's left and every problem after a
//! save, a note counts the flags, and saving still writes the half-filled form.

use super::form_fill::{click_key, click_value, saved_data, type_text, typing_over, undo, value};
use super::save::{TempDir, ctrl_s};
use super::*;
use crate::form::{INVALID_HELP, MISSING_HELP, REQUIRED_HELP};

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

/// The box of form field `path`'s value (or radio group's buttons), as drawn.
fn field_box(rt: &Runtime<State>, path: &str) -> rune::ElementInfo {
    let key = format!("xfa:{path}/field");
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("no {key}"))
}

/// What field `path`'s tooltip says: whether it's required, or what's wrong.
fn help(rt: &Runtime<State>, path: &str) -> Option<String> {
    field_box(rt, path).help
}

/// The note above the form counting the flags, if it shows.
fn note(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some("form-flags")).and_then(|e| e.text)
}

/// Ctrl+S, through the overwrite warning.
fn save(rt: &mut Runtime<State>) {
    ctrl_s(rt);
    if overlay(rt, "saveprompt-dialog").is_some() {
        super::edits::press(rt, "saveprompt-save");
    }
}

fn leave(rt: &mut Runtime<State>) {
    key(rt, Key::Tab);
    settle(rt);
}

#[test]
fn leaving_a_required_field_empty_flags_it_and_a_save_still_writes() {
    let dir = TempDir::new("form-required");
    let file = dir.copy_fixture(FORM, "form.pdf");
    let mut rt = app_on(file.to_str().unwrap());
    assert_eq!(help(&rt, "Form1.Person.Name").as_deref(), Some(REQUIRED_HELP), "marked");
    assert_eq!(help(&rt, "Form1.Person.Title"), None, "not required");
    assert_eq!(note(&rt), None);

    typing_over(&mut rt, "Form1.Person.Name");
    key(&mut rt, Key::Backspace);
    assert_eq!(help(&rt, "Form1.Person.Name").as_deref(), Some(REQUIRED_HELP), "not flagged while typing");
    leave(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Name"), None);
    let flagged = field_box(&rt, "Form1.Person.Name");
    assert_eq!(flagged.help.as_deref(), Some(MISSING_HELP));
    assert_ne!(flagged.fill, field_box(&rt, "Form1.Person.Title").fill, "its box is tinted");
    assert_eq!(note(&rt).as_deref(), Some("1 required field is empty. The form can still be saved."));

    save(&mut rt);
    assert!(!rt.state.dirty(), "saved");
    let doc = pdfcore::Document::open(Arc::new(std::fs::read(&file).unwrap())).unwrap();
    let data = String::from_utf8(doc.form_packets().unwrap().unwrap().get("datasets").unwrap().to_vec()).unwrap();
    assert!(data.contains("<Name/>") || data.contains("<Name></Name>"), "the empty name written: {data}");
    let toast = overlay_texts(&rt, "savedwithflags");
    assert!(
        toast.iter().any(|t| t == "Saved. 2 required fields are empty."),
        "the untouched receipt is flagged too: {toast:?}"
    );

    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace Hopper");
    leave(&mut rt);
    assert_eq!(help(&rt, "Form1.Person.Name").as_deref(), Some(REQUIRED_HELP), "the flag goes with the problem");
    assert_eq!(note(&rt).as_deref(), Some("1 required field is empty. The form can still be saved."));
}

#[test]
fn a_required_field_not_left_yet_is_flagged_only_after_a_save() {
    let dir = TempDir::new("form-required-unleft");
    let file = dir.copy_fixture(FORM, "form.pdf");
    let mut rt = app_on(file.to_str().unwrap());
    // The second cost row's receipt is required and empty in the data.
    assert_eq!(help(&rt, "Form1.Costs.Cost[1].Receipt").as_deref(), Some(REQUIRED_HELP));
    assert_eq!(note(&rt), None, "nothing left yet");
    // An edit elsewhere, so there's something to save.
    typing_over(&mut rt, "Form1.Person.Title");
    type_text(&mut rt, "Draft");
    leave(&mut rt);
    assert_eq!(note(&rt), None);
    save(&mut rt);
    assert!(!rt.state.dirty());
    assert_eq!(help(&rt, "Form1.Costs.Cost[1].Receipt").as_deref(), Some(MISSING_HELP));
    assert_eq!(note(&rt).as_deref(), Some("1 required field is empty. The form can still be saved."));
}

#[test]
fn a_value_that_doesnt_fit_its_picture_is_flagged_when_left_and_undo_takes_the_flag_away() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Born");
    type_text(&mut rt, "next week");
    leave(&mut rt);
    assert_eq!(value(&rt, "Form1.Person.Born").as_deref(), Some("next week"), "stored as typed");
    assert!(saved_data(&rt).contains("<Born>next week</Born>"), "kept: saving is never blocked");
    assert_eq!(help(&rt, "Form1.Person.Born").as_deref(), Some(INVALID_HELP));
    assert_eq!(note(&rt).as_deref(), Some("1 field has a value that doesn't fit. The form can still be saved."));
    undo(&mut rt);
    assert_eq!(help(&rt, "Form1.Person.Born"), None);
    assert_eq!(note(&rt), None);
}

#[test]
fn a_flag_coming_or_going_doesnt_move_the_form() {
    let mut rt = app_on(FORM);
    let sheet = |rt: &Runtime<State>| rt.presented("form-sheet").expect("the sheet drawn").0;
    let before = sheet(&rt);
    typing_over(&mut rt, "Form1.Person.Name");
    key(&mut rt, Key::Backspace);
    leave(&mut rt);
    assert!(note(&rt).is_some(), "flagged");
    assert_eq!(sheet(&rt), before);
}

#[test]
fn a_row_removed_and_brought_back_by_undo_keeps_its_flag() {
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddTrip");
    click_value(&mut rt, "Form1.Trip[2].Place");
    leave(&mut rt);
    assert_eq!(help(&rt, "Form1.Trip[2].Place").as_deref(), Some(MISSING_HELP), "left empty");
    click_key(&mut rt, "xfa:Form1.RemoveTrip");
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "removed");
    assert_eq!(note(&rt), None);
    undo(&mut rt);
    assert_eq!(help(&rt, "Form1.Trip[2].Place").as_deref(), Some(MISSING_HELP), "flagged as it was");
}

#[test]
fn a_row_added_after_an_undo_is_not_flagged_as_the_one_undone() {
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddTrip");
    click_value(&mut rt, "Form1.Trip[2].Place");
    leave(&mut rt);
    assert_eq!(help(&rt, "Form1.Trip[2].Place").as_deref(), Some(MISSING_HELP));
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "the row undone");
    click_key(&mut rt, "xfa:Form1.AddTrip");
    assert_eq!(help(&rt, "Form1.Trip[2].Place").as_deref(), Some(REQUIRED_HELP), "a new row, not left yet");
}
