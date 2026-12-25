//! App tests for the sidebar's Files tab (see the glossary: Attached file): its list, sorted by
//! name, each row's name, size, description and date, the empty state, single selection, the
//! documents that ask to open on it, saving a copy of a file, adding one, dropping files onto
//! the list, and the question before attaching more than 50 MB.

use std::fs;

use rune::accesskit::{Action, Role};
use rune::{FileDialogKind, ScriptedFileDialog};

use super::comments::click_comment;
use super::edits::{press, redo_key, toolbar_button, undo_key};
use super::pages::small_app_on;
use super::read_only::{CERTIFIED, CERTIFIED_COMMENTS, ENCRYPTED, SIGNED, description, menu_entries};
use super::save::{
    REMOVAL, TempDir, answer_file_dialog, ctrl_s, ctrl_shift_s, save_prompt_texts, simulate_close_request,
};
use super::*;
use crate::attached_files::LIST;
use crate::save::{SIGNED_SAVE_NOTE, signed_save_note};

/// Made by `make_fixture`: one page and six attached files in a nested name tree.
const ATTACHED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-attached-files.pdf");
/// Made by `make_fixture`: one page, one attached file, and `/PageMode /UseAttachments`.
const ATTACHED_OPEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-attached-files-open.pdf");

/// Opens the sidebar on its Files tab.
pub(super) fn open_files(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    choose_tab(rt, "Files");
    assert!(files_shown(rt), "the Files tab shows");
}

/// Is the Files tab showing in the sidebar?
pub(super) fn files_shown(rt: &Runtime<State>) -> bool {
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
pub(super) fn names(rt: &Runtime<State>) -> Vec<String> {
    rows(rt).into_iter().map(|(name, ..)| name).collect()
}

/// The selected row's name, if one is selected.
fn selected_row(rt: &Runtime<State>) -> Option<String> {
    rows(rt).into_iter().find(|(.., selected)| *selected).map(|(name, ..)| name)
}

#[test]
fn the_files_tab_lists_attached_files_by_name_ignoring_case() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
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
    assert!(!add.is_disabled(), "files can be added");
}

#[test]
fn the_switcher_always_offers_files_and_the_choice_stays_across_documents() {
    let mut rt = app_on(OUTLINE_OPEN);
    widen_sidebar(&mut rt);
    let tree = rt.accessibility_tree();
    let files =
        tree.nodes.iter().find(|(_, n)| n.role() == rune::accesskit::Role::RadioButton && n.label() == Some("Files"));
    assert!(files.is_some_and(|(_, n)| !n.is_disabled()), "enabled with a document");
    assert!(sidebar_shown(&rt), "the document opens the sidebar on Outline");
    choose_tab(&mut rt, "Files");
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

/// The text Save a copy… is disabled with while no file is selected.
const SELECT_FIRST: &str = "Select a file to save a copy of it";

/// The failure toast's texts; empty while it doesn't show.
fn copy_toast(rt: &Runtime<State>) -> Vec<String> {
    overlay(rt, "copyfailed").map(|_| overlay_texts(rt, "copyfailed")).unwrap_or_default()
}

/// The files in `dir`, by name.
fn files_in(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Answers the open Save dialog with `path`, checking it's titled for a copy, starts where the
/// document is and suggests `name`.
fn save_copy_as(rt: &mut Runtime<State>, name: &str, path: Option<std::path::PathBuf>) {
    let opts = answer_file_dialog(rt, ScriptedFileDialog { kind: FileDialogKind::Save, path });
    assert_eq!(opts.title, "Save a Copy");
    assert_eq!(opts.directory.as_deref(), rt.state.doc.as_ref().unwrap().path.parent());
    assert_eq!(opts.file_name.as_deref(), Some(name));
}

#[test]
fn save_a_copy_writes_the_selected_files_bytes_where_the_reader_chooses() {
    let dir = TempDir::new("copy");
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    assert_eq!(toolbar_button(&rt, "save-file-copy"), (Role::Button, "Save a copy…".into(), true), "nothing selected");
    assert_eq!(description(&rt, "save-file-copy").as_deref(), Some(SELECT_FIRST));
    let [x, y, w, h] = rt.presented("save-file-copy").unwrap().0;
    assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some(SELECT_FIRST));
    press(&mut rt, "save-file-copy");
    assert!(rt.file_dialog().is_none(), "no dialog without a file");

    click_on(&mut rt, "file1");
    settle(&mut rt);
    assert_eq!(toolbar_button(&rt, "save-file-copy"), (Role::Button, "Save a copy…".into(), false));
    press(&mut rt, "save-file-copy");
    let out = dir.path("budget copy.xlsx");
    save_copy_as(&mut rt, "budget.xlsx", Some(out.clone()));
    let budget = fs::read(&out).unwrap();
    assert!(budget.starts_with(b"year,amount\n2027,1000\n") && budget.len() == 2062, "the decoded bytes");
    assert_eq!(files_in(&dir), ["budget copy.xlsx"], "no temporary file left");
    assert!(!rt.state.dirty(), "the document doesn't change");
    assert!(copy_toast(&rt).is_empty());

    // Canceling the dialog writes nothing.
    press(&mut rt, "save-file-copy");
    save_copy_as(&mut rt, "budget.xlsx", None);
    assert_eq!(files_in(&dir), ["budget copy.xlsx"]);
}

#[test]
fn enter_and_the_rows_context_menu_save_a_copy_too() {
    let dir = TempDir::new("copy-keys");
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    click_on(&mut rt, "file2");
    settle(&mut rt);
    press_key(&mut rt, Key::Enter);
    save_copy_as(&mut rt, "report.pdf", Some(dir.path("draft.pdf")));
    assert_eq!(fs::read(dir.path("draft.pdf")).unwrap(), b"%PDF-1.7 draft");

    // A right-click selects the row it's on and offers Save a copy….
    let [x, y, w, h] = rt.presented("file3").unwrap().0;
    rt.secondary_down(x + w / 2.0, y + h / 2.0);
    rt.secondary_up(x + w / 2.0, y + h / 2.0);
    settle(&mut rt);
    assert_eq!(menu_entries(&rt), [("Save a copy…".to_string(), None, false), ("Remove".to_string(), None, false)]);
    press(&mut rt, "filemenu-item0");
    assert!(menu_entries(&rt).is_empty(), "the menu closes");
    assert_eq!(rows(&rt).iter().position(|r| r.2), Some(3), "the second report.pdf is selected");
    save_copy_as(&mut rt, "report.pdf", Some(dir.path("final.pdf")));
    assert_eq!(fs::read(dir.path("final.pdf")).unwrap(), b"%PDF-1.7 final");

    // Assistive technology presses the strip's button.
    assert!(rt.accessibility_action("save-file-copy", Action::Click, None));
    settle(&mut rt);
    assert!(rt.file_dialog().is_some());
}

#[test]
fn a_file_that_cant_be_read_gives_a_toast_and_writes_nothing() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    for i in [0, 4] {
        click_on(&mut rt, &format!("file{i}"));
        settle(&mut rt);
        press(&mut rt, "save-file-copy");
        assert!(rt.file_dialog().is_none(), "no dialog for a file that can't be read");
    }
    let toast = copy_toast(&rt).join(" ");
    assert!(toast.contains("Couldn't read Summary.txt from the document"), "{toast}");
    click_on(&mut rt, "file0");
    settle(&mut rt);
    press(&mut rt, "save-file-copy");
    assert!(copy_toast(&rt).join(" ").contains("Couldn't read broken.bin from the document"), "damaged data");
}

#[test]
fn a_copy_that_cant_be_written_gives_a_toast() {
    let dir = TempDir::new("copy-fails");
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    click_on(&mut rt, "file1");
    settle(&mut rt);
    press(&mut rt, "save-file-copy");
    save_copy_as(&mut rt, "budget.xlsx", Some(dir.path("missing-dir/budget.xlsx")));
    let toast = copy_toast(&rt).join(" ");
    assert!(toast.contains("Couldn't save a copy of budget.xlsx"), "{toast}");
    assert!(files_in(&dir).is_empty());
}

#[test]
fn save_a_copy_works_on_read_only_documents() {
    let dir = TempDir::new("copy-read-only");
    for (fixture, name, bytes) in [
        (ENCRYPTED, "notes.txt", &b"Kept under lock."[..]),
        (CERTIFIED, "terms.txt", b"Signed as agreed."),
        (CERTIFIED_COMMENTS, "terms.txt", b"Signed as agreed."),
    ] {
        let mut rt = app_on(fixture);
        open_files(&mut rt);
        click_on(&mut rt, "file0");
        settle(&mut rt);
        assert!(!toolbar_button(&rt, "save-file-copy").2, "enabled on {fixture}");
        press(&mut rt, "save-file-copy");
        let out = dir.path(&format!("{}-{name}", files_in(&dir).len()));
        save_copy_as(&mut rt, name, Some(out.clone()));
        assert_eq!(fs::read(&out).unwrap(), bytes, "{fixture}");
    }
}

#[test]
fn the_strip_is_a_named_toolbar() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let tree = rt.accessibility_tree();
    let strip = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("file-actions")).expect("the strip").1.clone();
    assert_eq!((strip.role(), strip.label()), (Role::Toolbar, Some("File actions")));
}

/// Right-clicks the row of file `i`, opening its context menu.
fn right_click_file(rt: &mut Runtime<State>, i: usize) {
    let [x, y, w, h] = rt.presented(&format!("file{i}")).unwrap().0;
    rt.secondary_down(x + w / 2.0, y + h / 2.0);
    rt.secondary_up(x + w / 2.0, y + h / 2.0);
    settle(rt);
}

#[test]
fn the_rows_context_menu_keeps_the_windows_keys_and_goes_with_the_sidebar() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    right_click_file(&mut rt, 1);
    assert!(!menu_entries(&rt).is_empty());
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt), "F9 doesn't reach the window behind the menu");
    // Should the sidebar close and open again under it, the menu goes with it.
    rt.update(|s, tx| {
        s.toggle_sidebar(tx);
        s.toggle_sidebar(tx);
    });
    settle(&mut rt);
    assert!(files_shown(&rt));
    assert!(menu_entries(&rt).is_empty(), "the menu doesn't come back");
}

#[test]
fn a_copy_that_works_takes_away_the_toast_of_one_that_didnt() {
    let dir = TempDir::new("copy-after-failure");
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    click_on(&mut rt, "file0");
    settle(&mut rt);
    press(&mut rt, "save-file-copy");
    assert!(!copy_toast(&rt).is_empty());
    click_on(&mut rt, "file1");
    settle(&mut rt);
    press(&mut rt, "save-file-copy");
    save_copy_as(&mut rt, "budget.xlsx", Some(dir.path("budget.xlsx")));
    assert!(copy_toast(&rt).is_empty());
}

/// Presses Add file… and answers its dialog with `path`, checking it picks any file.
pub(super) fn add_file(rt: &mut Runtime<State>, path: &std::path::Path) {
    press(rt, "add-file");
    let opts =
        answer_file_dialog(rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(path.to_path_buf()) });
    assert_eq!(opts.title, "Add file");
    assert!(opts.filters.is_empty(), "any file");
}

/// The add toast's texts; empty while it doesn't show.
fn add_toast(rt: &Runtime<State>) -> Vec<String> {
    overlay(rt, "attachfailed").map(|_| overlay_texts(rt, "attachfailed")).unwrap_or_default()
}

#[test]
fn add_file_attaches_the_chosen_file_as_one_edit_that_undoes() {
    let dir = TempDir::new("add");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "Remember the milk.").unwrap();
    let mut rt = app();
    open_files(&mut rt);
    assert_eq!(toolbar_button(&rt, "add-file"), (Role::Button, "Add file…".into(), false), "enabled");
    add_file(&mut rt, &notes);
    assert_eq!(names(&rt), ["notes.txt, 18 B"]);
    assert_eq!(selected_row(&rt).as_deref(), Some("notes.txt, 18 B"), "the file added is selected");
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test.pdf – Pagurus PDF"));
    assert!(add_toast(&rt).is_empty());

    undo_key(&mut rt);
    assert!(names(&rt).is_empty(), "undo takes it out");
    assert!(overlay_texts(&rt, "files-tab").iter().any(|t| t == "No attached files"));
    assert!(!rt.state.dirty());
    redo_key(&mut rt);
    assert_eq!(names(&rt), ["notes.txt, 18 B"]);

    // It saves like a page edit, and the saved file carries it.
    ctrl_shift_s(&mut rt);
    let out = dir.path("with-notes.pdf");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(out.clone()) });
    assert!(!rt.state.dirty());
    let mut saved = app_on(out.to_str().unwrap());
    open_files(&mut saved);
    assert_eq!(names(&saved), ["notes.txt, 18 B"]);
    click_on(&mut saved, "file0");
    settle(&mut saved);
    press(&mut saved, "save-file-copy");
    save_copy_as(&mut saved, "notes.txt", Some(dir.path("copy.txt")));
    assert_eq!(fs::read(dir.path("copy.txt")).unwrap(), b"Remember the milk.");
}

#[test]
fn a_file_of_a_name_already_there_goes_alongside_selected_and_in_view() {
    let dir = TempDir::new("add-same-name");
    let report = dir.path("report.pdf");
    fs::write(&report, "%PDF-1.7 the third one").unwrap();
    let mut rt = small_app_on(ATTACHED);
    open_files(&mut rt);
    let page = rt.state.per_doc.page;
    let scroll = rt.state.scroll.get();
    add_file(&mut rt, &report);
    assert_eq!(names(&rt).iter().filter(|n| n.starts_with("report.pdf")).count(), 3);
    assert_eq!(names(&rt).len(), 7);
    let selected = rows(&rt).iter().position(|r| r.2).expect("one selected");
    assert_eq!(names(&rt)[selected], "report.pdf, 22 B", "the new one");
    let [_, vy, _, vh] = rt.presented("files-scroll").unwrap().0;
    let [_, y, _, h] = rt.presented(&format!("file{selected}")).unwrap().0;
    assert!(y >= vy - 0.5 && y + h <= vy + vh + 0.5, "in view");
    assert_eq!((rt.state.per_doc.page, rt.state.scroll.get()), (page, scroll), "the reading view stays put");
}

#[test]
fn a_file_that_cant_be_read_adds_nothing_and_says_why() {
    let dir = TempDir::new("add-missing");
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    add_file(&mut rt, &dir.path("missing.txt"));
    assert_eq!(names(&rt).len(), 6, "nothing added");
    assert!(!rt.state.dirty());
    let toast = add_toast(&rt).join(" ");
    assert!(toast.contains("Couldn't add the file") && toast.contains("missing.txt"), "{toast}");
}

#[test]
fn add_file_is_disabled_on_documents_whose_files_cant_change() {
    for (fixture, why) in [
        (ENCRYPTED, "The document's permissions don't allow changes to attached files"),
        (CERTIFIED, "The document's signature doesn't allow changes to attached files"),
    ] {
        let mut rt = app_on(fixture);
        open_files(&mut rt);
        assert_eq!(toolbar_button(&rt, "add-file"), (Role::Button, "Add file…".into(), true), "{fixture}");
        assert_eq!(description(&rt, "add-file").as_deref(), Some(why));
        let [x, y, w, h] = rt.presented("add-file").unwrap().0;
        assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some(why));
        press(&mut rt, "add-file");
        assert!(rt.file_dialog().is_none(), "no dialog on {fixture}");
    }
}

#[test]
fn a_file_added_to_an_approval_signed_document_warns_on_save() {
    let dir = TempDir::new("add-signed");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "n").unwrap();
    let mut rt = app_on(signed.to_str().unwrap());
    open_files(&mut rt);
    add_file(&mut rt, &notes);
    assert_eq!(names(&rt).len(), 2);
    ctrl_s(&mut rt);
    assert!(save_prompt_texts(&rt).iter().any(|t| t == SIGNED_SAVE_NOTE));
}

#[test]
fn add_file_in_the_empty_list_says_why_its_disabled() {
    let why = "The document's signature doesn't allow changes to attached files";
    let mut rt = app_on(CERTIFIED);
    // The certified fixture has a file: the list as for one without.
    rt.update(|s, _| s.per_doc.attached_files = Default::default());
    open_files(&mut rt);
    assert!(names(&rt).is_empty());
    assert_eq!(toolbar_button(&rt, "add-file"), (Role::Button, "Add file…".into(), true));
    assert_eq!(description(&rt, "add-file").as_deref(), Some(why), "for assistive technology");
    let [x, y, w, h] = rt.presented("add-file").unwrap().0;
    assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some(why));
}

#[test]
fn an_add_file_answer_for_a_document_no_longer_open_does_nothing() {
    let dir = TempDir::new("add-stale");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "n").unwrap();
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    press(&mut rt, "add-file");
    open_document(&mut rt, Path::new(ATTACHED_OPEN));
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(notes) });
    assert_eq!(names(&rt), ["readme.txt, 14 B"], "nothing added to the document open now");
    assert!(!rt.state.dirty());
}

/// The middle of the Files list, in window points.
fn on_list(rt: &Runtime<State>) -> (f32, f32) {
    let [x, y, w, h] = rt.presented("files").expect("the list drawn").0;
    (x + w / 2.0, y + h / 2.0)
}

#[test]
fn files_dropped_on_the_list_go_in_as_one_edit_that_undoes() {
    let dir = TempDir::new("drop");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "Remember the milk.").unwrap();
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    // Any file, PDFs too: on the list they're attached, not opened or inserted.
    rt.drop_files(vec![notes, ATTACHED_OPEN.into()], Some(at));
    settle(&mut rt);
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-attached-files.pdf", "not opened");
    assert_eq!(rt.state.page_count(), 1, "no pages inserted");
    assert_eq!(names(&rt).len(), 8);
    assert!(names(&rt).contains(&"notes.txt, 18 B".to_string()));
    assert!(names(&rt).iter().any(|n| n.starts_with("viewer-test-attached-files-open.pdf")));
    assert_eq!(selected_row(&rt).as_deref(), Some("notes.txt, 18 B"), "the first file dropped is selected");
    undo_key(&mut rt);
    assert_eq!(names(&rt).len(), 6, "one undo takes both out");
    assert!(!rt.state.can_undo());
}

#[test]
fn a_pdf_dropped_on_the_reading_view_or_pages_still_opens_or_inserts_with_files_open() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    rt.drop_files(vec![ATTACHED_OPEN.into()], Some((WINDOW.0 - 200.0, WINDOW.1 / 2.0)));
    settle(&mut rt);
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-attached-files-open.pdf", "opened");

    let mut rt = app_on(ATTACHED);
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Pages");
    let [x, y, w, h] = rt.presented("thumb0").expect("Pages shows").0;
    rt.drop_files(vec![ATTACHED_OPEN.into()], Some((x + w / 2.0, y + h / 2.0)));
    settle(&mut rt);
    assert_eq!(rt.state.page_count(), 2, "inserted");
    assert_eq!(rt.state.per_doc.attached_files.files().len(), 6, "not attached");
}

#[test]
fn a_drop_with_a_file_that_cant_be_read_adds_none_and_names_it() {
    let dir = TempDir::new("drop-missing");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "n").unwrap();
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    rt.drop_files(vec![notes, dir.path("missing.txt")], Some(at));
    settle(&mut rt);
    assert_eq!(names(&rt).len(), 6, "none added");
    assert!(!rt.state.can_undo());
    let toast = add_toast(&rt).join(" ");
    assert!(toast.contains("missing.txt"), "{toast}");
}

#[test]
fn a_drop_on_a_document_whose_files_cant_change_adds_none_and_says_why() {
    let pdf = std::path::PathBuf::from(ATTACHED_OPEN);
    for (fixture, why) in [
        (ENCRYPTED, "The document's permissions don't allow changes to attached files"),
        (CERTIFIED, "The document's signature doesn't allow changes to attached files"),
    ] {
        let mut rt = app_on(fixture);
        open_files(&mut rt);
        let before = rt.state.per_doc.attached_files.files().len();
        let [x, y, w, h] = rt.presented("files-tab").unwrap().0;
        rt.drop_files(vec![pdf.clone()], Some((x + w / 2.0, y + h / 2.0)));
        settle(&mut rt);
        let doc = rt.state.doc.as_ref().unwrap();
        assert!(fixture.ends_with(&doc.name), "{fixture}: not opened");
        assert_eq!(rt.state.per_doc.attached_files.files().len(), before, "{fixture}: none added");
        assert!(add_toast(&rt).join(" ").contains(why), "{fixture}");
    }
}

/// The texts of the dialog asking to attach a lot; empty while it doesn't show.
fn attach_prompt(rt: &Runtime<State>) -> Vec<String> {
    overlay(rt, "attachprompt-dialog").map(|_| overlay_texts(rt, "attachprompt-dialog")).unwrap_or_default()
}

/// A megabyte, as file sizes show.
const MB: u64 = 1024 * 1024;

/// A file of `bytes` zeros at `path`.
fn big_file(path: &std::path::Path, bytes: u64) {
    fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

#[test]
fn a_drop_of_more_than_50_mb_asks_first_and_cancel_adds_nothing() {
    let dir = TempDir::new("drop-big");
    let (a, b, c) = (dir.path("a.bin"), dir.path("b.bin"), dir.path("c.txt"));
    big_file(&a, 30 * MB);
    big_file(&b, 150 * MB);
    fs::write(&c, "small").unwrap();
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    rt.drop_files(vec![a.clone(), b.clone(), c.clone()], Some(at));
    settle(&mut rt);
    let texts = attach_prompt(&rt);
    assert!(texts.iter().any(|t| t == "Attach 3 files (180 MB)?"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "The document will grow by about that much."), "{texts:?}");
    // Read from the state: the modal hides the list from the accessibility tree.
    assert_eq!(rt.state.per_doc.attached_files.files().len(), 6, "nothing added while it asks");
    press(&mut rt, "attachprompt-cancel");
    settle(&mut rt);
    assert!(attach_prompt(&rt).is_empty());
    assert_eq!(names(&rt).len(), 6, "cancel adds nothing");
    assert!(!rt.state.can_undo());

    rt.drop_files(vec![a, b, c], Some(at));
    settle(&mut rt);
    press(&mut rt, "attachprompt-attach");
    settle(&mut rt);
    assert!(attach_prompt(&rt).is_empty());
    assert_eq!(names(&rt).len(), 9, "all three added");
    assert_eq!(selected_row(&rt).as_deref(), Some("a.bin, 30 MB"));
    undo_key(&mut rt);
    assert_eq!(names(&rt).len(), 6, "as one edit");
}

#[test]
fn add_file_asks_first_above_50_mb_but_not_at_it() {
    let dir = TempDir::new("add-big");
    let (exact, over) = (dir.path("exact.bin"), dir.path("over.bin"));
    big_file(&exact, 50 * MB);
    big_file(&over, 50 * MB + 1);
    let mut rt = app();
    open_files(&mut rt);
    add_file(&mut rt, &exact);
    assert!(attach_prompt(&rt).is_empty(), "50 MB goes in without asking");
    assert_eq!(names(&rt), ["exact.bin, 50 MB"]);
    add_file(&mut rt, &over);
    settle(&mut rt);
    assert!(attach_prompt(&rt).iter().any(|t| t == "Attach 1 file (50 MB)?"), "{:?}", attach_prompt(&rt));
    press(&mut rt, "attachprompt-attach");
    settle(&mut rt);
    assert_eq!(names(&rt), ["exact.bin, 50 MB", "over.bin, 50 MB"]);
}

#[test]
fn closing_the_window_while_attach_asks_shows_only_the_unsaved_changes_prompt() {
    let dir = TempDir::new("close-asking");
    let (small, big) = (dir.path("small.txt"), dir.path("big.bin"));
    fs::write(&small, "s").unwrap();
    big_file(&big, 60 * MB);
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    rt.drop_files(vec![small], Some(at));
    settle(&mut rt);
    rt.drop_files(vec![big], Some(at));
    settle(&mut rt);
    assert!(!attach_prompt(&rt).is_empty());
    assert!(!simulate_close_request(&mut rt), "dirty: asks first");
    settle(&mut rt);
    assert!(attach_prompt(&rt).is_empty(), "one dialog at a time");
    assert!(save_prompt_texts(&rt).iter().any(|t| t == "Save changes?"));
}

#[test]
fn files_dropped_on_the_empty_list_go_in() {
    let dir = TempDir::new("drop-empty");
    let notes = dir.path("notes.txt");
    fs::write(&notes, "n").unwrap();
    let mut rt = app();
    open_files(&mut rt);
    let [x, y, w, h] = rt.presented("files-empty").expect("the empty list").0;
    rt.drop_files(vec![notes], Some((x + w / 2.0, y + h / 2.0)));
    settle(&mut rt);
    assert_eq!(names(&rt), ["notes.txt, 1 B"]);
}

#[test]
fn a_drop_with_a_folder_asks_nothing_and_adds_none() {
    let dir = TempDir::new("drop-folder");
    let (big, folder) = (dir.path("big.bin"), dir.path("folder"));
    big_file(&big, 60 * MB);
    fs::create_dir(&folder).unwrap();
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    rt.drop_files(vec![big, folder], Some(at));
    settle(&mut rt);
    assert!(attach_prompt(&rt).is_empty(), "nothing to ask about");
    assert_eq!(names(&rt).len(), 6, "none added");
    let toast = add_toast(&rt).join(" ");
    assert!(toast.contains("folder: It's a folder"), "{toast}");
}

#[test]
fn an_add_file_answer_while_a_dialog_is_open_does_nothing() {
    let dir = TempDir::new("add-behind-modal");
    let (small, big) = (dir.path("small.txt"), dir.path("big.bin"));
    fs::write(&small, "s").unwrap();
    big_file(&big, 60 * MB);
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let at = on_list(&rt);
    rt.drop_files(vec![small], Some(at));
    settle(&mut rt);
    press(&mut rt, "add-file");
    assert!(!simulate_close_request(&mut rt), "dirty: asks first");
    settle(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(big) });
    settle(&mut rt);
    assert!(attach_prompt(&rt).is_empty(), "no second dialog");
    assert!(save_prompt_texts(&rt).iter().any(|t| t == "Save changes?"));
    assert_eq!(rt.state.per_doc.attached_files.files().len(), 7, "nothing added behind it");
}

#[test]
fn remove_takes_the_selected_file_out_at_once_as_one_edit_that_undoes() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let all = names(&rt);
    assert_eq!(toolbar_button(&rt, "remove-file"), (Role::Button, "Remove".into(), true), "nothing selected");
    assert_eq!(description(&rt, "remove-file").as_deref(), Some("Select a file to remove it"));
    click_on(&mut rt, "file1");
    settle(&mut rt);
    assert_eq!(selected_row(&rt).as_deref(), Some("budget.xlsx, 2 KB"));
    assert_eq!(toolbar_button(&rt, "remove-file"), (Role::Button, "Remove".into(), false));
    press(&mut rt, "remove-file");
    settle(&mut rt);
    assert!(no_prompt_showing(&rt), "no confirmation");
    let expected: Vec<String> = all.iter().filter(|n| !n.starts_with("budget.xlsx")).cloned().collect();
    assert_eq!(names(&rt), expected);
    assert_eq!(selected_row(&rt).as_deref(), Some(expected[1].as_str()), "the next file takes its place");
    assert!(rt.state.dirty());
    undo_key(&mut rt);
    assert_eq!(names(&rt), all, "undo brings it back");
    assert!(!rt.state.dirty());
    redo_key(&mut rt);
    assert_eq!(names(&rt), expected);
}

/// Is no save or unsaved-changes prompt showing?
fn no_prompt_showing(rt: &Runtime<State>) -> bool {
    overlay(rt, "saveprompt-dialog").is_none() && attach_prompt(rt).is_empty()
}

#[test]
fn delete_and_the_rows_context_menu_remove_too_and_the_last_row_selects_the_one_before() {
    let mut rt = app_on(ATTACHED);
    open_files(&mut rt);
    let all = names(&rt);
    let last = all.len() - 1;
    click_on(&mut rt, &format!("file{last}"));
    settle(&mut rt);
    press_key(&mut rt, Key::Delete);
    assert_eq!(names(&rt), all[..last], "the last row went");
    assert_eq!(selected_row(&rt).as_deref(), Some(all[last - 1].as_str()), "the one before is selected");

    right_click_file(&mut rt, 0);
    press(&mut rt, "filemenu-item1");
    assert!(menu_entries(&rt).is_empty(), "the menu closes");
    assert_eq!(names(&rt), all[1..last]);
    assert_eq!(selected_row(&rt).as_deref(), Some(all[1].as_str()));
    undo_key(&mut rt);
    undo_key(&mut rt);
    assert_eq!(names(&rt), all, "each removal one undo");
}

#[test]
fn removing_the_only_file_leaves_the_empty_list_and_saves_without_it() {
    let dir = TempDir::new("remove-save");
    let mut rt = app_on(ATTACHED_OPEN);
    assert!(files_shown(&rt), "it opens on Files");
    click_on(&mut rt, "file0");
    settle(&mut rt);
    press(&mut rt, "remove-file");
    assert!(overlay_texts(&rt, "files-tab").iter().any(|t| t == "No attached files"));
    ctrl_shift_s(&mut rt);
    let out = dir.path("without.pdf");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(out.clone()) });
    assert!(!rt.state.dirty());
    let saved = app_on(out.to_str().unwrap());
    assert!(files_shown(&saved), "it still asks to open on Files");
    assert!(overlay_texts(&saved, "files-tab").iter().any(|t| t == "No attached files"), "and lists none");
}

#[test]
fn remove_is_disabled_on_documents_whose_files_cant_change() {
    for (fixture, why) in [
        (ENCRYPTED, "The document's permissions don't allow changes to attached files"),
        (CERTIFIED, "The document's signature doesn't allow changes to attached files"),
    ] {
        let mut rt = app_on(fixture);
        open_files(&mut rt);
        let before = rt.state.per_doc.attached_files.files().len();
        assert!(before > 0, "{fixture} has a file to remove");
        click_on(&mut rt, "file0");
        settle(&mut rt);
        assert_eq!(toolbar_button(&rt, "remove-file"), (Role::Button, "Remove".into(), true), "{fixture}");
        assert_eq!(description(&rt, "remove-file").as_deref(), Some(why));
        press(&mut rt, "remove-file");
        press_key(&mut rt, Key::Delete);
        right_click_file(&mut rt, 0);
        assert!(menu_entries(&rt).contains(&("Remove".to_string(), Some(why.to_string()), true)), "{fixture}");
        press(&mut rt, "filemenu-item1");
        assert_eq!(rt.state.per_doc.attached_files.files().len(), before, "{fixture}: nothing removed");
        assert!(!rt.state.dirty());
    }
}

#[test]
fn backspace_removes_too_as_on_pages_and_a_removal_on_an_approval_signed_document_warns_on_save() {
    let dir = TempDir::new("remove-signed");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = app_on(signed.to_str().unwrap());
    open_files(&mut rt);
    let before = names(&rt).len();
    click_on(&mut rt, "file0");
    settle(&mut rt);
    press_key(&mut rt, Key::Backspace);
    assert_eq!(names(&rt).len(), before - 1);
    ctrl_s(&mut rt);
    let note = signed_save_note(true).into_owned();
    assert!(save_prompt_texts(&rt).contains(&note));
}

/// The document with a comment and an attached file, its Files tab showing and the comment's card
/// open, its field focused.
fn files_beside_a_card() -> Runtime<State> {
    let mut rt = app_on(REMOVAL);
    open_files(&mut rt);
    click_comment(&mut rt, 0, 0);
    assert!(rt.state.per_doc.card.is_some() && rt.state.per_doc.card_text.focused, "ready for typing");
    rt
}

#[test]
fn a_held_esc_closes_the_card_and_stays_in_the_list() {
    let mut rt = files_beside_a_card();
    click_on(&mut rt, "file0");
    settle(&mut rt);
    hold_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.per_doc.card, None, "the card closes");
    assert_eq!(focused(&rt).as_deref(), Some(LIST), "the repeats don't leave the list");
    press_key(&mut rt, Key::Escape);
    assert_eq!(focused(&rt), None, "another Esc goes back to the document");
}

#[test]
fn a_click_on_a_file_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = files_beside_a_card();
    rt.update(|s, tx| s.go_to_page(2, tx));
    settle(&mut rt);
    assert!(!rt.state.card_shows(), "the card's comment is out of view");
    click_on(&mut rt, "file0");
    settle(&mut rt);
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert!(rt.state.card_shows());
    assert_eq!(focused(&rt).as_deref(), Some(LIST), "the list keeps them as the card shows again");
}

#[test]
fn a_click_beside_the_rows_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = files_beside_a_card();
    type_key(&mut rt, "Typed. ", Mods::default());
    rt.update(|s, tx| s.go_to_page(2, tx));
    settle(&mut rt);
    let [x, y, w, h] = rt.presented(LIST).expect("the list drawn").0;
    click(&mut rt, (x + w / 2.0, y + h - 10.0), 1);
    settle(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some(LIST), "Rune gives the list the keys");
    assert!(rt.state.can_undo() && rt.state.card_typing().is_none(), "the typing is committed");
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some(LIST), "and it keeps them as the card shows again");
}

#[test]
fn assistive_techs_press_on_a_file_takes_the_keys_and_commits_the_typing_in_a_card_out_of_view() {
    let mut rt = files_beside_a_card();
    type_key(&mut rt, "Typed. ", Mods::default());
    rt.update(|s, tx| s.go_to_page(2, tx));
    settle(&mut rt);
    assert!(rt.accessibility_action("file0", Action::Click, None));
    settle(&mut rt);
    assert!(rt.state.can_undo() && rt.state.card_typing().is_none(), "committed");
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some(LIST));
}
