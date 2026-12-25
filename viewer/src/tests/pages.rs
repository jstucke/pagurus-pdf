//! App tests for the sidebar's Pages view (see the glossary): the switcher between Pages and
//! Outline, and the page thumbnails, which jump to their page and select pages.

use super::*;

/// Made by `cargo run -p pdfcore --example make_fixture`: six pages, a one-entry outline.
pub(super) const SIX_PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// The switcher's segments as assistive technology reads them: (name, chosen, disabled).
fn switcher(rt: &Runtime<State>) -> Vec<(String, bool, bool)> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| {
            n.role() == rune::accesskit::Role::RadioButton && matches!(n.label(), Some("Pages" | "Outline"))
        })
        .map(|(_, n)| {
            (
                n.label().unwrap_or_default().to_string(),
                n.toggled() == Some(rune::accesskit::Toggled::True),
                n.is_disabled(),
            )
        })
        .collect()
}

/// Is the Pages view showing in the sidebar?
fn pages_shown(rt: &Runtime<State>) -> bool {
    overlay(rt, "thumbnails").is_some()
}

#[test]
fn without_an_outline_the_sidebar_shows_pages_and_its_outline_tab_is_disabled_saying_why() {
    let mut rt = app();
    let none = without_outline();
    open_document(&mut rt, &none);
    assert_eq!(sidebar_button(&rt), Some((false, false)), "enabled without an outline");
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt), "F9 shows it");
    assert!(pages_shown(&rt));
    widen_sidebar(&mut rt);
    assert_eq!(switcher(&rt), [("Pages".into(), true, false), ("Outline".into(), false, true)]);
    let why = "This document has no outline";
    assert_eq!(sidebar_segment(&rt, "Outline"), (true, Some(why.to_string())));
    assert_eq!(tooltip_over(&mut rt, OUTLINE_TAB).as_deref(), Some(why));
    std::fs::remove_file(none).ok();
}

#[test]
fn the_switcher_chooses_the_tab_and_a_document_asking_for_its_outline_opens_on_it() {
    let mut rt = app();
    open_sidebar(&mut rt);
    assert!(pages_shown(&rt), "Pages to start with");
    widen_sidebar(&mut rt);
    assert_eq!(switcher(&rt), [("Pages".into(), true, false), ("Outline".into(), false, false)]);
    assert_eq!(sidebar_segment(&rt, "Outline"), (false, None), "nothing to say with an outline");
    choose_tab(&mut rt, "Outline");
    assert!(overlay(&rt, "outline").is_some() && !pages_shown(&rt));
    assert_eq!(switcher(&rt), [("Pages".into(), false, false), ("Outline".into(), true, false)]);
    choose_tab(&mut rt, "Pages");
    assert!(pages_shown(&rt));
    open_document(&mut rt, Path::new(OUTLINE_OPEN));
    assert!(overlay(&rt, "outline").is_some(), "/PageMode /UseOutlines opens on Outline");
}

/// Where thumbnail `i` (of page `i + 1`) is drawn; None while it isn't.
fn thumb(rt: &Runtime<State>, i: usize) -> Option<[f32; 4]> {
    rt.presented(&format!("thumb{i}")).map(|p| p.0)
}

/// The column each of the first `n` thumbnails is in, counted by its left edge.
fn columns(rt: &Runtime<State>, n: usize) -> Vec<usize> {
    let mut lefts: Vec<f32> = Vec::new();
    (0..n)
        .map(|i| {
            let x = thumb(rt, i).unwrap_or_else(|| panic!("thumbnail {i} drawn"))[0];
            lefts.iter().position(|l| (l - x).abs() < 0.5).unwrap_or_else(|| {
                lefts.push(x);
                lefts.len() - 1
            })
        })
        .collect()
}

#[test]
fn thumbnails_sit_in_one_centered_column_and_flow_into_more_as_the_sidebar_widens() {
    let mut rt = app_on(SIX_PAGES);
    open_sidebar(&mut rt);
    assert_eq!(columns(&rt, 3), [0, 0, 0], "one column at 240 points");
    let pane = rt.presented("thumbnails").unwrap().0;
    let t = thumb(&rt, 0).unwrap();
    assert!(((t[0] + t[2] / 2.0) - (pane[0] + pane[2] / 2.0)).abs() < 1.0, "centered: {t:?} in {pane:?}");
    assert!(thumb(&rt, 1).unwrap()[1] > t[1] + t[3], "the next one below");
    drag_grip(&mut rt, 40.0);
    assert_eq!(columns(&rt, 3), [0, 0, 0], "still one at 280 points");
    drag_grip(&mut rt, 60.0);
    assert_eq!(columns(&rt, 4), [0, 1, 0, 1], "two at 340 points");
    let row = [thumb(&rt, 0).unwrap(), thumb(&rt, 1).unwrap()];
    assert_eq!(row[0][1], row[1][1], "side by side");
    resize(&mut rt, 1400.0, WINDOW.1);
    drag_grip(&mut rt, 300.0);
    assert_eq!(columns(&rt, 6), [0, 1, 2, 3, 0, 1], "four at 640 points");
}

#[test]
fn a_thumbnail_shows_its_page_number() {
    let mut rt = app_on(SIX_PAGES);
    open_sidebar(&mut rt);
    let (_, inside) = overlay(&rt, "thumb2").expect("the third thumbnail");
    assert!(
        inside.iter().any(|e| e.text.as_deref() == Some("3")),
        "{:?}",
        inside.iter().map(|e| &e.text).collect::<Vec<_>>()
    );
}

/// Which thumbnails have their image.
fn rendered_thumbs(rt: &Runtime<State>) -> Vec<bool> {
    rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.thumb.size().0 > 0).collect()
}

/// The viewer on `path` in the smallest window, headless at 2x, settled.
pub(super) fn small_app_on(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    resize(&mut rt, 480.0, 360.0);
    rt
}

#[test]
fn only_thumbnails_in_view_and_a_row_past_them_render_and_far_ones_are_released() {
    let mut rt = small_app_on(SIX_PAGES);
    assert_eq!(rendered_thumbs(&rt), [false; 6], "none while the sidebar is closed");
    open_sidebar(&mut rt);
    assert_eq!(rendered_thumbs(&rt), [true, true, true, false, false, false], "two rows show, one more ahead");
    let [x, y, w, h] = rt.presented("thumbnails-scroll").unwrap().0;
    rt.wheel_event(WheelEvent::new(0.0, -2000.0).at(x + w / 2.0, y + h / 2.0));
    settle(&mut rt);
    assert_eq!(rendered_thumbs(&rt), [false, false, true, true, true, true], "the last ones, and the first released");
    let thumb = &rt.state.doc.as_ref().unwrap().pages[5].thumb;
    assert_eq!(thumb.size().1, 240, "at the thumbnail's size, at 2x: {:?}", thumb.size());
}

/// The pages selected in the Pages view, 0-based.
pub(super) fn selected(rt: &Runtime<State>) -> Vec<usize> {
    rt.state.per_doc.selected_pages.pages()
}

/// Clicks thumbnail `i`, holding `mods`, and lets the view settle.
pub(super) fn click_thumb(rt: &mut Runtime<State>, i: usize, mods: Mods) {
    let [x, y, w, h] = thumb(rt, i).unwrap_or_else(|| panic!("thumbnail {i} drawn"));
    rt.physical_input(rune::PhysicalInput::Modifiers(mods));
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    settle(rt);
}

pub(super) fn shift() -> Mods {
    Mods { shift: true, ..Mods::default() }
}

pub(super) fn ctrl() -> Mods {
    Mods { cmd: true, ctrl: true, ..Mods::default() }
}

/// Opens the sidebar on Pages two columns wide, so all six thumbnails show.
pub(super) fn open_pages(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    drag_grip(rt, 60.0);
    assert!(thumb(rt, 5).is_some_and(|t| t[1] + t[3] <= WINDOW.1), "the sixth thumbnail shows");
}

#[test]
fn a_click_on_a_thumbnail_selects_its_page_and_jumps_there() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    assert_eq!(selected(&rt), [0], "the page the reader is on");
    click_thumb(&mut rt, 3, Mods::default());
    assert_eq!(selected(&rt), [3]);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6", "jumped there");
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6", "a jump Back returns from");
}

#[test]
fn shift_click_selects_a_range_and_ctrl_click_one_more_page_jumping_to_it() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 3, shift());
    assert_eq!(selected(&rt), [1, 2, 3]);
    assert_eq!(shown_text(&rt, "pageno"), "4 / 6");
    click_thumb(&mut rt, 5, ctrl());
    assert_eq!(selected(&rt), [1, 2, 3, 5]);
    assert_eq!(shown_text(&rt, "pageno"), "6 / 6", "to inspect it");
    click_thumb(&mut rt, 2, ctrl());
    assert_eq!(selected(&rt), [1, 3, 5], "Ctrl+click on a selected page drops it");
    click_thumb(&mut rt, 0, shift());
    assert_eq!(selected(&rt), [0, 1, 2], "a range from the last page clicked");
}

#[test]
fn scrolling_the_pages_moves_a_single_selection_but_leaves_several_until_a_click_or_esc() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    press_key(&mut rt, Key::Right);
    assert_eq!(selected(&rt), [1], "follows the page the reader is on");
    click_thumb(&mut rt, 3, shift());
    assert_eq!(selected(&rt), [1, 2, 3]);
    press_key(&mut rt, Key::Home);
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6");
    assert_eq!(selected(&rt), [1, 2, 3], "several stay");
    press_key(&mut rt, Key::Escape);
    assert_eq!(selected(&rt), [0], "Esc leaves the page the reader is on");
    click_thumb(&mut rt, 4, ctrl());
    assert_eq!(selected(&rt), [0, 4]);
    click_thumb(&mut rt, 2, Mods::default());
    assert_eq!(selected(&rt), [2], "a plain click leaves just its page");
}

#[test]
fn the_last_thumbnail_stays_selected_where_its_page_cant_scroll_to_the_top() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    // Small enough for the last pages to share the view.
    for _ in 0..6 {
        command(&mut rt, '-');
    }
    settle(&mut rt);
    click_thumb(&mut rt, 5, Mods::default());
    assert_ne!(rt.state.per_doc.page, 5, "the view says the reader is on an earlier page");
    assert_eq!(selected(&rt), [5]);
    let v = rt.presented("viewport").unwrap().0;
    rt.wheel_event(WheelEvent::new(0.0, 2000.0).at(v[0] + v[2] / 2.0, v[1] + v[3] / 2.0));
    settle(&mut rt);
    assert!(rt.state.per_doc.page < 4);
    assert_eq!(selected(&rt), [rt.state.per_doc.page], "and follows once the reader scrolls");
}

/// The thumbnail that marks the page the reader is on.
fn marked_current(rt: &Runtime<State>) -> Vec<usize> {
    (0..6)
        .filter(|i| {
            overlay(rt, &format!("thumb{i}"))
                .is_some_and(|(_, inside)| inside.iter().any(|e| e.key.as_deref() == Some("current")))
        })
        .collect()
}

#[test]
fn the_thumbnail_of_the_page_the_reader_is_on_is_marked() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    assert_eq!(marked_current(&rt), [0]);
    press_key(&mut rt, Key::Right);
    press_key(&mut rt, Key::Right);
    assert_eq!(marked_current(&rt), [2]);
}

#[test]
fn assistive_tech_reads_the_thumbnails_as_a_list_of_pages_with_their_selected_state() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 1, Mods::default());
    click_thumb(&mut rt, 2, shift());
    let tree = rt.accessibility_tree();
    let (_, list) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("thumbnails")).expect("the list");
    assert_eq!((list.role(), list.label()), (rune::accesskit::Role::ListBox, Some("Pages")));
    let options: Vec<(String, bool)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::ListBoxOption)
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.is_selected() == Some(true)))
        .collect();
    let expected: Vec<(String, bool)> = (0..6).map(|i| (format!("Page {} of 6", i + 1), i == 1 || i == 2)).collect();
    assert_eq!(options, expected);
    // The default sidebar is too narrow for the tabs: the switcher is a dropdown.
    let (_, switcher) =
        tree.nodes.iter().find(|(_, n)| n.role() == rune::accesskit::Role::ComboBox).expect("the switcher");
    assert_eq!(switcher.label(), Some("Sidebar"));
}

/// Presses `k` with `mods` held and lets the view settle.
pub(super) fn press_with(rt: &mut Runtime<State>, k: Key, mods: Mods) {
    rt.key(KeyEvent { key: k, mods });
    settle(rt);
}

/// Is the Pages view's list focused (taking the keys)?
pub(super) fn list_focused(rt: &Runtime<State>) -> bool {
    rt.elements().into_iter().any(|e| e.key.as_deref() == Some("thumbnails") && e.focused)
}

#[test]
fn in_the_pages_view_arrows_move_the_selection_and_shift_arrows_extend_it() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 0, Mods::default());
    assert!(list_focused(&rt), "a click gives the list the keys");
    press_key(&mut rt, Key::Right);
    assert_eq!(selected(&rt), [1]);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 6", "and jumps there");
    press_key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), [3], "a row down: two columns");
    press_with(&mut rt, Key::Right, shift());
    assert_eq!(selected(&rt), [3, 4]);
    press_with(&mut rt, Key::Up, shift());
    assert_eq!(selected(&rt), [2, 3], "from the same start, the other way");
    press_key(&mut rt, Key::Left);
    assert_eq!(selected(&rt), [1], "a plain arrow leaves one");
    press_key(&mut rt, Key::Up);
    assert_eq!(selected(&rt), [1], "no row above");
}

#[test]
fn ctrl_a_in_the_pages_view_selects_every_page_and_esc_clears_then_leaves() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 2, Mods::default());
    command(&mut rt, 'a');
    settle(&mut rt);
    assert_eq!(selected(&rt), [0, 1, 2, 3, 4, 5]);
    assert!(rt.state.per_doc.sel.is_none(), "the document's text isn't selected");
    press_key(&mut rt, Key::Escape);
    assert_eq!(selected(&rt), [2], "the page the reader is on");
    assert!(list_focused(&rt), "still in the list");
    press_key(&mut rt, Key::Escape);
    assert!(!list_focused(&rt), "back to the document");
    command(&mut rt, 'a');
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_some(), "Ctrl+A selects the text again");
    assert_eq!(selected(&rt), [2]);
}

#[test]
fn a_click_on_a_page_takes_the_keys_back_and_the_windows_keys_work_in_the_list() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 2, Mods::default());
    press_with(&mut rt, Key::Left, Mods { alt: true, ..Mods::default() });
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6", "Alt+Left is Back");
    assert_eq!(selected(&rt), [0], "and the selection follows");
    let v = rt.presented("viewport").unwrap().0;
    click(&mut rt, (v[0] + v[2] / 2.0, v[1] + 40.0), 1);
    settle(&mut rt);
    assert!(!list_focused(&rt));
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert!(rt.state.scroll.get()[1] > scroll[1], "Down scrolls the document");
    assert_eq!(selected(&rt), [0]);
    click_thumb(&mut rt, 1, Mods::default());
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt), "F9 hides the sidebar");
}

#[test]
fn the_readers_tab_comes_back_with_the_next_document_that_has_an_outline() {
    let mut rt = app();
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Outline");
    let none = without_outline();
    open_document(&mut rt, &none);
    assert!(pages_shown(&rt), "Pages, without an outline");
    open_document(&mut rt, Path::new(SAMPLE));
    assert!(overlay(&rt, "outline").is_some(), "Outline again");
    std::fs::remove_file(none).ok();
}

#[test]
fn arrows_step_by_the_columns_that_show_after_a_widening_that_keeps_the_rows() {
    let mut rt = app_on(SIX_PAGES);
    resize(&mut rt, 1400.0, WINDOW.1);
    open_sidebar(&mut rt);
    drag_grip(&mut rt, 200.0);
    assert_eq!(columns(&rt, 4), [0, 1, 2, 0], "three columns: two rows");
    drag_grip(&mut rt, 160.0);
    assert_eq!(columns(&rt, 5), [0, 1, 2, 3, 0], "four columns: still two rows");
    click_thumb(&mut rt, 0, Mods::default());
    press_key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), [4], "a row down is four pages on");
}

#[test]
fn another_document_starts_its_thumbnails_at_the_top() {
    let mut rt = small_app_on(SIX_PAGES);
    open_sidebar(&mut rt);
    let pane = rt.presented("thumbnails-scroll").unwrap().0;
    rt.wheel_event(WheelEvent::new(0.0, -2000.0).at(pane[0] + pane[2] / 2.0, pane[1] + pane[3] / 2.0));
    settle(&mut rt);
    assert!(thumb(&rt, 0).is_none_or(|t| t[1] < pane[1]), "scrolled past the first");
    open_document(&mut rt, Path::new(SAMPLE));
    let t = thumb(&rt, 0).expect("the first thumbnail drawn");
    assert!((t[1] - pane[1]).abs() < 1.0, "at the top: {t:?} in {pane:?}");
    assert_eq!(rendered_thumbs(&rt), [true, true, true]);
}

#[test]
fn another_document_with_as_many_rows_of_thumbnails_renders_them() {
    let mut rt = app();
    open_sidebar(&mut rt);
    open_document(&mut rt, Path::new(SAMPLE));
    assert_eq!(rendered_thumbs(&rt), [true; 3]);
}

#[test]
fn arrows_step_by_the_columns_that_show_in_another_document_with_as_many_rows() {
    let mut rt = app();
    open_sidebar(&mut rt);
    drag_grip(&mut rt, 100.0);
    assert_eq!(columns(&rt, 3), [0, 1, 0], "two columns");
    open_document(&mut rt, Path::new(SAMPLE));
    click_thumb(&mut rt, 0, Mods::default());
    press_key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), [2], "a row down is two pages on");
}

#[test]
fn assistive_tech_pressing_a_thumbnail_is_a_plain_click_whatever_keys_are_held() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    click_thumb(&mut rt, 1, Mods::default());
    rt.physical_input(rune::PhysicalInput::Modifiers(shift()));
    assert!(rt.accessibility_action("thumb3", rune::accesskit::Action::Click, None));
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
    settle(&mut rt);
    assert_eq!(selected(&rt), [3]);
}
