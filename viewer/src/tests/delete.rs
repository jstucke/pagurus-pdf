//! App tests for deleting pages: from the Pages view's action strip, a thumbnail's context menu
//! and Delete / Backspace in the thumbnails; never the last page; one undoable step; what stays
//! of the pages kept, and where the selection, the view, the history, the outline and the
//! comment card go.

use rune::accesskit::Role;

use super::edits::{menu_items, press, right_click_thumb, toolbar_button};
use super::pages::{SIX_PAGES, click_thumb, list_focused, open_pages, press_with, selected, shift};
use super::*;
use crate::edit::PageId;

/// The pages' ids, in order.
pub(super) fn ids(rt: &Runtime<State>) -> Vec<PageId> {
    rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.id).collect()
}

#[test]
fn delete_in_the_action_strip_deletes_the_selected_pages_as_one_undoable_step() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = ids(&rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    press(&mut rt, "delete-pages");
    assert_eq!(ids(&rt), [before[0], before[3], before[4], before[5]]);
    assert_eq!(selected(&rt), [1], "the page now where the first deleted one was");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 4", "and the view there");
    let label = |rt: &Runtime<State>, key: &str| {
        let tree = rt.accessibility_tree();
        let (_, n) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).expect("in the tree");
        (n.label().unwrap_or_default().to_string(), n.is_selected())
    };
    assert_eq!(label(&rt, "thumb1"), ("Page 2 of 4".to_string(), Some(true)), "assistive tech reads the new count");
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    press(&mut rt, "undo");
    assert_eq!(rt.state.page_count(), 6, "one undo brings both back");
    assert!(!rt.state.dirty());
    press(&mut rt, "redo");
    assert_eq!(rt.state.page_count(), 4);
}

#[test]
fn delete_in_a_thumbnails_context_menu_deletes_the_selection_or_just_its_page() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = ids(&rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    right_click_thumb(&mut rt, 4);
    assert_eq!(
        menu_items(&rt),
        ["Rotate left", "Rotate right", "Delete", "Insert pages before…", "Insert pages after…"]
    );
    press(&mut rt, "thumbmenu-item2");
    assert!(menu_items(&rt).is_empty(), "the menu closed");
    assert_eq!(ids(&rt), [before[0], before[1], before[2], before[3], before[5]], "only the page clicked");
    assert_eq!(selected(&rt), [4], "the page now in its place");
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    right_click_thumb(&mut rt, 1);
    press(&mut rt, "thumbmenu-item2");
    assert_eq!(ids(&rt), [before[0], before[3], before[5]], "the selection it's in");
}

#[test]
fn delete_and_backspace_delete_the_selected_pages_while_the_thumbnails_have_the_keys() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = ids(&rt);
    click_thumb(&mut rt, 5, Mods::default());
    assert!(list_focused(&rt));
    press_key(&mut rt, Key::Delete);
    assert_eq!(ids(&rt), before[..5], "the last page went");
    assert_eq!(selected(&rt), [4], "the slot clamped to the new last page");
    assert_eq!(shown_text(&rt, "pageno"), "5 / 5");
    assert!(list_focused(&rt), "the list keeps the keys");
    press_key(&mut rt, Key::Backspace);
    assert_eq!(ids(&rt), before[..4]);
    // With a modifier, or with the keys in the document, they do nothing.
    press_with(&mut rt, Key::Delete, shift());
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Escape);
    assert!(!list_focused(&rt));
    press_key(&mut rt, Key::Delete);
    assert_eq!(ids(&rt), before[..4]);
}

#[test]
fn the_last_page_is_never_deleted() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 0, Mods::default());
    command(&mut rt, 'a');
    settle(&mut rt);
    assert_eq!(selected(&rt), [0, 1, 2, 3, 4, 5]);
    assert_eq!(toolbar_button(&rt, "delete-pages"), (Role::Button, "Delete".to_string(), true), "disabled");
    let [x, y, w, h] = rt.presented("delete-pages").unwrap().0;
    assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some("Can't delete every page"));
    press_key(&mut rt, Key::Delete);
    right_click_thumb(&mut rt, 3);
    assert_eq!(menu_disabled(&rt), [false, false, true, false, false], "Delete disabled in the menu too");
    press(&mut rt, "thumbmenu-item2");
    rt.update(|s, tx| s.delete_pages(vec![0, 1, 2, 3, 4, 5], tx));
    settle(&mut rt);
    assert_eq!(rt.state.page_count(), 6);
    assert!(!rt.state.can_undo());
    // One page fewer goes.
    press_key(&mut rt, Key::Escape);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 5, shift());
    assert!(!toolbar_button(&rt, "delete-pages").2, "enabled");
    press(&mut rt, "delete-pages");
    assert_eq!(rt.state.page_count(), 1);
    assert!(toolbar_button(&rt, "delete-pages").2, "the last page can't go");
}

/// Whether each item of the open context menu is disabled.
fn menu_disabled(rt: &Runtime<State>) -> Vec<bool> {
    let tree = rt.accessibility_tree();
    tree.nodes.iter().filter(|(_, n)| n.role() == Role::MenuItem).map(|(_, n)| n.is_disabled()).collect()
}

/// Where page `page`'s links lead, as page numbers (0-based).
pub(super) fn link_pages(rt: &Runtime<State>, page: usize) -> Vec<usize> {
    let doc = rt.state.doc.as_ref().unwrap();
    doc.pages[page]
        .links
        .iter()
        .filter_map(|l| match l.action {
            pdfcore::Action::Jump(d) => Some(d.page),
            _ => None,
        })
        .collect()
}

#[test]
fn the_pages_kept_keep_their_images_and_text_and_their_links_follow_the_pages() {
    let mut rt = app();
    open_sidebar(&mut rt);
    let kept = |rt: &Runtime<State>| {
        let p = &rt.state.doc.as_ref().unwrap().pages[0];
        (p.id, p.pixels.clone(), p.thumb.clone(), p.text.clone().expect("page 1's text"))
    };
    let (id, pixels, thumb, text) = kept(&rt);
    assert_eq!(link_pages(&rt, 0), [1, 2, 1, 2, 1], "page 1 links to pages 2 and 3");
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    let (id2, pixels2, thumb2, text2) = kept(&rt);
    assert_eq!(id2, id);
    pixels.set(3, 3, vec![0; 36]);
    thumb.set(5, 5, vec![0; 100]);
    assert_eq!((pixels2.size(), thumb2.size()), ((3, 3), (5, 5)), "the same images, not rendered again");
    assert!(Arc::ptr_eq(&text, &text2), "the same text layer, not extracted again");
    assert_eq!(link_pages(&rt, 0), [1, 1], "the links to page 3 lead to page 2 now; those to page 2 nowhere");
    press(&mut rt, "undo");
    assert_eq!(rt.state.page_count(), 3);
    assert_eq!(link_pages(&rt, 0), [1, 2, 1, 2, 1], "and back");
    assert_eq!(selected(&rt), [1], "the page the undo brought back is selected");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3", "the view stays");
}

#[test]
fn the_history_forgets_only_places_on_deleted_pages_and_the_others_follow_their_pages() {
    let mut rt = app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 2", "still on the last page");
    rt.update(|s, tx| s.go_back(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "1 / 2", "back to page 1");
    rt.update(|s, tx| s.go_forward(tx));
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 2", "forward to the page that was page 3");
    // Page 1, where Back would go, goes.
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert!(!rt.state.per_doc.history.can_go_back(), "its place is forgotten");
}

#[test]
fn deleting_the_page_in_view_goes_to_the_one_now_in_its_place_and_another_leaves_the_view() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 3, Mods::default());
    let top = rt.state.here().unwrap();
    assert_eq!(top.page, 3);
    // A page before it: the same place, on the page's new number.
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    let here = rt.state.here().unwrap();
    assert_eq!((here.page, here.point), (2, top.point), "the same place");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 5");
    // The page in view: the top of the page now in its place.
    rt.update(|s, tx| s.delete_pages(vec![2], tx));
    settle(&mut rt);
    assert_eq!(rt.state.here().unwrap().page, 2);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 4");
    assert_eq!(selected(&rt), [2]);
}

#[test]
fn the_comment_card_stays_with_its_comment_unless_its_page_goes_and_the_selection_clears() {
    use super::comments::{card, click_comment, leave_card_text};
    let mut rt = app_on(SIX_PAGES);
    click_comment(&mut rt, 0, 0);
    let open = card(&rt).expect("the card shows");
    leave_card_text(&mut rt);
    command(&mut rt, 'a');
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_some());
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    assert_eq!(card(&rt), Some(open), "still open on page 1");
    assert!(rt.state.per_doc.sel.is_none(), "the selection cleared");
    // Its page goes.
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(card(&rt), None, "its page went");
}

#[test]
fn a_card_on_a_later_page_moves_with_its_page() {
    use super::comments::{card, click_comment};
    let mut rt = app_on(SIX_PAGES);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    click_comment(&mut rt, 1, 0);
    let open = card(&rt).expect("the card shows");
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(0));
    assert_eq!(card(&rt), Some(open), "still open, on its page's new number");
}

#[test]
fn outline_entries_for_a_deleted_page_stay_as_headings_and_the_others_follow_their_pages() {
    let mut rt = app();
    open_sidebar(&mut rt);
    let entry = |rt: &Runtime<State>, id: &str| {
        let e = rt.state.per_doc.outline.get(id).unwrap_or_else(|| panic!("entry {id}"));
        let page = match &e.action {
            Some(pdfcore::Action::Jump(d)) => Some(d.page),
            _ => None,
        };
        (e.title.clone(), page)
    };
    rt.state.per_doc.outline.set_expanded("2", false);
    assert_eq!(entry(&rt, "1"), ("2 Second Page".to_string(), Some(1)));
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    assert_eq!(entry(&rt, "1"), ("2 Second Page".to_string(), None), "a heading");
    assert_eq!(entry(&rt, "1.0").1, None, "its entry under it too");
    assert_eq!(entry(&rt, "2.0"), ("3 Conclusions".to_string(), Some(1)), "page 3 is page 2 now");
    assert!(!rt.state.per_doc.outline.is_expanded("2"), "entries stay open or closed as they were");
}

#[test]
fn the_selection_after_a_delete_stays_when_the_last_pages_share_the_view() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    // Small enough that the last pages all show at once.
    rt.update(|s, tx| s.set_zoom(0.2, None, tx));
    settle(&mut rt);
    click_thumb(&mut rt, 5, Mods::default());
    press_key(&mut rt, Key::Delete);
    assert_eq!(rt.state.page_count(), 5);
    assert_eq!(selected(&rt), [4], "the new last page, not the one the view reports");
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(selected(&rt), [4], "and it stays");
}

#[test]
fn links_follow_their_pages_on_a_page_without_its_text() {
    let mut rt = app();
    open_sidebar(&mut rt);
    assert_eq!(link_pages(&rt, 0), [1, 2, 1, 2, 1]);
    // As for a page whose text failed: its links stay, and its text isn't extracted again.
    rt.update(|s, _| {
        let page = &mut s.doc.as_mut().unwrap().pages[0];
        page.text = None;
        page.text_failed = true;
    });
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    assert_eq!(link_pages(&rt, 0), [1, 1]);
}
