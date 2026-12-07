//! App tests for the form's scripts in the form view (see `form`): a choice that shows a
//! section, a button that adds an instance, both undone as one edit with what the scripts did,
//! a FormCalc calculation following what's typed, and a script's message in a dialog.

use super::form_fill::{type_text, typing_over};
use super::*;

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

fn form(rt: &Runtime<State>) -> &xfa::Form {
    &rt.state.doc.as_ref().unwrap().form.as_ref().unwrap().form
}

/// A click in the middle of element `key`, and frames for what it does.
fn click_key(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

fn choose(rt: &mut Runtime<State>, list: &str, item: &str) {
    click_key(rt, &format!("{list}/list-trigger"));
    let option = rt.elements().into_iter().find(|e| e.role == "option" && e.label.as_deref() == Some(item)).unwrap();
    let [x, y, w, h] = option.rect;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

fn undo(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.undo(tx));
    settle(rt);
}

#[test]
fn a_choice_whose_script_hides_a_section_is_one_edit_with_it() {
    let mut rt = app_on(FORM);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some(), "shown by the form state");
    choose(&mut rt, "xfa:Form1.Travel.Mode", "Car");
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_none(), "hidden by the change script");
    assert_eq!(shown_text(&rt, "xfa:Form1.Travel.Documents/value"), "Logbook", "the calculation ran");
    choose(&mut rt, "xfa:Form1.Travel.Mode", "Other place");
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some());
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_none());
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some(), "back as it opened");
    assert_eq!(shown_text(&rt, "xfa:Form1.Travel.Documents/value"), "Ticket");
    assert!(!rt.state.can_undo());
}

#[test]
fn typing_a_number_runs_the_formcalc_calculation_on_it_and_undo_takes_both_back() {
    let mut rt = app_on(FORM);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "7.5", "3 at 2.5");
    typing_over(&mut rt, "Form1.Person.Count");
    type_text(&mut rt, "4");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "10");
    undo(&mut rt);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "7.5");
    assert!(!rt.state.can_undo(), "one edit with the typing");
}

#[test]
fn the_plus_button_adds_an_instance_that_takes_input_and_undo_takes_it_away() {
    let mut rt = app_on(FORM);
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "two trips");
    click_key(&mut rt, "xfa:Form1.AddTrip");
    assert!(rt.state.can_undo(), "an edit");
    click_key(&mut rt, "xfa:Form1.Trip[2].Place/value");
    type_key(&mut rt, "Rome", Mods::default());
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    let place = form(&rt).resolve("Form1.Trip[2].Place").unwrap();
    assert_eq!(form(&rt).value(place).as_deref(), Some("Rome"), "the new trip's field takes input");
    undo(&mut rt);
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "the trip is gone again");
    assert_eq!(form(&rt).named_children(form(&rt).root(), "Trip").len(), 2);
}

#[test]
fn a_scripts_message_shows_in_a_dialog_and_changes_nothing() {
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddTrip");
    assert!(overlay(&rt, "formmessage-dialog").is_none());
    click_key(&mut rt, "xfa:Form1.AddTrip");
    let texts = overlay_texts(&rt, "formmessage-dialog");
    assert!(texts.iter().any(|t| t == "Three trips at most."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Add trip"), "its title: {texts:?}");
    click_key(&mut rt, "formmessage-ok");
    assert!(overlay(&rt, "formmessage-dialog").is_none());
    undo(&mut rt);
    assert_eq!(form(&rt).named_children(form(&rt).root(), "Trip").len(), 2, "the press at the limit was no edit");
}
