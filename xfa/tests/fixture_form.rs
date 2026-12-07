//! Reading `fixtures/viewer-test-form.pdf` (see `make_fixture.rs`): the merge of its template
//! with its data, and its form state, applied only while its checksum matches.

use std::path::Path;
use std::sync::Arc;

mod common;

use pdfcore::{Document, FormPackets};
use xfa::{Form, Kind, Packets, Presence, ReadError};

fn packets_of(name: &str) -> FormPackets {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name);
    let doc = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    doc.form_packets().expect("a dynamic form").expect("readable packets")
}

/// The test form, read with its datasets packet changed by `change`.
fn read_with_data(change: impl Fn(&str) -> String) -> Form {
    let p = packets_of("viewer-test-form.pdf");
    let datasets = change(std::str::from_utf8(p.get("datasets").unwrap()).unwrap());
    Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: Some(datasets.as_bytes()),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap()
}

fn read() -> Form {
    read_with_data(str::to_string)
}

/// The value of the node at `path`.
fn value(form: &Form, path: &str) -> Option<String> {
    form.value(form.resolve(path).unwrap_or_else(|| panic!("no node {path}")))
}

fn presence(form: &Form, path: &str) -> Presence {
    form.node(form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))).presence
}

/// How many nodes named `name` the node at `parent` holds.
fn count(form: &Form, parent: &str, name: &str) -> usize {
    common::named_children(form, form.resolve(parent).unwrap(), name).len()
}

#[test]
fn the_packets_are_read_in_order() {
    let names: Vec<String> = packets_of("viewer-test-form.pdf").packets.into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["preamble", "config", "template", "localeSet", "datasets", "form", "postamble"]);
}

#[test]
fn fields_take_their_values_from_the_data() {
    let form = read();
    assert_eq!(value(&form, "Form1.Person.Name").as_deref(), Some("Ada Lovelace"));
    assert_eq!(value(&form, "Form1.Person.Born").as_deref(), Some("1815-12-10"));
    assert_eq!(value(&form, "Form1.Travel.Mode").as_deref(), Some("other"));
    assert_eq!(value(&form, "Form1.Travel.Address.Street").as_deref(), Some("Main Street 1"));
    assert_eq!(value(&form, "Form1.Choice").as_deref(), Some("no"));
}

#[test]
fn a_repeating_subform_gets_an_instance_per_data_group() {
    let form = read();
    assert_eq!(count(&form, "Form1", "Trip"), 2);
    assert_eq!(value(&form, "Form1.Trip[0].Place").as_deref(), Some("Berlin"));
    assert_eq!(value(&form, "Form1.Trip[1].Place").as_deref(), Some("Paris"));
}

#[test]
fn a_repeating_subform_without_data_gets_its_initial_instances() {
    let form =
        read_with_data(|d| d.replace("<Trip><Place>Berlin</Place></Trip>\n<Trip><Place>Paris</Place></Trip>", ""));
    assert_eq!(count(&form, "Form1", "Trip"), 0, "occur min 0, so initial 0");
    let form = read_with_data(|d| {
        d.replace("<Day>2026-12-01</Day><Lunch>1</Lunch><Dinner>0</Dinner>", "")
            .replace("<Day>2026-12-02</Day><Lunch>0</Lunch><Dinner>1</Dinner>", "")
    });
    assert_eq!(count(&form, "Form1.Meals", "Row"), 1, "occur min 1");
}

#[test]
fn transparent_table_rows_take_their_fields_flat_from_the_parents_data() {
    let form = read();
    assert_eq!(count(&form, "Form1.Meals", "Row"), 2);
    let row = |i: usize, f: &str| value(&form, &format!("Form1.Meals.Row[{i}].{f}"));
    assert_eq!(
        [row(0, "Day"), row(0, "Lunch"), row(0, "Dinner")],
        [Some("2026-12-01".into()), Some("1".into()), Some("0".into())]
    );
    assert_eq!(
        [row(1, "Day"), row(1, "Lunch"), row(1, "Dinner")],
        [Some("2026-12-02".into()), Some("0".into()), Some("1".into())]
    );
}

#[test]
fn transparent_rows_stop_at_their_maximum() {
    let row = "<Day>2026-12-01</Day><Lunch>1</Lunch><Dinner>0</Dinner>";
    let form = read_with_data(|d| d.replace(row, &row.repeat(6)));
    assert_eq!(count(&form, "Form1.Meals", "Row"), 5);
}

#[test]
fn fields_bound_globally_share_one_value_found_outside_their_scope() {
    let form = read();
    let header = form.resolve("Form1.Page1.Title").expect("the page area's field");
    assert_eq!(form.value(header).as_deref(), Some("Test form"));
    assert_eq!(value(&form, "Form1.Person.Title").as_deref(), Some("Test form"));
}

#[test]
fn a_plain_reference_binds_to_the_data_it_names() {
    assert_eq!(value(&read(), "Form1.Extra.Inner").as_deref(), Some("Found by reference"));
}

#[test]
fn unbound_fields_and_buttons_take_no_data() {
    let form = read();
    for path in ["Form1.Note", "Form1.AddTrip", "Form1.Costs.Cost.Kind"] {
        assert!(!form.is_bound(form.resolve(path).unwrap()), "{path}");
    }
    let data = xfa::xml::Xml::parse(&form.saved_packets().datasets).unwrap();
    let names: Vec<&str> = data.descendants(data.root()).into_iter().map(|e| data.name(e)).collect();
    assert!(!names.iter().any(|n| ["Note", "AddTrip", "Kind", "Amount"].contains(n)), "{names:?}");
}

#[test]
fn a_bound_field_without_data_gets_new_data_with_its_default() {
    let form = read_with_data(|d| d.replace("<Documents>Ticket</Documents>", ""));
    let documents = form.resolve("Form1.Travel.Documents").unwrap();
    assert!(form.is_bound(documents));
    assert_eq!(form.value(documents).as_deref(), Some("Ticket"), "the template's default");
}

#[test]
fn the_form_state_applies_when_its_checksum_matches() {
    let form = read();
    assert!(form.state_applied());
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Visible);
    assert_eq!(presence(&form, "Form1.Hint"), Presence::Visible);
    assert_eq!(value(&form, "Form1.Note").as_deref(), Some("Kept in the form state."));
    assert_eq!(count(&form, "Form1.Costs", "Cost"), 2, "from the state, though the data has one receipt");
    let cost = |i: usize, f: &str| value(&form, &format!("Form1.Costs.Cost[{i}].{f}"));
    assert_eq!(
        [cost(0, "Kind"), cost(0, "Amount"), cost(0, "Receipt")],
        [Some("Hotel".into()), Some("120,00 EUR".into()), Some("Invoice".into())]
    );
    assert_eq!(
        [cost(1, "Kind"), cost(1, "Amount"), cost(1, "Receipt")],
        [Some("Fee".into()), Some("45,50 EUR".into()), None]
    );
    assert!(form.is_bound(form.resolve("Form1.Costs.Cost[1].Receipt").unwrap()), "the added row's field gets data");
}

#[test]
fn the_form_state_is_ignored_when_the_data_changed() {
    let form = read_with_data(|d| d.replace("Ada Lovelace", "Grace Hopper"));
    assert!(!form.state_applied());
    assert_eq!(value(&form, "Form1.Person.Name").as_deref(), Some("Grace Hopper"));
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Hidden);
    assert_eq!(presence(&form, "Form1.Hint"), Presence::Hidden);
    let shows = |path| form.is_visible(form.resolve(path).unwrap());
    assert!(!shows("Form1.Travel.Address.Street"), "in a hidden section, though visible itself");
    assert!(shows("Form1.Travel.Mode"));
    assert_eq!(value(&form, "Form1.Note"), None);
    assert_eq!(count(&form, "Form1.Costs", "Cost"), 1, "one per receipt in the data");
    assert_eq!(value(&form, "Form1.Costs.Cost.Kind"), None);
}

#[test]
fn the_form_state_is_ignored_without_a_checksum_or_packet() {
    let p = packets_of("viewer-test-form.pdf");
    let state = String::from_utf8(p.get("form").unwrap().to_vec()).unwrap();
    let without = without_checksum(&state);
    let packets =
        |form| Packets { template: p.get("template").unwrap(), datasets: p.get("datasets"), form, locale_set: None };
    for form in [Some(without.as_bytes()), None] {
        let read = Form::read(&packets(form)).unwrap();
        assert!(!read.state_applied());
        assert_eq!(presence(&read, "Form1.Travel.Address"), Presence::Hidden);
    }
}

/// `state` without its `checksum="…"` attribute.
fn without_checksum(state: &str) -> String {
    let start = state.find(" checksum=\"").unwrap();
    let end = state[start + 11..].find('"').unwrap() + start + 12;
    format!("{}{}", &state[..start], &state[end..])
}

#[test]
fn every_node_keeps_the_template_order() {
    let form = read();
    let root = form.node(form.root());
    let kinds: Vec<(Kind, Option<String>)> =
        root.children.iter().map(|&c| (form.node(c).kind, form.node(c).name.clone())).collect();
    let kinds: Vec<(Kind, Option<&str>)> = kinds.iter().map(|(k, n)| (*k, n.as_deref())).collect();
    assert_eq!(
        kinds,
        [
            (Kind::PageSet, None),
            (Kind::Subform, Some("Person")),
            (Kind::Subform, Some("Travel")),
            (Kind::Subform, Some("Trip")),
            (Kind::Subform, Some("Trip")),
            (Kind::Subform, None),
            (Kind::Subform, Some("Meals")),
            (Kind::Subform, Some("Costs")),
            (Kind::Field, Some("Note")),
            (Kind::ExclGroup, Some("Choice")),
            (Kind::Draw, Some("Hint")),
            (Kind::Draw, Some("Rule")),
            (Kind::Draw, Some("Rich")),
            (Kind::Subform, Some("Extra")),
        ]
    );
}

#[test]
fn a_form_outside_the_subset_names_what_it_lacks() {
    let p = packets_of("viewer-test-form-unsupported.pdf");
    let read = Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: None,
        locale_set: None,
    });
    assert_eq!(read.err(), Some(ReadError::Unsupported(vec!["barcode fields".into()])));
}

#[test]
fn a_packet_that_isnt_xml_is_unreadable() {
    let p = packets_of("viewer-test-form.pdf");
    let template = p.get("template").unwrap();
    let broken = Packets { template: b"<template><subform>", datasets: None, form: None, locale_set: None };
    assert_eq!(Form::read(&broken).err(), Some(ReadError::Unreadable("template")));
    let broken = Packets { template, datasets: Some(b"<xfa:datasets"), form: None, locale_set: None };
    assert_eq!(Form::read(&broken).err(), Some(ReadError::Unreadable("datasets")));
}

/// The test form read with its data and form state changed by `data` and `state`; the state's
/// checksum is made to match the changed data.
fn read_changed(data: impl Fn(&str) -> String, state: impl Fn(&str) -> String) -> Form {
    let p = packets_of("viewer-test-form.pdf");
    let template = p.get("template").unwrap();
    let old_data = std::str::from_utf8(p.get("datasets").unwrap()).unwrap();
    let datasets = data(old_data);
    let old_state = std::str::from_utf8(p.get("form").unwrap()).unwrap();
    let state = state(old_state)
        .replace(&xfa::checksum(template, old_data.as_bytes()), &xfa::checksum(template, datasets.as_bytes()));
    let form = Form::read(&Packets {
        template,
        datasets: Some(datasets.as_bytes()),
        form: Some(state.as_bytes()),
        locale_set: None,
    });
    let form = form.unwrap();
    assert!(form.state_applied());
    form
}

const TRIPS: &str = "<Trip><Place>Berlin</Place></Trip>\n<Trip><Place>Paris</Place></Trip>";

#[test]
fn the_form_state_can_leave_no_instance() {
    let form = read_changed(str::to_string, |s| s.replace(r#"<subform name="Trip"/><subform name="Trip"/>"#, ""));
    assert_eq!(count(&form, "Form1", "Trip"), 0, "after its instance manager, none");
}

#[test]
fn the_form_state_adds_instances_the_data_has_none_for_in_template_order() {
    let form = read_changed(|d| d.replace(TRIPS, ""), str::to_string);
    assert_eq!(count(&form, "Form1", "Trip"), 2);
    let root = form.node(form.root());
    let names: Vec<Option<String>> = root.children.iter().map(|&c| form.node(c).name.clone()).collect();
    let names: Vec<Option<&str>> = names.iter().map(|n| n.as_deref()).collect();
    assert_eq!(&names[2..6], [Some("Travel"), Some("Trip"), Some("Trip"), None]);
    assert!(form.is_bound(form.resolve("Form1.Trip[1].Place").unwrap()), "with new data");
}

#[test]
fn only_values_the_form_state_overrides_are_applied() {
    let form = read_changed(str::to_string, |s| {
        s.replace(r#"<field name="Note"><value override="1">"#, r#"<field name="Note"><value>"#)
    });
    assert_eq!(value(&form, "Form1.Note"), None);
}

/// What the field at `path` shows.
fn shown(form: &Form, path: &str) -> Option<String> {
    form.formatted_value(form.resolve(path).unwrap_or_else(|| panic!("no node {path}")))
}

#[test]
fn fields_show_dates_in_the_forms_locale_and_lists_their_display_items() {
    let form = read();
    assert_eq!(shown(&form, "Form1.Person.Born").as_deref(), Some("10. Dezember 1815"));
    assert_eq!(shown(&form, "Form1.Meals.Row.Day").as_deref(), Some("01.12.2026"));
    assert_eq!(shown(&form, "Form1.Travel.Mode").as_deref(), Some("Other place"), "the item saved as other");
    assert_eq!(shown(&form, "Form1.Costs.Cost.Kind").as_deref(), Some("Hotel"), "one list: shown as saved");
}
