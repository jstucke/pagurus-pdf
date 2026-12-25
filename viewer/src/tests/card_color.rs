//! App tests for changing a text mark's color in its card (see `comments`): the five swatches in
//! its header, the chosen one, a press recoloring the mark as one edit, and the cards without
//! swatches.

use rune::accesskit::{Role, Toggled};

use super::comments::{card, click_comment};
use super::edits::{press, redo_key, undo_key};
use super::marks::{comments_doc, ctrl_h, reopened, select_on};
use super::*;
use crate::marks::Swatch;

/// Made by `cargo run -p pdfcore --example make_fixture`.
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");

/// Page 1's comments that react, by their index among them (see `comments`).
const ANNAS_NOTE: usize = 0;
/// Anna's underline, in the green another app wrote ([0 0.5 0]), off the palette.
const UNDERLINE: usize = 2;
/// Its color.
const OFF_PALETTE_GREEN: pdfcore::Color = pdfcore::Color { r: 0, g: 128, b: 0 };

/// The card's swatches as assistive technology reads them: each one's name, and whether it's
/// the one chosen; in the radio group named "Color".
fn swatches(rt: &Runtime<State>) -> Vec<(String, bool)> {
    let tree = rt.accessibility_tree();
    let group = tree.nodes.iter().find(|(_, n)| n.role() == Role::RadioGroup && n.label() == Some("Color"));
    let Some((_, group)) = group else { return Vec::new() };
    group
        .children()
        .iter()
        .filter_map(|id| tree.nodes.iter().find(|(nid, _)| nid == id))
        .filter(|(_, n)| n.role() == Role::RadioButton)
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.toggled() == Some(Toggled::True)))
        .collect()
}

/// The name of the swatch chosen in the card, if one is.
fn chosen(rt: &Runtime<State>) -> Option<String> {
    swatches(rt).into_iter().find(|(_, on)| *on).map(|(name, _)| name)
}

/// The color of page 1's comment `k` (by its index among those that react), as the document's
/// bytes now have it.
fn color_of(rt: &Runtime<State>, k: usize) -> Option<pdfcore::Color> {
    let order = rt.state.doc.as_ref().unwrap().pages[0].comments[k].order;
    reopened(rt).comments(0).into_iter().find(|c| c.order == order).expect("the comment").color
}

#[test]
fn a_marks_card_shows_the_five_swatches_none_chosen_off_the_palette() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, UNDERLINE);
    let names: Vec<String> = swatches(&rt).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["Yellow", "Green", "Blue", "Pink", "Red"]);
    assert_eq!(chosen(&rt), None, "its green isn't the palette's");
    // In the header, under the byline, left of the close button, each a round 16 points.
    let at = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    let ([bx, by, _, bh], [cx, ..]) = (at("card-byline"), at("card-close"));
    for name in ["yellow", "red"] {
        let [x, y, w, h] = at(&format!("card-swatch-{name}"));
        assert!(x >= bx && y >= by + bh && x + w <= cx, "{name}: {:?}", [x, y, w, h]);
        assert_eq!([w, h], [16.0, 16.0], "{name}");
    }
}

#[test]
fn a_press_on_a_swatch_recolors_the_mark_as_one_edit_and_the_card_stays_on_it() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, UNDERLINE);
    let id = rt.state.per_doc.card;
    press(&mut rt, "card-swatch-blue");
    assert_eq!(color_of(&rt, UNDERLINE), Some(Swatch::Blue.color()));
    assert_eq!(chosen(&rt).as_deref(), Some("Blue"));
    assert_eq!((rt.state.per_doc.card, card(&rt).is_some()), (id, true), "the card stays open on it");
    assert!(rt.state.dirty());
    // The chosen one again is no edit.
    press(&mut rt, "card-swatch-blue");
    assert!(!rt.state.per_doc.card_text.focused, "the swatch took focus from the field: Ctrl+Z is the document's");
    undo_key(&mut rt);
    assert_eq!(color_of(&rt, UNDERLINE), Some(OFF_PALETTE_GREEN), "one undo step");
    assert_eq!(chosen(&rt), None);
    assert!(!rt.state.can_undo(), "and that was the only edit");
    redo_key(&mut rt);
    assert_eq!(chosen(&rt).as_deref(), Some("Blue"));
}

#[test]
fn typing_in_the_field_is_kept_first_as_an_edit_of_its_own() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, UNDERLINE);
    type_key(&mut rt, " Yes.", Mods::default());
    press(&mut rt, "card-swatch-red");
    let mark =
        reopened(&rt).comments(0).into_iter().find(|c| Some(c.order) == rt.state.per_doc.card.map(|id| id.order));
    let mark = mark.expect("the mark");
    assert_eq!((mark.text.as_deref(), mark.color), (Some("Is this the right word? Yes."), Some(Swatch::Red.color())));
    undo_key(&mut rt);
    assert_eq!(color_of(&rt, UNDERLINE), Some(OFF_PALETTE_GREEN), "the color undone first");
    assert!(rt.state.can_undo(), "the text is the edit before it");
}

#[test]
fn a_new_marks_card_has_its_color_chosen() {
    let mut rt = comments_doc();
    select_on(&mut rt, 1, "Plain words");
    ctrl_h(&mut rt);
    click_comment(&mut rt, 1, 1);
    assert_eq!(chosen(&rt).as_deref(), Some("Yellow"));
}

#[test]
fn only_text_marks_on_documents_that_take_comments_have_swatches() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, ANNAS_NOTE);
    assert!(card(&rt).is_some());
    assert_eq!(swatches(&rt), [], "a note has no colors to choose");
    for restrictions in [
        pdfcore::EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false },
        pdfcore::EditRestrictions::CertifiedDocMdp { p: 1 },
    ] {
        let mut rt = app_on(COMMENTS);
        rt.state.doc.as_mut().unwrap().restrictions = restrictions;
        click_comment(&mut rt, 0, UNDERLINE);
        assert!(card(&rt).is_some());
        assert_eq!(swatches(&rt), [], "{restrictions:?}");
    }
}
