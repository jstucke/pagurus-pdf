//! App tests for read-only documents (see the glossary): on an encrypted or certified PDF the
//! thumbnails still browse, while the page actions are disabled, saying why; an approval-signed
//! PDF stays editable.

use rune::accesskit::{Action, Role};

use super::edits::{menu_items, press, right_click_thumb, sizes, toolbar_button};
use super::pages::{click_thumb, selected};
use super::*;

pub(super) const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted.pdf");
pub(super) const CERTIFIED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-certified.pdf");
pub(super) const CERTIFIED_COMMENTS: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-certified-comments.pdf");
pub(super) const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");

const ENCRYPTED_TIP: &str = "Can't edit pages of an encrypted PDF yet";
const SIGNATURE_TIP: &str = "The document's signature doesn't allow page changes";

/// The viewer on `path` with the Pages tab open.
fn pages_app(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    open_sidebar(&mut rt);
    rt
}

/// What assistive technology reads as element `key`'s description.
pub(super) fn description(rt: &Runtime<State>, key: &str) -> Option<String> {
    let tree = rt.accessibility_tree();
    let (_, n) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key)).unwrap_or_else(|| panic!("{key} in the tree"));
    n.description().map(str::to_string)
}

/// The context menu's items as assistive technology reads them: label, description, disabled.
pub(super) fn menu_entries(rt: &Runtime<State>) -> Vec<(String, Option<String>, bool)> {
    let tree = rt.accessibility_tree();
    tree.nodes
        .iter()
        .filter(|(_, n)| matches!(n.role(), Role::MenuItem | Role::MenuItemRadio | Role::MenuItemCheckBox))
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.description().map(str::to_string), n.is_disabled()))
        .collect()
}

/// On a document whose pages can't change for reason `tip`: the action strip's buttons are
/// disabled with `tip` as their tooltip and description, presses (pointer, assistive technology,
/// context menu) change nothing, and the thumbnails still select and jump.
fn page_actions_are_read_only(path: &str, tip: &str) {
    let mut rt = pages_app(path);
    let before = sizes(&rt);
    let actions = [
        ("rotate-left", "Rotate left"),
        ("rotate-right", "Rotate right"),
        ("delete-pages", "Delete"),
        ("insert-pages", "Insert pages…"),
    ];
    for (key, name) in actions {
        assert_eq!(toolbar_button(&rt, key), (Role::Button, name.to_string(), true), "{key} disabled");
        assert_eq!(description(&rt, key).as_deref(), Some(tip), "{key} says why");
        let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
        assert_eq!(tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(), Some(tip), "resting on {key}");
        press(&mut rt, key);
        rt.accessibility_action(key, Action::Click, None);
        settle(&mut rt);
    }
    assert_eq!(sizes(&rt), before, "nothing rotated or deleted");
    assert!(!rt.state.dirty());

    // The thumbnails still browse.
    click_thumb(&mut rt, 1, Mods::default());
    assert_eq!(selected(&rt), [1]);
    assert_eq!(shown_text(&rt, "pageno"), "2 / 2", "jumped to the second page");

    // The context menu opens, its page actions disabled, saying why.
    right_click_thumb(&mut rt, 0);
    let why = Some(tip.to_string());
    assert_eq!(
        menu_entries(&rt),
        [
            ("Rotate left".to_string(), why.clone(), true),
            ("Rotate right".to_string(), why.clone(), true),
            ("Delete".to_string(), why.clone(), true),
            ("Insert pages before…".to_string(), why.clone(), true),
            ("Insert pages after…".to_string(), why, true)
        ]
    );
    press(&mut rt, "thumbmenu-item1");
    press(&mut rt, "thumbmenu-item2");
    press(&mut rt, "thumbmenu-item3");
    assert!(rt.file_dialog().is_none(), "no Insert pages dialog");
    assert_eq!(sizes(&rt), before, "the disabled items changed nothing");

    // Nor does a page edit asked for some other way (a shortcut to come).
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    rt.update(|s, tx| {
        s.reorder_pages(vec![1, 0], tx);
    });
    settle(&mut rt);
    // Nor do Delete, Ctrl+Shift+Arrows, or dragging a thumbnail.
    let ids_before: Vec<_> = rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.id).collect();
    click_thumb(&mut rt, 0, Mods::default());
    press_key(&mut rt, Key::Delete);
    rt.key(KeyEvent { key: Key::Down, mods: Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() } });
    settle(&mut rt);
    let t0 = rt.presented("thumb0").expect("thumb0 drawn").0;
    let t1 = rt.presented("thumb1").expect("thumb1 drawn").0;
    rt.pointer_down(t0[0] + t0[2] / 2.0, t0[1] + t0[3] / 2.0);
    rt.pointer_move(t1[0] + t1[2] / 2.0, t1[1] + t1[3] * 0.8);
    settle(&mut rt);
    assert!(rt.presented("thumb-drop-indicator").is_none(), "no drop indicator on read-only");
    rt.pointer_up(t1[0] + t1[2] / 2.0, t1[1] + t1[3] * 0.8);
    settle(&mut rt);
    let ids_after: Vec<_> = rt.state.doc.as_ref().unwrap().pages.iter().map(|p| p.id).collect();
    assert_eq!(ids_after, ids_before, "pages stayed in order");
    assert_eq!(sizes(&rt), before);
    assert!(!rt.state.can_undo());
}

#[test]
fn an_encrypted_pdf_browses_but_its_pages_cant_change() {
    page_actions_are_read_only(ENCRYPTED, ENCRYPTED_TIP);
}

#[test]
fn a_pdf_certified_against_changes_browses_but_its_pages_cant_change() {
    page_actions_are_read_only(CERTIFIED, SIGNATURE_TIP);
}

#[test]
fn a_pdf_certified_to_allow_comments_still_doesnt_allow_page_changes() {
    page_actions_are_read_only(CERTIFIED_COMMENTS, SIGNATURE_TIP);
    assert!(app_on(CERTIFIED_COMMENTS).state.doc.as_ref().unwrap().restrictions.can_edit_comments(), "comments, later");
}

#[test]
fn an_approval_signed_pdf_stays_editable_and_is_flagged_for_the_save() {
    let mut rt = pages_app(SIGNED);
    assert!(rt.state.doc.as_ref().unwrap().restrictions.has_approval_signature());
    assert_eq!(toolbar_button(&rt, "rotate-right"), (Role::Button, "Rotate right".to_string(), false));
    let [x, y, w, h] = rt.presented("rotate-right").expect("drawn").0;
    assert_eq!(
        tooltip_at(&mut rt, (x + w / 2.0, y + h / 2.0)).as_deref(),
        Some("Rotate right"),
        "the tooltip names the action"
    );
    let before = sizes(&rt);
    press(&mut rt, "rotate-right");
    assert_eq!(sizes(&rt)[0], [before[0][1], before[0][0]]);
    assert!(rt.state.dirty());
    right_click_thumb(&mut rt, 1);
    assert_eq!(
        menu_entries(&rt),
        [
            ("Rotate left".to_string(), None, false),
            ("Rotate right".to_string(), None, false),
            ("Delete".to_string(), None, false),
            ("Insert pages before…".to_string(), None, false),
            ("Insert pages after…".to_string(), None, false)
        ]
    );
    assert_eq!(menu_items(&rt).len(), 5);
}
