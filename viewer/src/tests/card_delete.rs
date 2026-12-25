//! App tests for deleting a comment (see `comments`): the card's Delete button, its label and
//! name, the card closing, undo and redo, the open card staying on its comment as a delete
//! before it moves it, and the comment's right-click menu (Edit comment, a text mark's colors,
//! Delete; Open comment alone on a read-only document), which the selection's menu wins over.

use super::comments::{card, click_comment, over_comment};
use super::edits::{press, redo_key, undo_key};
use super::mark_control::right_click;
use super::marks::reopened;
use super::read_only::menu_entries;
use super::*;
use crate::marks::Swatch;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Page 1's comments that react, by their index among them (see `comments`).
const ANNAS_NOTE: usize = 0;
/// Anna's underline, in a green off the palette.
const UNDERLINE: usize = 2;
/// Ben's strike-out, after the note.
const STRIKE_OUT: usize = 3;
/// The highlight heading a group with a note.
const GROUPED_HIGHLIGHT: usize = 11;

/// The texts of page 1's comments, as the document's bytes now have them.
fn texts(rt: &Runtime<State>) -> Vec<Option<String>> {
    reopened(rt).comments(0).into_iter().map(|c| c.text).collect()
}

/// The text the card's Delete button shows, and its name.
fn delete_button(rt: &Runtime<State>) -> (String, String) {
    let elements = rt.elements();
    let e = elements.iter().find(|e| e.key.as_deref() == Some("card-delete")).expect("the Delete button");
    let shown = elements.iter().filter(|t| t.path.starts_with(&e.path)).find_map(|t| t.text.clone());
    (shown.expect("its text"), e.label.clone().unwrap_or_default())
}

#[test]
fn the_delete_button_names_what_it_deletes() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert_eq!(
        delete_button(&rt),
        ("Delete (and 2 replies)".to_string(), "Delete Note by Anna and its 2 replies".to_string())
    );
    // Closed first: the note's card, on its left, covers the strike-out.
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    click_comment(&mut rt, 0, STRIKE_OUT);
    assert_eq!(delete_button(&rt), ("Delete".to_string(), "Delete Strike-out by Ben".to_string()));
    // At the bottom of the card, under its text.
    let at = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    let ([_, ty, _, th], [_, dy, ..]) = (at("card-text"), at("card-delete"));
    assert!(dy >= ty + th, "under the text");
}

#[test]
fn delete_takes_the_comment_and_its_replies_away_closes_the_card_and_undoes() {
    let mut rt = app_on(COMMENTS);
    let before = texts(&rt);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    press(&mut rt, "card-delete");
    assert_eq!((rt.state.per_doc.card, rt.presented("card")), (None, None), "the card closes");
    assert_eq!(texts(&rt), before[1..], "the note is gone");
    assert!(rt.state.dirty());
    undo_key(&mut rt);
    assert_eq!(texts(&rt), before, "back, with its replies");
    assert_eq!(reopened(&rt).comments(0)[0].replies.len(), 2);
    redo_key(&mut rt);
    assert_eq!(texts(&rt), before[1..]);
}

#[test]
fn a_card_opened_on_the_comment_an_undo_brought_back_closes_as_the_redo_takes_it_away() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    press(&mut rt, "card-delete");
    undo_key(&mut rt);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(rt.presented("card").is_some(), "its card again");
    super::comments::leave_card_text(&mut rt);
    redo_key(&mut rt);
    assert_eq!((rt.state.per_doc.card, rt.presented("card")), (None, None));
}

#[test]
fn deleting_a_group_head_takes_the_group() {
    let mut rt = app_on(COMMENTS);
    let n = texts(&rt).len();
    click_comment(&mut rt, 0, GROUPED_HIGHLIGHT);
    assert_eq!(delete_button(&rt).0, "Delete");
    press(&mut rt, "card-delete");
    assert_eq!(texts(&rt).len(), n - 1);
    assert!(!texts(&rt).contains(&Some("The highlight and the note are one comment.".into())));
}

/// Right-clicks page 1's comment `k`, opening its menu.
fn right_click_comment(rt: &mut Runtime<State>, k: usize) {
    let at = over_comment(rt, 0, k, 0);
    right_click(rt, at);
}

/// The open menu's entries' labels.
fn labels(rt: &Runtime<State>) -> Vec<String> {
    menu_entries(rt).into_iter().map(|(label, _, _)| label).collect()
}

#[test]
fn the_card_stays_on_a_later_comment_as_a_delete_before_it_and_its_undo_move_it() {
    let mut rt = app_on(COMMENTS);
    let n = texts(&rt).len();
    click_comment(&mut rt, 0, STRIKE_OUT);
    let open = card(&rt).expect("the strike-out's card");
    super::comments::leave_card_text(&mut rt);
    right_click_comment(&mut rt, ANNAS_NOTE);
    click_on(&mut rt, "commentmenu-delete");
    settle(&mut rt);
    assert_eq!(texts(&rt).len(), n - 1, "the note went");
    assert_eq!(card(&rt), Some(open.clone()), "still on the strike-out");
    undo_key(&mut rt);
    assert_eq!(card(&rt), Some(open.clone()), "the undo brought the note back before it");
    redo_key(&mut rt);
    assert_eq!(card(&rt), Some(open));
}

#[test]
fn a_right_click_on_a_comment_offers_edit_its_colors_if_a_mark_and_delete() {
    let mut rt = app_on(COMMENTS);
    right_click_comment(&mut rt, ANNAS_NOTE);
    assert_eq!(labels(&rt), ["Edit comment", "Delete (and 2 replies)"]);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    right_click_comment(&mut rt, UNDERLINE);
    assert_eq!(labels(&rt), ["Edit comment", "Yellow", "Green", "Blue", "Pink", "Red", "Delete"]);
    click_on(&mut rt, "commentmenu-swatch-blue");
    settle(&mut rt);
    let order = rt.state.doc.as_ref().unwrap().pages[0].comments[UNDERLINE].order;
    let underline = reopened(&rt).comments(0).into_iter().find(|c| c.order == order).unwrap();
    assert_eq!(underline.color, Some(Swatch::Blue.color()));
    assert!(labels(&rt).is_empty(), "the menu closed");
    // Edit comment opens its card.
    right_click_comment(&mut rt, UNDERLINE);
    click_on(&mut rt, "commentmenu-edit");
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card.map(|c| c.order), Some(order));
    assert!(rt.presented("card").is_some());
}

#[test]
fn on_a_read_only_document_the_menu_only_opens_the_comment_and_the_card_has_no_delete() {
    let mut rt = app_on(COMMENTS);
    rt.state.doc.as_mut().unwrap().restrictions =
        pdfcore::EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false };
    right_click_comment(&mut rt, UNDERLINE);
    assert_eq!(labels(&rt), ["Open comment"]);
    click_on(&mut rt, "commentmenu-edit");
    settle(&mut rt);
    assert!(rt.presented("card").is_some(), "its card");
    assert!(rt.presented("card-delete").is_none(), "without Delete");
}

#[test]
fn inside_the_selection_a_right_click_on_a_comment_opens_the_mark_menu() {
    let mut rt = app_on(COMMENTS);
    command(&mut rt, 'a');
    settle(&mut rt);
    right_click_comment(&mut rt, UNDERLINE);
    let labels = labels(&rt);
    assert!(
        labels.contains(&"Highlight (Ctrl+H)".to_string()) || labels.contains(&"Highlight".to_string()),
        "{labels:?}"
    );
    assert!(!labels.contains(&"Edit comment".to_string()), "{labels:?}");
}

#[test]
fn a_comments_menu_whose_comment_an_edit_moved_closes_and_the_keys_work_again() {
    let mut rt = app_on(COMMENTS);
    right_click_comment(&mut rt, UNDERLINE);
    assert!(!labels(&rt).is_empty(), "open");
    // As a mark that waited for text lands, or a drop inserts pages, while the menu is open.
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert!(labels(&rt).is_empty(), "closed");
    assert_eq!(rt.state.overlays.comment_menu, None);
    undo_key(&mut rt);
    assert!(!rt.state.can_undo(), "Ctrl+Z reached the document");
    right_click_comment(&mut rt, UNDERLINE);
    rt.update(|s, tx| {
        s.edit(pdfcore::Edit::DeleteComment { page: 0, order: 0 }, tx);
    });
    settle(&mut rt);
    assert_eq!(rt.state.overlays.comment_menu, None, "a delete moves the places after it");
}

#[test]
fn a_right_click_on_another_comment_commits_the_cards_typing_and_opens_its_menu() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    command(&mut rt, 'a');
    type_key(&mut rt, "Typed, then right-clicked away.", Mods::default());
    // Zoë's note, at the left margin, out from under the card.
    right_click_comment(&mut rt, 5);
    assert_eq!(labels(&rt), ["Edit comment", "Delete"]);
    assert_eq!(reopened(&rt).comments(0)[0].text.as_deref(), Some("Typed, then right-clicked away."));
}
