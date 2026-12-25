//! App tests for editing a comment's text in its card (see `comments`): the field it opens with,
//! committing by Ctrl+Enter, by a press outside the field and before saving, printing, closing
//! and opening, Esc, the field's own undo, and the card on a read-only document.

use rune::{FileDialogKind, ScriptedFileDialog};

use super::comments::{card, card_text, click_comment, leave_card_text};
use super::edits::{redo_key, undo_key};
use super::marks::{comments_doc, ctrl_h, reopened, select_on};
use super::print::{choose, job_sent};
use super::save::{TempDir, answer_file_dialog, ctrl_s, ctrl_shift_s, simulate_close_request};
use super::*;
use crate::comments::CommentId;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Anna's note on page 1, the first comment there that reacts: two replies and a review state.
const ANNAS_NOTE: usize = 0;
/// Her note's text.
const ITS_TEXT: &str = "Please check this sentence.";
/// Zoë's note, at the page's left margin, out from under Anna's note's card.
const ZOES_NOTE: usize = 5;

/// The comment the open card is on, as the document's bytes now have it.
fn carded(rt: &Runtime<State>) -> pdfcore::Comment {
    comment(rt, rt.state.per_doc.card.expect("a card open"))
}

/// Comment `id`, as the document's bytes now have it.
fn comment(rt: &Runtime<State>, id: CommentId) -> pdfcore::Comment {
    reopened(rt).comments(id.page).into_iter().find(|c| c.order == id.order).expect("the comment")
}

/// Types `text` into what has focus.
fn type_text(rt: &mut Runtime<State>, text: &str) {
    type_key(rt, text, Mods::default());
}

/// Ctrl+Enter.
fn ctrl_enter(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    settle(rt);
}

/// Anna's note's card open, its text selected in the field, ready to be typed over.
fn editing_annas_note() -> Runtime<State> {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(rt.state.per_doc.card_text.focused, "the field has focus as the card opens");
    command(&mut rt, 'a');
    rt
}

#[test]
fn ctrl_enter_keeps_the_typing_with_its_line_breaks_as_the_comments_text_by_its_author_now() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Checked:");
    key(&mut rt, Key::Enter);
    type_text(&mut rt, "it reads well.");
    settle(&mut rt);
    assert!(!rt.state.can_undo(), "typing alone is no edit");
    ctrl_enter(&mut rt);
    let note = carded(&rt);
    assert_eq!(note.text.as_deref(), Some("Checked:\nit reads well."), "its line break kept");
    assert_eq!(note.author.as_deref(), Some("Anna"), "the author stays");
    let byline = shown_text(&rt, "card-byline");
    assert!(byline.starts_with("Anna · ") && !byline.ends_with("2026-11-16 14:03"), "dated now: {byline}");
    assert_eq!(note.replies.len(), 2, "its replies stay");
    // The card stays on it, the field still focused, holding the text.
    assert_eq!(card(&rt).map(|c| c.1).as_deref(), Some("Checked:\nit reads well."));
    assert!(rt.state.per_doc.card_text.focused);
    assert!(rt.state.can_undo() && rt.state.dirty(), "one edit");
}

#[test]
fn a_press_outside_the_field_commits_on_the_card_or_on_the_page() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Pressed on the card.");
    leave_card_text(&mut rt);
    assert_eq!(carded(&rt).text.as_deref(), Some("Pressed on the card."));
    assert!(card(&rt).is_some(), "the card stays open");

    click_on(&mut rt, "card-text");
    settle(&mut rt);
    command(&mut rt, 'a');
    type_text(&mut rt, "Pressed on the page.");
    let id = rt.state.per_doc.card.unwrap();
    let page = over_page(&rt, 0, 450.0, 400.0);
    click(&mut rt, page, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "the press closes the card");
    let note = comment(&rt, id);
    assert_eq!(note.text.as_deref(), Some("Pressed on the page."));

    // On another comment: its card opens, the first comment's text kept.
    click_comment(&mut rt, 0, ANNAS_NOTE);
    command(&mut rt, 'a');
    type_text(&mut rt, "Then on another comment.");
    click_comment(&mut rt, 0, ZOES_NOTE);
    let zoes = &rt.state.doc.as_ref().unwrap().pages[0].comments[ZOES_NOTE];
    assert_eq!(rt.state.per_doc.card.map(|c| c.order), Some(zoes.order));
    assert_eq!(Some(rt.state.per_doc.card_text.text.clone()), zoes.text, "the field has her note's text");
    let note = comment(&rt, id);
    assert_eq!(note.text.as_deref(), Some("Then on another comment."));
}

#[test]
fn esc_throws_the_typing_away_and_a_second_esc_closes_the_card() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "A slip.");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(card(&rt).map(|c| c.1).as_deref(), Some(ITS_TEXT), "the comment's text is back");
    assert!(!rt.state.can_undo(), "and the document as it was");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(card(&rt), None);
    assert!(!rt.state.can_undo());
}

#[test]
fn text_that_is_the_comments_already_is_no_edit() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, ITS_TEXT);
    ctrl_enter(&mut rt);
    type_text(&mut rt, "  ");
    ctrl_enter(&mut rt);
    leave_card_text(&mut rt);
    assert!(!rt.state.can_undo(), "nothing changed");
}

#[test]
fn clearing_the_text_leaves_a_comment_without_text_that_asks_for_one() {
    let mut rt = editing_annas_note();
    let before = rt.state.doc.as_ref().unwrap().pages[0].comments.len();
    key(&mut rt, Key::Backspace);
    ctrl_enter(&mut rt);
    let note = carded(&rt);
    assert_eq!((note.text, note.author.as_deref()), (None, Some("Anna")), "a note still, without text");
    assert_eq!(reopened(&rt).comments(0).len(), before, "not deleted");
    assert_eq!(card_text(&rt).as_deref(), Some(""));
    let field = rt.elements().into_iter().find(|e| e.label.as_deref() == Some("Comment text")).expect("the field");
    assert_eq!(field.role, "textbox");
    assert_eq!(rt.state.per_doc.card_text.text, "", "its placeholder shows: Add a comment…");
}

#[test]
fn ctrl_z_in_the_field_undoes_the_typing_and_outside_it_the_documents_edit() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "First try.");
    undo_key(&mut rt);
    assert_eq!(card(&rt).map(|c| c.1).as_deref(), Some(ITS_TEXT), "the typing undone in the field");
    assert!(!rt.state.can_undo(), "no document edit to undo, nor undone");
    redo_key(&mut rt);
    assert_eq!(card(&rt).map(|c| c.1).as_deref(), Some("First try."), "and redone there");
    undo_key(&mut rt);
    // Ctrl+Z with nothing left to undo in the field leaves the document alone too.
    rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    for _ in 0..3 {
        undo_key(&mut rt);
    }
    assert!(rt.state.can_undo(), "the rotation stays while the field has focus");
    // Committed, then undone from the document: the field takes the old text again.
    command(&mut rt, 'a');
    type_text(&mut rt, "Second try.");
    leave_card_text(&mut rt);
    assert_eq!(carded(&rt).text.as_deref(), Some("Second try."));
    undo_key(&mut rt);
    assert_eq!(carded(&rt).text.as_deref(), Some(ITS_TEXT));
    assert_eq!(card(&rt).map(|c| c.1).as_deref(), Some(ITS_TEXT), "the field follows");
}

#[test]
fn save_as_print_close_and_open_commit_the_typing_first() {
    // Ctrl+S: an unsaved change now, to save in place (after the first save's warning).
    let dir = TempDir::new("card-text");
    let mut rt = app_on(dir.copy_fixture(COMMENTS, "in-place.pdf").to_str().unwrap());
    click_comment(&mut rt, 0, ANNAS_NOTE);
    type_text(&mut rt, " Saved in place.");
    ctrl_s(&mut rt);
    assert!(
        matches!(rt.state.overlays.modal(), Some(crate::overlays::Modal::Save(_))) && rt.state.dirty(),
        "the typing to save"
    );
    assert_eq!(carded(&rt).text.as_deref(), Some("Please check this sentence. Saved in place."));

    // Save As: the file has the text typed.
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Saved as typed.");
    ctrl_shift_s(&mut rt);
    let saved = dir.path("saved.pdf");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(saved.clone()) });
    let bytes = std::sync::Arc::new(std::fs::read(&saved).unwrap());
    let note = &pdfcore::Document::open(bytes).unwrap().comments(0)[ANNAS_NOTE];
    assert_eq!(note.text.as_deref(), Some("Saved as typed."));

    // Print: what prints is what the card shows.
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Printed as typed.");
    command(&mut rt, 'p');
    settle(&mut rt);
    choose(&mut rt, &[]);
    let printed = pdfcore::Document::open(std::sync::Arc::new(job_sent(&rt).1)).unwrap();
    assert_eq!(printed.comments(0)[ANNAS_NOTE].text.as_deref(), Some("Printed as typed."));

    // Closing the window and opening another file ask about the typing as an unsaved change.
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Closed as typed.");
    assert!(!simulate_close_request(&mut rt), "the unsaved change keeps the window open");
    assert_eq!(carded(&rt).text.as_deref(), Some("Closed as typed."));

    let mut rt = editing_annas_note();
    type_text(&mut rt, "Opened over.");
    rt.update(|s, tx| s.request_open_path(SAMPLE.into(), tx));
    settle(&mut rt);
    assert!(
        matches!(rt.state.overlays.modal(), Some(crate::overlays::Modal::Save(_))),
        "Save / Discard / Cancel first"
    );
    assert_eq!(carded(&rt).text.as_deref(), Some("Opened over."));
}

#[test]
fn a_new_marks_card_takes_its_text_with_a_click_and_typing() {
    let mut rt = comments_doc();
    select_on(&mut rt, 1, "Plain words");
    ctrl_h(&mut rt);
    click_comment(&mut rt, 1, 1);
    assert_eq!(card_text(&rt).as_deref(), Some(""), "an empty field");
    type_text(&mut rt, "Why I marked it.");
    ctrl_enter(&mut rt);
    let mark = carded(&rt);
    assert_eq!((mark.kind, mark.text.as_deref()), (pdfcore::CommentKind::Highlight, Some("Why I marked it.")));
}

#[test]
fn the_replies_stay_text_to_select_beside_the_field_named_comment_text() {
    let rt = editing_annas_note();
    let elements = rt.elements();
    let role = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.role);
    assert_eq!(role("card-text"), Some("textbox"));
    assert_eq!(role("card-reply-0-text"), Some("text"));
    assert_eq!(role("card-reply-1-text"), Some("text"));
    let named: Vec<&str> = elements.iter().filter_map(|e| e.label.as_deref()).collect();
    assert!(named.contains(&"Comment text"), "{named:?}");
}

#[test]
fn on_a_read_only_document_the_card_is_as_before() {
    for restrictions in [
        pdfcore::EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false },
        pdfcore::EditRestrictions::CertifiedDocMdp { p: 1 },
    ] {
        let mut rt = app_on(COMMENTS);
        rt.state.doc.as_mut().unwrap().restrictions = restrictions;
        click_comment(&mut rt, 0, ANNAS_NOTE);
        assert!(!rt.state.per_doc.card_text.focused, "{restrictions:?}");
        let elements = rt.elements();
        let text = elements.iter().find(|e| e.key.as_deref() == Some("card-text")).expect("its text");
        assert_eq!((text.role, text.text.as_deref()), ("text", Some(ITS_TEXT)), "{restrictions:?}");
        assert!(!elements.iter().any(|e| e.label.as_deref() == Some("Comment text")), "no field");
    }
    // Certified to allow comments, it takes them.
    let mut rt = app_on(COMMENTS);
    rt.state.doc.as_mut().unwrap().restrictions = pdfcore::EditRestrictions::CertifiedDocMdp { p: 3 };
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(rt.state.per_doc.card_text.focused);
}

#[test]
fn a_page_turn_without_a_press_commits_the_typing_as_it_closes_the_card() {
    let mut rt = app_on(COMMENTS);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    command(&mut rt, 'a');
    type_text(&mut rt, "Kept on the turn.");
    let id = rt.state.per_doc.card.unwrap();
    // As the wheel turns it: the field keeps its focus until the card goes.
    rt.update(|s, tx| s.turn_page(1, crate::navigation::Landing::Top, tx));
    settle(&mut rt);
    assert_eq!(card(&rt), None, "the turn closes the card");
    let note = comment(&rt, id);
    assert_eq!(note.text.as_deref(), Some("Kept on the turn."));
}

#[test]
fn esc_throws_the_typing_away_first_while_the_card_is_out_of_view_too() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Scrolled away.");
    rt.update(|s, tx| s.go_to_page(3, tx));
    settle(&mut rt);
    assert!(rt.presented("card").is_none(), "out of view, still open");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(
        (rt.state.per_doc.card.is_some(), rt.state.per_doc.card_text.text.as_str()),
        (true, ITS_TEXT),
        "reverted"
    );
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, None, "then closed");
    assert!(!rt.state.can_undo());
}

#[test]
fn the_close_button_keeps_the_typing() {
    let mut rt = editing_annas_note();
    type_text(&mut rt, "Closed by its button.");
    let id = rt.state.per_doc.card.unwrap();
    // As assistive tech presses it, without the pointer that would take focus from the field.
    assert!(rt.accessibility_action("card-close", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, None);
    assert_eq!(comment(&rt, id).text.as_deref(), Some("Closed by its button."));
}
