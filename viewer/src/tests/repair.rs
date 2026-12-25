//! App tests for repairing a damaged document (see `repair`): the first change asks, the repair
//! makes it, Cancel drops it, typing isn't lost without a word, and what can't be repaired takes
//! no edits.

use std::path::PathBuf;

use rune::Runtime;

use super::comments::{click_comment, leave_card_text, over_comment};
use super::delete::ids;
use super::edits::{press, sizes, undo_key};
use super::form_fill::{fill_in_name, type_text, typing_over, undo, value};
use super::marks::reopened;
use super::pages::{open_pages, selected};
use super::read_only::description;
use super::save::{TempDir, ctrl_s, simulate_close_request};
use super::*;

const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");
const OUTLINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-outline-open.pdf");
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
    let files: Vec<&str> = rt.state.per_doc.attached_files.files().iter().map(|f| f.name.as_str()).collect();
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
    assert_eq!(rt.state.per_doc.card_text.text, "Kept.");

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
    assert_eq!(rt.state.per_doc.card_text.text, "Please check this sentence.");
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
    assert_eq!(selected(&rt), [rt.state.per_doc.page]);
    rotate_page_1(&mut rt);
    assert!(!asks(&rt) && rt.state.can_undo());
}

/// `FORM` damaged as [`damaged`] does, without its usage rights, which a repair would break.
fn damaged_form(missing: usize, astray: bool) -> Vec<u8> {
    let mut pdf = damaged(FORM, missing, astray);
    let perms = pdf.windows(6).position(|w| w == b"/Perms").unwrap();
    pdf[perms + 1] = b'X';
    pdf
}

/// The viewer on `FORM` in need of a repair.
fn app_on_damaged_form(dir: &TempDir) -> Runtime<State> {
    let form = |missing| damaged_form(missing, true);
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

/// Types `text` over the note in the open card of Anna's comment.
fn type_in_annas_card(rt: &mut Runtime<State>, text: &str) {
    click_comment(rt, 0, ANNAS_NOTE);
    command(rt, 'a');
    type_key(rt, text, Mods::default());
}

#[test]
fn an_action_right_after_typing_is_made_with_it() {
    let dir = TempDir::new("repair-typing-action");
    let pdf = damaged(COMMENTS, 15, true);
    let app = || app_with(&dir, "damaged.pdf", &pdf).0;
    let count = |rt: &Runtime<State>| reopened(rt).comments(0).len();

    let mut rt = app();
    let before = count(&rt);
    type_in_annas_card(&mut rt, "Edited");
    rt.update(|s, tx| s.delete_card_comment(tx));
    settle(&mut rt);
    assert!(asks(&rt) && count(&rt) == before);
    press(&mut rt, "repairprompt-repair");
    assert!(count(&rt) < before, "deleted");
    undo_key(&mut rt);
    assert_eq!(reopened(&rt).comments(0)[ANNAS_NOTE].text.as_deref(), Some("Edited"));

    // By a press on the button, which takes focus from the field first.
    let mut rt = app();
    type_in_annas_card(&mut rt, "Edited");
    press(&mut rt, "card-delete");
    assert!(asks(&rt));
    press(&mut rt, "repairprompt-repair");
    assert_eq!(count(&rt), before - 1);

    // The same in a form: with the field focused still, and by a press on the button.
    for by_press in [false, true] {
        let mut rt = app_on_damaged_form(&dir);
        typing_over(&mut rt, "Form1.Person.Name");
        type_text(&mut rt, "Berta");
        if by_press {
            press(&mut rt, "xfa:Form1.AddTrip");
        } else {
            let add = form_view(&rt).at("Form1.AddTrip");
            rt.update(|s, tx| s.press_form_button(add, tx));
            settle(&mut rt);
        }
        assert!(asks(&rt));
        press(&mut rt, "repairprompt-repair");
        assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Berta"), "{by_press}");
        assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_some(), "a third trip, {by_press}");
    }

    let mut rt = app_on_damaged_form(&dir);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Berta");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    press(&mut rt, "repairprompt-cancel");
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Name/value"), "Ada Lovelace", "canceled, so dropped");
    assert!(!asks(&rt));
}

#[test]
fn the_settings_show_after_the_repair_that_typing_asks_for() {
    let dir = TempDir::new("repair-settings");
    let settings_shown = |rt: &Runtime<State>| overlay(rt, "settings-dialog").is_some();
    for (by_key, in_form) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut rt = if in_form {
            let mut rt = app_on_damaged_form(&dir);
            typing_over(&mut rt, "Form1.Person.Name");
            type_text(&mut rt, "Berta");
            rt
        } else {
            let mut rt = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true)).0;
            type_in_annas_card(&mut rt, "Edited");
            rt
        };
        if by_key {
            command(&mut rt, ',');
            settle(&mut rt);
        } else {
            press(&mut rt, "settings");
        }
        assert!(asks(&rt) && !settings_shown(&rt), "{by_key}, {in_form}");
        press(&mut rt, "repairprompt-repair");
        assert!(!asks(&rt) && settings_shown(&rt), "{by_key}, {in_form}");
        if in_form {
            assert_eq!(value(&rt, "Form1.Person.Name").as_deref(), Some("Berta"));
        } else {
            assert_eq!(reopened(&rt).comments(0)[ANNAS_NOTE].text.as_deref(), Some("Edited"));
        }
    }
}

#[test]
fn no_menu_opens_over_the_question() {
    let dir = TempDir::new("repair-menu");
    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    type_in_annas_card(&mut rt, "Edited");
    let (x, y) = over_comment(&rt, 0, ANNAS_NOTE, 0);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    assert!(asks(&rt) && rt.state.overlays.comment_menu.is_none());
    press(&mut rt, "repairprompt-repair");
    assert_eq!(reopened(&rt).comments(0)[ANNAS_NOTE].text.as_deref(), Some("Edited"));
    assert!(rt.state.overlays.comment_menu.is_none());
}

#[test]
fn comments_that_didnt_show_keep_the_change_from_being_made() {
    let dir = TempDir::new("repair-comments");
    let (mut rt, _) = app_with(&dir, "damaged.pdf", &damaged(COMMENTS, 15, false));
    let right = pdfcore::Document::open(std::fs::read(COMMENTS).unwrap().into()).unwrap();
    let comments = |d: &pdfcore::Document| (0..6).map(|p| d.comments(p).len()).collect::<Vec<_>>();
    assert_ne!(comments(&reopened(&rt)), comments(&right), "some are missing");
    rotate_page_1(&mut rt);
    press(&mut rt, "repairprompt-repair");
    let says = "The repair found content that was missing. Your change wasn't made: make it again.";
    assert!(overlay_texts(&rt, "repairedpages").iter().any(|t| t == says));
    assert_eq!(comments(&reopened(&rt)), comments(&right));
    assert_eq!(sizes(&rt), right.page_sizes());
}

#[test]
fn an_outline_or_form_that_didnt_show_does_after_the_repair() {
    let dir = TempDir::new("repair-outline");
    let missing = (1..20).map(|n| damaged(OUTLINE, n, false)).find(|pdf| {
        let doc = pdfcore::Document::open(pdf.clone().into());
        doc.is_ok_and(|d| d.outline().is_empty() && d.damage() == pdfcore::Damage::Repairable)
    });
    let (mut rt, _) = app_with(&dir, "outline.pdf", &missing.expect("no outline"));
    assert!(rt.state.per_doc.outline.is_empty());
    rotate_page_1(&mut rt);
    press(&mut rt, "repairprompt-repair");
    assert!(!rt.state.per_doc.outline.is_empty() && rt.state.can_undo());

    let missing = (1..20).map(|n| damaged_form(n, false)).find(|pdf| {
        let doc = pdfcore::Document::open(pdf.clone().into());
        doc.is_ok_and(|d| matches!(d.form_packets(), Some(Err(_))) && d.damage() == pdfcore::Damage::Repairable)
    });
    let (mut rt, _) = app_with(&dir, "form.pdf", &missing.expect("no packets"));
    assert!(!rt.state.form_view());
    let new = dir.path("new.txt");
    std::fs::write(&new, "new").unwrap();
    rt.update(|s, tx| s.add_files(&[new], tx));
    settle(&mut rt);
    press(&mut rt, "repairprompt-repair");
    assert!(rt.state.form_view() && form_view(&rt).fillable());
}

#[test]
fn a_form_too_damaged_to_change_takes_no_input_saying_why() {
    let dir = TempDir::new("repair-form-beyond");
    let beyond = |pdf: &Vec<u8>| {
        let doc = pdfcore::Document::open(pdf.clone().into());
        doc.is_ok_and(|d| matches!(d.form_packets(), Some(Ok(_))) && d.damage() == pdfcore::Damage::Beyond)
    };
    let pdf = (1..20).map(|n| damaged(FORM, n, true)).find(beyond).expect("an object it uses");
    let (rt, _) = app_with(&dir, "form.pdf", &pdf);
    assert!(rt.state.form_view() && !form_view(&rt).fillable());
    assert_eq!(shown_text(&rt, "form-read-only"), "This document is damaged and can't be changed");

    // Also once a repair has failed.
    let mut rt = app_on_damaged_form(&dir);
    fill_in_name(&mut rt, "Berta");
    rt.state.doc.as_mut().unwrap().base_bytes = pdf.into();
    press(&mut rt, "repairprompt-repair");
    assert!(!form_view(&rt).fillable());
    assert_eq!(shown_text(&rt, "form-read-only"), "This document is damaged and can't be changed");
    assert!(!overlay_texts(&rt, "repairfailed").is_empty());
}

/// [`COMMENTS`], damaged, with typing in Anna's card, which is scrolled out of view; the sidebar
/// shows its tab named `tab`.
fn typing_out_of_view(dir: &TempDir, tab: &str) -> Runtime<State> {
    let (mut rt, _) = app_with(dir, "damaged.pdf", &damaged(COMMENTS, 15, true));
    open_sidebar(&mut rt);
    choose_tab(&mut rt, tab);
    type_in_annas_card(&mut rt, "Edited");
    rt.update(|s, tx| s.go_to_page(3, tx));
    settle(&mut rt);
    assert!(!rt.state.card_shows() && !asks(&rt));
    rt
}

#[test]
fn a_right_click_in_the_sidebar_asks_about_typing_out_of_view_and_opens_no_menu() {
    let dir = TempDir::new("repair-sidebar-menu");
    let mut rt = typing_out_of_view(&dir, "Pages");
    let [x, y, w, h] = rt.presented("thumb3").expect("the thumbnail drawn").0;
    super::mark_control::right_click(&mut rt, (x + w / 2.0, y + h / 2.0));
    assert!(asks(&rt));
    assert!(rt.state.overlays.thumb_menu.is_none(), "no menu under the question");
    press(&mut rt, "repairprompt-repair");
    assert_eq!(reopened(&rt).comments(0)[ANNAS_NOTE].text.as_deref(), Some("Edited"));

    // A file's row.
    let mut rt = typing_out_of_view(&dir, "Files");
    let file = pdfcore::AttachedFile { name: "a.txt".into(), description: None, size: None, modified: None };
    rt.update(|s, _| s.per_doc.attached_files = crate::attached_files::AttachedFiles::new(vec![file]));
    settle(&mut rt);
    let [x, y, w, h] = rt.presented("file0").expect("the row drawn").0;
    super::mark_control::right_click(&mut rt, (x + w / 2.0, y + h / 2.0));
    assert!(asks(&rt));
    assert!(rt.state.overlays.file_menu.is_none());
}

#[test]
fn a_web_address_in_the_outline_waits_for_the_question_about_typing_out_of_view() {
    let dir = TempDir::new("repair-outline-address");
    let address = pdfcore::WebAddress::new("https://example.com/").unwrap();
    let site = pdfcore::OutlineEntry {
        title: "A site".into(),
        open: false,
        action: Some(pdfcore::Action::Open(address)),
        children: Vec::new(),
    };
    for by_key in [false, true] {
        let mut rt = typing_out_of_view(&dir, "Outline");
        let entry = site.clone();
        rt.update(|s, _| s.per_doc.outline = crate::outline::tree(vec![entry]));
        settle(&mut rt);
        if by_key {
            rt.state.per_doc.outline.click("0", Mods::default());
            rt.update(|_, tx| tx.focus("outline", false));
            press_key(&mut rt, Key::Enter);
        } else {
            click_entry(&mut rt, "A site");
        }
        assert!(asks(&rt), "by key: {by_key}");
        assert!(!dialog_open(&rt), "by key: {by_key}: not in place of the question");
        press(&mut rt, "repairprompt-repair");
        assert_eq!(reopened(&rt).comments(0)[ANNAS_NOTE].text.as_deref(), Some("Edited"), "by key: {by_key}");
    }
}
