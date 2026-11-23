//! App tests for the sidebar's Files tab (see the glossary: Attached file): its list, sorted by
//! name, each row's name, size, description and date, the empty state, single selection, and
//! the documents that ask to open on it.

use super::pages::small_app_on;
use super::*;

/// Made by `make_fixture`: one page and six attached files in a nested name tree.
const ATTACHED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-attached-files.pdf");
/// Made by `make_fixture`: one page, one attached file, and `/PageMode /UseAttachments`.
const ATTACHED_OPEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-attached-files-open.pdf");

/// Opens the sidebar on its Files tab.
fn open_files(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    click_on(rt, "segment2");
    settle(rt);
    assert!(files_shown(rt), "the Files tab shows");
}

/// Is the Files tab showing in the sidebar?
fn files_shown(rt: &Runtime<State>) -> bool {
    overlay(rt, "files-tab").is_some()
}

/// The list's rows as assistive technology reads them: (name, description, selected); none
/// without the list.
fn rows(rt: &Runtime<State>) -> Vec<(String, String, bool)> {
    let tree = rt.accessibility_tree();
    let list = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == rune::accesskit::Role::ListBox && n.label() == Some("Attached files"))
        .map(|(id, _)| *id);
    let mut out = Vec::new();
    let mut todo: Vec<_> = list.into_iter().collect();
    while let Some(id) = todo.pop() {
        let node = &tree.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
        if node.role() == rune::accesskit::Role::ListBoxOption {
            out.push((
                node.label().unwrap_or_default().to_string(),
                node.description().unwrap_or_default().to_string(),
                node.is_selected() == Some(true),
            ));
        }
        todo.extend(node.children().iter().rev());
    }
    out
}

/// The rows' names, top to bottom.
fn names(rt: &Runtime<State>) -> Vec<String> {
    rows(rt).into_iter().map(|(name, ..)| name).collect()
}

/// The selected row's name, if one is selected.
fn selected_row(rt: &Runtime<State>) -> Option<String> {
    rows(rt).into_iter().find(|(.., selected)| *selected).map(|(name, ..)| name)
}

#[test]
fn the_files_tab_lists_attached_files_by_name_ignoring_case_under_its_heading() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    assert_eq!(overlay_texts(&rt, "files-heading"), ["Attached files"]);
    assert_eq!(
        names(&rt),
        [
            "broken.bin, 64 B",
            "budget.xlsx, 2 KB",
            "report.pdf, 14 B",
            "report.pdf, 14 B",
            "Summary.txt",
            "Zoë's notes.txt",
        ],
        "by name ignoring case; the same name in the document's order"
    );
    let descriptions: Vec<String> = rows(&rt).into_iter().map(|(_, d, _)| d).collect();
    assert_eq!(
        descriptions,
        [
            "Its data can't be decoded.",
            "Next year's budget, for the meeting.",
            "First draft",
            "Final",
            "What the report found, in one page.",
            "",
        ]
    );
}

#[test]
fn a_row_shows_name_and_size_then_its_description_and_its_tooltip_the_date() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    assert_eq!(overlay_texts(&rt, "file1"), ["budget.xlsx", "2 KB", "Next year's budget, for the meeting."]);
    assert_eq!(overlay_texts(&rt, "file5"), ["Zoë's notes.txt"], "nothing for what it lacks");
    let [name_line, description_line] = ["file1-name", "file1-description"].map(|k| rt.presented(k).unwrap().0);
    assert!(description_line[1] >= name_line[1] + name_line[3] - 0.5, "the description under the name");
    let [x, y, w, h] = rt.presented("file1").unwrap().0;
    assert_eq!(
        tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(),
        Some("budget.xlsx\nModified 2026-11-16 14:03")
    );
    let [x, y, w, h] = rt.presented("file5").unwrap().0;
    assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some("Zoë's notes.txt"), "no date");
}

#[test]
fn a_click_selects_one_row_and_the_arrows_move_the_selection() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    assert_eq!(selected_row(&rt), None, "none to start with");
    click_on(&mut rt, "file1");
    settle(&mut rt);
    assert_eq!(selected_row(&rt).as_deref(), Some("budget.xlsx, 2 KB"));
    assert!(rt.elements().into_iter().any(|e| e.key.as_deref() == Some("files") && e.focused), "the list has the keys");
    click_on(&mut rt, "file4");
    settle(&mut rt);
    assert_eq!(rows(&rt).iter().filter(|r| r.2).count(), 1, "one at a time");
    assert_eq!(selected_row(&rt).as_deref(), Some("Summary.txt"));
    press_key(&mut rt, Key::Down);
    assert_eq!(selected_row(&rt).as_deref(), Some("Zoë's notes.txt"));
    press_key(&mut rt, Key::Down);
    assert_eq!(selected_row(&rt).as_deref(), Some("Zoë's notes.txt"), "stops at the end");
    press_key(&mut rt, Key::Home);
    assert_eq!(selected_row(&rt).as_deref(), Some("broken.bin, 64 B"));
    press_key(&mut rt, Key::Up);
    assert_eq!(selected_row(&rt).as_deref(), Some("broken.bin, 64 B"), "stops at the start");
    press_key(&mut rt, Key::End);
    assert_eq!(selected_row(&rt).as_deref(), Some("Zoë's notes.txt"));
    press_key(&mut rt, Key::Escape);
    assert!(!rt.elements().into_iter().any(|e| e.key.as_deref() == Some("files") && e.focused), "Esc leaves the list");
    open_document(&mut rt, Path::new(ATTACHED));
    assert_eq!(selected_row(&rt), None, "none in the next document");
}

#[test]
fn another_document_shows_its_files_from_the_top() {
    let mut rt = small_app_on(ATTACHED);
    open_files(&mut rt);
    let scrolled = |rt: &mut Runtime<State>| {
        settle(rt);
        rt.presented("files-scroll").unwrap().0[1] - rt.presented("file0").unwrap().0[1]
    };
    let top = scrolled(&mut rt);
    let [x, y, w, h] = rt.presented("files-scroll").unwrap().0;
    rt.wheel_event(WheelEvent::new(0.0, -2000.0).at(x + w / 2.0, y + h / 2.0));
    assert!(scrolled(&mut rt) > top + 1.0, "the list scrolls in a small window");
    open_document(&mut rt, Path::new(ATTACHED));
    assert_eq!(scrolled(&mut rt), top, "back at the top");
}

#[test]
fn the_arrows_start_at_the_first_row() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    rt.update(|_, tx| tx.focus("files", false));
    press_key(&mut rt, Key::Down);
    assert_eq!(selected_row(&rt).as_deref(), Some("broken.bin, 64 B"));
}

#[test]
fn without_attached_files_the_tab_says_so_and_offers_add_file() {
    let mut rt = app();
    open_files(&mut rt);
    assert!(names(&rt).is_empty());
    let texts = overlay_texts(&rt, "files-tab");
    assert!(texts.iter().any(|t| t == "No attached files"), "{texts:?}");
    let tree = rt.accessibility_tree();
    let add = &tree.nodes.iter().find(|(_, n)| n.label() == Some("Add file…")).expect("Add file…").1;
    assert_eq!(add.role(), rune::accesskit::Role::Button);
    assert!(add.is_disabled(), "until files can be added");
}

#[test]
fn the_switcher_always_offers_files_and_the_choice_stays_across_documents() {
    let mut rt = app_on(OUTLINE_OPEN);
    let tree = rt.accessibility_tree();
    let files =
        tree.nodes.iter().find(|(_, n)| n.role() == rune::accesskit::Role::RadioButton && n.label() == Some("Files"));
    assert!(files.is_some_and(|(_, n)| !n.is_disabled()), "enabled with a document");
    assert!(sidebar_shown(&rt), "the document opens the sidebar on Outline");
    click_on(&mut rt, "segment2");
    settle(&mut rt);
    assert!(files_shown(&rt));
    open_document(&mut rt, Path::new(ATTACHED));
    assert!(files_shown(&rt), "Files stays chosen");
    assert_eq!(names(&rt).len(), 6, "the new document's files");
}

#[test]
fn a_document_asking_for_its_attached_files_opens_the_sidebar_on_files() {
    let mut rt = app();
    open_document(&mut rt, Path::new(ATTACHED_OPEN));
    assert!(sidebar_shown(&rt) && files_shown(&rt), "/PageMode /UseAttachments opens on Files");
    assert_eq!(names(&rt), ["readme.txt, 14 B"]);
}
