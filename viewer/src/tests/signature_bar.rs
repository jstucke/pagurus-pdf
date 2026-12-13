//! App tests for the signature bar (see the glossary: Signature): above a signed document,
//! below the toolbar, saying the check is under way, then summing it up, in the warning look
//! only for a broken signature; its Signatures button; closing it until the document is opened
//! again; and no bar without a signature or document timestamp, usage rights alone among them.

use super::edits::press;
use super::save::{TempDir, ctrl_s};
use super::*;
use crate::sidebar::SidebarTab;
use crate::signature_bar::{BROKEN, CHECKING};
use crate::signature_list::LIST;

const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
const CERTIFIED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-certified.pdf");
const TWICE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-twice.pdf");
const BROKEN_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-broken.pdf");
const BYTE_RANGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-byterange.pdf");
const UNSUPPORTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-unsupported.pdf");
const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-encrypted.pdf");
const USAGE_RIGHTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-usage-rights.pdf");
const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

/// The bar's key.
const BAR: &str = "signature-bar";

/// What the bar says, if it shows; its button's label isn't part of it.
fn bar_text(rt: &Runtime<State>) -> Option<String> {
    overlay(rt, BAR)?;
    let (text, _) = overlay(rt, "signature-bar-text")?;
    text.text
}

/// Is the element keyed `key` drawn, and not on its way out?
fn shown(rt: &Runtime<State>, key: &str) -> bool {
    rt.presented(key).is_some() && overlay(rt, key).is_some()
}

/// Does the list have the keys?
fn list_has_keys(rt: &Runtime<State>) -> bool {
    rt.elements().into_iter().any(|e| e.key.as_deref() == Some(LIST) && e.focused)
}

#[test]
fn all_intact_names_who_signed_or_certified_and_that_the_signer_isnt_verified() {
    let rt = app_on(SIGNED);
    assert_eq!(
        bar_text(&rt).as_deref(),
        Some("Signed by Test Signer RSA · unchanged since signing · signer not verified")
    );
    assert!(shown(&rt, "signature-bar-phosphor-seal"));
    let rt = app_on(CERTIFIED);
    assert_eq!(
        bar_text(&rt).as_deref(),
        Some("Certified by Test Signer RSA · unchanged since signing · signer not verified")
    );
    let rt = app_on(TWICE);
    assert_eq!(
        bar_text(&rt).as_deref(),
        Some("Signed by Test Signer EC and 1 other · unchanged since signing · signer not verified"),
        "the document timestamp isn't a signer"
    );
    let rt = app_on(ENCRYPTED);
    assert_eq!(
        bar_text(&rt).as_deref(),
        Some("Signed by Test Signer RSA · unchanged since signing · signer not verified")
    );
}

#[test]
fn a_broken_signature_turns_the_bar_into_a_warning() {
    for path in [BROKEN_FILE, BYTE_RANGE] {
        let rt = app_on(path);
        assert_eq!(bar_text(&rt).as_deref(), Some(BROKEN), "{path}");
        assert!(shown(&rt, "signature-bar-phosphor-warning"), "{path}");
        assert!(!shown(&rt, "signature-bar-phosphor-seal"));
    }
}

#[test]
fn a_signature_that_cant_be_checked_is_counted() {
    let rt = app_on(UNSUPPORTED);
    assert_eq!(bar_text(&rt).as_deref(), Some("Signed · 1 signature can't be checked"));
    assert!(shown(&rt, "signature-bar-phosphor-question"));
    assert!(!shown(&rt, "signature-bar-phosphor-warning"), "the warning look is for broken ones only");
}

#[test]
fn no_bar_without_a_signature_usage_rights_alone_among_them() {
    for path in [SAMPLE, USAGE_RIGHTS, FORM] {
        let rt = app_on(path);
        assert!(!shown(&rt, BAR), "{path}");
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
    assert!(!shown(&rt, BAR));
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
    assert!(shown(&rt, "signatures-tab"));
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
    assert!(!shown(&rt, BAR));
    assert!(rt.state.viewport[1] > before, "the pages take its room");
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    settle(&mut rt);
    assert!(!rt.state.dirty());
    assert!(!shown(&rt, BAR), "the save's check doesn't bring it back");
    open_document(&mut rt, Path::new(SAMPLE));
    open_document(&mut rt, &path);
    assert!(bar_text(&rt).unwrap().starts_with("Signed by Test Signer RSA"), "back as it's opened again");
}
