//! App tests for comments (see the glossary), on the comments document: page 1 has a note by
//! Anna (with a reply that isn't drawn), a highlight over two lines, an underline and a
//! strike-out, a plain highlight without text, a note by Zoë in five lines, a note without an
//! author and a hidden note, then a link to page 2 with a highlight drawn over its middle and a
//! highlight with a link to page 3 drawn over its middle, a text box without replies and one with
//! a reply, a highlight grouped with a note, three drawings with text: a red circle around a
//! paragraph, an ink stroke and a filled square, and two attachments, one with a size and a
//! text, one with just its name, a stamp, an inserted text, a replaced text (a struck-out word)
//! and a dimension line with leader lines;
//! page 2, turned sideways, a highlight. Anna's note
//! has two replies (one answering the other) and review states.
//! Pages 3 to 6 make the document long. Its outline has one entry, leading to page 1.

use super::*;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Page 1's comments that react, by their index among them.
const ANNAS_NOTE: usize = 0;
const TWO_LINE_HIGHLIGHT: usize = 1;
const UNDERLINE: usize = 2;
const STRIKE_OUT: usize = 3;
/// Anna's highlight without text.
const PLAIN_HIGHLIGHT: usize = 4;
const ZOES_NOTE: usize = 5;
const NOTE_WITHOUT_AUTHOR: usize = 6;
const HIGHLIGHT_OVER_A_LINK: usize = 7;
const HIGHLIGHT_UNDER_A_LINK: usize = 8;
/// Anna's text box, without replies.
const TEXT_BOX: usize = 9;
const TEXT_BOX_WITH_A_REPLY: usize = 10;
/// The highlight heading a group with a note: its area's second quad is the note's.
const GROUPED_HIGHLIGHT: usize = 11;
/// Anna's attachment carrying a budget, with its size and a text.
const ATTACHMENT_BUDGET: usize = 15;
/// Ben's attachment carrying notes, with just their name.
const ATTACHMENT_NOTES: usize = 16;
/// Ben's "Approved" stamp.
const STAMP: usize = 17;
/// Anna's inserted text, where something goes in.
const INSERTED_TEXT: usize = 18;
/// Anna's replaced text, "fourteen" for "twelve": its area's first quad is its caret, the second
/// the struck-out word.
const REPLACED_TEXT: usize = 19;

/// The key of element `e` of page `page`'s comment `k` (by its index among the comments that
/// react).
pub(super) fn comment_key(rt: &Runtime<State>, page: usize, k: usize, e: usize) -> String {
    let order = rt.state.doc.as_ref().unwrap().pages[page].comments[k].order;
    crate::comments::element_key(crate::comments::CommentId { page, order }, e)
}

/// The viewer on the comments document.
fn comments_app() -> Runtime<State> {
    app_on(COMMENTS)
}

/// The bounds of element `e` of page `page`'s comment `k` (a quad of its words, or its rect),
/// in page points.
fn element_bounds(rt: &Runtime<State>, page: usize, k: usize, e: usize) -> pdfcore::Rect {
    rt.state.comment_boxes(&rt.state.doc.as_ref().unwrap().pages[page].comments[k])[e]
}

/// Window point in the middle of element `e` of page `page`'s comment `k`.
pub(super) fn over_comment(rt: &Runtime<State>, page: usize, k: usize, e: usize) -> (f32, f32) {
    let r = element_bounds(rt, page, k, e);
    over_page(rt, page, ((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

/// Points on page 1's comments that don't react, in page points (y down): the reply's icon and
/// the hidden note.
const INERT: [(&str, f32, f32); 2] = [("the reply", 550.0, 108.0), ("the hidden note", 160.0, 234.0)];

#[test]
fn the_pointing_hand_shows_over_comments_that_react_with_either_tool() {
    let mut rt = comments_app();
    for tool in ["v", "h"] {
        type_key(&mut rt, tool, Mods::default());
        for k in
            [ANNAS_NOTE, TWO_LINE_HIGHLIGHT, UNDERLINE, STRIKE_OUT, PLAIN_HIGHLIGHT, ZOES_NOTE, NOTE_WITHOUT_AUTHOR]
        {
            for e in 0..rt.state.comment_boxes(&rt.state.doc.as_ref().unwrap().pages[0].comments[k]).len() {
                let at = over_comment(&rt, 0, k, e);
                assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "comment {k}, element {e}, tool {tool}");
            }
        }
    }
}

#[test]
fn hidden_comments_and_replies_are_just_page() {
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
pub(super) fn tooltip_at(rt: &mut Runtime<State>, at: (f32, f32)) -> Option<String> {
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
    assert_eq!(tip(&mut rt, ANNAS_NOTE), "Anna · 2026-11-16 14:03\nPlease check this sentence.\n2 replies");
    assert_eq!(tip(&mut rt, NOTE_WITHOUT_AUTHOR), "2026-11-14\nNobody signed this one.", "no author: the date alone");
    assert_eq!(
        tip(&mut rt, ZOES_NOTE),
        "Zoë · 2026-11-15 09:30\nFirst, the numbers on page 2.\nSecond, the chart.\nThird, the summary.…"
    );
    let long = tip(&mut rt, TWO_LINE_HIGHLIGHT);
    let text = long.strip_prefix("Ben · 2026-11-16 14:30\n").expect("Ben's byline first");
    assert!(text.starts_with("This highlight runs over two lines") && text.ends_with('…'), "{text}");
    assert!((250..=301).contains(&text.chars().count()), "about 300 characters: {}", text.chars().count());
}

/// Clicks page `page`'s comment `k` in the middle of its first quad, and lets the view settle.
pub(super) fn click_comment(rt: &mut Runtime<State>, page: usize, k: usize) {
    let at = over_comment(rt, page, k, 0);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    click(rt, at, 1);
    settle(rt);
}

/// The comment card's byline and text, if it shows.
pub(super) fn card(rt: &Runtime<State>) -> Option<(String, String)> {
    rt.presented("card")?;
    Some((shown_text(rt, "card-byline"), card_text(rt).expect("the card's text")))
}

/// A click on the open card's header, which takes focus from its text field: keys go to the
/// document again.
pub(super) fn leave_card_text(rt: &mut Runtime<State>) {
    click_on(rt, "card-header");
    settle(rt);
    assert!(!rt.state.per_doc.card_text.focused, "the field gave up focus");
}

/// The text in the open card: in its field (its editor, keyed `input` by rune-kit, inside
/// `card-text`), or as text to select on a read-only document; None if it has neither.
pub(super) fn card_text(rt: &Runtime<State>) -> Option<String> {
    let elements = rt.elements();
    let at = elements.iter().position(|e| e.key.as_deref() == Some("card-text"))?;
    let e = &elements[at];
    if e.role != "textbox" {
        return e.text.clone();
    }
    elements[at..].iter().find(|e| e.key.as_deref() == Some("input")).map(|e| e.text.clone().unwrap_or_default())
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
    let note = |rt: &Runtime<State>, k: usize| rt.presented(&comment_key(rt, 0, k, 0)).expect("the note drawn").0;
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
    let page = over_page(&rt, 0, 450.0, 400.0);
    assert!(!on_card(&rt, page), "below the card");
    click(&mut rt, page, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a press on the page");
}

#[test]
fn esc_closes_the_card_before_it_clears_the_selection() {
    let mut rt = comments_app();
    command(&mut rt, 'a');
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(rt.state.per_doc.sel.is_some(), "a click on a comment leaves the selection");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(card(&rt), None);
    assert!(rt.state.per_doc.sel.is_some(), "the first Esc only closes the card");
    key(&mut rt, Key::Escape);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.per_doc.sel.is_none());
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
    key(&mut rt, Key::Right);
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
        .filter(|(_, n)| n.author_id().is_some_and(|k| k.starts_with("comment")))
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.description().unwrap_or_default().to_string()))
        .collect();
    let names: Vec<&str> = buttons.iter().map(|(name, _)| name.as_str()).collect();
    // The highlight across two lines once; page 2's highlight too, as it's near the view. Those
    // without text (the plain highlight) read their tooltip after their names.
    let want = [
        "Note by Anna",
        "Highlight by Ben",
        "Underline by Anna",
        "Strike-out by Ben",
        "Highlight by Anna",
        "Note by Zoë",
        "Note",
        "Highlight by Ben",
        "Highlight by Anna",
        "Text box by Anna",
        "Text box by Ben",
        "Highlight by Anna",
        "Oval by Ben",
        "Freehand drawing by Anna",
        "Rectangle by Ben",
        "Attachment by Anna",
        "Attachment by Ben",
        "Stamp by Ben",
        "Inserted text by Anna",
        "Replaced text by Anna",
        "Line by Ben",
        "Highlight by Anna",
    ];
    assert_eq!(names, want);
    assert_eq!(buttons[0].1, "Please check this sentence.");

    assert!(rt.accessibility_action(&comment_key(&rt, 0, ANNAS_NOTE, 0), rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 14:03".into(), "Please check this sentence.".into())));
    let tree = rt.accessibility_tree();
    assert!(card_group(&tree, "Note by Anna").is_some(), "the card is a group named after its comment");
    let close = tree.nodes.iter().any(|(_, n)| n.role() == rune::accesskit::Role::Button && n.label() == Some("Close"));
    assert!(close, "with its close button");
}

#[test]
fn a_card_taller_than_the_window_stays_inside_it_and_scrolls() {
    let mut rt = comments_app();
    let long: Vec<String> = (1..=200).map(|i| format!("Line {i}")).collect();
    rt.state.doc.as_mut().unwrap().pages[0].comments[ZOES_NOTE].text = Some(long.join("\n"));
    click_comment(&mut rt, 0, ZOES_NOTE);
    let card = rt.presented("card-surface").expect("the card drawn").0;
    assert!(card[1] >= 0.0 && card[1] + card[3] <= WINDOW.1, "inside the window: {card:?}");
    // Its field shows a dozen lines, and scrolls through the rest.
    let field = rt.presented("card-text").expect("its field laid out").0;
    let elements = rt.elements();
    let field_at = elements.iter().position(|e| e.key.as_deref() == Some("card-text")).unwrap();
    let text = elements[field_at..].iter().find(|e| e.key.as_deref() == Some("input")).expect("its text laid out").rect;
    assert!(field[3] < card[3] && text[3] > 10.0 * field[3], "the text runs on, to scroll to: {text:?} in {field:?}");
    // Where comments can't change, its text is in the card, which scrolls.
    rt.state.doc.as_mut().unwrap().restrictions =
        pdfcore::EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false };
    leave_card_text(&mut rt);
    let card = rt.presented("card-surface").expect("the card drawn").0;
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
    assert_eq!(card_text(&rt).as_deref(), Some("Nobody signed this one."));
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

/// Page 1's comment `k`'s first element and the card, where they're drawn, asserting the card
/// is on the comment's right and level with its top.
fn card_beside(rt: &Runtime<State>, k: usize, when: &str) -> ([f32; 4], [f32; 4]) {
    let comment = rt.presented(&comment_key(rt, 0, k, 0)).unwrap_or_else(|| panic!("{when}: comment {k} drawn")).0;
    let card = rt.presented("card").unwrap_or_else(|| panic!("{when}: the card drawn")).0;
    let right = comment[0] + comment[2];
    assert!(card[0] >= right && card[0] - right < 20.0, "{when}: right of the comment: {card:?} {comment:?}");
    assert!((card[1] - comment[1]).abs() < 13.0, "{when}: level with its top: {card:?} {comment:?}");
    (comment, card)
}

/// The comment card's group in the accessibility tree `tree`, if it's named `name` (after its
/// comment: "Note by Anna").
fn card_group<'a>(
    tree: &'a rune::accesskit::TreeUpdate,
    name: &str,
) -> Option<&'a (rune::accesskit::NodeId, rune::accesskit::Node)> {
    tree.nodes.iter().find(|(_, n)| n.role() == rune::accesskit::Role::Group && n.label() == Some(name))
}

/// Whether window point `at` is on the open card.
fn on_card(rt: &Runtime<State>, at: (f32, f32)) -> bool {
    rt.presented("card").is_some_and(|([x, y, w, h], _)| (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1))
}

#[test]
fn a_click_on_another_comment_moves_the_one_card_there() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    click_comment(&mut rt, 0, UNDERLINE);
    card_beside(&rt, UNDERLINE, "moved");
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 14:10".into(), "Is this the right word?".into())));
    let cards = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("card")).count();
    assert_eq!(cards, 1, "one card at a time");
}

#[test]
fn the_card_moves_with_its_comment_as_the_view_scrolls_zooms_and_fits() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    let (n, _) = card_beside(&rt, ZOES_NOTE, "opened");
    let v = rect(&rt, "viewport");
    rt.wheel_event(WheelEvent::new(0.0, -120.0).at(v[0] + 600.0, v[1] + 600.0));
    settle(&mut rt);
    let (moved, _) = card_beside(&rt, ZOES_NOTE, "scrolled");
    assert!(moved[1] < n[1] - 50.0, "the page scrolled: {moved:?} {n:?}");
    command(&mut rt, '-');
    settle(&mut rt);
    card_beside(&rt, ZOES_NOTE, "zoomed out");
    click_on(&mut rt, "fitheight");
    settle(&mut rt);
    card_beside(&rt, ZOES_NOTE, "Fit height");
    command(&mut rt, '0');
    settle(&mut rt);
    card_beside(&rt, ZOES_NOTE, "Fit width");
}

#[test]
fn the_card_hides_while_its_comment_is_out_of_view_and_shows_again_beside_it() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    card_beside(&rt, ZOES_NOTE, "opened");
    leave_card_text(&mut rt);
    // Scrolled until the note's top is just above the view, where the card would cover the
    // toolbar: the last of it a glide after Down's handler has run.
    let v = rect(&rt, "viewport");
    let note = rt.presented(&comment_key(&rt, 0, ZOES_NOTE, 0)).unwrap().0;
    rt.wheel_event(WheelEvent::new(0.0, -(note[1] - v[1] - 40.0)).at(v[0] + 600.0, v[1] + 600.0));
    settle(&mut rt);
    card_beside(&rt, ZOES_NOTE, "near the view's top");
    key(&mut rt, Key::Down);
    settle(&mut rt);
    let note = rt.presented(&comment_key(&rt, 0, ZOES_NOTE, 0)).unwrap().0;
    assert!(note[1] < v[1] && note[1] + note[3] > v[1], "the note's top just out of view: {note:?}");
    assert!(rt.presented("card").is_none(), "hidden");
    // Far away on the last page, where page 1's comments are no longer built.
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert!(rt.presented(&comment_key(&rt, 0, ZOES_NOTE, 0)).is_none(), "page 1 is far");
    assert!(rt.presented("card").is_none(), "hidden, not at the window's corner");
    key(&mut rt, Key::Home);
    settle(&mut rt);
    card_beside(&rt, ZOES_NOTE, "back in view, still open");
}

/// Window point 28 points into the start of `r` (page 1, page points), mid-height: left of
/// what's drawn over the middle of the two overlapping pairs.
fn start_of(rt: &Runtime<State>, r: pdfcore::Rect) -> (f32, f32) {
    over_page(rt, 0, r.x0 as f32 + 28.0, ((r.y0 + r.y1) / 2.0) as f32)
}

/// Window point over the start of the link to page 2 (left of the highlight over it), asserting
/// the open card doesn't cover it.
fn over_link_to_page_2(rt: &Runtime<State>) -> (f32, f32) {
    let at = start_of(rt, rt.state.doc.as_ref().unwrap().pages[0].links[0].quads[0].bounds());
    assert!(!on_card(rt, at), "the card covers the link");
    at
}

#[test]
fn following_a_link_closes_the_card() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, UNDERLINE);
    let at = over_link_to_page_2(&rt);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 6", "followed");
    assert_eq!(card(&rt), None);
}

#[test]
fn a_page_turn_in_single_page_and_a_view_mode_change_close_the_card() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert_eq!(card(&rt), None, "into Single page");

    click_comment(&mut rt, 0, ZOES_NOTE);
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    assert!(card(&rt).is_some(), "choosing Single page again changes no view mode");
    key(&mut rt, Key::Home);
    settle(&mut rt);
    assert!(card(&rt).is_some(), "Home on page 1 turns no page");
    key(&mut rt, Key::PageDown);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a page turn");
    key(&mut rt, Key::PageUp);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "nor does it come back with its page");

    // A jump to the shown page keeps it; Back to another page closes it.
    key(&mut rt, Key::End);
    key(&mut rt, Key::Home);
    settle(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    open_outline(&mut rt);
    click_entry(&mut rt, "Comments");
    assert!(card(&rt).is_some(), "the outline's jump to page 1");
    click_on(&mut rt, "back");
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "pageno"), "6 / 6");
    assert_eq!(card(&rt), None, "Back to page 6");

    key(&mut rt, Key::Home);
    settle(&mut rt);

    click_comment(&mut rt, 0, ZOES_NOTE);
    click_on(&mut rt, "continuous");
    settle(&mut rt);
    assert_eq!(card(&rt), None, "back to Continuous");
}

#[test]
fn opening_a_document_even_by_dropping_it_onto_the_card_closes_the_card() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    let before = rt.state.doc.as_ref().unwrap().id;
    // Dropped onto the card itself.
    let at = (WINDOW.0 / 2.0, WINDOW.1 / 2.0);
    assert!(on_card(&rt, at), "the drop lands on the card");
    rt.drop_files(vec![COMMENTS.into()], Some(at));
    settle(&mut rt);
    assert_ne!(rt.state.doc.as_ref().unwrap().id, before, "opened again: {:?}", rt.state.error);
    assert_eq!(card(&rt), None, "the same document again starts with every card closed");
}

#[test]
fn a_pan_with_the_hand_tool_or_the_middle_button_closes_the_card() {
    type Gesture = fn(&mut Runtime<State>, (f32, f32), &[(f32, f32)]);
    let pan_closes_card = |rt: &mut Runtime<State>, gesture: Gesture, what: &str| {
        let before = drawn(rt, 0);
        let from = over_page(rt, 0, 500.0, 400.0);
        assert!(!on_card(rt, from), "the press lands on the page outside the card");
        gesture(rt, from, &[(from.0, from.1 - 40.0), (from.0, from.1 - 80.0)]);
        settle(rt);
        assert_eq!(card(rt), None, "{what} closes the card");
        let after = drawn(rt, 0);
        assert!(after[1] < before[1] - 50.0, "the view panned: {before:?} -> {after:?}");
    };

    let mut rt = comments_app();
    click_comment(&mut rt, 0, ZOES_NOTE);
    leave_card_text(&mut rt);
    type_key(&mut rt, "h", Mods::default());
    assert!(card(&rt).is_some(), "switching to the Hand tool keeps the card");
    pan_closes_card(&mut rt, drag, "a Hand-tool pan");

    type_key(&mut rt, "v", Mods::default());
    click_comment(&mut rt, 0, ZOES_NOTE);
    assert!(card(&rt).is_some(), "reopened");
    pan_closes_card(&mut rt, middle_drag, "a middle-button pan");
}

#[test]
fn opening_and_closing_a_card_leaves_the_history_alone() {
    let mut rt = comments_app();
    // To the last page and back: Back goes to the last page.
    key(&mut rt, Key::End);
    settle(&mut rt);
    let last = rt.state.scroll.get();
    key(&mut rt, Key::Home);
    settle(&mut rt);
    let home = rt.state.scroll.get();
    click_comment(&mut rt, 0, ZOES_NOTE);
    click_comment(&mut rt, 0, UNDERLINE);
    let page = over_page(&rt, 0, 500.0, 400.0);
    assert!(!on_card(&rt, page));
    click(&mut rt, page, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "closed by a press on the page");
    click_comment(&mut rt, 0, ZOES_NOTE);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(rt.state.scroll.get(), home, "nothing moved");
    alt(&mut rt, Key::Left);
    assert_eq!(rt.state.scroll.get(), last, "Back goes where it went before");
}

#[test]
fn the_open_cards_comment_shows_no_tooltip_and_other_comments_and_links_still_do() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, UNDERLINE);
    let at = over_comment(&rt, 0, UNDERLINE, 0);
    assert_eq!(tooltip_at(&mut rt, at), None, "the card already says it");
    let at = over_comment(&rt, 0, NOTE_WITHOUT_AUTHOR, 0);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("2026-11-14\nNobody signed this one."), "another comment");
    let at = over_link_to_page_2(&rt);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Page 2"), "a link");
}

#[test]
fn where_a_comment_and_a_link_overlap_the_one_drawn_on_top_reacts() {
    let mut rt = comments_app();
    // A highlight drawn over the middle of a link to page 2.
    let over = over_comment(&rt, 0, HIGHLIGHT_OVER_A_LINK, 0);
    assert_eq!(cursor_at(&mut rt, over), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, over).as_deref(), Some("Ben · 2026-11-16 15:20\nDrawn over the link."));
    click(&mut rt, over, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Ben · 2026-11-16 15:20".into(), "Drawn over the link.".into())));
    assert_eq!(shown_text(&rt, "pageno"), "1 / 6", "the link isn't followed");
    assert_eq!(tooltip_at(&mut rt, over), None, "its card open, the link's tooltip doesn't show through");
    key(&mut rt, Key::Escape);

    // A link to page 3 drawn over the middle of a highlight: its start is the highlight's.
    let start = start_of(&rt, element_bounds(&rt, 0, HIGHLIGHT_UNDER_A_LINK, 0));
    assert_eq!(tooltip_at(&mut rt, start).as_deref(), Some("Anna · 2026-11-16 15:25\nUnder the link."));
    let r = element_bounds(&rt, 0, HIGHLIGHT_UNDER_A_LINK, 0);
    let middle = over_page(&rt, 0, 200.0, ((r.y0 + r.y1) / 2.0) as f32);
    assert_eq!(cursor_at(&mut rt, middle), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, middle).as_deref(), Some("Page 3"));
    click(&mut rt, middle, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "no card");
    assert_eq!(shown_text(&rt, "pageno"), "3 / 6", "the link is followed");
}

#[test]
fn esc_in_the_outline_closes_the_card_before_it_leaves_the_outline() {
    let mut rt = comments_app();
    open_outline(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    // The tree has the focus after a click on its entry, which jumps to page 1's top.
    click_entry(&mut rt, "Comments");
    assert!(card(&rt).is_some(), "a jump in Continuous keeps the card");
    press_key(&mut rt, Key::Escape);
    assert_eq!(card(&rt), None);
    // The outline still has the keys (Down moves in it, not the document); the next Esc leaves it.
    let scroll = rt.state.scroll.get();
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.scroll.get(), scroll, "still in the outline");
    press_key(&mut rt, Key::Escape);
    press_key(&mut rt, Key::Down);
    assert!(rt.state.scroll.get()[1] > scroll[1], "back in the document");
}

#[test]
fn esc_in_the_pages_list_closes_the_card_before_anything_else() {
    let mut rt = comments_app();
    open_sidebar(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    // The list has the focus after a click on a thumbnail, which jumps to page 1's top.
    click_on(&mut rt, "thumb0");
    settle(&mut rt);
    assert!(card(&rt).is_some(), "a jump in Continuous keeps the card");
    press_key(&mut rt, Key::Escape);
    assert_eq!(card(&rt), None);
    assert!(
        rt.elements().into_iter().any(|e| e.key.as_deref() == Some("thumbnails") && e.focused),
        "the list keeps the keys"
    );
}

/// The card's texts, top to bottom as they show.
fn card_lines(rt: &Runtime<State>) -> Vec<String> {
    let mut lines: Vec<(f32, String)> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("card-")))
        .filter_map(|e| {
            let key = e.key.as_deref()?;
            let text = if key == "card-text" { card_text(rt) } else { e.text };
            Some((rt.presented(key)?.0[1], text.filter(|t| !t.is_empty())?))
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn the_card_shows_the_text_then_the_review_states_then_the_replies_in_date_order() {
    let mut rt = comments_app();
    click_comment(&mut rt, 0, ANNAS_NOTE);
    // Ben accepted; Zoë rejected, then took it back. Anna's answer to Ben comes after his reply.
    let want = [
        "Anna · 2026-11-16 14:03",
        "Please check this sentence.",
        "Accepted by Ben",
        "Ben · 2026-11-16 15:00",
        "Checked, it reads well.",
        "Anna · 2026-11-16 15:10",
        "Thank you, then it stays.",
    ];
    assert_eq!(card_lines(&rt), want);
    // A reply's text can be selected, and on a read-only document the comment's can; a drag
    // from one into the next selects across them.
    rt.state.doc.as_mut().unwrap().restrictions =
        pdfcore::EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false };
    leave_card_text(&mut rt);
    assert_eq!(card_lines(&rt), want);
    let middle = |rt: &Runtime<State>, key: &str, x: f32| {
        let r = rt.presented(key).expect("a text in the card").0;
        (r[0] + x * r[2], r[1] + r[3] / 2.0)
    };
    let (from, to) = (middle(&rt, "card-reply-0-text", 0.0), middle(&rt, "card-reply-0-text", 1.0));
    drag(&mut rt, from, &[(from.0 + 10.0, from.1), to]);
    settle(&mut rt);
    assert_eq!(rt.selected_text().as_deref(), Some("Checked, it reads well."));
    let (from, to) = (middle(&rt, "card-text", 0.0), middle(&rt, "card-reply-1-text", 0.3));
    drag(&mut rt, from, &[(from.0 + 10.0, from.1), to]);
    settle(&mut rt);
    // Who said what goes with it.
    let selected = rt.selected_text().unwrap_or_default();
    let thread = "Please check this sentence.\nAccepted by Ben\nBen · 2026-11-16 15:00\nChecked, it reads well.\nAnna · 2026-11-16 15:10\n";
    assert!(selected.starts_with(thread), "{selected:?}");
    assert_eq!(card_lines(&rt).len(), want.len(), "the card stays open");
}

#[test]
fn the_tooltip_says_how_many_replies_a_comment_has() {
    let mut rt = comments_app();
    // A text box's own words are on the page: its tooltip doesn't repeat them.
    let at = over_comment(&rt, 0, TEXT_BOX_WITH_A_REPLY, 0);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Ben · 2026-11-16 16:10\n1 reply"));
    let at = over_comment(&rt, 0, ZOES_NOTE, 0);
    assert!(!tooltip_at(&mut rt, at).unwrap().contains("repl"), "no row without replies");
}

#[test]
fn a_comment_without_text_reacts_its_tooltip_saying_who_made_it_and_when() {
    let mut rt = comments_app();
    // The plain highlight's words.
    let at = over_page(&rt, 0, 115.0, 199.0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Anna · 2026-11-16 14:15"));
    // Assistive tech finds it by its kind and author, as the others.
    let tree = rt.accessibility_tree();
    let key = comment_key(&rt, 0, PLAIN_HIGHLIGHT, 0);
    let (_, node) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key.as_str())).expect("in the tree");
    assert_eq!((node.role(), node.label()), (rune::accesskit::Role::Button, Some("Highlight by Anna")));
    click_comment(&mut rt, 0, PLAIN_HIGHLIGHT);
    assert_eq!(card_lines(&rt), ["Anna · 2026-11-16 14:15"], "a card with just its byline");
}

#[test]
fn a_text_box_reacts_with_or_without_replies_its_tooltip_leaving_its_text_out() {
    let mut rt = comments_app();
    // The text box without replies, at 72..192 x 352..377 (y down).
    let at = over_page(&rt, 0, 132.0, 364.0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Anna · 2026-11-16 16:05"), "its words are on the page");
    click_comment(&mut rt, 0, TEXT_BOX);
    assert_eq!(card_lines(&rt), ["Anna · 2026-11-16 16:05", "Words written onto the page."]);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    let at = over_comment(&rt, 0, TEXT_BOX_WITH_A_REPLY, 0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click_comment(&mut rt, 0, TEXT_BOX_WITH_A_REPLY);
    assert_eq!(
        card_lines(&rt),
        ["Ben · 2026-11-16 16:10", "More words on the page.", "Anna · 2026-11-16 16:15", "A reply to the text box."]
    );
}

#[test]
fn grouped_comments_act_as_the_groups_first() {
    let mut rt = comments_app();
    // The note to the highlight's right, its group's second member.
    let note = over_comment(&rt, 0, GROUPED_HIGHLIGHT, 1);
    assert_eq!(cursor_at(&mut rt, note), Cursor::Pointer);
    let head = "Anna · 2026-11-16 16:20\nThe highlight and the note are one comment.";
    assert_eq!(tooltip_at(&mut rt, note).as_deref(), Some(head), "the head's tooltip, not the note's own text");
    rt.pointer_move(note.0, note.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, note, 1);
    settle(&mut rt);
    assert_eq!(card_lines(&rt), ["Anna · 2026-11-16 16:20", "The highlight and the note are one comment."]);
    let labels: Vec<String> =
        rt.accessibility_tree().nodes.iter().filter_map(|(_, n)| n.label().map(str::to_string)).collect();
    assert_eq!(
        labels.iter().filter(|l| l.as_str() == "Note by Anna").count(),
        1,
        "the grouped note isn't a comment of its own: {labels:?}"
    );
}

#[test]
fn assistive_tech_reads_the_review_states_and_replies_in_the_card() {
    let mut rt = comments_app();
    assert!(rt.accessibility_action(&comment_key(&rt, 0, ANNAS_NOTE, 0), rune::accesskit::Action::Click, None));
    settle(&mut rt);
    let tree = rt.accessibility_tree();
    let (group, _) = card_group(&tree, "Note by Anna").expect("the card");
    // Every text under the card's group, in the tree's order.
    let mut texts = Vec::new();
    let mut stack = vec![*group];
    while let Some(id) = stack.pop() {
        let node = &tree.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
        texts.extend(node.label().or(node.value()).map(str::to_string));
        stack.extend(node.children().iter().rev());
    }
    for want in [
        "Accepted by Ben",
        "Ben · 2026-11-16 15:00",
        "Checked, it reads well.",
        "Anna · 2026-11-16 15:10",
        "Thank you, then it stays.",
    ] {
        assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
    }
}

/// The red circle's right end, on its stroke (page 1, page points, y down). The stroke runs
/// through 192 ± 179.25 x 456 ± 21.25.
const CIRCLE_RIGHT: (f32, f32) = (371.25, 456.0);
/// Inside the red circle, on the first line of the paragraph there.
const INSIDE_THE_CIRCLE: (f32, f32) = (150.0, 450.0);

#[test]
fn a_circle_reacts_on_its_stroke_and_inside_it_is_page() {
    let mut rt = comments_app();
    let at = over_page(&rt, 0, CIRCLE_RIGHT.0, CIRCLE_RIGHT.1);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "on the stroke");
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Ben · 2026-11-16 16:30\nIs this paragraph needed?"));
    // Within 4 screen points of it, whatever the zoom; not 7 away. Zoomed in once, then twice.
    for _ in 0..2 {
        command(&mut rt, '=');
        settle(&mut rt);
        let z = rt.state.zoom;
        let near = over_page(&rt, 0, CIRCLE_RIGHT.0 + 3.0 / z, CIRCLE_RIGHT.1);
        let far = over_page(&rt, 0, CIRCLE_RIGHT.0 + 7.0 / z, CIRCLE_RIGHT.1);
        assert_eq!(cursor_at(&mut rt, near), Cursor::Pointer, "3 points away at zoom {z}");
        assert_ne!(cursor_at(&mut rt, far), Cursor::Pointer, "7 points away at zoom {z}");
    }
    command(&mut rt, '0');
    settle(&mut rt);
    let inside = over_page(&rt, 0, INSIDE_THE_CIRCLE.0, INSIDE_THE_CIRCLE.1);
    assert_eq!(cursor_at(&mut rt, inside), Cursor::Text, "the I-beam over the words inside");
    assert_eq!(tooltip_at(&mut rt, inside), None, "no tooltip inside");
    click(&mut rt, inside, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a click inside opens nothing");
    let at = over_page(&rt, 0, CIRCLE_RIGHT.0, CIRCLE_RIGHT.1);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Ben · 2026-11-16 16:30".into(), "Is this paragraph needed?".into())));
    // Beside the circle, not over the words inside it.
    let card = rt.presented("card").expect("the card drawn").0;
    let (left, right) = (over_page(&rt, 0, 12.0, 456.0), over_page(&rt, 0, 372.0, 456.0));
    assert!(
        card[0] >= right.0 || card[0] + card[2] <= left.0,
        "beside the circle: {card:?}, circle {left:?}..{right:?}"
    );
}

#[test]
fn a_drag_inside_a_circle_selects_its_words() {
    let mut rt = comments_app();
    let (from, to) = (over_page(&rt, 0, 74.0, 450.0), over_page(&rt, 0, 200.0, 464.0));
    drag(&mut rt, from, &[(from.0 + 20.0, from.1), to]);
    settle(&mut rt);
    assert_eq!(card(&rt), None);
    let selected = copied(&mut rt);
    assert!(selected.starts_with("A red circle goes around these two lines,\nwith a"), "selected: {selected:?}");
}

#[test]
fn a_click_on_an_ink_stroke_or_inside_a_filled_square_opens_its_card() {
    let mut rt = comments_app();
    // Between its first two points, (72, 502) and (102, 492); a point under the second is off it.
    let off = over_page(&rt, 0, 102.0, 502.0);
    assert_ne!(cursor_at(&mut rt, off), Cursor::Pointer, "beside the stroke");
    let on = over_page(&rt, 0, 87.0, 497.0);
    rt.pointer_move(on.0, on.1);
    rt.frame(1.0 / 60.0);
    click(&mut rt, on, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Anna · 2026-11-16 16:35".into(), "Drawn with a pen.".into())));
    // The square's middle, at 72..132 x 542..592.
    let middle = over_page(&rt, 0, 102.0, 567.0);
    assert_eq!(cursor_at(&mut rt, middle), Cursor::Pointer);
    click(&mut rt, middle, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Ben · 2026-11-16 16:40".into(), "A filled square.".into())));
}

#[test]
fn an_attachments_card_names_the_file_it_carries_above_its_text() {
    let mut rt = comments_app();
    // Without a size, just the name; without a text, nothing under it. A file name is enough
    // to react. (Ben's first: Anna's card, on her attachment's right, covers his.)
    let at = over_comment(&rt, 0, ATTACHMENT_NOTES, 0);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    click_comment(&mut rt, 0, ATTACHMENT_NOTES);
    assert_eq!(card_lines(&rt), ["Ben · 2026-11-16 16:50", "File: notes.txt"]);
    click_comment(&mut rt, 0, ATTACHMENT_BUDGET);
    assert_eq!(
        card_lines(&rt),
        ["Anna · 2026-11-16 16:45", "File: budget.xlsx (12 KB)", "Next year's budget, for the meeting."]
    );
    let tree = rt.accessibility_tree();
    assert!(card_group(&tree, "Attachment by Anna").is_some(), "the card is named after the attachment");
}

#[test]
fn resting_on_an_attachment_names_the_file_it_carries() {
    let mut rt = comments_app();
    // In the card's order: the file, then the text.
    let at = over_comment(&rt, 0, ATTACHMENT_BUDGET, 0);
    assert_eq!(
        tooltip_at(&mut rt, at).as_deref(),
        Some("Anna · 2026-11-16 16:45\nFile: budget.xlsx (12 KB)\nNext year's budget, for the meeting.")
    );
    let at = over_comment(&rt, 0, ATTACHMENT_NOTES, 0);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Ben · 2026-11-16 16:50\nFile: notes.txt"));
}

#[test]
fn assistive_tech_names_the_file_an_attachment_carries() {
    let rt = comments_app();
    let tree = rt.accessibility_tree();
    let description = |name: &str| {
        let mut buttons =
            tree.nodes.iter().filter(|(_, n)| n.role() == rune::accesskit::Role::Button && n.label() == Some(name));
        buttons.next().and_then(|(_, n)| n.description()).map(str::to_string)
    };
    assert_eq!(
        description("Attachment by Anna").as_deref(),
        Some("File: budget.xlsx (12 KB)\nNext year's budget, for the meeting.")
    );
    assert_eq!(description("Attachment by Ben").as_deref(), Some("File: notes.txt"));
}

#[test]
fn stamps_inserted_and_replaced_texts_react_and_say_what_they_are() {
    let mut rt = comments_app();
    // They're at the bottom of page 1, below the window at first.
    wheel_settled(&mut rt, -360.0);
    // The replaced text reacts on the word it strikes out too.
    let on = [
        (STAMP, 0, "Ben · 2026-11-16 16:55\nApproved for print."),
        (INSERTED_TEXT, 0, "Anna · 2026-11-16 17:00\nSomething goes in here."),
        (REPLACED_TEXT, 1, "Anna · 2026-11-16 17:05\nfourteen"),
    ];
    for (k, e, tooltip) in on {
        let at = over_comment(&rt, 0, k, e);
        assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "comment {k}, element {e}");
        assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some(tooltip), "comment {k}, element {e}");
    }
    // From the right: each card opens on its comment's right, over what's there.
    for (k, name, text) in [
        (REPLACED_TEXT, "Replaced text by Anna", "fourteen"),
        (INSERTED_TEXT, "Inserted text by Anna", "Something goes in here."),
        (STAMP, "Stamp by Ben", "Approved for print."),
    ] {
        click_comment(&mut rt, 0, k);
        assert_eq!(card(&rt).map(|(_, t)| t).as_deref(), Some(text), "{name}");
        card_beside(&rt, k, name);
        assert!(card_group(&rt.accessibility_tree(), name).is_some(), "the card is named {name}");
    }
    // A click on the struck-out word opens the replaced text's card beside its caret.
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    let at = over_comment(&rt, 0, REPLACED_TEXT, 1);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert_eq!(card(&rt).map(|(_, t)| t).as_deref(), Some("fourteen"));
    card_beside(&rt, REPLACED_TEXT, "clicked on the struck-out word");
}

#[test]
fn a_line_with_leader_lines_reacts_where_its_drawn_not_on_l() {
    let mut rt = comments_app();
    // At the bottom of page 1: `/L` sits at page y = 752 (x 72..192); the offset line is drawn at
    // page y = 722, its two leader lines at x = 72 and 192 from page y = 746 up to 716.
    wheel_settled(&mut rt, -360.0);
    let on_l = over_page(&rt, 0, 132.0, 752.0);
    assert_ne!(cursor_at(&mut rt, on_l), Cursor::Pointer, "not on /L");
    assert_eq!(tooltip_at(&mut rt, on_l), None, "no tooltip on /L");
    let in_gap = over_page(&rt, 0, 72.0, 752.0);
    assert_ne!(cursor_at(&mut rt, in_gap), Cursor::Pointer, "not in the /LLO gap");

    click(&mut rt, on_l, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), None, "a click on /L opens nothing");

    let on_offset = over_page(&rt, 0, 132.0, 722.0);
    let on_leader = over_page(&rt, 0, 72.0, 734.0);
    let on_extension = over_page(&rt, 0, 192.0, 718.0);
    for (where_at, at) in [("offset line", on_offset), ("leader line", on_leader), ("extension", on_extension)] {
        assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "{where_at}");
        assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("Ben · 2026-11-16 17:10\n120 pt wide."), "{where_at}");
    }
    click(&mut rt, on_offset, 1);
    settle(&mut rt);
    assert_eq!(card(&rt), Some(("Ben · 2026-11-16 17:10".into(), "120 pt wide.".into())));
    // Beside the whole offset line (anchored to the first stroke, x 72..192 at page y = 722).
    let card = rt.presented("card").expect("the card drawn").0;
    let right = over_page(&rt, 0, 192.0, 722.0);
    assert!(card[0] >= right.0 && card[0] - right.0 < 20.0, "right of the offset line: {card:?} {right:?}");
}

#[test]
fn a_held_esc_in_the_pages_list_closes_the_card_and_keeps_the_selected_pages_and_the_keys() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    pages::click_thumb(&mut rt, 0, Mods::default());
    pages::click_thumb(&mut rt, 1, pages::shift());
    assert_eq!(pages::selected(&rt), [0, 1]);
    assert!(rt.state.per_doc.card.is_some(), "the card stays open");
    hold_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.per_doc.card, None, "the card closes");
    assert_eq!(pages::selected(&rt), [0, 1], "the pages stay selected");
    assert_eq!(focused(&rt).as_deref(), Some("thumbnails"), "the repeats don't leave the list");
    // The next one clears the selection, but goes no further while it's held.
    hold_key(&mut rt, Key::Escape);
    assert_eq!(pages::selected(&rt).len(), 1);
    assert_eq!(focused(&rt).as_deref(), Some("thumbnails"));
    press_key(&mut rt, Key::Escape);
    assert_eq!(focused(&rt), None, "back to the document");
}

#[test]
fn a_held_esc_in_the_outline_closes_the_card_and_stays_in_the_outline() {
    let mut rt = comments_app();
    open_outline(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    click_entry(&mut rt, "Comments");
    assert!(rt.state.per_doc.card.is_some(), "the card stays open");
    hold_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.per_doc.card, None, "the card closes");
    assert_eq!(focused(&rt).as_deref(), Some("outline"), "the repeats don't leave the outline");
    press_key(&mut rt, Key::Escape);
    assert_eq!(focused(&rt), None, "back to the document");
}

/// Opens Zoë's note's card, its field focused, and scrolls it out of view.
fn leave_a_card_behind(rt: &mut Runtime<State>) {
    click_comment(rt, 0, ZOES_NOTE);
    assert!(rt.state.per_doc.card_text.focused, "ready for typing");
    rt.update(|s, tx| s.go_to_page(3, tx));
    settle(rt);
    assert!(rt.state.per_doc.card.is_some() && !rt.state.card_shows(), "the card's comment is out of view");
}

/// Scrolls back to the card [`leave_a_card_behind`] left; what has the keys then.
fn back_at_the_card(rt: &mut Runtime<State>) -> Option<String> {
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(rt);
    assert!(rt.state.card_shows(), "the card shows again");
    focused(rt)
}

#[test]
fn a_click_on_a_thumbnail_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    leave_a_card_behind(&mut rt);
    pages::click_thumb(&mut rt, 4, Mods::default());
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("thumbnails"));
}

#[test]
fn a_right_click_on_a_thumbnail_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    leave_a_card_behind(&mut rt);
    let [x, y, w, h] = rt.presented("thumb4").expect("the thumbnail drawn").0;
    mark_control::right_click(&mut rt, (x + w / 2.0, y + h / 2.0));
    assert!(rt.state.overlays.thumb_menu.is_some(), "its menu opens");
    press_key(&mut rt, Key::Escape);
    let had = focused(&rt);
    assert_eq!(back_at_the_card(&mut rt), had, "the card's field doesn't take them back");
}

#[test]
fn a_click_on_an_outline_entry_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = comments_app();
    open_outline(&mut rt);
    leave_a_card_behind(&mut rt);
    click_entry(&mut rt, "Comments");
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("outline"));
}

#[test]
fn the_cards_field_has_the_keys_again_as_its_comment_scrolls_back() {
    for tab in ["Pages", "Outline", "Comments", "Files"] {
        let mut rt = comments_app();
        open_sidebar(&mut rt);
        choose_tab(&mut rt, tab);
        leave_a_card_behind(&mut rt);
        assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("input"), "{tab}: nothing was pressed meanwhile");
    }
}

#[test]
fn a_click_in_the_sidebar_commits_the_typing_in_a_card_out_of_view() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    click_comment(&mut rt, 0, ZOES_NOTE);
    let id = rt.state.per_doc.card.expect("its card");
    command(&mut rt, 'a');
    type_key(&mut rt, "Typed, then left.", Mods::default());
    rt.update(|s, tx| s.go_to_page(3, tx));
    settle(&mut rt);
    assert!(!rt.state.card_shows() && !rt.state.can_undo(), "out of view, not committed yet");
    pages::click_thumb(&mut rt, 4, Mods::default());
    assert!(rt.state.can_undo(), "one edit");
    assert_eq!(rt.state.card_typing(), None);
    let after = marks::reopened(&rt).comments(id.page).into_iter().find(|c| c.order == id.order);
    assert_eq!(after.and_then(|c| c.text).as_deref(), Some("Typed, then left."));
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("thumbnails"), "the list keeps the keys");
}

/// Assistive technology presses things without the pointer, and without moving the focus.
#[test]
fn assistive_techs_press_in_a_sidebar_list_takes_the_keys_from_a_card_out_of_view() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    leave_a_card_behind(&mut rt);
    assert!(rt.accessibility_action("thumb4", rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("thumbnails"));

    let mut rt = comments_app();
    open_outline(&mut rt);
    leave_a_card_behind(&mut rt);
    let row = tree_row(&rt, "Comments").key.expect("a key");
    assert!(rt.accessibility_action(&row, rune::accesskit::Action::Click, None));
    settle(&mut rt);
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("outline"));
}

#[test]
fn a_key_the_sidebars_list_uses_takes_the_keys_from_a_card_out_of_view_and_commits_its_typing() {
    for (tab, list, k) in [("Pages", "thumbnails", Key::Up), ("Outline", "outline", Key::Down)] {
        let mut rt = comments_app();
        open_sidebar(&mut rt);
        choose_tab(&mut rt, tab);
        click_comment(&mut rt, 0, ZOES_NOTE);
        type_key(&mut rt, "Typed. ", Mods::default());
        rt.update(|s, tx| s.go_to_page(3, tx));
        settle(&mut rt);
        assert_eq!(focused(&rt).as_deref(), Some(list), "Rune gives it the keys");
        press_key(&mut rt, k);
        assert!(rt.state.can_undo() && rt.state.card_typing().is_none(), "{tab}: committed");
        assert_eq!(back_at_the_card(&mut rt).as_deref(), Some(list), "{tab}");
    }
}

#[test]
fn a_key_the_sidebars_list_doesnt_use_leaves_the_card_out_of_view_its_keys() {
    let mut rt = comments_app();
    open_sidebar(&mut rt);
    leave_a_card_behind(&mut rt);
    // It scrolls the document, as it would to come back to the card.
    press_key(&mut rt, Key::PageUp);
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("input"));
}

#[test]
fn a_middle_click_in_the_sidebar_leaves_the_card_out_of_view_its_keys() {
    let mut rt = comments_app();
    pages::open_pages(&mut rt);
    leave_a_card_behind(&mut rt);
    let [x, y, w, h] = rt.presented("thumb4").expect("the thumbnail drawn").0;
    rt.button_down(x + w / 2.0, y + h / 2.0, PointerButton::Middle);
    rt.button_up(x + w / 2.0, y + h / 2.0, PointerButton::Middle);
    settle(&mut rt);
    assert_eq!(back_at_the_card(&mut rt).as_deref(), Some("input"), "as while the card is in view");
}
