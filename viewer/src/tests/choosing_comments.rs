//! App tests for choosing a comment in the comment list (see the glossary): a click on a row
//! selects it, jumps to its comment (or not, where it's in view already) and opens its card; a
//! run of such jumps is one place in the history; in Single page it turns the page. While the
//! Comments tab shows, a card opened on the page selects its row, as switching to the tab does;
//! the selected comment stays selected after the card closes and follows edits.

use pdfcore::Point;
use rune::accesskit::Role;

use super::comment_list::{COMMENTS, open_comments};
use super::comments::{card, click_comment, leave_card_text};
use super::edits::{press, redo_key, undo_key};
use super::marks::{ctrl_h, select_on};
use super::*;
use crate::comment_list::{LIST, row_key};
use crate::comments::CommentId;
use crate::position::Position;
use crate::view_mode::ViewMode;

/// The comment named `name` in the list (the first of that name on page `page`).
pub(super) fn named(rt: &Runtime<State>, page: usize, name: &str) -> CommentId {
    let rows = rt.state.per_doc.comment_list.rows();
    rows.iter()
        .find(|r| r.id.page == page && r.texts.name == name)
        .unwrap_or_else(|| panic!("a row {name} on page {}", page + 1))
        .id
}

/// Page 2's only comment, a highlight by Anna, out of view as the document opens.
pub(super) fn page_2_highlight(rt: &Runtime<State>) -> CommentId {
    named(rt, 1, "Highlight by Anna")
}

/// The bounds of comment `id`'s area, in page points, as the list has it.
fn bounds(rt: &Runtime<State>, id: CommentId) -> pdfcore::Rect {
    crate::comment_list::bounds(&rt.state.per_doc.comment_list.row(id).expect("a row").comment).expect("an area")
}

/// Where comment `id`'s area shows in the viewport: its top-left and bottom-right corners.
fn in_viewport(rt: &Runtime<State>, id: CommentId) -> ([f32; 2], [f32; 2]) {
    let b = bounds(rt, id);
    let at = |x, y| rt.state.viewport_point(Position { page: id.page, point: Point::new(x, y) }).unwrap();
    (at(b.x0, b.y0), at(b.x1, b.y1))
}

/// Is comment `id`'s area entirely in the viewport?
pub(super) fn entirely_in_view(rt: &Runtime<State>, id: CommentId) -> bool {
    let ([x0, y0], [x1, y1]) = in_viewport(rt, id);
    let [w, h] = rt.state.viewport;
    x0 >= 0.0 && y0 >= 0.0 && x1 <= w && y1 <= h
}

/// Clicks comment `id`'s row, scrolled into view in the list first.
pub(super) fn choose(rt: &mut Runtime<State>, id: CommentId) {
    rt.update(|_, tx| tx.scroll_into_view_in(LIST, row_key(id)));
    settle(rt);
    click_on(rt, &row_key(id));
    settle(rt);
}

/// The selected row, as assistive technology reads it: its name and its page.
pub(super) fn selected(rt: &Runtime<State>) -> Option<(String, String)> {
    let tree = rt.accessibility_tree();
    let n =
        tree.nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::ListBoxOption && n.is_selected() == Some(true))?;
    let page = n.description().unwrap_or_default().lines().next().unwrap_or_default().to_string();
    Some((n.label().unwrap_or_default().to_string(), page))
}

/// The row of comment `name` on page `page` (counted from 1), for comparing with [`selected`].
pub(super) fn row_named(name: &str, page: usize) -> Option<(String, String)> {
    Some((name.to_string(), format!("Page {page}")))
}

/// Esc, which closes the card, then Back.
fn back(rt: &mut Runtime<State>) {
    press_key(rt, Key::Escape);
    assert_eq!(rt.state.per_doc.card, None);
    alt(rt, Key::Left);
}

/// Is comment `id`'s row drawn entirely inside the list's viewport?
pub(super) fn row_in_view(rt: &Runtime<State>, id: CommentId) -> bool {
    let (Some((row, _)), Some((list, _))) = (rt.presented(&row_key(id)), rt.presented(crate::comment_list::SCROLL))
    else {
        return false;
    };
    row[1] >= list[1] - 0.5 && row[1] + row[3] <= list[1] + list[3] + 0.5
}

#[test]
fn a_click_on_a_row_in_view_selects_it_and_opens_its_card_without_moving_the_view() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    assert_eq!(selected(&rt), None, "nothing selected to start with");
    let note = named(&rt, 0, "Note by Anna");
    assert!(entirely_in_view(&rt, note));
    let before = rt.state.scroll.get();
    choose(&mut rt, note);
    assert_eq!(rt.state.per_doc.card, Some(note), "its card opens");
    assert!(card(&rt).is_some_and(|(_, text)| text == "Please check this sentence."), "{:?}", card(&rt));
    assert_eq!(selected(&rt), row_named("Note by Anna", 1));
    assert_eq!(rt.state.scroll.get(), before, "the view stays put");
    assert!(!rt.state.per_doc.history.can_go_back(), "no place in the history");
}

#[test]
fn a_click_on_a_row_out_of_view_brings_its_comment_near_the_top_and_back_returns() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let before = rt.state.scroll.get();
    let highlight = page_2_highlight(&rt);
    assert!(!entirely_in_view(&rt, highlight));
    choose(&mut rt, highlight);
    assert_eq!(rt.state.per_doc.card, Some(highlight));
    assert!(card(&rt).is_some(), "the card shows");
    let ([_, top], _) = in_viewport(&rt, highlight);
    assert!((1.0..=40.0).contains(&top), "near the top, with a small margin: {top}");
    assert!(entirely_in_view(&rt, highlight));
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2));
    back(&mut rt);
    assert_eq!(rt.state.scroll.get(), before, "Back goes to where the view was");
}

#[test]
fn a_run_of_jumps_from_the_list_is_one_place_in_the_history() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let start = rt.state.scroll.get();
    let highlight = page_2_highlight(&rt);
    let note = named(&rt, 0, "Note by Anna");
    let line = named(&rt, 0, "Line by Ben");
    choose(&mut rt, highlight);
    choose(&mut rt, note);
    assert!(entirely_in_view(&rt, note));
    choose(&mut rt, line);
    choose(&mut rt, highlight);
    back(&mut rt);
    assert_eq!(rt.state.scroll.get(), start, "one Back undoes the whole run");
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn a_comment_out_of_view_sideways_comes_into_view_sideways() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    rt.update(|s, tx| s.set_zoom(4.0, Some([0.0, 0.0]), tx));
    settle(&mut rt);
    // The comment furthest right on page 1.
    let ids: Vec<CommentId> =
        rt.state.per_doc.comment_list.rows().iter().filter(|r| r.id.page == 0).map(|r| r.id).collect();
    let right = ids.into_iter().max_by(|a, b| bounds(&rt, *a).x0.total_cmp(&bounds(&rt, *b).x0)).unwrap();
    assert!(in_viewport(&rt, right).0[0] > rt.state.viewport[0], "out of view to the right");
    choose(&mut rt, right);
    let ([x0, top], _) = in_viewport(&rt, right);
    assert!((0.0..=rt.state.viewport[0] / 2.0).contains(&x0), "its left in view: {x0}");
    assert!((1.0..=40.0).contains(&top), "{top}");
}

#[test]
fn in_single_page_a_click_on_a_row_turns_to_its_comments_page() {
    let mut rt = app_on(COMMENTS);
    rt.update(|s, tx| s.set_view_mode(ViewMode::SinglePage, tx));
    settle(&mut rt);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    choose(&mut rt, highlight);
    assert_eq!(rt.state.per_doc.page, 1, "turned to page 2");
    assert_eq!(rt.state.per_doc.card, Some(highlight));
    assert!(card(&rt).is_some(), "the card shows");
    assert!(entirely_in_view(&rt, highlight));
    back(&mut rt);
    assert_eq!(rt.state.per_doc.page, 0, "Back turns back");
}

#[test]
fn in_single_page_zoomed_in_a_jump_scrolls_within_the_page_and_turns_to_another() {
    let mut rt = app_on(COMMENTS);
    rt.update(|s, tx| s.set_view_mode(ViewMode::SinglePage, tx));
    open_comments(&mut rt);
    rt.update(|s, tx| s.set_zoom(3.0, Some([0.0, 0.0]), tx));
    settle(&mut rt);
    // Ben's oval, half-way down page 1, out of view.
    let oval = named(&rt, 0, "Oval by Ben");
    assert!(!entirely_in_view(&rt, oval));
    choose(&mut rt, oval);
    assert_eq!(rt.state.per_doc.page, 0);
    let ([_, top], _) = in_viewport(&rt, oval);
    assert!((1.0..=40.0).contains(&top), "near the top: {top}");
    // Then page 2's highlight: the page turns, and the highlight is near the top there.
    let highlight = page_2_highlight(&rt);
    choose(&mut rt, highlight);
    assert_eq!(rt.state.per_doc.page, 1);
    assert!(entirely_in_view(&rt, highlight));
    assert!(card(&rt).is_some(), "the card shows");
}

#[test]
fn where_the_card_opens_beside_a_part_right_of_the_areas_left_out_of_view_that_part_comes_into_view() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    // Ben's highlight over two lines: its card opens beside the first, which starts mid-line,
    // right of the second's start. Zoomed in, the two starts don't fit the view together.
    let two_lines = named(&rt, 0, "Highlight by Ben");
    rt.update(|s, tx| s.set_zoom(8.0, Some([0.0, 0.0]), tx));
    settle(&mut rt);
    choose(&mut rt, two_lines);
    assert_eq!(rt.state.per_doc.card, Some(two_lines));
    assert!(rt.state.card_shows(), "its card shows");
    assert!(rt.presented("card").is_some());
}

#[test]
fn another_document_starts_with_no_comment_selected() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let note = named(&rt, 0, "Note by Anna");
    choose(&mut rt, note);
    open_document(&mut rt, Path::new(COMMENTS));
    assert_eq!(rt.state.per_doc.comment_list.selected(), None);
    assert_eq!(selected(&rt), None);
}

#[test]
fn the_card_opens_on_a_page_whose_text_isnt_read_yet() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    // Page 2's text (and with it its comments) not read yet, nor read while the test looks:
    // without workers. Chosen by hand, as a click's frames would read it.
    rt.update(|s, tx| {
        s.workers = None;
        let page = &mut s.doc.as_mut().unwrap().pages[1];
        page.text = None;
        page.comments.clear();
        s.choose_comment(highlight, tx);
    });
    assert_eq!(rt.state.per_doc.card, Some(highlight));
    settle(&mut rt);
    assert!(rt.state.doc.as_ref().unwrap().pages[1].text.is_none(), "still not read");
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 14:20".into(), "Sideways, and still here.".into())));
}

#[test]
fn on_the_comments_tab_a_card_opened_on_the_page_selects_its_row_and_scrolls_it_into_view() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let highlight = page_2_highlight(&rt);
    assert!(!row_in_view(&rt, highlight), "the last row starts out of view");
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    click_comment(&mut rt, 1, 0);
    assert_eq!(rt.state.per_doc.card, Some(highlight));
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2));
    assert!(row_in_view(&rt, highlight), "scrolled into view");
}

#[test]
fn on_another_tab_the_list_doesnt_follow_the_card_until_it_switches_to_comments() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    choose_tab(&mut rt, "Pages");
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    click_comment(&mut rt, 1, 0);
    assert!(rt.state.per_doc.comment_list.selected().is_none(), "the list doesn't follow on the Pages tab");
    choose_tab(&mut rt, "Comments");
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2), "switching to it selects the card's row");
    let highlight = page_2_highlight(&rt);
    assert!(row_in_view(&rt, highlight), "in view");
    // Showing the sidebar on Comments is switching to it too: the first row chosen, the list at
    // its top, the sidebar hidden, then the last row's card opened.
    let note = named(&rt, 0, "Note by Anna");
    choose(&mut rt, note);
    assert!(!row_in_view(&rt, highlight));
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt));
    rt.update(|s, tx| {
        s.go_to_page(1, tx);
        s.open_card(highlight, tx);
    });
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.comment_list.selected(), Some(note), "the hidden list doesn't follow");
    leave_card_text(&mut rt);
    press_key(&mut rt, Key::Function(9));
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2));
    assert!(row_in_view(&rt, highlight), "scrolled into view");
}

#[test]
fn the_selected_comment_stays_selected_after_the_card_closes() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let note = named(&rt, 0, "Note by Anna");
    choose(&mut rt, note);
    press_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.per_doc.card, None);
    assert_eq!(selected(&rt), row_named("Note by Anna", 1));
}

#[test]
fn the_selected_comment_follows_moved_pages_and_comments_deleted_before_it_and_undo() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    // Page 1 deleted: the highlight is on page 1 now, and still selected.
    let highlight = page_2_highlight(&rt);
    choose(&mut rt, highlight);
    press_key(&mut rt, Key::Escape);
    choose_tab(&mut rt, "Pages");
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    press(&mut rt, "delete-pages");
    choose_tab(&mut rt, "Comments");
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 1));
    undo_key(&mut rt);
    assert_eq!(selected(&rt), row_named("Highlight by Anna", 2), "back on page 2");
    // Anna's note, before Ben's line on page 1, deleted from its card: the line stays selected.
    let line = named(&rt, 0, "Line by Ben");
    choose(&mut rt, line);
    press_key(&mut rt, Key::Escape);
    choose_tab(&mut rt, "Pages");
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    click_comment(&mut rt, 0, 0);
    press(&mut rt, "card-delete");
    choose_tab(&mut rt, "Comments");
    assert_eq!(selected(&rt), row_named("Line by Ben", 1), "the line stays selected");
    undo_key(&mut rt);
    assert_eq!(selected(&rt), row_named("Line by Ben", 1), "and after the undo");
    // The selected comment deleted: nothing is selected.
    let line = named(&rt, 0, "Line by Ben");
    choose(&mut rt, line);
    press(&mut rt, "card-delete");
    assert_eq!(selected(&rt), None);
}

#[test]
fn the_selected_comment_goes_with_a_new_mark_an_undo_takes_away() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    select_on(&mut rt, 1, "Plain words");
    ctrl_h(&mut rt);
    let mark =
        rt.state.per_doc.comment_list.rows().iter().filter(|r| r.id.page == 1).map(|r| r.id).max_by_key(|id| id.order);
    let mark = mark.expect("the mark is listed");
    assert_ne!(mark, page_2_highlight(&rt));
    choose(&mut rt, mark);
    press_key(&mut rt, Key::Escape);
    undo_key(&mut rt);
    assert_eq!(rt.state.per_doc.comment_list.selected(), None, "the mark is gone, and is no longer selected");
    redo_key(&mut rt);
    assert!(rt.state.per_doc.comment_list.row(mark).is_some(), "back with a redo");
    assert_eq!(rt.state.per_doc.comment_list.selected(), None, "but not selected");
}

#[test]
fn where_the_card_opens_beside_a_part_below_the_areas_top_out_of_view_that_part_comes_near_the_top() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    // Anna's replaced text: its card opens beside the caret, below the struck-out word its area
    // starts with. In a short window, zoomed in, the two don't fit the view together.
    let replaced = named(&rt, 0, "Replaced text by Anna");
    resize(&mut rt, 1000.0, 130.0);
    rt.update(|s, tx| s.set_zoom(8.0, None, tx));
    settle(&mut rt);
    // Chosen by hand: the list has no room for its rows in a window this short.
    rt.update(|s, tx| s.choose_comment(replaced, tx));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, Some(replaced));
    assert!(rt.state.card_shows(), "its card shows: viewport {:?}", rt.state.viewport);
}
