//! App tests for password-protected documents (see the glossary): the dialog asking for the
//! password, what it opens, what Cancel leaves, and what the opened document can do.

use std::fs;

use crate::portal::{PrintPrepared, PrintSent};
use rune::a11y::Role;
use rune::{FileDialogKind, ScriptedFileDialog};

use super::attached_files::{names, open_files};
use super::edits::{press, toolbar_button};
use super::print::{NO_PRINT, PRINT, choose, dialog_shown, job_sent, print_tooltip};
use super::save::{TempDir, answer_file_dialog, ctrl_shift_s, save_prompt_texts, simulate_close_request};
use super::*;

/// User password `user`, owner password `owner`; printing forbidden. RC4 (revision 3).
const PASSWORD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-password.pdf");
/// The same with AES-256 (revision 6).
const PASSWORD_AES256: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-password-aes256.pdf");

/// The same passwords with AES-256, printing allowed.
const PASSWORD_FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-password-form.pdf");

/// Opens without a password, forbids printing, and its owner password is empty.
const EMPTY_OWNER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted-empty-owner.pdf");

/// Is the password dialog showing?
fn asking(rt: &Runtime<State>) -> bool {
    overlay(rt, "password-dialog").is_some()
}

/// What the password field holds (empty while the dialog is closed).
fn typed(rt: &Runtime<State>) -> String {
    rt.state.overlays.password().map_or_else(String::new, |d| d.text.text.clone())
}

/// Has the password field the focus?
fn field_focused(rt: &Runtime<State>) -> bool {
    rt.state.overlays.password().is_some_and(|d| d.text.focused)
}

/// Types `password` into what has focus and presses Enter.
pub(super) fn enter(rt: &mut Runtime<State>, password: &str) {
    type_key(rt, password, Mods::default());
    key(rt, Key::Enter);
    settle(rt);
}

/// Page `page`'s text, once the workers have extracted it.
fn page_text(rt: &Runtime<State>, page: usize) -> String {
    rt.state.page_text(page).expect("the page's text").text().trim_end().to_string()
}

#[test]
fn the_user_or_owner_password_opens_the_document_and_its_pages_render() {
    for (path, name, title) in [
        (PASSWORD, "viewer-test-password.pdf", "Password-protected, RC4"),
        (PASSWORD_AES256, "viewer-test-password-aes256.pdf", "Password-protected, AES-256"),
    ] {
        for password in ["user", "owner"] {
            let mut rt = started_with(path);
            assert!(asking(&rt) && rt.state.doc.is_none(), "{name}");
            let texts = overlay_texts(&rt, "password-dialog");
            assert_eq!(texts[0], "Password required");
            assert!(
                texts.contains(&format!("“{name}” is password-protected. Enter its password to open it.")),
                "{texts:?}"
            );

            enter(&mut rt, password);
            assert!(!asking(&rt), "{name} with {password}");
            assert_eq!(rt.state.page_count(), 2);
            assert_eq!(page_text(&rt, 0), format!("{title}\n\nThe first of two pages."));
            assert!(rt.state.doc.as_ref().unwrap().pages[0].pixels.size().0 > 0, "page 1 rendered");
        }
    }
}

#[test]
fn the_field_is_focused_labeled_and_secure_and_its_text_never_shows() {
    let mut rt = started_with(PASSWORD);
    type_key(&mut rt, "hunter2", Mods::default());
    let (_, inside) = overlay(&rt, "password-dialog").unwrap();
    let field = inside.iter().find(|e| e.key.as_deref() == Some("password-field")).expect("the field");
    assert!(rt.element_is_secure(&field.path));
    assert!(field_focused(&rt));

    let tree = rt.accessibility_tree();
    let (id, _) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::PasswordInput && n.label() == Some("Password"))
        .expect("named");
    assert_eq!(tree.focus, *id);
    assert!(!format!("{tree:?}").contains("hunter2"), "not in the accessibility tree");
    assert!(inside.iter().all(|e| !e.text.as_deref().unwrap_or_default().contains("hunter2")), "nor drawn");
}

#[test]
fn a_wrong_password_empties_the_field_says_so_and_can_be_retried() {
    let mut rt = started_with(PASSWORD);
    assert!(!overlay_texts(&rt, "password-dialog").contains(&"Wrong password. Try again.".to_string()));
    for wrong in ["User", "nope"] {
        enter(&mut rt, wrong);
        assert!(asking(&rt) && rt.state.doc.is_none());
        assert!(overlay_texts(&rt, "password-dialog").contains(&"Wrong password. Try again.".to_string()));
        assert_eq!(typed(&rt), "");
    }
    // Also with the Open button, which hands the focus back.
    type_key(&mut rt, "nope", Mods::default());
    press(&mut rt, "password-submit");
    assert!(asking(&rt));
    enter(&mut rt, "user");
    assert!(!asking(&rt));
    assert_eq!(rt.state.page_count(), 2);
}

#[test]
fn open_is_disabled_while_the_field_is_empty() {
    let mut rt = started_with(PASSWORD);
    assert_eq!(toolbar_button(&rt, "password-submit"), (Role::DefaultButton, "Open".into(), true));
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(asking(&rt));
    assert!(!overlay_texts(&rt, "password-dialog").contains(&"Wrong password. Try again.".to_string()), "not tried");
    type_key(&mut rt, "u", Mods::default());
    assert_eq!(toolbar_button(&rt, "password-submit"), (Role::DefaultButton, "Open".into(), false));
}

#[test]
fn cancel_or_esc_with_nothing_open_shows_the_empty_window_without_an_error() {
    for esc in [false, true] {
        let mut rt = started_with(PASSWORD);
        enter(&mut rt, "nope");
        type_key(&mut rt, "hunter2", Mods::default());
        if esc {
            key(&mut rt, Key::Escape);
            settle(&mut rt);
        } else {
            press(&mut rt, "password-cancel");
        }
        assert!(!asking(&rt) && rt.state.doc.is_none(), "esc {esc}");
        assert!(rt.presented("empty-title").is_some());
        assert!(rt.presented("error").is_none());
        rt.update(|s, _| s.open(Path::new(PASSWORD), None));
        settle(&mut rt);
        assert!(asking(&rt));
        assert_eq!(typed(&rt), "", "what was typed is gone");
    }
}

#[test]
fn the_dialog_replaces_an_earlier_files_error_line() {
    let dir = TempDir::new("password-error");
    let broken = dir.path("broken.pdf");
    fs::write(&broken, b"no PDF").unwrap();
    let mut rt = started_with(broken.to_str().unwrap());
    assert!(rt.presented("error").is_some());
    rt.drop_files(vec![PASSWORD.into()], Some((500.0, 400.0)));
    settle(&mut rt);
    press(&mut rt, "password-cancel");
    assert!(rt.presented("error").is_none());
}

/// Drops the password-protected document onto `rt`'s window.
fn drop_protected(rt: &mut Runtime<State>) {
    rt.drop_files(vec![PASSWORD.into()], Some((500.0, 400.0)));
    settle(rt);
}

#[test]
fn a_dropped_or_chosen_file_asks_too() {
    let mut rt = empty_app();
    drop_protected(&mut rt);
    assert!(asking(&rt));
    // Nothing behind the dialog takes another drop.
    rt.drop_files(vec![SAMPLE.into()], Some((500.0, 400.0)));
    settle(&mut rt);
    assert!(asking(&rt) && rt.state.doc.is_none());

    let mut rt = empty_app();
    command(&mut rt, 'o');
    settle(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(PASSWORD.into()) });
    assert!(asking(&rt));
    enter(&mut rt, "owner");
    assert_eq!(rt.state.page_count(), 2);
}

#[test]
fn with_unsaved_changes_their_dialog_comes_first_and_cancel_keeps_the_document_and_its_edits() {
    let mut rt = app();
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    drop_protected(&mut rt);
    assert_eq!(save_prompt_texts(&rt)[0], "Save changes?");
    assert!(!asking(&rt));

    press(&mut rt, "saveprompt-discard");
    assert!(asking(&rt) && rt.state.dirty(), "asked, and nothing discarded yet");
    enter(&mut rt, "nope");
    press(&mut rt, "password-cancel");
    let kept = |rt: &Runtime<State>| {
        let doc = rt.state.doc.as_ref().unwrap();
        assert_eq!((doc.name.as_str(), doc.pages.len()), ("viewer-test.pdf", 2));
        assert!(Arc::ptr_eq(&doc.bytes, &bytes) && rt.state.dirty());
    };
    kept(&rt);
    drop_protected(&mut rt);
    press(&mut rt, "saveprompt-discard");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!asking(&rt));
    kept(&rt);
    rt.update(|s, tx| s.undo(tx));
    settle(&mut rt);
    assert_eq!(rt.state.page_count(), 3, "undo still works");

    // The right password replaces it.
    rt.update(|s, tx| s.redo(tx));
    drop_protected(&mut rt);
    press(&mut rt, "saveprompt-discard");
    enter(&mut rt, "user");
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-password.pdf");
    assert!(!rt.state.dirty());
}

#[test]
fn closing_the_window_with_unsaved_changes_shows_only_their_dialog() {
    let mut rt = app();
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    drop_protected(&mut rt);
    press(&mut rt, "saveprompt-discard");
    type_key(&mut rt, "hunter2", Mods::default());
    assert!(!simulate_close_request(&mut rt));
    assert_eq!(save_prompt_texts(&rt)[0], "Save changes?");
    assert!(!asking(&rt));
}

#[test]
fn opening_the_file_again_or_another_one_forgets_the_password() {
    let mut rt = started_with(PASSWORD);
    enter(&mut rt, "user");
    drop_protected(&mut rt);
    assert!(asking(&rt), "asked again");
    press(&mut rt, "password-cancel");
    assert_eq!(page_text(&rt, 1), "The second page, turned sideways.", "the open one still works");

    drop_sample(&mut rt);
    assert_eq!(rt.state.doc.as_ref().unwrap().password.as_str(), "");
}

#[test]
fn its_attached_files_extract_and_save_as_writes_it_still_encrypted() {
    let dir = TempDir::new("password");
    let mut rt = started_with(PASSWORD);
    enter(&mut rt, "user");
    open_files(&mut rt);
    assert_eq!(names(&rt), ["notes.txt, 16 B"]);
    click_on(&mut rt, "file0");
    settle(&mut rt);
    press(&mut rt, "save-file-copy");
    let copy = dir.path("notes.txt");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(copy.clone()) });
    assert_eq!(fs::read(&copy).unwrap(), b"Kept under lock.");

    ctrl_shift_s(&mut rt);
    let saved = dir.path("copy.pdf");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(saved.clone()) });
    assert_eq!(fs::read(&saved).unwrap(), fs::read(PASSWORD).unwrap());
}

#[test]
fn opened_with_the_owner_password_it_prints_a_decrypted_copy_of_the_pages_chosen() {
    let all: &[(&str, &str)] = &[];
    for (choice, pages) in [(all, 2), (&[("print-pages", "ranges"), ("page-ranges", "1")], 1)] {
        let mut rt = started_with(PASSWORD);
        enter(&mut rt, "owner");
        command(&mut rt, 'p');
        settle(&mut rt);
        choose(&mut rt, choice);
        let (title, bytes) = job_sent(&rt);
        assert_eq!(title, "viewer-test-password.pdf");
        let printed = pdfcore::Document::open(Arc::new(bytes)).expect("opens without a password");
        assert_eq!(printed.page_count(), pages);
        assert_eq!(printed.text(pages - 1).text().trim_end(), "The second page, turned sideways.");
        assert_eq!(
            fs::read(PASSWORD).unwrap(),
            rt.state.doc.as_ref().unwrap().bytes.to_vec(),
            "the document itself stays encrypted"
        );
    }
}

#[test]
fn opened_with_the_user_password_it_prints_a_decrypted_copy_if_the_permissions_allow_printing() {
    let mut rt = started_with(PASSWORD_FORM);
    enter(&mut rt, "user");
    press(&mut rt, "print");
    settle(&mut rt);
    choose(&mut rt, &[]);
    let printed = pdfcore::Document::open(Arc::new(job_sent(&rt).1)).expect("opens without a password");
    assert_eq!(printed.page_count(), 2);
}

#[test]
fn one_too_damaged_to_decrypt_for_printing_says_so_and_sends_nothing() {
    // `startxref` past the end: hayro rebuilds the cross-reference data and opens it anyway.
    let mut bytes = fs::read(PASSWORD).unwrap();
    let at = bytes.windows(10).rposition(|w| w == b"startxref\n").unwrap() + 10;
    bytes[at..].iter_mut().take_while(|b| b.is_ascii_digit()).for_each(|b| *b = b'9');
    let dir = TempDir::new("print-damaged");
    let path = dir.path("damaged.pdf");
    fs::write(&path, bytes).unwrap();
    let mut rt = started_with(path.to_str().unwrap());
    enter(&mut rt, "owner");
    command(&mut rt, 'p');
    settle(&mut rt);
    choose(&mut rt, &[]);
    assert!(rt.print_request().is_none(), "nothing sent");
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "This encrypted PDF is too damaged to print."]);
}

#[test]
fn a_click_beside_the_field_leaves_the_focus_in_it() {
    let mut rt = started_with(PASSWORD);
    click_on(&mut rt, "password-body");
    settle(&mut rt);
    enter(&mut rt, "user");
    assert_eq!(rt.state.page_count(), 2, "typed into the field, not onto the close button");
}

#[test]
fn after_a_wrong_password_the_field_reads_as_invalid_saying_why() {
    let mut rt = started_with(PASSWORD);
    enter(&mut rt, "nope");
    let tree = rt.accessibility_tree();
    let (id, field) = tree.nodes.iter().find(|(_, n)| n.role() == Role::PasswordInput).expect("the field");
    assert_eq!(field.description(), Some("Wrong password. Try again."));
    assert!(field.invalid().is_some());
    assert_eq!(tree.focus, *id);
}

/// An edit that lands behind the dialog (a text mark that waited for text, pages from an Insert
/// pages dialog answered late) isn't lost with the document the password replaces.
#[test]
fn an_edit_made_behind_the_dialog_asks_about_unsaved_changes_before_the_document_goes() {
    let mut rt = app();
    drop_protected(&mut rt);
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    enter(&mut rt, "user");
    assert_eq!(save_prompt_texts(&rt)[0], "Save changes?");
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test.pdf");

    press(&mut rt, "saveprompt-discard");
    assert!(asking(&rt), "then the password again");
    enter(&mut rt, "user");
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-password.pdf");
}

#[test]
fn it_is_read_only_whichever_password_opened_it() {
    for password in ["user", "owner"] {
        let mut rt = started_with(PASSWORD);
        enter(&mut rt, password);
        assert!(rt.state.page_edits_blocked().is_some() && rt.state.comment_edits_blocked().is_some());
        rt.update(|s, tx| s.delete_pages(vec![0], tx));
        settle(&mut rt);
        assert!(rt.state.page_count() == 2 && !rt.state.dirty(), "{password}");
    }
}

/// Presses Ctrl+P on `rt`'s document, which forbids printing.
fn ask_to_unlock(rt: &mut Runtime<State>) {
    command(rt, 'p');
    settle(rt);
    assert!(asking(rt) && rt.print_request().is_none(), "asked first");
}

#[test]
fn ctrl_p_on_a_document_that_forbids_printing_asks_for_its_owner_password_then_shows_the_print_dialog() {
    for (path, name, opened_with) in [
        (NO_PRINT, "viewer-test-encrypted-no-print.pdf", None),
        (PASSWORD, "viewer-test-password.pdf", Some("user")),
        (PASSWORD_AES256, "viewer-test-password-aes256.pdf", Some("user")),
    ] {
        let mut rt = started_with(path);
        if let Some(password) = opened_with {
            enter(&mut rt, password);
        }
        let may_sign = |rt: &Runtime<State>| rt.state.doc.as_ref().unwrap().may_sign.in_new_field.is_ok();
        assert!(!may_sign(&rt), "its permissions don't allow signing either");
        ask_to_unlock(&mut rt);
        let texts = overlay_texts(&rt, "password-dialog");
        assert_eq!(texts[0], "Owner password required");
        let question = format!("“{name}” doesn't allow printing. Enter its owner password to print it.");
        assert!(texts.contains(&question), "{texts:?}");

        enter(&mut rt, "owner");
        assert!(!asking(&rt), "{name}");
        assert!(may_sign(&rt), "its owner may sign it anywhere");
        assert_eq!(dialog_shown(&rt).0, name);
        choose(&mut rt, &[]);
        let printed = pdfcore::Document::open(Arc::new(job_sent(&rt).1)).expect("opens without a password");
        assert!(printed.allows_printing(), "decrypted");
        assert_eq!(printed.page_count(), 2);
    }
}

#[test]
fn the_toolbar_and_the_more_menu_ask_for_the_owner_password_too() {
    let mut rt = started_with(NO_PRINT);
    assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), false));
    assert_eq!(print_tooltip(&mut rt).as_deref(), Some(PRINT), "the usual tooltip");
    press(&mut rt, "print");
    settle(&mut rt);
    assert!(asking(&rt));

    let mut rt = started_with(NO_PRINT);
    resize(&mut rt, 480.0, WINDOW.1);
    press(&mut rt, "more");
    press(&mut rt, "more-print");
    settle(&mut rt);
    assert!(asking(&rt) && !rt.state.overlays.more_menu);
    enter(&mut rt, "owner");
    assert_eq!(dialog_shown(&rt).0, "viewer-test-encrypted-no-print.pdf");
}

#[test]
fn unlock_is_disabled_while_the_focused_secure_field_is_empty() {
    let mut rt = started_with(NO_PRINT);
    ask_to_unlock(&mut rt);
    assert_eq!(toolbar_button(&rt, "password-submit"), (Role::DefaultButton, "Unlock".into(), true));
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(!overlay_texts(&rt, "password-dialog").iter().any(|t| t.contains("Try again")), "not tried");
    type_key(&mut rt, "owner", Mods::default());
    assert_eq!(toolbar_button(&rt, "password-submit"), (Role::DefaultButton, "Unlock".into(), false));
    let (_, inside) = overlay(&rt, "password-dialog").unwrap();
    let field = inside.iter().find(|e| e.key.as_deref() == Some("password-field")).expect("the field");
    assert!(rt.element_is_secure(&field.path));
    press(&mut rt, "password-submit");
    settle(&mut rt);
    assert_eq!(dialog_shown(&rt).0, "viewer-test-encrypted-no-print.pdf");
}

#[test]
fn a_password_that_isnt_the_owner_password_empties_the_field_says_so_and_can_be_retried() {
    const MISS: &str = "That isn't the owner password. Try again.";
    let mut rt = started_with(PASSWORD);
    enter(&mut rt, "user");
    ask_to_unlock(&mut rt);
    assert!(!overlay_texts(&rt, "password-dialog").contains(&MISS.to_string()));
    for wrong in ["nope", "user"] {
        enter(&mut rt, wrong);
        assert!(asking(&rt) && rt.print_request().is_none(), "{wrong}");
        assert!(overlay_texts(&rt, "password-dialog").contains(&MISS.to_string()));
        assert_eq!(typed(&rt), "");
    }
    // Also with the Unlock button, which hands the focus back.
    type_key(&mut rt, "nope", Mods::default());
    press(&mut rt, "password-submit");
    let tree = rt.accessibility_tree();
    let (id, field) = tree.nodes.iter().find(|(_, n)| n.role() == Role::PasswordInput).expect("the field");
    assert_eq!(field.description(), Some(MISS));
    assert!(field.invalid().is_some());
    assert_eq!(tree.focus, *id);
    enter(&mut rt, "owner");
    assert_eq!(dialog_shown(&rt).0, "viewer-test-password.pdf");
}

/// No password lifts the permissions of a document whose owner password is empty.
#[test]
fn a_document_with_an_empty_owner_password_cant_be_unlocked() {
    let mut rt = started_with(EMPTY_OWNER);
    ask_to_unlock(&mut rt);
    enter(&mut rt, "owner");
    assert!(asking(&rt) && rt.print_request().is_none());
}

#[test]
fn unlocking_leaves_the_page_zoom_and_selection_and_printing_again_doesnt_ask() {
    let mut rt = started_with(PASSWORD);
    enter(&mut rt, "user");
    command(&mut rt, '+');
    key(&mut rt, Key::End);
    command(&mut rt, 'a');
    settle(&mut rt);
    let selected = copied(&mut rt);
    assert!(!selected.is_empty());
    let view = |rt: &Runtime<State>| {
        let opened_id = rt.state.doc.as_ref().unwrap().opened_id;
        (opened_id, rt.state.per_doc.page, rt.state.zoom, rt.presented("page1").expect("page 2 drawn").0)
    };
    let before = view(&rt);
    assert_eq!(rt.state.per_doc.page, 1);

    ask_to_unlock(&mut rt);
    enter(&mut rt, "owner");
    assert_eq!(view(&rt), before);
    assert_eq!(copied(&mut rt), selected);
    choose(&mut rt, &[("print-pages", "ranges"), ("page-ranges", "1")]);
    let printed = pdfcore::Document::open(Arc::new(job_sent(&rt).1)).expect("opens without a password");
    assert_eq!(printed.page_count(), 1);
    assert_eq!(rt.state.doc.as_ref().unwrap().bytes.to_vec(), fs::read(PASSWORD).unwrap(), "stays encrypted");
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);

    command(&mut rt, 'p');
    settle(&mut rt);
    assert!(!asking(&rt));
    assert_eq!(dialog_shown(&rt).0, "viewer-test-password.pdf");
    assert_eq!(page_text(&rt, 1), "The second page, turned sideways.");
}

#[test]
fn after_cancel_or_esc_or_opening_the_file_again_print_asks_again() {
    for esc in [false, true] {
        let mut rt = started_with(NO_PRINT);
        ask_to_unlock(&mut rt);
        type_key(&mut rt, "owner", Mods::default());
        if esc {
            key(&mut rt, Key::Escape);
            settle(&mut rt);
        } else {
            press(&mut rt, "password-cancel");
        }
        assert!(!asking(&rt) && rt.print_request().is_none(), "esc {esc}");
        assert_eq!(rt.state.page_count(), 2);

        ask_to_unlock(&mut rt);
        assert_eq!(typed(&rt), "", "what was typed is gone");
        enter(&mut rt, "owner");
        rt.resolve_print_dialog(PrintPrepared::Canceled).unwrap();
        settle(&mut rt);
        rt.drop_files(vec![NO_PRINT.into()], Some((500.0, 400.0)));
        settle(&mut rt);
        ask_to_unlock(&mut rt);
    }
}

/// An Open dialog answered late, with the focus on Cancel in the dialog it replaces.
#[test]
fn a_file_chosen_behind_the_dialog_asks_for_its_own_password_with_the_field_focused() {
    let mut rt = started_with(NO_PRINT);
    command(&mut rt, 'o');
    settle(&mut rt);
    ask_to_unlock(&mut rt);
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert!(!field_focused(&rt), "moved on");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(PASSWORD.into()) });
    assert_eq!(overlay_texts(&rt, "password-dialog")[0], "Password required");
    enter(&mut rt, "user");
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-password.pdf");
}
