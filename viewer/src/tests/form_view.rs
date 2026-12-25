//! App tests for the form view (see the glossary): a dynamic form shows its fields, text and
//! sections instead of its pages (filling it in: `form_fill`); its pages, comments and attached
//! files can't change, and printing, view modes, the tools and page navigation are disabled.

use rune::accesskit::Role;
use rune::{FileDialogKind, ScriptedFileDialog};

use super::attached_files::{files_shown, names, open_files};
use super::edits::{press, redo_key, sizes, toolbar_button, undo_key};
use super::read_only::description;
use super::save::{TempDir, answer_file_dialog, ctrl_shift_s};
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

/// What dropdown `path` shows chosen.
fn chosen(rt: &Runtime<State>, path: &str) -> String {
    let elements = rt.elements();
    let key = format!("xfa:{path}/list-trigger");
    let trigger = elements.iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect("the dropdown");
    elements
        .iter()
        .filter(|e| e.path.starts_with(&trigger.path))
        .find_map(|e| e.text.clone())
        .unwrap_or_else(|| panic!("no value in dropdown {path}"))
}

/// The sidebar's tabs: the switcher's segments.
fn tab_labels(rt: &Runtime<State>) -> Vec<String> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::RadioButton && n.author_id().is_some_and(|k| k.starts_with("segment")))
        .filter_map(|(_, n)| n.label().map(str::to_string))
        .collect()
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
    assert_eq!(chosen(&rt, "Form1.Travel.Mode"), "Other place", "the display item");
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
fn the_sidebar_has_all_its_tabs_pages_and_comments_grayed_out_saying_why() {
    let mut rt = app_on(FORM);
    open_sidebar(&mut rt);
    widen_sidebar(&mut rt);
    assert_eq!(tab_labels(&rt), ["Pages", "Outline", "Comments", "Files", "Signatures"]);
    assert_eq!(sidebar_segment(&rt, "Signatures"), (false, None), "Signatures shows in the form view too");
    let why = "Not available: this form is shown for filling in";
    assert_eq!(sidebar_segment(&rt, "Pages"), (true, Some(why.to_string())));
    assert_eq!(sidebar_segment(&rt, "Comments"), (true, Some(why.to_string())));
    assert_eq!(tooltip_over(&mut rt, PAGES_TAB).as_deref(), Some(why));
    assert!(rt.presented("thumb0").is_none());
    assert!(files_shown(&rt), "Files stands in for the reader's Pages");
    // Grayed out: a click doesn't choose it.
    choose_tab(&mut rt, "Comments");
    assert_eq!(rt.state.sidebar_tab, crate::sidebar::SidebarTab::Pages, "still the reader's Pages");
    drop_sample(&mut rt);
    assert!(overlay(&rt, "thumbnails").is_some(), "the reader's Pages comes back with pages");
}

#[test]
fn pages_and_comments_are_read_only_but_attached_files_change() {
    let mut rt = app_on(FORM);
    let before = sizes(&rt);
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.page_edits_blocked(), Some("Pages of a form in the form view can't change"));
    assert_eq!(rt.state.comment_edits_blocked(), Some("Can't add comments to a form in the form view"));
    assert_eq!(rt.state.files_blocked(), None, "attached files change as anywhere else");
    // Select all and copy take nothing from the placeholder page.
    command(&mut rt, 'a');
    assert!(rt.state.per_doc.sel.is_none());
    open_files(&mut rt);
    press(&mut rt, "add-file");
    assert!(rt.file_dialog().is_some(), "the Add file dialog");
}

#[test]
fn a_dynamic_form_outside_the_subset_says_what_it_uses_instead_of_showing_its_pages() {
    let mut rt = app_on(UNSUPPORTED);
    assert!(rt.presented("page0").is_none(), "no placeholder page");
    assert!(rt.presented("form-sheet").is_none());
    assert_eq!(shown_text(&rt, "form-unsupported-title"), "This dynamic form isn't supported");
    assert_eq!(shown_text(&rt, "form-unsupported-why"), "It uses barcode fields.");
    assert!(rt.presented("form-unsupported-hint").is_some());
    // Nothing of the pages: the Pages tab grayed out, printing and page navigation disabled,
    // pages and comments can't change.
    for key in ["print", "continuous", "singlepage", "hand", "select", "prev", "next", "fitheight"] {
        assert!(toolbar_button(&rt, key).2, "{key} disabled");
    }
    assert_eq!(description(&rt, "print").as_deref(), Some("Print this form from Adobe Reader"));
    let before = sizes(&rt);
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
    assert!(rt.state.page_edits_blocked().is_some() && rt.state.comment_edits_blocked().is_some());
    command(&mut rt, 'a');
    assert!(rt.state.per_doc.sel.is_none());
    // The document stays open: its attached files as usual.
    open_sidebar(&mut rt);
    widen_sidebar(&mut rt);
    assert_eq!(tab_labels(&rt), ["Pages", "Outline", "Comments", "Files", "Signatures"]);
    assert_eq!(sidebar_segment(&rt, "Signatures"), (false, None));
    let why = "Not available: this form can't be shown";
    assert_eq!(sidebar_segment(&rt, "Pages"), (true, Some(why.to_string())));
    assert_eq!(tooltip_over(&mut rt, PAGES_TAB).as_deref(), Some(why));
    assert!(files_shown(&rt));
    assert_eq!(rt.state.files_blocked(), None);
    press(&mut rt, "add-file");
    assert!(rt.file_dialog().is_some(), "the Add file dialog");
}

#[test]
fn a_file_attached_to_a_dynamic_form_outside_the_subset_undoes_and_saves() {
    let dir = TempDir::new("unsupported-attach");
    let notes = dir.path("notes.txt");
    std::fs::write(&notes, "n").unwrap();
    let mut rt = app_on(UNSUPPORTED);
    open_sidebar(&mut rt);
    press(&mut rt, "add-file");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(notes) });
    assert_eq!(names(&rt), ["notes.txt, 1 B"]);
    undo_key(&mut rt);
    settle(&mut rt);
    assert!(names(&rt).is_empty() && !rt.state.dirty());
    redo_key(&mut rt);
    settle(&mut rt);
    ctrl_shift_s(&mut rt);
    let saved = dir.path("saved.pdf");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(saved.clone()) });
    let mut rt = app_on(saved.to_str().unwrap());
    open_sidebar(&mut rt);
    assert_eq!(names(&rt), ["notes.txt, 1 B"]);
    assert_eq!(shown_text(&rt, "form-unsupported-why"), "It uses barcode fields.", "still the message");
}

#[test]
fn a_dynamic_form_outside_the_subset_opens_scrolled_to_the_top() {
    let mut rt = app_on(SAMPLE);
    rt.update(|s, tx| s.go_to_page(2, tx));
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > 0.0);
    open_document(&mut rt, std::path::Path::new(UNSUPPORTED));
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), [0.0, 0.0]);
    assert_eq!(rt.state.per_doc.page, 0);
}

#[test]
fn ctrl_wheel_zooms_the_form_about_the_pointer() {
    let mut rt = app_on(FORM);
    // Out a step, so the sheet is narrower than the viewport and centered in it.
    command(&mut rt, '-');
    settle(&mut rt);
    let sheet = rt.presented("form-sheet").unwrap().0;
    let viewport = rect(&rt, "viewport");
    assert!(sheet[0] > viewport[0] + 40.0, "centered: {sheet:?} in {viewport:?}");
    // In again about a point right of the middle, past the viewport's width: what was under
    // the pointer stays there.
    let (x, y) = (sheet[0] + sheet[2] * 0.6, sheet[1] + 200.0);
    let [dx, dy] = [x - sheet[0], y - sheet[1]];
    ctrl_wheel(&mut rt, x, y, 240.0);
    settle(&mut rt);
    let zoomed = rt.presented("form-sheet").unwrap().0;
    let ratio = zoomed[2] / sheet[2];
    assert!(ratio > 1.3 && zoomed[2] > viewport[2], "zoomed in: {sheet:?} → {zoomed:?}");
    assert!(near(zoomed[0] + dx * ratio, x) && near(zoomed[1] + dy * ratio, y), "{x},{y}: {zoomed:?}");
}

#[test]
fn the_form_keys_leave_alt_arrows_alone() {
    let mut rt = app_on(FORM);
    command(&mut rt, '=');
    command(&mut rt, '=');
    settle(&mut rt);
    let alt = Mods { alt: true, ..Mods::default() };
    let x = rt.state.scroll.get()[0];
    rt.key(KeyEvent { key: Key::Right, mods: alt });
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get()[0], x, "Alt+Right isn't a scroll");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert!(rt.state.scroll.get()[0] > x, "Right scrolls sideways");
}

#[test]
fn opening_a_document_after_a_form_shows_its_pages_again() {
    let mut rt = app_on(FORM);
    drop_sample(&mut rt);
    assert!(!rt.state.form_view());
    assert!(rt.presented("page0").is_some() && rt.presented("form-sheet").is_none());
    for key in ["print", "continuous", "hand", "next", "fitheight"] {
        assert!(!toolbar_button(&rt, key).2, "{key} enabled again");
    }
    let fresh = app_on(super::SAMPLE).state.zoom;
    assert!((rt.state.zoom - fresh).abs() < 1e-3, "fit as when opened first: {} vs {fresh}", rt.state.zoom);
    open_sidebar(&mut rt);
    widen_sidebar(&mut rt);
    assert_eq!(sidebar_segment(&rt, "Pages"), (false, None), "Pages back");
}

#[test]
fn an_exclusion_group_shows_its_caption() {
    let rt = app_on(FORM);
    assert_eq!(shown_text(&rt, "xfa:Form1.Choice/caption"), "Choice");
}

#[test]
fn a_dropdowns_text_is_as_tall_as_a_text_fields_until_its_box_is_too_low() {
    let mut rt = app_on(FORM);
    let height = |rt: &Runtime<State>, path: &str| {
        let elements = rt.elements();
        let of = elements.iter().find(|e| e.key.as_deref() == Some(path)).unwrap_or_else(|| panic!("{path}"));
        let texts = elements.iter().filter(|e| e.path.starts_with(&of.path));
        texts.filter_map(|e| e.text_size).map(|[_, h]| h).fold(0.0, f32::max)
    };
    let (list, field) = ("xfa:Form1.Travel.Mode/list-trigger", "xfa:Form1.Person.Born/value");
    assert!((height(&rt, list) - height(&rt, field)).abs() < 1.0, "{} {}", height(&rt, list), height(&rt, field));
    for _ in 0..4 {
        command(&mut rt, '=');
        settle(&mut rt);
    }
    assert!(height(&rt, list) < 28.0, "inside its box: {}", height(&rt, list));
}
