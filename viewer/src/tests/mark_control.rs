//! App tests for the Mark controls: the toolbar's Mark button (the last kind, in the current
//! color) and Mark options, the Mark menu (four kinds, five colors) from there and from a
//! right-click inside the selection, Ctrl+H in the current color, and their disabled states,
//! reasons and names. Marks are checked as a fresh render of the document's bytes shows them.

use pdfcore::Rect;
use rune::accesskit::Role;

use super::edits::{press, toolbar_button};
use super::marks::{ctrl_h, glyphs, reopened, select_on};
use super::pages::SIX_PAGES;
use super::read_only::{CERTIFIED, CERTIFIED_COMMENTS, ENCRYPTED, description, menu_entries};
use super::*;
use crate::marks::Swatch;

/// The comments document's page 3: plain text to mark.
const FIRST: &str = "The first paragraph to mark runs over the end of this line";
const SECOND: &str = "The second paragraph to mark is one line.";

/// How many pixels in the box of words `needle` on page `page` (its first line) show `swatch`'s
/// color, in a fresh render of the document's bytes at 3 pixels per point; and how far up the
/// box the lowest and highest of them are (0 its bottom, 1 its top).
fn painted(rt: &Runtime<State>, page: usize, needle: &str, swatch: Swatch) -> (usize, f64, f64) {
    let doc = reopened(rt);
    let text = doc.text(page);
    let [bs, be, _, ts] = text.quads(glyphs(&doc, page, needle))[0];
    let area = Rect::from_points(ts, be).scale_from_origin(3.0);
    let image = doc.render(page, 3.0);
    let want = swatch.color();
    let near = |a: u8, b: u8| a.abs_diff(b) < 40;
    let (mut n, mut low, mut high) = (0, 1.0f64, 0.0f64);
    for y in area.y0 as u32..area.y1 as u32 {
        for x in area.x0 as u32..area.x1 as u32 {
            let i = ((y * image.width + x) * 4) as usize;
            if near(image.rgba[i], want.r) && near(image.rgba[i + 1], want.g) && near(image.rgba[i + 2], want.b) {
                n += 1;
                let up = (bs.y * 3.0 - (f64::from(y) + 0.5)) / ((bs.y - ts.y) * 3.0);
                (low, high) = (low.min(up), high.max(up));
            }
        }
    }
    (n, low, high)
}

/// Is words `needle` on page `page` highlighted in `swatch`: most of their box in its color?
fn highlighted_in(rt: &Runtime<State>, page: usize, needle: &str, swatch: Swatch) -> bool {
    let doc = reopened(rt);
    let [_, be, _, ts] = doc.text(page).quads(glyphs(&doc, page, needle))[0];
    let area = Rect::from_points(ts, be).scale_from_origin(3.0);
    painted(rt, page, needle, swatch).0 as f64 > 0.5 * area.area()
}

/// Are words `needle` on page `page` underlined in `swatch`: a line of its color near the bottom
/// of their box, and none of it higher?
fn underlined_in(rt: &Runtime<State>, page: usize, needle: &str, swatch: Swatch) -> bool {
    let (n, _, high) = painted(rt, page, needle, swatch);
    n > 100 && high < 0.25
}

/// The open menu's entries as assistive technology reads them: plain ones and checkable ones.
fn menu_items(rt: &Runtime<State>) -> Vec<String> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| matches!(n.role(), Role::MenuItem | Role::MenuItemRadio | Role::MenuItemCheckBox))
        .filter_map(|(_, n)| n.label().map(str::to_string))
        .collect()
}

/// Opens the Mark menu with Mark options.
fn open_menu(rt: &mut Runtime<State>) {
    press(rt, "mark-options");
}

/// Right-clicks at window point (x, y).
pub(super) fn right_click(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(rt);
}

/// A window point over the middle of words `needle` on page `page`.
fn over_words(rt: &Runtime<State>, page: usize, needle: &str) -> (f32, f32) {
    let r = glyphs(&reopened(rt), page, needle);
    over_glyph(rt, page, (r.start + r.end) / 2, 0.5)
}

const MENU: [&str; 9] = ["Highlight", "Underline", "Squiggly", "Strike-out", "Yellow", "Green", "Blue", "Pink", "Red"];

#[test]
fn the_mark_button_highlights_in_yellow_at_first_and_says_so() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, SECOND);
    assert_eq!(description(&rt, "mark").as_deref(), Some("Highlight in yellow"));
    press(&mut rt, "mark");
    assert!(highlighted_in(&rt, 2, SECOND, Swatch::Yellow));
    assert!(rt.state.per_doc.sel.is_none(), "the selection cleared");
}

#[test]
fn the_menu_picks_a_color_then_a_kind_and_the_button_repeats_both() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, FIRST);
    open_menu(&mut rt);
    assert_eq!(menu_items(&rt), MENU);
    press(&mut rt, "swatch-green");
    assert_eq!(menu_items(&rt), MENU, "a color keeps the menu open");
    press(&mut rt, "mark-underline");
    assert!(menu_items(&rt).is_empty(), "a kind closes it");
    assert!(underlined_in(&rt, 2, FIRST, Swatch::Green), "underlined in green");
    assert_eq!(description(&rt, "mark").as_deref(), Some("Underline in green"));
    select_on(&mut rt, 2, SECOND);
    press(&mut rt, "mark");
    assert!(underlined_in(&rt, 2, SECOND, Swatch::Green), "the button repeats them");
    // Two marks, two steps.
    super::edits::undo_key(&mut rt);
    assert!(!underlined_in(&rt, 2, SECOND, Swatch::Green));
    assert!(underlined_in(&rt, 2, FIRST, Swatch::Green));
}

#[test]
fn the_chosen_color_is_checked_in_the_menu() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, SECOND);
    open_menu(&mut rt);
    let checked = |rt: &Runtime<State>| -> Vec<String> {
        let tree = rt.accessibility_tree();
        tree.nodes
            .iter()
            .filter(|(_, n)| matches!(n.role(), Role::MenuItemRadio | Role::MenuItemCheckBox))
            .filter(|(_, n)| n.toggled() == Some(rune::accesskit::Toggled::True))
            .filter_map(|(_, n)| n.label().map(str::to_string))
            .collect()
    };
    assert_eq!(checked(&rt), ["Yellow"]);
    press(&mut rt, "swatch-blue");
    assert_eq!(checked(&rt), ["Blue"]);
}

#[test]
fn ctrl_h_highlights_in_the_current_color_and_leaves_the_buttons_kind_alone() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, FIRST);
    open_menu(&mut rt);
    press(&mut rt, "swatch-pink");
    press(&mut rt, "mark-strike-out");
    select_on(&mut rt, 2, SECOND);
    ctrl_h(&mut rt);
    assert!(highlighted_in(&rt, 2, SECOND, Swatch::Pink));
    assert_eq!(description(&rt, "mark").as_deref(), Some("Strike-out in pink"));
}

#[test]
fn the_squiggly_entry_marks_with_a_squiggly_underline() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, SECOND);
    open_menu(&mut rt);
    press(&mut rt, "swatch-red");
    press(&mut rt, "mark-squiggly");
    let (n, low, high) = painted(&rt, 2, SECOND, Swatch::Red);
    assert!(n > 100 && high < 0.3 && high - low > 0.07, "a zigzag near the bottom: {n} {low}..{high}");
}

#[test]
fn without_a_selection_mark_is_disabled_but_the_menu_chooses_what_it_makes() {
    let mut rt = app_on(SIX_PAGES);
    assert_eq!(toolbar_button(&rt, "mark"), (Role::Button, "Mark".to_string(), true));
    assert_eq!(toolbar_button(&rt, "mark-options"), (Role::Button, "Mark options".to_string(), false));
    press(&mut rt, "mark");
    assert!(!rt.state.dirty(), "no mark");
    open_menu(&mut rt);
    assert_eq!(menu_items(&rt), MENU, "the menu opens without a selection");
    press(&mut rt, "swatch-green");
    press(&mut rt, "mark-underline");
    assert!(menu_items(&rt).is_empty(), "a kind closes it");
    assert!(!rt.state.dirty(), "and marks nothing");
    assert_eq!(description(&rt, "mark").as_deref(), Some("Underline in green"), "Mark makes them now");
    select_on(&mut rt, 2, SECOND);
    assert_eq!(toolbar_button(&rt, "mark"), (Role::Button, "Mark".to_string(), false));
    press(&mut rt, "mark");
    assert!(underlined_in(&rt, 2, SECOND, Swatch::Green), "one press after selecting");
}

#[test]
fn a_right_click_inside_the_selection_opens_the_mark_menu_and_elsewhere_nothing() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 0, "Above: a note by Zoe in several lines");
    let at = over_words(&rt, 0, "Below: a text box without replies");
    right_click(&mut rt, at);
    assert!(menu_items(&rt).is_empty(), "outside the selection: nothing");
    let at = over_words(&rt, 0, "a note by Zoe");
    right_click(&mut rt, at);
    assert_eq!(menu_items(&rt), MENU);
    press(&mut rt, "mark-highlight");
    assert!(highlighted_in(&rt, 0, "a note by Zoe", Swatch::Yellow));
}

#[test]
fn a_right_click_inside_the_selection_over_a_comment_opens_the_mark_menu() {
    let mut rt = app_on(SIX_PAGES);
    // Under the fixture's two-line highlight with a comment.
    let words = "over the start";
    select_on(&mut rt, 0, words);
    let at = over_words(&rt, 0, words);
    let ([vx, vy, ..], [sx, sy]) = (rect(&rt, "viewport"), rt.state.scroll.get());
    assert!(rt.state.annotation_at(at.0 - vx + sx, at.1 - vy + sy).is_some(), "a comment is there");
    right_click(&mut rt, at);
    assert_eq!(menu_items(&rt), MENU);
    press_key(&mut rt, Key::Escape);
    assert!(menu_items(&rt).is_empty(), "Esc closes it");
    assert!(rt.state.per_doc.sel.is_some(), "and leaves the selection");
}

#[test]
fn on_a_read_only_document_the_mark_controls_say_why_they_are_disabled() {
    for (path, why) in [
        (ENCRYPTED, "Can't add comments to an encrypted PDF yet"),
        (CERTIFIED, "The document's signature doesn't allow comments"),
    ] {
        let mut rt = app_on(path);
        let first = reopened(&rt).text(0).text().split_whitespace().next().unwrap().to_string();
        select_on(&mut rt, 0, &first);
        for key in ["mark", "mark-options"] {
            assert!(toolbar_button(&rt, key).2, "{path}: {key} disabled");
            assert_eq!(description(&rt, key).as_deref(), Some(why), "{path}: {key}");
        }
        let at = over_words(&rt, 0, &first);
        right_click(&mut rt, at);
        let entries = menu_entries(&rt);
        assert_eq!(entries.len(), MENU.len(), "{path}: the menu, its entries disabled");
        assert!(entries.iter().all(|(_, d, disabled)| *disabled && d.as_deref() == Some(why)), "{path}: {entries:?}");
        press(&mut rt, "mark-highlight");
        assert!(!rt.state.dirty(), "{path}: nothing marked");
    }
}

#[test]
fn a_document_certified_to_allow_comments_takes_marks_from_the_button() {
    let mut rt = app_on(CERTIFIED_COMMENTS);
    let first = reopened(&rt).text(0).text().split_whitespace().next().unwrap().to_string();
    select_on(&mut rt, 0, &first);
    assert!(!toolbar_button(&rt, "mark").2);
    press(&mut rt, "mark");
    assert!(rt.state.dirty());
}

#[test]
fn the_menus_highlight_entry_shows_ctrl_h() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, SECOND);
    open_menu(&mut rt);
    let texts = overlay_texts(&rt, "markmenu-menu");
    let at = texts.iter().position(|t| t == "Highlight").expect("Highlight shown");
    assert_eq!(texts.get(at + 1).map(String::as_str), Some("Ctrl+H"), "{texts:?}");
}

#[test]
fn the_right_click_menu_closes_when_the_selection_goes_and_the_toolbars_stays() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 0, "Above: a note by Zoe in several lines");
    let at = over_words(&rt, 0, "a note by Zoe");
    right_click(&mut rt, at);
    assert_eq!(menu_items(&rt), MENU);
    // A mark that waited for text lands, or an edit clears the selection, under the open menu.
    rt.update(|s, _| s.per_doc.sel = None);
    settle(&mut rt);
    assert!(menu_items(&rt).is_empty(), "no menu for a selection that's gone");
    assert!(rt.state.overlays.mark_menu.is_none());

    select_on(&mut rt, 2, SECOND);
    open_menu(&mut rt);
    rt.update(|s, _| s.per_doc.sel = None);
    settle(&mut rt);
    assert_eq!(menu_items(&rt), MENU, "the toolbar's menu chooses the kind and color without one");
}

#[test]
fn closing_the_window_with_unsaved_changes_closes_the_mark_menu_under_the_prompt() {
    let mut rt = app_on(SIX_PAGES);
    select_on(&mut rt, 2, FIRST);
    ctrl_h(&mut rt);
    select_on(&mut rt, 2, SECOND);
    open_menu(&mut rt);
    rt.update(|s, tx| {
        s.on_close_request(tx);
    });
    settle(&mut rt);
    assert!(rt.state.overlays.mark_menu.is_none(), "only the prompt shows");
}

#[test]
fn the_mark_menu_works_in_a_narrow_window_too() {
    let mut rt = app_on(SIX_PAGES);
    resize(&mut rt, 480.0, WINDOW.1);
    assert!(rt.presented("more").is_some(), "the toolbar overflows here");
    select_on(&mut rt, 2, FIRST);
    open_menu(&mut rt);
    assert_eq!(menu_items(&rt), MENU);
    press(&mut rt, "swatch-green");
    press(&mut rt, "mark-underline");
    assert!(underlined_in(&rt, 2, FIRST, Swatch::Green), "underlined in green");
}
