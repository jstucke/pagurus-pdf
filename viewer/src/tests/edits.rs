//! App tests for changing the document: rotating pages from the Pages view's action strip and
//! a thumbnail's context menu, the unsaved-changes mark in the title, and what the viewer keeps
//! for the pages an edit leaves alone.

use super::pages::{SIX_PAGES, click_thumb, ctrl, open_pages, selected, shift};
use super::*;

/// Every page's size in points, as the viewer has it.
fn sizes(rt: &Runtime<State>) -> Vec<[f32; 2]> {
    rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.size).collect()
}

/// `size` rotated a quarter turn.
fn turned([w, h]: [f32; 2]) -> [f32; 2] {
    [h, w]
}

fn press(rt: &mut Runtime<State>, key: &str) {
    click_on(rt, key);
    settle(rt);
}

/// Right-clicks thumbnail `i`, opening its context menu.
fn right_click_thumb(rt: &mut Runtime<State>, i: usize) {
    let [x, y, w, h] = rt.presented(&format!("thumb{i}")).unwrap_or_else(|| panic!("thumbnail {i} drawn")).0;
    rt.secondary_down(x + w / 2.0, y + h / 2.0);
    rt.secondary_up(x + w / 2.0, y + h / 2.0);
    settle(rt);
}

/// The context menu's items as assistive technology reads them.
fn menu_items(rt: &Runtime<State>) -> Vec<String> {
    let tree = rt.accessibility_tree();
    tree.nodes.iter().filter(|(_, n)| n.role() == rune::accesskit::Role::MenuItem).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
}

#[test]
fn rotate_right_in_the_action_strip_rotates_the_page_the_reader_is_on_and_marks_the_title() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    assert_eq!(rt.state.window_title().as_deref(), Some("viewer-test-comments.pdf – Pagurus PDF"));
    press(&mut rt, "rotate-right");
    let after = sizes(&rt);
    assert_eq!(after[0], turned(before[0]));
    assert_eq!(after[1..], before[1..]);
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    assert_eq!(selected(&rt), [0], "the selection stays");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6", "and the page");
    // The thumbnail and the page show rotated: the rendered images are landscape now.
    let page = &rt.state.doc.as_ref().unwrap().pages[0];
    let ((pw, ph), (tw, th)) = (page.pixels.size(), page.thumb.size());
    assert!(pw > ph && tw > th, "page {pw}x{ph}, thumbnail {tw}x{th}");
    press(&mut rt, "rotate-left");
    assert_eq!(sizes(&rt), before, "back as it was");
}

#[test]
fn the_action_strip_rotates_every_selected_page_and_keeps_the_selection_and_place() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    click_thumb(&mut rt, 2, Mods::default());
    click_thumb(&mut rt, 4, shift());
    click_thumb(&mut rt, 0, ctrl());
    assert_eq!(selected(&rt), [0, 2, 3, 4]);
    let page = rt.state.page;
    press(&mut rt, "rotate-left");
    let after = sizes(&rt);
    for i in 0..6 {
        let want = if [0, 2, 3, 4].contains(&i) { turned(before[i]) } else { before[i] };
        assert_eq!(after[i], want, "page {}", i + 1);
    }
    assert_eq!(selected(&rt), [0, 2, 3, 4]);
    assert_eq!(rt.state.page, page, "still on page {}", page + 1);
}

#[test]
fn a_right_click_on_a_selected_thumbnail_rotates_the_selection_and_on_another_just_that_page() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    right_click_thumb(&mut rt, 2);
    assert_eq!(menu_items(&rt), ["Rotate left", "Rotate right"]);
    press(&mut rt, "thumbmenu-item1");
    assert!(menu_items(&rt).is_empty(), "the menu closed");
    assert_eq!(sizes(&rt)[1..3], [turned(before[1]), turned(before[2])]);
    right_click_thumb(&mut rt, 5);
    press(&mut rt, "thumbmenu-item0");
    let after = sizes(&rt);
    assert_eq!(after[5], turned(before[5]), "the page clicked");
    assert_eq!(after[1..3], [turned(before[1]), turned(before[2])], "the selection's pages as they were");
    assert_eq!(selected(&rt), [1, 2], "and still selected");
}

#[test]
fn esc_closes_the_context_menu_without_rotating_anything() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    right_click_thumb(&mut rt, 3);
    assert!(!menu_items(&rt).is_empty());
    press_key(&mut rt, Key::Escape);
    assert!(menu_items(&rt).is_empty());
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
}

#[test]
fn rotating_a_page_keeps_what_the_viewer_has_for_the_other_pages() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    // Page 2 is in view and has its text, image and comments.
    let kept = |rt: &Runtime<State>| {
        let p = &rt.state.doc.as_ref().unwrap().pages[1];
        (p.id, p.pixels.clone(), p.thumb.clone(), p.text.clone().expect("page 2's text"), p.comments.len())
    };
    let (id, pixels, thumb, text, comments) = kept(&rt);
    assert!(comments > 0, "page 2 has comments");
    press(&mut rt, "rotate-right");
    let (id2, pixels2, thumb2, text2, comments2) = kept(&rt);
    assert_eq!(id2, id);
    // The same images, not rendered again: what's set in the old ones shows in the page's.
    pixels.set(3, 3, vec![0; 36]);
    thumb.set(5, 5, vec![0; 100]);
    assert_eq!((pixels2.size(), thumb2.size()), ((3, 3), (5, 5)), "the same images, not rendered again");
    assert!(Arc::ptr_eq(&text, &text2), "the same text layer, not extracted again");
    assert_eq!(comments2, comments);
    // Page 1's text came again, for its rotated page.
    let page1 = &rt.state.doc.as_ref().unwrap().pages[0];
    assert!(page1.text.is_some() && !page1.comments.is_empty(), "page 1's text and comments read again");
}

#[test]
fn the_page_actions_have_names_and_tooltips_for_assistive_technology() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let tree = rt.accessibility_tree();
    let label = |key: &str| tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).and_then(|(_, n)| n.label().map(str::to_string));
    assert_eq!(label("rotate-left").as_deref(), Some("Rotate left"));
    assert_eq!(label("rotate-right").as_deref(), Some("Rotate right"));
}

#[test]
fn the_fit_follows_a_rotation_that_makes_the_widest_page_wider() {
    let mut rt = app_on(OUTLINE_OPEN);
    let zoom = rt.state.zoom;
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_eq!(rt.state.fit, Some(Fit::Width));
    let want = zoom * 612.0 / 792.0;
    assert!((rt.state.zoom - want).abs() < 0.01, "fits the landscape page's width: {} (want {want})", rt.state.zoom);
}

#[test]
fn rotating_the_page_above_the_one_the_reader_is_on_leaves_that_page_where_it_shows() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    // Up a little: page 1's bottom shows at the top, page 2 is the one the reader is on.
    rt.update(|s, tx| s.scroll_by(-80.0, tx));
    settle(&mut rt);
    assert_eq!(rt.state.page, 1);
    let at = drawn(&rt, 1);
    // Page 1 turns landscape; page 2 is already, so the widest page and the zoom stay.
    right_click_thumb(&mut rt, 0);
    press(&mut rt, "thumbmenu-item1");
    assert_eq!(rt.state.page, 1, "still on page 2");
    assert_eq!(drawn(&rt, 1)[1], at[1], "where it showed");
    assert_eq!(selected(&rt), [1]);
}

#[test]
fn while_a_thumbnails_context_menu_is_open_the_window_keys_do_nothing() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    right_click_thumb(&mut rt, 1);
    assert!(!menu_items(&rt).is_empty());
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt) && !menu_items(&rt).is_empty(), "F9 leaves the sidebar and its menu");
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Function(9));
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt) && menu_items(&rt).is_empty(), "a closed menu doesn't come back with the sidebar");
}
