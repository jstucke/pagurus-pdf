//! App tests for a signature's spot on its page (see the glossary: Signature), on the document
//! signed twice: its first signature's field is drawn on page 1, its second's on page 2, its
//! document timestamp has none. A spot reacts as a comment's area does: the pointing hand, a
//! tooltip with its signer and result, and a click opening the sidebar on the Signatures tab
//! with its row expanded, without a jump.

use rune::accesskit::Role;

use super::comments::{click_comment, tooltip_at};
use super::edits::press;
use super::marks::{reopened, select_on};
use super::signatures::{TWICE, list_has_keys, spot_in_view};
use super::*;
use crate::annotations::AnnotationId;
use crate::sidebar::SidebarTab;
use crate::signature_list::{CHANGED_AFTER, RowId};
use crate::signature_spots::SpotId;

/// What the tooltip says of an intact signature after who made it.
const INTACT: &str = "unchanged since signing · signer not verified";

/// Window point in the middle of row `id`'s spot, where its field is now.
pub(super) fn over_spot(rt: &Runtime<State>, id: RowId) -> (f32, f32) {
    let spot = rt.state.per_doc.signature_list.spot(id).expect("a spot");
    let (page, r) = (spot.page.expect("on a page"), spot.rect.expect("visible"));
    over_page(rt, page, ((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

#[test]
fn resting_on_a_signature_shows_its_signer_and_result() {
    let mut rt = app_on(TWICE);
    let at = over_spot(&rt, RowId::Signature(0));
    assert_eq!(
        tooltip_at(&mut rt, at).as_deref(),
        Some(format!("Signed by Test Signer EC · {INTACT}\n{CHANGED_AFTER}").as_str()),
        "signed again after it"
    );
}

#[test]
fn a_click_opens_the_signatures_tab_with_its_row_expanded_without_a_jump() {
    let mut rt = app_on(TWICE);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    assert!(spot_in_view(&rt, RowId::Signature(1)), "page 2's signature in view");
    let at = over_spot(&rt, RowId::Signature(1));
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(rt.state.sidebar_shown());
    assert_eq!(rt.state.sidebar_tab(), SidebarTab::Signatures);
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(1)));
    assert!(overlay(&rt, "signature1-details").is_some(), "its row expanded");
    assert!(list_has_keys(&rt), "the list takes the keys");
    assert_eq!(rt.state.per_doc.page, 1, "still on page 2");
    assert!(spot_in_view(&rt, RowId::Signature(1)), "the signature still in view");
    assert!(!rt.state.per_doc.history.can_go_back(), "no jump to come back from");
}

#[test]
fn the_pointing_hand_shows_over_a_signature_with_either_tool() {
    let mut rt = app_on(TWICE);
    for tool in ["v", "h"] {
        type_key(&mut rt, tool, Mods::default());
        let at = over_spot(&rt, RowId::Signature(0));
        assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "tool {tool}");
    }
}

#[test]
fn a_signature_reacts_only_once_its_check_is_done() {
    let mut rt = app_on(TWICE);
    let at = over_spot(&rt, RowId::Signature(0));
    // The document opened again, its check's result not taken yet: no polling for a while.
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes));
    assert_ne!(cursor_at(&mut rt, at), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, at), None, "nothing to say yet");
    rt.poll = Some(poll);
    settle(&mut rt);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
}

#[test]
fn a_signature_reacts_where_unsaved_page_edits_put_it() {
    let mut rt = app_on(TWICE);
    // Page 2, with the second signature's spot, goes first.
    rt.update(|s, tx| {
        s.reorder_pages(vec![1, 0], tx);
    });
    settle(&mut rt);
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    let at = over_spot(&rt, RowId::Signature(1));
    assert_eq!(
        tooltip_at(&mut rt, at).as_deref(),
        Some(format!("Signed by Test Signer RSA · {INTACT}\n{CHANGED_AFTER}").as_str()),
        "the document timestamp came after it"
    );
}

#[test]
fn assistive_technology_reads_a_visible_signature_as_a_button_named_by_who_signed() {
    let rt = app_on(TWICE);
    let tree = rt.accessibility_tree();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Signed by Test Signer EC"))
        .expect("the first signature's spot");
    assert_eq!(
        node.description(),
        Some(format!("Unchanged since signing\nSigner not verified\n{CHANGED_AFTER}").as_str()),
        "the name not again"
    );
    // The document timestamp has no visible spot: only the tab shows it.
    let spots: Vec<&str> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label())
        .filter(|l| l.contains(" by Test "))
        .collect();
    assert_eq!(spots, ["Signed by Test Signer EC", "Signed by Test Signer RSA"]);
}

#[test]
fn a_click_on_a_signature_commits_the_typing_and_closes_a_comment_card() {
    let mut rt = app_on(TWICE);
    // A highlight on page 1, its card open, its text typed but not committed.
    select_on(&mut rt, 0, "Signed twice");
    press(&mut rt, "mark");
    click_comment(&mut rt, 0, 0);
    assert!(rt.state.per_doc.card_text.focused, "the card's field has the keys");
    type_key(&mut rt, "Typed before the click.", Mods::default());
    // As assistive technology presses it, without a pointer press to take the field's focus.
    let id = AnnotationId::SignatureField(SpotId { page: 0, row: RowId::Signature(0) });
    rt.update(|s, tx| s.press_annotation(id, tx));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card, None, "the card closed");
    let texts: Vec<Option<String>> = reopened(&rt).comments(0).into_iter().map(|c| c.text).collect();
    assert_eq!(texts, [Some("Typed before the click.".to_string())], "the typing kept");
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(0)));
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Escape);
    assert!(!list_has_keys(&rt), "Esc goes back to the document, no card to close first");
}

#[test]
fn a_drag_from_a_signature_is_the_tools_drag_and_opens_nothing() {
    let mut rt = app_on(TWICE);
    type_key(&mut rt, "h", Mods::default());
    let (x, y) = over_spot(&rt, RowId::Signature(0));
    let before = rt.state.scroll.get();
    drag(&mut rt, (x, y), &[(x, y - 40.0), (x, y - 80.0)]);
    settle(&mut rt);
    assert_ne!(rt.state.scroll.get(), before, "it panned");
    assert!(!rt.state.sidebar_shown(), "no tab opened");
    assert_eq!(rt.state.per_doc.signature_list.selected(), None);
}

#[test]
fn a_signature_on_a_deleted_page_has_no_spot_and_the_others_move_with_their_pages() {
    let mut rt = app_on(TWICE);
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    let spots = |page| rt.state.per_doc.signature_list.spots_on(page).into_iter().map(|s| s.id.row).collect::<Vec<_>>();
    assert_eq!(spots(0), [RowId::Signature(1)], "the second signature's page is page 1 now");
    assert!(rt.presented(&crate::signature_spots::element_key(SpotId { page: 0, row: RowId::Signature(1) })).is_some());
    assert!(
        rt.state.per_doc.signature_list.spot(RowId::Signature(0)).is_some_and(|s| s.page.is_none()),
        "the first's page is gone"
    );
}
