//! Filling in `fixtures/viewer-test-form.pdf` (see `make_fixture.rs`): setting values, checking
//! boxes and radio buttons, going back to an earlier state of the form, and the datasets packet
//! written from it.

use std::path::Path;
use std::sync::Arc;

use pdfcore::{Document, FormPackets};
use xfa::{Form, Packets};

fn packets() -> FormPackets {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    let doc = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    doc.form_packets().expect("a dynamic form").expect("readable packets")
}

/// The test form, its datasets packet `datasets` if given.
fn read(datasets: Option<&[u8]>) -> Form {
    let p = packets();
    Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: datasets.or(p.get("datasets")),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap()
}

fn at(form: &Form, path: &str) -> xfa::NodeId {
    form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn value(form: &Form, path: &str) -> Option<String> {
    form.value(at(form, path))
}

#[test]
fn a_value_set_shows_through_its_picture_and_in_every_field_bound_to_it() {
    let mut form = read(None);
    let born = at(&form, "Form1.Person.Born");
    assert!(form.commit_text(born, "2026-12-04").changed);
    assert_eq!(form.formatted_value(born).as_deref(), Some("4. Dezember 2026"));
    assert!(!form.commit_text(born, "2026-12-04").changed, "the same value again changes nothing");
    let title = at(&form, "Form1.Person.Title");
    form.commit_text(title, "Changed");
    assert_eq!(value(&form, "Form1.Page1.Title").as_deref(), Some("Changed"), "bound globally to the same data");
    let note = at(&form, "Form1.Note");
    form.commit_text(note, "");
    assert_eq!(form.value(note), None, "an unbound field cleared");
}

#[test]
fn checkboxes_toggle_between_their_items_and_a_radio_button_turns_its_group_to_it() {
    let mut form = read(None);
    let lunch = at(&form, "Form1.Meals.Row[1].Lunch");
    assert!(!form.is_on(lunch));
    assert!(form.check(lunch, true).changed);
    assert!(form.is_on(lunch));
    assert_eq!(form.value(lunch).as_deref(), Some("1"));
    form.check(lunch, false);
    assert_eq!(form.value(lunch).as_deref(), Some("0"), "its off item");
    let (yes, no) = (at(&form, "Form1.Choice.Yes"), at(&form, "Form1.Choice.No"));
    assert!(form.is_on(no));
    assert!(form.check(yes, true).changed);
    assert!(form.is_on(yes) && !form.is_on(no));
    assert_eq!(value(&form, "Form1.Choice").as_deref(), Some("yes"));
    assert!(!form.check(yes, false).changed, "a radio button turns off only by another");
}

#[test]
fn a_state_taken_comes_back_with_its_values() {
    let mut form = read(None);
    let before = form.state();
    let (name, note) = (at(&form, "Form1.Person.Name"), at(&form, "Form1.Note"));
    form.commit_text(name, "Grace Hopper");
    form.commit_text(note, "Changed");
    let after = form.state();
    form.restore(&before);
    assert_eq!(form.value(name).as_deref(), Some("Ada Lovelace"));
    assert_eq!(form.value(note).as_deref(), Some("Kept in the form state."));
    form.restore(&after);
    assert_eq!(form.value(name).as_deref(), Some("Grace Hopper"));
    assert_eq!(form.value(note).as_deref(), Some("Changed"));
}

#[test]
fn the_datasets_packet_written_reads_back_with_the_values_set() {
    let mut form = read(None);
    form.commit_text(at(&form, "Form1.Person.Name"), "Grace <Hopper> & Co");
    form.commit_text(at(&form, "Form1.Person.Born"), "2026-12-04");
    form.check(at(&form, "Form1.Meals.Row[1].Lunch"), true);
    let written = form.saved_packets().datasets;
    let text = std::str::from_utf8(&written).unwrap();
    assert!(text.starts_with("<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\">"), "{text}");
    let again = read(Some(&written));
    assert_eq!(value(&again, "Form1.Person.Name").as_deref(), Some("Grace <Hopper> & Co"));
    assert_eq!(value(&again, "Form1.Person.Born").as_deref(), Some("2026-12-04"));
    assert_eq!(value(&again, "Form1.Meals.Row[1].Lunch").as_deref(), Some("1"));
    assert_eq!(value(&again, "Form1.Trip[1].Place").as_deref(), Some("Paris"), "what wasn't changed stays");
    assert_eq!(value(&again, "Form1.Extra.Inner").as_deref(), Some("Found by reference"));
}

#[test]
fn read_only_fields_and_what_a_field_takes_come_from_the_template() {
    let form = read(None);
    assert!(form.is_read_only(at(&form, "Form1.Travel.Documents")), "access=\"readOnly\"");
    assert!(form.is_read_only(at(&form, "Form1.Page1.Title")));
    assert!(!form.is_read_only(at(&form, "Form1.Person.Name")));
    let kept = |path, typed| form.limit_typed(at(&form, path), typed).into_iter().map(|(_, c)| c).collect::<String>();
    assert_eq!(kept("Form1.Person.Code", "1234567"), "12345", "its comb's cells, and maxChars");
    assert_eq!(kept("Form1.Person.Name", "Ada Lovelace"), "Ada Lovelace", "no limit");
    assert_eq!(kept("Form1.Person.Count", "3 Tage"), "3 ", "a number");
}
