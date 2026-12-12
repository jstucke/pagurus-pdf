//! App tests for the comment list's keys, its rows' menu and Delete (see the glossary: Comment
//! list): the list is one focus stop, which a click on a row gives the keys; Up, Down, Home and
//! End choose as a click does; Delete or Backspace deletes the selected comment and selects the
//! next row without a jump; Esc closes the card, then goes back to the document; a right-click on
//! a row opens its comment's menu at the pointer.

use pdfcore::EditRestrictions;
use rune::accesskit::Role;

use super::choosing_comments::{choose, entirely_in_view, named, page_2_highlight, row_named, selected};
use super::comment_list::{COMMENTS, open_comments};
use super::comments::{card, click_comment};
use super::edits::undo_key;
use super::mark_control::right_click;
use super::marks::reopened;
use super::read_only::menu_entries;
use super::*;
use crate::comment_list::{LIST, row_key};
use crate::comments::CommentId;
use crate::marks::Swatch;

/// Does the list have the keys?
fn list_has_keys(rt: &Runtime<State>) -> bool {
    rt.elements().into_iter().any(|e| e.key.as_deref() == Some(LIST) && e.focused)
}

/// The name of the row the list tells assistive technology is the one it's on.
fn active_row(rt: &Runtime<State>) -> Option<String> {
    let tree = rt.accessibility_tree();
    let node = |id| tree.nodes.iter().find(|(i, _)| *i == id).map(|(_, n)| n);
    let list = tree.nodes.iter().find(|(_, n)| n.role() == Role::ListBox && n.label() == Some("Comments"))?;
    node(list.1.active_descendant()?)?.label().map(str::to_string)
}

/// The key of the element with the keys.
fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

/// The open menu's entries' labels.
fn labels(rt: &Runtime<State>) -> Vec<String> {
    menu_entries(rt).into_iter().map(|(label, _, _)| label).collect()
}

/// How many comments (their replies in them) page `page` of the document as it would be saved
/// has.
fn comments_on(rt: &Runtime<State>, page: usize) -> usize {
    reopened(rt).comments(page).len()
}

/// Chooses comment `name` on page `page` from its row.
fn choose_named(rt: &mut Runtime<State>, page: usize, name: &str) {
    let id = named(rt, page, name);
    choose(rt, id);
}

/// Right-clicks comment `id`'s row, scrolled into view in the list first; where it clicked.
fn right_click_row(rt: &mut Runtime<State>, id: CommentId) -> (f32, f32) {
    rt.update(|_, tx| tx.scroll_into_view_in(LIST, row_key(id)));
    settle(rt);
    let [x, y, w, h] = rt.presented(&row_key(id)).expect("the row shows").0;
    let at = (x + w / 2.0, y + h / 2.0);
    right_click(rt, at);
    at
}

/// Makes the open document one whose comments can't change.
fn read_only(rt: &mut Runtime<State>) {
    rt.state.doc.as_mut().unwrap().restrictions =
        EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false };
}

#[test]
fn a_click_on_a_row_gives_the_list_the_keys_and_leaves_the_cards_field_alone() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let note = named(&rt, 0, "Note by Anna");
    choose(&mut rt, note);
    assert_eq!(rt.state.card, Some(note), "its card opens");
    assert!(list_has_keys(&rt), "the list has the keys: {:?}", focused(&rt));
    assert!(!rt.state.card_text.focused, "not the card's field");
    // From a card opened on the page, its field focused, to a row pressed by assistive
    // technology (which moves no focus itself).
    press_key(&mut rt, Key::Escape);
    click_comment(&mut rt, 0, 0);
    assert!(rt.state.card_text.focused, "{:?}", rt.state.card);
    rt.update(|s, tx| s.choose_comment(note, tx));
    settle(&mut rt);
    assert!(list_has_keys(&rt), "{:?}", focused(&rt));
}

#[test]
fn up_and_down_choose_the_previous_or_next_comment_home_and_end_the_first_and_last() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let start = rt.state.scroll.get();
    choose_named(&mut rt, 0, "Note by Anna");
    press_key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), row_named("Highlight by Ben", 1));
    assert_eq!(active_row(&rt).as_deref(), Some("Highlight by Ben"), "the row assistive technology follows");
    assert_eq!(rt.state.card, Some(named(&rt, 0, "Highlight by Ben")), "its card opens");
    assert!(list_has_keys(&rt), "the list keeps the keys");
    press_key(&mut rt, Key::Up);
    assert_eq!(selected(&rt), row_named("Note by Anna", 1));
    press_key(&mut rt, Key::Up);
    assert_eq!(selected(&rt), row_named("Note by Anna", 1), "stops at the start");
    press_key(&mut rt, Key::End);
    let highlight = page_2_highlight(&rt);
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2));
    assert_eq!(rt.state.card, Some(highlight));
    assert!(entirely_in_view(&rt, highlight), "the view jumped to it");
    assert!(card(&rt).is_some(), "the card shows");
    press_key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2), "stops at the end");
    press_key(&mut rt, Key::Up);
    assert_eq!(selected(&rt), row_named("Line by Ben", 1));
    press_key(&mut rt, Key::Home);
    assert_eq!(selected(&rt), row_named("Note by Anna", 1));
    assert!(entirely_in_view(&rt, named(&rt, 0, "Note by Anna")));
    // Esc closes the card; the window's keys still reach the document from the list.
    press_key(&mut rt, Key::Escape);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start, "the run was one place in the history");
}

#[test]
fn from_nothing_selected_down_or_up_chooses_the_first_comment() {
    for k in [Key::Down, Key::Up] {
        let mut rt = app_on(COMMENTS);
        open_comments(&mut rt);
        rt.update(|_, tx| tx.focus(LIST, false));
        press_key(&mut rt, k.clone());
        assert_eq!(selected(&rt), row_named("Note by Anna", 1), "{k:?}");
        assert_eq!(rt.state.card, Some(named(&rt, 0, "Note by Anna")), "{k:?}");
    }
}

#[test]
fn the_list_is_one_focus_stop() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    choose_named(&mut rt, 0, "Note by Anna");
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Tab);
    let next = focused(&rt);
    assert!(next.as_deref().is_some_and(|k| !k.starts_with("comment-row") && k != LIST), "Tab left the list: {next:?}");
    rt.key(KeyEvent { key: Key::Tab, mods: Mods { shift: true, ..Mods::default() } });
    settle(&mut rt);
    assert!(list_has_keys(&rt), "Shift+Tab came back to it: {:?}", focused(&rt));
}

#[test]
fn esc_closes_the_card_then_goes_back_to_the_document() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    choose_named(&mut rt, 0, "Note by Anna");
    press_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.card, None, "the card closes");
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Escape);
    assert_eq!(focused(&rt), None, "Esc goes back to the document");
    assert_eq!(selected(&rt), row_named("Note by Anna", 1), "still selected");
}

#[test]
fn a_held_esc_closes_the_card_and_stays_in_the_list() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    choose_named(&mut rt, 0, "Note by Anna");
    key(&mut rt, Key::Escape);
    for _ in 0..5 {
        rt.repeat_key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert_eq!(rt.state.card, None, "the card closes");
    assert!(list_has_keys(&rt), "the repeats don't leave the list: {:?}", focused(&rt));
}

#[test]
fn deleting_every_comment_leaves_the_empty_tab_and_the_keys_with_the_document() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    choose_named(&mut rt, 0, "Note by Anna");
    let n = rt.state.comment_list.rows().len();
    for _ in 0..n {
        press_key(&mut rt, Key::Delete);
    }
    assert!(rt.state.comment_list.rows().is_empty());
    assert!(overlay(&rt, "comments-empty").is_some(), "the tab says there are none");
    assert_eq!(focused(&rt), None, "the document has the keys, not the tab switcher");
}

#[test]
fn a_right_click_on_a_row_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    click_comment(&mut rt, 0, 0);
    assert!(rt.state.card_text.focused);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    assert!(!rt.state.card_shows(), "the card's comment is out of view");
    let highlight = page_2_highlight(&rt);
    right_click_row(&mut rt, highlight);
    press_key(&mut rt, Key::Escape);
    assert!(labels(&rt).is_empty(), "the menu closed");
    assert!(!rt.state.card_text.focused, "the card's field doesn't take the keys back");
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert!(list_has_keys(&rt), "the list keeps them as the card shows again: {:?}", focused(&rt));
}

#[test]
fn delete_deletes_the_selected_comment_with_its_replies_and_selects_the_next_without_a_jump() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let n = comments_on(&rt, 0);
    choose_named(&mut rt, 0, "Note by Anna");
    let at = rt.state.scroll.get();
    press_key(&mut rt, Key::Delete);
    assert_eq!(comments_on(&rt, 0), n - 1, "the note went (with its replies, as the card's Delete takes them)");
    assert_eq!(selected(&rt), row_named("Highlight by Ben", 1), "the next row");
    assert_eq!(rt.state.card, None, "no card opens");
    assert_eq!(rt.state.scroll.get(), at, "no jump");
    assert!(list_has_keys(&rt));
    undo_key(&mut rt);
    assert_eq!(comments_on(&rt, 0), n, "undo brings them back");
    assert_eq!(selected(&rt), row_named("Highlight by Ben", 1), "the selection stays");
    // Backspace too, as in the Files list.
    press_key(&mut rt, Key::Backspace);
    assert_eq!(comments_on(&rt, 0), n - 1);
    assert_eq!(selected(&rt), row_named("Underline by Anna", 1));
}

#[test]
fn a_delete_of_the_last_row_selects_the_one_before_without_a_jump() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    choose(&mut rt, highlight);
    let at = rt.state.scroll.get();
    press_key(&mut rt, Key::Delete);
    assert_eq!(comments_on(&rt, 1), 0);
    assert_eq!(selected(&rt), row_named("Line by Ben", 1), "the row before");
    assert_eq!(rt.state.card, None);
    assert_eq!(rt.state.scroll.get(), at, "no jump to page 1");
}

#[test]
fn delete_does_nothing_where_comments_cant_change() {
    let mut rt = app_on(COMMENTS);
    read_only(&mut rt);
    open_comments(&mut rt);
    let n = comments_on(&rt, 0);
    choose_named(&mut rt, 0, "Note by Anna");
    press_key(&mut rt, Key::Delete);
    assert_eq!(comments_on(&rt, 0), n);
    assert_eq!(selected(&rt), row_named("Note by Anna", 1));
}

#[test]
fn a_right_click_on_a_row_opens_its_comments_menu_at_the_pointer_without_a_jump() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let at = rt.state.scroll.get();
    let underline = named(&rt, 0, "Underline by Anna");
    let (x, y) = right_click_row(&mut rt, underline);
    assert_eq!(labels(&rt), ["Edit comment", "Yellow", "Green", "Blue", "Pink", "Red", "Delete"]);
    let [mx, my, _, mh] = rt.presented("commentrowmenu-menu").expect("the menu shows").0;
    assert!((mx - x).abs() < 16.0, "at the pointer: {mx} for {x}");
    assert!((my - y).abs() < 16.0 || (my + mh - y).abs() < 16.0, "at the pointer: {my}+{mh} for {y}");
    // Read from the state: assistive technology hears only the menu while it's open.
    assert_eq!(rt.state.comment_list.selected(), Some(underline), "its row is selected");
    assert_eq!(rt.state.card, None, "no card yet");
    assert_eq!(rt.state.scroll.get(), at, "no jump");
    click_on(&mut rt, "commentrowmenu-swatch-blue");
    settle(&mut rt);
    let order = underline.order;
    let recolored = reopened(&rt).comments(0).into_iter().find(|c| c.order == order).unwrap();
    assert_eq!(recolored.color, Some(Swatch::Blue.color()));
    assert!(labels(&rt).is_empty(), "the menu closed");
    assert!(list_has_keys(&rt), "the keys are back in the list: {:?}", focused(&rt));
}

#[test]
fn the_rows_menu_deletes_selecting_the_next_row_and_edit_comment_jumps_to_it_and_opens_the_card() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let n = comments_on(&rt, 0);
    let id = named(&rt, 0, "Note by Anna");
    right_click_row(&mut rt, id);
    assert_eq!(labels(&rt), ["Edit comment", "Delete (and 2 replies)"]);
    let at = rt.state.scroll.get();
    click_on(&mut rt, "commentrowmenu-delete");
    settle(&mut rt);
    assert_eq!(comments_on(&rt, 0), n - 1);
    assert_eq!(selected(&rt), row_named("Highlight by Ben", 1), "the next row");
    assert_eq!(rt.state.card, None);
    assert_eq!(rt.state.scroll.get(), at, "no jump");
    assert!(list_has_keys(&rt), "the keys are back in the list: {:?}", focused(&rt));
    let highlight = page_2_highlight(&rt);
    right_click_row(&mut rt, highlight);
    click_on(&mut rt, "commentrowmenu-edit");
    settle(&mut rt);
    assert_eq!(rt.state.card, Some(highlight), "its card opens");
    assert!(entirely_in_view(&rt, highlight), "after a jump to it");
    assert!(card(&rt).is_some(), "the card shows");
    assert!(rt.state.card_text.focused && !list_has_keys(&rt), "ready for typing: {:?}", focused(&rt));
}

#[test]
fn on_a_read_only_document_the_rows_menu_only_opens_the_comment() {
    let mut rt = app_on(COMMENTS);
    read_only(&mut rt);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    right_click_row(&mut rt, highlight);
    assert_eq!(labels(&rt), ["Open comment"]);
    click_on(&mut rt, "commentrowmenu-edit");
    settle(&mut rt);
    assert_eq!(rt.state.card, Some(highlight));
    assert!(entirely_in_view(&rt, highlight));
    assert!(card(&rt).is_some(), "the card shows");
    assert!(list_has_keys(&rt), "no field to type in: the list keeps the keys: {:?}", focused(&rt));
}

#[test]
fn the_rows_menu_and_delete_work_on_a_page_not_read_yet() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    // Page 2's text (and with it its comments) not read yet, nor read while the test looks.
    rt.update(|s, _| {
        s.workers = None;
        let page = &mut s.doc.as_mut().unwrap().pages[1];
        page.text = None;
        page.comments.clear();
    });
    right_click_row(&mut rt, highlight);
    assert_eq!(labels(&rt), ["Edit comment", "Yellow", "Green", "Blue", "Pink", "Red", "Delete"]);
    press_key(&mut rt, Key::Escape);
    assert!(labels(&rt).is_empty());
    let unread = |rt: &mut Runtime<State>| rt.update(|s, _| s.doc.as_mut().unwrap().pages[1].comments.clear());
    unread(&mut rt);
    right_click_row(&mut rt, highlight);
    click_on(&mut rt, "commentrowmenu-swatch-blue");
    settle(&mut rt);
    assert_eq!(reopened(&rt).comments(1)[0].color, Some(Swatch::Blue.color()), "recolored");
    unread(&mut rt);
    right_click_row(&mut rt, highlight);
    click_on(&mut rt, "commentrowmenu-edit");
    settle(&mut rt);
    assert_eq!(card(&rt).map(|(_, text)| text).as_deref(), Some("Sideways, and still here."), "its card");
    press_key(&mut rt, Key::Escape);
    unread(&mut rt);
    rt.update(|_, tx| tx.focus(LIST, false));
    press_key(&mut rt, Key::Delete);
    assert_eq!(comments_on(&rt, 1), 0, "deleted");
    assert_eq!(selected(&rt), row_named("Line by Ben", 1));
}

#[test]
fn the_rows_menu_goes_with_the_sidebar() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let id = named(&rt, 0, "Note by Anna");
    right_click_row(&mut rt, id);
    assert!(!labels(&rt).is_empty());
    rt.update(|s, tx| {
        s.toggle_sidebar(tx);
        s.toggle_sidebar(tx);
    });
    settle(&mut rt);
    assert!(labels(&rt).is_empty(), "the menu doesn't come back");
    assert_eq!(rt.state.overlays.comment_menu, None);
}
