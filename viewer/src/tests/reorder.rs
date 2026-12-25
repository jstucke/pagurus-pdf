//! App tests for reordering pages: keyboard (`Ctrl+Shift+Arrows`) and drag-and-drop in single-
//! and multi-column layouts, moving single and multi-page selections as one undoable step,
//! no-op drops, zero re-render via stable page IDs, and remapping selection, view, history,
//! outline, links, and an open comment card.

use super::delete::{ids, link_pages};
use super::edits::{press, redo_key, undo_key};
use super::pages::{SIX_PAGES, click_thumb, ctrl, list_focused, open_pages, press_with, selected, shift};
use super::*;

fn ctrl_shift() -> Mods {
    Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() }
}

#[test]
fn ctrl_shift_arrows_move_single_and_multi_page_selections_in_two_columns_and_undo_in_one_step() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    // Select page 1 (index 0): Left and Up are no-ops.
    click_thumb(&mut rt, 0, Mods::default());
    press_with(&mut rt, Key::Left, ctrl_shift());
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), b);
    assert!(!rt.state.dirty(), "boundary no-ops don't dirty");
    assert!(!rt.state.can_undo());

    // Right moves index 0 -> 1.
    press_with(&mut rt, Key::Right, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[0], b[2], b[3], b[4], b[5]]);
    assert_eq!(selected(&rt), [1], "moved page stays selected");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 6", "reading view follows current page");
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));

    // Up on row 0 (index 1) is a no-op (no row above).
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[0], b[2], b[3], b[4], b[5]]);

    // Down moves by one row (2 columns): index 1 -> 3.
    press_with(&mut rt, Key::Down, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[2], b[3], b[0], b[4], b[5]]);
    assert_eq!(selected(&rt), [3]);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6");

    // Up moves back one row: index 3 -> 1.
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[0], b[2], b[3], b[4], b[5]]);
    assert_eq!(selected(&rt), [1]);

    // Left moves back: index 1 -> 0.
    press_with(&mut rt, Key::Left, ctrl_shift());
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0]);

    // Undo / redo step through each reorder.
    undo_key(&mut rt);
    assert_eq!(ids(&rt), [b[1], b[0], b[2], b[3], b[4], b[5]]);
    assert_eq!(selected(&rt), [1]);
    redo_key(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0]);
}

#[test]
fn ctrl_shift_arrows_move_multi_page_selection_together_in_relative_order() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    // Non-contiguous selection: pages [0, 3].
    click_thumb(&mut rt, 0, Mods::default());
    click_thumb(&mut rt, 3, ctrl());
    assert_eq!(selected(&rt), [0, 3]);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6");

    // Ctrl+Shift+Right gathers them one slot after index 3: unselected before 3 are [1, 2],
    // plus one more [4] -> [1, 2, 4, 0, 3, 5].
    press_with(&mut rt, Key::Right, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[2], b[4], b[0], b[3], b[5]]);
    assert_eq!(selected(&rt), [3, 4], "moved pages stay selected");
    assert_eq!(shown_text(&rt, "pageno"), "5 / 6", "current page (old 3) moved to index 4");

    // Ctrl+Shift+Up moves [3, 4] up one row (2 columns): [1, 0, 3, 2, 4, 5].
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[0], b[3], b[2], b[4], b[5]]);
    assert_eq!(selected(&rt), [1, 2]);

    // One undo reverses the whole multi-page move.
    undo_key(&mut rt);
    assert_eq!(ids(&rt), [b[1], b[2], b[4], b[0], b[3], b[5]]);
    assert_eq!(selected(&rt), [3, 4]);
    undo_key(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0, 3]);
    assert!(!rt.state.dirty());
}

#[test]
fn ctrl_shift_arrows_in_single_column_move_by_one_slot() {
    let mut rt = app_on(SIX_PAGES);
    open_sidebar(&mut rt);
    let b = ids(&rt);
    click_thumb(&mut rt, 0, Mods::default());
    press_with(&mut rt, Key::Down, ctrl_shift());
    assert_eq!(ids(&rt), [b[1], b[0], b[2], b[3], b[4], b[5]], "one row = one slot in 1 column");
    assert_eq!(selected(&rt), [1]);
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0]);
}

#[test]
fn ctrl_shift_arrows_require_pages_focus_and_leave_alt_arrows_for_history() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    // Jump from page 1 to page 4 via thumbnail so History has Back.
    click_thumb(&mut rt, 3, Mods::default());
    assert!(list_focused(&rt));
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6");

    // Alt+Left and Alt+Right stay History Back/Forward while Pages has focus.
    press_with(&mut rt, Key::Left, Mods { alt: true, ..Mods::default() });
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6");
    assert_eq!(ids(&rt), b, "Alt+Left did not reorder");
    press_with(&mut rt, Key::Right, Mods { alt: true, ..Mods::default() });
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6");
    assert_eq!(ids(&rt), b, "Alt+Right did not reorder");

    // Blur the Pages list with Esc; Ctrl+Shift+Arrows now do not reorder.
    press_key(&mut rt, Key::Escape);
    assert!(!list_focused(&rt));
    press_with(&mut rt, Key::Left, ctrl_shift());
    press_with(&mut rt, Key::Up, ctrl_shift());
    assert_eq!(ids(&rt), b, "no reorder without Pages focus");
    assert!(!rt.state.dirty());
}

#[test]
fn reordering_keeps_cached_images_text_and_comments_and_updates_links_and_outline() {
    let mut rt = app();
    open_sidebar(&mut rt);
    let snapshot = |rt: &Runtime<State>, i: usize| {
        let p = &rt.state.doc.as_ref().unwrap().pages[i];
        (p.id, p.pixels.clone(), p.thumb.clone(), p.text.clone().expect("text"))
    };
    let (id0, pix0, th0, txt0) = snapshot(&rt, 0);
    let (id1, pix1, th1, txt1) = snapshot(&rt, 1);
    let (id2, pix2, th2, txt2) = snapshot(&rt, 2);
    assert_eq!(link_pages(&rt, 0), [1, 2, 1, 2, 1]);
    rt.state.per_doc.outline.set_expanded("2", false);

    // Move page 0 to the end: [1, 2, 0] (old 0 -> 2, old 1 -> 0, old 2 -> 1).
    click_thumb(&mut rt, 0, Mods::default());
    press_with(&mut rt, Key::Down, ctrl_shift());
    press_with(&mut rt, Key::Down, ctrl_shift());
    assert_eq!(ids(&rt), [id1, id2, id0]);

    // Zero re-render and zero re-extraction on every page.
    let (nid0, npix0, nth0, ntxt0) = snapshot(&rt, 0);
    let (nid1, npix1, nth1, ntxt1) = snapshot(&rt, 1);
    let (nid2, npix2, nth2, ntxt2) = snapshot(&rt, 2);
    assert_eq!((nid0, nid1, nid2), (id1, id2, id0));
    pix0.set(3, 3, vec![0; 36]);
    th0.set(5, 5, vec![0; 100]);
    pix1.set(4, 4, vec![0; 64]);
    th1.set(6, 6, vec![0; 144]);
    pix2.set(2, 2, vec![0; 16]);
    th2.set(7, 7, vec![0; 196]);
    assert_eq!((npix0.size(), nth0.size()), ((4, 4), (6, 6)), "old page 1 kept its images");
    assert_eq!((npix1.size(), nth1.size()), ((2, 2), (7, 7)), "old page 2 kept its images");
    assert_eq!((npix2.size(), nth2.size()), ((3, 3), (5, 5)), "old page 0 kept its images");
    assert!(Arc::ptr_eq(&txt1, &ntxt0));
    assert!(Arc::ptr_eq(&txt2, &ntxt1));
    assert!(Arc::ptr_eq(&txt0, &ntxt2));

    // Links on old page 0 (now index 2) point to old 1 -> 0, old 2 -> 1.
    assert_eq!(link_pages(&rt, 2), [0, 1, 0, 1, 0]);

    // Outline follows moved pages and keeps expanded/collapsed state.
    let entry_page = |rt: &Runtime<State>, id: &str| match &rt.state.per_doc.outline.get(id).unwrap().action {
        Some(pdfcore::Action::Jump(d)) => Some(d.page),
        _ => None,
    };
    assert_eq!(entry_page(&rt, "0"), Some(2), "1 Introduction -> page 3");
    assert_eq!(entry_page(&rt, "1"), Some(0), "2 Second Page -> page 1");
    assert_eq!(entry_page(&rt, "2.0"), Some(1), "3 Conclusions (named dest) -> page 2");
    assert!(!rt.state.per_doc.outline.is_expanded("2"), "collapsed state preserved");
}

#[test]
fn reordering_clears_text_selection_and_remaps_history_and_open_comment_card() {
    use super::comments::{card, click_comment, leave_card_text};
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);

    // Jump 0 -> 1 so History Back has page 0; open a comment card on page 1 (clicking it blurs
    // the thumbnails list); select all text in the document.
    click_thumb(&mut rt, 1, Mods::default());
    click_comment(&mut rt, 1, 0);
    let open = card(&rt).expect("comment card open on page 2");
    leave_card_text(&mut rt);
    command(&mut rt, 'a');
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_some());

    // Reorder so old index 0 -> 2 and old index 1 -> 3: [2, 3, 0, 1, 4, 5].
    let comments_before = rt.state.doc.as_ref().unwrap().pages[1].comments.clone();
    assert!(!comments_before.is_empty(), "page 2 has comments");
    rt.update(|s, tx| {
        s.reorder_pages(vec![2, 3, 0, 1, 4, 5], tx);
    });
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_none(), "text selection cleared");
    assert_eq!(rt.state.doc.as_ref().unwrap().pages[3].comments, comments_before, "cached comments moved with page");
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(3), "comment card remapped to index 3");
    assert_eq!(card(&rt), Some(open.clone()), "comment card stayed open");
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6", "reading view followed current page");

    // History Back goes to old index 0, now index 2 (shown as page 3 / 6).
    rt.update(|s, tx| s.go_back(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 6", "Back followed old index 0 to page 3");
    rt.update(|s, tx| s.go_forward(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6", "Forward followed old index 1 to page 4");

    // Undo restores order, card page, and view.
    press(&mut rt, "undo");
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(1));
    assert_eq!(card(&rt), Some(open));
    assert_eq!(shown_text(&rt, "pageno"), "2 / 6");
}

fn thumb_rect(rt: &Runtime<State>, i: usize) -> [f32; 4] {
    rt.presented(&format!("thumb{i}")).unwrap_or_else(|| panic!("thumbnail {i} drawn")).0
}

#[test]
fn dragging_a_thumbnail_in_single_column_shows_horizontal_indicator_and_reorders() {
    let mut rt = app_on(SIX_PAGES);
    open_sidebar(&mut rt);
    let b = ids(&rt);

    let t0 = thumb_rect(&rt, 0);
    let t2 = thumb_rect(&rt, 2);
    let t3 = thumb_rect(&rt, 3);
    let start = (t0[0] + t0[2] / 2.0, t0[1] + t0[3] / 2.0);
    // Bottom half of thumb 2 -> slot 3 (between thumb 2 and thumb 3).
    let dest = (t2[0] + t2[2] / 2.0, t2[1] + t2[3] * 0.8);

    rt.pointer_down(start.0, start.1);
    rt.pointer_move(dest.0, dest.1);
    settle(&mut rt);

    let bar = rt.presented("thumb-drop-indicator").expect("drop indicator shows while dragging").0;
    assert!(bar[2] > bar[3], "horizontal indicator in single column: {bar:?}");
    assert!(bar[1] >= t2[1] + t2[3] - 1.0 && bar[1] <= t3[1] + 1.0, "between thumb 2 and 3: {bar:?}");

    rt.pointer_up(dest.0, dest.1);
    settle(&mut rt);

    assert!(rt.presented("thumb-drop-indicator").is_none(), "indicator gone after drop");
    assert_eq!(ids(&rt), [b[1], b[2], b[0], b[3], b[4], b[5]]);
    assert_eq!(selected(&rt), [2], "moved page stays selected");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 6", "reading view followed current page");

    undo_key(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0]);
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6");
    redo_key(&mut rt);
    assert_eq!(ids(&rt), [b[1], b[2], b[0], b[3], b[4], b[5]]);
    assert_eq!(selected(&rt), [2]);
}

#[test]
fn dragging_in_multi_column_shows_vertical_indicator_and_moves_selection_together() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    // Select pages [1, 2] and drag thumb 1 to the right half of thumb 4 (slot 5, between 4 and 5).
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    assert_eq!(selected(&rt), [1, 2]);

    let t1 = thumb_rect(&rt, 1);
    let t4 = thumb_rect(&rt, 4);
    let t5 = thumb_rect(&rt, 5);
    let start = (t1[0] + t1[2] / 2.0, t1[1] + t1[3] / 2.0);
    let dest = (t4[0] + t4[2] * 0.8, t4[1] + t4[3] / 2.0);

    rt.pointer_down(start.0, start.1);
    rt.pointer_move(dest.0, dest.1);
    settle(&mut rt);

    let bar = rt.presented("thumb-drop-indicator").expect("drop indicator shows while dragging").0;
    assert!(bar[3] > bar[2], "vertical indicator in multi-column: {bar:?}");
    assert!(bar[0] >= t4[0] + t4[2] - 2.0 && bar[0] <= t5[0] + 2.0, "between thumb 4 and 5: {bar:?}");

    rt.pointer_up(dest.0, dest.1);
    settle(&mut rt);

    assert!(rt.presented("thumb-drop-indicator").is_none());
    assert_eq!(ids(&rt), [b[0], b[3], b[4], b[1], b[2], b[5]]);
    assert_eq!(selected(&rt), [3, 4], "entire moved selection stays selected");

    // One undo reverses the entire multi-page drag, and one redo puts it back.
    undo_key(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [1, 2]);
    redo_key(&mut rt);
    assert_eq!(ids(&rt), [b[0], b[3], b[4], b[1], b[2], b[5]]);
    assert_eq!(selected(&rt), [3, 4]);
    undo_key(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [1, 2]);

    // Dragging an unselected thumbnail (thumb 5) moves only that page and selects it.
    let t5 = thumb_rect(&rt, 5);
    let t0 = thumb_rect(&rt, 0);
    rt.pointer_down(t5[0] + t5[2] / 2.0, t5[1] + t5[3] / 2.0);
    rt.pointer_move(t0[0] + t0[2] * 0.2, t0[1] + t0[3] / 2.0);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_some());
    rt.pointer_up(t0[0] + t0[2] * 0.2, t0[1] + t0[3] / 2.0);
    settle(&mut rt);
    assert_eq!(ids(&rt), [b[5], b[0], b[1], b[2], b[3], b[4]]);
    assert_eq!(selected(&rt), [0]);
}

#[test]
fn noop_drop_and_canceled_drag_leave_document_clean_and_selection_intact() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    assert_eq!(selected(&rt), [1, 2]);

    // Drag thumb 1 onto right half of thumb 1 (slot 2: inside [1, 2] -> no-op).
    let t1 = thumb_rect(&rt, 1);
    rt.pointer_down(t1[0] + t1[2] * 0.3, t1[1] + t1[3] / 2.0);
    rt.pointer_move(t1[0] + t1[2] * 0.8, t1[1] + t1[3] / 2.0);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_some());
    rt.pointer_up(t1[0] + t1[2] * 0.8, t1[1] + t1[3] / 2.0);
    settle(&mut rt);
    assert_eq!(ids(&rt), b, "no-op drop keeps order");
    assert!(!rt.state.dirty(), "no-op drop doesn't dirty");
    assert!(!rt.state.can_undo(), "no-op drop adds no undo step");
    assert_eq!(selected(&rt), [1, 2], "multi-page selection stayed intact");

    // Drag thumb 1 over thumb 5, then cancel with Escape.
    let t5 = thumb_rect(&rt, 5);
    rt.pointer_down(t1[0] + t1[2] / 2.0, t1[1] + t1[3] / 2.0);
    rt.pointer_move(t5[0] + t5[2] * 0.8, t5[1] + t5[3] / 2.0);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_some());
    press_key(&mut rt, Key::Escape);
    rt.pointer_up(t5[0] + t5[2] * 0.8, t5[1] + t5[3] / 2.0);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none());
    assert_eq!(ids(&rt), b, "canceled drag keeps order");
    assert!(!rt.state.dirty());
    assert_eq!(selected(&rt), [1, 2]);

    // A normal click still works right after a non-committing drag.
    click_thumb(&mut rt, 4, Mods::default());
    assert_eq!(selected(&rt), [4]);
    assert_eq!(shown_text(&rt, "pageno"), "5 / 6");
}

#[test]
fn releasing_a_drag_outside_the_thumbnail_list_does_not_reorder() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);

    let t0 = thumb_rect(&rt, 0);
    let doc_vp = rt.presented("viewport").unwrap().0;
    let outside = (doc_vp[0] + doc_vp[2] / 2.0, doc_vp[1] + doc_vp[3] / 2.0);

    rt.pointer_down(t0[0] + t0[2] / 2.0, t0[1] + t0[3] / 2.0);
    rt.pointer_move(outside.0, outside.1);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none(), "no indicator outside thumbnail list");

    rt.pointer_up(outside.0, outside.1);
    settle(&mut rt);
    assert_eq!(ids(&rt), b, "drop outside list changes nothing");
    assert!(!rt.state.dirty());
    assert!(!rt.state.can_undo());
}

#[test]
fn dragging_in_a_scrolled_single_column_list_shows_indicator_at_top_row_and_reorders() {
    let mut rt = app_on(SIX_PAGES);
    resize(&mut rt, 480.0, 500.0);
    open_sidebar(&mut rt);
    let b = ids(&rt);

    // Scroll so row 2 (`thumb2`) sits flush at the top of the thumbnail viewport.
    rt.update(|_, tx| tx.scroll_to_instant(crate::pages::SCROLL, 0.0, 2.0 * crate::pages::ROW_H));
    settle(&mut rt);
    assert!(rt.state.thumb_scroll.get()[1] > 0.0, "thumbnail list is scrolled");
    let pane = rt.presented("thumbnails-scroll").unwrap().0;

    // Drag thumbnail 3 onto the top half of flush-top thumbnail 2 (slot 2).
    let t2 = thumb_rect(&rt, 2);
    let t3 = thumb_rect(&rt, 3);
    assert!((t2[1] - pane[1]).abs() < 2.0, "thumb 2 flush at viewport top: {t2:?} vs {pane:?}");
    let dest = (t2[0] + t2[2] / 2.0, t2[1] + t2[3] * 0.2);
    rt.pointer_down(t3[0] + t3[2] / 2.0, t3[1] + t3[3] / 2.0);
    rt.pointer_move(dest.0, dest.1);
    settle(&mut rt);

    let bar = rt.presented("thumb-drop-indicator").expect("indicator visible on top half of scrolled row").0;
    assert!(bar[2] > bar[3], "horizontal indicator: {bar:?}");
    assert!(bar[1] >= pane[1] - 1.0 && bar[1] <= t2[1] + 4.0, "indicator inside viewport at top of thumb 2: {bar:?}");

    rt.pointer_up(dest.0, dest.1);
    settle(&mut rt);
    assert_eq!(ids(&rt), [b[0], b[1], b[3], b[2], b[4], b[5]]);
    assert_eq!(selected(&rt), [2]);
}

#[test]
fn dragging_with_all_pages_selected_or_a_single_page_shows_no_indicator() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);
    click_thumb(&mut rt, 0, Mods::default());
    command(&mut rt, 'a');
    settle(&mut rt);
    assert_eq!(selected(&rt), [0, 1, 2, 3, 4, 5]);

    let t0 = thumb_rect(&rt, 0);
    let t4 = thumb_rect(&rt, 4);
    rt.pointer_down(t0[0] + t0[2] / 2.0, t0[1] + t0[3] / 2.0);
    rt.pointer_move(t4[0] + t4[2] / 2.0, t4[1] + t4[3] / 2.0);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none(), "no indicator when every page is selected");
    rt.pointer_up(t4[0] + t4[2] / 2.0, t4[1] + t4[3] / 2.0);
    settle(&mut rt);
    assert_eq!(ids(&rt), b);
    assert_eq!(selected(&rt), [0, 1, 2, 3, 4, 5], "selection stays intact");
    assert!(!rt.state.dirty());
}

#[test]
fn saving_after_a_reorder_writes_the_reordered_pdf() {
    let dir = std::env::temp_dir().join(format!("pagurus-reorder-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("copy.pdf");
    std::fs::copy(SAMPLE, &path).unwrap();

    let mut rt = app_on(path.to_str().unwrap());
    open_sidebar(&mut rt);
    let before = pdfcore::Document::open(Arc::new(std::fs::read(&path).unwrap())).unwrap();
    let expected_first = before.text(1).text().to_string();

    click_thumb(&mut rt, 0, Mods::default());
    press_with(&mut rt, Key::Down, ctrl_shift());
    assert!(rt.state.dirty());

    // First Save opens the overwrite confirmation; Save writes the reordered bytes to disk.
    command(&mut rt, 's');
    settle(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());

    let saved = pdfcore::Document::open(Arc::new(std::fs::read(&path).unwrap())).unwrap();
    assert_eq!(saved.page_count(), 3);
    assert_eq!(saved.text(0).text(), expected_first, "saved PDF starts with moved page");
    std::fs::remove_dir_all(&dir).ok();
}
