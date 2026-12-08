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
//! password instead (see `password`).

use pdfcore::{Edit, EditRestrictions};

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

/// Why the pages of a document in the form view can't change.
const FORM_PAGES: &str = "Pages of a form in the form view can't change";
/// Why its comments can't.
const FORM_COMMENTS: &str = "Can't add comments to a form in the form view";
/// Why a dynamic form can't be printed, in the form view or not supported.
const FORM_PRINT: &str = "Print this form from Adobe Reader";
/// Why the pages of a dynamic form that isn't supported can't change, nor its comments.
const UNSUPPORTED: &str = "The pages of this form aren't shown";
/// Why it can't be filled in.
const UNSUPPORTED_FILL: &str = "This dynamic form isn't supported";
/// Why a document that shows its pages isn't filled in (no edit asks for it).
const NO_FORM: &str = "Only a dynamic form in the form view can be filled in";

/// Why an action is blocked by an encrypted document's permissions, and by a certifying
/// signature, for each action the restrictions can block.
const ENCRYPTED_PAGES: &str = "Can't edit pages of an encrypted PDF yet";
const SIGNED_PAGES: &str = "The document's signature doesn't allow page changes";
const ENCRYPTED_COMMENTS: &str = "Can't add comments to an encrypted PDF yet";
const SIGNED_COMMENTS: &str = "The document's signature doesn't allow comments";
const ENCRYPTED_FILES: &str = "The document's permissions don't allow changes to attached files";
const SIGNED_FILES: &str = "The document's signature doesn't allow changes to attached files";
const ENCRYPTED_FILL: &str = "The document's permissions don't allow filling in the form";
const SIGNED_FILL: &str = "The document's signature doesn't allow filling in the form";

impl Doc {
    /// Why the document doesn't let the reader do `action`, to show where it's disabled; `None`
    /// if it does.
    pub(crate) fn block_reason(&self, action: Action) -> Option<&'static str> {
        let content = match (&self.content, action) {
            (
                DocContent::Pages,
                Action::EditPages | Action::EditComments | Action::EditAttachedFiles | Action::Print,
            ) => None,
            (DocContent::Pages, Action::FillForm) => Some(NO_FORM),
            (DocContent::Form(_), Action::EditPages) => Some(FORM_PAGES),
            (DocContent::Form(_), Action::EditComments) => Some(FORM_COMMENTS),
            (DocContent::Form(_), Action::EditAttachedFiles | Action::FillForm) => None,
            (DocContent::UnsupportedForm(_), Action::EditPages | Action::EditComments) => Some(UNSUPPORTED),
            (DocContent::UnsupportedForm(_), Action::EditAttachedFiles) => None,
            (DocContent::UnsupportedForm(_), Action::FillForm) => Some(UNSUPPORTED_FILL),
            (DocContent::Form(_) | DocContent::UnsupportedForm(_), Action::Print) => Some(FORM_PRINT),
        };
        content.or_else(|| restriction(self.restrictions, action))
    }

    /// Does the document take `edit`? Exactly where [`Doc::block_reason`] doesn't block what it
    /// is.
    pub(crate) fn allows_edit(&self, edit: &Edit) -> bool {
        self.block_reason(Action::of(edit)).is_none()
    }
}

/// Why `restrictions` don't allow `action`; `None` if they do. Printing isn't theirs to block.
fn restriction(restrictions: EditRestrictions, action: Action) -> Option<&'static str> {
    let (allowed, encrypted, signed) = match action {
        Action::EditPages => (restrictions.can_edit_pages(), ENCRYPTED_PAGES, SIGNED_PAGES),
        Action::EditComments => (restrictions.can_edit_comments(), ENCRYPTED_COMMENTS, SIGNED_COMMENTS),
        Action::EditAttachedFiles => (restrictions.can_edit_attached_files(), ENCRYPTED_FILES, SIGNED_FILES),
        Action::FillForm => (restrictions.can_fill_forms(), ENCRYPTED_FILL, SIGNED_FILL),
        Action::Print => return None,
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

    use pdfcore::{Edit, EditRestrictions};

    use super::Action;
    use crate::state::{Doc, new_state};

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/");

    /// The document `fixture` as it opens.
    fn doc(fixture: &str) -> Doc {
        let mut s = new_state(true);
        s.open(&Path::new(DIR).join(fixture), None);
        s.doc.take().unwrap_or_else(|| panic!("{fixture} opens: {:?}", s.error))
    }

    const ENC_PAGES: &str = "Can't edit pages of an encrypted PDF yet";
    const SIG_PAGES: &str = "The document's signature doesn't allow page changes";
    const ENC_COMMENTS: &str = "Can't add comments to an encrypted PDF yet";
    const SIG_COMMENTS: &str = "The document's signature doesn't allow comments";
    const ENC_FILES: &str = "The document's permissions don't allow changes to attached files";
    const SIG_FILES: &str = "The document's signature doesn't allow changes to attached files";
    const ENC_FILL: &str = "The document's permissions don't allow filling in the form";
    const SIG_FILL: &str = "The document's signature doesn't allow filling in the form";
    const NO_FORM: &str = "Only a dynamic form in the form view can be filled in";
    const FORM_PAGES: &str = "Pages of a form in the form view can't change";
    const FORM_COMMENTS: &str = "Can't add comments to a form in the form view";
    const FORM_PRINT: &str = "Print this form from Adobe Reader";
    const UNSUPPORTED: &str = "The pages of this form aren't shown";
    const UNSUPPORTED_FILL: &str = "This dynamic form isn't supported";

    /// Kinds of restrictions, each with why it blocks page, comment and attached file edits, and
    /// filling in a form in the form view (`None` where it doesn't).
    type Blocks = (EditRestrictions, [Option<&'static str>; 3], Option<&'static str>);

    fn restrictions() -> Vec<Blocks> {
        let enc =
            |fill_forms, attach_files| EditRestrictions::Encrypted { fill_forms, attach_files, approval_signed: false };
        vec![
            (EditRestrictions::None, [None, None, None], None),
            (EditRestrictions::HasApprovalSignature, [None, None, None], None),
            (EditRestrictions::UsageRights, [None, None, None], None),
            (enc(false, false), [Some(ENC_PAGES), Some(ENC_COMMENTS), Some(ENC_FILES)], Some(ENC_FILL)),
            (enc(true, true), [Some(ENC_PAGES), Some(ENC_COMMENTS), None], None),
            (
                EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: true },
                [Some(ENC_PAGES), Some(ENC_COMMENTS), Some(ENC_FILES)],
                None,
            ),
            (
                EditRestrictions::CertifiedDocMdp { p: 1 },
                [Some(SIG_PAGES), Some(SIG_COMMENTS), Some(SIG_FILES)],
                Some(SIG_FILL),
            ),
            (EditRestrictions::CertifiedDocMdp { p: 2 }, [Some(SIG_PAGES), Some(SIG_COMMENTS), Some(SIG_FILES)], None),
            (EditRestrictions::CertifiedDocMdp { p: 3 }, [Some(SIG_PAGES), None, Some(SIG_FILES)], None),
        ]
    }

    /// One edit of each kind, and the action it is.
    fn edits() -> Vec<(Edit, Action)> {
        use std::sync::Arc;
        vec![
            (Edit::DeletePages { pages: vec![0] }, Action::EditPages),
            (Edit::RotatePages { pages: vec![0], delta_deg: 90 }, Action::EditPages),
            (Edit::ReorderPages { new_order: vec![0] }, Action::EditPages),
            (Edit::DeleteComment { page: 0, order: 0 }, Action::EditComments),
            (Edit::RemoveAttachedFile { index: 0 }, Action::EditAttachedFiles),
            (Edit::FillForm { datasets: Arc::new(Vec::new()), form: Arc::new(Vec::new()) }, Action::FillForm),
        ]
    }

    /// Every action on every kind of content under every kind of restrictions: what's blocked,
    /// why, and that edits are taken exactly where their action isn't blocked.
    #[test]
    fn every_action_on_every_content_under_every_restriction() {
        let contents = [
            ("viewer-test.pdf", "pages"),
            ("viewer-test-form.pdf", "form"),
            ("viewer-test-form-unsupported.pdf", "unsupported"),
        ];
        for (fixture, content) in contents {
            let mut doc = doc(fixture);
            for (r, [pages, comments, files], fill) in restrictions() {
                doc.restrictions = r;
                let expected = match content {
                    "pages" => [pages, comments, files, Some(NO_FORM), None],
                    "form" => [Some(FORM_PAGES), Some(FORM_COMMENTS), files, fill, Some(FORM_PRINT)],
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
