//! App tests for the sidebar's Signatures tab (see the glossary: Signature): its rows, oldest
//! first, with their icon, signer or service, time and "Certifying" tag; the selected row's
//! statements, each with its symbol, and details; Enter and a double-click jumping to a
//! signature's spot; the list's keys; the check under way, repeated after a save; and documents
//! without signatures, the form view's among them.

use rune::accesskit::Role;

use super::edits::press;
use super::save::{TempDir, ctrl_s};
use super::*;
use crate::signature_list::{CHANGED_AFTER, LIST, RowId, row_key};

pub(super) const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
pub(super) const CERTIFIED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-certified.pdf");
pub(super) const TWICE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-twice.pdf");
/// Signed with a certificate issued under the test root, `fixtures/test-root.pem`; and that one
/// signed by the RSA signer too.
pub(super) const ISSUED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-issued.pdf");
pub(super) const ISSUED_TWICE: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-issued-twice.pdf");
pub(super) const BROKEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-broken.pdf");
pub(super) const BYTE_RANGE: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-byterange.pdf");
pub(super) const UNSUPPORTED: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-unsupported.pdf");
pub(super) const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-encrypted.pdf");
pub(super) const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

/// The viewer on `path`, the reader trusting the certificates `trusted` alone: files of the
/// fixtures, each with the folder of its kind before its name, put beside settings in `dir`.
pub(super) fn app_trusting(path: &str, dir: &TempDir, trusted: &[&str]) -> Runtime<State> {
    let folder = dir.path("trusted-certificates");
    let _ = std::fs::remove_dir_all(&folder);
    for file in trusted {
        let (kind, name) = file.split_once('/').unwrap();
        std::fs::create_dir_all(folder.join(kind)).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name);
        std::fs::copy(fixture, folder.join(file)).unwrap();
    }
    let mut rt = app_on(path);
    rt.state.settings_file = Some(dir.path("settings.toml"));
    open_document(&mut rt, Path::new(path));
    rt
}

/// The viewer on `path` with the sidebar open on the Signatures tab.
pub(super) fn on_signatures(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    open_sidebar(&mut rt);
    choose_tab(&mut rt, "Signatures");
    assert!(overlay(&rt, "signatures-tab").is_some(), "the Signatures tab shows");
    rt
}

/// The texts the tab shows, in order, its heading first.
pub(super) fn tab_texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "signatures-tab")
}

/// The texts row `id` shows, in order.
pub(super) fn row_texts(rt: &Runtime<State>, id: RowId) -> Vec<String> {
    overlay_texts(rt, &row_key(id))
}

/// Is the element keyed `key` drawn?
pub(super) fn shown(rt: &Runtime<State>, key: &str) -> bool {
    rt.presented(key).is_some()
}

/// The statements under `key`, a selected row's or the signature bar's, each with the name of its
/// symbol's icon ("green check" for a green one). Asserts that both have the colors of that
/// symbol, a check mark the text's if it isn't green.
pub(super) fn statements(rt: &Runtime<State>, key: &str) -> Vec<(String, &'static str)> {
    // The tests run with the dark theme.
    let c = crate::view::app_kit(true).c;
    let in_green_bar = overlay(rt, key).is_some_and(|(e, _)| e.fill == c.success.bg);
    let ink = if in_green_bar { c.success.fg } else { rune::tok::theme(true).text };
    // Each icon, its color and its text's.
    let looks = [
        ("check", ink, ink),
        ("warning", c.warning.icon, ink),
        ("x-circle", c.danger.icon, c.danger.fg),
        ("question", c.text_muted, c.text_muted),
    ];
    (0..)
        .map(|i| format!("{key}-statement{i}"))
        .take_while(|key| overlay(rt, key).is_some())
        .map(|key| {
            let icon = |name: &str| overlay(rt, &format!("{key}-phosphor-{name}")).map(|(icon, _)| icon.text_color);
            let shown = looks.into_iter().find_map(|(name, color, text)| Some((name, color, text, icon(name)?)));
            let (_, inside) = overlay(rt, &key).unwrap();
            let said = inside.into_iter().find(|e| e.text.is_some()).expect("a text");
            let (name, text_color) = shown.map_or(("none", ink), |(name, color, text, drawn)| {
                if name == "check" && drawn == Some(c.success.icon) {
                    return ("green check", text);
                }
                assert_eq!(drawn, Some(color), "{name}'s color");
                (name, text)
            });
            assert_eq!(said.text_color, Some(text_color), "the color of the text beside {name}");
            (said.text.unwrap(), name)
        })
        .collect()
}

/// Clicks row `id`'s title `times` times, scrolled into view first.
pub(super) fn click_row(rt: &mut Runtime<State>, id: RowId, times: usize) {
    rt.update(|_, tx| tx.scroll_into_view_in(LIST, row_key(id)));
    settle(rt);
    let [x, y, w, _] = rt.presented(&row_key(id)).expect("the row shows").0;
    click(rt, (x + w / 2.0, y + 12.0), times);
    settle(rt);
}

/// Does the list have the keys?
pub(super) fn list_has_keys(rt: &Runtime<State>) -> bool {
    rt.elements().into_iter().any(|e| e.key.as_deref() == Some(LIST) && e.focused)
}

/// Is row `id`'s spot, where its field is now, entirely in view?
pub(super) fn spot_in_view(rt: &Runtime<State>, id: RowId) -> bool {
    let s = &rt.state;
    let spot = s.signature_list.spot(id).expect("a spot");
    let (page, r) = (spot.page.unwrap(), spot.rect.unwrap());
    let at = |x, y| s.viewport_point(crate::position::Position { page, point: pdfcore::Point::new(x, y) }).unwrap();
    let ([x0, y0], [x1, y1]) = (at(r.x0, r.y0), at(r.x1, r.y1));
    let [w, h] = s.viewport;
    x0 >= 0.0 && y0 >= 0.0 && x1 <= w && y1 <= h
}

#[test]
fn the_rows_go_oldest_first_naming_the_signer_or_the_timestamp_service_and_the_time() {
    let rt = on_signatures(TWICE);
    assert_eq!(
        tab_texts(&rt),
        [
            "Signatures",
            "Test Signer EC",
            "14 Dec 2026 09:30 UTC",
            "Test Signer RSA",
            "14 Dec 2026 10:30 UTC",
            "Document timestamp",
            "Test Timestamp Service",
            "14 Dec 2026 11:30 UTC",
        ]
    );
    for i in 0..3 {
        assert!(shown(&rt, &format!("{}-phosphor-seal", row_key(RowId::Signature(i)))), "row {i}: intact's seal");
    }
    // Assistive technology hears each row's name, and its time and result after it.
    let tree = rt.accessibility_tree();
    let rows: Vec<(String, String)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListBoxOption)
        .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.description().unwrap_or_default().to_string()))
        .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].0, "Document timestamp, Test Timestamp Service");
    let said = format!("14 Dec 2026 09:30 UTC\nUnchanged since signing\nSigner not verified\n{CHANGED_AFTER}\n");
    assert!(rows[0].1.starts_with(&said), "{:?}", rows[0].1);
}

#[test]
fn a_certifying_signature_carries_the_tag() {
    let rt = on_signatures(CERTIFIED);
    assert_eq!(row_texts(&rt, RowId::Signature(0)), ["Test Signer RSA", "Certifying", "14 Dec 2026 09:30 UTC"]);
    let rt = on_signatures(SIGNED);
    assert_eq!(
        row_texts(&rt, RowId::Signature(0)),
        ["Test Signer RSA", "14 Dec 2026 09:30 UTC"],
        "no tag on an approval signature"
    );
}

#[test]
fn a_click_expands_a_row_to_its_details_one_at_a_time_and_gives_the_list_the_keys() {
    let mut rt = on_signatures(TWICE);
    assert!(!shown(&rt, "signature0-details"), "none expanded to start with");
    click_row(&mut rt, RowId::Signature(0), 1);
    assert!(list_has_keys(&rt));
    assert_eq!(
        row_texts(&rt, RowId::Signature(0)),
        [
            "Test Signer EC",
            "14 Dec 2026 09:30 UTC",
            "Unchanged since signing",
            "Signer not verified",
            CHANGED_AFTER,
            "The certificate is self-signed and isn't trusted",
            "Signed 14 Dec 2026 09:30 UTC, by the signer's computer's clock",
            "Subject: CN=Test Signer EC,O=Pagurus PDF tests",
            "Issuer: CN=Test Signer EC,O=Pagurus PDF tests",
            "Valid from 13 Dec 2026 to 10 Dec 2036",
            "Serial number: 5041475552555302",
            "Format: adbe.pkcs7.detached, SHA-256, ECDSA P-256",
            "Field: First, page 1",
            "Trust this certificate…",
        ]
    );
    click_row(&mut rt, RowId::Signature(2), 1);
    assert!(!shown(&rt, "signature0-details"), "the first closed");
    let timestamp = row_texts(&rt, RowId::Signature(2));
    assert!(
        timestamp.contains(&"Timestamped 14 Dec 2026 11:30 UTC, by the timestamp service's clock".to_string()),
        "{timestamp:?}"
    );
    assert!(!timestamp.contains(&CHANGED_AFTER.to_string()), "nothing after the last revision");
    let tree = rt.accessibility_tree();
    let expanded: Vec<Option<bool>> =
        tree.nodes.iter().filter(|(_, n)| n.role() == Role::ListBoxOption).map(|(_, n)| n.is_expanded()).collect();
    assert_eq!(expanded, [Some(false), Some(false), Some(true)]);
}

#[test]
fn an_intact_signature_says_its_unchanged_and_its_signer_not_verified_each_with_its_symbol() {
    let mut rt = on_signatures(SIGNED);
    assert!(shown(&rt, "signature0-phosphor-seal"), "the signature as a whole gets no check mark");
    assert_eq!(statements(&rt, "signature0"), [], "none on a row not selected");
    click_row(&mut rt, RowId::Signature(0), 1);
    assert_eq!(
        statements(&rt, "signature0"),
        [("Unchanged since signing".into(), "check"), ("Signer not verified".into(), "warning")]
    );
    assert!(shown(&rt, "signature0-phosphor-seal"), "nor does it when selected");
    // Followed by another signature and a document timestamp.
    let mut rt = on_signatures(TWICE);
    click_row(&mut rt, RowId::Signature(0), 1);
    assert_eq!(
        statements(&rt, "signature0"),
        [
            ("Unchanged since signing".into(), "none"),
            ("Signer not verified".into(), "warning"),
            (CHANGED_AFTER.into(), "warning"),
        ],
        "no check mark: the document isn't as it was signed"
    );
    click_row(&mut rt, RowId::Signature(2), 1);
    assert_eq!(
        statements(&rt, "signature2"),
        [("Unchanged since timestamping".into(), "check"), ("Service not verified".into(), "warning")]
    );
}

#[test]
fn a_verified_signature_gets_a_green_check_mark_and_says_through_whom_if_nothing_came_after() {
    let dir = TempDir::new("signatures-trusted");
    let on_signatures = |path, trusted: &[&str]| {
        let mut rt = app_trusting(path, &dir, trusted);
        open_sidebar(&mut rt);
        choose_tab(&mut rt, "Signatures");
        rt
    };
    let mut rt = on_signatures(ISSUED, &["issuers/test-root.pem"]);
    // The tests run with the dark theme.
    let green = crate::view::app_kit(true).c.success.icon;
    let (seal, _) = overlay(&rt, "signature0-phosphor-seal-check").expect("a check mark for the whole signature");
    assert_eq!(seal.text_color, Some(green));
    click_row(&mut rt, RowId::Signature(0), 1);
    assert_eq!(
        statements(&rt, "signature0"),
        [("Unchanged since signing".into(), "green check"), ("Signer verified".into(), "green check")]
    );
    let texts = row_texts(&rt, RowId::Signature(0));
    let clock = "Signed 14 Dec 2026 09:30 UTC, by the signer's computer's clock";
    assert_eq!(texts[4..7], ["Trusted through Test Root", "Revocation not checked", clock]);
    // Not for one with another after it.
    let mut rt = on_signatures(ISSUED_TWICE, &["issuers/test-root.pem"]);
    assert!(shown(&rt, "signature0-phosphor-seal") && shown(&rt, "signature1-phosphor-seal"));
    click_row(&mut rt, RowId::Signature(0), 1);
    assert_eq!(
        statements(&rt, "signature0"),
        [
            ("Unchanged since signing".into(), "none"),
            ("Signer verified".into(), "check"),
            (CHANGED_AFTER.into(), "warning"),
        ]
    );
    let mut rt = on_signatures(ISSUED, &[]);
    click_row(&mut rt, RowId::Signature(0), 1);
    let why = row_texts(&rt, RowId::Signature(0))[4].clone();
    assert_eq!(why, "Issued by Test Root, which isn't trusted");
}

#[test]
fn up_down_home_and_end_choose_rows_and_esc_goes_back_to_the_document() {
    let mut rt = on_signatures(TWICE);
    click_row(&mut rt, RowId::Signature(0), 1);
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(1)));
    let tree = rt.accessibility_tree();
    let node = |id| tree.nodes.iter().find(|(i, _)| *i == id).map(|(_, n)| n);
    let (_, list) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::ListBox && n.label() == Some("Signatures"))
        .expect("the list");
    let active = list.active_descendant().and_then(node).and_then(|n| n.label());
    assert_eq!(active, Some("Test Signer RSA"), "the row assistive technology follows");
    assert!(shown(&rt, "signature1-details") && !shown(&rt, "signature0-details"));
    press_key(&mut rt, Key::End);
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(2)));
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(2)), "stops at the end");
    press_key(&mut rt, Key::Home);
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(0)));
    press_key(&mut rt, Key::Up);
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(0)), "stops at the start");
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Escape);
    assert!(!list_has_keys(&rt), "back to the document");
    assert_eq!(rt.state.signature_list.selected(), Some(RowId::Signature(0)), "the row stays chosen");
}

#[test]
fn enter_or_a_double_click_jumps_to_a_signatures_spot_and_back_returns() {
    let mut rt = on_signatures(TWICE);
    click_row(&mut rt, RowId::Signature(1), 1);
    assert!(!spot_in_view(&rt, RowId::Signature(1)), "on page 2, out of view: a click doesn't jump");
    press_key(&mut rt, Key::Enter);
    assert!(spot_in_view(&rt, RowId::Signature(1)), "Enter jumped to it");
    assert!(rt.state.history.can_go_back());
    rt.update(|s, tx| s.go_back(tx));
    settle(&mut rt);
    assert!(!spot_in_view(&rt, RowId::Signature(1)), "Back returns");
    click_row(&mut rt, RowId::Signature(1), 2);
    assert!(spot_in_view(&rt, RowId::Signature(1)), "a double-click jumps too");
    // A document timestamp has no spot: nothing moves.
    let before = rt.state.scroll.get();
    click_row(&mut rt, RowId::Signature(2), 1);
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.scroll.get(), before);
}

#[test]
fn the_jump_finds_the_spot_where_unsaved_page_edits_put_it() {
    let mut rt = on_signatures(TWICE);
    // Page 2, with the second signature's spot, goes first, and the view to the end.
    rt.update(|s, tx| {
        s.reorder_pages(vec![1, 0], tx);
    });
    settle(&mut rt);
    rt.update(|s, tx| s.jump_to(0.0, f32::MAX, tx));
    settle(&mut rt);
    assert!(!spot_in_view(&rt, RowId::Signature(1)));
    click_row(&mut rt, RowId::Signature(1), 1);
    press_key(&mut rt, Key::Enter);
    assert!(spot_in_view(&rt, RowId::Signature(1)), "on page 1 now");
    assert_eq!(rt.state.signature_list.spot(RowId::Signature(1)).and_then(|s| s.page), Some(0));
    // Deleted, it has no spot to jump to.
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(rt.state.signature_list.spot(RowId::Signature(1)).and_then(|s| s.page), None);
    let before = rt.state.scroll.get();
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.scroll.get(), before, "nothing to jump to");
    assert_eq!(
        row_texts(&rt, RowId::Signature(1))[0],
        "Test Signer RSA",
        "the row stays: the file on disk still has it"
    );
}

#[test]
fn a_broken_signature_shows_a_cross_and_one_that_cant_be_checked_a_question_mark_saying_why() {
    for (path, icon, why) in [
        (BROKEN, "x-circle", "Changed or damaged since signing"),
        (BYTE_RANGE, "x-circle", "The signature doesn't cover its whole revision"),
        (UNSUPPORTED, "question", "Can't be checked: its format (adbe.x509.rsa_sha1) isn't supported"),
    ] {
        let mut rt = on_signatures(path);
        // The tests run with the dark theme.
        let c = crate::view::app_kit(true).c;
        let (row_icon, _) = overlay(&rt, &format!("signature0-phosphor-{icon}")).expect(path);
        assert_eq!(row_icon.text_color, Some(if icon == "x-circle" { c.danger.icon } else { c.text_muted }), "{path}");
        click_row(&mut rt, RowId::Signature(0), 1);
        assert_eq!(statements(&rt, "signature0"), [(why.to_string(), icon)], "{path}");
    }
    let rt = on_signatures(UNSUPPORTED);
    assert_eq!(row_texts(&rt, RowId::Signature(0))[0], "Unknown signer");
}

#[test]
fn an_encrypted_signed_document_is_checked_as_any_other() {
    let rt = on_signatures(ENCRYPTED);
    assert_eq!(row_texts(&rt, RowId::Signature(0)), ["Test Signer RSA", "14 Dec 2026 09:30 UTC"]);
    assert!(shown(&rt, "signature0-phosphor-seal"));
}

#[test]
fn a_document_without_signatures_says_so_also_in_the_form_view_whose_usage_rights_arent_listed() {
    let rt = on_signatures(super::SAMPLE);
    assert_eq!(tab_texts(&rt), ["Signatures", "No signatures"]);
    let rt = on_signatures(FORM);
    assert!(rt.state.form_view());
    assert_eq!(tab_texts(&rt), ["Signatures", "No signatures"]);
}

#[test]
fn the_tab_says_its_checking_until_the_check_is_done() {
    let mut rt = on_signatures(SIGNED);
    click_row(&mut rt, RowId::Signature(0), 1);
    // A check whose result isn't taken yet: no polling for a frame.
    rt.poll = None;
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    rt.update(|s, _| s.check_signatures(bytes, false));
    rt.frame(1.0 / 60.0);
    assert_eq!(tab_texts(&rt), ["Signatures", "Checking signatures…"]);
    assert!(list_has_keys(&rt), "the list keeps the keys while it checks");
    rt.poll = Some(poll);
    settle(&mut rt);
    assert_eq!(
        rt.state.signature_list.selected(),
        Some(RowId::Signature(0)),
        "the same signatures: the row stays chosen"
    );
    assert!(shown(&rt, "signature0-details"));
    assert!(list_has_keys(&rt));
    // Another document without signatures: the keys stay in the list, not on the switcher.
    open_document(&mut rt, Path::new(super::SAMPLE));
    assert_eq!(tab_texts(&rt), ["Signatures", "No signatures"]);
    assert!(list_has_keys(&rt));
    press_key(&mut rt, Key::Escape);
    assert!(!list_has_keys(&rt), "Esc goes back to the document");
}

#[test]
fn the_check_runs_again_after_a_save_and_not_for_edits_not_saved() {
    let dir = TempDir::new("signatures");
    let path = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = on_signatures(path.to_str().unwrap());
    click_row(&mut rt, RowId::Signature(0), 1);
    assert!(!row_texts(&rt, RowId::Signature(0)).contains(&CHANGED_AFTER.to_string()));
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert!(rt.state.dirty());
    assert!(
        !row_texts(&rt, RowId::Signature(0)).contains(&CHANGED_AFTER.to_string()),
        "not saved yet: the file hasn't changed"
    );
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    settle(&mut rt);
    assert!(!rt.state.dirty());
    let texts = row_texts(&rt, RowId::Signature(0));
    assert_eq!(texts[2], "Unchanged since signing", "the signed bytes stay as they were");
    assert!(texts.contains(&CHANGED_AFTER.to_string()), "the saved file has more after them: {texts:?}");
}

#[test]
fn another_document_starts_with_no_row_chosen() {
    let mut rt = on_signatures(TWICE);
    click_row(&mut rt, RowId::Signature(2), 1);
    open_document(&mut rt, Path::new(SIGNED));
    assert_eq!(rt.state.signature_list.selected(), None);
    assert_eq!(tab_texts(&rt), ["Signatures", "Test Signer RSA", "14 Dec 2026 09:30 UTC"]);
}
