//! App tests for links within the document: where a click on one lands, its cursor, tooltip and name for
//! assistive technology, and the drags and presses that don't follow it (web links: `web_links`).

use super::*;

/// To page 2, by name, over the end of one line and the start of the next.
const ACROSS_TWO_LINES: usize = 4;

#[test]
fn a_click_on_a_link_to_a_page_lands_at_its_top_with_the_zoom_unchanged() {
    let mut rt = app();
    let zoom = rt.state.zoom;
    click_link(&mut rt, TO_PAGE_2);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "page 2's top at the view's top: {}", below_view_top(&rt, 1, 0.0));
    assert_eq!(rt.state.zoom, zoom);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 3");
}

#[test]
fn where_links_overlap_the_one_later_in_annotation_order_takes_the_click() {
    // Over the link to page 2, one to page 3 that the page draws later, so on top. Its element
    // goes under the first link's, as a comment's will under a link drawn after it: the hit
    // test, not the stacking of elements, decides.
    let mut rt = app();
    let links = &mut rt.state.doc.as_mut().unwrap().pages[0].links;
    let on_top = pdfcore::Link {
        action: pdfcore::Action::Jump(pdfcore::Destination { page: 2, left: None, top: None }),
        order: links.iter().map(|l| l.order).max().unwrap() + 1,
        ..links[TO_PAGE_2].clone()
    };
    links.insert(0, on_top);
    settle(&mut rt);
    click_link(&mut rt, TO_PAGE_2 + 1);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
}

/// Zoomed to 200 % (wider than the window), page 1's links in view, and the view `right` points
/// right of the document's left edge; the Select tool.
fn zoomed_with_the_links_in_view(right: f32) -> Runtime<State> {
    let mut rt = app();
    for _ in 0..3 {
        command(&mut rt, '=');
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 50000.0, mid.1 + 50000.0)]);
    // The links are 361 points down page 1, which is 20 points down the document.
    drag(&mut rt, mid, &[(mid.0 - right, mid.1 - 400.0)]);
    type_key(&mut rt, "v", Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), [right, 400.0]);
    rt
}

#[test]
fn a_link_to_a_place_lands_its_top_at_the_view_top_and_keeps_a_left_edge_in_view() {
    // Page 3's left edge is 20 points right of the document's; the place is 72 points into it.
    let mut rt = zoomed_with_the_links_in_view(0.0);
    click_link(&mut rt, TO_LAST_LINE);
    assert!(
        below_view_top(&rt, 2, 92.0).abs() < 1.0,
        "92 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 92.0)
    );
    assert_eq!(rt.state.scroll.get()[0], 0.0, "the place's left edge was in view: no sideways move");
    assert_eq!(rt.state.zoom, 2.0);
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
}

#[test]
fn a_link_to_a_place_off_to_the_side_moves_the_view_just_to_its_left_edge() {
    let mut rt = zoomed_with_the_links_in_view(400.0);
    let at = over_link(&rt, TO_LAST_LINE, 0.9);
    click(&mut rt, at, 1);
    settle(&mut rt);
    let left = drawn(&rt, 2)[0] + 72.0 * rt.state.zoom - rect(&rt, "viewport")[0];
    assert!(left.abs() < 1.0, "the place's left edge at the view's left: {left}");
    assert!(below_view_top(&rt, 2, 92.0).abs() < 1.0);
}

#[test]
fn a_link_to_a_named_destination_lands_where_the_name_leads() {
    let mut rt = zoomed_with_the_links_in_view(0.0);
    click_link(&mut rt, TO_CONCLUSIONS);
    assert!(
        below_view_top(&rt, 2, 56.0).abs() < 1.0,
        "56 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 56.0)
    );
    assert_eq!(shown_text(&rt, "pageno"), "3 / 3");
}

#[test]
fn a_link_across_two_lines_is_a_link_only_on_its_words() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "a link that runs over");
    let line1 = over_glyph(&rt, 0, first + 2, 0.5);
    let (first, _) = find(&rt, 0, "two lines");
    let line2 = over_glyph(&rt, 0, first + 1, 0.5);
    let (first, _) = find(&rt, 0, "Plain words first");
    let before = over_glyph(&rt, 0, first + 1, 0.5);
    // Under the first line's link words, above the second line's plain ones: page 1's link
    // quads end 435 points down and start again at 440.
    let line1_x = link_quad(&rt, ACROSS_TWO_LINES, 0).center().x;
    let gap = over_page(&rt, 0, line1_x as f32, 437.5);

    assert_eq!(cursor_at(&mut rt, line1), Cursor::Pointer, "the first line's link words");
    assert_eq!(cursor_at(&mut rt, line2), Cursor::Pointer, "the second line's");
    assert_eq!(cursor_at(&mut rt, before), Cursor::Text, "the first line's words before the link");
    assert_eq!(cursor_at(&mut rt, gap), Cursor::Default, "between the lines: the arrow, as off text and links");
    assert_eq!(tooltip_at(&mut rt, gap), None, "no tooltip between the lines");
    assert_eq!(tooltip_at(&mut rt, line2).as_deref(), Some("Page 2"), "the second line's tooltip");

    let scroll = rt.state.scroll.get();
    for at in [gap, before] {
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(rt.state.scroll.get(), scroll, "a click off the words follows nothing");
    }
    rt.pointer_move(line2.0, line2.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, line2, 1);
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "the second line follows it: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn links_the_viewer_doesnt_follow_look_and_act_like_plain_page() {
    // Into another file, starting a program, and to a name the document doesn't have.
    let mut rt = app();
    for words in ["A link to another file.", "A link that starts a program.", "A link to a place that isn't there."] {
        let (first, _) = find(&rt, 0, words);
        let at = over_glyph(&rt, 0, first + 3, 0.5);
        assert_eq!(cursor_at(&mut rt, at), Cursor::Text, "{words}: the I-beam, as over other words");
        assert_eq!(tooltip_at(&mut rt, at), None, "{words}: no tooltip");
        let scroll = rt.state.scroll.get();
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert_eq!(rt.state.scroll.get(), scroll, "{words}: a click goes nowhere");
    }
}

#[test]
fn in_single_page_a_link_turns_to_its_page() {
    let mut rt = single_page();
    click_link(&mut rt, TO_PAGE_2_AT_92);
    assert_eq!(shown_page(&rt), 1);
}

#[test]
fn in_single_page_zoomed_in_a_link_with_the_hand_tool_lands_at_its_place() {
    let mut rt = single_page_zoomed_in();
    assert_eq!(rt.state.tool, Tool::Hand);
    // Page 1's links in view: 361 points down the page, which is 20 points down the document.
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 50000.0, mid.1 + 50000.0)]);
    drag(&mut rt, mid, &[(mid.0, mid.1 - 400.0)]);
    settle(&mut rt);
    click_link(&mut rt, TO_LAST_LINE);
    assert_eq!(shown_page(&rt), 2);
    assert!(
        below_view_top(&rt, 2, 92.0).abs() < 1.0,
        "92 points down page 3 at the view's top: {}",
        below_view_top(&rt, 2, 92.0)
    );
    assert_eq!(rt.state.zoom, 2.0);
}

#[test]
fn a_select_drag_that_starts_on_a_link_selects_its_words_and_follows_nothing() {
    let mut rt = app();
    let (first, n) = find(&rt, 0, "Go to the second page.");
    let from = over_glyph(&rt, 0, first, 0.1);
    let to = over_glyph(&rt, 0, first + n - 1, 0.9);
    let scroll = rt.state.scroll.get();
    drag(&mut rt, from, &[((from.0 + to.0) / 2.0, to.1), to]);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll, "no jump");
    assert_eq!(copied(&mut rt), "Go to the second page.");
}

#[test]
fn a_hand_drag_that_starts_on_a_link_pans() {
    let mut rt = app();
    type_key(&mut rt, "h", Mods::default());
    let before = drawn(&rt, 0);
    let from = over_link(&rt, TO_PAGE_2, 0.5);
    drag(&mut rt, from, &[(from.0, from.1 - 50.0), (from.0, from.1 - 200.0)]);
    settle(&mut rt);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 200.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
}

#[test]
fn a_middle_drag_on_a_link_pans() {
    let mut rt = app();
    let before = drawn(&rt, 0);
    let from = over_link(&rt, TO_PAGE_2, 0.5);
    middle_drag(&mut rt, from, &[(from.0, from.1 - 50.0), (from.0, from.1 - 200.0)]);
    settle(&mut rt);
    let after = drawn(&rt, 0);
    assert!((after[1] - (before[1] - 200.0)).abs() < 0.5, "page moved up with the pointer: {before:?} -> {after:?}");
}

#[test]
fn a_middle_click_or_a_right_click_on_a_link_does_nothing() {
    let mut rt = app();
    let at = over_link(&rt, TO_PAGE_2, 0.5);
    let scroll = rt.state.scroll.get();
    middle_drag(&mut rt, at, &[]);
    rt.button_down(at.0, at.1, PointerButton::Secondary);
    rt.button_up(at.0, at.1, PointerButton::Secondary);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll);
}

#[test]
fn following_a_link_keeps_the_selection_with_either_tool_and_with_ctrl() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "template");
    let word = over_glyph(&rt, 0, first + 2, 0.5);
    click(&mut rt, word, 2);
    for (tool, mods) in
        [("v", Mods::default()), ("h", Mods::default()), ("v", Mods { ctrl: true, cmd: true, ..Mods::default() })]
    {
        type_key(&mut rt, tool, Mods::default());
        rt.physical_input(rune::PhysicalInput::Modifiers(mods));
        click_link(&mut rt, TO_PAGE_2);
        rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
        assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "followed with {tool}, {mods:?}");
        assert_eq!(copied(&mut rt), "template", "with {tool}, {mods:?}");
        key(&mut rt, Key::Home);
        settle(&mut rt);
    }
}

#[test]
fn the_pointing_hand_shows_over_links_with_either_tool_ahead_of_the_i_beam() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "Go to the second page.");
    let on_words = over_glyph(&rt, 0, first + 1, 0.5);
    let (first, _) = find(&rt, 0, "first column");
    let elsewhere = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, on_words), Cursor::Pointer, "Select tool, on the link's words");
    assert_eq!(cursor_at(&mut rt, elsewhere), Cursor::Text, "Select tool, other words");
    // The link's area reaches past its words, onto blank paper.
    let past_words = over_link(&rt, TO_PAGE_2, 0.97);
    assert_eq!(cursor_at(&mut rt, past_words), Cursor::Pointer, "Select tool, past the words");
    type_key(&mut rt, "h", Mods::default());
    assert_eq!(cursor_at(&mut rt, on_words), Cursor::Pointer, "Hand tool");
    assert_eq!(cursor_at(&mut rt, elsewhere), Cursor::Grab, "Hand tool, elsewhere");
}

#[test]
fn no_pointing_hand_while_a_drag_or_a_pan_passes_over_a_link() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "The left column ends with this line.");
    let from = over_glyph(&rt, 0, first, 0.5);
    let link = over_link(&rt, TO_PAGE_2, 0.5);
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    assert_eq!(cursor_at(&mut rt, link), Cursor::Text, "selecting");
    rt.pointer_up(link.0, link.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Pointer, "after the release");

    type_key(&mut rt, "h", Mods::default());
    let link = over_link(&rt, TO_PAGE_2, 0.5);
    rt.pointer_move(link.0, link.1);
    rt.pointer_down(link.0, link.1);
    assert_eq!(cursor_at(&mut rt, (link.0, link.1 - 30.0)), Cursor::Grabbing, "panning from the link");
    let over_again = over_link(&rt, TO_PAGE_2, 0.5);
    assert_eq!(cursor_at(&mut rt, over_again), Cursor::Grabbing, "panning back over it");
    rt.pointer_up(over_again.0, over_again.1);
    rt.frame(1.0 / 60.0);
}

#[test]
fn resting_on_a_link_shows_the_page_it_leads_to() {
    let mut rt = app();
    for (k, tip) in [(TO_PAGE_2, "Page 2"), (TO_LAST_LINE, "Page 3")] {
        let at = over_link(&rt, k, 0.5);
        rt.pointer_move(at.0, at.1);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(tip), "resting on link {k}");
    }
}

#[test]
fn assistive_tech_sees_links_named_by_their_page_and_can_follow_them() {
    let mut rt = app();
    let tree = rt.accessibility_tree();
    let links: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::Link)
        .map(|(_, n)| n.label().unwrap_or_default().to_string())
        .collect();
    // The link across two lines once; the links the viewer doesn't follow not at all; web
    // links by their address.
    let want = [
        "Link to page 2",
        "Link to page 3",
        "Link to page 2",
        "Link to page 3",
        "Link to page 2",
        WEB_ADDRESS,
        "mailto:someone@example.com",
        "Link to page 1",
    ];
    assert_eq!(links, want, "page 1's, then page 3's");
    assert!(rt.accessibility_action("link0-0-0", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "followed: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn a_press_on_a_link_canceled_with_esc_follows_nothing_and_assistive_tech_still_can() {
    let mut rt = app();
    let at = over_link(&rt, TO_PAGE_2, 0.5);
    let scroll = rt.state.scroll.get();
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.frame(1.0 / 60.0);
    rt.physical_input(rune::PhysicalInput::Key {
        key: rune::PhysicalKeyCode::Escape,
        mods: Mods::default(),
        pressed: true,
        repeat: false,
        text: None,
        consumed_mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), scroll, "canceled: no jump");
    assert!(rt.accessibility_action("link0-0-0", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert!(below_view_top(&rt, 1, 0.0).abs() < 1.0, "assistive tech follows it: {}", below_view_top(&rt, 1, 0.0));
}

#[test]
fn in_single_page_a_drag_from_a_link_selects_and_the_pointing_hand_shows_over_it() {
    let mut rt = single_page();
    let (first, n) = find(&rt, 0, "Go to the second page.");
    let from = over_glyph(&rt, 0, first, 0.1);
    let to = over_glyph(&rt, 0, first + n - 1, 0.9);
    assert_eq!(cursor_at(&mut rt, from), Cursor::Pointer);
    drag(&mut rt, from, &[((from.0 + to.0) / 2.0, to.1), to]);
    settle(&mut rt);
    assert_eq!(shown_page(&rt), 0, "no page turn");
    assert_eq!(copied(&mut rt), "Go to the second page.");
}

#[test]
fn a_link_on_a_page_turned_sideways_lands_on_its_page() {
    let mut rt = app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    let (first, _) = find(&rt, 2, "Back to the first page.");
    let at = over_glyph(&rt, 2, first + 2, 0.5);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(below_view_top(&rt, 0, 0.0).abs() < 1.0, "page 1's top at the view's top: {}", below_view_top(&rt, 0, 0.0));
    assert_eq!(shown_text(&rt, "pageno"), "1 / 3");
}
