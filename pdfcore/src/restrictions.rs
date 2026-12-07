//! What a document allows the viewer to change ([`EditRestrictions`]; see "Read-only" in the
//! glossary): an encrypted document only a filled-in form and its attached files, where its
//! permissions allow it, one
//! certified by a DocMDP signature only what its level allows, one with approval signatures
//! anything, though readers will see the change came after signing, and one with usage rights
//! anything too.

use std::collections::HashSet;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

use crate::objects::dicts;

/// How deep a form's field tree may go: real ones have a few levels.
const MAX_DEPTH: usize = 32;

/// Is `pdf` encrypted? hayro says which password opened it only if it is.
pub(crate) fn is_encrypted(pdf: &Pdf) -> bool {
    pdf.password_kind().is_some()
}

/// What a document allows to change, from the most restrictive reason that applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditRestrictions {
    /// Nothing stands in the way.
    None,
    /// Encrypted (even with an empty user password, as files protected by an owner password
    /// only are): no changes but filling in forms, where `fill_forms`: its permissions allow it
    /// (`/P` bit 6, or 9 from revision 3) or its owner password opened it, an update can be
    /// encrypted as it is, and a certifying signature doesn't forbid it; and attaching or
    /// removing files, where `attach_files`: likewise, by `/P` bit 4 (changing the document);
    /// `approval_signed` if it's signed with approval signatures only (see
    /// [`EditRestrictions::HasApprovalSignature`]).
    Encrypted { fill_forms: bool, attach_files: bool, approval_signed: bool },
    /// Certified by a DocMDP signature allowing changes of level `p`: 1 none, 2 filling in
    /// forms (the default), 3 forms and comments.
    CertifiedDocMdp { p: u8 },
    /// Signed with approval signatures only: any change, which leaves them valid but shows
    /// readers it came after signing.
    HasApprovalSignature,
    /// Carries usage rights (`/Perms /UR3`) and no other signature: any change. Like a signed
    /// document it is saved as an incremental update, so the usage rights stay valid, but
    /// without a note that it was changed after signing (ADR 0008).
    UsageRights,
}

impl EditRestrictions {
    /// May pages be rotated, deleted, moved or inserted?
    pub fn can_edit_pages(self) -> bool {
        matches!(self, EditRestrictions::None | EditRestrictions::HasApprovalSignature | EditRestrictions::UsageRights)
    }

    /// May files be attached or removed? Not on a certified document: no DocMDP level allows
    /// it; on an encrypted one where its permissions do.
    pub fn can_edit_attached_files(self) -> bool {
        match self {
            EditRestrictions::None | EditRestrictions::HasApprovalSignature | EditRestrictions::UsageRights => true,
            EditRestrictions::Encrypted { attach_files, .. } => attach_files,
            EditRestrictions::CertifiedDocMdp { .. } => false,
        }
    }

    /// May comments be added, changed or removed?
    pub fn can_edit_comments(self) -> bool {
        match self {
            EditRestrictions::None | EditRestrictions::HasApprovalSignature | EditRestrictions::UsageRights => true,
            EditRestrictions::Encrypted { .. } => false,
            EditRestrictions::CertifiedDocMdp { p } => p >= 3,
        }
    }

    /// May a form be filled in? Not on an encrypted document whose permissions forbid it, nor
    /// one certified at level 1.
    pub fn can_fill_forms(self) -> bool {
        match self {
            EditRestrictions::None | EditRestrictions::HasApprovalSignature | EditRestrictions::UsageRights => true,
            EditRestrictions::Encrypted { fill_forms, .. } => fill_forms,
            EditRestrictions::CertifiedDocMdp { p } => p >= 2,
        }
    }

    /// Is it signed without certification, so a save should warn that readers will see the
    /// change came after signing? (A certified document reads as certified, whatever approval
    /// signatures it has too.)
    pub fn has_approval_signature(self) -> bool {
        matches!(
            self,
            EditRestrictions::HasApprovalSignature | EditRestrictions::Encrypted { approval_signed: true, .. }
        )
    }
}

/// What an encrypted document's encryption allows: what its permissions allow or its owner
/// password lifts, if an update can be encrypted as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Permissions {
    /// Filling in forms.
    pub(crate) fill_forms: bool,
    /// Changing the document (`/P` bit 4): attaching and removing files is all that's taken.
    pub(crate) modify: bool,
}

/// The restrictions of a document with cross-reference data `xref`: if it's encrypted,
/// `permissions` says what its encryption allows.
pub(crate) fn read(permissions: Option<Permissions>, xref: &XRef) -> EditRestrictions {
    let unencrypted = unencrypted(xref);
    match permissions {
        Some(p) => EditRestrictions::Encrypted {
            fill_forms: p.fill_forms && unencrypted.can_fill_forms(),
            attach_files: p.modify && unencrypted.can_edit_attached_files(),
            approval_signed: unencrypted == EditRestrictions::HasApprovalSignature,
        },
        None => unencrypted,
    }
}

/// The restrictions of a document with cross-reference data `xref` were it not encrypted.
fn unencrypted(xref: &XRef) -> EditRestrictions {
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return EditRestrictions::None };
    let perms = catalog.get::<Dict<'_>>(b"Perms");
    if let Some(sig) = perms.as_ref().and_then(|p| p.get::<Dict<'_>>(b"DocMDP")) {
        return EditRestrictions::CertifiedDocMdp { p: docmdp_level(&sig, xref) };
    }
    let fields = catalog.get::<Dict<'_>>(b"AcroForm").and_then(|f| f.get::<Array<'_>>(b"Fields"));
    if fields.is_some_and(|f| any_signed(&f, xref, false, 0, &mut HashSet::new())) {
        return EditRestrictions::HasApprovalSignature;
    }
    if perms.is_some_and(|p| p.get::<Dict<'_>>(b"UR3").is_some()) {
        return EditRestrictions::UsageRights;
    }
    EditRestrictions::None
}

/// The level of changes certifying signature `sig` allows: its DocMDP reference's transform
/// parameters' `/P`, 2 if it doesn't say (or says something else). A reference without a
/// `/TransformMethod` is a DocMDP one (its default).
fn docmdp_level(sig: &Dict<'_>, xref: &XRef) -> u8 {
    sig.get::<Array<'_>>(b"Reference")
        .into_iter()
        .flat_map(|r| dicts(r, xref))
        .map(|(_, r)| r)
        .find(|r| r.get::<Name<'_>>(b"TransformMethod").is_none_or(|m| m.as_ref() == b"DocMDP"))
        .and_then(|r| r.get::<Dict<'_>>(b"TransformParams"))
        .and_then(|t| t.get::<i64>(b"P"))
        .and_then(|p| u8::try_from(p).ok())
        .filter(|p| (1..=3).contains(p))
        .unwrap_or(2)
}

/// Is any field in `fields` (and under them, `depth` levels down) a signed signature field: of
/// type `/Sig` (its own or inherited, `sig` for the parent's) whose value is a signature? `seen`
/// holds the fields already looked at by reference, so a tree that loops ends (one written
/// inline can't loop).
fn any_signed(fields: &Array<'_>, xref: &XRef, sig: bool, depth: usize, seen: &mut HashSet<ObjectIdentifier>) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    dicts(fields.clone(), xref).any(|(id, f)| {
        if id.is_some_and(|id| !seen.insert(id)) {
            return false;
        }
        let sig = f.get::<Name<'_>>(b"FT").map_or(sig, |t| t.as_ref() == b"Sig");
        (sig && f.get::<Dict<'_>>(b"V").is_some())
            || f.get::<Array<'_>>(b"Kids").is_some_and(|k| any_signed(&k, xref, sig, depth + 1, seen))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::tests::pdf_with;

    /// The restrictions of a document with catalog entries `catalog` and objects 7, 8... `objects`.
    fn of(catalog: &str, objects: &[&str]) -> EditRestrictions {
        pdf_with(catalog, objects, &[] as &[&str], 0).restrictions()
    }

    const SIG: &str = "<< /Type /Sig /Contents <00> >>";

    #[test]
    fn a_signed_field_inline_under_an_indirect_parent_counts() {
        let r =
            of("/AcroForm << /Fields [7 0 R] >>", &["<< /FT /Sig /T (Sigs) /Kids [<< /T (One) /V 8 0 R >>] >>", SIG]);
        assert_eq!(r, EditRestrictions::HasApprovalSignature);
    }

    #[test]
    fn a_signed_field_after_another_inline_field_counts() {
        let r = of("/AcroForm << /Fields [<< /FT /Tx /T (A) >> << /FT /Sig /T (S) /V 7 0 R >>] >>", &[SIG]);
        assert_eq!(r, EditRestrictions::HasApprovalSignature);
    }

    #[test]
    fn a_signed_field_after_a_null_or_missing_one_counts() {
        let r = of("/AcroForm << /Fields [null 99 0 R 7 0 R] >>", &["<< /FT /Sig /T (S) /V 8 0 R >>", SIG]);
        assert_eq!(r, EditRestrictions::HasApprovalSignature);
    }

    #[test]
    fn an_unsigned_signature_field_doesnt_count() {
        let r = of(
            "/AcroForm << /Fields [7 0 R 8 0 R] >>",
            &["<< /FT /Sig /T (Empty) >>", "<< /FT /Sig /T (Null) /V null >>"],
        );
        assert_eq!(r, EditRestrictions::None);
    }

    #[test]
    fn a_field_tree_that_loops_ends() {
        let r = of("/AcroForm << /Fields [7 0 R] >>", &["<< /FT /Sig /T (Loop) /Kids [7 0 R] >>"]);
        assert_eq!(r, EditRestrictions::None);
    }

    /// A certified document whose signature (7) has `/Reference` `reference`.
    fn certified(reference: &str) -> EditRestrictions {
        of("/Perms << /DocMDP 7 0 R >>", &[&format!("<< /Type /Sig /Reference {reference} >>")])
    }

    #[test]
    fn a_docmdp_reference_may_leave_out_its_method_and_follow_a_null() {
        assert_eq!(certified("[null << /TransformParams << /P 3 >> >>]"), EditRestrictions::CertifiedDocMdp { p: 3 });
    }

    #[test]
    fn the_docmdp_reference_is_found_after_another_kind() {
        let r = certified(
            "[<< /TransformMethod /FieldMDP /TransformParams << /P 1 >> >> << /TransformMethod /DocMDP /TransformParams << /P 3 >> >>]",
        );
        assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 3 });
    }

    #[test]
    fn a_certifying_signature_without_a_reference_or_with_a_level_out_of_range_allows_forms() {
        assert_eq!(certified("null"), EditRestrictions::CertifiedDocMdp { p: 2 });
        assert_eq!(certified("[<< /TransformParams << /P 4 >> >>]"), EditRestrictions::CertifiedDocMdp { p: 2 });
    }

    /// Catalog entries naming usage rights: signature 7, [`USAGE_RIGHTS_SIG`].
    const USAGE_RIGHTS: &str = "/Perms << /UR3 7 0 R >>";
    /// The signature that grants usage rights.
    const USAGE_RIGHTS_SIG: &str = "<< /Type /Sig /Reference [<< /TransformMethod /UR3 /TransformParams << /Document [/FullSave] /Form [/FillIn] >> >>] >>";

    #[test]
    fn usage_rights_allow_every_change_without_flagging_a_signature() {
        let r = of(USAGE_RIGHTS, &[USAGE_RIGHTS_SIG]);
        assert_eq!(r, EditRestrictions::UsageRights);
        assert!(r.can_edit_pages() && r.can_edit_attached_files() && r.can_edit_comments());
        assert!(!r.has_approval_signature());
    }

    #[test]
    fn usage_rights_count_inline_or_behind_an_indirect_perms_but_not_as_null() {
        let inline = format!("/Perms << /UR3 {USAGE_RIGHTS_SIG} >>");
        assert_eq!(of(&inline, &[]), EditRestrictions::UsageRights);
        let indirect = of("/Perms 7 0 R", &["<< /UR3 8 0 R >>", USAGE_RIGHTS_SIG]);
        assert_eq!(indirect, EditRestrictions::UsageRights);
        assert_eq!(of("/Perms << /UR3 null >>", &[]), EditRestrictions::None);
        assert_eq!(of("/Perms << /UR3 99 0 R >>", &[]), EditRestrictions::None);
    }

    #[test]
    fn usage_rights_with_a_signature_read_as_the_signature() {
        let r = of("/Perms << /UR3 7 0 R /DocMDP 8 0 R >>", &[USAGE_RIGHTS_SIG, SIG]);
        assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 2 });
        let r = of(
            &format!("{USAGE_RIGHTS} /AcroForm << /Fields [8 0 R] >>"),
            &[USAGE_RIGHTS_SIG, "<< /FT /Sig /V 9 0 R >>", SIG],
        );
        assert_eq!(r, EditRestrictions::HasApprovalSignature);
    }

    #[test]
    fn a_certified_document_with_approval_signatures_too_reads_as_certified() {
        let r = of("/Perms << /DocMDP 7 0 R >> /AcroForm << /Fields [8 0 R] >>", &[SIG, "<< /FT /Sig /V 7 0 R >>"]);
        assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 2 });
    }

    #[test]
    fn an_encrypted_document_with_approval_signatures_is_flagged_where_it_may_be_filled_in() {
        let all = Some(Permissions { fill_forms: true, modify: true });
        let doc = pdf_with("/AcroForm << /Fields [7 0 R] >>", &["<< /FT /Sig /V 8 0 R >>", SIG], &[] as &[&str], 0);
        let r = read(all, doc.pdf.xref());
        assert_eq!(r, EditRestrictions::Encrypted { fill_forms: true, attach_files: true, approval_signed: true });
        assert!(r.can_fill_forms() && r.has_approval_signature(), "a save warns as for an unencrypted one");
        let certified = pdf_with("/Perms << /DocMDP 7 0 R >>", &[SIG], &[] as &[&str], 0);
        let r = read(all, certified.pdf.xref());
        assert_eq!(r, EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: false });
        assert!(!r.can_edit_attached_files(), "no certification level allows attaching files");
        assert!(!read(Some(Permissions::default()), doc.pdf.xref()).can_fill_forms(), "the permissions still count");
    }

    #[test]
    fn an_encrypted_document_takes_attached_files_where_its_permissions_allow_changes() {
        let doc = pdf_with("", &[], &[] as &[&str], 0);
        let with = |fill_forms, modify| read(Some(Permissions { fill_forms, modify }), doc.pdf.xref());
        assert!(with(false, true).can_edit_attached_files() && !with(false, true).can_fill_forms());
        assert!(!with(true, false).can_edit_attached_files());
        assert!(!with(true, true).can_edit_pages() && !with(true, true).can_edit_comments(), "only the files");
    }
}
