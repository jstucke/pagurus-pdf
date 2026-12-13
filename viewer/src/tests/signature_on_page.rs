//! App tests for a signature's spot on its page (see the glossary: Signature), on the document
//! signed twice: its first signature's field is drawn on page 1, its second's on page 2, its
//! document timestamp has none. A spot reacts as a comment's area does: the pointing hand, a
//! tooltip with its signer and result, and a click opening the sidebar on the Signatures tab
//! with its row expanded, without a jump.

use rune::accesskit::Role;

use super::comments::tooltip_at;
use super::signatures::{TWICE, list_has_keys, spot_in_view};
use super::*;
use crate::sidebar::SidebarTab;
use crate::signature_list::{CHANGED_AFTER, INTACT};

/// Window point in the middle of signature `i`'s spot, where its field is now.
fn over_signature(rt: &Runtime<State>, i: usize) -> (f32, f32) {
    let spot = rt.state.signature_list.spot(i).expect("a spot");
    let (page, r) = (spot.page.expect("on a page"), spot.rect.expect("visible"));
    over_page(rt, page, ((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

#[test]
fn resting_on_a_signature_shows_its_signer_and_result() {
    let mut rt = app_on(TWICE);
    let at = over_signature(&rt, 0);
    let intact = INTACT.to_lowercase();
    assert_eq!(
        tooltip_at(&mut rt, at).as_deref(),
        Some(format!("Signed by Test Signer EC · {intact}\n{CHANGED_AFTER}").as_str()),
        "signed again after it"
    );
}

#[test]
fn a_click_opens_the_signatures_tab_with_its_row_expanded_without_a_jump() {
    let mut rt = app_on(TWICE);
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    assert!(spot_in_view(&rt, 1), "page 2's signature in view");
    let at = over_signature(&rt, 1);
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(rt.state.sidebar_shown());
    assert_eq!(rt.state.sidebar_tab(), SidebarTab::Signatures);
    assert_eq!(rt.state.signature_list.selected(), Some(1));
    assert!(overlay(&rt, "signature1-details").is_some(), "its row expanded");
    assert!(list_has_keys(&rt), "the list takes the keys");
    assert_eq!(rt.state.page, 1, "still on page 2");
    assert!(spot_in_view(&rt, 1), "the signature still in view");
    assert!(!rt.state.history.can_go_back(), "no jump to come back from");
}

#[test]
fn the_pointing_hand_shows_over_a_signature_with_either_tool() {
    let mut rt = app_on(TWICE);
    for tool in ["v", "h"] {
        type_key(&mut rt, tool, Mods::default());
        let at = over_signature(&rt, 0);
        assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer, "tool {tool}");
    }
}

#[test]
fn a_signature_reacts_only_once_its_check_is_done() {
    let mut rt = app_on(TWICE);
    let at = over_signature(&rt, 0);
    // The document opened again, its check's result not taken yet: no polling for a while.
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes, true));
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
    let at = over_signature(&rt, 1);
    let intact = INTACT.to_lowercase();
    assert_eq!(
        tooltip_at(&mut rt, at).as_deref(),
        Some(format!("Signed by Test Signer RSA · {intact}\n{CHANGED_AFTER}").as_str()),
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
    assert_eq!(node.description(), Some(format!("{INTACT}\n{CHANGED_AFTER}").as_str()), "the name not again");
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
