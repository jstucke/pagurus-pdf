//! App tests for the sidebar's Outline tab: showing the sidebar, the tree's rows, clicks and keys, its
//! jumps in the history, and entries that lead to a web address.

use super::*;

/// The fixture's outline as it starts: the second page's entry is closed.
const STARTING_ROWS: [&str; 6] =
    ["Viewer Test Document", "1 Introduction", "2 Second Page", "Appendix", "3 Conclusions", WEB_ENTRY];

/// The tree's rows, top to bottom: the titles of the entries that show.
fn tree_rows(rt: &Runtime<State>) -> Vec<String> {
    let (_, inside) = overlay(rt, "outline").expect("the tree");
    inside.into_iter().filter(|e| e.role == "treeitem").map(|e| e.label.unwrap_or_default()).collect()
}

/// Clicks the triangle of the entry titled `title`.
fn click_triangle(rt: &mut Runtime<State>, title: &str) {
    let row = tree_row(rt, title);
    let inside = format!("{}/", row.path);
    let toggle = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&inside) && e.key.as_deref() == Some("toggle"))
        .expect("a triangle");
    // Every row has a "toggle" to ask `presented` for, so this goes by the layout's rect: it's
    // where it's drawn while its row is drawn where it's laid out.
    assert_eq!(drawn_row(rt, title), row.rect, "the row has settled");
    let [x, y, w, h] = toggle.rect;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

#[test]
fn the_sidebar_is_hidden_when_a_document_opens_and_the_button_and_f9_show_and_hide_it() {
    let mut rt = app();
    assert!(!sidebar_shown(&rt));
    assert_eq!(sidebar_button(&rt), Some((false, false)));
    open_outline(&mut rt);
    assert_eq!(sidebar_button(&rt), Some((true, false)), "pressed while it shows");
    let [x, _, w, _] = rt.presented("sidebar-pane").unwrap().0;
    assert_eq!((x, w), (0.0, 240.0), "on the left, 240 points wide");
    assert!(rt.presented("viewport").unwrap().0[0] >= 240.0, "the pages to its right");
    click_on(&mut rt, "sidebar");
    settle(&mut rt);
    assert!(!sidebar_shown(&rt));
    press_key(&mut rt, Key::Function(9));
    assert!(sidebar_shown(&rt), "F9 shows it");
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt), "and hides it");
}

#[test]
fn the_sidebar_button_comes_first_and_names_its_key() {
    let mut rt = app();
    let (sidebar, open) = (rt.presented("sidebar").unwrap().0, rt.presented("open").unwrap().0);
    assert!(sidebar[0] < open[0], "before Open…");
    assert_eq!(
        tooltip_at(&mut rt, (sidebar[0] + sidebar[2] / 2.0, sidebar[1] + sidebar[3] / 2.0)).as_deref(),
        Some("Sidebar (F9)")
    );
    assert_eq!(tool_button(&rt, "sidebar").map(|b| b.0).as_deref(), Some("Sidebar (F9)"));
}

#[test]
fn fit_width_follows_the_space_beside_the_sidebar() {
    let mut rt = app();
    let zoom = rt.state.zoom;
    open_outline(&mut rt);
    assert!(rt.state.zoom < zoom, "narrower: {} < {zoom}", rt.state.zoom);
    let page = drawn(&rt, 0);
    assert!(page[0] > 240.0, "the page right of the sidebar: {page:?}");
    press_key(&mut rt, Key::Function(9));
    assert_eq!(rt.state.zoom, zoom, "wide again");
}

#[test]
fn the_outline_starts_with_its_entries_open_or_closed_as_the_document_says() {
    let mut rt = app();
    open_outline(&mut rt);
    assert_eq!(tree_rows(&rt), STARTING_ROWS);
}

#[test]
fn a_click_on_a_title_jumps_to_its_place_and_leaves_it_open_or_closed() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "3 Conclusions");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
    // Where the page's link to the same named place lands (page 3 is near the end, so the view
    // may stop short of its title).
    let landed = rt.state.scroll.get();
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Home);
    click_link(&mut rt, TO_CONCLUSIONS);
    assert_eq!(rt.state.scroll.get(), landed);
    click_entry(&mut rt, "1 Introduction");
    assert!(
        below_view_top(&rt, 0, 176.0).abs() < 1.0,
        "the heading at the view's top: {}",
        below_view_top(&rt, 0, 176.0)
    );
    click_entry(&mut rt, "Viewer Test Document");
    assert_eq!(tree_rows(&rt), STARTING_ROWS, "a click on a title doesn't close its entry");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3");
}

#[test]
fn a_click_on_a_triangle_opens_or_closes_its_entry_without_jumping() {
    let mut rt = app();
    open_outline(&mut rt);
    let scroll = rt.state.scroll.get();
    click_triangle(&mut rt, "2 Second Page");
    assert_eq!(tree_rows(&rt)[3], "Copying across pages keeps the order the pages come in");
    click_triangle(&mut rt, "Viewer Test Document");
    assert_eq!(
        tree_rows(&rt),
        [
            "Viewer Test Document",
            "2 Second Page",
            "Copying across pages keeps the order the pages come in",
            "Appendix",
            "3 Conclusions",
            WEB_ENTRY
        ]
    );
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
}

/// (Its dimmed title is checked by eye: the runtime doesn't report text colors.)
#[test]
fn an_entry_that_leads_nowhere_only_selects() {
    let mut rt = app();
    open_outline(&mut rt);
    let scroll = rt.state.scroll.get();
    click_entry(&mut rt, "Appendix");
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2"), "selected");
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
    assert!(!rt.state.per_doc.history.can_go_back());
}

#[test]
fn a_title_that_doesnt_fit_ends_in_an_ellipsis_with_the_whole_title_as_its_tooltip() {
    let mut rt = app();
    open_outline(&mut rt);
    click_triangle(&mut rt, "2 Second Page");
    let title = "Copying across pages keeps the order the pages come in";
    let [x, _, w, h] = drawn_row(&rt, title);
    assert!(x + w <= 240.0, "one line inside the sidebar");
    assert_eq!(h, 24.0, "one line");
    let at = over_title(&rt, title);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some(title));
    let at = over_title(&rt, "Appendix");
    assert_eq!(tooltip_at(&mut rt, at), None, "a title that fits has none");
}

#[test]
fn up_and_down_move_through_the_tree_and_jump_and_one_back_returns_to_before_the_browse() {
    let mut rt = scrolled_in();
    open_outline(&mut rt);
    let before = rt.state.scroll.get();
    click_entry(&mut rt, "Viewer Test Document");
    press_key(&mut rt, Key::Down);
    assert!(below_view_top(&rt, 0, 176.0).abs() < 1.0, "1 Introduction");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "2 Second Page");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "Appendix leads nowhere");
    press_key(&mut rt, Key::Down);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3", "3 Conclusions");
    let browsed = rt.state.scroll.get();
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), before, "one Back to before the browse");
    assert!(!rt.state.per_doc.history.can_go_back());
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), browsed);
}

#[test]
fn a_scroll_between_two_tree_jumps_makes_them_two_jumps() {
    let mut rt = app();
    open_outline(&mut rt);
    let start = rt.state.scroll.get();
    click_entry(&mut rt, "2 Second Page");
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Down);
    let scrolled = rt.state.scroll.get();
    click_entry(&mut rt, "3 Conclusions");
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), scrolled);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start);
}

#[test]
fn a_tree_jump_after_another_jump_is_a_jump_of_its_own() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "2 Second Page");
    let second = rt.state.scroll.get();
    // Home, a jump that isn't the tree's.
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Home);
    click_entry(&mut rt, "3 Conclusions");
    alt(&mut rt, Key::Left);
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), second);
}

#[test]
fn right_and_left_open_and_close_entries_and_home_end_and_typing_move_far() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "2 Second Page");
    press_key(&mut rt, Key::Right);
    assert_eq!(tree_rows(&rt).len(), 7, "opened");
    press_key(&mut rt, Key::Left);
    assert_eq!(tree_rows(&rt), STARTING_ROWS, "closed");
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "End: the last entry");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "a web address: no jump");
    assert!(!dialog_open(&rt), "and no asking");
    press_key(&mut rt, Key::Home);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"), "Home: the first entry");
    type_key(&mut rt, "1", Mods::default());
    settle(&mut rt);
    assert!(below_view_top(&rt, 0, 176.0).abs() < 1.0, "typing 1 goes to 1 Introduction");
}

#[test]
fn page_down_and_page_up_move_by_a_screen_of_rows() {
    // A window short enough for three rows under the switcher: a screen is two of them.
    let mut s = new_state(true);
    s.open(Path::new(SAMPLE), None);
    let mut rt = Runtime::new(s, view, (WINDOW.0, 172.0), Env { system_dark: true, scale: 2.0 });
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    press_key(&mut rt, Key::PageDown);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("1"), "2 Second Page, two rows down");
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3", "and jumped there");
    press_key(&mut rt, Key::PageDown);
    press_key(&mut rt, Key::PageDown);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "no further than the last row");
    assert!(!dialog_open(&rt), "the web address there doesn't ask");
    press_key(&mut rt, Key::PageUp);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2"));
}

#[test]
fn the_tree_keeps_the_keys_until_esc() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0.0"), "Down moves in the tree");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(rt.state.tool, Tool::Select, "tool keys pause in the tree");
    press_key(&mut rt, Key::Escape);
    let landed = rt.state.scroll.get();
    assert_ne!(landed, scroll);
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0.0"), "the tree has let go");
    assert!(rt.state.scroll.get()[1] > landed[1], "Down scrolls the document");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(rt.state.tool, Tool::Hand);
}

#[test]
fn a_click_on_a_page_takes_the_keys_back_from_the_tree() {
    let mut rt = app();
    open_outline(&mut rt);
    click_entry(&mut rt, "Viewer Test Document");
    let v = rect(&rt, "viewport");
    click(&mut rt, (v[0] + v[2] / 2.0, v[1] + 40.0), 1);
    settle(&mut rt);
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"));
    assert!(rt.state.scroll.get()[1] > scroll[1], "Down scrolls the document");
    // And a click on a link, which jumps.
    click_entry(&mut rt, "Viewer Test Document");
    click_link(&mut rt, TO_PAGE_2);
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("0"));
    assert!(rt.state.scroll.get()[1] > scroll[1], "Down scrolls the document");
}

#[test]
fn in_the_tree_f9_alt_left_ctrl_c_and_the_mouse_buttons_still_work() {
    let mut rt = app();
    open_outline(&mut rt);
    let start = rt.state.scroll.get();
    click_entry(&mut rt, "3 Conclusions");
    let landed = rt.state.scroll.get();
    rt.key(KeyEvent { key: Key::Command('a'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    assert!(copied(&mut rt).contains("Viewer Test Document"), "Ctrl+A, Ctrl+C");
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), start, "Alt+Left");
    let v = rect(&rt, "viewport");
    mouse_button(&mut rt, (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0), PointerButton::Forward);
    assert_eq!(rt.state.scroll.get(), landed, "the mouse's forward button");
    alt(&mut rt, Key::Left);
    alt(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll.get(), landed, "Alt+Right");
    let row = drawn_row(&rt, "Appendix");
    mouse_button(&mut rt, (row[0] + row[2] / 2.0, row[1] + row[3] / 2.0), PointerButton::Back);
    assert_eq!(rt.state.scroll.get(), start, "the mouse's back button, over the sidebar");
    let zoom = rt.state.zoom;
    ctrl_wheel(&mut rt, v[0] + v[2] / 2.0, v[1] + v[3] / 2.0, -120.0);
    settle(&mut rt);
    assert_ne!(rt.state.zoom, zoom, "Ctrl+wheel over the page");
    press_key(&mut rt, Key::Function(9));
    assert!(!sidebar_shown(&rt), "F9");
}

#[test]
fn space_in_the_tree_is_the_trees_even_with_no_entry_chosen() {
    let mut rt = app();
    open_outline(&mut rt);
    // The triangle focuses the tree without choosing an entry (rune-kit's model passes Space on
    // then; it doesn't reach the window's keys).
    click_triangle(&mut rt, "2 Second Page");
    assert_eq!(rt.state.per_doc.outline.cursor(), None);
    type_key(&mut rt, " ", Mods::default());
    assert!(!rt.state.space_held, "Space doesn't take the Hand tool");
    assert_eq!(rt.state.current_tool(), Tool::Select);
}

#[test]
fn a_document_that_asks_for_its_outline_opens_with_the_sidebar_and_the_open_state_carries_over() {
    let mut rt = app();
    open_document(&mut rt, Path::new(OUTLINE_OPEN));
    assert!(sidebar_shown(&rt), "it asks");
    assert_eq!(tree_rows(&rt), ["Opens with its outline"]);
    press_key(&mut rt, Key::Function(9));
    open_document(&mut rt, Path::new(SAMPLE));
    assert!(!sidebar_shown(&rt), "closed stays closed");
    open_outline(&mut rt);
    let none = without_outline();
    open_document(&mut rt, &none);
    assert!(sidebar_shown(&rt), "open stays open");
    assert!(overlay(&rt, "thumbnails").is_some(), "on Pages, without an outline");
    open_document(&mut rt, Path::new(SAMPLE));
    assert!(overlay(&rt, "outline").is_some(), "the reader's Outline again");
    std::fs::remove_file(none).ok();
}

#[test]
fn another_documents_tree_starts_with_its_own_open_entries() {
    let mut rt = app();
    open_outline(&mut rt);
    click_triangle(&mut rt, "2 Second Page");
    click_entry(&mut rt, "3 Conclusions");
    open_document(&mut rt, Path::new(SAMPLE));
    assert_eq!(tree_rows(&rt), STARTING_ROWS);
    assert_eq!(rt.state.per_doc.outline.cursor(), None);
}

#[test]
fn without_a_document_there_is_no_sidebar_button() {
    let mut s = new_state(true);
    s.sidebar_open = true;
    let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark: true, scale: 2.0 });
    settle(&mut rt);
    assert!(sidebar_button(&rt).is_none());
    assert!(!sidebar_shown(&rt));
}

/// (Rune reports the levels from 0.)
#[test]
fn assistive_tech_reads_the_outline_as_a_tree_with_levels_and_open_entries() {
    let mut rt = app();
    open_outline(&mut rt);
    let tree = rt.accessibility_tree();
    let (_, outline) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("outline")).expect("the tree");
    assert_eq!((outline.role(), outline.label()), (rune::accesskit::Role::Tree, Some("Outline")));
    let items: Vec<(String, usize, Option<bool>)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::TreeItem)
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.level().unwrap_or(0), n.is_expanded()))
        .collect();
    assert_eq!(
        items,
        [
            ("Viewer Test Document".into(), 0, Some(true)),
            ("1 Introduction".into(), 1, None),
            ("2 Second Page".into(), 0, Some(false)),
            ("Appendix".into(), 0, Some(true)),
            ("3 Conclusions".into(), 1, None),
            (WEB_ENTRY.into(), 1, None),
        ]
    );
}

// -- Entries with web addresses -------------------------------------------------------------------

/// The fixture's outline entry that leads to a web address, and the address.
const WEB_ENTRY: &str = "The project on the web";
const WEB_ENTRY_ADDRESS: &str = "https://example.com/pagurus-pdf";

/// The viewer recording what it's asked to open, with the sidebar shown.
fn tree_recording() -> (Runtime<State>, Rc<RefCell<Vec<String>>>) {
    let (mut rt, opened) = app_recording();
    open_outline(&mut rt);
    (rt, opened)
}

#[test]
fn a_click_on_a_web_address_entry_asks_before_opening_it() {
    let (mut rt, opened) = tree_recording();
    let scroll = rt.state.scroll.get();
    click_entry(&mut rt, WEB_ENTRY);
    assert!(dialog_open(&rt), "the dialog asks");
    assert_eq!(dialog_texts(&rt)[1], WEB_ENTRY_ADDRESS);
    assert!(opened.borrow().is_empty());
    assert_eq!(rt.state.scroll.get(), scroll, "the view stays");
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"), "the entry is selected");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(*opened.borrow(), [WEB_ENTRY_ADDRESS], "Open opens it");
}

#[test]
fn a_ctrl_click_on_a_web_address_entry_opens_it_without_asking() {
    let (mut rt, opened) = tree_recording();
    let at = over_title(&rt, WEB_ENTRY);
    with_ctrl(&mut rt, |rt| click(rt, at, 1));
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert_eq!(*opened.borrow(), [WEB_ENTRY_ADDRESS]);
}

#[test]
fn enter_or_space_on_a_web_address_entry_asks() {
    for k in [Key::Enter, Key::Text(" ".into())] {
        let (mut rt, opened) = tree_recording();
        click_entry(&mut rt, "3 Conclusions");
        press_key(&mut rt, Key::Down);
        assert!(!dialog_open(&rt), "moving onto it doesn't ask");
        press_key(&mut rt, k.clone());
        assert!(dialog_open(&rt), "{k:?} asks");
        assert!(opened.borrow().is_empty());
        press_key(&mut rt, Key::Escape);
        assert!(!dialog_open(&rt));
        assert!(opened.borrow().is_empty(), "Esc opened nothing");
    }
}

#[test]
fn moving_onto_a_web_address_entry_with_the_keys_opens_nothing_and_doesnt_jump() {
    let (mut rt, opened) = tree_recording();
    click_entry(&mut rt, "3 Conclusions");
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"));
    press_key(&mut rt, Key::Up);
    press_key(&mut rt, Key::End);
    press_key(&mut rt, Key::Home);
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.per_doc.outline.cursor(), Some("2.1"));
    assert!(!dialog_open(&rt));
    assert!(opened.borrow().is_empty());
    assert_ne!(rt.state.scroll.get(), scroll, "Home jumped");
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3", "and End didn't jump from there");
}

#[test]
fn resting_on_a_web_address_entry_shows_its_address_and_how_to_open_it_at_once() {
    let mut rt = app();
    open_outline(&mut rt);
    let at = over_title(&rt, WEB_ENTRY);
    let tooltip = Some(format!("{WEB_ENTRY}\n{WEB_ENTRY_ADDRESS}\nCtrl+click to open"));
    assert_eq!(tooltip_at(&mut rt, at), tooltip, "the title, then the address");
    let at = over_title(&rt, "3 Conclusions");
    assert_eq!(tooltip_at(&mut rt, at), None, "an entry that fits and leads to a place has none");
    // Cut off in a narrow sidebar, the title is still there in full.
    drag_grip(&mut rt, -80.0);
    let [x, y, w, h] = drawn_row(&rt, WEB_ENTRY);
    for f in [0.3, 0.6, 0.95] {
        assert_eq!(tooltip_at(&mut rt, (x + w * f, y + h / 2.0)), tooltip, "at {f} of the row");
    }
}

#[test]
fn assistive_tech_activating_a_web_address_entry_asks_even_with_ctrl_held() {
    let (mut rt, opened) = tree_recording();
    let id = tree_row(&rt, WEB_ENTRY).key.expect("the row's key");
    // Ctrl stays held while the frame runs the action.
    with_ctrl(&mut rt, |rt| {
        assert!(rt.accessibility_action(&id, rune::accesskit::Action::Click, None));
        settle(rt);
    });
    assert!(dialog_open(&rt), "it asks");
    assert!(opened.borrow().is_empty());
}

#[test]
fn enter_or_space_on_a_web_address_entry_with_entries_under_it_asks_too() {
    for k in [Key::Enter, Key::Text(" ".into())] {
        let (mut rt, opened) = tree_recording();
        let site = pdfcore::Action::Open(WebAddress::new(WEB_ENTRY_ADDRESS).unwrap());
        let child = pdfcore::OutlineEntry { title: "Under it".into(), open: false, action: None, children: Vec::new() };
        let entry =
            pdfcore::OutlineEntry { title: "A site".into(), open: true, action: Some(site), children: vec![child] };
        rt.update(|s, _| s.per_doc.outline = crate::outline::tree(vec![entry]));
        settle(&mut rt);
        click_entry(&mut rt, "Under it");
        press_key(&mut rt, Key::Up);
        assert!(!dialog_open(&rt), "moving onto it doesn't ask");
        press_key(&mut rt, k.clone());
        assert!(dialog_open(&rt), "{k:?} asks");
        assert_eq!(tree_rows(&rt), ["A site", "Under it"], "{k:?} doesn't close it");
        assert!(opened.borrow().is_empty());
    }
}
