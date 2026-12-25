//! App tests for changing the document: rotating pages from the Pages view's action strip and
//! a thumbnail's context menu, undo and redo (toolbar buttons and Ctrl+Z / Ctrl+Shift+Z), the
//! unsaved-changes mark in the title, and what the viewer keeps for the pages an edit leaves
//! alone.

use super::pages::{SIX_PAGES, click_thumb, ctrl, open_pages, selected, shift};
use super::*;

/// Every page's size in points, as the viewer has it.
pub(super) fn sizes(rt: &Runtime<State>) -> Vec<[f32; 2]> {
    rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.size).collect()
}

/// `size` rotated a quarter turn.
fn turned([w, h]: [f32; 2]) -> [f32; 2] {
    [h, w]
}

pub(super) fn press(rt: &mut Runtime<State>, key: &str) {
    click_on(rt, key);
    settle(rt);
}

/// Right-clicks thumbnail `i`, opening its context menu.
pub(super) fn right_click_thumb(rt: &mut Runtime<State>, i: usize) {
    let [x, y, w, h] = rt.presented(&format!("thumb{i}")).unwrap_or_else(|| panic!("thumbnail {i} drawn")).0;
    rt.secondary_down(x + w / 2.0, y + h / 2.0);
    rt.secondary_up(x + w / 2.0, y + h / 2.0);
    settle(rt);
}

/// The context menu's items as assistive technology reads them.
pub(super) fn menu_items(rt: &Runtime<State>) -> Vec<String> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::MenuItem)
        .filter_map(|(_, n)| n.label().map(str::to_string))
        .collect()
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
    let page = rt.state.per_doc.page;
    press(&mut rt, "rotate-left");
    let after = sizes(&rt);
    for i in 0..6 {
        let want = if [0, 2, 3, 4].contains(&i) { turned(before[i]) } else { before[i] };
        assert_eq!(after[i], want, "page {}", i + 1);
    }
    assert_eq!(selected(&rt), [0, 2, 3, 4]);
    assert_eq!(rt.state.per_doc.page, page, "still on page {}", page + 1);
}

#[test]
fn a_right_click_on_a_selected_thumbnail_rotates_the_selection_and_on_another_just_that_page() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    right_click_thumb(&mut rt, 2);
    assert_eq!(
        menu_items(&rt),
        ["Rotate left", "Rotate right", "Delete", "Insert pages before…", "Insert pages after…"]
    );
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
    let label = |key: &str| {
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).and_then(|(_, n)| n.label().map(str::to_string))
    };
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
    assert_eq!(rt.state.per_doc.page, 1);
    let at = drawn(&rt, 1);
    // Page 1 turns landscape; page 2 is already, so the widest page and the zoom stay.
    right_click_thumb(&mut rt, 0);
    press(&mut rt, "thumbmenu-item1");
    assert_eq!(rt.state.per_doc.page, 1, "still on page 2");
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

/// Toolbar button `key` as assistive technology reads it: its role, name, and whether it's
/// disabled.
pub(super) fn toolbar_button(rt: &Runtime<State>, key: &str) -> (rune::accesskit::Role, String, bool) {
    let tree = rt.accessibility_tree();
    let (_, n) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
    (n.role(), n.label().unwrap_or_default().to_string(), n.is_disabled())
}

#[test]
fn toolbar_undo_and_redo_buttons_step_an_edit_update_the_title_and_toggle_disabled() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    let box_of = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    assert!(
        box_of(&rt, "open")[0] < box_of(&rt, "undo")[0] && box_of(&rt, "undo")[0] < box_of(&rt, "redo")[0],
        "Open, Undo, then Redo"
    );
    assert_eq!(toolbar_button(&rt, "undo"), (rune::accesskit::Role::Button, "Undo (Ctrl+Z)".to_string(), true));
    assert_eq!(toolbar_button(&rt, "redo"), (rune::accesskit::Role::Button, "Redo (Ctrl+Shift+Z)".to_string(), true));
    // Disabled buttons do nothing and still expose their tooltips.
    for (key, tip) in [("undo", "Undo (Ctrl+Z)"), ("redo", "Redo (Ctrl+Shift+Z)")] {
        let r = box_of(&rt, key);
        assert_eq!(tooltip_at(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)).as_deref(), Some(tip));
    }
    press(&mut rt, "undo");
    assert_eq!(sizes(&rt), before);

    press(&mut rt, "rotate-right");
    assert_eq!(sizes(&rt)[0], turned(before[0]));
    assert!(!toolbar_button(&rt, "undo").2, "Undo enabled after an edit");
    assert!(toolbar_button(&rt, "redo").2, "Redo still disabled");
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));

    press(&mut rt, "undo");
    assert_eq!(sizes(&rt), before, "Undo reverted the rotation");
    assert!(toolbar_button(&rt, "undo").2, "Undo disabled again at the clean state");
    assert!(!toolbar_button(&rt, "redo").2, "Redo enabled after undoing");
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("viewer-test-comments.pdf – Pagurus PDF"));

    press(&mut rt, "redo");
    assert_eq!(sizes(&rt)[0], turned(before[0]), "Redo restored the rotation");
    assert!(!toolbar_button(&rt, "undo").2);
    assert!(toolbar_button(&rt, "redo").2);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));

    // Assistive technology can operate Undo and Redo directly.
    assert!(rt.accessibility_action("undo", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(sizes(&rt), before, "a11y Click on Undo");
    assert!(rt.accessibility_action("redo", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(sizes(&rt)[0], turned(before[0]), "a11y Click on Redo");
}

#[test]
fn without_a_document_there_are_no_undo_and_redo_buttons() {
    let rt = empty_app();
    assert!(rt.elements().iter().all(|e| !matches!(e.key.as_deref(), Some("undo" | "redo"))));
}

/// Presses Ctrl+Z (undo) or Ctrl+Shift+Z (redo) and lets the view settle.
pub(super) fn undo_key(rt: &mut Runtime<State>) {
    command(rt, 'z');
    settle(rt);
}

pub(super) fn redo_key(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() } });
    settle(rt);
}

#[test]
fn ctrl_z_and_ctrl_shift_z_undo_and_redo_single_and_batch_rotations_in_one_step_each() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    // Batch edit: rotate pages 1, 3, 4 together.
    click_thumb(&mut rt, 0, Mods::default());
    click_thumb(&mut rt, 2, ctrl());
    click_thumb(&mut rt, 3, ctrl());
    press(&mut rt, "rotate-right");
    let after_batch = sizes(&rt);
    assert_eq!(
        [after_batch[0], after_batch[2], after_batch[3]],
        [turned(before[0]), turned(before[2]), turned(before[3])]
    );

    // Single edit: rotate page 5 (thumbnail list still focused after clicking it).
    click_thumb(&mut rt, 4, Mods::default());
    press(&mut rt, "rotate-left");
    let after_both = sizes(&rt);
    assert_eq!(after_both[4], turned(before[4]));

    // Ctrl+Z undoes the single rotation; the batch stays and the document is still dirty.
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), after_batch);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    assert!(!toolbar_button(&rt, "undo").2 && !toolbar_button(&rt, "redo").2);

    // A second Ctrl+Z undoes the entire 3-page batch in one step and clears the dirty mark.
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("viewer-test-comments.pdf – Pagurus PDF"));
    assert!(toolbar_button(&rt, "undo").2 && !toolbar_button(&rt, "redo").2);

    // Extra Ctrl+Z at the clean state does nothing.
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);

    // Ctrl+Shift+Z redoes the batch as one step, restoring the dirty mark, then the single edit.
    redo_key(&mut rt);
    assert_eq!(sizes(&rt), after_batch);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    redo_key(&mut rt);
    assert_eq!(sizes(&rt), after_both);
    assert!(!toolbar_button(&rt, "undo").2 && toolbar_button(&rt, "redo").2);

    // Extra Ctrl+Shift+Z at the tip does nothing.
    redo_key(&mut rt);
    assert_eq!(sizes(&rt), after_both);
}

#[test]
fn making_a_new_edit_after_undoing_clears_the_redo_stack() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let before = sizes(&rt);
    press(&mut rt, "rotate-right");
    assert_eq!(sizes(&rt)[0], turned(before[0]));
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!toolbar_button(&rt, "redo").2, "Redo available before the new edit");

    // A failed edit leaves the document and its redo stack intact.
    rt.update(|s, tx| s.rotate_pages(vec![99], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!toolbar_button(&rt, "redo").2, "Redo kept after a failed edit");

    // A different edit drops the undone rotation of page 1.
    click_thumb(&mut rt, 1, Mods::default());
    press(&mut rt, "rotate-left");
    let after_new = sizes(&rt);
    assert_eq!(after_new[0], before[0]);
    assert_eq!(after_new[1], turned(before[1]));
    assert!(toolbar_button(&rt, "redo").2, "Redo disabled after truncation");

    redo_key(&mut rt);
    assert_eq!(sizes(&rt), after_new, "Ctrl+Shift+Z does nothing once truncated");

    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.dirty());
}

#[test]
fn ctrl_z_with_alt_or_while_a_context_menu_is_open_does_nothing() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    press(&mut rt, "rotate-right");
    let rotated = sizes(&rt);

    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ctrl: true, alt: true, ..Mods::default() } });
    settle(&mut rt);
    assert_eq!(sizes(&rt), rotated, "Ctrl+Alt+Z doesn't undo");

    right_click_thumb(&mut rt, 0);
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), rotated, "Ctrl+Z does nothing while a context menu is open");
}

#[test]
fn undo_and_redo_keep_unchanged_pages_cached_and_rerender_the_changed_page() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let kept = |rt: &Runtime<State>| {
        let p = &rt.state.doc.as_ref().unwrap().pages[1];
        (
            p.id,
            p.pixels.clone(),
            p.thumb.clone(),
            p.text.clone().expect("page 2's text"),
            p.links.len(),
            p.comments.len(),
        )
    };
    press(&mut rt, "rotate-right");
    let page1 = &rt.state.doc.as_ref().unwrap().pages[0];
    assert!(
        page1.pixels.size().0 > page1.pixels.size().1 && page1.thumb.size().0 > page1.thumb.size().1,
        "page 1 rendered landscape"
    );

    let (id, pixels, thumb, text, links, comments) = kept(&rt);
    assert!(comments > 0, "page 2 has comments");

    undo_key(&mut rt);
    let (id2, pixels2, thumb2, text2, links2, comments2) = kept(&rt);
    assert_eq!(id2, id);
    assert!(Arc::ptr_eq(&text, &text2), "page 2 text kept across undo");
    assert_eq!((links2, comments2), (links, comments));
    let page1 = &rt.state.doc.as_ref().unwrap().pages[0];
    assert!(
        page1.pixels.size().0 < page1.pixels.size().1 && page1.thumb.size().0 < page1.thumb.size().1,
        "page 1 back to portrait"
    );
    assert!(page1.text.is_some() && !page1.comments.is_empty(), "page 1 text and comments read again after undo");

    redo_key(&mut rt);
    let (id3, pixels3, thumb3, text3, links3, comments3) = kept(&rt);
    assert_eq!(id3, id);
    assert!(Arc::ptr_eq(&text, &text3), "page 2 text kept across redo");
    assert_eq!((links3, comments3), (links, comments));
    // The same image handles (same Arc), never dropped or re-rendered: what's set in the old
    // ones shows in both.
    pixels.set(3, 3, vec![0; 36]);
    thumb.set(5, 5, vec![0; 100]);
    assert_eq!((pixels2.size(), thumb2.size()), ((3, 3), (5, 5)), "page 2 images kept across undo");
    assert_eq!((pixels3.size(), thumb3.size()), ((3, 3), (5, 5)), "page 2 images kept across redo");
    let page1 = &rt.state.doc.as_ref().unwrap().pages[0];
    assert!(
        page1.pixels.size().0 > page1.pixels.size().1 && page1.thumb.size().0 > page1.thumb.size().1,
        "page 1 landscape again after redo"
    );
    assert!(page1.text.is_some() && !page1.comments.is_empty(), "page 1 text and comments read again after redo");
}

#[test]
fn undo_and_redo_keep_the_viewed_page_and_thumbnail_selection_in_place() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    rt.update(|s, tx| s.scroll_by(-80.0, tx));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 1);
    let at = drawn(&rt, 1);
    right_click_thumb(&mut rt, 0);
    press(&mut rt, "thumbmenu-item1");
    assert_eq!(drawn(&rt, 1)[1], at[1], "stayed after rotating page 1");
    assert_eq!(selected(&rt), [1]);

    undo_key(&mut rt);
    assert_eq!(rt.state.per_doc.page, 1);
    assert_eq!(drawn(&rt, 1)[1], at[1], "stayed after undo");
    assert_eq!(selected(&rt), [1]);

    redo_key(&mut rt);
    assert_eq!(rt.state.per_doc.page, 1);
    assert_eq!(drawn(&rt, 1)[1], at[1], "stayed after redo");
    assert_eq!(selected(&rt), [1]);
}

#[test]
fn undo_and_redo_preserve_links_on_untouched_pages() {
    let mut rt = app();
    let kept = |rt: &Runtime<State>| {
        let p = &rt.state.doc.as_ref().unwrap().pages[0];
        (p.id, p.text.clone().expect("page 1's text"), p.links.clone())
    };
    let (id, text, links) = kept(&rt);
    assert!(!links.is_empty(), "page 1 has links");
    // Rotate page 2, leaving page 1 untouched.
    rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    undo_key(&mut rt);
    let (id2, text2, links2) = kept(&rt);
    assert_eq!((id2, &links2), (id, &links));
    assert!(Arc::ptr_eq(&text, &text2));
    redo_key(&mut rt);
    let (id3, text3, links3) = kept(&rt);
    assert_eq!((id3, &links3), (id, &links));
    assert!(Arc::ptr_eq(&text, &text3));
}

#[test]
fn no_entry_of_the_thumbnails_context_menu_is_cut_short() {
    let mut rt = app();
    open_sidebar(&mut rt);
    right_click_thumb(&mut rt, 1);
    let (_, inside) = overlay(&rt, "thumbmenu-menu").expect("the menu");
    let texts: Vec<_> = inside.into_iter().filter_map(|e| Some((e.text?, e.text_cut))).collect();
    assert!(texts.iter().any(|(t, _)| t == "Insert pages before…"), "{texts:?}");
    assert!(texts.iter().all(|(_, cut)| !cut), "{texts:?}");
}
