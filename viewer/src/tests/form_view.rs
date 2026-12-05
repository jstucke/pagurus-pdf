//! App tests for the form view (see the glossary): a dynamic form shows its fields, text and
//! sections instead of its pages, read-only for now; its pages, comments and attached files
//! can't change, and printing, view modes, the tools and page navigation are disabled.

use rune::accesskit::Role;

use super::edits::{press, sizes, toolbar_button};
use super::read_only::description;
use super::*;

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");
const UNSUPPORTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-unsupported.pdf");

const MM: f32 = 72.0 / 25.4;

/// Where node `path` of the form is drawn: `[x, y, w, h]` in window points.
fn at(rt: &Runtime<State>, path: &str) -> [f32; 4] {
    rt.presented(&format!("xfa:{path}")).unwrap_or_else(|| panic!("{path} drawn")).0
}

/// The text field or draw `path` shows.
fn shows(rt: &Runtime<State>, path: &str) -> String {
    shown_text(rt, &format!("xfa:{path}/value"))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

#[test]
fn a_dynamic_form_shows_its_fields_with_their_values_instead_of_its_pages() {
    let rt = app_on(FORM);
    assert!(rt.presented("page0").is_none(), "no placeholder page");
    assert!(rt.presented("form-sheet").is_some());
    assert_eq!(shows(&rt, "Form1.Person.Name"), "Ada Lovelace");
    assert_eq!(shows(&rt, "Form1.Person.Born"), "10. Dezember 1815", "through its picture");
    assert_eq!(shows(&rt, "Form1.Travel.Mode"), "Other place", "the display item");
    assert_eq!(shows(&rt, "Form1.Trip[1].Place"), "Paris");
    assert_eq!(shows(&rt, "Form1.Costs.Cost[1].Amount"), "45,50 EUR", "from the form state");
    assert_eq!(shows(&rt, "Form1.Hint"), "Shown by the form state.");
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Name/caption"), "Name");
    assert!(shows(&rt, "Form1.Rich").starts_with("Plain, bold and italic."));
    assert!(rt.presented("xfa:Form1.Travel.Address").is_some(), "shown by the form state");
}

#[test]
fn the_form_flows_as_its_template_lays_it_out() {
    let rt = app_on(FORM);
    let z = rt.state.zoom;
    // lr-tb: Name and Title side by side, Born wrapping under them.
    let (name, title, born) =
        (at(&rt, "Form1.Person.Name"), at(&rt, "Form1.Person.Title"), at(&rt, "Form1.Person.Born"));
    assert!(near(name[1], title[1]) && near(title[0] - name[0], 90.0 * MM * z), "{name:?} {title:?}");
    assert!(near(name[2], 90.0 * MM * z));
    assert!(born[1] >= name[1] + name[3] - 0.5 && near(born[0], name[0]), "{born:?}");
    // tb: the trips one under the other.
    let (trip0, trip1) = (at(&rt, "Form1.Trip.Place"), at(&rt, "Form1.Trip[1].Place"));
    assert!(trip1[1] >= trip0[1] + trip0[3] - 0.5 && near(trip0[0], trip1[0]));
    // A table: each row's cells in the columns.
    let (day, lunch, dinner) =
        (at(&rt, "Form1.Meals.Row.Day"), at(&rt, "Form1.Meals.Row.Lunch"), at(&rt, "Form1.Meals.Row.Dinner"));
    assert!(near(lunch[0] - day[0], 40.0 * MM * z) && near(dinner[0] - lunch[0], 30.0 * MM * z));
    assert!(near(day[1], lunch[1]));
    let receipt = at(&rt, "Form1.Costs.Cost.Receipt");
    assert!(near(receipt[2], 70.0 * MM * z), "-1 takes the rest of the table: {receipt:?}");
    // Positioned boxes at their x.
    let (add, remove) = (at(&rt, "Form1.AddTrip"), at(&rt, "Form1.RemoveTrip"));
    assert!(near(remove[0] - add[0], 25.0 * MM * z) && near(add[1], remove[1]));
    // The first page area's header once at the top, beside the content area's left edge.
    let (heading, header_title) = (at(&rt, "Form1.Page1.Heading"), at(&rt, "Form1.Page1.Title"));
    assert!(heading[1] + heading[3] <= name[1], "above the body");
    assert!(near(heading[0], name[0]) && near(header_title[0] - heading[0], 110.0 * MM * z));
    assert_eq!(shows(&rt, "Form1.Page1.Title"), "Test form");
}

#[test]
fn the_form_fits_the_width_and_zooms() {
    let mut rt = app_on(FORM);
    let sheet = rt.presented("form-sheet").expect("the sheet drawn").0;
    let viewport = rect(&rt, "viewport");
    assert!(sheet[2] > viewport[2] * 0.8 && sheet[2] <= viewport[2], "fits the width: {sheet:?} in {viewport:?}");
    let name = at(&rt, "Form1.Person.Name")[2];
    command(&mut rt, '=');
    settle(&mut rt);
    let zoomed = at(&rt, "Form1.Person.Name")[2];
    assert!(zoomed > name * 1.05, "{name} → {zoomed}");
}

#[test]
fn printing_view_modes_tools_and_page_navigation_are_disabled() {
    let rt = app_on(FORM);
    for key in ["print", "continuous", "singlepage", "hand", "select", "prev", "next", "fitheight"] {
        assert!(toolbar_button(&rt, key).2, "{key} disabled");
    }
    assert_eq!(description(&rt, "print").as_deref(), Some("Print this form from Adobe Reader"));
    assert!(!toolbar_button(&rt, "zoomin").2, "zoom works");
}

#[test]
fn the_sidebar_has_no_pages_tab() {
    let mut rt = app_on(FORM);
    open_sidebar(&mut rt);
    let tree = rt.accessibility_tree();
    let tabs: Vec<String> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::RadioButton || n.role() == Role::Tab)
        .filter_map(|(_, n)| n.label().map(str::to_string))
        .collect();
    assert!(!tabs.iter().any(|t| t == "Pages"), "{tabs:?}");
    assert!(tabs.iter().any(|t| t == "Files"), "{tabs:?}");
    assert!(rt.presented("thumb0").is_none());
}

#[test]
fn pages_comments_and_attached_files_are_read_only() {
    let mut rt = app_on(FORM);
    let before = sizes(&rt);
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.page_edits_blocked(), Some("Pages of a form in the form view can't change"));
    assert_eq!(rt.state.comment_edits_blocked(), Some("Can't add comments to a form in the form view"));
    assert_eq!(rt.state.files_blocked(), Some("Can't change attached files of a form in the form view"));
    // Select all and copy take nothing from the placeholder page.
    command(&mut rt, 'a');
    assert!(rt.state.sel.is_none());
    open_sidebar(&mut rt);
    press(&mut rt, "add-file");
    assert!(rt.file_dialog().is_none(), "no Add file dialog");
}

#[test]
fn a_dynamic_form_outside_the_subset_still_shows_its_pages() {
    let rt = app_on(UNSUPPORTED);
    assert!(rt.presented("page0").is_some());
    assert!(rt.presented("form-sheet").is_none());
}
