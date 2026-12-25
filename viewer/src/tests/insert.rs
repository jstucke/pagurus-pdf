//! App tests for inserting pages from other PDFs: Insert pages… in the action strip, Insert pages
//! before… / after… in a thumbnail's context menu, PDFs dropped onto the thumbnails (one edit for
//! all, nothing if one can't go in), a drop on the reading view still opening, undo and redo,
//! also after an edit that failed, what stays of the pages already there, and read-only documents.

use std::path::PathBuf;

use rune::{FileDialogKind, Runtime};

use super::delete::{ids, link_pages};
use super::edits::{menu_items, press, right_click_thumb, sizes, toolbar_button};
use super::pages::{SIX_PAGES, click_thumb, open_pages, selected};
use super::*;

/// The merge source: three pages (the first links to the third, the second to the third by
/// name, the third back to the first), a note on the first, and an outline of three entries.
const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-merge-source.pdf");
const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted.pdf");

/// Answers the open Insert pages dialog with `path`.
fn answer_insert_dialog(rt: &mut Runtime<State>, path: &str) {
    let (kind, opts) = rt.file_dialog().expect("a file dialog is open");
    assert_eq!(kind, FileDialogKind::Open);
    assert_eq!(opts.title, "Insert pages");
    rt.resolve_file_dialog(Some(PathBuf::from(path))).unwrap();
    settle(rt);
}

/// The middle of thumbnail `i`'s left quarter, in window points: a drop there goes before it.
fn before_thumb(rt: &Runtime<State>, i: usize) -> (f32, f32) {
    let [x, y, w, h] = rt.presented(&format!("thumb{i}")).unwrap_or_else(|| panic!("thumbnail {i} drawn")).0;
    (x + w / 4.0, y + h / 2.0)
}

/// The insert toast's texts; empty while it doesn't show.
fn insert_toast(rt: &Runtime<State>) -> Vec<String> {
    if overlay(rt, "insertfailed").is_none() {
        return Vec::new();
    }
    overlay_texts(rt, "insertfailed")
}

/// The outline's top-level titles.
fn outline_titles(rt: &Runtime<State>) -> Vec<String> {
    let tree = &rt.state.per_doc.outline;
    tree.children(None).filter_map(|id| tree.get(id)).map(|e| e.title.clone()).collect()
}

#[test]
fn insert_pages_in_the_action_strip_inserts_after_the_selected_page_selects_them_and_jumps() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);
    assert_eq!(toolbar_button(&rt, "insert-pages"), (rune::accesskit::Role::Button, "Insert pages…".into(), false));
    click_thumb(&mut rt, 1, Mods::default());
    let kept = |rt: &Runtime<State>| {
        let p = &rt.state.doc.as_ref().unwrap().pages[0];
        (p.pixels.clone(), p.text.clone().expect("page 1's text"))
    };
    let (pixels, text) = kept(&rt);
    press(&mut rt, "insert-pages");
    answer_insert_dialog(&mut rt, SOURCE);
    let after = ids(&rt);
    assert_eq!(after.len(), 9);
    assert_eq!(after[..2], b[..2]);
    assert_eq!(after[5..], b[2..], "the pages after the slot move down");
    assert!(after[2..5].iter().all(|id| !b.contains(id)), "three new pages");
    assert_eq!(selected(&rt), [2, 3, 4], "the pages inserted are selected");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 9", "and the view on the first");
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    let (pixels2, text2) = kept(&rt);
    pixels.set(3, 3, vec![0; 36]);
    assert_eq!(pixels2.size(), (3, 3), "page 1 keeps its image");
    assert!(Arc::ptr_eq(&text, &text2), "and its text");
    // The source's links lead within the copies, its note came along, its outline is appended.
    rt.update(|s, tx| s.go_to_page(4, tx));
    settle(&mut rt);
    assert_eq!(link_pages(&rt, 2), [4]);
    assert_eq!(link_pages(&rt, 3), [4], "the named destination");
    assert_eq!(link_pages(&rt, 4), [2]);
    let notes = rt.state.doc.as_ref().unwrap().pages[2].comments.len();
    assert_eq!(notes, 1, "the note on the source's first page");
    assert_eq!(outline_titles(&rt), ["Comments", "Source one", "Source chapter"]);

    press(&mut rt, "undo");
    assert_eq!(ids(&rt), b, "one undo takes them out");
    assert_eq!(outline_titles(&rt), ["Comments"]);
    assert!(!rt.state.dirty());
    press(&mut rt, "redo");
    assert_eq!(ids(&rt), after, "redo brings the same pages back");
}

#[test]
fn a_failed_edit_after_undoing_keeps_the_undone_edits_with_their_pages_and_the_saved_position() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let original = ids(&rt);
    press(&mut rt, "insert-pages");
    answer_insert_dialog(&mut rt, SOURCE);
    let inserted = ids(&rt);
    press(&mut rt, "delete-pages");
    let deleted = ids(&rt);
    assert_eq!(deleted.len(), 6, "the pages inserted, which were selected, are gone again");
    press(&mut rt, "rotate-right");
    let turned = sizes(&rt);
    rt.state.doc.as_mut().unwrap().edits.mark_saved();
    for _ in 0..3 {
        press(&mut rt, "undo");
    }
    assert_eq!(ids(&rt), original);

    rt.update(|s, tx| s.rotate_pages(vec![99], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_eq!(ids(&rt), original, "there's no page 100 to turn");
    assert!(!rt.state.can_undo(), "nothing is applied");

    press(&mut rt, "redo");
    assert_eq!(ids(&rt), inserted, "the same pages come back");
    press(&mut rt, "redo");
    assert_eq!(ids(&rt), deleted);
    assert!(rt.state.dirty());
    press(&mut rt, "redo");
    assert_eq!(sizes(&rt), turned);
    assert!(!rt.state.dirty(), "what was saved is still known");
    assert!(!rt.state.can_redo());
}

#[test]
fn a_thumbnails_context_menu_inserts_pages_before_or_after_the_pages_it_acts_on() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);
    right_click_thumb(&mut rt, 3);
    assert_eq!(
        menu_items(&rt),
        ["Rotate left", "Rotate right", "Delete", "Insert pages before…", "Insert pages after…"]
    );
    press(&mut rt, "thumbmenu-item3");
    answer_insert_dialog(&mut rt, SOURCE);
    assert_eq!(ids(&rt)[..3], b[..3]);
    assert_eq!(ids(&rt)[6], b[3], "before page 4");
    assert_eq!(selected(&rt), [3, 4, 5]);

    let b = ids(&rt);
    right_click_thumb(&mut rt, 0);
    press(&mut rt, "thumbmenu-item4");
    answer_insert_dialog(&mut rt, SOURCE);
    assert_eq!(rt.state.page_count(), 12);
    assert_eq!(ids(&rt)[0], b[0]);
    assert_eq!(ids(&rt)[4], b[1], "after page 1");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 12");
}

#[test]
fn a_canceled_insert_dialog_changes_nothing() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    press(&mut rt, "insert-pages");
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.page_count(), 6);
    assert!(!rt.state.can_undo());
}

#[test]
fn pdfs_dropped_on_the_thumbnails_go_in_at_the_slot_as_one_undoable_edit() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let b = ids(&rt);
    let at = before_thumb(&rt, 2);
    rt.drag_files(vec![SOURCE.into()], Some(at));
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_some(), "the insertion indicator shows where they'd go");
    rt.drop_files(vec![SOURCE.into(), SOURCE.into()], Some(at));
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none(), "and goes with the drop");
    let after = ids(&rt);
    assert_eq!(after.len(), 12, "both files' pages");
    assert_eq!(after[..2], b[..2]);
    assert_eq!(after[8..], b[2..]);
    assert_eq!(selected(&rt), (2..8).collect::<Vec<_>>());
    assert_eq!(rt.state.doc.as_ref().unwrap().name, "viewer-test-comments.pdf", "inserted, not opened");
    assert_eq!(outline_titles(&rt), ["Comments", "Source one", "Source chapter", "Source one", "Source chapter"]);
    press(&mut rt, "undo");
    assert_eq!(ids(&rt), b, "one undo for the whole drop");
}

#[test]
fn a_drop_with_a_pdf_that_cant_go_in_inserts_none_and_names_it() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let at = before_thumb(&rt, 1);
    rt.drop_files(vec![SOURCE.into(), ENCRYPTED.into()], Some(at));
    settle(&mut rt);
    assert_eq!(rt.state.page_count(), 6, "none inserted");
    assert!(!rt.state.can_undo());
    let toast = insert_toast(&rt).join(" ");
    assert!(toast.contains("Couldn't insert pages"), "{toast}");
    assert!(toast.contains("viewer-test-encrypted.pdf: It is password-protected"), "{toast}");

    let junk = std::env::temp_dir().join(format!("pagurus-insert-junk-{}.pdf", std::process::id()));
    std::fs::write(&junk, b"not a pdf").unwrap();
    rt.drop_files(vec![junk.clone(), SOURCE.into()], Some(at));
    settle(&mut rt);
    std::fs::remove_file(&junk).ok();
    assert_eq!(rt.state.page_count(), 6);
    let toast = insert_toast(&rt).join(" ");
    assert!(toast.contains(&format!("pagurus-insert-junk-{}.pdf: It isn't a PDF", std::process::id())), "{toast}");
}

#[test]
fn a_pdf_dropped_on_the_reading_view_still_opens() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    rt.drop_files(vec![SOURCE.into()], Some((WINDOW.0 - 200.0, WINDOW.1 / 2.0)));
    settle(&mut rt);
    let doc = rt.state.doc.as_ref().unwrap();
    assert_eq!((doc.name.as_str(), doc.pages.len()), ("viewer-test-merge-source.pdf", 3));
}

#[test]
fn a_read_only_document_takes_no_insert_and_a_drop_on_its_thumbnails_says_why() {
    let mut rt = app_on(ENCRYPTED);
    open_sidebar(&mut rt);
    let tip = "Can't edit pages of an encrypted PDF yet";
    assert_eq!(toolbar_button(&rt, "insert-pages"), (rune::accesskit::Role::Button, "Insert pages…".into(), true));
    press(&mut rt, "insert-pages");
    assert!(rt.file_dialog().is_none(), "no dialog");
    let at = before_thumb(&rt, 1);
    rt.drag_files(vec![SOURCE.into()], Some(at));
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none(), "no insertion indicator");
    rt.drop_files(vec![SOURCE.into()], Some(at));
    settle(&mut rt);
    let doc = rt.state.doc.as_ref().unwrap();
    assert_eq!((doc.name.as_str(), doc.pages.len()), ("viewer-test-encrypted.pdf", 2), "neither inserted nor opened");
    assert!(insert_toast(&rt).join(" ").contains(tip));
}

#[test]
fn inserting_clears_the_text_selection_and_the_history_and_comment_card_follow_their_pages() {
    use super::comments::{click_comment, leave_card_text};
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    // Jump from page 1 to page 2, so Back has page 1; open a card on page 2; select all text.
    click_thumb(&mut rt, 1, Mods::default());
    click_comment(&mut rt, 1, 0);
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(1));
    leave_card_text(&mut rt);
    command(&mut rt, 'a');
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_some());

    rt.update(|s, tx| {
        s.insert_pages(0, &[SOURCE.into()], tx);
    });
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_none(), "text selection cleared");
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(4), "the card follows its page");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 9", "the view on the first page inserted");
    // Back: to page 2 where the insert's jump left from (now page 5), then to page 1 (now 4).
    rt.update(|s, tx| s.go_back(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "5 / 9");
    rt.update(|s, tx| s.go_back(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 9");
}

#[test]
fn a_pdf_dropped_on_the_action_strip_goes_in_and_the_sidebar_stays_on_pages() {
    const NO_OUTLINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-xref-stream.pdf");
    let mut rt = app_on(NO_OUTLINE);
    open_sidebar(&mut rt);
    // Outline chosen on another document; this one has none, so Pages shows.
    rt.state.sidebar_tab = crate::sidebar::SidebarTab::Outline;
    settle(&mut rt);
    assert_eq!(rt.state.sidebar_tab(), crate::sidebar::SidebarTab::Pages);
    let [x, y, w, h] = rt.presented("insert-pages").expect("insert-pages drawn").0;
    rt.drop_files(vec![SOURCE.into()], Some((x + w / 2.0, y + h / 2.0)));
    settle(&mut rt);
    let doc = rt.state.doc.as_ref().unwrap();
    assert_eq!((doc.name.as_str(), doc.pages.len()), ("viewer-test-xref-stream.pdf", 5), "inserted, not opened");
    assert_eq!(rt.state.sidebar_tab(), crate::sidebar::SidebarTab::Pages, "the pages inserted stay in view");
    assert!(rt.presented("thumb0").is_some());
}
