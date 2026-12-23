//! App tests for the Settings dialog: how it opens, and the trusted certificates it lists, imports
//! and removes, the open document's signatures following at once.

use std::fs;
use std::path::PathBuf;

use rune::accesskit::Role;
use rune::{FileDialogKind, FileDialogOptions, ScriptedFileDialog};

use super::edits::{press, toolbar_button};
use super::read_only::menu_entries;
use super::save::{TempDir, answer_file_dialog};
use super::sign::{announced, focused};
use super::signatures::{ISSUED, SIGNED, app_trusting, shown};
use super::*;
use crate::settings_dialog::LIST;
use crate::signature_list::{CheckState, is_verified};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures");
/// As `openssl x509 -fingerprint -sha256` has it, in the question's two lines.
const ROOT_FINGERPRINT: &str =
    "A9:CC:F3:00:E8:4B:9F:C6:33:63:E1:FF:5E:C9:E0:CE\nBC:21:09:AF:E0:1F:D7:1C:05:78:23:84:CE:35:9A:60";

/// Is the Settings dialog showing, and nothing in its place?
fn settings_shown(rt: &Runtime<State>) -> bool {
    overlay(rt, "settings-dialog").is_some()
}

/// Is the question whether to trust a certificate showing?
fn asks(rt: &Runtime<State>) -> bool {
    overlay(rt, "trust-dialog").is_some()
}

fn ctrl_comma(rt: &mut Runtime<State>) {
    command(rt, ',');
    settle(rt);
}

/// The Settings dialog over the document at `path`, `trusted` being trusted (see
/// [`app_trusting`]), with the folder of `dir`.
fn settings_on(path: &str, dir: &TempDir, trusted: &[&str]) -> Runtime<State> {
    let mut rt = app_trusting(path, dir, trusted);
    press(&mut rt, "settings");
    assert!(settings_shown(&rt));
    rt
}

/// The path of fixture `name`.
pub(super) fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURES).join(name)
}

/// Imports `file` by "Import…", up to the question; returns what the Open dialog asked for.
fn import(rt: &mut Runtime<State>, file: PathBuf) -> FileDialogOptions {
    press(rt, "trusted-import");
    answer_file_dialog(rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(file) })
}

/// What the element keyed `key` says.
pub(super) fn says(rt: &Runtime<State>, key: &str) -> Option<String> {
    overlay(rt, key)?.0.text
}

/// The list's rows: each one's name and what it says about it.
pub(super) fn rows(rt: &Runtime<State>) -> Vec<(String, String)> {
    let row = |i| Some((says(rt, &format!("trusted{i}-name"))?, says(rt, &format!("trusted{i}-about"))?));
    (0..).map_while(row).collect()
}

fn names(rt: &Runtime<State>) -> Vec<String> {
    rows(rt).into_iter().map(|(name, _)| name).collect()
}

/// Which row is chosen, as assistive technology has it.
fn chosen(rt: &Runtime<State>) -> Option<String> {
    let tree = rt.accessibility_tree();
    let (_, list) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some(LIST))?;
    let row = list.active_descendant()?;
    tree.nodes.iter().find(|(id, _)| *id == row)?.1.author_id().map(str::to_string)
}

/// The files in the trusted certificates' folder `kind` of `dir`.
pub(super) fn files_in(dir: &TempDir, kind: &str) -> Vec<PathBuf> {
    let folder = dir.path("trusted-certificates").join(kind);
    fs::read_dir(folder).map(|all| all.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
}

/// Is the open document's signature by a verified signer?
fn verified(rt: &Runtime<State>) -> bool {
    match rt.state.signature_list.checked() {
        CheckState::Done(rows) => is_verified(&rows[0].signature),
        _ => panic!("not checked"),
    }
}

#[test]
fn the_button_and_ctrl_comma_open_the_settings_with_or_without_a_document() {
    for with_document in [true, false] {
        let mut rt = if with_document { app() } else { empty_app() };
        let place = rt.presented("settings").expect("drawn").0;
        assert!(place[0] + place[2] > WINDOW.0 - 16.0, "at the toolbar's end: {place:?}");
        assert_eq!(tooltip_over(&mut rt, "settings").as_deref(), Some("Settings (Ctrl+,)"));
        for way in ["button", "key"] {
            if way == "button" {
                press(&mut rt, "settings")
            } else {
                ctrl_comma(&mut rt)
            }
            assert!(settings_shown(&rt), "{way}");
            let texts = overlay_texts(&rt, "settings-dialog");
            for text in ["Settings", "Signatures", "No trusted certificates", "Import…", "Remove", "Close"] {
                assert!(texts.iter().any(|t| t == text), "{text}: {texts:?}");
            }
            assert_eq!(focused(&rt).as_deref(), Some("settings-close"));
            assert_eq!(toolbar_button(&rt, "settings-close").0, Role::DefaultButton);
            assert!(toolbar_button(&rt, "trusted-remove").2, "nothing to remove");
            press_key(&mut rt, if way == "button" { Key::Escape } else { Key::Enter });
            assert!(!settings_shown(&rt), "{way}");
        }
    }
}

#[test]
fn in_a_narrow_window_the_settings_are_the_first_to_move_into_the_more_menu() {
    let mut rt = app();
    let mut width = WINDOW.0;
    while shown(&rt, "settings") {
        width -= 4.0;
        resize(&mut rt, width, WINDOW.1);
    }
    assert!(shown(&rt, "fitheight") && shown(&rt, "back") && shown(&rt, "hand"), "at {width}");
    press(&mut rt, "more");
    let entries: Vec<_> = menu_entries(&rt).into_iter().map(|(label, ..)| label).collect();
    assert_eq!(entries.last().map(String::as_str), Some("Settings"), "{entries:?}");
    press(&mut rt, "more-settings");
    assert!(settings_shown(&rt) && !rt.state.overlays.more_menu);
}

#[test]
fn typing_in_a_comment_card_goes_nowhere_while_the_settings_show() {
    let mut rt = app_on(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf"));
    super::comments::click_comment(&mut rt, 0, 0);
    let [x, y, w, h] = rt.presented("card-text").expect("the card's field").0;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    assert!(rt.state.card_text.focused);
    let before = rt.state.card_text.text.clone();
    ctrl_comma(&mut rt);
    assert!(settings_shown(&rt));
    type_key(&mut rt, "x", Mods::default());
    settle(&mut rt);
    assert_eq!(rt.state.card_text.text, before);
}

#[test]
fn importing_an_issuers_certificate_asks_first_and_verifies_its_signers_at_once() {
    let dir = TempDir::new("settings-import");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    assert!(!verified(&rt));
    let asked = import(&mut rt, fixture("test-root.pem"));
    assert_eq!(asked.title, "Import a certificate");
    assert!(asked.filters[0].1.starts_with(&["cer", "crt", "pem", "der"].map(String::from)), "{:?}", asked.filters);
    assert!(asks(&rt) && !settings_shown(&rt), "one dialog at a time");
    let subject = Some("CN=Test Root,O=Pagurus PDF tests".to_string());
    assert_eq!((says(&rt, "trust-subject"), says(&rt, "trust-issuer")), (subject.clone(), subject));
    assert_eq!(says(&rt, "trust-valid").as_deref(), Some("13 Dec 2026 to 11 Dec 2036"));
    assert_eq!(says(&rt, "trust-fingerprint").as_deref(), Some(ROOT_FINGERPRINT));
    assert_eq!(
        says(&rt, "trust-means").as_deref(),
        Some("Everyone with a certificate issued under it will show as verified.")
    );
    // Cancel is what Enter presses, and changes nothing.
    assert_eq!(focused(&rt).as_deref(), Some("trust-cancel"));
    press_key(&mut rt, Key::Enter);
    assert!(settings_shown(&rt) && rows(&rt).is_empty() && files_in(&dir, "issuers").is_empty());
    import(&mut rt, fixture("test-root.pem"));
    press_key(&mut rt, Key::Escape);
    assert!(settings_shown(&rt) && rows(&rt).is_empty() && !verified(&rt));

    import(&mut rt, fixture("test-root.pem"));
    press(&mut rt, "trust-confirm");
    assert!(settings_shown(&rt));
    let about = "Trusted as an issuer · issued by Test Root · expires 11 Dec 2036";
    assert_eq!(rows(&rt), [("Test Root".to_string(), about.to_string())]);
    assert_eq!((chosen(&rt).as_deref(), focused(&rt).as_deref()), (Some("trusted0"), Some(LIST)));
    assert!(verified(&rt), "without opening the document again");
    assert!(shown(&rt, "signature-bar-phosphor-seal-check"));
    let files = files_in(&dir, "issuers");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file_name().unwrap(), "Test-Root-a9ccf300e84b9fc6.pem");
    assert!(files_in(&dir, "signers").is_empty());
}

#[test]
fn a_certificate_that_isnt_a_cas_is_imported_as_the_signers_without_its_key() {
    let dir = TempDir::new("settings-signer");
    let mut rt = settings_on(SIGNED, &dir, &[]);
    import(&mut rt, fixture("test-signer-rsa.pem"));
    let means = says(&rt, "trust-means").unwrap();
    assert!(means.starts_with("It's a signer's certificate, not an issuer's"), "{means}");
    press(&mut rt, "trust-confirm");
    assert!(verified(&rt));
    assert!(rows(&rt)[0].1.starts_with("Trusted as a signer"));
    let files = files_in(&dir, "signers");
    assert!(files.len() == 1 && files_in(&dir, "issuers").is_empty());
    let written = fs::read_to_string(&files[0]).unwrap();
    assert!(written.starts_with("-----BEGIN CERTIFICATE-----") && !written.contains("PRIVATE"), "{written}");
}

/// A CA's certificate for web servers alone (`extendedKeyUsage=serverAuth`), made with OpenSSL.
const WEB_CA: &str = "\
-----BEGIN CERTIFICATE-----
MIIBlzCCATygAwIBAgIUOe3PA7RcmMdRVsvPd6l7o8ZDjTowCgYIKoZIzj0EAwIw
FjEUMBIGA1UEAwwLVGVzdCBXZWIgQ0EwHhcNMjYxMjIzMDk0NzQxWhcNMzYxMjIw
MDk0NzQxWjAWMRQwEgYDVQQDDAtUZXN0IFdlYiBDQTBZMBMGByqGSM49AgEGCCqG
SM49AwEHA0IABMbsNrbtRjH/dldnS61KaupuwWULFspgl0RgqiKf5nGvRvRBbOrW
KVtn8TcxlpibnsePxVCycBb/ykZbm8/N2xijaDBmMB0GA1UdDgQWBBRuOzyeW2Qn
HDjymaDRJzZtOUtRMTAfBgNVHSMEGDAWgBRuOzyeW2QnHDjymaDRJzZtOUtRMTAP
BgNVHRMBAf8EBTADAQH/MBMGA1UdJQQMMAoGCCsGAQUFBwMBMAoGCCqGSM49BAMC
A0kAMEYCIQDkdqha3X1yEfsRrLvkLuCEQfnfzuPg2fS+M4XmwIixsAIhALwobKf2
n6xENe2FaggRUyUDu4/KEFGjCvipr+O7zRTe
-----END CERTIFICATE-----
";

#[test]
fn the_question_says_if_a_certificate_can_verify_nobody() {
    let dir = TempDir::new("settings-web-ca");
    let file = dir.path("web.pem");
    fs::write(&file, WEB_CA).unwrap();
    let mut rt = settings_on(ISSUED, &dir, &[]);
    import(&mut rt, file);
    let means = says(&rt, "trust-means").unwrap();
    assert!(means.starts_with("Trusting it will verify nobody"), "{means}");
}

#[test]
fn a_der_file_is_imported_too() {
    let dir = TempDir::new("settings-der");
    let pem = fs::read_to_string(fixture("test-root.pem")).unwrap();
    let base64: String = pem.lines().skip_while(|l| !l.starts_with('-')).filter(|l| !l.starts_with('-')).collect();
    let der = dir.path("root.cer");
    fs::write(&der, decode_base64(&base64)).unwrap();
    let mut rt = settings_on(ISSUED, &dir, &[]);
    import(&mut rt, der);
    assert_eq!(says(&rt, "trust-fingerprint").as_deref(), Some(ROOT_FINGERPRINT));
    press(&mut rt, "trust-confirm");
    assert!(verified(&rt));
}

fn decode_base64(text: &str) -> Vec<u8> {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bytes, mut bits, mut held) = (Vec::new(), 0u32, 0);
    for digit in text.bytes().filter(|&b| b != b'=') {
        bits = bits << 6 | DIGITS.iter().position(|&d| d == digit).unwrap() as u32;
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push((bits >> held) as u8);
        }
    }
    bytes
}

#[test]
fn what_cant_be_imported_is_said_with_the_reason() {
    let dir = TempDir::new("settings-refused");
    let several = dir.path("both.pem");
    let read = |name| fs::read_to_string(fixture(name)).unwrap();
    fs::write(&several, read("test-root.pem") + &read("test-signer-ec.pem")).unwrap();
    let mut rt = settings_on(ISSUED, &dir, &["issuers/test-root.pem"]);
    for (file, why) in [
        (fixture("viewer-test.pdf"), "Couldn't import viewer-test.pdf: it's not a certificate."),
        (fixture("test-signer.md"), "Couldn't import test-signer.md: it's not a certificate."),
        (several, "Couldn't import both.pem: it holds more than one certificate."),
        (fixture("test-root.pem"), "Couldn't import test-root.pem: it's already trusted."),
        (dir.path(""), "it's not a file."),
        (dir.path("gone.pem"), "Couldn't import gone.pem: No such file or directory (os error 2)."),
    ] {
        import(&mut rt, file);
        assert!(settings_shown(&rt) && !asks(&rt), "{why}");
        let said = says(&rt, "settings-note").expect("why");
        assert!(said.ends_with(why), "{said}");
        assert!(announced(&rt).contains(why), "{}", announced(&rt));
        assert_eq!(names(&rt), ["Test Root"]);
    }
    // It goes with the next try, and a canceled file dialog says nothing.
    press(&mut rt, "trusted-import");
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: None });
    assert_eq!(says(&rt, "settings-note"), None);
    assert!(settings_shown(&rt));
}

#[test]
fn without_a_place_for_settings_import_says_so() {
    let mut rt = app();
    press(&mut rt, "settings");
    press(&mut rt, "trusted-import");
    assert!(rt.file_dialog().is_none());
    assert!(says(&rt, "settings-note").unwrap().contains("without a home folder"));
}

#[test]
fn a_certificate_trusted_as_a_signers_can_be_imported_as_the_issuers_it_is() {
    let dir = TempDir::new("settings-both-kinds");
    let mut rt = settings_on(ISSUED, &dir, &["signers/test-root.pem"]);
    assert!(!verified(&rt));
    import(&mut rt, fixture("test-root.pem"));
    press(&mut rt, "trust-confirm");
    assert_eq!(names(&rt), ["Test Root", "Test Root"]);
    assert!(verified(&rt));
}

#[test]
fn an_answer_for_a_dialog_closed_meanwhile_is_dropped() {
    let dir = TempDir::new("settings-late");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    press(&mut rt, "trusted-import");
    press(&mut rt, "settings-close");
    ctrl_comma(&mut rt);
    answer_file_dialog(
        &mut rt,
        ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(fixture("test-root.pem")) },
    );
    assert!(settings_shown(&rt) && !asks(&rt));
}

#[test]
fn remove_takes_effect_at_once_and_a_second_click_removes_no_other() {
    let dir = TempDir::new("settings-remove");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    for name in ["test-root.pem", "test-signer-ec.pem", "test-signer-rsa.pem"] {
        import(&mut rt, fixture(name));
        press(&mut rt, "trust-confirm");
    }
    assert_eq!(names(&rt), ["Test Root", "Test Signer EC", "Test Signer RSA"]);
    assert!(verified(&rt));
    click_on(&mut rt, "trusted0");
    let [x, y, w, h] = rt.presented("trusted-remove").unwrap().0;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 2);
    settle(&mut rt);
    assert_eq!(names(&rt), ["Test Signer EC", "Test Signer RSA"]);
    assert!(files_in(&dir, "issuers").is_empty() && !verified(&rt));
    assert!(toolbar_button(&rt, "trusted-remove").2);
    assert_eq!((chosen(&rt), focused(&rt).as_deref()), (None, Some(LIST)));
}

#[test]
fn the_lists_keys_choose_and_remove_certificates() {
    let dir = TempDir::new("settings-keys");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    for name in ["test-root.pem", "test-signer-ec.pem", "test-signer-rsa.pem"] {
        import(&mut rt, fixture(name));
        press(&mut rt, "trust-confirm");
    }
    for (k, row) in [
        (Key::Home, "trusted0"),
        (Key::Up, "trusted0"),
        (Key::Down, "trusted1"),
        (Key::End, "trusted2"),
        (Key::Down, "trusted2"),
        (Key::Up, "trusted1"),
    ] {
        press_key(&mut rt, k.clone());
        assert_eq!(chosen(&rt).as_deref(), Some(row), "{k:?}");
    }
    press_key(&mut rt, Key::Delete);
    assert_eq!(names(&rt), ["Test Root", "Test Signer RSA"]);
    assert_eq!(chosen(&rt).as_deref(), Some("trusted1"), "the next one");
    press_key(&mut rt, Key::Backspace);
    assert_eq!((names(&rt), chosen(&rt).as_deref()), (vec!["Test Root".to_string()], Some("trusted0")));
    press_key(&mut rt, Key::Delete);
    assert!(rows(&rt).is_empty() && chosen(&rt).is_none());
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Delete);
    press_key(&mut rt, Key::Escape);
    assert!(!settings_shown(&rt));
}

#[test]
fn files_that_arent_used_are_listed_with_the_reason_and_stay() {
    let dir = TempDir::new("settings-unused");
    let mut rt = app_trusting(ISSUED, &dir, &["issuers/test-root.pem", "issuers/test-signer.md"]);
    press(&mut rt, "settings");
    assert_eq!(rows(&rt)[1], ("test-signer.md".into(), "Not used: it's not a certificate".into()));
    press(&mut rt, "trusted1");
    assert!(toolbar_button(&rt, "trusted-remove").2, "it isn't trusted");
    press_key(&mut rt, Key::Delete);
    assert_eq!(files_in(&dir, "issuers").len(), 2);
}

#[test]
fn a_removed_file_with_a_private_key_is_kept_where_nothing_is_trusted() {
    let dir = TempDir::new("settings-key-kept");
    let mut rt = settings_on(SIGNED, &dir, &["signers/test-signer-rsa.pem"]);
    let folder = dir.path("trusted-certificates");
    fs::write(folder.join("test-signer-rsa.pem"), "another").unwrap();
    press(&mut rt, "trusted0");
    press(&mut rt, "trusted-remove");
    assert!(rows(&rt).is_empty() && !verified(&rt));
    let kept = folder.join("1-test-signer-rsa.pem");
    let expected = format!("Its file holds a private key too, so it was kept, as {}.", kept.display());
    assert_eq!(says(&rt, "settings-note"), Some(expected.clone()));
    assert!(announced(&rt).contains(&expected));
    assert_eq!(fs::read(&kept).unwrap(), fs::read(fixture("test-signer-rsa.pem")).unwrap());
    assert_eq!(fs::read(folder.join("test-signer-rsa.pem")).unwrap(), b"another");
}

#[test]
fn the_list_and_the_signatures_follow_a_folder_changed_meanwhile() {
    let dir = TempDir::new("settings-changed");
    let mut rt = settings_on(ISSUED, &dir, &["issuers/test-root.pem"]);
    assert!(verified(&rt));
    fs::copy(fixture("test-signer.md"), &files_in(&dir, "issuers")[0]).unwrap();
    press(&mut rt, "trusted0");
    press(&mut rt, "trusted-remove");
    let said = says(&rt, "settings-note");
    assert_eq!(said.as_deref(), Some("Couldn't remove test-root.pem: it was changed meanwhile."));
    assert_eq!(files_in(&dir, "issuers").len(), 1, "what's there now stays");
    assert_eq!(rows(&rt)[0].1, "Not used: it's not a certificate");
    assert!(!verified(&rt));
    // Trusted meanwhile, by another window say.
    fs::copy(fixture("test-root.pem"), &files_in(&dir, "issuers")[0]).unwrap();
    import(&mut rt, fixture("test-root.pem"));
    assert!(says(&rt, "settings-note").unwrap().ends_with("it's already trusted."));
    assert_eq!(names(&rt), ["Test Root"]);
    assert!(verified(&rt));
}

#[test]
fn a_long_list_scrolls_within_the_dialog_in_the_smallest_window() {
    let dir = TempDir::new("settings-small");
    let mut rt = settings_on(ISSUED, &dir, &["issuers/test-root.pem"]);
    press(&mut rt, "settings-close");
    for i in 0..12 {
        let name = format!("signers/{i:02}-{}.pem", "long name ".repeat(20));
        fs::copy(fixture("test-signer.md"), dir.path("trusted-certificates").join("issuers").join(&name[8..])).unwrap();
    }
    ctrl_comma(&mut rt);
    let long = dir.copy_fixture(SAMPLE, &format!("{}.pem", "W".repeat(200)));
    import(&mut rt, long);
    for (w, h) in [WINDOW, (480.0, 360.0)] {
        resize(&mut rt, w, h);
        press(&mut rt, "trusted-import");
        rt.resolve_file_dialog(None).unwrap();
        for error in [false, true] {
            if error {
                import(&mut rt, dir.path(&format!("{}.pem", "W".repeat(200))));
            }
            let place = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
            let [x, y, dw, dh] = place("settings-dialog");
            assert!(x >= 0.0 && y >= 0.0 && x + dw <= w && y + dh <= h, "{w}: {:?}", [x, y, dw, dh]);
            let list = place(LIST);
            assert!(list[3] >= 48.0, "{w}, {error}: {list:?}");
            let mut last = list[1] + list[3];
            for key in ["trusted-import", "settings-note", "settings-close"] {
                if key == "settings-note" && !error {
                    continue;
                }
                let [_, top, _, height] = place(key);
                assert!(top >= last - 0.5, "{key} in {w}, {error}: {top} under {last}");
                last = top + height;
            }
            assert!(last <= y + dh, "{w}, {error}");
        }
        rt.update(|s, tx| s.choose_trusted(0, tx));
        settle(&mut rt);
        press_key(&mut rt, Key::End);
        let [_, top, _, height] = rt.presented("trusted12").expect("the last row").0;
        let list = rt.presented(LIST).unwrap().0;
        assert!(top < list[1] + list[3] && top + height > list[1], "in view: {top} in {list:?}");
    }
}

#[test]
fn the_question_fits_the_smallest_window_with_its_buttons() {
    let dir = TempDir::new("settings-question-small");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    resize(&mut rt, 480.0, 360.0);
    import(&mut rt, fixture("test-root.pem"));
    let [_, y, _, h] = rt.presented("trust-dialog").unwrap().0;
    let [_, top, _, height] = rt.presented("trust-confirm").unwrap().0;
    assert!(y >= 0.0 && y + h <= 360.0 && top + height <= y + h);
    let size = overlay(&rt, "trust-fingerprint").unwrap().0;
    assert_eq!(size.text_size.unwrap()[1], 2.0 * 18.0, "two lines, none of them wrapped");
}

#[test]
fn an_import_replaces_nothing_in_the_folder() {
    let dir = TempDir::new("settings-names-taken");
    let mut rt = settings_on(ISSUED, &dir, &["issuers/test-signer.md"]);
    let issuers = dir.path("trusted-certificates").join("issuers");
    let name = "Test-Root-a9ccf300e84b9fc6.pem";
    fs::write(issuers.join(name), "notes").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path("elsewhere"), issuers.join(format!("1-{name}"))).unwrap();
    import(&mut rt, fixture("test-root.pem"));
    press(&mut rt, "trust-confirm");
    assert!(verified(&rt));
    assert_eq!(fs::read(issuers.join(name)).unwrap(), b"notes");
    assert!(!dir.path("elsewhere").exists());
    if cfg!(unix) {
        assert!(issuers.join(format!("2-{name}")).is_file());
    }
}

#[test]
fn a_failed_import_shows_what_the_folder_holds_now() {
    let dir = TempDir::new("settings-add-fails");
    let mut rt = settings_on(ISSUED, &dir, &["issuers/test-root.pem"]);
    assert!(verified(&rt));
    import(&mut rt, fixture("test-signer-ec.pem"));
    // Meanwhile.
    let folder = dir.path("trusted-certificates");
    fs::remove_dir_all(folder.join("issuers")).unwrap();
    fs::write(folder.join("signers"), "not a folder").unwrap();
    press(&mut rt, "trust-confirm");
    let said = says(&rt, "settings-note").expect("why");
    assert!(said.starts_with("Couldn't import the certificate of Test Signer EC: "), "{said}");
    assert!(rows(&rt).is_empty() && !verified(&rt));
}

#[cfg(unix)]
#[test]
fn a_kept_file_leaves_the_folders_names_free_and_its_name_is_shown_plainly() {
    let dir = TempDir::new("settings-odd-names");
    let mut rt = settings_on(SIGNED, &dir, &["signers/test-signer-rsa.pem"]);
    press(&mut rt, "settings-close");
    let folder = dir.path("trusted-certificates");
    let odd = "a\nb\u{202e}c\u{2028}d.pem";
    fs::copy(fixture("test-signer-ec.pem"), folder.join("signers").join(odd)).unwrap();
    fs::rename(folder.join("signers/test-signer-rsa.pem"), folder.join("signers/issuers")).unwrap();
    ctrl_comma(&mut rt);
    for (row, kept) in [("trusted0", "a bc d.pem"), ("trusted0", "1-issuers")] {
        press(&mut rt, row);
        press(&mut rt, "trusted-remove");
        let said = says(&rt, "settings-note").unwrap();
        assert_eq!(said, format!("Its file holds a private key too, so it was kept, as {}/{kept}.", folder.display()));
    }
    assert!(folder.join(odd).is_file() && folder.join("1-issuers").is_file() && !folder.join("issuers").exists());
    import(&mut rt, fixture("test-root.pem"));
    press(&mut rt, "trust-confirm");
    assert_eq!(names(&rt), ["Test Root"]);
}

#[test]
fn the_focus_ring_stays_with_the_keys_and_goes_with_the_pointer() {
    let dir = TempDir::new("settings-ring");
    let mut rt = settings_on(ISSUED, &dir, &[]);
    for name in ["test-root.pem", "test-signer-ec.pem", "test-signer-rsa.pem"] {
        import(&mut rt, fixture(name));
        press(&mut rt, "trust-confirm");
    }
    let ring = |rt: &mut Runtime<State>| {
        let shows = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = shows.clone();
        rt.update(move |_, tx| seen.set(tx.focus_visible()));
        shows.get()
    };
    click_on(&mut rt, "trusted0");
    assert!(!ring(&mut rt), "a click");
    press_key(&mut rt, Key::Down);
    assert_eq!((chosen(&rt).as_deref(), ring(&mut rt)), (Some("trusted1"), true), "an arrow");
    press_key(&mut rt, Key::Delete);
    assert_eq!((names(&rt).len(), ring(&mut rt)), (2, true), "Delete");
}
