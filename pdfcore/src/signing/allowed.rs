//! Which signatures a document allows ([`MaySign`]): in an empty signature field it has, and in a
//! new one. Every rule that applies counts, each of which may allow both, empty fields only, or
//! neither: the document isn't damaged nor a dynamic form (shown in the form view, or not at
//! all), its certifying signature, its permissions if it's encrypted (see `encrypt.rs`), and its
//! usage rights. Worked out on its own rather than from `EditRestrictions`, which keeps only the
//! first restriction that applies, and where usage rights don't restrict anything.

use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, Name, Object};
use hayro::hayro_syntax::xref::XRef;

use crate::form_packets;
use crate::objects::{dicts, resolve};
use crate::restrictions::{certification_level, usage_rights};

/// Which signatures a document allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaySign {
    /// In an empty signature field it has, or why not.
    pub in_empty_field: Result<(), CantSign>,
    /// In a new signature field, or why not. Never allowed where empty fields aren't.
    pub in_new_field: Result<(), CantSign>,
}

impl MaySign {
    pub(crate) const ANYWHERE: MaySign = MaySign { in_empty_field: Ok(()), in_new_field: Ok(()) };

    pub(crate) fn nowhere(reason: CantSign) -> MaySign {
        MaySign { in_empty_field: Err(reason), in_new_field: Err(reason) }
    }

    pub(crate) fn in_empty_fields_only(reason: CantSign) -> MaySign {
        MaySign { in_empty_field: Ok(()), in_new_field: Err(reason) }
    }

    /// What both this and `other` allow; where neither does, for this one's reason.
    fn and(self, other: MaySign) -> MaySign {
        MaySign {
            in_empty_field: self.in_empty_field.and(other.in_empty_field),
            in_new_field: self.in_new_field.and(other.in_new_field),
        }
    }
}

/// Why a document doesn't allow a signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CantSign {
    /// It's damaged: an update can't be appended to it.
    Damaged,
    /// It's a dynamic form, whose pages aren't what's shown.
    DynamicForm,
    /// Its certifying signature doesn't allow it.
    Certified,
    /// It's encrypted in a way an update can't be written in.
    Encryption,
    /// It's encrypted, and its permissions don't allow it.
    Permissions,
    /// Its usage rights don't include it, so it would end them.
    UsageRights,
}

impl fmt::Display for CantSign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CantSign::Damaged => "This document is damaged and can't be signed",
            CantSign::DynamicForm => "Dynamic forms can't be signed yet",
            CantSign::Certified => "The certifying signature doesn't allow this signature",
            CantSign::Encryption => "Documents with this encryption can't be signed",
            CantSign::Permissions => "The document's permissions don't allow this signature",
            CantSign::UsageRights => "The document's usage rights don't allow this signature",
        })
    }
}

/// Which signatures the document with cross-reference data `xref` allows, if it's `damaged` or
/// not and its encryption allows `by_encryption`.
pub(crate) fn may_sign(damaged: bool, by_encryption: MaySign, xref: &XRef) -> MaySign {
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()).filter(|_| !damaged) else {
        return MaySign::nowhere(CantSign::Damaged);
    };
    if form_packets::is_dynamic(&catalog) {
        return MaySign::nowhere(CantSign::DynamicForm);
    }
    by_certification(&catalog, xref).and(by_encryption).and(by_usage_rights(&catalog, xref))
}

/// Which signatures the certifying signature allows, if there's one.
fn by_certification(catalog: &Dict<'_>, xref: &XRef) -> MaySign {
    match certification_level(catalog, xref) {
        None | Some(3) => MaySign::ANYWHERE,
        Some(2) => MaySign::in_empty_fields_only(CantSign::Certified),
        Some(_) => MaySign::nowhere(CantSign::Certified),
    }
}

/// Which signatures the usage rights allow, if there are any: they list the rights they add, so
/// what they don't name they don't allow (ISO 32000-1, 12.8.2.3).
fn by_usage_rights(catalog: &Dict<'_>, xref: &XRef) -> MaySign {
    let Some(sig) = usage_rights(catalog) else { return MaySign::ANYWHERE };
    let rights = sig
        .get::<Array<'_>>(b"Reference")
        .into_iter()
        .flat_map(|r| dicts(r, xref))
        .map(|(_, r)| r)
        .find(|r| r.get::<Name<'_>>(b"TransformMethod").is_some_and(|m| m.as_ref() == b"UR3"))
        .and_then(|r| r.get::<Dict<'_>>(b"TransformParams"));
    let granted = |kind: &[u8], right: &[u8]| {
        let listed = rights.as_ref().and_then(|r| r.get::<Array<'_>>(kind));
        listed.is_some_and(|l| {
            l.raw_iter().any(|r| matches!(resolve(r, xref), Some(Object::Name(n)) if n.as_ref() == right))
        })
    };
    if !granted(b"Signature", b"Modify") {
        MaySign::nowhere(CantSign::UsageRights)
    } else if !granted(b"Form", b"Add") {
        MaySign::in_empty_fields_only(CantSign::UsageRights)
    } else {
        MaySign::ANYWHERE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::tests::pdf_with;

    /// What a document with catalog entries `catalog` and objects 7, 8... `objects` allows, where
    /// its encryption allows `by_encryption`.
    fn with_encryption(by_encryption: MaySign, catalog: &str, objects: &[&str]) -> MaySign {
        may_sign(false, by_encryption, pdf_with(catalog, objects, &[] as &[&str], 0).pdf.xref())
    }

    fn of(catalog: &str, objects: &[&str]) -> MaySign {
        with_encryption(MaySign::ANYWHERE, catalog, objects)
    }

    fn certified(level: u8) -> String {
        format!("/DocMDP << /Type /Sig /Reference [<< /TransformParams << /P {level} >> >>] >>")
    }

    /// Usage rights with `rights`.
    fn usage_rights(rights: &str) -> String {
        format!("/UR3 << /Type /Sig /Reference [<< /TransformMethod /UR3 /TransformParams << {rights} >> >>] >>")
    }

    const FILL_IN: &str = "/Form [/FillIn /Add]";
    const SIGN: &str = "/Form [/FillIn] /Signature [/Modify]";
    const SIGN_IN_NEW: &str = "/Form [/FillIn /Add] /Signature [/Modify]";

    /// A signed field.
    const SIGNED: &str = "/AcroForm << /Fields [<< /FT /Sig /T (S) /V << /Type /Sig >> >>] >>";

    #[test]
    fn a_document_allows_any_signature_if_nothing_is_in_the_way() {
        assert_eq!(of("", &[]), MaySign::ANYWHERE);
        assert_eq!(of(SIGNED, &[]), MaySign::ANYWHERE, "an approval signature isn't");
    }

    #[test]
    fn a_certified_document_allows_what_its_level_does() {
        let level = |p| of(&format!("/Perms << {} >>", certified(p)), &[]);
        assert_eq!(level(1), MaySign::nowhere(CantSign::Certified));
        assert_eq!(level(2), MaySign::in_empty_fields_only(CantSign::Certified));
        assert_eq!(level(3), MaySign::ANYWHERE);
    }

    #[test]
    fn usage_rights_allow_only_what_they_name() {
        let rights = |r: &str| of(&format!("/Perms << {} >>", usage_rights(r)), &[]);
        assert_eq!(rights(FILL_IN), MaySign::nowhere(CantSign::UsageRights));
        assert_eq!(rights(SIGN), MaySign::in_empty_fields_only(CantSign::UsageRights));
        assert_eq!(rights(SIGN_IN_NEW), MaySign::ANYWHERE);
        assert_eq!(rights(""), MaySign::nowhere(CantSign::UsageRights));
        let by_reference = format!("/Perms << {} >>", usage_rights("/Form 7 0 R /Signature [null 8 0 R]"));
        assert_eq!(of(&by_reference, &["[/Add]", "/Modify"]), MaySign::ANYWHERE);
        assert_eq!(of("/Perms << /UR3 << /Type /Sig >> >>", &[]), MaySign::nowhere(CantSign::UsageRights));
    }

    #[test]
    fn usage_rights_count_on_a_signed_document_too() {
        let signed = |r| of(&format!("{SIGNED} /Perms << {} >>", usage_rights(r)), &[]);
        assert_eq!(signed(FILL_IN), MaySign::nowhere(CantSign::UsageRights));
        assert_eq!(signed(SIGN), MaySign::in_empty_fields_only(CantSign::UsageRights));
    }

    #[test]
    fn each_rule_counts_next_to_the_others() {
        let both = format!("/Perms << {} {} >>", certified(2), usage_rights(FILL_IN));
        assert_eq!(
            of(&both, &[]),
            MaySign { in_empty_field: Err(CantSign::UsageRights), in_new_field: Err(CantSign::Certified) }
        );
        let certified = |p| format!("/Perms << {} >>", certified(p));
        // Permissions with bits 9 and 4, without 6; then the owner's; then none.
        let only_empty = MaySign::in_empty_fields_only(CantSign::Permissions);
        assert_eq!(with_encryption(only_empty, &certified(3), &[]), only_empty);
        assert_eq!(
            with_encryption(MaySign::ANYWHERE, &certified(2), &[]),
            MaySign::in_empty_fields_only(CantSign::Certified)
        );
        assert_eq!(with_encryption(only_empty, &certified(1), &[]), MaySign::nowhere(CantSign::Certified));
        let nowhere = MaySign::nowhere(CantSign::Permissions);
        assert_eq!(with_encryption(nowhere, &certified(3), &[]), nowhere);
    }

    #[test]
    fn neither_a_dynamic_form_nor_a_damaged_document_allows_any() {
        assert_eq!(of("/NeedsRendering true", &[]), MaySign::nowhere(CantSign::DynamicForm));
        assert_eq!(of("/NeedsRendering false", &[]), MaySign::ANYWHERE);
        let doc = pdf_with("", &[], &[] as &[&str], 0);
        assert_eq!(may_sign(true, MaySign::ANYWHERE, doc.pdf.xref()), MaySign::nowhere(CantSign::Damaged));
        assert_eq!(doc.may_sign(), MaySign::ANYWHERE);
    }
}
