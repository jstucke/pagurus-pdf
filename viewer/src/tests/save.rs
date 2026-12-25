//! App tests for saving (in place and Save As…), the first-save overwrite warning and signed
//! document note, undo/redo across saves, atomic write failures and error toasts, and the
//! single Save / Discard / Cancel modal on Open, file drop, Ctrl+Q, Ctrl+W, and OS close
//! requests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rune::accesskit::{Action, Role};
use rune::{FileDialogKind, ScriptedFileDialog, Shell};

use super::comments::click_comment;
use super::edits::{press, redo_key, sizes, toolbar_button, undo_key};
use super::marks::{ctrl_h, select, select_on};
use super::read_only::CERTIFIED_COMMENTS;
use super::*;
use crate::failure_toast::TOAST_SECS;
use crate::marks::Swatch;
use crate::save::{SIGNED_SAVE_NOTE, signed_save_note};

const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
const XREF_STREAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-xref-stream.pdf");
const ENCRYPTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted.pdf");
const SIGNED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf");
const USAGE_RIGHTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-usage-rights.pdf");

/// Page 1's comments in `COMMENTS`, by their index among those that react.
const ANNAS_NOTE: usize = 0;
const UNDERLINE: usize = 2;
const STRIKE_OUT: usize = 3;
const GROUPED_HIGHLIGHT: usize = 11;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// A fresh temporary directory removed on drop, so tests never touch `fixtures/`.
pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(label: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pagurus-save-test-{label}-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(super) fn copy_fixture(&self, fixture: &str, name: &str) -> PathBuf {
        let dst = self.0.join(name);
        fs::copy(fixture, &dst).unwrap();
        dst
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs `qpdf --check` on `path`: must find no errors and no warnings. Skipped (with a note) if
/// `qpdf` isn't installed.
fn qpdf_check(path: &Path) {
    let out = match std::process::Command::new("qpdf").arg("--check").arg("--").arg(path).output() {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("qpdf isn't installed: skipping its check of {}", path.display());
            return;
        }
        Err(e) => panic!("running qpdf: {e}"),
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success() && !text.lines().any(|l| l.starts_with("WARNING:")),
        "qpdf --check {}:\n{text}",
        path.display()
    );
}

fn save_prompt_open(rt: &Runtime<State>) -> bool {
    overlay(rt, "saveprompt-dialog").is_some()
}

pub(super) fn save_prompt_texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "saveprompt-dialog")
}

fn save_toast_open(rt: &Runtime<State>) -> bool {
    overlay(rt, "savefailed").is_some()
}

fn save_toast_texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "savefailed")
}

/// The name of the open file, as the window's title shows it (without the unsaved-changes mark).
fn open_name(rt: &Runtime<State>) -> String {
    let title = rt.state.window_title().expect("a document is open");
    title.trim_start_matches("• ").trim_end_matches(" – Pagurus PDF").to_string()
}

fn app_on_path(path: &Path) -> Runtime<State> {
    app_on(path.to_str().unwrap())
}

pub(super) fn ctrl_s(rt: &mut Runtime<State>) {
    command(rt, 's');
    settle(rt);
}

pub(super) fn ctrl_shift_s(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Command('s'), mods: Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() } });
    settle(rt);
}

fn rotate_page_1(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(rt);
}

/// Checks the open file dialog matches `scripted.kind` and answers it with `scripted.path`.
pub(super) fn answer_file_dialog(rt: &mut Runtime<State>, scripted: ScriptedFileDialog) -> rune::FileDialogOptions {
    let (kind, opts) = rt.file_dialog().expect("a file dialog is open");
    assert_eq!(kind, scripted.kind, "file dialog kind");
    let opts = opts.clone();
    rt.resolve_file_dialog(scripted.path).unwrap();
    settle(rt);
    opts
}

/// Simulates clicking the OS close button (`App::on_close_request`).
pub(super) fn simulate_close_request(rt: &mut Runtime<State>) -> bool {
    let mut allow = false;
    rt.update(|s, tx| allow = close_request(s, tx) == CloseResponse::Close);
    settle(rt);
    allow
}

#[test]
fn toolbar_save_and_save_as_buttons_reflect_dirty_state_and_work_on_read_only_files() {
    let empty = empty_app();
    assert!(empty.elements().iter().all(|e| !matches!(e.key.as_deref(), Some("save" | "save-as"))));

    let dir = TempDir::new("toolbar");
    let copy = dir.copy_fixture(SAMPLE, "sample.pdf");
    let mut rt = app_on_path(&copy);

    let box_of = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    assert!(
        box_of(&rt, "open")[0] < box_of(&rt, "save")[0]
            && box_of(&rt, "save")[0] < box_of(&rt, "save-as")[0]
            && box_of(&rt, "save-as")[0] < box_of(&rt, "undo")[0],
        "Open, Save, Save As, then Undo"
    );
    assert_eq!(toolbar_button(&rt, "save"), (Role::Button, "Save (Ctrl+S)".into(), true));
    assert_eq!(toolbar_button(&rt, "save-as"), (Role::Button, "Save As… (Ctrl+Shift+S)".into(), false));
    for (key, tip) in [("save", "Save (Ctrl+S)"), ("save-as", "Save As… (Ctrl+Shift+S)")] {
        let r = box_of(&rt, key);
        assert_eq!(tooltip_at(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)).as_deref(), Some(tip));
    }

    // Pressing disabled Save or Ctrl+S while clean does nothing.
    press(&mut rt, "save");
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt));

    // Becoming dirty enables Save.
    rotate_page_1(&mut rt);
    assert!(!toolbar_button(&rt, "save").2, "Save enabled when dirty");
    assert!(rt.accessibility_action("save", Action::Click, None));
    settle(&mut rt);
    assert!(save_prompt_open(&rt), "a11y Click on Save opens the overwrite prompt");
    press_key(&mut rt, Key::Escape);
    assert!(!save_prompt_open(&rt));

    // Read-only (encrypted) file: Save stays disabled, Save As… is enabled and saves a copy.
    let mut enc = app_on(ENCRYPTED);
    assert_eq!(toolbar_button(&enc, "save"), (Role::Button, "Save (Ctrl+S)".into(), true));
    assert_eq!(toolbar_button(&enc, "save-as"), (Role::Button, "Save As… (Ctrl+Shift+S)".into(), false));
    let out = dir.path("enc-copy.pdf");
    assert!(enc.accessibility_action("save-as", Action::Click, None));
    settle(&mut enc);
    let opts = answer_file_dialog(&mut enc, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(out.clone()) });
    assert_eq!(opts.file_name.as_deref(), Some("viewer-test-encrypted.pdf"));
    assert_eq!(fs::read(&out).unwrap(), fs::read(ENCRYPTED).unwrap());
    assert_eq!(enc.state.window_title().as_deref(), Some("enc-copy.pdf – Pagurus PDF"));
}

#[test]
fn first_in_place_save_warns_then_subsequent_saves_in_session_proceed_directly() {
    let dir = TempDir::new("overwrite");
    let first = dir.copy_fixture(SAMPLE, "first.pdf");
    let second = dir.copy_fixture(XREF_STREAM, "second.pdf");
    let orig_bytes = fs::read(&first).unwrap();

    let mut rt = app_on_path(&first);
    let before = sizes(&rt);
    rotate_page_1(&mut rt);
    assert_eq!(rt.state.window_title().as_deref(), Some("• first.pdf – Pagurus PDF"));

    // First Ctrl+S shows overwrite warning (unsigned: no signed note).
    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt));
    let texts = save_prompt_texts(&rt);
    assert!(texts.iter().any(|t| t.contains("first.pdf")), "mentions filename: {texts:?}");
    assert!(!texts.iter().any(|t| t == SIGNED_SAVE_NOTE), "unsigned has no signed note");

    // Cancel leaves file untouched and document dirty; Esc also cancels.
    press(&mut rt, "saveprompt-cancel");
    assert!(!save_prompt_open(&rt));
    assert!(rt.state.dirty());
    assert_eq!(fs::read(&first).unwrap(), orig_bytes);

    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt));
    press_key(&mut rt, Key::Escape);
    assert!(!save_prompt_open(&rt));
    assert!(rt.state.dirty());

    // Pressing Ctrl+S again still warns; Enter triggers default Save button.
    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt));
    press_key(&mut rt, Key::Enter);
    assert!(!save_prompt_open(&rt));
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("first.pdf – Pagurus PDF"));
    assert!(toolbar_button(&rt, "save").2, "Save disabled again once clean");
    qpdf_check(&first);
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&first).unwrap())).unwrap();
    assert_eq!(reopened.page_sizes()[0], [before[0][1], before[0][0]]);

    // Second edit + Ctrl+S on same file proceeds directly without warning.
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt));
    assert!(!rt.state.dirty());
    qpdf_check(&first);

    // Opening another unsigned file (xref stream) in the same session also saves directly.
    rt.update(|s, tx| s.open(&second, Some(tx)));
    settle(&mut rt);
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt));
    assert!(!rt.state.dirty());
    qpdf_check(&second);
}

#[test]
fn overwrite_warning_save_as_escape_hatch_switches_file_and_suppresses_warning_only_for_it() {
    let dir = TempDir::new("escape");
    let orig = dir.copy_fixture(SAMPLE, "orig.pdf");
    let other = dir.copy_fixture(SAMPLE, "other.pdf");
    let saved_copy = dir.path("new-copy.pdf");
    let orig_bytes = fs::read(&orig).unwrap();

    let mut rt = app_on_path(&orig);
    rotate_page_1(&mut rt);

    // Trigger overwrite warning and use its Save As… escape hatch; canceling keeps orig dirty.
    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt));
    press(&mut rt, "saveprompt-save-as");
    assert!(!save_prompt_open(&rt));
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: None });
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• orig.pdf – Pagurus PDF"));

    // Repeat and pick new-copy.pdf.
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save-as");
    let opts =
        answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(saved_copy.clone()) });
    assert_eq!(opts.file_name.as_deref(), Some("orig.pdf"));
    assert_eq!(opts.directory.as_deref(), Some(dir.0.as_path()), "starts where the document is");
    assert!(!rt.state.dirty());
    assert_eq!(open_name(&rt), "new-copy.pdf");
    assert_eq!(rt.state.window_title().as_deref(), Some("new-copy.pdf – Pagurus PDF"));
    assert_eq!(fs::read(&orig).unwrap(), orig_bytes, "original untouched");
    qpdf_check(&saved_copy);

    // Subsequent in-place save on the Save As… file needs no overwrite warning.
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt), "no overwrite warning on a Save As… file");
    assert!(!rt.state.dirty());
    qpdf_check(&saved_copy);

    // Opening a different original file in the same session STILL warns before overwriting it.
    rt.update(|s, tx| s.open(&other, Some(tx)));
    settle(&mut rt);
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt), "session still hasn't confirmed overwriting an original");
}

#[test]
fn signed_document_warns_even_after_an_unsigned_overwrite_in_the_same_session() {
    let dir = TempDir::new("signed");
    let plain = dir.copy_fixture(SAMPLE, "plain.pdf");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");

    let mut rt = app_on_path(&plain);
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());

    // Now open the approval-signed PDF, edit, and save in place: warning re-shows with signed note.
    rt.update(|s, tx| s.open(&signed, Some(tx)));
    settle(&mut rt);
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(save_prompt_open(&rt), "signed file warns even after unsigned overwrite in session");
    let texts = save_prompt_texts(&rt);
    assert!(texts.iter().any(|t| t == SIGNED_SAVE_NOTE), "shows signed note: {texts:?}");

    press(&mut rt, "saveprompt-save");
    assert!(!save_prompt_open(&rt));
    assert!(!rt.state.dirty());
    qpdf_check(&signed);

    // A second in-place save on the same signed document proceeds directly.
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt));
    assert!(!rt.state.dirty());
    qpdf_check(&signed);

    // Save As… on a signed document suppresses the overwrite wording on subsequent Ctrl+S and
    // does not suppress the session overwrite warning for other original files.
    let signed2 = dir.copy_fixture(SIGNED, "signed2.pdf");
    let signed_copy = dir.path("signed-copy.pdf");
    let other_plain = dir.copy_fixture(SAMPLE, "other-plain.pdf");
    let mut rt2 = app_on_path(&signed2);
    rotate_page_1(&mut rt2);
    ctrl_shift_s(&mut rt2);
    answer_file_dialog(&mut rt2, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(signed_copy.clone()) });
    rotate_page_1(&mut rt2);
    ctrl_s(&mut rt2);
    assert!(save_prompt_open(&rt2));
    let texts = save_prompt_texts(&rt2);
    assert!(texts.iter().any(|t| t == "Save signed document?"), "signed title, not overwrite: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("overwrite")), "no overwrite warning on Save As copy: {texts:?}");
    assert!(texts.iter().any(|t| t == SIGNED_SAVE_NOTE));
    press(&mut rt2, "saveprompt-save");
    assert!(!rt2.state.dirty());
    // Opening an unsigned original afterwards still shows the first-save overwrite warning.
    rt2.update(|s, tx| s.open(&other_plain, Some(tx)));
    settle(&mut rt2);
    rotate_page_1(&mut rt2);
    ctrl_s(&mut rt2);
    assert!(save_prompt_open(&rt2), "session overwrite warning was not suppressed by signed Save As copy");
    let texts = save_prompt_texts(&rt2);
    assert!(texts.iter().any(|t| t == "Overwrite file?"), "{texts:?}");
}

#[test]
fn undo_and_redo_work_across_save_and_save_as_tracking_the_clean_index() {
    let dir = TempDir::new("undo-save");
    let file = dir.copy_fixture(SAMPLE, "doc.pdf");
    let copy = dir.path("doc-copy.pdf");
    let mut rt = app_on_path(&file);
    let before = sizes(&rt);

    rotate_page_1(&mut rt);
    let rotated = sizes(&rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());
    assert!(!toolbar_button(&rt, "undo").2, "Undo still enabled after Save");
    assert!(toolbar_button(&rt, "save").2, "Save disabled while clean");

    // Undo past saved point marks dirty again.
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• doc.pdf – Pagurus PDF"));
    assert!(!toolbar_button(&rt, "save").2, "Save enabled when undone past saved point");

    // Redo back to saved point clears dirty mark.
    redo_key(&mut rt);
    assert_eq!(sizes(&rt), rotated);
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("doc.pdf – Pagurus PDF"));
    assert!(toolbar_button(&rt, "save").2);

    // Undoing past saved point and making a different edit invalidates saved_at (never falsely clean).
    undo_key(&mut rt);
    rt.update(|s, tx| s.rotate_pages(vec![1], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert!(rt.state.dirty(), "new edit at same index as saved point stays dirty");
    undo_key(&mut rt);
    assert!(rt.state.dirty(), "undoing back to 0 is still dirty against saved rotation");
    // Save the unrotated state, then rotate page 1 again so we can test Save As… with undo.
    ctrl_s(&mut rt);
    assert!(!rt.state.dirty());
    rotate_page_1(&mut rt);

    // Save As… keeps undo/redo working too.
    ctrl_shift_s(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(copy.clone()) });
    assert!(!rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("doc-copy.pdf – Pagurus PDF"));
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before);
    assert!(rt.state.dirty());
    assert_eq!(rt.state.window_title().as_deref(), Some("• doc-copy.pdf – Pagurus PDF"));
    // Saving the undone state writes the unrotated bytes to doc-copy.pdf.
    ctrl_s(&mut rt);
    assert!(!rt.state.dirty());
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&copy).unwrap())).unwrap();
    assert_eq!(reopened.page_sizes(), before);

    // A stale Save As answer after another document opened is ignored.
    let other = dir.copy_fixture(XREF_STREAM, "other.pdf");
    let stale_out = dir.path("stale.pdf");
    ctrl_shift_s(&mut rt);
    assert!(rt.file_dialog().is_some());
    rt.update(|s, tx| s.open(&other, Some(tx)));
    settle(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(stale_out.clone()) });
    assert!(!stale_out.exists(), "stale Save As did not write the newly opened document");
    assert_eq!(open_name(&rt), "other.pdf");
}

#[test]
fn save_failure_keeps_document_open_and_dirty_and_shows_an_error_toast() {
    let dir = TempDir::new("fail-toast");
    let file = dir.copy_fixture(SAMPLE, "doc.pdf");
    let mut rt = app_on_path(&file);
    rotate_page_1(&mut rt);

    // Replace the target path with a directory so atomic rename fails.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();

    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(rt.state.doc.is_some());
    assert!(rt.state.dirty(), "stays dirty after failed save");
    assert_eq!(rt.state.window_title().as_deref(), Some("• doc.pdf – Pagurus PDF"));
    assert!(save_toast_open(&rt), "error toast shows");
    let texts = save_toast_texts(&rt);
    assert!(texts.iter().any(|t| t == "Couldn't save the document"), "toast title: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("doc.pdf")), "toast mentions filename: {texts:?}");
    // No temp file left behind in the directory.
    let entries: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(entries, ["doc.pdf"]);

    // The toast goes away after TOAST_SECS.
    rt.frame(TOAST_SECS + 0.5);
    settle(&mut rt);
    assert!(!save_toast_open(&rt));

    // Save As… into a nonexistent directory also shows the error toast and keeps the old path.
    ctrl_shift_s(&mut rt);
    answer_file_dialog(
        &mut rt,
        ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(dir.path("missing-dir/out.pdf")) },
    );
    assert!(save_toast_open(&rt));
    assert!(rt.state.dirty());
    assert_eq!(open_name(&rt), "doc.pdf");
}

#[test]
fn unsaved_changes_dialog_on_open_and_file_drop_supports_cancel_discard_and_save() {
    let dir = TempDir::new("open-dirty");
    let first = dir.copy_fixture(SAMPLE, "first.pdf");
    let second = dir.copy_fixture(XREF_STREAM, "second.pdf");
    let first_orig = fs::read(&first).unwrap();

    // Ctrl+O while dirty: Cancel stays, Discard opens the file chooser without saving.
    let mut rt = app_on_path(&first);
    rotate_page_1(&mut rt);
    command(&mut rt, 'o');
    settle(&mut rt);
    assert!(save_prompt_open(&rt));
    assert!(rt.file_dialog().is_none(), "no native dialog until answered");
    let texts = save_prompt_texts(&rt);
    assert!(texts.iter().any(|t| t.contains("overwrite")), "folds overwrite note: {texts:?}");
    // Shortcuts behind the modal do nothing.
    undo_key(&mut rt);
    assert!(rt.state.dirty());

    press(&mut rt, "saveprompt-cancel");
    assert!(!save_prompt_open(&rt));
    assert!(rt.file_dialog().is_none());

    // Open… toolbar button -> Discard -> picks second.pdf.
    press(&mut rt, "open");
    assert!(save_prompt_open(&rt));
    press(&mut rt, "saveprompt-discard");
    assert!(!save_prompt_open(&rt));
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(second.clone()) });
    assert_eq!(open_name(&rt), "second.pdf");
    assert_eq!(fs::read(&first).unwrap(), first_orig, "discard did not save first.pdf");

    // File drop while dirty -> Discard opens dropped file without saving.
    let mut rt_drop_discard = app_on_path(&first);
    rotate_page_1(&mut rt_drop_discard);
    rt_drop_discard.drop_files(vec![second.clone()], Some((500.0, 400.0)));
    settle(&mut rt_drop_discard);
    assert!(save_prompt_open(&rt_drop_discard));
    press(&mut rt_drop_discard, "saveprompt-discard");
    assert_eq!(open_name(&rt_drop_discard), "second.pdf");
    assert_eq!(fs::read(&first).unwrap(), first_orig, "discard on drop did not save first.pdf");

    // File drop while dirty -> Save saves directly (no second modal!) and opens dropped file.
    let mut rt2 = app_on_path(&first);
    let before = sizes(&rt2);
    rotate_page_1(&mut rt2);
    rt2.drop_files(vec![second.clone()], Some((500.0, 400.0)));
    settle(&mut rt2);
    assert!(save_prompt_open(&rt2));
    press(&mut rt2, "saveprompt-save");
    assert!(!save_prompt_open(&rt2), "no stacked overwrite modal");
    assert_eq!(open_name(&rt2), "second.pdf");
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&first).unwrap())).unwrap();
    assert_eq!(reopened.page_sizes()[0], [before[0][1], before[0][0]], "first.pdf was saved");
    qpdf_check(&first);

    // Clean document opens another file immediately with no prompt.
    rt2.drop_files(vec![first.clone()], Some((500.0, 400.0)));
    settle(&mut rt2);
    assert!(!save_prompt_open(&rt2));
    assert_eq!(open_name(&rt2), "first.pdf");

    // Ctrl+O while dirty -> Save saves and opens the native Open dialog; failure aborts it.
    let third = dir.copy_fixture(SAMPLE, "third.pdf");
    let mut rt3 = app_on_path(&third);
    let before3 = sizes(&rt3);
    rotate_page_1(&mut rt3);
    command(&mut rt3, 'o');
    settle(&mut rt3);
    assert!(save_prompt_open(&rt3));
    press(&mut rt3, "saveprompt-save");
    assert!(!save_prompt_open(&rt3));
    answer_file_dialog(&mut rt3, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(second.clone()) });
    assert_eq!(open_name(&rt3), "second.pdf");
    let reopened3 = pdfcore::Document::open(Arc::new(fs::read(&third).unwrap())).unwrap();
    assert_eq!(reopened3.page_sizes()[0], [before3[0][1], before3[0][0]]);
    qpdf_check(&third);

    // If Save fails during Ctrl+O, no Open dialog appears and the dirty document stays open.
    let fail_open = dir.copy_fixture(SAMPLE, "fail-open.pdf");
    let mut rt4 = app_on_path(&fail_open);
    rotate_page_1(&mut rt4);
    fs::remove_file(&fail_open).unwrap();
    fs::create_dir(&fail_open).unwrap();
    command(&mut rt4, 'o');
    settle(&mut rt4);
    press(&mut rt4, "saveprompt-save");
    assert!(rt4.file_dialog().is_none(), "Open dialog aborted on save failure");
    assert!(rt4.state.dirty());
    assert!(save_toast_open(&rt4));

    // Async Open dialog started while clean, then document edited before answering: prompts instead
    // of silently discarding edits.
    let mut rt5 = app_on_path(&first);
    command(&mut rt5, 'o');
    settle(&mut rt5);
    assert!(rt5.file_dialog().is_some());
    rotate_page_1(&mut rt5);
    answer_file_dialog(&mut rt5, ScriptedFileDialog { kind: FileDialogKind::Open, path: Some(second.clone()) });
    assert!(save_prompt_open(&rt5), "prompts instead of discarding edits made during async Open");
    assert_eq!(open_name(&rt5), "first.pdf");
}

#[test]
fn close_and_quit_paths_prompt_when_dirty_fold_signed_note_and_abort_on_save_error() {
    let dir = TempDir::new("close-dirty");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let signed_orig = fs::read(&signed).unwrap();

    // Clean document closes immediately on close_request, Ctrl+W, and Ctrl+Q.
    let mut clean = app_on_path(&signed);
    assert!(simulate_close_request(&mut clean), "clean close_request allows close");
    command(&mut clean, 'w');
    settle(&mut clean);
    assert_eq!(clean.shell_request, Some(Shell::Close));
    clean.shell_request = None;
    command(&mut clean, 'q');
    settle(&mut clean);
    assert_eq!(clean.shell_request, Some(Shell::Quit));

    // Dirty approval-signed document: close_request vetoes and folds overwrite + signed notes.
    let mut rt = app_on_path(&signed);
    rotate_page_1(&mut rt);
    assert!(!simulate_close_request(&mut rt), "dirty close_request vetoes close");
    assert!(save_prompt_open(&rt));
    assert_eq!(rt.shell_request, None);
    let texts = save_prompt_texts(&rt);
    assert!(texts.iter().any(|t| t.contains("overwrite")), "folds overwrite note: {texts:?}");
    assert!(texts.iter().any(|t| t == SIGNED_SAVE_NOTE), "folds signed note: {texts:?}");

    // Cancel keeps open.
    press(&mut rt, "saveprompt-cancel");
    assert!(!save_prompt_open(&rt));
    assert_eq!(rt.shell_request, None);

    // close_request -> Discard closes without saving.
    assert!(!simulate_close_request(&mut rt));
    assert!(save_prompt_open(&rt));
    press(&mut rt, "saveprompt-discard");
    assert_eq!(rt.shell_request, Some(Shell::Close));
    assert_eq!(fs::read(&signed).unwrap(), signed_orig);
    rt.shell_request = None;

    // Ctrl+Q -> Discard quits without saving.
    command(&mut rt, 'q');
    settle(&mut rt);
    assert!(save_prompt_open(&rt));
    press(&mut rt, "saveprompt-discard");
    assert_eq!(rt.shell_request, Some(Shell::Quit));
    assert_eq!(fs::read(&signed).unwrap(), signed_orig);

    // Ctrl+W -> Save saves and closes without stacking a second modal.
    let mut rt2 = app_on_path(&signed);
    let before = sizes(&rt2);
    rotate_page_1(&mut rt2);
    command(&mut rt2, 'w');
    settle(&mut rt2);
    assert!(save_prompt_open(&rt2));
    press(&mut rt2, "saveprompt-save");
    assert!(!save_prompt_open(&rt2));
    assert_eq!(rt2.shell_request, Some(Shell::Close));
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&signed).unwrap())).unwrap();
    assert_eq!(reopened.page_sizes()[0], [before[0][1], before[0][0]]);
    qpdf_check(&signed);

    // If Save fails during close_request, the close is aborted and an error toast shows.
    let fail_file = dir.copy_fixture(SAMPLE, "fail-close.pdf");
    let mut rt3 = app_on_path(&fail_file);
    rotate_page_1(&mut rt3);
    fs::remove_file(&fail_file).unwrap();
    fs::create_dir(&fail_file).unwrap();
    assert!(!simulate_close_request(&mut rt3));
    press(&mut rt3, "saveprompt-save");
    assert_eq!(rt3.shell_request, None, "close aborted on save failure");
    assert!(rt3.state.doc.is_some());
    assert!(rt3.state.dirty());
    assert!(save_toast_open(&rt3));
}

#[test]
fn comment_edits_saved_by_the_viewer_pass_qpdf_check() {
    let dir = TempDir::new("comments-qpdf");

    // Comments fixture: mark (Highlight), edit text + recolor an existing /RC mark, clear text on
    // a strike-out, delete a group head and a note with replies.
    let comments = dir.copy_fixture(COMMENTS, "comments.pdf");
    let mut rt = app_on_path(&comments);
    rt.state.author = Some("Zoë".into());
    select_on(&mut rt, 0, "A note with a reply");
    ctrl_h(&mut rt);
    click_comment(&mut rt, 0, UNDERLINE);
    type_key(&mut rt, " Checked.", Mods::default());
    press(&mut rt, "card-swatch-blue");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    click_comment(&mut rt, 0, STRIKE_OUT);
    command(&mut rt, 'a');
    key(&mut rt, Key::Backspace);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    settle(&mut rt);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    // Delete higher-index comments first so earlier indices stay put.
    click_comment(&mut rt, 0, GROUPED_HIGHLIGHT);
    press(&mut rt, "card-delete");
    click_comment(&mut rt, 0, ANNAS_NOTE);
    press(&mut rt, "card-delete");
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    qpdf_check(&comments);
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&comments).unwrap())).unwrap();
    let p0 = reopened.comments(0);
    assert!(p0.iter().all(|c| c.text.as_deref() != Some("Please check this sentence.")), "deleted note gone");
    assert!(
        p0.iter().all(|c| c.text.as_deref() != Some("The highlight and the note are one comment.")),
        "deleted group gone"
    );
    assert!(
        p0.iter().any(|c| c.kind == pdfcore::CommentKind::StrikeOut
            && c.author.as_deref() == Some("Ben")
            && c.text.is_none()),
        "cleared strike-out kept without text"
    );
    assert!(
        p0.iter()
            .any(|c| c.text.as_deref() == Some("Is this the right word? Checked.")
                && c.color == Some(Swatch::Blue.color())),
        "edited and recolored underline kept"
    );
    assert!(
        p0.iter().any(|c| c.kind == pdfcore::CommentKind::Highlight
            && c.author.as_deref() == Some("Zoë")
            && c.color == Some(Swatch::Yellow.color())),
        "new highlight kept"
    );

    // Main fixture: highlight on page 1, add text and recolor, plus a cross-page underline across
    // pages 1 and 2 via the Mark menu, then save.
    let main = dir.copy_fixture(SAMPLE, "main.pdf");
    let mut rt = app_on_path(&main);
    rt.state.author = Some("Zoë".into());
    select_on(&mut rt, 0, "Viewer Test Document");
    ctrl_h(&mut rt);
    click_comment(&mut rt, 0, 0);
    type_key(&mut rt, "Title note.", Mods::default());
    press(&mut rt, "card-swatch-green");
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    select(&mut rt, (0, "The left column ends with this line."), (1, "2 Second Page"));
    rt.update(|s, tx| s.choose_mark_kind(pdfcore::TextMarkKind::Underline, tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    qpdf_check(&main);
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&main).unwrap())).unwrap();
    let mark = &reopened.comments(0)[0];
    assert_eq!(
        (mark.author.as_deref(), mark.text.as_deref(), mark.color),
        (Some("Zoë"), Some("Title note."), Some(Swatch::Green.color()))
    );
    assert_eq!(reopened.comments(0)[1].kind, pdfcore::CommentKind::Underline);
    assert_eq!(reopened.comments(1)[0].kind, pdfcore::CommentKind::Underline);

    // Xref-stream fixture: add squiggly mark, delete existing compressed-object note, save.
    let stream = dir.copy_fixture(XREF_STREAM, "stream.pdf");
    let mut rt = app_on_path(&stream);
    rt.state.author = Some("Zoë".into());
    select_on(&mut rt, 0, "Compressed objects");
    rt.update(|s, tx| s.choose_mark_kind(pdfcore::TextMarkKind::Squiggly, tx));
    settle(&mut rt);
    click_comment(&mut rt, 0, 0);
    press(&mut rt, "card-delete");
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    qpdf_check(&stream);
    let reopened = pdfcore::Document::open(Arc::new(fs::read(&stream).unwrap())).unwrap();
    let p0 = reopened.comments(0);
    assert_eq!(p0.len(), 1);
    assert_eq!((p0[0].kind, p0[0].author.as_deref()), (pdfcore::CommentKind::Squiggly, Some("Zoë")));

    // Signed fixture: strike-out and save keeps the signed bytes intact as an exact prefix.
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let signed_orig = fs::read(&signed).unwrap();
    let mut rt = app_on_path(&signed);
    rt.state.author = Some("Zoë".into());
    select_on(&mut rt, 0, "Signed for approval");
    rt.update(|s, tx| s.choose_mark_kind(pdfcore::TextMarkKind::StrikeOut, tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    let saved = fs::read(&signed).unwrap();
    assert!(saved.starts_with(&signed_orig), "signed bytes untouched before the incremental update");
    qpdf_check(&signed);
    let reopened = pdfcore::Document::open(Arc::new(saved)).unwrap();
    assert_eq!(reopened.comments(0)[0].kind, pdfcore::CommentKind::StrikeOut);
}

/// What a save of an unsigned document writes: the open document's bytes, compacted.
fn compacted(rt: &Runtime<State>) -> Vec<u8> {
    let saving = pdfcore::prepare_save(&rt.state.doc.as_ref().unwrap().bytes);
    assert_eq!(saving.outcome, pdfcore::SaveOutcome::Compacted);
    saving.bytes.to_vec()
}

/// A save whose compacted rewrite fails its check, for [`State::prepare_save`].
fn fails_its_check(bytes: &pdfcore::Bytes) -> pdfcore::SaveBytes {
    let reason = "the check failed on purpose (test)".into();
    pdfcore::SaveBytes { bytes: bytes.clone(), outcome: pdfcore::SaveOutcome::Fallback { reason } }
}

fn delete_page_2(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.delete_pages(vec![1], tx));
    settle(rt);
}

#[test]
fn saves_of_an_unsigned_document_are_compacted_and_of_a_signed_one_incremental() {
    let dir = TempDir::new("compacted");
    for (fixture, name) in [(SAMPLE, "table.pdf"), (XREF_STREAM, "stream.pdf")] {
        let file = dir.copy_fixture(fixture, name);
        let mut rt = app_on_path(&file);
        rt.update(|s, tx| s.delete_pages(vec![1], tx));
        settle(&mut rt);
        ctrl_s(&mut rt);
        press(&mut rt, "saveprompt-save");
        assert!(!rt.state.dirty(), "{name}");
        let saved = fs::read(&file).unwrap();
        assert!(saved != *rt.state.doc.as_ref().unwrap().bytes, "{name}: not the incremental bytes");
        assert!(saved == compacted(&rt), "{name}: compacted");
        assert!(rt.state.failure_toast.is_none(), "{name}: no toast");
        qpdf_check(&file);
    }

    // Signed and certified documents keep the original bytes and append an incremental update.
    let signed = [(SIGNED, "signed.pdf", "Signed for approval"), (CERTIFIED_COMMENTS, "certified.pdf", "Certified")];
    for (fixture, name, text) in signed {
        let file = dir.copy_fixture(fixture, name);
        let original = fs::read(&file).unwrap();
        let mut rt = app_on_path(&file);
        rt.state.author = Some("Zoë".into());
        select_on(&mut rt, 0, text);
        rt.update(|s, tx| s.choose_mark_kind(pdfcore::TextMarkKind::StrikeOut, tx));
        settle(&mut rt);
        assert!(rt.state.dirty(), "{name}: edited");
        ctrl_s(&mut rt);
        press(&mut rt, "saveprompt-save");
        let saved = fs::read(&file).unwrap();
        assert!(saved == *rt.state.doc.as_ref().unwrap().bytes, "{name}: the incremental bytes");
        assert!(saved.starts_with(&original), "{name}");
    }
}

#[test]
fn a_document_with_usage_rights_is_saved_incrementally_without_the_signed_note() {
    let dir = TempDir::new("usage-rights");
    let file = dir.copy_fixture(USAGE_RIGHTS, "usage-rights.pdf");
    let original = fs::read(&file).unwrap();
    let mut rt = app_on_path(&file);

    // The first save asks before overwriting the original, without a word about signing.
    delete_page_2(&mut rt);
    ctrl_s(&mut rt);
    let texts = save_prompt_texts(&rt);
    assert!(!texts.is_empty(), "the overwrite warning");
    assert!(!texts.iter().any(|t| t.starts_with(SIGNED_SAVE_NOTE)), "{texts:?}");
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());
    let saved = fs::read(&file).unwrap();
    assert!(saved == *rt.state.doc.as_ref().unwrap().bytes, "the incremental bytes");
    assert!(saved.starts_with(&original), "the usage rights' bytes stay as they were");
    assert!(rt.state.failure_toast.is_none(), "no toast");
    qpdf_check(&file);

    // A later save goes ahead without a prompt, and is incremental again.
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!matches!(rt.state.overlays.modal(), Some(crate::overlays::Modal::Save(_))));
    assert!(!rt.state.dirty());
    let again = fs::read(&file).unwrap();
    assert!(again != saved && again == *rt.state.doc.as_ref().unwrap().bytes, "the new incremental bytes");
    assert!(again.starts_with(&original), "the usage rights' bytes still stay as they were");
}

/// Three pages, a comment on the first, and an attached file; page 2's text holds [`PAGE_MARKER`], and an object nothing names holds
/// [`ORPHAN_MARKER`] (`make_fixture.rs`).
pub(super) const REMOVAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-removal.pdf");
const PAGE_MARKER: &[u8] = b"PAGE-MARKER-2b9e";
const ORPHAN_MARKER: &[u8] = b"ORPHAN-MARKER-3e7a";

/// Does `bytes` hold `marker`? (The removal fixture's markers aren't compressed.)
fn holds(bytes: &[u8], marker: &[u8]) -> bool {
    bytes.windows(marker.len()).any(|w| w == marker)
}

#[test]
fn save_as_without_edits_writes_a_compacted_copy() {
    let dir = TempDir::new("save-as-compacted");
    let file = dir.copy_fixture(REMOVAL, "removal.pdf");
    let copy = dir.path("copy.pdf");
    let mut rt = app_on_path(&file);
    assert!(!rt.state.dirty());
    ctrl_shift_s(&mut rt);
    answer_file_dialog(&mut rt, ScriptedFileDialog { kind: FileDialogKind::Save, path: Some(copy.clone()) });
    let saved = fs::read(&copy).unwrap();
    assert!(holds(&fs::read(&file).unwrap(), ORPHAN_MARKER));
    assert!(!holds(&saved, ORPHAN_MARKER), "the object nothing names is gone");
    assert!(saved == compacted(&rt), "compacted");
    qpdf_check(&copy);
}

#[test]
fn a_compacted_rewrite_that_fails_its_check_is_saved_incrementally_with_a_toast() {
    let dir = TempDir::new("check-fails");
    let file = dir.copy_fixture(REMOVAL, "removal.pdf");
    let mut rt = app_on_path(&file);
    delete_page_2(&mut rt);
    rt.state.prepare_save = fails_its_check;
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    rt.state.prepare_save = pdfcore::prepare_save;
    assert!(!rt.state.dirty(), "saved");
    let saved = fs::read(&file).unwrap();
    assert!(saved == *rt.state.doc.as_ref().unwrap().bytes, "the incremental bytes");
    assert!(holds(&saved, PAGE_MARKER), "the deleted page is still in the file");
    let toast = overlay_texts(&rt, "saveduncompacted");
    assert!(
        toast.iter().any(|t| t == "Saved, but removed content may still be recoverable from the file."),
        "{toast:?}"
    );
    assert!(toast.iter().any(|t| t == "removal.pdf"), "{toast:?}");
    assert!(!save_toast_open(&rt), "no error toast");

    // The next save that passes the check compacts, and takes the toast away.
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(fs::read(&file).unwrap() == compacted(&rt), "compacted");
    assert!(overlay(&rt, "saveduncompacted").is_none(), "the toast went with the compacted save");
}

#[test]
fn undo_and_redo_across_a_compacted_save_bring_back_and_remove_a_deleted_page() {
    let dir = TempDir::new("undo-compacted");
    let file = dir.copy_fixture(REMOVAL, "removal.pdf");
    let mut rt = app_on_path(&file);
    delete_page_2(&mut rt);
    ctrl_s(&mut rt);
    press(&mut rt, "saveprompt-save");
    assert!(!holds(&fs::read(&file).unwrap(), PAGE_MARKER), "the deleted page is gone from the file");

    undo_key(&mut rt);
    assert!(rt.state.dirty());
    ctrl_s(&mut rt);
    let saved = fs::read(&file).unwrap();
    assert!(holds(&saved, PAGE_MARKER), "undone: the page is back");
    assert_eq!(pdfcore::Document::open(Arc::new(saved)).unwrap().page_count(), 3);

    redo_key(&mut rt);
    ctrl_s(&mut rt);
    let saved = fs::read(&file).unwrap();
    assert!(!holds(&saved, PAGE_MARKER), "redone: gone again");
    assert_eq!(pdfcore::Document::open(Arc::new(saved)).unwrap().page_count(), 2);
    qpdf_check(&file);
}

#[test]
fn closing_or_quitting_after_a_save_that_wasnt_compacted_waits_so_its_toast_can_be_read() {
    let dir = TempDir::new("close-uncompacted");
    let file = dir.copy_fixture(REMOVAL, "removal.pdf");
    for (key, shell) in [('w', Shell::Close), ('q', Shell::Quit)] {
        let mut rt = app_on_path(&file);
        delete_page_2(&mut rt);
        command(&mut rt, key);
        settle(&mut rt);
        rt.state.prepare_save = fails_its_check;
        press(&mut rt, "saveprompt-save");
        assert!(!rt.state.dirty(), "saved");
        assert_eq!(rt.shell_request, None, "Ctrl+{key} waits");
        assert!(overlay(&rt, "saveduncompacted").is_some(), "the toast shows");

        // Clean now, so asking again goes ahead.
        command(&mut rt, key);
        settle(&mut rt);
        assert_eq!(rt.shell_request, Some(shell));
        fs::copy(REMOVAL, &file).unwrap();
    }
}

#[test]
fn the_signed_note_says_removed_content_stays_recoverable_only_after_a_removal() {
    let dir = TempDir::new("signed-removal");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = app_on_path(&signed);
    let note = |rt: &mut Runtime<State>| {
        ctrl_s(rt);
        let texts = save_prompt_texts(rt);
        press(rt, "saveprompt-cancel");
        texts.into_iter().find(|t| t.starts_with(SIGNED_SAVE_NOTE)).expect("signed note")
    };
    let apply = |rt: &mut Runtime<State>, edit: pdfcore::Edit| {
        rt.update(|s, tx| assert!(s.edit(edit, tx)));
        settle(rt);
    };

    // An edit that removes nothing: the note alone.
    rotate_page_1(&mut rt);
    assert_eq!(note(&mut rt), SIGNED_SAVE_NOTE);

    let with_sentence = signed_save_note(true);
    let comment = |rt: &Runtime<State>| {
        let doc = pdfcore::Document::open(rt.state.doc.as_ref().unwrap().bytes.clone()).unwrap();
        doc.comments(0).last().unwrap().order
    };
    rt.state.author = Some("Zoë".into());
    select_on(&mut rt, 0, "Signed for approval");
    rt.update(|s, tx| s.choose_mark_kind(pdfcore::TextMarkKind::StrikeOut, tx));
    settle(&mut rt);
    let removals = [
        pdfcore::Edit::DeletePages { pages: vec![1] },
        pdfcore::Edit::RemoveAttachedFile { index: 0 },
        pdfcore::Edit::DeleteComment { page: 0, order: comment(&rt) },
    ];
    for removal in removals {
        let kind = format!("{removal:?}");
        apply(&mut rt, removal);
        assert_eq!(note(&mut rt), with_sentence, "{kind}");
        // Undone, the removal is no longer among the applied edits.
        undo_key(&mut rt);
        assert_eq!(note(&mut rt), SIGNED_SAVE_NOTE, "{kind} undone");
    }

    // An edit after a removal keeps the sentence; redone, a removal brings it back.
    delete_page_2(&mut rt);
    rotate_page_1(&mut rt);
    assert_eq!(note(&mut rt), with_sentence, "edit after a removal");
    undo_key(&mut rt);
    undo_key(&mut rt);
    assert_eq!(note(&mut rt), SIGNED_SAVE_NOTE, "removal undone");
    redo_key(&mut rt);
    assert_eq!(note(&mut rt), with_sentence, "removal redone");

    // Closing with a removal shows it in the unsaved-changes dialog too.
    assert!(!simulate_close_request(&mut rt));
    assert!(save_prompt_texts(&rt).contains(&with_sentence.to_string()), "close");
    press(&mut rt, "saveprompt-cancel");
}

#[test]
fn a_removal_after_the_signed_warning_warns_again_once_with_the_sentence() {
    let dir = TempDir::new("signed-removal-later");
    let signed = dir.copy_fixture(SIGNED, "signed.pdf");
    let mut rt = app_on_path(&signed);
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(save_prompt_texts(&rt).iter().any(|t| t == SIGNED_SAVE_NOTE));
    press(&mut rt, "saveprompt-save");
    rotate_page_1(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt), "warned once for edits that remove nothing");

    delete_page_2(&mut rt);
    ctrl_s(&mut rt);
    assert!(save_prompt_texts(&rt).contains(&signed_save_note(true).into_owned()), "warns again for a removal");
    press(&mut rt, "saveprompt-save");
    assert!(!rt.state.dirty());

    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    ctrl_s(&mut rt);
    assert!(!save_prompt_open(&rt), "warned once about removals");
    assert!(!rt.state.dirty());
}

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

#[test]
fn a_filled_form_saved_and_reopened_shows_the_sections_it_was_left_with() {
    let dir = TempDir::new("form-saved");
    let file = dir.copy_fixture(FORM, "form.pdf");
    let original = fs::read(&file).unwrap();
    let mut rt = app_on_path(&file);
    let presence = |rt: &Runtime<State>, path: &str| {
        let fv = form_view(rt);
        fv.node(fv.at(path)).presence
    };
    assert_eq!(presence(&rt, "Form1.Travel.Address"), xfa::Presence::Visible, "shown by the form state");

    // Choosing "Car" hides the address (the dropdown's `change` script).
    let [x, y, w, h] = rt.presented("xfa:Form1.Travel.Mode/list-trigger").unwrap().0;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(&mut rt);
    let car = rt.elements().into_iter().find(|e| e.role == "option" && e.label.as_deref() == Some("Car")).unwrap();
    let [x, y, w, h] = car.rect;
    click(&mut rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(&mut rt);
    assert_eq!(presence(&rt, "Form1.Travel.Address"), xfa::Presence::Hidden);
    ctrl_s(&mut rt);
    if save_prompt_open(&rt) {
        press(&mut rt, "saveprompt-save");
    }
    assert!(!rt.state.dirty());
    let saved = fs::read(&file).unwrap();
    assert!(saved.starts_with(&original), "incremental: the usage rights' bytes stay as they were");
    qpdf_check(&file);

    let rt = app_on_path(&file);
    assert!(form_view(&rt).state_applied(), "the saved form state's checksum matches");
    assert_eq!(form_view(&rt).value_at("Form1.Travel.Mode").as_deref(), Some("car"));
    assert_eq!(presence(&rt, "Form1.Travel.Address"), xfa::Presence::Hidden, "hidden as it was left");
}

#[test]
fn a_form_whose_form_state_doesnt_match_its_checksum_opens_with_hidden_sections_hidden() {
    let dir = TempDir::new("form-wrong-checksum");
    let mut bytes = fs::read(FORM).unwrap();
    // The fixture stores its form packet uncompressed: a checksum of the same length, changed in
    // place, keeps the cross-reference right.
    let attr = b"<form checksum=\"";
    let at = bytes.windows(attr.len()).position(|w| w == attr).unwrap() + attr.len();
    bytes[at..at + 4].reverse();
    let file = dir.path("form.pdf");
    fs::write(&file, &bytes).unwrap();
    let rt = app_on_path(&file);
    assert!(!form_view(&rt).state_applied());
    assert!(rt.presented("xfa:Form1.Person.Name").is_some(), "in the form view");
    assert!(rt.presented("xfa:Form1.Travel.Address").is_none(), "hidden until a change shows it");
    assert!(rt.presented("xfa:Form1.Hint").is_none());
    assert!(rt.presented("xfa:Form1.Costs.Cost[1].Amount").is_none(), "one row per receipt in the data");
}
