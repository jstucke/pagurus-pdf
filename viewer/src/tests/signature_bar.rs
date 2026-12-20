//! App tests for the signature bar (see the glossary: Signature): above a signed document,
//! below the toolbar, saying the check is under way, then summing it up: who signed and two
//! statements, each with its symbol, in the danger look only for a broken signature; its
//! Signatures button; closing it until the document is opened again; and no bar without a
//! signature or document timestamp, usage rights alone among them.

use rune::accesskit::{Live, Role};

use super::comments::click_comment;
use super::edits::press;
use super::marks::select_on;
use super::save::{TempDir, ctrl_s};
use super::signatures::{
    BROKEN, BYTE_RANGE, CERTIFIED, ENCRYPTED, FORM, ISSUED, ISSUED_TWICE, SIGNED, TWICE, UNSUPPORTED, app_trusting,
    list_has_keys, statements,
};
use super::*;
use crate::sidebar::SidebarTab;
use crate::signature_bar::{CHECKING, FAILED};

const CERTIFIED_COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-certified-comments.pdf");
const USAGE_RIGHTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-usage-rights.pdf");

/// The bar's key.
const BAR: &str = "signature-bar";

/// What the bar says first, if it shows: who signed, or all there is to say.
fn bar_text(rt: &Runtime<State>) -> Option<String> {
    overlay(rt, BAR)?;
    let (text, _) = overlay(rt, "signature-bar-text")?;
    text.text
}

/// The statements of a document signed once, with nothing after that.
const UNCHANGED: [(&str, &str); 2] = [("Unchanged since signing", "check"), ("Signer not verified", "warning")];
/// Those of `TWICE`, whose newest is a document timestamp.
const TWICE_UNCHANGED: [(&str, &str); 2] =
    [("Unchanged since the last timestamp", "check"), ("Signers not verified", "warning")];

/// Asserts that the bar's statements are `expected`, each with the name of its symbol.
#[track_caller]
fn assert_says(rt: &Runtime<State>, expected: [(&str, &'static str); 2], why: &str) {
    assert_eq!(statements(rt, BAR), expected.map(|(text, symbol)| (text.to_string(), symbol)), "{why}");
}

/// Is the element keyed `key` drawn, and not on its way out (as the bar is once closed)?
fn showing(rt: &Runtime<State>, key: &str) -> bool {
    rt.presented(key).is_some() && overlay(rt, key).is_some()
}

#[test]
fn all_intact_names_who_signed_then_says_its_unchanged_and_the_signer_not_verified_each_with_its_symbol() {
    for (path, who, says) in [
        (SIGNED, "Signed by Test Signer RSA", UNCHANGED),
        (CERTIFIED, "Certified by Test Signer RSA", UNCHANGED),
        // The document timestamp isn't a signer.
        (TWICE, "Signed by Test Signer EC and 1 other", TWICE_UNCHANGED),
        (ENCRYPTED, "Signed by Test Signer RSA", UNCHANGED),
    ] {
        let rt = app_on(path);
        assert_eq!(bar_text(&rt).as_deref(), Some(who), "{path}");
        assert!(showing(&rt, "signature-bar-phosphor-seal"), "no check mark beside who signed: {path}");
        assert_says(&rt, says, path);
    }
}

#[test]
fn a_document_changed_after_its_newest_signature_says_so_with_a_caution_sign() {
    let dir = TempDir::new("signature-bar-changed");
    let path = dir.copy_fixture(TWICE, "signed.pdf");
    let mut rt = app_on(path.to_str().unwrap());
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_says(&rt, TWICE_UNCHANGED, "not saved yet: the file hasn't changed");
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    settle(&mut rt);
    assert_eq!(bar_text(&rt).as_deref(), Some("Signed by Test Signer EC and 1 other"));
    let changed = ("The document was changed after the last timestamp", "warning");
    assert_says(&rt, [changed, TWICE_UNCHANGED[1]], "saved");
}

#[test]
fn the_bar_is_green_if_trusted_certificates_verify_every_signer_and_nothing_came_after() {
    // The tests run with the dark theme.
    let green = crate::view::app_kit(true).c.success;
    let says = |content, signers| [(content, "green check"), (signers, "green check")];
    let dir = TempDir::new("signature-bar-trusted");
    for (path, trusted, expected) in [
        (SIGNED, &["signers/test-signer-rsa.pem"][..], says("Unchanged since signing", "Signer verified")),
        (ISSUED, &["issuers/test-root.pem"], says("Unchanged since signing", "Signer verified")),
        (
            ISSUED_TWICE,
            &["issuers/test-root.pem", "signers/test-signer-rsa.pem"],
            says("Unchanged since the last signature", "Signers verified"),
        ),
    ] {
        let rt = app_trusting(path, &dir, trusted);
        assert_says(&rt, expected, path);
        assert!(showing(&rt, "signature-bar-phosphor-seal-check"), "{path}");
        assert_eq!(overlay(&rt, BAR).unwrap().0.fill, green.bg, "{path}");
        assert_eq!(overlay(&rt, "signature-bar-text").unwrap().0.text_color, Some(green.fg), "{path}");
        assert_eq!(overlay(&rt, "signature-bar-phosphor-seal-check").unwrap().0.text_color, Some(green.icon));
    }
    for (path, trusted, expected) in [
        (
            ISSUED_TWICE,
            &["issuers/test-root.pem"][..],
            [("Unchanged since the last signature", "check"), ("Not all signers verified", "warning")],
        ),
        // A document timestamp came after both signatures.
        (
            TWICE,
            &["signers/test-signer-ec.pem", "signers/test-signer-rsa.pem"],
            [("Unchanged since the last timestamp", "check"), ("Signers verified", "check")],
        ),
        // Trusted as a signer's, the root's certificate verifies nobody it issued.
        (ISSUED, &["signers/test-root.pem"], UNCHANGED),
    ] {
        let rt = app_trusting(path, &dir, trusted);
        assert_says(&rt, expected, path);
        assert!(showing(&rt, "signature-bar-phosphor-seal"), "no check mark: {path}");
        assert_ne!(overlay(&rt, BAR).unwrap().0.fill, green.bg, "{path}");
    }
}

#[test]
fn a_document_changed_after_a_verified_signature_is_no_longer_green() {
    let dir = TempDir::new("signature-bar-trusted-changed");
    let path = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = app_trusting(path.to_str().unwrap(), &dir, &["signers/test-signer-rsa.pem"]);
    assert!(showing(&rt, "signature-bar-phosphor-seal-check"));
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    settle(&mut rt);
    assert_says(&rt, [("The document was changed after signing", "warning"), ("Signer verified", "check")], "saved");
    assert!(!showing(&rt, "signature-bar-phosphor-seal-check"));
}

/// Asserts that the text inside the bar's element keyed `key`, as drawn, is inside the bar and
/// clear of its buttons.
#[track_caller]
fn assert_clear_of_the_buttons(rt: &Runtime<State>, key: &str) {
    let place = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0;
    let (element, inside) = overlay(rt, key).unwrap();
    let text = inside.into_iter().chain([element]).find(|e| e.text.is_some()).expect("a text");
    let ([x, y, ..], [w, h]) = (text.rect, text.text_size.unwrap());
    let [bar_x, bar_y, bar_w, bar_h] = place(BAR);
    assert!(x >= bar_x && x + w <= bar_x + bar_w, "{key} is as wide as the bar at most: {x} {w}");
    assert!(y >= bar_y && y + h <= bar_y + bar_h + 0.5, "{key} is inside the bar: {y} {h}");
    for button in ["signature-bar-open", "signature-bar-close"] {
        let [bx, by, _, bh] = place(button);
        assert!(x + w <= bx + 0.5 || y + h <= by + 0.5, "{key} ends before {button}: {x} {y} {w} {h}, {bx} {by}");
        assert!(by + bh <= bar_y + bar_h + 0.5, "{button} is inside the bar");
    }
}

#[test]
fn a_statement_wraps_with_its_symbol_in_a_narrow_window() {
    let mut rt = app_on(SIGNED);
    let place = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0;
    let row = |rt: &Runtime<State>, i| place(rt, &format!("signature-bar-statement{i}"));
    let height = place(&rt, BAR)[3];
    assert_eq!(row(&rt, 0)[1], row(&rt, 1)[1], "side by side in a wide one");
    for width in [640.0, 480.0, 240.0] {
        resize(&mut rt, width, WINDOW.1);
        for (i, symbol) in [(0, "check"), (1, "warning")] {
            assert_clear_of_the_buttons(&rt, &format!("signature-bar-statement{i}"));
            let [x, y, w, h] = row(&rt, i);
            let [sx, sy, sw, sh] = place(&rt, &format!("signature-bar-statement{i}-phosphor-{symbol}"));
            assert!(sx >= x && sx + sw <= x + w && sy >= y && sy + sh <= y + h, "{i}'s symbol is with it at {width}");
        }
    }
    assert!(place(&rt, BAR)[3] > height, "the bar grew");
    assert!(row(&rt, 1)[1] > row(&rt, 0)[1], "the second went below the first");
}

#[test]
fn what_the_bar_says_first_wraps_before_the_buttons() {
    for path in [BROKEN, CERTIFIED] {
        let mut rt = app_on(path);
        for width in [640.0, 480.0, 240.0] {
            resize(&mut rt, width, WINDOW.1);
            assert_clear_of_the_buttons(&rt, "signature-bar-text");
        }
    }
}

#[test]
fn the_bar_leaves_room_for_the_pages_in_the_smallest_window_with_the_sidebar() {
    for path in [TWICE, BROKEN] {
        let mut rt = app_on(path);
        open_sidebar(&mut rt);
        resize(&mut rt, 480.0, 360.0);
        assert_clear_of_the_buttons(&rt, "signature-bar-text");
        let [.., height] = rt.presented("viewport").unwrap().0;
        assert!(height >= 160.0, "the pages have {height} pt: {path}");
    }
}

#[test]
fn a_broken_signature_shows_the_bar_in_the_danger_look_with_an_icon_of_its_own() {
    for path in [BROKEN, BYTE_RANGE] {
        let rt = app_on(path);
        assert_eq!(bar_text(&rt).as_deref(), Some(crate::signature_bar::BROKEN), "{path}");
        assert!(!showing(&rt, "signature-bar-phosphor-seal"));
        assert_eq!(statements(&rt, BAR), [], "{path}");
        // The tests run with the dark theme.
        let danger = crate::view::app_kit(true).c.danger;
        assert_eq!(overlay(&rt, BAR).unwrap().0.fill, danger.bg, "{path}");
        assert_eq!(overlay(&rt, "signature-bar-text").unwrap().0.text_color, Some(danger.fg), "{path}");
        let (icon, _) = overlay(&rt, "signature-bar-phosphor-x-circle").expect("not the caution sign");
        assert_eq!(icon.text_color, Some(danger.icon), "{path}");
    }
}

#[test]
fn a_signature_that_cant_be_checked_is_counted() {
    let rt = app_on(UNSUPPORTED);
    assert_eq!(bar_text(&rt).as_deref(), Some("Signed · 1 signature can't be checked"));
    assert!(showing(&rt, "signature-bar-phosphor-question"));
    assert_eq!(statements(&rt, BAR), []);
}

#[test]
fn no_bar_without_a_signature_usage_rights_alone_among_them() {
    for path in [SAMPLE, USAGE_RIGHTS, FORM] {
        let rt = app_on(path);
        assert!(!showing(&rt, BAR), "{path}");
    }
}

#[test]
fn the_bar_sits_below_the_toolbar_above_the_document() {
    let rt = app_on(SIGNED);
    let toolbar = rt.presented("toolbar").unwrap().0;
    let bar = rt.presented(BAR).unwrap().0;
    let viewport = rt.presented("viewport").unwrap().0;
    assert!(bar[1] >= toolbar[1] + toolbar[3] - 0.5, "below the toolbar: {bar:?} {toolbar:?}");
    assert!(viewport[1] >= bar[1] + bar[3] - 0.5, "above the pages: {viewport:?} {bar:?}");
    assert!((rt.state.viewport[1] - viewport[3]).abs() < 0.5, "the pages fit in what's left");
}

#[test]
fn the_bar_says_its_checking_until_the_check_is_done() {
    let mut rt = app_on(SIGNED);
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes, false));
    rt.frame(1.0 / 60.0);
    assert_eq!(bar_text(&rt).as_deref(), Some(CHECKING));
    rt.poll = Some(poll);
    settle(&mut rt);
    assert!(bar_text(&rt).unwrap().starts_with("Signed by Test Signer RSA"));
    // A document without signature fields shows no bar, also before its check is done.
    rt.poll = None;
    rt.update(|s, tx| s.open(Path::new(SAMPLE), Some(tx)));
    rt.frame(1.0 / 60.0);
    assert!(matches!(rt.state.signature_list.checked(), crate::signature_list::CheckState::Checking));
    assert!(!showing(&rt, BAR));
    // One with them shows "Checking signatures…" as it opens.
    rt.update(|s, tx| s.open(Path::new(TWICE), Some(tx)));
    rt.frame(1.0 / 60.0);
    assert_eq!(bar_text(&rt).as_deref(), Some(CHECKING));
}

#[test]
fn the_signatures_button_opens_the_sidebar_on_the_signatures_tab() {
    let mut rt = app_on(TWICE);
    assert!(!rt.state.sidebar_shown());
    press(&mut rt, "signature-bar-open");
    assert!(rt.state.sidebar_shown());
    assert_eq!(rt.state.sidebar_tab(), SidebarTab::Signatures);
    assert!(showing(&rt, "signatures-tab"));
    assert!(list_has_keys(&rt), "the list takes the keys");
    // Shown on another tab, the sidebar turns to Signatures.
    choose_tab(&mut rt, "Pages");
    press(&mut rt, "signature-bar-open");
    assert!(rt.state.sidebar_shown());
    assert_eq!(rt.state.sidebar_tab(), SidebarTab::Signatures);
}

#[test]
fn closing_the_bar_hides_it_through_a_save_until_the_document_is_opened_again() {
    let dir = TempDir::new("signature-bar");
    let path = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = app_on(path.to_str().unwrap());
    let before = rt.state.viewport[1];
    press(&mut rt, "signature-bar-close");
    assert!(!showing(&rt, BAR));
    assert!(rt.state.viewport[1] > before, "the pages take its room");
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    settle(&mut rt);
    assert!(!rt.state.dirty());
    assert!(!showing(&rt, BAR), "the save's check doesn't bring it back");
    open_document(&mut rt, Path::new(SAMPLE));
    open_document(&mut rt, &path);
    assert!(bar_text(&rt).unwrap().starts_with("Signed by Test Signer RSA"), "back as it's opened again");
}

/// The key of the element with the keys.
fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

#[test]
fn closing_the_bar_gives_the_keys_back_to_the_document_not_the_sidebar() {
    let mut rt = app_on(TWICE);
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Pages");
    press(&mut rt, "signature-bar-close");
    assert!(!showing(&rt, BAR));
    assert_eq!(focused(&rt), None, "the document has the keys");
}

#[test]
fn the_signatures_button_takes_the_keys_from_a_comment_card_out_of_view() {
    let mut rt = app_on(CERTIFIED_COMMENTS);
    // A highlight on page 1, its card open.
    select_on(&mut rt, 0, "Certified");
    press(&mut rt, "mark");
    click_comment(&mut rt, 0, 0);
    assert!(rt.state.card_text.focused, "the card's field has the keys");
    rt.update(|s, tx| s.go_to_page(1, tx));
    settle(&mut rt);
    assert!(!rt.state.card_shows(), "the card's comment is out of view");
    press(&mut rt, "signature-bar-open");
    assert!(list_has_keys(&rt));
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert!(rt.state.card_shows());
    assert!(list_has_keys(&rt), "the list keeps them as the card shows again: {:?}", focused(&rt));
}

#[test]
fn assistive_technology_hears_the_summary_as_a_status_and_not_the_buttons() {
    let mut rt = app_on(SIGNED);
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes, false));
    rt.frame(1.0 / 60.0);
    let live = |rt: &Runtime<State>| -> Vec<(Role, String)> {
        let tree = rt.accessibility_tree();
        let mut live: Vec<(Role, String)> = Vec::new();
        for (_, n) in &tree.nodes {
            // Rune's own announcer, always there, has no key.
            if n.author_id().is_some() && n.live().is_some_and(|l| l != Live::Off) {
                // A label: assistive technology on Linux announces names, not values.
                let said = n.label().unwrap_or_default().to_string();
                assert!(n.children().is_empty(), "nothing inside the live region: {said}");
                live.push((n.role(), said));
            }
        }
        live
    };
    assert_eq!(live(&rt).into_iter().map(|(_, said)| said).collect::<Vec<_>>(), [CHECKING]);
    rt.poll = Some(poll);
    settle(&mut rt);
    let said = live(&rt);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].1, "Signed by Test Signer RSA · unchanged since signing · signer not verified");
    assert_ne!(said[0].0, Role::Button);
}

#[test]
fn a_check_that_fails_says_so_on_a_signed_document_and_nothing_on_another() {
    let mut rt = app_on(SIGNED);
    rt.update(|s, _| s.check_signatures(std::sync::Arc::new(b"not a PDF".to_vec()), false));
    settle(&mut rt);
    assert_eq!(bar_text(&rt).as_deref(), Some(FAILED));
    assert!(showing(&rt, "signature-bar-phosphor-question"));
    let mut rt = app_on(SAMPLE);
    rt.update(|s, _| s.check_signatures(std::sync::Arc::new(b"not a PDF".to_vec()), false));
    settle(&mut rt);
    assert!(!showing(&rt, BAR));
}
