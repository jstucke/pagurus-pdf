//! App tests for repairing a damaged document (see `repair`): the first change asks, the repair
//! makes it, Cancel drops it, typing isn't lost without a word, and what can't be repaired takes
//! no edits.

use std::path::PathBuf;

use rune::Runtime;

use super::comments::{click_comment, leave_card_text};
use super::delete::ids;
use super::edits::{press, sizes, undo_key};
use super::form_fill::{fill_in_name, undo, value};
use super::marks::reopened;
use super::pages::{open_pages, selected};
use super::read_only::description;
use super::save::{TempDir, ctrl_s, simulate_close_request};
use super::*;

const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");
const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-merge-source.pdf");

/// Anna's note on page 1 of `COMMENTS`.
const ANNAS_NOTE: usize = 0;

/// `fixture` without the last `missing` entries of its xref table, and with a wrong offset for its
/// first object if `astray`: hayro then finds the others all the same.
fn damaged(fixture: &str, missing: usize, astray: bool) -> Vec<u8> {
    let mut pdf = std::fs::read(fixture).unwrap();
    let find = |pdf: &[u8], what: &[u8]| pdf.windows(what.len()).rposition(|w| w == what).unwrap() + what.len();
    let count_at = find(&pdf, b"\nxref\n0 ");
    let entries = count_at + pdf[count_at..].iter().position(|&b| b == b'\n').unwrap() + 1;
    let count: usize = std::str::from_utf8(&pdf[count_at..entries]).unwrap().trim().parse().unwrap();
    if astray {
        pdf[entries + 20..entries + 30].copy_from_slice(b"0000000003");
    }
    let kept = count - missing;
    let (from, to) = (entries + 20 * kept, entries + 20 * count);
    [&pdf[..count_at], format!("{kept}\n").as_bytes(), &pdf[entries..from], &pdf[to..]].concat()
}

/// The viewer on `pdf`, saved as `name` in `dir`.
fn app_with(dir: &TempDir, name: &str, pdf: &[u8]) -> (Runtime<State>, PathBuf) {
    let file = dir.path(name);
    std::fs::write(&file, pdf).unwrap();
    (app_on(file.to_str().unwrap()), file)
}

fn asks(rt: &Runtime<State>) -> bool {
    overlay(rt, "repairprompt-dialog").is_some()
}

fn rotate_page_1(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(rt);
}

#[test]
fn the_first_change_asks_and_repair_and_edit_makes_it_keeping_everything() {
    let dir = TempDir::new("repair");
    let (mut rt, file) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    assert!(!asks(&rt), "not on opening");
    let (before, all) = (sizes(&rt), ids(&rt));
    rt.update(|s, tx| s.go_to_page(2, tx));
    settle(&mut rt);
    rotate_page_1(&mut rt);
    let texts = overlay_texts(&rt, "repairprompt-dialog");
    for says in [
        "Repair file?",
        "This file is damaged. Its index doesn't match its contents.",
        "Pagurus PDF can rebuild it, but some content may be missing or outdated. Check the pages before you save.",
        "Cancel",
        "Repair and edit",
    ] {
        assert!(texts.iter().any(|t| t == says), "{says}: {texts:?}");
    }
    assert!(sizes(&rt) == before && !rt.state.dirty(), "nothing changed yet");

    press(&mut rt, "repairprompt-repair");
    assert!(!asks(&rt));
    assert_eq!(sizes(&rt)[0], [before[0][1], before[0][0]], "turned");
    assert_eq!(ids(&rt), all, "the same pages");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 6", "where the view was");
    let right = pdfcore::Document::open(std::fs::read(COMMENTS).unwrap().into()).unwrap();
    let comments = |d: &pdfcore::Document| (0..6).map(|p| d.comments(p).len()).collect::<Vec<_>>();
    assert_eq!(comments(&reopened(&rt)), comments(&right));

    // The next change doesn't ask again, and with every one undone the repair is still to save.
    rotate_page_1(&mut rt);
    assert!(!asks(&rt));
    undo_key(&mut rt);
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(rt.state.dirty() && !rt.state.can_undo());
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());
    let saved = pdfcore::Document::open(std::fs::read(&file).unwrap().into()).unwrap();
    assert_eq!((saved.damage(), comments(&saved)), (pdfcore::Damage::None, comments(&right)));
}

#[test]
fn cancel_leaves_the_document_as_it_was_and_the_next_change_asks_again() {
    let dir = TempDir::new("repair-cancel");
    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    let before = sizes(&rt);
    rotate_page_1(&mut rt);
    press(&mut rt, "repairprompt-cancel");
    assert!(!asks(&rt) && sizes(&rt) == before && !rt.state.dirty());
    rotate_page_1(&mut rt);
    assert!(asks(&rt));
}

#[test]
fn inserting_and_attaching_finish_after_the_repair_without_an_error_first() {
    let dir = TempDir::new("repair-insert");
    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    open_pages(&mut rt);
    rt.update(|s, tx| {
        s.insert_pages(1, &[PathBuf::from(SOURCE)], tx);
    });
    settle(&mut rt);
    assert!(asks(&rt) && rt.state.failure_toast.is_none());
    press(&mut rt, "repairprompt-repair");
    assert_eq!((rt.state.page_count(), selected(&rt)), (9, vec![1, 2, 3]));
    assert!(rt.state.failure_toast.is_none());

    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    let new = dir.path("new.txt");
    std::fs::write(&new, "new").unwrap();
    rt.update(|s, tx| s.add_files(&[new], tx));
    settle(&mut rt);
    assert!(asks(&rt) && rt.state.failure_toast.is_none());
    press(&mut rt, "repairprompt-repair");
    let files: Vec<&str> = rt.state.attached_files.files().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(files, ["new.txt"]);
}

#[test]
fn typing_in_the_card_waits_for_the_repair_also_when_the_window_closes() {
    let dir = TempDir::new("repair-typing");
    let pdf = damaged(COMMENTS, 15, true);
    let typing = |text: &str| {
        let (mut rt, _) = app_with(&dir, "damaged.pdf", &pdf);
        click_comment(&mut rt, 0, ANNAS_NOTE);
        command(&mut rt, 'a');
        type_key(&mut rt, text, Mods::default());
        rt
    };
    let note = |rt: &Runtime<State>| reopened(rt).comments(0)[ANNAS_NOTE].text.clone().unwrap();

    let mut rt = typing("Kept.");
    leave_card_text(&mut rt);
    assert!(asks(&rt));
    press(&mut rt, "repairprompt-repair");
    assert_eq!(note(&rt), "Kept.");
    assert_eq!(rt.state.card_text.text, "Kept.");

    let mut rt = typing("Not lost.");
    assert!(!simulate_close_request(&mut rt), "the window stays");
    assert!(asks(&rt));
    press(&mut rt, "repairprompt-repair");
    assert_eq!(note(&rt), "Not lost.");
    assert!(!simulate_close_request(&mut rt) && overlay(&rt, "saveprompt-dialog").is_some(), "to save now");

    let mut rt = typing("Dropped.");
    assert!(!simulate_close_request(&mut rt));
    assert!(!simulate_close_request(&mut rt) && asks(&rt), "nor at a second try");
    press(&mut rt, "repairprompt-cancel");
    assert_eq!(rt.state.card_text.text, "Please check this sentence.");
    assert!(simulate_close_request(&mut rt), "nothing left to keep");
}

#[test]
fn a_repair_that_finds_more_pages_shows_them_and_doesnt_make_the_change() {
    let dir = TempDir::new("repair-pages");
    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(SAMPLE, 25, false));
    assert_eq!(rt.state.page_count(), 2, "one is missing");
    rotate_page_1(&mut rt);
    press(&mut rt, "repairprompt-repair");
    let right = pdfcore::Document::open(std::fs::read(SAMPLE).unwrap().into()).unwrap();
    assert_eq!(sizes(&rt), right.page_sizes(), "all there, none turned");
    let texts = overlay_texts(&rt, "repairedpages");
    let says = "The repair found 1 page that was missing. Your change wasn't made: make it again.";
    assert!(texts.iter().any(|t| t == says), "{texts:?}");
    assert!(rt.state.dirty() && !rt.state.can_undo());
    assert_eq!(selected(&rt), [rt.state.page]);
    rotate_page_1(&mut rt);
    assert!(!asks(&rt) && rt.state.can_undo());
}

/// The viewer on `FORM` in need of a repair, without its usage rights, which that would break.
fn app_on_damaged_form(dir: &TempDir) -> Runtime<State> {
    let form = |missing| {
        let mut pdf = damaged(FORM, missing, true);
        let perms = pdf.windows(6).position(|w| w == b"/Perms").unwrap();
        pdf[perms + 1] = b'X';
        pdf
    };
    let needs_it = |pdf: &Vec<u8>| {
        pdfcore::Document::open(pdf.clone().into()).is_ok_and(|d| d.damage() == pdfcore::Damage::Repairable)
    };
    let pdf = (1..20).map(form).find(needs_it).expect("an object it uses");
    app_with(dir, "form.pdf", &pdf).0
}

#[test]
fn a_form_filled_in_keeps_what_was_typed_after_the_repair() {
    let dir = TempDir::new("repair-form");
    let mut rt = app_on_damaged_form(&dir);
    let name = |rt: &Runtime<State>| value(rt, "Form1.Person.Name").unwrap();
    let before = name(&rt);
    fill_in_name(&mut rt, "Berta");
    assert!(asks(&rt));
    assert_eq!(name(&rt), before);
    press(&mut rt, "repairprompt-repair");
    assert_eq!(name(&rt), "Berta");
    assert!(rt.state.can_undo());
    undo(&mut rt);
    assert_eq!(name(&rt), before);
}

#[test]
fn what_a_forms_script_shows_and_asks_for_waits_for_the_repair() {
    let dir = TempDir::new("repair-form-script");
    // As a button whose script changes a value, shows a message and asks for Add file….
    let press_button = |rt: &mut Runtime<State>| {
        let id = form_view(rt).at("Form1.Person.Name");
        rt.update(|s, tx| {
            let press = move |form: &mut xfa::Form| {
                let mut outcome = form.commit_text(id, "Berta");
                outcome.messages.push(xfa::Message { title: String::new(), text: "Filled in.".into() });
                outcome.requests.push(xfa::Request::AddFileAttachment);
                outcome
            };
            s.fill(press, tx);
        });
        settle(rt);
    };
    let mut rt = app_on_damaged_form(&dir);
    press_button(&mut rt);
    assert!(asks(&rt));
    press(&mut rt, "repairprompt-cancel");
    assert!(!rt.state.dialog_open() && rt.file_dialog().is_none(), "canceled, so nothing of it");
    press_button(&mut rt);
    press(&mut rt, "repairprompt-repair");
    assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Berta"));
    assert!(overlay_texts(&rt, "formmessage-dialog").iter().any(|t| t == "Filled in."));
    press(&mut rt, "formmessage-ok");
    assert_eq!(rt.file_dialog().map(|(_, o)| o.title.clone()).as_deref(), Some("Add file"));
}

#[test]
fn a_signed_document_that_would_need_it_takes_no_edits_saying_why() {
    let dir = TempDir::new("repair-signed");
    let beyond = |pdf: &Vec<u8>| {
        pdfcore::Document::open(pdf.clone().into()).is_ok_and(|d| d.damage() == pdfcore::Damage::Beyond)
    };
    let pdf = (1..30).map(|n| damaged(SIGNED, n, true)).find(beyond).expect("an object it uses");
    let (mut rt, _) = app_with(&dir, "signed.pdf", &pdf);
    rt.update(|s, _| {
        s.sidebar_open = true;
        s.sidebar_tab = crate::sidebar::SidebarTab::Pages;
    });
    settle(&mut rt);
    assert_eq!(description(&rt, "insert-pages").as_deref(), Some("This document is damaged and can't be changed"));
    rotate_page_1(&mut rt);
    assert!(!asks(&rt) && !rt.state.dirty());
}
