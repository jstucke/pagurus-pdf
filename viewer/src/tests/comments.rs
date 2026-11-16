//! App tests for comments (see the glossary), on the comments document: page 1 has a note by
//! Anna (with a reply that isn't drawn), a highlight over two lines, an underline and a
//! strike-out, a plain highlight without text, a note by Zoë in five lines, a note without an
//! author and a hidden note; page 2, turned sideways, a highlight.

use super::*;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Page 1's comments that react, by their index among them.
const ANNAS_NOTE: usize = 0;
const TWO_LINE_HIGHLIGHT: usize = 1;
const UNDERLINE: usize = 2;
const STRIKE_OUT: usize = 3;
const ZOES_NOTE: usize = 4;
const NOTE_WITHOUT_AUTHOR: usize = 5;

/// The viewer on the comments document.
fn comments_app() -> Runtime<State> {
    app_on(COMMENTS)
}

/// The bounds of quad `q` of page `page`'s comment `k`, in page points.
fn comment_quad(rt: &Runtime<State>, page: usize, k: usize, q: usize) -> pdfcore::Rect {
    rt.state.doc.as_ref().unwrap().pages[page].comments[k].area[q].bounds()
}

/// Window point in the middle of quad `q` of page `page`'s comment `k`.
fn over_comment(rt: &Runtime<State>, page: usize, k: usize, q: usize) -> (f32, f32) {
    let r = comment_quad(rt, page, k, q);
    over_page(rt, page, ((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

/// Points on page 1's comments that don't react, in page points (y down): the reply's icon, the
/// plain highlight's words and the hidden note.
const INERT: [(&str, f32, f32); 3] = [("the reply", 550.0, 108.0), ("the plain highlight", 115.0, 199.0), ("the hidden note", 160.0, 234.0)];

#[test]
fn the_pointing_hand_shows_over_comments_that_react_with_either_tool() {
    let mut rt = comments_app();
    for tool in ["v", "h"] {
        type_key(&mut rt, tool, Mods::default());
        for k in [ANNAS_NOTE, TWO_LINE_HIGHLIGHT, UNDERLINE, STRIKE_OUT, ZOES_NOTE, NOTE_WITHOUT_AUTHOR] {
            for q in 0..rt.state.doc.as_ref().unwrap().pages[0].comments[k].area.len() {
                let at = over_comment(&rt, 0, k, q);
                assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "comment {k}, quad {q}, tool {tool}");
            }
        }
    }
}

#[test]
fn comments_without_text_hidden_ones_and_replies_are_just_page() {
    let mut rt = comments_app();
    for (what, x, y) in INERT {
        let at = over_page(&rt, 0, x, y);
        assert_ne!(cursor_at(&mut rt, at), Cursor::Pointer, "{what}");
    }
    // Inside the two-line highlight's /Rect but off its words: the rest of its second line.
    let at = over_page(&rt, 0, 250.0, 152.0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Text, "the second line after the highlight");
}

/// The tooltip after resting on `at` for a second.
fn tooltip_at(rt: &mut Runtime<State>, at: (f32, f32)) -> Option<String> {
    rt.pointer_move(at.0, at.1);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    rt.help_tooltip().map(|(text, _)| text.to_string())
}

#[test]
fn resting_on_a_comment_shows_who_wrote_it_when_and_the_start_of_its_text() {
    let mut rt = comments_app();
    let tip = |rt: &mut Runtime<State>, k: usize| {
        let at = over_comment(rt, 0, k, 0);
        tooltip_at(rt, at).unwrap_or_else(|| panic!("a tooltip on comment {k}"))
    };
    assert_eq!(tip(&mut rt, ANNAS_NOTE), "Anna · 2026-11-16 14:03\nPlease check this sentence.");
    assert_eq!(tip(&mut rt, NOTE_WITHOUT_AUTHOR), "2026-11-14\nNobody signed this one.", "no author: the date alone");
    assert_eq!(tip(&mut rt, ZOES_NOTE), "Zoë · 2026-11-15 09:30\nFirst, the numbers on page 2.\nSecond, the chart.\nThird, the summary.…");
    let long = tip(&mut rt, TWO_LINE_HIGHLIGHT);
    let text = long.strip_prefix("Ben · 2026-11-16 14:30\n").expect("Ben's byline first");
    assert!(text.starts_with("This highlight runs over two lines") && text.ends_with('…'), "{text}");
    assert!((250..=301).contains(&text.chars().count()), "about 300 characters: {}", text.chars().count());
}

/// Clicks page `page`'s comment `k` in the middle of its first quad, and lets the view settle.
fn click_comment(rt: &mut Runtime<State>, page: usize, k: usize) {
    let at = over_comment(rt, page, k, 0);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    click(rt, at, 1);
    settle(rt);
}

/// The comment card's byline and text, if it shows.
fn card(rt: &Runtime<State>) -> Option<(String, String)> {
    rt.presented("card")?;
    Some((shown_text(rt, "card-byline"), shown_text(rt, "card-text")))
}

#[test]
fn a_click_on_a_comment_opens_its_card_with_its_whole_text() {
    let mut rt = comments_app();
    assert_eq!(card(&rt), None, "every card starts closed");
    click_comment(&mut rt, 0, ZOES_NOTE);
    let text = "First, the numbers on page 2.\nSecond, the chart.\nThird, the summary.\nFourth, the appendix.\nFifth, the references.";
    assert_eq!(card(&rt), Some(("Zoë · 2026-11-15 09:30".into(), text.into())));
    click_comment(&mut rt, 0, TWO_LINE_HIGHLIGHT);
    let (byline, text) = card(&rt).expect("the highlight's card");
    assert_eq!(byline, "Ben · 2026-11-16 14:30");
    assert!(text.starts_with("This highlight runs over two lines") && text.ends_with("The end."), "all of it: {text}");
}

#[test]
fn the_card_opens_on_its_comments_right_or_its_left_when_there_is_no_room() {
    let mut rt = comments_app();
    let note = |rt: &Runtime<State>, k: usize| rt.presented(&format!("comment0-{k}-0")).expect("the note drawn").0;
    // Zoë's note is at the page's left margin.
    click_comment(&mut rt, 0, ZOES_NOTE);
    let (n, c) = (note(&rt, ZOES_NOTE), rt.presented("card").expect("the card drawn").0);
    assert!(c[0] >= n[0] + n[2], "right of the note: {c:?} {n:?}");
    assert!((c[1] - n[1]).abs() < 13.0, "level with its top: {c:?} {n:?}");
    // Anna's is too far right for the card to fit beside it there.
    click_comment(&mut rt, 0, ANNAS_NOTE);
    let (n, c) = (note(&rt, ANNAS_NOTE), rt.presented("card").expect("the card drawn").0);
    assert!(c[0] + c[2] <= n[0], "left of the note: {c:?} {n:?}");
}

#[test]
fn the_card_closes_with_its_close_button_esc_or_a_press_on_a_page() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ANNAS_NOTE);
    click_on(&mut rt, "card-close");
    settle(&mut rt);
    assert_eq!(card(&rt), None, "the close button");

    click_comment(&mut rt, 0, ANNAS_NOTE);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "Esc");

    click_comment(&mut rt, 0, ANNAS_NOTE);
    for part in ["card-text", "card-byline"] {
        click_on(&mut rt, part);
        settle(&mut rt);
        assert!(card(&rt).is_some(), "a press on the card ({part}) keeps it");
    }
    let page = over_page(&rt, 0, 300.0, 400.0);
    click(&mut rt, page, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a press on the page");
}

#[test]
fn esc_closes_the_card_before_it_clears_the_selection() {
    let mut rt = comments_app();
    command(&mut rt, 'a');
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(rt.state.sel.is_some(), "a click on a comment leaves the selection");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(card(&rt), None);
    assert!(rt.state.sel.is_some(), "the first Esc only closes the card");
    key(&mut rt, Key::Escape);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sel.is_none());
}

#[test]
fn a_drag_from_a_highlight_selects_with_the_select_tool_and_pans_with_the_hand() {
    let mut rt = comments_app();
    // From the highlight's second line to the end of that line.
    let from = over_comment(&rt, 0, TWO_LINE_HIGHLIGHT, 1);
    let to = over_page(&rt, 0, 290.0, 154.0);
    drag(&mut rt, from, &[(from.0 + 20.0, from.1), to]);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a drag opens nothing");
    let selected = copied(&mut rt);
    assert!(selected.contains("start of the next one, with a"), "selected: {selected:?}");

    type_key(&mut rt, "h", Mods::default());
    let scroll = rt.state.scroll.get();
    let from = over_comment(&rt, 0, TWO_LINE_HIGHLIGHT, 1);
    drag(&mut rt, from, &[(from.0, from.1 - 40.0), (from.0, from.1 - 80.0)]);
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > scroll[1], "panned: {:?} -> {:?}", scroll, rt.state.scroll.get());
    assert_eq!(card(&rt), None);
}

#[test]
fn a_comment_on_a_page_turned_sideways_reacts_where_it_shows() {
    let mut rt = comments_app();
    key(&mut rt, Key::End);
    settle(&mut rt);
    let at = over_comment(&rt, 1, 0, 0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click_comment(&mut rt, 1, 0);
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 14:20".into(), "Sideways, and still here.".into())));
}

#[test]
fn assistive_tech_finds_comments_by_kind_and_author_and_opens_their_cards() {
    let mut rt = comments_app();
    let tree = rt.accessibility_tree();
    let buttons: Vec<(String, String)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == rune::accesskit::Role::Button && n.description().is_some())
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.description().unwrap_or_default().to_string()))
        .collect();
    let names: Vec<&str> = buttons.iter().map(|(name, _)| name.as_str()).collect();
    // The highlight across two lines once; page 2's highlight too, as it's near the view.
    let want = ["Note by Anna", "Highlight by Ben", "Underline by Anna", "Strike-out by Ben", "Note by Zoë", "Note", "Highlight by Anna"];
    assert_eq!(names, want);
    assert_eq!(buttons[0].1, "Please check this sentence.");

    assert!(rt.accessibility_action("comment0-0-0", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 14:03".into(), "Please check this sentence.".into())));
    let tree = rt.accessibility_tree();
    let group = tree.nodes.iter().find(|(_, n)| n.role() == rune::accesskit::Role::Group && n.label() == Some("Note by Anna"));
    assert!(group.is_some(), "the card is a group named after its comment");
    let close = tree.nodes.iter().any(|(_, n)| n.role() == rune::accesskit::Role::Button && n.label() == Some("Close"));
    assert!(close, "with its close button");
}

#[test]
fn a_card_taller_than_the_window_stays_inside_it_and_scrolls() {
    let mut rt = comments_app();
    let long: Vec<String> = (1..=200).map(|i| format!("Line {i}")).collect();
    rt.state.doc.as_mut().unwrap().pages[0].comments[ZOES_NOTE].text = long.join("\n");
    click_comment(&mut rt, 0, ZOES_NOTE);
    let card = rt.presented("card-surface").expect("the card drawn").0;
    assert!(card[1] >= 0.0 && card[1] + card[3] <= WINDOW.1, "inside the window: {card:?}");
    let text = rt.presented("card-text").expect("its text laid out").0;
    assert!(text[3] > card[3], "the text runs on, to scroll to: {text:?} in {card:?}");
}

#[test]
fn a_card_without_an_author_or_a_date_has_just_its_close_button_on_top() {
    let mut rt = comments_app();
    let c = &mut rt.state.doc.as_mut().unwrap().pages[0].comments[NOTE_WITHOUT_AUTHOR];
    c.date = None;
    click_comment(&mut rt, 0, NOTE_WITHOUT_AUTHOR);
    assert!(rt.presented("card-close").is_some());
    assert!(rt.presented("card-byline").is_none(), "no empty byline");
    assert_eq!(shown_text(&rt, "card-text"), "Nobody signed this one.");
}

#[test]
fn a_middle_drag_on_a_comment_pans_and_a_right_click_does_nothing() {
    let mut rt = comments_app();
    let scroll = rt.state.scroll.get();
    let from = over_comment(&rt, 0, TWO_LINE_HIGHLIGHT, 1);
    middle_drag(&mut rt, from, &[(from.0, from.1 - 40.0), (from.0, from.1 - 80.0)]);
    settle(&mut rt);
    assert!(rt.state.scroll.get()[1] > scroll[1], "panned: {:?} -> {:?}", scroll, rt.state.scroll.get());
    assert_eq!(card(&rt), None, "a middle drag opens nothing");

    let at = over_comment(&rt, 0, ANNAS_NOTE, 0);
    rt.pointer_move(at.0, at.1);
    rt.button_down(at.0, at.1, PointerButton::Secondary);
    rt.button_up(at.0, at.1, PointerButton::Secondary);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a right-click opens nothing");
}
