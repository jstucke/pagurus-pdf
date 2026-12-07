//! Saving the open document (in place and Save As…), atomic writes, and the modals that warn
//! before overwriting an original file or discarding unsaved changes.
//!
//! Writes go to a uniquely named temporary file in the target file's directory (following a
//! symlink to its target directory so the link stays intact; hard links break as with any atomic
//! rename), sync to disk, and rename into place (removing the temporary file on any error). On
//! failure, the document stays open and dirty and an error toast explains why.
//!
//! What's written (ADR 0007): for a document that's neither signed, encrypted nor carries usage
//! rights, the compacted rewrite of its bytes, once reading it back shows the same pages,
//! comments on each page and attached files; if it doesn't, the incremental bytes and a toast
//! saying removed content may still be recoverable. For a signed document, or one with usage
//! rights (which a compacted rewrite would break, ADR 0008), the incremental bytes. So is an
//! encrypted one, whose one edit, a filled-in form, is encrypted as the document is (see
//! `pdfcore::apply_edits_with_password`); a damaged one (one whose xref hayro rebuilt) takes no
//! edits and is written as opened.
//!
//! The first in-place save in a session asks before overwriting the original file (with a
//! `Save As…` escape hatch), adding a signed-document note for approval-signed files (saying
//! deleted pages and comments stay recoverable when the edits removed any); later
//! in-place saves proceed directly, except that an approval-signed document always warns once
//! before its first in-place save. Closing the window or opening another document while dirty
//! shows a single Save / Discard / Cancel dialog folding any unacknowledged overwrite or
//! signed-document note into its body.

use std::borrow::Cow;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pdfcore::{Bytes, CompactError, Compacted, Document, EditRestrictions};
use rune::{FileDialogOptions, FileDialogResult, Tx};

use crate::state::{Doc, State};

/// Note shown when saving an approval-signed PDF in place.
pub(crate) const SIGNED_SAVE_NOTE: &str =
    "The document is signed; its signature stays valid, but readers will see it was changed after signing.";

/// Added to [`SIGNED_SAVE_NOTE`] when the edits remove a page, comment or attached file.
pub(crate) const SIGNED_REMOVAL_NOTE: &str = "Deleted pages and comments stay recoverable from the signed version.";

/// The note shown when saving an approval-signed PDF in place, saying removed content stays
/// recoverable when `edits_remove_content`.
pub(crate) fn signed_save_note(edits_remove_content: bool) -> Cow<'static, str> {
    if edits_remove_content {
        format!("{SIGNED_SAVE_NOTE} {SIGNED_REMOVAL_NOTE}").into()
    } else {
        SIGNED_SAVE_NOTE.into()
    }
}

/// What a Save / Discard / Cancel dialog will carry out once changes are saved or discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingAction {
    CloseWindow,
    Quit,
    AskOpen,
    OpenFile(PathBuf),
}

/// The save or unsaved-changes modal currently shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SavePrompt {
    /// Warns before overwriting an original file and/or modifying an approval-signed document.
    Overwrite { overwrite_note: bool, signed_note: bool },
    /// Save / Discard / Cancel before closing or opening another file while dirty.
    Unsaved { action: PendingAction, overwrite_note: bool, signed_note: bool },
}

/// The file's display name (its final path component, or the full path if it has none).
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Suggested filename for the Save As… dialog, ending with `.pdf`.
fn suggested_pdf_name(name: &str) -> String {
    if Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        name.to_string()
    } else if name.is_empty() {
        "document.pdf".to_string()
    } else {
        format!("{name}.pdf")
    }
}

#[cfg(test)]
thread_local! {
    /// Makes the next check of a compacted rewrite fail, for tests of the fallback.
    pub(crate) static FAIL_COMPACT_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The bytes a save of `doc` writes (see the module's documentation), and why they aren't
/// compacted when they should be.
pub(crate) fn bytes_to_save(doc: &Doc) -> (Bytes, Option<String>) {
    if doc.restrictions != EditRestrictions::None {
        return (doc.bytes.clone(), None);
    }
    let compacted = match pdfcore::compact(&doc.bytes) {
        Ok(compacted) => compacted,
        // Nothing was removed from it: no edit applies to a damaged document.
        Err(CompactError::Damaged) => {
            eprintln!("Saving {} as it was opened: {}", doc.name, CompactError::Damaged);
            return (doc.bytes.clone(), None);
        }
        Err(e) => return (doc.bytes.clone(), Some(format!("couldn't compact the document: {e}"))),
    };
    match checked(compacted, &doc.bytes) {
        Ok(compacted) => (compacted, None),
        Err(why) => (doc.bytes.clone(), Some(why)),
    }
}

/// `compacted`'s bytes, if they hold the same pages, comments on each page and attached files
/// as `bytes`, which they were compacted from.
fn checked(compacted: Compacted, bytes: &Bytes) -> Result<Bytes, String> {
    let expected = Document::open(bytes.clone()).map_err(|e| format!("the document doesn't open: {e}"))?.inventory();
    #[cfg(test)]
    if FAIL_COMPACT_CHECK.replace(false) {
        return Err("the check failed on purpose (test)".into());
    }
    if compacted.inventory != expected {
        return Err(format!("the compacted document holds {:?}, not {:?}", compacted.inventory, expected));
    }
    Ok(compacted.bytes)
}

/// How a save went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    /// Nothing was written (an error toast says why).
    Failed,
    Written,
    /// The incremental bytes were written, as the compacted rewrite failed its check (a toast
    /// says so).
    NotCompacted,
}

/// Counter so concurrent atomic writes in the same process never pick the same temporary name.
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `target` atomically: resolves a symlink target so the link itself stays
/// intact, creates a uniquely named temporary file in the target's directory, writes and syncs
/// it, renames it over the target (syncing the directory on Unix), and removes the temporary
/// file on any failure. Hard links are replaced rather than updated in place.
pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = if fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink()) {
        Cow::Owned(fs::canonicalize(target)?)
    } else {
        Cow::Borrowed(target)
    };
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let (mut file, tmp) = loop {
        let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!(".pagurus-{pid}-{n}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(f) => break (f, candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    if let Ok(meta) = fs::metadata(target.as_ref()) {
        let _ = file.set_permissions(meta.permissions());
    }
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, target.as_ref()) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

impl State {
    /// Would saving the open document in place overwrite an original file the reader hasn't
    /// confirmed overwriting in this session yet?
    fn needs_overwrite_warning(&self) -> bool {
        let Some(doc) = &self.doc else { return false };
        !self.warned_overwrite_session && !doc.saved_as_new_file
    }

    /// Would saving the open document in place change an approval-signed document the reader
    /// hasn't been warned about yet, or remove content from it when the warning they saw didn't
    /// say removed content stays recoverable?
    fn needs_signed_warning(&self) -> bool {
        let Some(doc) = &self.doc else { return false };
        doc.restrictions.has_approval_signature()
            && (!doc.warned_signed || (doc.edits.removes_content() && !doc.warned_signed_removals))
    }

    /// Closes every menu and dialog but the save prompts.
    pub(crate) fn dismiss_overlays(&mut self) {
        self.thumb_menu = None;
        self.attached_files.menu = None;
        self.mark_menu = None;
        self.comment_menu = None;
        self.more_menu = false;
        self.asking_to_open = None;
        self.attach_prompt = None;
        self.close_password_prompt();
    }

    /// Saves the open document in place (Ctrl+S or toolbar Save), any typing committed
    /// first, warning on the first in-place save in a session or on the first in-place save of
    /// an approval-signed document.
    pub(crate) fn request_save(&mut self, tx: &mut Tx) {
        self.commit_typing(tx);
        if !self.dirty() {
            return;
        }
        let overwrite_note = self.needs_overwrite_warning();
        let signed_note = self.needs_signed_warning();
        if overwrite_note || signed_note {
            self.dismiss_overlays();
            self.save_prompt = Some(SavePrompt::Overwrite { overwrite_note, signed_note });
        } else {
            self.save_in_place();
        }
    }

    /// Opens the native Save As… file dialog for the open document (Ctrl+Shift+S or toolbar
    /// Save As…), any typing committed first.
    pub(crate) fn ask_save_as(&mut self, tx: &mut Tx) {
        self.commit_typing(tx);
        let Some(doc) = &self.doc else { return };
        let opened_id = doc.opened_id;
        let options = FileDialogOptions {
            title: "Save PDF As".into(),
            directory: doc.path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf),
            file_name: Some(suggested_pdf_name(&doc.name)),
            ..Default::default()
        }
        .filter("PDF documents", &["pdf"]);
        self.dismiss_overlays();
        self.save_prompt = None;
        tx.save_file(options, move |s: &mut State, result, _| s.finish_save_as(opened_id, result));
    }

    fn finish_save_as(&mut self, opened_id: u64, result: FileDialogResult) {
        match result {
            Ok(Some(path)) => {
                // Ignore a stale Save As answer if another document was opened meanwhile.
                if self.doc.as_ref().is_some_and(|d| d.opened_id == opened_id) {
                    self.save_to_path(&path, true);
                }
            }
            Ok(None) => {}
            Err(e) => {
                let name = self.doc.as_ref().map_or_else(|| "document".to_string(), |d| d.name.clone());
                self.show_save_error(name, format!("Couldn't show the Save dialog: {e}"));
            }
        }
    }

    /// Writes the open document's current bytes atomically to `doc.path`.
    fn save_in_place(&mut self) -> Saved {
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else { return Saved::Failed };
        self.save_to_path(&path, false)
    }

    /// Writes the open document atomically to `path` (which bytes: see the module's
    /// documentation). When `as_new` is true (Save As…), switches the open document's path and
    /// title to `path` and suppresses the overwrite warning for it.
    fn save_to_path(&mut self, path: &Path, as_new: bool) -> Saved {
        let Some((bytes, not_compacted)) = self.doc.as_ref().map(bytes_to_save) else { return Saved::Failed };
        if let Err(e) = write_atomic(path, &bytes) {
            self.show_save_error(file_name(path), e.to_string());
            return Saved::Failed;
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.edits.mark_saved();
            if as_new {
                doc.path = path.to_path_buf();
                doc.name = file_name(path);
                doc.saved_as_new_file = true;
            }
        }
        // Any prompt opened while an async Save As was in flight is now stale.
        self.save_prompt = None;
        self.title = self.window_title();
        self.clear_save_error();
        // A form saved half-filled: every problem is flagged now, and a toast counts them.
        let flags = self.doc.as_mut().and_then(|d| d.form.as_mut()).and_then(|fv| {
            fv.flag_all();
            fv.flags_note()
        });
        match not_compacted {
            Some(why) => {
                eprintln!("Saved {} without compacting it: {why}", path.display());
                self.show_saved_uncompacted(file_name(path));
                Saved::NotCompacted
            }
            None => {
                if let Some(note) = flags {
                    self.show_saved_with_flags(file_name(path), note);
                }
                Saved::Written
            }
        }
    }

    /// Opens the Open file dialog, prompting first if the open document has unsaved changes.
    pub(crate) fn request_open_dialog(&mut self, tx: &mut Tx) {
        self.guard_dirty(PendingAction::AskOpen, tx);
    }

    /// Opens `path` (e.g. dropped onto the reading view), prompting first if dirty.
    pub(crate) fn request_open_path(&mut self, path: PathBuf, tx: &mut Tx) {
        self.guard_dirty(PendingAction::OpenFile(path), tx);
    }

    /// Closes the window (Ctrl+W), prompting first if dirty.
    pub(crate) fn request_close(&mut self, tx: &mut Tx) {
        self.guard_dirty(PendingAction::CloseWindow, tx);
    }

    /// Quits the app (Ctrl+Q), prompting first if dirty.
    pub(crate) fn request_quit(&mut self, tx: &mut Tx) {
        self.guard_dirty(PendingAction::Quit, tx);
    }

    /// OS close button (`App::on_close_request`): commits any typing, then returns `true`
    /// to close immediately when clean, or opens the Save / Discard / Cancel modal and returns
    /// `false` when dirty.
    pub(crate) fn on_close_request(&mut self, tx: &mut Tx) -> bool {
        self.commit_typing(tx);
        if !self.dirty() {
            return true;
        }
        self.open_unsaved_prompt(PendingAction::CloseWindow);
        false
    }

    /// Runs `action`, prompting first if the document is dirty, any typing committed (see `State::commit_typing`).
    fn guard_dirty(&mut self, action: PendingAction, tx: &mut Tx) {
        self.commit_typing(tx);
        if !self.dirty() {
            self.run_pending_action(action, None, tx);
        } else {
            self.open_unsaved_prompt(action);
        }
    }

    pub(crate) fn open_unsaved_prompt(&mut self, action: PendingAction) {
        self.dismiss_overlays();
        self.save_prompt = Some(SavePrompt::Unsaved {
            action,
            overwrite_note: self.needs_overwrite_warning(),
            signed_note: self.needs_signed_warning(),
        });
    }

    fn run_pending_action(&mut self, action: PendingAction, discarded_doc: Option<(u64, u64)>, tx: &mut Tx) {
        match action {
            PendingAction::CloseWindow => tx.close_window(),
            PendingAction::Quit => tx.quit(),
            PendingAction::AskOpen => self.ask_open(discarded_doc, tx),
            PendingAction::OpenFile(path) => self.open(&path, Some(tx)),
        }
    }

    /// Clicking Save in either save modal.
    pub(crate) fn confirm_save_prompt(&mut self, tx: &mut Tx) {
        let Some(prompt) = self.save_prompt.take() else { return };
        let (overwrite_note, signed_note, action) = match prompt {
            SavePrompt::Overwrite { overwrite_note, signed_note } => (overwrite_note, signed_note, None),
            SavePrompt::Unsaved { action, overwrite_note, signed_note } => (overwrite_note, signed_note, Some(action)),
        };
        let saved = self.save_in_place();
        if saved == Saved::Failed {
            return;
        }
        if overwrite_note {
            self.warned_overwrite_session = true;
        }
        if signed_note && let Some(doc) = self.doc.as_mut() {
            doc.warned_signed = true;
            doc.warned_signed_removals |= doc.edits.removes_content();
        }
        // Closing now would take the toast saying removed content may still be in the file with
        // it; the document is clean, so closing again goes ahead.
        let closes = matches!(action, Some(PendingAction::CloseWindow | PendingAction::Quit));
        if let Some(action) = action
            && !(closes && saved == Saved::NotCompacted)
        {
            self.run_pending_action(action, None, tx);
        }
    }

    /// Clicking Discard in the unsaved-changes modal.
    pub(crate) fn discard_save_prompt(&mut self, tx: &mut Tx) {
        if let Some(SavePrompt::Unsaved { action, .. }) = self.save_prompt.take() {
            let discarded_doc = self.doc.as_ref().map(|d| (d.opened_id, d.id));
            self.run_pending_action(action, discarded_doc, tx);
        }
    }

    /// Clicking Cancel (or Esc / close button / outside) in either save modal.
    pub(crate) fn cancel_save_prompt(&mut self) {
        self.save_prompt = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pagurus-save-{label}-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_atomic_replaces_target_without_leaving_temp_files() {
        let dir = temp_dir("ok");
        let target = dir.join("doc.pdf");
        fs::write(&target, b"old").unwrap();

        write_atomic(&target, b"new-bytes").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-bytes");
        let entries: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(entries, ["doc.pdf"], "no temp file left behind");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_cleans_up_temp_file_when_rename_fails() {
        let dir = temp_dir("fail");
        // Renaming a regular file over an existing directory fails on every OS.
        let target_is_dir = dir.join("occupied.pdf");
        fs::create_dir(&target_is_dir).unwrap();

        let err = write_atomic(&target_is_dir, b"new-bytes").unwrap_err();
        assert!(!err.to_string().is_empty());
        let entries: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(entries, ["occupied.pdf"], "temp file removed after rename failure");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_follows_symlinks_and_preserves_permissions() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = temp_dir("symlink");
        let real_dir = dir.join("real");
        fs::create_dir(&real_dir).unwrap();
        let real_file = real_dir.join("target.pdf");
        fs::write(&real_file, b"old").unwrap();
        fs::set_permissions(&real_file, fs::Permissions::from_mode(0o640)).unwrap();

        let link = dir.join("link.pdf");
        symlink(&real_file, &link).unwrap();

        write_atomic(&link, b"updated").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "symlink preserved");
        assert_eq!(fs::read(&real_file).unwrap(), b"updated", "real target updated");
        assert_eq!(fs::metadata(&real_file).unwrap().permissions().mode() & 0o777, 0o640, "permissions preserved");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn suggested_pdf_name_handles_pdf_extension_and_non_ascii_names() {
        assert_eq!(suggested_pdf_name("report.pdf"), "report.pdf");
        assert_eq!(suggested_pdf_name("REPORT.PDF"), "REPORT.PDF");
        assert_eq!(suggested_pdf_name("report"), "report.pdf");
        assert_eq!(suggested_pdf_name("日本語"), "日本語.pdf");
        assert_eq!(suggested_pdf_name("a"), "a.pdf");
        assert_eq!(suggested_pdf_name(""), "document.pdf");
    }
}
