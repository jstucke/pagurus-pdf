//! Reopening a saved dynamic form (spec "Reading a form", story 9): `fixtures/viewer-test-form.pdf`
//! filled in, saved into the document and opened again as the form view opens it (read, then its
//! scripts opened) is as it was left: values, sections shown or hidden, instances and unbound
//! fields. A form state whose checksum doesn't match is ignored, so the form opens from its data.

use std::path::Path;
use std::sync::Arc;

mod common;

use common::{opened, snapshot};
use pdfcore::{Bytes, Document, Edit, apply_edits};
use xfa::{Form, NodeId, Packets, Presence, Scripts};

fn fixture() -> Bytes {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    Arc::new(std::fs::read(path).unwrap())
}

/// The form of document `pdf` as the form view opens it: read, then its scripts opened.
fn open(pdf: &Bytes) -> (Form, Scripts) {
    let p = Document::open(pdf.clone()).unwrap().form_packets().unwrap().unwrap();
    let form = Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap();
    opened(form)
}

/// `pdf` with `form` saved into it, as the viewer saves a filled-in form.
fn save(pdf: &Bytes, form: &Form) -> Bytes {
    let saved = form.saved_packets();
    let edit = Edit::FillForm { datasets: Arc::new(saved.datasets), form: Arc::new(saved.form) };
    let out = apply_edits(pdf, &[edit]).unwrap();
    assert!(out.starts_with(pdf), "an incremental update");
    out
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

/// The test form filled in as a reader would, through its scripts where it has them: a bound
/// field typed, the address hidden by the travel mode, a trip added with its button; a cost row
/// added (the fixture has no button for it) and its unbound kind typed, the unbound note typed
/// and the hint hidden (as a script could).
fn filled() -> (Bytes, Form) {
    let base = fixture();
    let (mut form, mut scripts) = open(&base);
    let name = at(&form, "Form1.Person.Name");
    scripts.commit(&mut form, name, Some("Grace Hopper".into()));
    let mode = at(&form, "Form1.Travel.Mode");
    scripts.choose(&mut form, mode, Some("car".into()));
    let add = at(&form, "Form1.AddTrip");
    scripts.press(&mut form, add);
    let place = at(&form, "Form1.Trip[2].Place");
    scripts.commit(&mut form, place, Some("Rome".into()));
    let costs = at(&form, "Form1.Costs");
    let cost = form.add_instance(costs, "Cost").unwrap();
    let kind = form.named_children(cost, "Kind")[0];
    scripts.commit(&mut form, kind, Some("Taxi".into()));
    let note = at(&form, "Form1.Note");
    scripts.commit(&mut form, note, Some("Changed".into()));
    form.set_presence(at(&form, "Form1.Hint"), Presence::Hidden);
    assert_eq!(scripts.take_errors(), Vec::<String>::new());
    (base, form)
}

#[test]
fn a_filled_form_saved_and_reopened_is_as_it_was_left() {
    let (base, form) = filled();
    let (again, _) = open(&save(&base, &form));
    assert!(again.state_applied(), "the saved form state's checksum matches");
    assert_eq!(value(&again, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    assert_eq!(value(&again, "Form1.Travel.Mode").as_deref(), Some("car"));
    assert_eq!(value(&again, "Form1.Travel.Documents").as_deref(), Some("Logbook"), "calculated");
    assert_eq!(presence(&again, "Form1.Travel.Address"), Presence::Hidden, "hidden by the change script");
    assert_eq!(value(&again, "Form1.Travel.Address.Street").as_deref(), Some("Main Street 1"), "kept while hidden");
    assert_eq!(count(&again, "Form1", "Trip"), 3);
    assert_eq!(value(&again, "Form1.Trip[2].Place").as_deref(), Some("Rome"));
    assert_eq!(count(&again, "Form1.Costs", "Cost"), 3, "rows of an unbound table");
    assert_eq!(value(&again, "Form1.Costs.Cost[2].Kind").as_deref(), Some("Taxi"));
    assert_eq!(value(&again, "Form1.Note").as_deref(), Some("Changed"), "unbound: from the form state");
    assert_eq!(presence(&again, "Form1.Hint"), Presence::Hidden, "a draw hidden");
    assert_eq!(snapshot(&again), snapshot(&form), "every node as it was left");
    assert_eq!(again.datasets(), form.datasets());
}

#[test]
fn a_reopened_form_saved_again_reopens_as_it_was_left_again() {
    let (base, form) = filled();
    let once = save(&base, &form);
    let (mut again, mut scripts) = open(&once);
    let costs = at(&again, "Form1.Costs");
    again.remove_instance(costs, "Cost", 0);
    let mode = at(&again, "Form1.Travel.Mode");
    scripts.choose(&mut again, mode, Some("other".into()));
    let place = at(&again, "Form1.Trip[0].Place");
    scripts.commit(&mut again, place, Some("Lisbon".into()));
    let twice = save(&once, &again);
    let (third, _) = open(&twice);
    assert!(third.state_applied());
    assert_eq!(presence(&third, "Form1.Travel.Address"), Presence::Visible);
    assert_eq!(value(&third, "Form1.Trip[0].Place").as_deref(), Some("Lisbon"));
    assert_eq!(count(&third, "Form1.Costs", "Cost"), 2);
    assert_eq!(value(&third, "Form1.Costs.Cost[1].Kind").as_deref(), Some("Taxi"));
    assert_eq!(snapshot(&third), snapshot(&again));
    let doc = Document::open(twice).unwrap();
    assert_eq!(doc.restrictions(), pdfcore::EditRestrictions::UsageRights, "the usage rights stay");
}

/// `pdf` with the checksum of its form packet changed in place (the fixture stores it
/// uncompressed): same length, so the cross-reference stays right.
fn with_wrong_checksum(pdf: &[u8]) -> Bytes {
    let p = Document::open(Arc::new(pdf.to_vec())).unwrap().form_packets().unwrap().unwrap();
    let state = xfa::xml::Xml::parse(p.get("form").unwrap()).unwrap();
    let stored = state.attr(state.root(), "checksum").unwrap().to_string();
    let attr = format!("checksum=\"{stored}\"");
    let at = pdf.windows(attr.len()).rposition(|w| w == attr.as_bytes()).expect("the last form packet's checksum");
    let wrong: String = stored.chars().rev().collect();
    assert_ne!(wrong, stored);
    let mut out = pdf.to_vec();
    let at = at + "checksum=\"".len();
    out[at..at + stored.len()].copy_from_slice(wrong.as_bytes());
    Arc::new(out)
}

#[test]
fn a_saved_form_whose_checksum_doesnt_match_opens_from_its_data() {
    let (base, mut form) = filled();
    // Presence the form state holds against the template's: a section and a draw shown, a
    // draw made invisible.
    form.set_presence(at(&form, "Form1.Travel.Address"), Presence::Visible);
    form.set_presence(at(&form, "Form1.Hint"), Presence::Visible);
    form.set_presence(at(&form, "Form1.Rule"), Presence::Invisible);
    let saved = form.saved_packets();
    let state = String::from_utf8(saved.form).unwrap();
    for entry in [r#"<subform name="Address" presence="visible""#, r#"<draw name="Hint" presence="visible""#] {
        assert!(state.contains(entry), "{state}");
    }
    let checksum = xfa::checksum(fixture_template().as_bytes(), &saved.datasets);
    let wrong: String = checksum.chars().rev().collect();
    let edit = Edit::FillForm {
        datasets: Arc::new(saved.datasets),
        form: Arc::new(state.replacen(&checksum, &wrong, 1).into_bytes()),
    };
    let (form, _) = open(&apply_edits(&base, &[edit]).unwrap());
    assert!(!form.state_applied());
    assert_eq!(value(&form, "Form1.Person.Name").as_deref(), Some("Grace Hopper"), "bound: from the data");
    assert_eq!(value(&form, "Form1.Travel.Mode").as_deref(), Some("car"));
    assert_eq!(count(&form, "Form1", "Trip"), 3, "one per data group");
    assert_eq!(value(&form, "Form1.Trip[2].Place").as_deref(), Some("Rome"));
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Hidden, "the template's presence");
    assert_eq!(presence(&form, "Form1.Hint"), Presence::Hidden);
    assert_eq!(presence(&form, "Form1.Rule"), Presence::Visible);
    assert_eq!(value(&form, "Form1.Note"), None, "unbound values were only in the form state");
    assert_eq!(count(&form, "Form1.Costs", "Cost"), 3, "one per receipt in the data (each row binds one)");
    assert_eq!(value(&form, "Form1.Costs.Cost[0].Receipt").as_deref(), Some("Invoice"));
    assert_eq!(value(&form, "Form1.Costs.Cost[2].Kind"), None, "unbound: only in the form state");
}

/// The test form's template.
fn fixture_template() -> String {
    let p = Document::open(fixture()).unwrap().form_packets().unwrap().unwrap();
    String::from_utf8(p.get("template").unwrap().to_vec()).unwrap()
}

#[test]
fn the_fixtures_form_state_with_a_wrong_checksum_is_ignored() {
    let (form, _) = open(&with_wrong_checksum(&fixture()));
    assert!(!form.state_applied());
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Hidden, "hidden until a change shows it");
    assert_eq!(value(&form, "Form1.Travel.Address.Street").as_deref(), Some("Main Street 1"));
    assert_eq!(presence(&form, "Form1.Hint"), Presence::Hidden);
    assert_eq!(value(&form, "Form1.Note"), None);
}
