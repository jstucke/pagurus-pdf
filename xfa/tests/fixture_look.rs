//! How `fixtures/viewer-test-form.pdf` (see `make_fixture.rs`) shows in the form view: sizes in
//! points, layouts, captions, controls, draws and the first page area's header.

use std::path::Path;
use std::sync::Arc;

use pdfcore::Document;
use xfa::{Content, Control, Form, Layout, NodeId, Packets, Placement};

const MM: f32 = 72.0 / 25.4;

fn read() -> Form {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    let doc = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    let p = doc.form_packets().unwrap().unwrap();
    Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap()
}

fn at(form: &Form, path: &str) -> NodeId {
    form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn close(a: Option<f32>, mm: f32) -> bool {
    a.is_some_and(|a| (a - mm * MM).abs() < 0.01)
}

#[test]
fn sizes_come_in_points_and_captions_take_their_reserve() {
    let form = read();
    let born = form.look(at(&form, "Form1.Person.Born"));
    assert!(close(born.w, 60.0) && close(born.h, 9.0), "{:?} {:?}", born.w, born.h);
    let caption = born.caption.expect("a caption");
    assert_eq!(caption.text.text, "Born");
    assert_eq!(caption.placement, Placement::Left);
    assert!(close(caption.reserve, 20.0));
    let name = form.look(at(&form, "Form1.Person.Name"));
    assert_eq!(name.h, None, "grows");
    assert!(close(name.min_h, 9.0));
    assert_eq!(name.caption.unwrap().placement, Placement::Top);
}

#[test]
fn layouts_and_table_columns() {
    let form = read();
    assert_eq!(form.look(at(&form, "Form1")).layout, Layout::Tb);
    assert_eq!(form.look(at(&form, "Form1.Person")).layout, Layout::LrTb);
    let Layout::Table(meals) = form.look(at(&form, "Form1.Meals")).layout else { panic!("a table") };
    assert_eq!(meals.len(), 3);
    assert!(close(meals[0], 40.0) && close(meals[2], 30.0));
    let Layout::Table(costs) = form.look(at(&form, "Form1.Costs")).layout else { panic!("a table") };
    assert_eq!(costs[2], None, "-1 shares the rest");
    assert_eq!(form.look(at(&form, "Form1.Meals.Row")).layout, Layout::Row);
    let buttons = form.node(at(&form, "Form1.AddTrip")).parent.unwrap();
    assert_eq!(form.look(buttons).layout, Layout::Position);
    let add = form.look(at(&form, "Form1.AddTrip"));
    assert!(close(add.x, 0.0) && close(add.y, 0.0));
    assert!(close(form.look(at(&form, "Form1.RemoveTrip")).x, 25.0));
}

#[test]
fn fields_have_their_controls_and_checkboxes_their_state() {
    let form = read();
    let control = |p| form.control(at(&form, p));
    assert_eq!(control("Form1.Person.Name"), Some(Control::Text { multi_line: false, comb: None }));
    assert_eq!(control("Form1.Person.Code"), Some(Control::Text { multi_line: false, comb: Some(5) }));
    assert_eq!(control("Form1.Note"), Some(Control::Text { multi_line: true, comb: None }));
    assert_eq!(control("Form1.Person.Born"), Some(Control::DateTime));
    assert_eq!(control("Form1.Person.Count"), Some(Control::Numeric));
    assert_eq!(control("Form1.Travel.Mode"), Some(Control::Choice));
    assert_eq!(control("Form1.Meals.Row.Lunch"), Some(Control::Check { round: false }));
    assert_eq!(control("Form1.Choice.Yes"), Some(Control::Check { round: true }));
    assert_eq!(control("Form1.AddTrip"), Some(Control::Button));
    assert_eq!(control("Form1.Hint"), None, "a draw");
    assert!(form.is_on(at(&form, "Form1.Meals.Row.Lunch")));
    assert!(!form.is_on(at(&form, "Form1.Meals.Row.Dinner")));
    assert!(form.is_on(at(&form, "Form1.Choice.No")) && !form.is_on(at(&form, "Form1.Choice.Yes")));
}

#[test]
fn draws_hold_text_rich_text_and_lines() {
    let form = read();
    let Content::Text(heading) = form.content(at(&form, "Form1.Page1.Heading")) else { panic!("text") };
    assert_eq!(heading.text, "Pagurus PDF test form");
    let font = form.look(at(&form, "Form1.Page1.Heading")).font;
    assert!(font.bold && (font.size - 14.0).abs() < 0.01);
    assert_eq!(form.look(at(&form, "Form1.Hint")).font.size, 10.0, "the default");
    assert!(matches!(form.content(at(&form, "Form1.Rule")), Content::Line { .. }));
    let Content::Text(rich) = form.content(at(&form, "Form1.Rich")) else { panic!("text") };
    assert_eq!(rich.text, "Plain, bold and italic.\nA second line.");
    let styled = |word: &str| {
        let start = rich.text.find(word).unwrap();
        rich.runs
            .iter()
            .find(|r| r.start <= start && start < r.end)
            .map(|r| (r.bold == Some(true), r.italic == Some(true)))
    };
    assert_eq!(styled("bold"), Some((true, false)));
    assert_eq!(styled("italic"), Some((false, true)));
    assert_eq!(styled("Plain").unwrap_or_default(), (false, false));
}

#[test]
fn the_first_page_areas_header_lies_above_its_content_area() {
    let form = read();
    assert!(close(Some(form.width()), 190.0));
    let header = form.header().expect("a header");
    assert!(close(Some(header.height), 12.0), "from the heading's top to the content area's");
    let names: Vec<_> = header.items.iter().map(|(id, _)| form.node(*id).name.clone().unwrap()).collect();
    assert_eq!(names, ["Heading", "Title"]);
    let [x, y] = header.items[1].1;
    assert!(close(Some(x), 110.0) && close(Some(y), 0.0), "beside the content area's left edge");
}
