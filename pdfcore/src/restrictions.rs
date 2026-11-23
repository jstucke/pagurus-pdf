//! What a document allows the viewer to change ([`EditRestrictions`]; see "Read-only" in the
//! glossary): an encrypted document nothing (writing encrypted objects isn't supported), one
//! certified by a DocMDP signature only what its level allows, and one with approval signatures
//! anything, though readers will see the change came after signing.

use std::collections::HashSet;

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

/// How deep a form's field tree may go: real ones have a few levels.
const MAX_DEPTH: usize = 32;

/// A password no document has, to tell whether one that opened with the empty password is
/// encrypted (see [`crate::Document::restrictions`]).
pub(crate) const NO_PASSWORD: &str = "\u{1}pagurus: not a password\u{1}";

/// What a document allows to change, from the most restrictive reason that applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditRestrictions {
    /// Nothing stands in the way.
    None,
    /// Encrypted (even with an empty user password, as files protected by an owner password
    /// only are): no changes.
    Encrypted,
    /// Certified by a DocMDP signature allowing changes of level `p`: 1 none, 2 filling in
    /// forms (the default), 3 forms and comments.
    CertifiedDocMdp { p: u8 },
    /// Signed with approval signatures only: any change, which leaves them valid but shows
    /// readers it came after signing.
    HasApprovalSignature,
}

impl EditRestrictions {
    /// May pages be rotated, deleted, moved or inserted?
    pub fn can_edit_pages(self) -> bool {
        matches!(self, EditRestrictions::None | EditRestrictions::HasApprovalSignature)
    }

    /// May comments be added, changed or removed?
    pub fn can_edit_comments(self) -> bool {
        match self {
            EditRestrictions::None | EditRestrictions::HasApprovalSignature => true,
            EditRestrictions::Encrypted => false,
            EditRestrictions::CertifiedDocMdp { p } => p >= 3,
        }
    }

    /// Is it signed without certification, so a save should warn that readers will see the
    /// change came after signing? (A certified document reads as certified, whatever approval
    /// signatures it has too.)
    pub fn has_approval_signature(self) -> bool {
        self == EditRestrictions::HasApprovalSignature
    }
}

/// The restrictions of a document with cross-reference data `xref`, `encrypted` or not.
pub(crate) fn read(encrypted: bool, xref: &XRef) -> EditRestrictions {
    if encrypted {
        return EditRestrictions::Encrypted;
    }
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return EditRestrictions::None };
    if let Some(sig) = catalog.get::<Dict<'_>>(b"Perms").and_then(|p| p.get::<Dict<'_>>(b"DocMDP")) {
        return EditRestrictions::CertifiedDocMdp { p: docmdp_level(&sig, xref) };
    }
    let fields = catalog.get::<Dict<'_>>(b"AcroForm").and_then(|f| f.get::<Array<'_>>(b"Fields"));
    if fields.is_some_and(|f| any_signed(&f, xref, false, 0, &mut HashSet::new())) {
        return EditRestrictions::HasApprovalSignature;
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

/// The dictionaries in `array` (references resolved through `xref`), each with its object id if
/// it's a reference to one, skipping whatever else it holds (`null`, references to nothing),
/// which would end hayro's own resolving iterator.
pub(crate) fn dicts<'a>(
    array: Array<'a>,
    xref: &'a XRef,
) -> impl Iterator<Item = (Option<ObjectIdentifier>, Dict<'a>)> {
    array.raw_iter().filter_map(move |item| match item {
        MaybeRef::Ref(r) => {
            let id = ObjectIdentifier::new(r.obj_number, r.gen_number);
            Some((Some(id), xref.get::<Dict<'a>>(id)?))
        }
        MaybeRef::NotRef(Object::Dict(d)) => Some((None, d)),
        MaybeRef::NotRef(_) => None,
    })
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

    #[test]
    fn a_certified_document_with_approval_signatures_too_reads_as_certified() {
        let r = of("/Perms << /DocMDP 7 0 R >> /AcroForm << /Fields [8 0 R] >>", &[SIG, "<< /FT /Sig /V 7 0 R >>"]);
        assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 2 });
    }
}
