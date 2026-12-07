//! The subset of XFA the form view supports (ADR 0008): the union of what the target forms
//! use. It's checked over the template's elements, attributes and bindings, and FormCalc
//! scripts must parse into [`crate::formcalc`]'s subset; JavaScript ones aren't checked (they
//! fail at run time instead). What a template uses beyond it comes out
//! as short descriptions for the "not supported" message.

use crate::scripts::Language;
use crate::xml::{Xml, XmlId};

/// Elements the subset allows, with the attributes each may have besides `id` and `name`.
const ALLOWED: &[(&str, &[&str])] = &[
    // Containers.
    ("template", &[]),
    (
        "subform",
        &[
            "layout",
            "w",
            "h",
            "x",
            "y",
            "minH",
            "maxH",
            "minW",
            "maxW",
            "columnWidths",
            "presence",
            "locale",
            "restoreState",
            "anchorType",
            "hAlign",
            "relevant",
            "access",
        ],
    ),
    ("exclGroup", &["layout", "w", "h", "x", "y", "minH", "minW", "presence", "access", "relevant", "anchorType"]),
    ("pageSet", &["relation"]),
    ("pageArea", &[]),
    ("contentArea", &["x", "y", "w", "h"]),
    ("occur", &["min", "max", "initial"]),
    ("variables", &[]),
    // Fields and their controls.
    (
        "field",
        &[
            "w",
            "h",
            "x",
            "y",
            "minH",
            "maxH",
            "minW",
            "maxW",
            "presence",
            "access",
            "relevant",
            "rotate",
            "anchorType",
            "hAlign",
            "locale",
        ],
    ),
    ("ui", &[]),
    ("textEdit", &["hScrollPolicy", "vScrollPolicy", "multiLine"]),
    ("comb", &["numberOfCells"]),
    ("dateTimeEdit", &["hScrollPolicy", "picker"]),
    ("numericEdit", &["hScrollPolicy"]),
    ("choiceList", &["open", "commitOn"]),
    ("checkButton", &["mark", "size", "shape"]),
    ("button", &["highlight"]),
    ("caption", &["placement", "reserve", "presence"]),
    // Content.
    (
        "draw",
        &["w", "h", "x", "y", "minH", "maxH", "minW", "maxW", "presence", "relevant", "rotate", "anchorType", "locale"],
    ),
    ("value", &["override", "relevant"]),
    ("text", &["maxChars"]),
    ("date", &[]),
    ("time", &[]),
    ("dateTime", &[]),
    ("integer", &[]),
    ("decimal", &["fracDigits", "leadDigits"]),
    ("float", &[]),
    ("boolean", &[]),
    ("exData", &["contentType", "maxLength"]),
    ("image", &["contentType", "href", "aspect"]),
    ("line", &["hand", "slope"]),
    // Values and checks.
    ("items", &["save", "presence"]),
    ("format", &[]),
    ("picture", &[]),
    ("validate", &["nullTest", "formatTest", "scriptTest"]),
    ("calculate", &["override"]),
    ("bind", &["match", "ref"]),
    ("event", &["activity", "ref", "listen"]),
    ("script", &["contentType", "runAt"]),
];

/// Elements parsed and ignored, with all they hold: looks, layout hints that don't apply
/// without page breaks, descriptions, unused prototypes, and the placeholder controls (image
/// and signature fields).
/// Prototypes are only ever used through `use` or `usehref`, which are outside the subset, so a
/// `proto` here is one nothing uses.
const IGNORED: &[&str] = &[
    "margin",
    "font",
    "para",
    "border",
    "edge",
    "corner",
    "fill",
    "assist",
    "traversal",
    "desc",
    "keep",
    "overflow",
    "break",
    "medium",
    "proto",
    "imageEdit",
    "signature",
];

/// Page breaks, ignored like `break` since the form view has no pages, unless they add content
/// or run code at the break (see [`has_page_break_content`]).
const PAGE_BREAKS: &[&str] = &["breakBefore", "breakAfter"];

/// Does the page break `id` add content at the break (a `leader` or `trailer`, given as an
/// attribute naming a subform or as a child) or run a script there?
fn has_page_break_content(xml: &Xml, id: XmlId) -> bool {
    ["leader", "trailer"].iter().any(|a| xml.attr(id, a).is_some_and(|v| !v.trim().is_empty()))
        || xml.children(id).into_iter().any(|c| matches!(xml.name(c), "leader" | "trailer" | "script"))
}

/// Elements of the rich text in `exData`.
const RICH_TEXT: &[&str] = &["body", "p", "span", "br"];

/// What the subset lacks for elements known to be outside it.
const KNOWN_GAPS: &[(&str, &str)] = &[
    ("barcode", "barcode fields"),
    ("submit", "submitting the form"),
    ("connectionSet", "data connections"),
    ("connect", "data connections"),
    ("execute", "data connections"),
    ("passwordEdit", "password fields"),
    ("exObject", "embedded objects"),
    ("subformSet", "subform sets"),
    ("rectangle", "drawn shapes"),
    ("arc", "drawn shapes"),
    ("message", "custom validation messages"),
    ("setProperty", "properties set from data"),
    ("bindItems", "list items from data"),
    ("signData", "signing from scripts"),
];

/// What `template` uses beyond the subset, as short descriptions in the order first met
/// (empty if it stays inside).
pub(crate) fn gaps(template: &Xml) -> Vec<String> {
    let mut gaps = Gaps(Vec::new());
    let root = template.root();
    if template.name(root) != "template" {
        gaps.add("a template of another kind".into());
        return gaps.0;
    }
    check(template, root, &mut gaps);
    gaps.0
}

struct Gaps(Vec<String>);

impl Gaps {
    fn add(&mut self, gap: String) {
        if !self.0.contains(&gap) {
            self.0.push(gap);
        }
    }
}

fn check(xml: &Xml, id: XmlId, gaps: &mut Gaps) {
    let name = xml.name(id);
    if IGNORED.contains(&name) {
        return;
    }
    if PAGE_BREAKS.contains(&name) {
        if xml.attr(id, "use").is_some() || xml.attr(id, "usehref").is_some() {
            gaps.add("linked fragments".into());
        } else if has_page_break_content(xml, id) {
            gaps.add("page break content".into());
        }
        return;
    }
    let Some((_, allowed)) = ALLOWED.iter().find(|(n, _)| *n == name) else {
        gaps.add(match KNOWN_GAPS.iter().find(|(n, _)| *n == name) {
            Some((_, gap)) => gap.to_string(),
            None => format!("the {name} element"),
        });
        return;
    };
    for a in &xml.get(id).attributes {
        let attr = a.name.as_str();
        if attr == "use" || attr == "usehref" {
            gaps.add("linked fragments".into());
        } else if a.namespace.is_none() && attr != "id" && attr != "name" && !allowed.contains(&attr) {
            gaps.add(format!("the {attr} attribute of {name}"));
        }
    }
    if let Some(gap) = value_gap(xml, id, name) {
        gaps.add(gap);
    }
    if name == "exData" {
        for e in xml.descendants(id).into_iter().skip(1) {
            if !RICH_TEXT.contains(&xml.name(e)) {
                gaps.add(format!("{} in rich text", xml.name(e)));
            }
        }
        return;
    }
    for child in xml.children(id) {
        check(xml, child, gaps);
    }
}

/// What an allowed element's attribute values ask for beyond the subset.
fn value_gap(xml: &Xml, id: XmlId, name: &str) -> Option<String> {
    let attr = |a| xml.attr(id, a);
    match name {
        "subform" | "exclGroup" => match attr("layout") {
            None | Some("tb" | "lr-tb" | "table" | "row" | "position") => None,
            Some(l) if l.starts_with("rl-") => Some("right-to-left layout".into()),
            Some(l) => Some(format!("the {l} layout")),
        },
        "bind" => match attr("match") {
            None | Some("once" | "none" | "global") => None,
            Some("dataRef") if attr("ref").is_some_and(is_plain_ref) => None,
            Some(_) => Some("complex data bindings".into()),
        },
        "script" => match Language::of(xml, id) {
            Some(Language::JavaScript) => None,
            // FormCalc script objects would be function libraries, beyond the subset.
            Some(Language::FormCalc)
                if xml.parent(id).is_some_and(|p| xml.name(p) == "variables")
                    || crate::formcalc::parse(&xml.text(id)).is_err() =>
            {
                Some("FormCalc scripts".into())
            }
            Some(Language::FormCalc) => None,
            None => Some(format!("scripts of type {}", attr("contentType").unwrap_or_default())),
        },
        "choiceList" => (attr("open") == Some("multiSelect")).then(|| "lists with several choices".into()),
        "exData" => match attr("contentType") {
            None | Some("text/html" | "text/plain") => None,
            Some(t) => Some(format!("content of type {t}")),
        },
        "image" => match attr("contentType") {
            None | Some("image/gif" | "image/jpeg" | "image/jpg" | "image/png") => None,
            Some(t) => Some(format!("images of type {t}")),
        },
        _ => None,
    }
}

/// Is `r` a plain data reference, `$.Name` or `$.Name.Name…`, each name an XML name (letters,
/// digits, `_` and `-`, not starting with a digit or `-`)?
pub(crate) fn is_plain_ref(r: &str) -> bool {
    let name = |n: &str| {
        n.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    };
    r.strip_prefix("$.").is_some_and(|path| path.split('.').all(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gaps of a template holding `body` in its root subform.
    fn of(body: &str) -> Vec<String> {
        let xml = format!(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" layout="tb">{body}</subform></template>"#
        );
        gaps(&Xml::parse(xml.as_bytes()).unwrap())
    }

    #[test]
    fn what_the_target_forms_use_stays_inside() {
        let body = r#"<?templateDesigner expand 1?>
            <pageSet><pageArea name="P1"><contentArea w="190mm" h="270mm"/><medium stock="a4" short="210mm" long="297mm"/></pageArea></pageSet>
            <variables><script name="Lib" contentType="application/x-javascript">function f() {}</script></variables>
            <subform name="S" layout="lr-tb" w="190mm"><occur min="0" max="-1"/>
              <field name="A" w="40mm" minH="9mm"><ui><textEdit multiLine="1"><comb numberOfCells="5"/></textEdit></ui>
                <font typeface="Frutiger" size="9pt"/><margin topInset="1mm"/><para hAlign="right"/>
                <caption placement="bottom" reserve="4mm"><value><text>A</text></value></caption>
                <border><edge stroke="dashed"/><corner/><fill><color value="255,0,0"/></fill></border>
                <validate nullTest="error"/><assist><toolTip>Tip</toolTip></assist></field>
              <field name="D"><ui><dateTimeEdit/></ui><format><picture>date{D. MMMM YYYY}</picture></format><value><date/></value></field>
              <field name="L"><ui><choiceList/></ui><items save="1"><text>a</text></items><bind match="global"/>
                <event activity="change" name="event__change"><script contentType="application/x-javascript">x()</script></event></field>
              <field name="C"><ui><checkButton mark="cross"/></ui><items><integer>1</integer><integer>0</integer></items></field>
              <field name="B"><ui><button highlight="inverted"/></ui><bind match="none"/></field>
              <field name="N"><ui><numericEdit/></ui><value><integer/></value><calculate override="error"><script contentType="application/x-javascript">1</script></calculate></field>
              <field name="I"><ui><imageEdit/></ui></field><field name="Sig"><ui><signature type="PDF1.6"><manifest/></signature></ui></field>
              <exclGroup name="G" layout="lr-tb"><field name="Y"><ui><checkButton shape="round"/></ui></field></exclGroup>
            </subform>
            <subform name="R" layout="table" columnWidths="20mm -1"><subform layout="row"><draw name="T"><value><line/></value></draw></subform></subform>
            <subform w="23mm" h="7.5mm"><bind match="dataRef" ref="$.Formulardaten"/><keep intact="contentArea"/><overflow leader="x"/></subform>
            <draw name="Rich"><value><exData contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p style="x">a<span style="font-weight:bold">b</span><br/></p></body></exData></value></draw>
            <draw name="Logo"><value><image contentType="image/gif">R0lG</image></value><desc><text name="embeddedHref">x.gif</text></desc></draw>"#;
        assert_eq!(of(body), Vec::<String>::new());
    }

    #[test]
    fn known_elements_outside_are_named_once_each() {
        let body = r#"<field name="A"><ui><barcode type="pdf417"/></ui></field><field name="B"><ui><barcode/></ui></field>
            <field name="P"><ui><passwordEdit/></ui></field><field name="S"><event activity="click"><submit target="mailto:x"/></event></field>"#;
        assert_eq!(of(body), ["barcode fields", "password fields", "submitting the form"]);
    }

    #[test]
    fn unknown_elements_and_attributes_are_named() {
        assert_eq!(
            of(r#"<extras/><field name="A" colSpan="2"/>"#),
            ["the extras element", "the colSpan attribute of field"]
        );
    }

    #[test]
    fn unparsed_formcalc_complex_bindings_linked_fragments_and_right_to_left_layout_are_outside() {
        let body = r#"<field name="A"><calculate><script>Sum(1, 1)</script></calculate></field>
            <field name="B"><bind match="dataRef" ref="$.A[*].B"/></field>
            <field name="C" usehref="lib.xdp#som($template.C)"/>
            <subform name="R" layout="rl-tb"/>"#;
        assert_eq!(of(body), ["FormCalc scripts", "complex data bindings", "linked fragments", "right-to-left layout"]);
    }

    #[test]
    fn page_breaks_are_ignored() {
        let body = r##"<subform name="A"><breakBefore/><breakAfter/></subform>
            <subform name="B"><breakBefore targetType="pageArea" startNew="1"/><breakAfter targetType="contentArea" target="#C"/></subform>
            <subform name="D"><breakBefore leader="" trailer=" "/></subform>"##;
        assert_eq!(of(body), Vec::<String>::new());
    }

    #[test]
    fn page_breaks_with_content_or_scripts_are_outside() {
        for brk in [
            r##"<breakBefore targetType="pageArea" leader="#Header"/>"##,
            r##"<breakAfter trailer="#Footer"/>"##,
            r#"<breakBefore><leader/></breakBefore>"#,
            r#"<breakAfter><trailer/></breakAfter>"#,
            r#"<breakBefore><script contentType="application/x-javascript">x()</script></breakBefore>"#,
        ] {
            assert_eq!(of(&format!(r#"<subform name="A">{brk}</subform>"#)), ["page break content"], "{brk}");
        }
    }

    #[test]
    fn linked_page_breaks_are_outside() {
        for brk in [r##"<breakBefore use="#b"/>"##, r#"<breakAfter usehref="lib.xdp#som($template..b)"/>"#] {
            assert_eq!(of(&format!(r#"<subform name="A">{brk}</subform>"#)), ["linked fragments"], "{brk}");
        }
    }

    #[test]
    fn rich_text_allows_paragraphs_spans_and_breaks_only() {
        let body =
            r#"<draw><value><exData contentType="text/html"><body><p><table/></p></body></exData></value></draw>"#;
        assert_eq!(of(body), ["table in rich text"]);
    }

    #[test]
    fn plain_references_name_data_by_dotted_names() {
        assert!(is_plain_ref("$.Formulardaten") && is_plain_ref("$.A.B"));
        assert!(is_plain_ref("$.Straße_1-a"));
        for r in [
            "$",
            "$.",
            "$.A..B",
            "$.A[0]",
            "$.*",
            "$record.A",
            "A.B",
            "$..A",
            "$.P.@id",
            "$.A/B",
            "$.A!B",
            "$.A\tB",
            "$.1A",
        ] {
            assert!(!is_plain_ref(r), "{r}");
        }
    }
}
