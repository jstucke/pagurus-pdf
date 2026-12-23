//! What the open document lets the reader do (Read-only in the glossary), and why not where it
//! doesn't: the one place the rules and their reasons live. The UI disables what
//! [`Doc::block_reason`] blocks, saying why, and [`Doc::allows_edit`] turns away an edit asked for
//! anyway, from the same rules.
//!
//! What shows decides first: in the form view only the form is filled in and attached files
//! change, a dynamic form that isn't supported shows no pages, so only its attached files change,
//! and neither prints (it would print the placeholder page). Then the document's restrictions:
//! an encrypted document is read-only but where its permissions allow filling in its form or
//! changing its attached files, and a certifying signature allows what its level allows. A
//! document whose permissions forbid printing doesn't block Print…, which asks for its owner
//! password instead (see `password`). A damaged document that can't be repaired takes no edits.
//! Signing has rules of its own (`pdfcore::MaySign`), as each
//! that applies to the document counts.

use pdfcore::{CantSign, Damage, Edit, EditRestrictions};

use crate::form::FormView;
use crate::state::{Doc, DocContent};

/// Something the reader may want to do to the open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Rotate, delete, move or insert pages.
    EditPages,
    /// Add, change or delete comments.
    EditComments,
    /// Attach or remove files.
    EditAttachedFiles,
    /// Fill in its dynamic form.
    FillForm,
    /// Print it.
    Print,
    /// Sign in one of its empty signature fields.
    SignInEmptyField,
    /// Sign in a new signature field.
    SignInNewField,
}

impl Action {
    /// What making `edit` is.
    pub(crate) fn of(edit: &Edit) -> Action {
        match edit {
            Edit::RotatePages { .. }
            | Edit::DeletePages { .. }
            | Edit::ReorderPages { .. }
            | Edit::InsertPages { .. } => Action::EditPages,
            Edit::AddTextMark(_) | Edit::SetText { .. } | Edit::SetColor { .. } | Edit::DeleteComment { .. } => {
                Action::EditComments
            }
            Edit::AttachFiles { .. } | Edit::RemoveAttachedFile { .. } => Action::EditAttachedFiles,
            Edit::FillForm { .. } => Action::FillForm,
        }
    }
}

/// Why a form the document lets be filled in is read-only: saving it would change the catalog
/// (see [`crate::form::FormView::catalog_bound`]); the form view says so above the form.
pub(crate) const CATALOG_BOUND: &str =
    "This form is read-only: it is stored in a way that can't be saved without changing the document's structure.";
/// Why the pages of a document in the form view can't change.
const FORM_PAGES: &str = "Pages of a form in the form view can't change";
/// Why its comments can't.
const FORM_COMMENTS: &str = "Can't add comments to a form in the form view";
/// Why a dynamic form can't be printed, in the form view or not supported.
const FORM_PRINT: &str = "Print this form from Adobe Reader";
/// Why the pages of a dynamic form that isn't supported can't change, nor its comments.
const UNSUPPORTED: &str = "The pages of this form aren't shown";
/// Why a form in the form view can't be signed.
const FORM_SIGN: &str = "Forms shown in the form view can't be signed yet";
/// Why a document that shows its pages isn't filled in (no edit asks for it).
const NO_FORM: &str = "Only a dynamic form in the form view can be filled in";

// Why the restrictions block each action they can: an encrypted document's permissions (the
// `ENCRYPTED_` ones), or a certifying signature (the `SIGNED_` ones).
const ENCRYPTED_PAGES: &str = "Can't edit pages of an encrypted PDF yet";
const SIGNED_PAGES: &str = "The document's signature doesn't allow page changes";
const ENCRYPTED_COMMENTS: &str = "Can't add comments to an encrypted PDF yet";
const SIGNED_COMMENTS: &str = "The document's signature doesn't allow comments";
const ENCRYPTED_FILES: &str = "The document's permissions don't allow changes to attached files";
const SIGNED_FILES: &str = "The document's signature doesn't allow changes to attached files";
const ENCRYPTED_FILL: &str = "The document's permissions don't allow filling in the form";
const SIGNED_FILL: &str = "The document's signature doesn't allow filling in the form";

/// Why a damaged document that can't be repaired takes no edits.
const DAMAGED: &str = "This document is damaged and can't be changed";

// Why a document can't be signed, whatever restricts it.
const DAMAGED_SIGN: &str = "This document is damaged and can't be signed";
const CERTIFIED_SIGN: &str = "The certifying signature doesn't allow more signatures";
const ENCRYPTION_SIGN: &str = "Documents with this encryption can't be signed";
const PERMISSIONS_SIGN: &str = "The document's permissions don't allow signing";
const USAGE_RIGHTS_SIGN: &str = "The document's usage rights don't allow signing";
/// Why a form whose fields Acrobat builds from its template can't be signed in a new one.
const FROM_TEMPLATE_SIGN: &str = "Acrobat wouldn't show a signature in this form outside its own signature fields";
/// Why a document that can be signed in its empty signature fields can't be in a new one.
pub(crate) const ONLY_EMPTY_FIELDS_SIGN: &str = "This document only allows signing its empty signature fields";

impl Doc {
    /// Why the document doesn't let the reader do `action`, to show where it's disabled; `None`
    /// if it does.
    pub(crate) fn block_reason(&self, action: Action) -> Option<&'static str> {
        let by_content = match (&self.content, action) {
            (
                DocContent::Pages,
                Action::EditPages | Action::EditComments | Action::EditAttachedFiles | Action::Print,
            ) => None,
            (DocContent::Pages, Action::FillForm) => Some(NO_FORM),
            (DocContent::Pages, Action::SignInEmptyField) => {
                return self.may_sign.in_empty_field.err().map(cant_sign);
            }
            (DocContent::Pages, Action::SignInNewField) => {
                let only_empty_fields = self.may_sign.in_new_field.err().map(|reason| match reason {
                    CantSign::FieldsFromTemplate => cant_sign(reason),
                    _ => ONLY_EMPTY_FIELDS_SIGN,
                });
                return self.block_reason(Action::SignInEmptyField).or(only_empty_fields);
            }
            (DocContent::Form(_), Action::EditPages) => Some(FORM_PAGES),
            (DocContent::Form(_), Action::EditComments) => Some(FORM_COMMENTS),
            (DocContent::Form(_), Action::EditAttachedFiles) => None,
            // What the restrictions say comes first: a catalog-bound form is one they allow.
            (DocContent::Form(fv), Action::FillForm) => {
                return restriction(self.restrictions, action)
                    .or(self.beyond_repair(action))
                    .or(fv.catalog_bound().then_some(CATALOG_BOUND));
            }
            (DocContent::Form(_), Action::SignInEmptyField | Action::SignInNewField) => Some(FORM_SIGN),
            (
                DocContent::UnsupportedForm(_),
                Action::EditPages | Action::EditComments | Action::SignInEmptyField | Action::SignInNewField,
            ) => Some(UNSUPPORTED),
            (DocContent::UnsupportedForm(_), Action::EditAttachedFiles) => None,
            (DocContent::UnsupportedForm(_), Action::FillForm) => Some(crate::form::UNSUPPORTED_TITLE),
            (DocContent::Form(_) | DocContent::UnsupportedForm(_), Action::Print) => Some(FORM_PRINT),
        };
        by_content.or_else(|| restriction(self.restrictions, action)).or_else(|| self.beyond_repair(action))
    }

    /// What the form view says above a form that can't be filled in, though nothing about the
    /// document shows that otherwise.
    pub(crate) fn form_note(&self) -> Option<&'static str> {
        let says_why = self.form().is_some_and(FormView::catalog_bound) || self.damage == Damage::Beyond;
        says_why.then(|| self.block_reason(Action::FillForm)).flatten()
    }

    /// Why `action` isn't allowed where the document is too damaged to change and can't be repaired
    /// (one that can be asks for that first: see `repair`); `None` if it is.
    fn beyond_repair(&self, action: Action) -> Option<&'static str> {
        let changes = match action {
            Action::EditPages | Action::EditComments | Action::EditAttachedFiles | Action::FillForm => true,
            // They have reasons of their own.
            Action::Print | Action::SignInEmptyField | Action::SignInNewField => false,
        };
        (changes && self.damage == Damage::Beyond).then_some(DAMAGED)
    }

    /// Does the document take `edit`? Exactly where [`Doc::block_reason`] doesn't block what it
    /// is.
    pub(crate) fn allows_edit(&self, edit: &Edit) -> bool {
        self.block_reason(Action::of(edit)).is_none()
    }
}

/// Why a document can't be signed where `reason` forbids it.
fn cant_sign(reason: CantSign) -> &'static str {
    match reason {
        CantSign::Damaged => DAMAGED_SIGN,
        CantSign::DynamicForm => FORM_SIGN,
        CantSign::Certified => CERTIFIED_SIGN,
        CantSign::Encryption => ENCRYPTION_SIGN,
        CantSign::Permissions => PERMISSIONS_SIGN,
        CantSign::UsageRights => USAGE_RIGHTS_SIGN,
        CantSign::FieldsFromTemplate => FROM_TEMPLATE_SIGN,
    }
}

/// Why `restrictions` don't allow `action`; `None` if they do. Printing and signing aren't
/// theirs to block.
fn restriction(restrictions: EditRestrictions, action: Action) -> Option<&'static str> {
    let (allowed, encrypted, signed) = match action {
        Action::EditPages => (restrictions.can_edit_pages(), ENCRYPTED_PAGES, SIGNED_PAGES),
        Action::EditComments => (restrictions.can_edit_comments(), ENCRYPTED_COMMENTS, SIGNED_COMMENTS),
        Action::EditAttachedFiles => (restrictions.can_edit_attached_files(), ENCRYPTED_FILES, SIGNED_FILES),
        Action::FillForm => (restrictions.can_fill_forms(), ENCRYPTED_FILL, SIGNED_FILL),
        Action::Print | Action::SignInEmptyField | Action::SignInNewField => return None,
    };
    match restrictions {
        _ if allowed => None,
        EditRestrictions::Encrypted { .. } => Some(encrypted),
        // Only a certifying signature blocks anything otherwise.
        _ => Some(signed),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::SystemTime;

    use pdfcore::{CantSign, Color, Edit, EditRestrictions, LocalTime, MaySign, TextMark, TextMarkKind};

    use super::Action;
    use crate::state::{Doc, new_state};

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/");

    /// The document `fixture` as it opens.
    fn doc(fixture: &str) -> Doc {
        let mut s = new_state(true);
        s.open(&Path::new(DIR).join(fixture), None);
        s.doc.take().unwrap_or_else(|| panic!("{fixture} opens: {:?}", s.error))
    }

    // The reasons, as the reader reads them.
    const ENC_PAGES: &str = "Can't edit pages of an encrypted PDF yet";
    const SIG_PAGES: &str = "The document's signature doesn't allow page changes";
    const ENC_COMMENTS: &str = "Can't add comments to an encrypted PDF yet";
    const SIG_COMMENTS: &str = "The document's signature doesn't allow comments";
    const ENC_FILES: &str = "The document's permissions don't allow changes to attached files";
    const SIG_FILES: &str = "The document's signature doesn't allow changes to attached files";
    const ENC_FILL: &str = "The document's permissions don't allow filling in the form";
    const SIG_FILL: &str = "The document's signature doesn't allow filling in the form";
    const NO_FORM: &str = "Only a dynamic form in the form view can be filled in";
    const CATALOG: &str =
        "This form is read-only: it is stored in a way that can't be saved without changing the document's structure.";
    const FORM_PAGES: &str = "Pages of a form in the form view can't change";
    const FORM_COMMENTS: &str = "Can't add comments to a form in the form view";
    const FORM_PRINT: &str = "Print this form from Adobe Reader";
    const UNSUPPORTED: &str = "The pages of this form aren't shown";
    const UNSUPPORTED_FILL: &str = "This dynamic form isn't supported";

    /// What each rule against signing says, on a document that shows its pages; a dynamic form's
    /// own reason comes first. What the document allows besides doesn't matter.
    #[test]
    fn signing_is_blocked_by_what_the_document_allows_to_sign() {
        let mut pages = doc("viewer-test.pdf");
        pages.restrictions = EditRestrictions::CertifiedDocMdp { p: 2 };
        assert_eq!(pages.block_reason(Action::SignInEmptyField), None);
        assert_eq!(pages.block_reason(Action::SignInNewField), None);
        for (reason, says) in [
            (CantSign::Damaged, "This document is damaged and can't be signed"),
            (CantSign::Certified, "The certifying signature doesn't allow more signatures"),
            (CantSign::Encryption, "Documents with this encryption can't be signed"),
            (CantSign::Permissions, "The document's permissions don't allow signing"),
            (CantSign::UsageRights, "The document's usage rights don't allow signing"),
        ] {
            pages.may_sign = MaySign { in_empty_field: Err(reason), in_new_field: Err(reason) };
            assert_eq!(pages.block_reason(Action::SignInEmptyField), Some(says));
            assert_eq!(pages.block_reason(Action::SignInNewField), Some(says));
            pages.may_sign = MaySign { in_empty_field: Ok(()), in_new_field: Err(reason) };
            assert_eq!(pages.block_reason(Action::SignInEmptyField), None, "only a new field is blocked");
            assert_eq!(
                pages.block_reason(Action::SignInNewField),
                Some("This document only allows signing its empty signature fields")
            );
        }
        let from_template = Err(CantSign::FieldsFromTemplate);
        pages.may_sign = MaySign { in_empty_field: Ok(()), in_new_field: from_template };
        assert_eq!(pages.block_reason(Action::SignInEmptyField), None);
        assert_eq!(
            pages.block_reason(Action::SignInNewField),
            Some("Acrobat wouldn't show a signature in this form outside its own signature fields")
        );
        let (form, unsupported) = (doc("viewer-test-form.pdf"), doc("viewer-test-form-unsupported.pdf"));
        for action in [Action::SignInEmptyField, Action::SignInNewField] {
            assert_eq!(form.block_reason(action), Some("Forms shown in the form view can't be signed yet"));
            assert_eq!(unsupported.block_reason(action), Some(UNSUPPORTED));
        }
    }

    /// What the fixtures allow, as they open.
    #[test]
    fn empty_fields_can_be_signed_where_the_certification_or_the_permissions_allow_it() {
        for (fixture, says) in [
            ("viewer-test-signature-field.pdf", None),
            ("viewer-test-signature-field-certified.pdf", None),
            ("viewer-test-signature-field-encrypted.pdf", None),
            (
                "viewer-test-signature-field-certified-final.pdf",
                Some("The certifying signature doesn't allow more signatures"),
            ),
        ] {
            assert_eq!(doc(fixture).block_reason(Action::SignInEmptyField), says, "{fixture}");
        }
    }

    /// Kinds of restrictions, each with why it blocks page, comment and attached file edits, and
    /// filling in a form in the form view (`None` where it doesn't).
    type Blocks = (EditRestrictions, [Option<&'static str>; 3], Option<&'static str>);

    fn restrictions() -> Vec<Blocks> {
        let mut all = vec![
            (EditRestrictions::None, [None, None, None], None),
            (EditRestrictions::HasApprovalSignature, [None, None, None], None),
            (EditRestrictions::UsageRights, [None, None, None], None),
            (
                EditRestrictions::CertifiedDocMdp { p: 1 },
                [Some(SIG_PAGES), Some(SIG_COMMENTS), Some(SIG_FILES)],
                Some(SIG_FILL),
            ),
            (EditRestrictions::CertifiedDocMdp { p: 2 }, [Some(SIG_PAGES), Some(SIG_COMMENTS), Some(SIG_FILES)], None),
            (EditRestrictions::CertifiedDocMdp { p: 3 }, [Some(SIG_PAGES), None, Some(SIG_FILES)], None),
        ];
        for fill_forms in [false, true] {
            for attach_files in [false, true] {
                for approval_signed in [false, true] {
                    let r = EditRestrictions::Encrypted { fill_forms, attach_files, approval_signed };
                    let files = (!attach_files).then_some(ENC_FILES);
                    all.push((r, [Some(ENC_PAGES), Some(ENC_COMMENTS), files], (!fill_forms).then_some(ENC_FILL)));
                }
            }
        }
        all
    }

    /// One edit of each kind, and the action it is.
    fn edits() -> Vec<(Edit, Action)> {
        let time = LocalTime { time: SystemTime::UNIX_EPOCH, utc_offset_minutes: 0 };
        let color = Color { r: 255, g: 255, b: 0 };
        let mark = TextMark { kind: TextMarkKind::Highlight, color, author: None, time, pages: Vec::new() };
        vec![
            (Edit::RotatePages { pages: vec![0], delta_deg: 90 }, Action::EditPages),
            (Edit::DeletePages { pages: vec![0] }, Action::EditPages),
            (Edit::ReorderPages { new_order: vec![0] }, Action::EditPages),
            (Edit::InsertPages { at: 0, sources: Vec::new() }, Action::EditPages),
            (Edit::AttachFiles { files: Vec::new() }, Action::EditAttachedFiles),
            (Edit::RemoveAttachedFile { index: 0 }, Action::EditAttachedFiles),
            (Edit::AddTextMark(mark), Action::EditComments),
            (Edit::SetText { page: 0, order: 0, text: String::new(), time }, Action::EditComments),
            (Edit::SetColor { page: 0, order: 0, color, time }, Action::EditComments),
            (Edit::DeleteComment { page: 0, order: 0 }, Action::EditComments),
            (Edit::FillForm { datasets: Arc::new(Vec::new()), form: Arc::new(Vec::new()) }, Action::FillForm),
        ]
    }

    /// Every action on every kind of content under every kind of restrictions: what's blocked,
    /// why, and that each kind of edit is taken exactly where its action isn't blocked.
    #[test]
    fn every_action_on_every_content_under_every_restriction() {
        let contents = [
            ("viewer-test.pdf", "pages"),
            ("viewer-test-form.pdf", "form"),
            ("viewer-test-form-inline.pdf", "catalog-bound form"),
            ("viewer-test-form-unsupported.pdf", "unsupported form"),
        ];
        for (fixture, content) in contents {
            let mut doc = doc(fixture);
            for (r, [pages, comments, files], fill) in restrictions() {
                doc.restrictions = r;
                let expected = match content {
                    "pages" => [pages, comments, files, Some(NO_FORM), None],
                    "form" => [Some(FORM_PAGES), Some(FORM_COMMENTS), files, fill, Some(FORM_PRINT)],
                    "catalog-bound form" => {
                        [Some(FORM_PAGES), Some(FORM_COMMENTS), files, fill.or(Some(CATALOG)), Some(FORM_PRINT)]
                    }
                    _ => [Some(UNSUPPORTED), Some(UNSUPPORTED), files, Some(UNSUPPORTED_FILL), Some(FORM_PRINT)],
                };
                let actions = [
                    Action::EditPages,
                    Action::EditComments,
                    Action::EditAttachedFiles,
                    Action::FillForm,
                    Action::Print,
                ];
                for (action, want) in actions.into_iter().zip(expected) {
                    assert_eq!(doc.block_reason(action), want, "{content}, {r:?}, {action:?}");
                }
                for (edit, action) in edits() {
                    assert_eq!(Action::of(&edit), action, "{edit:?}");
                    assert_eq!(
                        doc.allows_edit(&edit),
                        doc.block_reason(action).is_none(),
                        "{content}, {r:?}, {edit:?}"
                    );
                }
            }
        }
    }
}
