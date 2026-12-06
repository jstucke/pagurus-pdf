//! Saving `fixtures/viewer-test-form.pdf` (see `make_fixture.rs`): the datasets and form packets
//! a filled-in form writes, which read back as the form was left (values, sections shown or
//! hidden, instances, unbound fields), the form state applied as its checksum matches; and the
//! document they're saved into.

use std::path::Path;
use std::sync::Arc;

use pdfcore::{Document, FormPackets};
use xfa::{Form, NodeId, Packets, Presence, SavedPackets};

fn packets() -> FormPackets {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    let doc = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    doc.form_packets().expect("a dynamic form").expect("readable packets")
}

/// The test form as it opens.
fn read() -> Form {
    let p = packets();
    Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap()
}

/// The test form read from what `form` saves (its template and locales as they were).
fn reopen(form: &Form) -> (Form, SavedPackets) {
    let saved = form.saved_packets();
    let p = packets();
    let again = Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: Some(&saved.datasets),
        form: Some(&saved.form),
        locale_set: p.get("localeSet"),
    })
    .unwrap();
    (again, saved)
}

fn at(form: &Form, path: &str) -> NodeId {
    form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn value(form: &Form, path: &str) -> Option<String> {
    form.value(at(form, path))
}

fn presence(form: &Form, path: &str) -> Presence {
    form.node(at(form, path)).presence
}

fn count(form: &Form, parent: &str, name: &str) -> usize {
    form.instances(at(form, parent), name).len()
}

#[test]
fn the_saved_packets_read_back_with_the_form_state_applied() {
    let (again, saved) = reopen(&read());
    assert!(again.state_applied(), "the checksum matches the template and the saved data");
    let checksum = xfa::checksum(packets().get("template").unwrap(), &saved.datasets);
    let text = std::str::from_utf8(&saved.form).unwrap();
    assert!(
        text.starts_with(&format!(
            "<form checksum=\"{checksum}\" xmlns=\"http://www.xfa.org/schema/xfa-form/2.8/\"><subform name=\"Form1\">"
        )),
        "{text}"
    );
}

#[test]
fn values_presence_and_instances_come_back_as_they_were_left() {
    let mut form = read();
    form.set_value(at(&form, "Form1.Person.Name"), Some("Grace Hopper".into()));
    form.set_presence(at(&form, "Form1.Travel.Address"), Presence::Hidden);
    form.set_presence(at(&form, "Form1.Hint"), Presence::Hidden);
    form.set_presence(at(&form, "Form1.Rule"), Presence::Invisible);
    let root = form.root();
    form.add_instance(root, "Trip").unwrap();
    let costs = at(&form, "Form1.Costs");
    let cost = form.add_instance(costs, "Cost").unwrap();
    let kind = form.named_children(cost, "Kind")[0];
    form.set_value(kind, Some("Taxi".into()));
    form.set_value(at(&form, "Form1.Note"), None);
    let (again, _) = reopen(&form);
    assert_eq!(value(&again, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    assert_eq!(presence(&again, "Form1.Travel.Address"), Presence::Hidden);
    assert_eq!(presence(&again, "Form1.Hint"), Presence::Hidden);
    assert_eq!(presence(&again, "Form1.Rule"), Presence::Invisible);
    assert_eq!(count(&again, "Form1", "Trip"), 3);
    assert_eq!(count(&again, "Form1.Costs", "Cost"), 3, "rows of an unbound table, from the form state alone");
    assert_eq!(value(&again, "Form1.Costs.Cost[1].Kind").as_deref(), Some("Fee"));
    assert_eq!(value(&again, "Form1.Costs.Cost[2].Kind").as_deref(), Some("Taxi"));
    assert_eq!(value(&again, "Form1.Note"), None, "an unbound field cleared stays cleared");
    assert_eq!(value(&again, "Form1.Travel.Address.Street").as_deref(), Some("Main Street 1"), "kept while hidden");
}

#[test]
fn a_repeating_subform_without_instances_keeps_its_instance_manager() {
    let mut form = read();
    let root = form.root();
    form.set_instance_count(root, "Trip", 0);
    let (again, saved) = reopen(&form);
    assert_eq!(count(&again, "Form1", "Trip"), 0);
    let text = std::str::from_utf8(&saved.form).unwrap();
    assert!(text.contains("<instanceManager name=\"_Trip\"/>"), "{text}");
}

#[test]
fn of_fields_and_draws_of_one_name_those_before_a_changed_one_are_written_too() {
    let mut form = read();
    // The table head's three unnamed draws: only the last one changes.
    let head = at(&form, "Form1.Meals.Head");
    let third = form.node(head).children[2];
    form.set_presence(third, Presence::Hidden);
    let (again, _) = reopen(&form);
    let head = at(&again, "Form1.Meals.Head");
    let presences: Vec<Presence> = again.node(head).children.iter().map(|&c| again.node(c).presence).collect();
    assert_eq!(presences, [Presence::Visible, Presence::Visible, Presence::Hidden]);
}

#[test]
fn a_saved_document_reopens_with_the_form_state_whose_checksum_matches_its_packets() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    let base = Arc::new(std::fs::read(path).unwrap());
    let mut form = read();
    form.set_presence(at(&form, "Form1.Hint"), Presence::Hidden);
    form.set_value(at(&form, "Form1.Note"), Some("Saved".into()));
    let saved = form.saved_packets();
    let edit = pdfcore::Edit::FillForm { datasets: Arc::new(saved.datasets), form: Arc::new(saved.form) };
    let out = pdfcore::apply_edits(&base, &[edit]).unwrap();
    assert!(out.starts_with(&base), "the original's bytes come first");
    let p = Document::open(out).unwrap().form_packets().unwrap().unwrap();
    let state = xfa::xml::Xml::parse(p.get("form").unwrap()).unwrap();
    let stored = state.attr(state.root(), "checksum").unwrap();
    assert_eq!(stored, xfa::checksum(p.get("template").unwrap(), p.get("datasets").unwrap()));
    let again = Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap();
    assert!(again.state_applied());
    assert_eq!(presence(&again, "Form1.Hint"), Presence::Hidden);
    assert_eq!(value(&again, "Form1.Note").as_deref(), Some("Saved"));
}
