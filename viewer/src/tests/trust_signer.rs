//! App tests for "Trust this certificate…" in an expanded row of the Signatures tab: where it
//! shows, what it asks, and that the signer's certificate alone is trusted from then on.

use std::fs;

use pdfcore::{SignaturePlace, SigningDetails};

use super::edits::press;
use super::save::TempDir;
use super::settings::{files_in, fixture, rows, says};
use super::sign::{a11y_focused, at_secs};
use super::signatures::{
    BROKEN, ISSUED, ISSUED_TWICE, SIGNED, TWICE, UNSUPPORTED, app_trusting, click_row, list_has_keys, row_texts, shown,
    statements,
};
use super::*;
use crate::signature_list::{RowId, is_verified};

const RSA: &str = "test-signer-rsa.p12";
/// A CA's own certificate, with a very long subject.
const CA: &str = "test-signer-ca.p12";

/// The viewer on `path` with the Signatures tab open, trusting nothing yet, with settings in `dir`.
fn on_signatures(path: &str, dir: &TempDir) -> Runtime<State> {
    let mut rt = app_trusting(path, dir, &[]);
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Signatures");
    rt
}

/// A copy in `dir` of the document at `path`, signed (once more) with the identity in fixture
/// `p12`; its path.
fn signed_with(p12: &str, path: &str, dir: &TempDir) -> String {
    let p12 = fs::read(fixture(p12)).unwrap();
    let identity = pdfcore::signing::p12::open(&p12, "test").unwrap();
    // 1 Jan 2027.
    let details = SigningDetails { time: at_secs(1_798_761_600), reason: None, location: None, contact: None };
    let original = Arc::new(fs::read(path).unwrap());
    let signed = pdfcore::sign(&original, "", &identity, &SignaturePlace::Invisible { page: 0 }, &details).unwrap();
    let copy = dir.path("signed.pdf");
    fs::write(&copy, &signed[..]).unwrap();
    copy.to_str().unwrap().to_string()
}

/// The key of signature `i`'s "Trust this certificate…".
fn button(i: usize) -> String {
    format!("signature{i}-trust")
}

/// Expands signature `i`'s row and presses its "Trust this certificate…".
fn ask(rt: &mut Runtime<State>, i: usize) {
    click_row(rt, RowId::Signature(i), 1);
    scroll_to_button(rt, i);
    // Later than a double-click would be.
    wait(rt, 1.0);
    press(rt, &button(i));
    assert!(asks(rt), "asks about signature {i}");
}

fn scroll_to_button(rt: &mut Runtime<State>, i: usize) {
    rt.update(move |_, tx| tx.scroll_into_view_in(crate::signature_list::LIST, button(i)));
    settle(rt);
}

fn wait(rt: &mut Runtime<State>, secs: f64) {
    let before = rt.state.now;
    while rt.state.now < before + secs {
        rt.frame(1.0 / 60.0);
    }
}

fn asks(rt: &Runtime<State>) -> bool {
    overlay(rt, "trust-dialog").is_some()
}

/// Whether each signature's signer is verified.
fn verified(rt: &Runtime<State>) -> Vec<bool> {
    rt.state.per_doc.signature_list.rows().iter().map(|r| is_verified(&r.signature)).collect()
}

#[test]
fn trusting_a_signers_certificate_verifies_all_their_signatures_at_once_and_nobody_elses() {
    let dir = TempDir::new("trust-signer");
    // Signed by an issued signer, then twice by the RSA one.
    let file = signed_with(RSA, ISSUED_TWICE, &dir);
    let mut rt = on_signatures(&file, &dir);
    assert_eq!(verified(&rt), [false; 3]);
    assert!(!shown(&rt, &button(1)), "only in the expanded row");

    ask(&mut rt, 1);
    let subject = Some("CN=Test Signer RSA,O=Pagurus PDF tests".to_string());
    assert_eq!((says(&rt, "trust-subject"), says(&rt, "trust-issuer")), (subject.clone(), subject));
    assert_eq!(says(&rt, "trust-valid").as_deref(), Some("13 Dec 2026 to 10 Dec 2036"));
    // As `openssl x509 -fingerprint -sha256` has it.
    let fingerprint =
        "7E:9A:E2:DE:D2:AC:D6:A1:A9:1A:F5:46:B0:FA:2F:4D\nC6:3F:DC:E5:44:21:D2:60:9C:68:B3:ED:98:59:10:AA";
    assert_eq!(says(&rt, "trust-fingerprint").as_deref(), Some(fingerprint));
    assert_eq!(
        says(&rt, "trust-means").as_deref(),
        Some(
            "Signatures made with it while it was valid will show as verified, but not those made with certificates \
             issued under it."
        )
    );
    let compare = says(&rt, "trust-compare");
    assert_eq!(compare.as_deref(), Some("Only trust it if you compared the fingerprint with the signer."));
    // Cancel is what Enter presses; it and Esc change nothing.
    for cancel in [Key::Enter, Key::Escape] {
        assert_eq!(a11y_focused(&rt).as_deref(), Some("trust-cancel"));
        press_key(&mut rt, cancel);
        assert!(!asks(&rt) && files_in(&dir, "signers").is_empty() && verified(&rt) == [false; 3]);
        assert!(list_has_keys(&rt));
        press(&mut rt, &button(1));
    }

    press(&mut rt, "trust-confirm");
    assert!(!asks(&rt) && list_has_keys(&rt));
    assert_eq!(verified(&rt), [false, true, true], "without opening the document again");
    assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(1)));
    assert_eq!(statements(&rt, "signature1")[1], ("Signer verified".into(), "check"));
    let texts = row_texts(&rt, RowId::Signature(1));
    assert!(texts.iter().any(|t| t == "Trusted through the signer's own certificate"), "{texts:?}");
    assert!(!shown(&rt, &button(1)), "nothing left to trust");
    assert_eq!((files_in(&dir, "signers").len(), files_in(&dir, "issuers").len()), (1, 0));

    // The Settings list it, and take it back.
    press(&mut rt, "settings");
    let [(name, about)] = &rows(&rt)[..] else { panic!("one certificate") };
    assert_eq!(name, "Test Signer RSA");
    assert!(about.starts_with("Trusted as a signer · "), "{about}");
    press(&mut rt, "trusted0");
    press(&mut rt, "trusted-remove");
    press(&mut rt, "settings-close");
    assert_eq!(verified(&rt), [false; 3]);
    scroll_to_button(&mut rt, 1);
    assert!(shown(&rt, &button(1)));
}

#[test]
fn only_signatures_that_trusting_would_verify_have_the_button() {
    let dir = TempDir::new("trust-signer-where");
    for (path, i, offered) in [
        (SIGNED, 0, true),
        (ISSUED, 0, true),
        (TWICE, 0, true),
        (TWICE, 2, false), // a document timestamp
        (BROKEN, 0, false),
        (UNSUPPORTED, 0, false),
    ] {
        let mut rt = on_signatures(path, &dir);
        click_row(&mut rt, RowId::Signature(i), 1);
        assert!(shown(&rt, &format!("signature{i}-details")));
        assert_eq!(overlay(&rt, &button(i)).is_some(), offered, "signature {i} of {path}");
    }
    let mut rt = app_trusting(ISSUED, &dir, &["issuers/test-root.pem"]);
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Signatures");
    click_row(&mut rt, RowId::Signature(0), 1);
    assert!(shown(&rt, "signature0-details") && verified(&rt) == [true]);
    assert!(overlay(&rt, &button(0)).is_none(), "verified through its issuer");
}

#[test]
fn a_double_click_on_the_button_leaves_the_question_showing() {
    let dir = TempDir::new("trust-signer-twice");
    let mut rt = on_signatures(SIGNED, &dir);
    click_row(&mut rt, RowId::Signature(0), 1);
    scroll_to_button(&mut rt, 0);
    wait(&mut rt, 1.0);
    let [x, y, w, h] = rt.presented(&button(0)).unwrap().0;
    let at = (x + w / 2.0, y + h / 2.0);
    click(&mut rt, at, 1);
    wait(&mut rt, 0.2);
    let [left, ..] = rt.presented("trust-dialog").expect("asked").0;
    assert!(at.0 < left, "beside the question");
    click(&mut rt, at, 1);
    settle(&mut rt);
    assert!(asks(&rt));
}

#[test]
fn assistive_technology_and_the_keys_reach_the_button() {
    let dir = TempDir::new("trust-signer-keys");
    let mut rt = on_signatures(SIGNED, &dir);
    click_row(&mut rt, RowId::Signature(0), 1);
    let tree = rt.accessibility_tree();
    let button_node = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("signature0-trust")).expect("in the tree");
    assert_eq!(button_node.1.role(), rune::accesskit::Role::Button);
    press_key(&mut rt, Key::Tab);
    assert_eq!(a11y_focused(&rt).as_deref(), Some("signature0-trust"));
    for way in ["Enter", "Space", "assistive technology"] {
        match way {
            "Enter" => press_key(&mut rt, Key::Enter),
            "Space" => {
                space_down(&mut rt);
                space_up(&mut rt);
                settle(&mut rt);
            }
            _ => {
                // Right after a click on the row, which it doesn't complete to a double-click.
                click_row(&mut rt, RowId::Signature(0), 1);
                assert!(rt.accessibility_action("signature0-trust", rune::accesskit::Action::Click, None));
                settle(&mut rt);
            }
        }
        assert!(asks(&rt), "{way}");
        press_key(&mut rt, Key::Escape);
        assert!(!asks(&rt) && list_has_keys(&rt), "{way}");
        press_key(&mut rt, Key::Tab);
        assert_eq!(a11y_focused(&rt).as_deref(), Some("signature0-trust"), "{way}");
    }
    press_key(&mut rt, Key::Enter);
    while a11y_focused(&rt).as_deref() != Some("trust-confirm") {
        press_key(&mut rt, Key::Tab);
    }
    press_key(&mut rt, Key::Enter);
    assert!(!asks(&rt) && verified(&rt) == [true] && list_has_keys(&rt));
}

#[test]
fn a_cas_certificate_is_trusted_as_a_signers() {
    let dir = TempDir::new("trust-signer-ca");
    let mut rt = on_signatures(&signed_with(CA, SAMPLE, &dir), &dir);
    ask(&mut rt, 0);
    press(&mut rt, "trust-confirm");
    assert_eq!(verified(&rt), [true]);
    assert_eq!((files_in(&dir, "signers").len(), files_in(&dir, "issuers").len()), (1, 0));
    press(&mut rt, "settings");
    assert!(rows(&rt)[0].1.starts_with("Trusted as a signer · "), "{:?}", rows(&rt));
}

#[test]
fn a_comment_card_out_of_view_doesnt_take_the_keys_back_later() {
    let dir = TempDir::new("trust-signer-card");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
    let mut rt = on_signatures(&signed_with(RSA, path, &dir), &dir);
    click_row(&mut rt, RowId::Signature(0), 1);
    scroll_to_button(&mut rt, 0);
    super::comments::click_comment(&mut rt, 0, 0);
    let [x, y, w, h] = rt.presented("card-text").expect("the card's field").0;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    rt.update(|s, tx| s.go_to_page(3, tx));
    settle(&mut rt);
    assert!(!shown(&rt, "card-text") && rt.state.per_doc.card_text.focused);
    press(&mut rt, &button(0));
    press_key(&mut rt, Key::Escape);
    rt.update(|s, tx| s.go_to_page(0, tx));
    settle(&mut rt);
    assert!(shown(&rt, "card-text") && list_has_keys(&rt));
}

#[test]
fn a_double_click_whose_second_click_lands_on_the_button_is_its_rows() {
    let dir = TempDir::new("trust-signer-double");
    // Closing the first row's details brings the second's under the pointer.
    let mut landed = false;
    for down in (0..).map(|i| i as f32 * 4.0) {
        let mut rt = on_signatures(TWICE, &dir);
        resize(&mut rt, WINDOW.0, 2000.0);
        click_row(&mut rt, RowId::Signature(0), 1);
        wait(&mut rt, 1.0);
        let [x, y, _, h] = rt.presented("signature1").unwrap().0;
        if down >= h {
            break;
        }
        let at = (x + 50.0, y + down);
        click(&mut rt, at, 1);
        // Until the rows have come to rest, but within a double-click's time.
        wait(&mut rt, 0.4);
        landed |= rt.presented(&button(1)).is_some_and(|(r, ..)| (r[1]..r[1] + r[3]).contains(&at.1));
        click(&mut rt, at, 1);
        settle(&mut rt);
        assert!(!asks(&rt), "{down} points down");
        assert_eq!(rt.state.per_doc.signature_list.selected(), Some(RowId::Signature(1)), "{down} points down");
    }
    assert!(landed, "a second click on the button");
}

#[test]
fn what_keeps_a_certificate_from_being_trusted_is_said_in_a_toast() {
    let dir = TempDir::new("trust-signer-fails");
    let mut rt = on_signatures(SIGNED, &dir);
    let folder = dir.path("trusted-certificates");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("signers"), "not a folder").unwrap();
    ask(&mut rt, 0);
    press(&mut rt, "trust-confirm");
    let said = overlay_texts(&rt, "trustfailed").join(" ");
    assert!(said.starts_with("Couldn't trust the certificate Test Signer RSA: "), "{said}");
    assert_eq!(verified(&rt), [false]);
    // It goes once it works.
    fs::remove_file(folder.join("signers")).unwrap();
    ask(&mut rt, 0);
    press(&mut rt, "trust-confirm");
    assert_eq!(verified(&rt), [true]);
    assert!(overlay(&rt, "trustfailed").is_none());

    // Without a place for settings, there's nothing to ask.
    let mut rt = on_signatures(SIGNED, &dir);
    rt.state.settings_file = None;
    click_row(&mut rt, RowId::Signature(0), 1);
    wait(&mut rt, 1.0);
    press(&mut rt, &button(0));
    assert!(!asks(&rt));
    let said = overlay_texts(&rt, "trustfailed").join(" ");
    assert!(said.contains("without a home folder"), "{said}");
}

#[test]
fn the_question_fits_the_smallest_window_with_its_buttons() {
    let dir = TempDir::new("trust-signer-small");
    // Whatever the length of the certificate's names, what to compare is in view without scrolling.
    for path in [SIGNED.to_string(), signed_with(CA, SAMPLE, &dir)] {
        let mut rt = on_signatures(&path, &dir);
        ask(&mut rt, 0);
        for (width, height) in [WINDOW, (480.0, 360.0)] {
            resize(&mut rt, width, height);
            let [_, y, _, h] = rt.presented("trust-dialog").unwrap().0;
            assert!(y >= 0.0 && y + h <= height);
            let mut last = rt.presented("trust-names").unwrap().0;
            assert!(last[3] >= 40.0, "the names have room, and scroll: {last:?}");
            for key in ["trust-fingerprint", "trust-means", "trust-compare", "trust-confirm"] {
                let place = rt.presented(key).unwrap().0;
                assert!(place[1] >= last[1] + last[3] - 0.5, "{key} at {width}: {place:?} under {last:?}");
                last = place;
            }
            assert!(last[1] + last[3] <= y + h, "{width}");
        }
    }
}

#[test]
fn typing_in_a_comment_card_is_committed_before_the_question() {
    let dir = TempDir::new("trust-signer-typing");
    let path = signed_with(RSA, concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf"), &dir);
    let mut rt = on_signatures(&path, &dir);
    click_row(&mut rt, RowId::Signature(0), 1);
    scroll_to_button(&mut rt, 0);
    super::comments::click_comment(&mut rt, 0, 0);
    let [x, y, w, h] = rt.presented("card-text").expect("the card's field").0;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    type_key(&mut rt, "typed", Mods::default());
    assert!(!rt.state.can_undo());
    wait(&mut rt, 1.0);
    press(&mut rt, &button(0));
    assert!(asks(&rt) && rt.state.can_undo(), "one edit, not lost behind the question");
    let text = rt.state.per_doc.card_text.text.clone();
    type_key(&mut rt, "x", Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card_text.text, text, "the question has the keys");
}
