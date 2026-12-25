//! App tests for the sidebar's switcher between its tabs: the tabs while their five labels fit
//! the sidebar's width, a dropdown naming the chosen tab while they don't.
//!
//! The five tabs fit a sidebar about 527 points wide, so only in a window over 1054 points wide
//! (the sidebar shows at most half of it).

use rune::accesskit::Role;

use super::*;

/// The dropdown as assistive technology reads it: its name, its value (the chosen tab) and
/// whether it's open. None while the tabs show.
fn dropdown(rt: &Runtime<State>) -> Option<(String, Option<String>, bool)> {
    let tree = rt.accessibility_tree();
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.role() == Role::ComboBox)?;
    Some((n.label().unwrap_or_default().to_string(), n.value().map(str::to_string), n.is_expanded() == Some(true)))
}

/// Do the tabs show: the switcher's segments, as assistive technology reads them?
fn tabs_shown(rt: &Runtime<State>) -> bool {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .any(|(_, n)| n.role() == Role::RadioButton && n.author_id().is_some_and(|k| k.starts_with("segment")))
}

#[test]
fn a_sidebar_too_narrow_for_the_five_labels_shows_a_dropdown_and_tabs_once_they_fit() {
    let mut rt = app();
    resize(&mut rt, 1200.0, WINDOW.1);
    open_sidebar(&mut rt);
    assert_eq!(sidebar_width(&rt), 240.0);
    assert_eq!(dropdown(&rt), Some(("Sidebar".into(), Some("Pages".into()), false)), "the default width is too narrow");
    assert!(!tabs_shown(&rt));
    drag_grip(&mut rt, 300.0);
    assert_eq!(sidebar_width(&rt), 540.0);
    assert!(tabs_shown(&rt), "wide enough for the tabs");
    assert_eq!(dropdown(&rt), None);
    let tree = rt.accessibility_tree();
    let (_, tabs) = tree.nodes.iter().find(|(_, n)| n.role() == Role::RadioGroup).expect("the tabs");
    assert_eq!(tabs.label(), Some("Sidebar"), "named as the dropdown is");
    drag_grip(&mut rt, -60.0);
    assert_eq!(sidebar_width(&rt), 480.0);
    assert!(dropdown(&rt).is_some() && !tabs_shown(&rt), "the dropdown again");
}

#[test]
fn a_narrower_window_turns_the_tabs_into_the_dropdown_and_a_wider_one_back() {
    let mut rt = app();
    resize(&mut rt, 1200.0, WINDOW.1);
    open_sidebar(&mut rt);
    drag_grip(&mut rt, 300.0);
    assert!(tabs_shown(&rt));
    // The sidebar shows at most half the window.
    resize(&mut rt, 700.0, WINDOW.1);
    assert_eq!(sidebar_width(&rt), 350.0);
    assert!(dropdown(&rt).is_some() && !tabs_shown(&rt));
    resize(&mut rt, 1200.0, WINDOW.1);
    assert!(tabs_shown(&rt), "the reader's width again, the tabs with it");
}

#[test]
fn where_the_tabs_show_no_label_is_cut_short() {
    let mut rt = app();
    open_sidebar(&mut rt);
    resize(&mut rt, 1400.0, WINDOW.1);
    drag_grip(&mut rt, 360.0);
    assert_eq!(sidebar_width(&rt), 600.0);
    assert!(tabs_shown(&rt));
    // Narrow the sidebar a point at a time down to the narrowest that shows the tabs.
    while tabs_shown(&rt) {
        assert_eq!(cut_labels(&rt), Vec::<String>::new(), "at {} points", sidebar_width(&rt));
        drag_grip(&mut rt, -1.0);
    }
    let w = sidebar_width(&rt);
    assert!(w > 450.0 && w < 600.0, "the tabs went, but not until far too narrow: {w}");
}

#[test]
fn the_tabs_can_show_in_a_window_of_the_size_it_opens_with() {
    let mut rt = app();
    open_sidebar(&mut rt);
    drag_grip(&mut rt, 400.0);
    assert_eq!(sidebar_width(&rt), WINDOW.0 / 2.0, "as wide as it gets");
    assert!(tabs_shown(&rt));
    assert_eq!(cut_labels(&rt), Vec::<String>::new());
}

/// The switcher's labels that are cut short.
fn cut_labels(rt: &Runtime<State>) -> Vec<String> {
    let (_, inside) = overlay(rt, "sidebar-tabs").expect("the tabs");
    let labels: Vec<_> = inside.into_iter().filter(|e| e.key.as_deref() == Some("label")).collect();
    assert_eq!(labels.len(), 5);
    labels.into_iter().filter(|e| e.text_cut).map(|e| e.text.unwrap_or_default()).collect()
}

/// The open dropdown's entries as assistive technology reads them: (name, checked, disabled,
/// description).
fn entries(rt: &Runtime<State>) -> Vec<(String, bool, bool, Option<String>)> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| {
            n.author_id().is_some_and(|k| k.starts_with("sidebar-menu-")) && n.role() == Role::MenuItemCheckBox
        })
        .map(|(_, n)| {
            (
                n.label().unwrap_or_default().to_string(),
                n.toggled() == Some(rune::accesskit::Toggled::True),
                n.is_disabled(),
                n.description().map(str::to_string),
            )
        })
        .collect()
}

/// Opens the dropdown with a click.
fn open_dropdown(rt: &mut Runtime<State>) {
    click_on(rt, "sidebar-select-trigger");
    settle(rt);
    assert_eq!(dropdown(rt).map(|d| d.2), Some(true), "open");
}

#[test]
fn the_dropdown_offers_the_five_tabs_the_chosen_one_checked_and_chooses_one() {
    let mut rt = app();
    open_sidebar(&mut rt);
    open_dropdown(&mut rt);
    let entry = |name: &str, checked| (name.to_string(), checked, false, None);
    assert_eq!(
        entries(&rt),
        [
            entry("Pages", true),
            entry("Outline", false),
            entry("Comments", false),
            entry("Files", false),
            entry("Signatures", false)
        ]
    );
    click_on(&mut rt, "sidebar-menu-comments");
    settle(&mut rt);
    assert!(overlay(&rt, "comments-tab").is_some(), "the Comments tab shows");
    assert_eq!(dropdown(&rt), Some(("Sidebar".into(), Some("Comments".into()), false)), "named, and closed");
    assert!(entries(&rt).is_empty());
}

#[test]
fn a_tab_that_cant_show_is_grayed_out_in_the_dropdown_with_its_reason_and_chooses_nothing() {
    let mut rt = app();
    let none = without_outline();
    open_document(&mut rt, &none);
    open_sidebar(&mut rt);
    open_dropdown(&mut rt);
    let why = "This document has no outline".to_string();
    let outline = entries(&rt).into_iter().find(|e| e.0 == "Outline").expect("Outline");
    assert_eq!(outline, ("Outline".into(), false, true, Some(why.clone())));
    assert_eq!(drawn_reasons(&rt), [(why.clone(), false)], "the reason shows under it, whole");
    click_on(&mut rt, "sidebar-menu-comments");
    settle(&mut rt);
    open_dropdown(&mut rt);
    click_on(&mut rt, "sidebar-menu-outline");
    settle(&mut rt);
    assert_eq!(rt.state.sidebar_tab, crate::sidebar::SidebarTab::Comments, "the reader's choice stays");
    assert_eq!(dropdown(&rt), Some(("Sidebar".into(), Some("Comments".into()), true)), "and the menu open");
    std::fs::remove_file(none).ok();
}

#[test]
fn in_the_form_view_pages_and_comments_are_grayed_out_in_the_dropdown_saying_why_as_is_outline_without_one() {
    let form = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");
    let mut rt = app_on(form);
    open_sidebar(&mut rt);
    assert_eq!(dropdown(&rt).map(|d| d.1), Some(Some("Files".into())), "Files stands in for Pages");
    open_dropdown(&mut rt);
    let filled_in = "Not available: this form is shown for filling in";
    let why = Some(filled_in.to_string());
    let grayed: Vec<_> = entries(&rt).into_iter().filter(|e| e.2).map(|e| (e.0, e.3)).collect();
    let no_outline = Some("This document has no outline".to_string());
    assert_eq!(grayed, [("Pages".into(), why.clone()), ("Outline".into(), no_outline), ("Comments".into(), why)]);
    let whole = |why: &str| (why.to_string(), false);
    let reasons = [whole(filled_in), whole("This document has no outline"), whole(filled_in)];
    assert_eq!(drawn_reasons(&rt), reasons, "the reasons show whole");
    // A dynamic form that can't be shown says so. Opening it closes the menu.
    let unsupported = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-unsupported.pdf");
    open_document(&mut rt, Path::new(unsupported));
    assert_eq!(dropdown(&rt).map(|d| d.2), Some(false), "closed by the document opening");
    open_dropdown(&mut rt);
    let why = "Not available: this form can't be shown";
    let grayed: Vec<_> = entries(&rt).into_iter().filter(|e| e.2 && e.0 != "Outline").map(|e| (e.0, e.3)).collect();
    assert_eq!(grayed, [("Pages".into(), Some(why.to_string())), ("Comments".into(), Some(why.to_string()))]);
    let reasons = [whole(why), whole("This document has no outline"), whole(why)];
    assert_eq!(drawn_reasons(&rt), reasons, "the reasons show whole");
}

/// The open dropdown's reasons, as drawn: each with whether it's cut short.
fn drawn_reasons(rt: &Runtime<State>) -> Vec<(String, bool)> {
    let (_, inside) = overlay(rt, "sidebar-menu-menu").expect("the menu");
    inside
        .into_iter()
        .filter(|e| e.key.as_deref() == Some("description"))
        .map(|e| (e.text.unwrap_or_default(), e.text_cut))
        .collect()
}

#[test]
fn escape_closes_the_dropdown() {
    let mut rt = app();
    open_sidebar(&mut rt);
    open_dropdown(&mut rt);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.overlays.sidebar_menu);
    assert_eq!(dropdown(&rt).map(|d| d.2), Some(false));
}

#[test]
fn the_open_dropdown_goes_once_the_tabs_fit_or_the_sidebar_hides() {
    let mut rt = app();
    open_sidebar(&mut rt);
    open_dropdown(&mut rt);
    resize(&mut rt, 1200.0, WINDOW.1);
    assert!(rt.state.overlays.sidebar_menu, "still too narrow: it stays open");
    // A wider sidebar, without the pointer (a press on the grip would close the menu).
    rt.update(|s, _| s.sidebar_width.step(40, 1200.0));
    settle(&mut rt);
    assert!(tabs_shown(&rt));
    assert!(!rt.state.overlays.sidebar_menu, "no dropdown, so no menu");
    rt.update(|s, _| s.sidebar_width.step(-40, 1200.0));
    settle(&mut rt);
    assert_eq!(dropdown(&rt).map(|d| d.2), Some(false), "it doesn't open again by itself");
    open_dropdown(&mut rt);
    // F9 doesn't reach the viewer while the menu holds the keys, as with every menu.
    rt.update(|s, tx| s.toggle_sidebar(tx));
    settle(&mut rt);
    assert!(!sidebar_shown(&rt));
    assert!(!rt.state.overlays.sidebar_menu, "hidden with the sidebar");
    press_key(&mut rt, Key::Function(9));
    assert_eq!(dropdown(&rt).map(|d| d.2), Some(false));
}

#[test]
fn the_keyboard_opens_the_dropdown_and_chooses_a_tab_skipping_one_that_cant_show() {
    let mut rt = app();
    let none = without_outline();
    open_document(&mut rt, &none);
    open_sidebar(&mut rt);
    rt.update(|_, tx| tx.focus("sidebar-select-trigger", true));
    settle(&mut rt);
    // Space opens it, as a popup button (Return goes to the default button).
    press_key(&mut rt, Key::Text(" ".into()));
    assert_eq!(dropdown(&rt).map(|d| d.2), Some(true), "Space opens it");
    // From Pages (checked, so focused), Down skips the grayed-out Outline.
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Enter);
    assert!(overlay(&rt, "comments-tab").is_some(), "the Comments tab shows");
    assert_eq!(dropdown(&rt), Some(("Sidebar".into(), Some("Comments".into()), false)));
    let focused = rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
    assert_eq!(focused.as_deref(), Some("sidebar-select-trigger"), "the keys go back to the dropdown");
    std::fs::remove_file(none).ok();
}

#[test]
fn the_dropdown_works_in_the_narrowest_sidebar() {
    let mut rt = app();
    open_sidebar(&mut rt);
    drag_grip(&mut rt, -200.0);
    assert_eq!(sidebar_width(&rt), 160.0);
    let [x, _, w, _] = rt.presented("sidebar-select-trigger").expect("the dropdown drawn").0;
    assert!(x + w <= 160.0, "inside the sidebar: {x} + {w}");
    choose_tab(&mut rt, "Files");
    assert!(overlay(&rt, "files-tab").is_some(), "the Files tab shows");
}
