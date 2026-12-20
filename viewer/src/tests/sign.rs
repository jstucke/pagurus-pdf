//! App tests for signing: the Sign dialog a chosen place opens, opening the signing identity in
//! it, and the signed copy it makes.

use std::fs;
use std::path::PathBuf;

use pdfcore::SignaturePlace;
use rune::accesskit::Role;
use rune::{FileDialogKind, FileDialogOptions, ScriptedFileDialog};

use super::comments::click_comment;
use super::edits::{press, toolbar_button};
use super::save::{TempDir, answer_file_dialog};
use super::*;
use crate::overlays::Modal;
use crate::save::SavePrompt;
use crate::settings::{Settings, SigningSettings};

const FIELDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field.pdf");
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
/// Password `test`; its certificate names "Test Signer RSA".
const RSA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/test-signer-rsa.p12");
const EC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/test-signer-ec.p12");

/// Is the Sign dialog showing?
fn asking(rt: &Runtime<State>) -> bool {
    overlay(rt, "sign-dialog").is_some()
}

/// The Sign dialog on the document at `path`, its invisible signature going on page 1.
fn dialog_on(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    ask_to_sign(&mut rt);
    rt
}

/// Opens the Sign dialog for an invisible signature on page 1, by "Sign…" and a click on the
/// page.
fn ask_to_sign(rt: &mut Runtime<State>) {
    press(rt, "sign");
    let at = over_page(rt, 0, 300.0, 400.0);
    click(rt, at, 1);
    settle(rt);
    assert!(asking(rt));
}

/// What the dialog shows, its labels and buttons included, in order.
fn texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "sign-dialog")
}

/// What its line `key` says, if it shows.
fn line(rt: &Runtime<State>, key: &str) -> Option<String> {
    overlay(rt, "sign-dialog")?.1.into_iter().find(|e| e.key.as_deref() == Some(key))?.text
}

/// Chooses `file` with "Choose…"; returns what the Open dialog asked for.
fn choose_file(rt: &mut Runtime<State>, file: &str) -> FileDialogOptions {
    press(rt, "sign-choose");
    answer_file_dialog(rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(file.into()) })
}

/// Types `password` into the password field, which has the focus, and presses Enter.
fn unlock(rt: &mut Runtime<State>, password: &str) {
    if !password.is_empty() {
        type_key(rt, password, Mods::default());
    }
    press_key(rt, Key::Enter);
}

/// What the password field holds; None while it doesn't show.
fn typed(rt: &Runtime<State>) -> Option<String> {
    rt.state.overlays.sign()?.password().map(|p| p.text.clone())
}

/// The key of what has the focus, as assistive technology has it.
fn focused(rt: &Runtime<State>) -> Option<String> {
    let tree = rt.accessibility_tree();
    tree.nodes.iter().find(|(id, _)| *id == tree.focus)?.1.author_id().map(str::to_string)
}

#[test]
fn a_chosen_place_opens_the_dialog_which_asks_for_a_file_first() {
    let mut rt = dialog_on(SAMPLE);
    assert_eq!(rt.state.signing_place(), Some(&SignaturePlace::Invisible { page: 0 }));
    let shown = texts(&rt);
    for text in ["Sign document", "No file chosen", "Choose…", "Password", "Unlock", "Reason", "Location", "Contact"]
    {
        assert!(shown.iter().any(|t| t == text), "{text}: {shown:?}");
    }
    assert_eq!(focused(&rt).as_deref(), Some("sign-choose"));
    assert!(toolbar_button(&rt, "sign-unlock").2, "nothing to unlock");
    assert_eq!(toolbar_button(&rt, "sign-submit"), (Role::DefaultButton, "Sign…".into(), true));
    let asked = choose_file(&mut rt, RSA);
    assert_eq!(asked.title, "Choose a signing identity");
    assert!(asked.filters[0].1.starts_with(&["p12".to_string(), "pfx".to_string()]), "{:?}", asked.filters);
    assert_eq!(line(&rt, "sign-file").as_deref(), Some("test-signer-rsa.p12"));
    assert_eq!(focused(&rt).as_deref(), Some("sign-password"), "the keys go on to the password");
    assert!(!toolbar_button(&rt, "sign-unlock").2);
    press_key(&mut rt, Key::Escape);
    assert!(!asking(&rt));
}

#[test]
fn the_password_opens_the_file_and_the_dialog_shows_its_certificate() {
    for (file, name) in [(RSA, "Test Signer RSA"), (EC, "Test Signer EC")] {
        for enter in [true, false] {
            let mut rt = dialog_on(SAMPLE);
            choose_file(&mut rt, file);
            if enter {
                unlock(&mut rt, "test");
            } else {
                type_key(&mut rt, "test", Mods::default());
                press(&mut rt, "sign-unlock");
            }
            let subject = format!("CN={name},O=Pagurus PDF tests");
            assert_eq!(line(&rt, "sign-subject"), Some(subject.to_string()));
            assert_eq!(line(&rt, "sign-issuer"), Some(subject.to_string()));
            assert_eq!(line(&rt, "sign-valid").as_deref(), Some("10 Dec 2036"));
            assert_eq!((line(&rt, "sign-warning"), line(&rt, "sign-error")), (None, None));
            assert_eq!(typed(&rt), None, "no password field any more");
            let button = toolbar_button(&rt, "sign-submit");
            assert_eq!(button, (Role::DefaultButton, format!("Sign as {name}…"), false));
            assert_eq!(focused(&rt).as_deref(), Some("sign-submit"));
        }
    }
}

#[test]
fn a_wrong_password_or_a_file_that_doesnt_open_is_said_in_the_dialog_and_can_be_retried() {
    let mut rt = dialog_on(SAMPLE);
    choose_file(&mut rt, RSA);
    for wrong in ["nope", "", "Test"] {
        unlock(&mut rt, wrong);
        assert_eq!(line(&rt, "sign-error").as_deref(), Some("Wrong password, or the file is damaged."), "{wrong:?}");
        assert_eq!(typed(&rt).as_deref(), Some(""), "wiped");
        assert_eq!(focused(&rt).as_deref(), Some("sign-password"));
    }
    for (file, why) in [
        (SAMPLE, "This isn't a .p12 file, or it's damaged."),
        ("/nowhere/anna.p12", "Couldn't read anna.p12: No such file or directory (os error 2)"),
        (env!("CARGO_MANIFEST_DIR"), "Couldn't read viewer: it isn't a file"),
    ] {
        choose_file(&mut rt, file);
        assert_eq!(line(&rt, "sign-error"), None, "{file}: nothing tried yet");
        unlock(&mut rt, "test");
        assert_eq!(line(&rt, "sign-error").as_deref(), Some(why), "{file}");
    }
    choose_file(&mut rt, RSA);
    unlock(&mut rt, "test");
    assert!(line(&rt, "sign-subject").is_some());
}

#[test]
fn the_password_field_is_secure() {
    let mut rt = dialog_on(SAMPLE);
    choose_file(&mut rt, RSA);
    type_key(&mut rt, "hunter2", Mods::default());
    assert_eq!(typed(&rt).as_deref(), Some("hunter2"));
    let (_, inside) = overlay(&rt, "sign-dialog").unwrap();
    let field = inside.iter().find(|e| e.key.as_deref() == Some("sign-password")).expect("the field");
    assert!(rt.element_is_secure(&field.path));
    let tree = rt.accessibility_tree();
    let found = tree.nodes.iter().find(|(_, n)| n.role() == Role::PasswordInput).expect("a password field");
    assert_eq!(found.1.label(), Some("Password"));
    assert!(!format!("{tree:?}").contains("hunter2"), "not in the accessibility tree");
}

#[test]
fn a_certificate_outside_its_dates_warns_but_signs() {
    for (year, why) in [(2040, "expired on 10 Dec 2036"), (2020, "isn't valid before 13 Dec 2026")] {
        let mut rt = dialog_on(SAMPLE);
        rt.state.clock = if year == 2040 { || at_secs(2_208_988_800) } else { || at_secs(1_577_836_800) };
        choose_file(&mut rt, RSA);
        unlock(&mut rt, "test");
        let warning = line(&rt, "sign-warning").expect("a warning");
        assert_eq!(
            warning,
            format!("This certificate {why}. You can sign with it, but other programs will warn about the signature.")
        );
        assert!(!toolbar_button(&rt, "sign-submit").2);
        press_key(&mut rt, Key::Enter);
        let dir = TempDir::new("sign-dates");
        save_copy_as(&mut rt, Some(dir.path("copy.pdf")));
        assert_eq!((failure(&rt), bar(&rt).as_deref()), (None, Some(BY_RSA)), "{year}");
    }
}

#[test]
fn a_long_signer_name_leaves_the_buttons_in_the_dialog() {
    for (w, h) in [WINDOW, (480.0, 360.0)] {
        for name in ["W".repeat(40), "Bundesministerium für Digitales und Verkehr, Referat 12".into(), "印".repeat(300)]
        {
            let mut rt = dialog_on(SAMPLE);
            unlocked(&mut rt);
            rt.update(|s, _| s.rename_signer(name.clone()));
            resize(&mut rt, w, h);
            let drawn = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
            let [left, _, width, _] = drawn("sign-dialog");
            let [cancel, _, cancel_w, _] = drawn("sign-cancel");
            let [sign, _, sign_w, _] = drawn("sign-submit");
            assert!(left + 16.0 <= cancel && cancel + cancel_w < sign, "{name} in {w}: {cancel} {sign}");
            assert!(sign + sign_w <= left + width - 15.9, "{name} in {w}");
            assert_eq!(toolbar_button(&rt, "sign-submit").1, format!("Sign as {name}…"), "read out whole");
        }
    }
}

#[test]
fn enter_presses_choose_and_unlock_where_they_have_the_focus() {
    let mut rt = dialog_on(SAMPLE);
    assert_eq!(focused(&rt).as_deref(), Some("sign-choose"));
    press_key(&mut rt, Key::Enter);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(RSA.into()) });
    type_key(&mut rt, "test", Mods::default());
    press_key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("sign-unlock"));
    press_key(&mut rt, Key::Enter);
    assert!(line(&rt, "sign-subject").is_some());
    // Held on, it doesn't go on to sign.
    rt.repeat_key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.file_dialog().is_none());
}

#[test]
fn while_the_file_opens_the_password_takes_no_typing_and_unlock_no_press() {
    let mut rt = dialog_on(SAMPLE);
    choose_file(&mut rt, RSA);
    type_key(&mut rt, "nope", Mods::default());
    rt.poll = None;
    key(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    assert!(toolbar_button(&rt, "sign-unlock").2);
    type_key(&mut rt, "test", Mods::default());
    assert_eq!(typed(&rt).as_deref(), Some(""), "rather than lost once it fails");
    rt.poll = Some(poll);
    settle(&mut rt);
    assert!(line(&rt, "sign-error").is_some() && !toolbar_button(&rt, "sign-unlock").2);
    unlock(&mut rt, "test");
    assert!(line(&rt, "sign-subject").is_some());
}

#[test]
fn odd_values_in_the_settings_file_dont_reach_the_dialog() {
    let dir = TempDir::new("sign-odd-settings");
    for p12 in ["", "signer.p12"] {
        let file = dir.path("settings.toml");
        let reason = "I agree\nto it\t".into();
        let signing = SigningSettings { p12_file: Some(p12.into()), reason, location: "\r\nBonn".into() };
        Settings { signing }.write(&file).unwrap();
        let mut rt = app();
        rt.state.settings_file = Some(file);
        ask_to_sign(&mut rt);
        assert_eq!(line(&rt, "sign-file").as_deref(), Some("No file chosen"), "{p12:?}");
        assert_eq!(focused(&rt).as_deref(), Some("sign-choose"));
        assert_eq!(line(&rt, "sign-reason").as_deref(), Some("I agree to it"));
        assert_eq!(line(&rt, "sign-location").as_deref(), Some("Bonn"));
    }
}

#[test]
fn the_file_is_read_out_with_its_label() {
    let mut rt = dialog_on(SAMPLE);
    let reads = |rt: &Runtime<State>, what: &str| {
        let tree = rt.accessibility_tree();
        tree.nodes.iter().any(|(_, n)| n.label() == Some(what) || n.value() == Some(what))
    };
    assert!(reads(&rt, "File: No file chosen"));
    choose_file(&mut rt, RSA);
    assert!(reads(&rt, "File: test-signer-rsa.p12"));
    unlock(&mut rt, "test");
    assert!(reads(&rt, "Valid to: 10 Dec 2036"));
}

#[test]
fn typing_that_outlives_the_password_field_is_wiped_by_the_next_frame() {
    let mut rt = dialog_on(SAMPLE);
    choose_file(&mut rt, RSA);
    unlock(&mut rt, "test");
    rt.update(|s, _| s.overlays.sign_password_mut().text = "hunter2".into());
    settle(&mut rt);
    assert_eq!(rt.state.overlays.sign_password_mut().text, "");
}

/// The time `secs` after 1970, in UTC.
fn at_secs(secs: u64) -> pdfcore::LocalTime {
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    pdfcore::LocalTime { time, utc_offset_minutes: 0 }
}

#[test]
fn choosing_another_file_drops_the_opened_identity_and_canceling_the_choice_keeps_it() {
    let mut rt = dialog_on(SAMPLE);
    choose_file(&mut rt, RSA);
    unlock(&mut rt, "test");
    press(&mut rt, "sign-choose");
    let asked = answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: None });
    assert_eq!(asked.directory.as_deref(), Path::new(RSA).parent(), "starts where the file is");
    assert!(line(&rt, "sign-subject").is_some());
    choose_file(&mut rt, EC);
    assert_eq!(line(&rt, "sign-subject"), None);
    assert_eq!(typed(&rt).as_deref(), Some(""));
    assert!(toolbar_button(&rt, "sign-submit").2, "locked again");
    unlock(&mut rt, "test");
    assert_eq!(toolbar_button(&rt, "sign-submit").1, "Sign as Test Signer EC…");
}

#[test]
fn an_answer_for_a_dialog_closed_meanwhile_does_nothing() {
    // The Open dialog's, for a Sign dialog closed and another opened since.
    let mut rt = dialog_on(SAMPLE);
    press(&mut rt, "sign-choose");
    press(&mut rt, "sign-cancel");
    ask_to_sign(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(RSA.into()) });
    assert_eq!(line(&rt, "sign-file").as_deref(), Some("No file chosen"));

    // The opened file's, for a dialog that had another one chosen since.
    choose_file(&mut rt, RSA);
    type_key(&mut rt, "test", Mods::default());
    rt.poll = None;
    key(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    assert!(texts(&rt).iter().any(|t| t == "Unlocking…"), "{:?}", texts(&rt));
    assert_eq!(typed(&rt).as_deref(), Some(""), "wiped as it's tried");
    choose_file(&mut rt, EC);
    rt.poll = Some(poll);
    settle(&mut rt);
    assert_eq!(line(&rt, "sign-subject"), None, "not the first file's");
    assert_eq!(line(&rt, "sign-error"), None);
    // That one opens all the same.
    unlock(&mut rt, "test");
    assert_eq!(toolbar_button(&rt, "sign-submit").1, "Sign as Test Signer EC…");
}

#[test]
fn typing_a_reason_while_the_file_opens_keeps_the_keys_there() {
    for (password, opens) in [("test", true), ("nope", false)] {
        let mut rt = dialog_on(SAMPLE);
        choose_file(&mut rt, RSA);
        type_key(&mut rt, password, Mods::default());
        rt.poll = None;
        key(&mut rt, Key::Enter);
        rt.frame(1.0 / 60.0);
        click_on(&mut rt, "sign-reason");
        type_key(&mut rt, "I ", Mods::default());
        rt.poll = Some(poll);
        settle(&mut rt);
        assert_eq!((line(&rt, "sign-subject").is_some(), line(&rt, "sign-error").is_some()), (opens, !opens));
        type_key(&mut rt, "agree", Mods::default());
        let reason = crate::sign::SignText::Reason;
        assert_eq!(rt.state.overlays.sign().unwrap().text(reason).text, "I agree", "{password}");
        assert_eq!(typed(&rt).unwrap_or_default(), "", "{password}");
    }
}

#[test]
fn the_password_and_the_opened_identity_go_with_the_dialog() {
    let mut rt = dialog_on(SAMPLE);
    // Canceled with a password typed, then unlocked; replaced by another dialog the same.
    for step in 0..4 {
        choose_file(&mut rt, RSA);
        type_key(&mut rt, "test", Mods::default());
        if step % 2 == 1 {
            press_key(&mut rt, Key::Enter);
            assert!(line(&rt, "sign-subject").is_some());
        }
        if step < 2 {
            press(&mut rt, "sign-cancel");
        } else {
            rt.update(|s, _| {
                s.overlays.show(Modal::Save(SavePrompt::Overwrite { overwrite_note: true, signed_note: false }))
            });
            settle(&mut rt);
            press_key(&mut rt, Key::Escape);
        }
        assert!(rt.state.overlays.sign().is_none() && rt.state.overlays.sign_password_mut().text.is_empty());
        ask_to_sign(&mut rt);
        assert_eq!((line(&rt, "sign-subject"), typed(&rt).as_deref()), (None, Some("")), "step {step}");
    }
}

#[test]
fn the_signed_copy_may_replace_the_open_document_through_a_link_too() {
    let dir = TempDir::new("sign-over");
    let original = dir.copy_fixture(SAMPLE, "contract.pdf");
    let link = dir.path("link.pdf");
    std::os::unix::fs::symlink(&original, &link).unwrap();
    for target in [&original, &link] {
        let mut rt = app_on(original.to_str().unwrap());
        rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
        ask_to_sign(&mut rt);
        unlocked(&mut rt);
        press_key(&mut rt, Key::Enter);
        save_copy_as(&mut rt, Some(target.clone()));
        assert_eq!(failure(&rt), None);
        assert_eq!(bar(&rt).as_deref(), Some(BY_RSA));
        assert!(!rt.state.dirty());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink(), "still a link");
        let signed = pdfcore::Document::open(Arc::new(fs::read(&original).unwrap())).unwrap();
        assert!(!signed.signatures().last().expect("signed").changed_after);
        fs::copy(SAMPLE, &original).unwrap();
    }
}

#[test]
fn the_dialog_starts_with_the_file_reason_and_location_of_the_last_signature() {
    let dir = TempDir::new("sign-settings");
    let file = dir.path("settings.toml");
    let signing = SigningSettings { p12_file: Some(RSA.into()), reason: "I agree".into(), location: "Bonn".into() };
    Settings { signing }.write(&file).unwrap();
    let mut rt = app();
    rt.state.settings_file = Some(file.clone());
    ask_to_sign(&mut rt);
    assert_eq!(line(&rt, "sign-file").as_deref(), Some("test-signer-rsa.p12"));
    assert_eq!(line(&rt, "sign-reason").as_deref(), Some("I agree"));
    assert_eq!(line(&rt, "sign-location").as_deref(), Some("Bonn"));
    assert_eq!(focused(&rt).as_deref(), Some("sign-password"));
    unlock(&mut rt, "test");
    assert!(line(&rt, "sign-subject").is_some());
    let before = fs::read(&file).unwrap();
    press(&mut rt, "sign-cancel");
    assert_eq!(fs::read(&file).unwrap(), before, "only a signature changes them");
}

#[test]
fn an_edit_behind_the_dialog_closes_it_as_the_place_may_have_moved() {
    let mut rt = dialog_on(FIELDS);
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(&mut rt);
    assert!(!asking(&rt));
    assert_eq!(
        overlay_texts(&rt, "signfailed"),
        ["Couldn't sign the document", "It was changed meanwhile. Choose the place for your signature again."]
    );
}

#[test]
fn typing_in_the_comment_card_is_committed_before_the_dialog() {
    let mut rt = app_on(COMMENTS);
    click_comment(&mut rt, 0, 0);
    type_key(&mut rt, " Checked.", Mods::default());
    assert!(!rt.state.dirty(), "only typed so far");
    rt.update(|s, tx| s.sign_at(SignaturePlace::Invisible { page: 0 }, tx));
    settle(&mut rt);
    assert!(asking(&rt), "its own commit doesn't close it");
    assert!(rt.state.card.is_none() && rt.state.dirty());
    let text = rt.state.doc.as_ref().unwrap().pages[0].comments[0].text.clone().unwrap_or_default();
    assert!(text.contains("Checked."), "{text:?}");
}

const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
/// Encrypted, opens without a password, and allows signing in its empty fields only.
const ENCRYPTED_FIELDS: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-encrypted.pdf");
/// Encrypted; its owner password, `owner`, allows everything.
const PASSWORD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-password.pdf");

/// The Sign dialog on `rt`, unlocked with the test identity.
fn unlocked(rt: &mut Runtime<State>) {
    choose_file(rt, RSA);
    unlock(rt, "test");
}

/// Answers the Save As dialog for the signed copy; returns what it asked for.
fn save_copy_as(rt: &mut Runtime<State>, path: Option<PathBuf>) -> FileDialogOptions {
    let asked = answer_file_dialog(rt, ScriptedFileDialog { kind: FileDialogKind::Save, path });
    assert_eq!(asked.title, "Save signed copy");
    asked
}

/// What the signature bar says.
fn bar(rt: &Runtime<State>) -> Option<String> {
    rt.state.signature_bar().map(|b| b.text)
}

const BY_RSA: &str = "Signed by Test Signer RSA · unchanged since signing · signer not verified";

/// What the toast about a failed signing says.
fn failure(rt: &Runtime<State>) -> Option<String> {
    overlay(rt, "signfailed").map(|_| overlay_texts(rt, "signfailed").join(" "))
}

#[test]
fn signing_saves_a_signed_copy_and_shows_it_leaving_the_original_as_it_was() {
    let dir = TempDir::new("sign");
    let original = dir.copy_fixture(SAMPLE, "contract.pdf");
    let mut rt = app_on(original.to_str().unwrap());
    rt.state.settings_file = Some(dir.path("config/settings.toml"));
    // 19 Dec 2026 10:40 UTC.
    rt.state.clock = || at_secs(1_797_676_800);
    ask_to_sign(&mut rt);
    unlocked(&mut rt);
    for (key, text) in [("sign-reason", "I agree"), ("sign-location", "Bonn"), ("sign-contact", "anna@example.com")] {
        click_on(&mut rt, key);
        type_key(&mut rt, text, Mods::default());
    }
    // Enter in a field signs.
    press_key(&mut rt, Key::Enter);
    let copy = dir.path("contract-signed.pdf");
    let asked = save_copy_as(&mut rt, Some(copy.clone()));
    assert_eq!(asked.file_name.as_deref(), Some("contract-signed.pdf"));
    assert_eq!(asked.directory.as_deref(), Some(dir.0.as_path()));

    assert!(!asking(&rt));
    assert_eq!(rt.state.window_title().as_deref(), Some("contract-signed.pdf – Pagurus PDF"));
    assert_eq!(overlay_texts(&rt, "signed"), ["Signed and saved as", "contract-signed.pdf"]);
    assert_eq!(bar(&rt).as_deref(), Some(BY_RSA));
    assert_eq!(fs::read(&original).unwrap(), fs::read(SAMPLE).unwrap(), "the original is as it was");
    let signed = pdfcore::Document::open(Arc::new(fs::read(&copy).unwrap())).unwrap();
    let [s] = &signed.signatures()[..] else { panic!("one signature") };
    let entered = [&s.reason, &s.location, &s.contact].map(|t| t.as_deref());
    assert_eq!(entered, [Some("I agree"), Some("Bonn"), Some("anna@example.com")]);
    assert_eq!(s.time.map(|t| t.at), Some(at_secs(1_797_676_800)));
    assert_eq!((s.field.as_str(), s.page, s.rect), ("Signature1", Some(0), None), "invisible, on page 1");

    // What it was made with is kept, but not the password nor the contact.
    let settings = fs::read_to_string(dir.path("config/settings.toml")).unwrap();
    assert_eq!(settings, format!("[signing]\np12_file = {RSA:?}\nreason = \"I agree\"\nlocation = \"Bonn\"\n"));
    // Signing the copy suggests its own name, not "-signed-signed".
    ask_to_sign(&mut rt);
    assert_eq!(line(&rt, "sign-reason").as_deref(), Some("I agree"));
    unlock(&mut rt, "test");
    press_key(&mut rt, Key::Enter);
    assert_eq!(save_copy_as(&mut rt, None).file_name.as_deref(), Some("contract-signed.pdf"));
}

#[test]
fn a_dragged_box_makes_a_visible_signature_and_an_empty_field_holds_one() {
    let dir = TempDir::new("sign-places");
    let mut rt = app();
    press(&mut rt, "sign");
    let (from, to) = (over_page(&rt, 0, 100.0, 500.0), over_page(&rt, 0, 300.0, 560.0));
    drag(&mut rt, from, &[to]);
    settle(&mut rt);
    unlocked(&mut rt);
    press_key(&mut rt, Key::Enter);
    save_copy_as(&mut rt, Some(dir.path("box.pdf")));
    let s = rt.state.signature_list.rows()[0].signature.clone();
    let r = s.rect.expect("visible");
    assert_eq!([r.x0, r.y0, r.x1, r.y1].map(f64::round), [100.0, 500.0, 300.0, 560.0]);

    let mut rt = app_on(FIELDS);
    rt.update(|s, tx| s.sign_in_field(0, tx));
    settle(&mut rt);
    unlocked(&mut rt);
    press_key(&mut rt, Key::Enter);
    save_copy_as(&mut rt, Some(dir.path("field.pdf")));
    let signed: Vec<_> = rt.state.signature_list.rows().iter().map(|r| r.signature.field.clone()).collect();
    assert_eq!(signed, ["Seller", "Buyer"]);
    assert_eq!(rt.state.signature_list.empty_fields().len(), 2);
    assert_eq!(bar(&rt).as_deref(), Some(BY_RSA), "the earlier signature is intact too");
}

#[test]
fn canceling_the_save_dialog_leads_back_to_the_sign_dialog() {
    let mut rt = dialog_on(SAMPLE);
    unlocked(&mut rt);
    press(&mut rt, "sign-submit");
    // Once, however often it's pressed meanwhile.
    press(&mut rt, "sign-submit");
    press(&mut rt, "sign-choose");
    save_copy_as(&mut rt, None);
    assert!(rt.file_dialog().is_none());
    assert!(asking(&rt) && line(&rt, "sign-subject").is_some(), "still unlocked");
    assert!(failure(&rt).is_none());
    press(&mut rt, "sign-submit");
    assert!(rt.file_dialog().is_some());
}

/// `rt`'s document, its page 1 deleted, with the Sign dialog unlocked and "Sign as NAME…" pressed.
fn signing_after_a_delete(path: &str) -> Runtime<State> {
    let mut rt = app_on(path);
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    ask_to_sign(&mut rt);
    unlocked(&mut rt);
    press(&mut rt, "sign-submit");
    rt
}

#[test]
fn unsaved_changes_go_into_the_copy_and_deleted_pages_are_gone_where_a_save_compacts() {
    let dir = TempDir::new("sign-edited");
    let mut rt = signing_after_a_delete(SAMPLE);
    assert!(overlay(&rt, "signdeleted-dialog").is_none(), "nothing to ask: it's compacted");
    save_copy_as(&mut rt, Some(dir.path("copy.pdf")));
    assert_eq!(rt.state.page_count(), 2);
    assert!(!rt.state.dirty());
    let saved = fs::read(dir.path("copy.pdf")).unwrap();
    // The compacted bytes and the signature's update.
    assert_eq!(saved.windows(5).filter(|w| w == b"%%EOF").count(), 2);
}

#[test]
fn where_deleted_content_would_stay_in_the_copy_it_asks_first() {
    let dir = TempDir::new("sign-deleted");
    let mut rt = signing_after_a_delete(SIGNED);
    let shown = overlay_texts(&rt, "signdeleted-dialog");
    let says = "Deleted pages and comments stay recoverable in the signed copy.";
    assert!(shown.iter().any(|t| t == says), "{shown:?}");
    assert!(rt.file_dialog().is_none() && !asking(&rt));
    // Cancel and Esc lead back.
    press(&mut rt, "signdeleted-cancel");
    assert!(asking(&rt) && line(&rt, "sign-subject").is_some());
    press(&mut rt, "sign-submit");
    press_key(&mut rt, Key::Escape);
    assert!(asking(&rt));
    press(&mut rt, "sign-submit");
    press(&mut rt, "signdeleted-sign");
    save_copy_as(&mut rt, Some(dir.path("copy.pdf")));
    assert_eq!(rt.state.signature_list.rows().len(), 2, "signed twice now");
    assert!(failure(&rt).is_none());

    // Nor does it ask where nothing was deleted.
    let mut rt = dialog_on(SIGNED);
    unlocked(&mut rt);
    press(&mut rt, "sign-submit");
    assert!(rt.file_dialog().is_some());
}

#[test]
fn it_asks_too_where_a_document_should_have_been_compacted_but_wasnt() {
    let mut rt = app();
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    rt.state.prepare_save = |bytes| pdfcore::SaveBytes {
        bytes: bytes.clone(),
        outcome: pdfcore::SaveOutcome::Fallback { reason: "a test".into() },
    };
    settle(&mut rt);
    ask_to_sign(&mut rt);
    unlocked(&mut rt);
    press(&mut rt, "sign-submit");
    assert!(overlay(&rt, "signdeleted-dialog").is_some());
}

#[test]
fn a_failed_signing_says_why_writes_nothing_and_keeps_the_document_with_its_changes() {
    let dir = TempDir::new("sign-fails");
    // Renaming a file over a folder fails.
    fs::create_dir(dir.path("folder.pdf")).unwrap();
    let before_1970 = || pdfcore::LocalTime {
        time: std::time::SystemTime::UNIX_EPOCH - std::time::Duration::from_secs(1),
        utc_offset_minutes: 0,
    };
    for (clock, name, why) in [
        (at_signing as fn() -> pdfcore::LocalTime, "folder.pdf", "folder.pdf: Is a directory (os error 21)"),
        (before_1970, "copy.pdf", "The computer's clock is wrong."),
    ] {
        let mut rt = app();
        rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
        rt.state.settings_file = Some(dir.path("settings.toml"));
        ask_to_sign(&mut rt);
        unlocked(&mut rt);
        press(&mut rt, "sign-submit");
        rt.state.clock = clock;
        save_copy_as(&mut rt, Some(dir.path(name)));
        assert_eq!(failure(&rt), Some(format!("Couldn't sign the document {why}")));
        assert!(!asking(&rt), "{name}");
        assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test.pdf – Pagurus PDF"));
        assert!(bar(&rt).is_none());
        let files: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(files, ["folder.pdf"], "no copy, nothing left behind, nothing remembered");
    }
}

/// 19 Dec 2026, when the test certificates are valid.
fn at_signing() -> pdfcore::LocalTime {
    at_secs(1_797_676_800)
}

#[test]
fn a_late_answer_where_to_save_signs_nothing() {
    let dir = TempDir::new("sign-late");
    let copy = dir.path("copy.pdf");
    for what in ["canceled", "edited", "another document"] {
        let mut rt = dialog_on(SAMPLE);
        unlocked(&mut rt);
        press(&mut rt, "sign-submit");
        match what {
            "canceled" => press(&mut rt, "sign-cancel"),
            "edited" => rt.update(|s, tx| s.delete_pages(vec![2], tx)),
            _ => rt.update(|s, tx| s.open(Path::new(FIELDS), Some(tx))),
        }
        // As fast as no frame passes between.
        save_copy_as(&mut rt, Some(copy.clone()));
        assert!(!copy.exists() && !asking(&rt), "{what}");
        assert!(overlay(&rt, "signed").is_none(), "{what}");
        assert_eq!(failure(&rt).is_some(), what == "edited", "{what}");
    }
}

#[test]
fn an_encrypted_document_is_signed_and_shown_without_asking_for_its_password_again() {
    let dir = TempDir::new("sign-encrypted");
    let mut rt = app_on(ENCRYPTED_FIELDS);
    rt.update(|s, tx| s.sign_in_field(0, tx));
    settle(&mut rt);
    unlocked(&mut rt);
    press_key(&mut rt, Key::Enter);
    save_copy_as(&mut rt, Some(dir.path("fields.pdf")));
    assert_eq!(bar(&rt).as_deref(), Some(BY_RSA));

    let mut rt = started_with(PASSWORD);
    super::password::enter(&mut rt, "owner");
    ask_to_sign(&mut rt);
    unlocked(&mut rt);
    press_key(&mut rt, Key::Enter);
    let copy = dir.path("password.pdf");
    save_copy_as(&mut rt, Some(copy.clone()));
    assert!(overlay(&rt, "password-dialog").is_none(), "not asked again");
    assert_eq!((rt.state.page_count(), bar(&rt).as_deref()), (2, Some(BY_RSA)));
    let bytes = Arc::new(fs::read(&copy).unwrap());
    assert_eq!(pdfcore::Document::open(bytes).err(), Some(pdfcore::OpenError::PasswordRequired), "still encrypted");
}

#[test]
fn a_certified_document_is_signed_where_it_allows_it_and_a_broken_signature_stays_broken() {
    let dir = TempDir::new("sign-others");
    let certified = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signature-field-certified.pdf");
    let broken = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed-broken.pdf");
    for (path, field, outcomes) in [(certified, true, &[true, true, true][..]), (broken, false, &[false, true])] {
        let mut rt = app_on(path);
        if field {
            rt.update(|s, tx| s.sign_in_field(0, tx));
            settle(&mut rt);
        } else {
            ask_to_sign(&mut rt);
        }
        // The identity in an older program's encryption does as well.
        choose_file(&mut rt, concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/test-signer-rsa-legacy.p12"));
        unlock(&mut rt, "test");
        press_key(&mut rt, Key::Enter);
        save_copy_as(&mut rt, Some(dir.path("copy.pdf")));
        assert_eq!(failure(&rt), None, "{path}");
        let intact = |s: &pdfcore::Signature| s.outcome == pdfcore::SignatureOutcome::Intact;
        let found: Vec<_> = rt.state.signature_list.rows().iter().map(|r| intact(&r.signature)).collect();
        assert_eq!(found, outcomes, "{path}");
    }
}

#[test]
fn saving_the_signed_copy_again_asks_as_for_any_signed_document_not_about_the_original() {
    let dir = TempDir::new("sign-then-save");
    let mut rt = dialog_on(SAMPLE);
    unlocked(&mut rt);
    press_key(&mut rt, Key::Enter);
    save_copy_as(&mut rt, Some(dir.path("copy.pdf")));
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    super::save::ctrl_s(&mut rt);
    assert_eq!(super::save::save_prompt_texts(&rt)[0], "Save signed document?");
}
