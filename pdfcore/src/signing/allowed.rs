//! Which signatures a document allows ([`MaySign`]): in an empty signature field it has, and in a
//! new one. Every rule that applies counts, each of which may allow both, empty fields only, or
//! neither: the document isn't damaged nor a dynamic form (shown in the form view, or not at
//! all), its certifying signature, its permissions if it's encrypted (see `encrypt.rs`), its
//! usage rights, and where its form's fields come from. Worked out on its own rather than from
//! `EditRestrictions`, which keeps only the first restriction that applies, and where usage
//! rights don't restrict anything.

use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, Object};
use hayro::hayro_syntax::xref::XRef;

use crate::form_packets;
use crate::objects::resolve;
use crate::restrictions::{certification_level, transform_params, usage_rights};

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
    /// It's damaged: its cross-reference data can't be read, doesn't lead to its objects,
    /// leaves out ones it uses, or leaves no numbers for new ones, so an update can't build on it.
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
    /// Acrobat builds its fields from its XFA template and ignores one only the document has, so
    /// it wouldn't show a signature in a new one.
    FieldsFromTemplate,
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
            CantSign::FieldsFromTemplate => {
                "Acrobat wouldn't show a signature in this form outside its own signature fields"
            }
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
    by_certification(&catalog, xref)
        .and(by_encryption)
        .and(by_usage_rights(&catalog, xref))
        .and(by_form(&catalog, xref))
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
    let rights = transform_params(&sig, b"UR3", xref);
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

/// Which signatures the document's form allows, if it has one: where Acrobat builds its fields
/// from its template, one in a new field would be valid, but wouldn't show there.
fn by_form(catalog: &Dict<'_>, xref: &XRef) -> MaySign {
    if form_packets::fields_from_template(catalog, xref) {
        MaySign::in_empty_fields_only(CantSign::FieldsFromTemplate)
    } else {
        MaySign::ANYWHERE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form_packets::tests::stream;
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

    /// A config packet whose `acrobat7` element holds `acrobat7`.
    fn config(acrobat7: &str) -> String {
        format!(
            "<config xmlns=\"http://www.xfa.org/schema/xci/2.8/\"><present/><acrobat><acrobat7>{acrobat7}</acrobat7></acrobat></config>"
        )
    }

    const REQUIRED: &str = "<dynamicRender>required</dynamicRender>";
    /// `/XFA` as an array of packets, the config packet among them.
    const PACKETS: &str = "/AcroForm << /XFA [(preamble) 7 0 R (config) 8 0 R (template) 9 0 R (postamble) 10 0 R] >>";

    /// What a document whose config packet is `config` allows.
    fn with_config(config: &str) -> MaySign {
        let objects = ["<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\">", config, "<template/>", "</xdp:xdp>"];
        let objects = objects.map(stream);
        of(PACKETS, &objects.each_ref().map(String::as_str))
    }

    #[test]
    fn a_form_acrobat_builds_from_its_template_takes_signatures_only_in_its_empty_fields() {
        let only_empty = MaySign::in_empty_fields_only(CantSign::FieldsFromTemplate);
        assert_eq!(with_config(&config(REQUIRED)), only_empty);
        // As Designer writes it.
        let designer = "<dynamicRender\n>required</dynamicRender\n>";
        assert_eq!(with_config(&config(designer)), only_empty);
        assert_eq!(with_config(&config("<dynamicRender>\n  required\n</dynamicRender>")), only_empty);
        let commented = "<dynamicRender><!--  [0..n]  -->required</dynamicRender>";
        assert_eq!(with_config(&config(commented)), only_empty);
        let prefixed = "<c:config xmlns:c=\"http://www.xfa.org/schema/xci/2.8/\"><c:acrobat><c:acrobat7><c:dynamicRender>required</c:dynamicRender></c:acrobat7></c:acrobat></c:config>";
        assert_eq!(with_config(prefixed), only_empty);
    }

    #[test]
    fn a_form_acrobat_shows_as_its_pages_are_takes_signatures_anywhere() {
        assert_eq!(with_config(&config("<dynamicRender>forbidden</dynamicRender>")), MaySign::ANYWHERE);
        assert_eq!(with_config(&config("<dynamicRender/>")), MaySign::ANYWHERE);
        assert_eq!(with_config(&config("")), MaySign::ANYWHERE);
        let elsewhere = format!("<config><present>{REQUIRED}</present><acrobat>{REQUIRED}</acrobat></config>");
        assert_eq!(with_config(&elsewhere), MaySign::ANYWHERE);
        // Odd, but readable.
        let padded = format!("\r\n<?xml version=\"1.0\"?>{}\0", config(""));
        assert_eq!(with_config(&padded), MaySign::ANYWHERE);
        assert_eq!(with_config(&format!("\u{feff}\n<?xml version=\"1.0\"?>{}", config(""))), MaySign::ANYWHERE);
        assert_eq!(with_config("<!DOCTYPE config><xdp:config>a & b &nbsp;</xdp:config>"), MaySign::ANYWHERE);
        assert_eq!(with_config(&config(&format!("<!-- {REQUIRED} -->"))), MaySign::ANYWHERE);
    }

    #[test]
    fn a_document_without_a_config_packet_takes_signatures_anywhere() {
        let template = stream(&format!("<template><config>{REQUIRED}</config></template>"));
        for xfa in ["[(template) 7 0 R]", "[]", "null", "99 0 R"] {
            assert_eq!(of(&format!("/AcroForm << /XFA {xfa} >>"), &[&template]), MaySign::ANYWHERE, "{xfa}");
        }
        assert_eq!(of("/AcroForm << /Fields [] >>", &[]), MaySign::ANYWHERE);
    }

    #[test]
    fn a_form_stored_as_one_packet_is_read_the_same() {
        let only_empty = MaySign::in_empty_fields_only(CantSign::FieldsFromTemplate);
        let whole = |config: &str| {
            let xdp = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\">{config}<template/></xdp:xdp>"
            );
            of("/AcroForm << /XFA 7 0 R >>", &[&stream(&xdp)])
        };
        assert_eq!(whole(&config(REQUIRED)), only_empty);
        assert_eq!(whole(&config("<dynamicRender>forbidden</dynamicRender>")), MaySign::ANYWHERE);
        assert_eq!(whole(""), MaySign::ANYWHERE);
        // What the form's data calls the same isn't its config.
        assert_eq!(whole(&format!("<datasets><data>{}</data></datasets>", config(REQUIRED))), MaySign::ANYWHERE);
        assert_eq!(whole("<unclosed>"), only_empty);
    }

    #[test]
    fn the_config_packet_is_found_through_references() {
        let only_empty = MaySign::in_empty_fields_only(CantSign::FieldsFromTemplate);
        let config = stream(&config(REQUIRED));
        let objects = ["<< /XFA 8 0 R >>", "[9 0 R 10 0 R]", "(config)", &config];
        assert_eq!(of("/AcroForm 7 0 R", &objects), only_empty);
    }

    #[test]
    fn a_config_packet_that_cant_be_read_leaves_only_the_empty_fields() {
        let only_empty = MaySign::in_empty_fields_only(CantSign::FieldsFromTemplate);
        assert_eq!(with_config("<config><acrobat>"), only_empty);
        assert_eq!(with_config(""), only_empty);
        let config = config(REQUIRED);
        let unknown_filter =
            format!("<< /Length {} /Filter /NoSuchDecode >>\nstream\n{config}\nendstream", config.len());
        assert_eq!(of("/AcroForm << /XFA [(config) 7 0 R] >>", &[&unknown_filter]), only_empty);
        for xfa in ["[(config) 99 0 R]", "[(config)]", "[/config 7 0 R]"] {
            assert_eq!(of(&format!("/AcroForm << /XFA {xfa} >>"), &[&stream(&config)]), only_empty, "{xfa}");
        }
        // Another packet that can't be read doesn't matter.
        let forbidden = stream("<config/>");
        assert_eq!(of("/AcroForm << /XFA [(template) 99 0 R (config) 7 0 R] >>", &[&forbidden]), MaySign::ANYWHERE);
    }

    /// Nested namespaces and many attributes, which take an XML tree far too long to build.
    #[test]
    fn a_config_packet_made_to_take_long_is_read_at_once() {
        let nested: String = (0..50_000).map(|i| format!("<a xmlns:n{i}=\"x\">")).collect();
        let attributes: String = (0..50_000).map(|i| format!(" a{i}=\"\"")).collect();
        let hostile = format!("<config>{nested}{}<b{attributes}/></config>", "</a>".repeat(50_000));
        let start = std::time::Instant::now();
        assert_eq!(with_config(&hostile), MaySign::ANYWHERE);
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }

    #[test]
    fn building_the_fields_from_the_template_counts_next_to_the_other_rules() {
        let config = stream(&config(REQUIRED));
        let with = |perms: &str, by_encryption| {
            with_encryption(by_encryption, &format!("/AcroForm << /XFA [(config) 7 0 R] >>{perms}"), &[&config])
        };
        let template = CantSign::FieldsFromTemplate;
        let perms = |entries: String| format!(" /Perms << {entries} >>");
        assert_eq!(with(&perms(certified(1)), MaySign::ANYWHERE), MaySign::nowhere(CantSign::Certified));
        assert_eq!(with(&perms(certified(3)), MaySign::ANYWHERE), MaySign::in_empty_fields_only(template));
        assert_eq!(with(&perms(usage_rights(SIGN_IN_NEW)), MaySign::ANYWHERE), MaySign::in_empty_fields_only(template));
        assert_eq!(with("", MaySign::nowhere(CantSign::Permissions)), MaySign::nowhere(CantSign::Permissions));
        assert_eq!(with(" /NeedsRendering true", MaySign::ANYWHERE), MaySign::nowhere(CantSign::DynamicForm));
    }
}
