//! Required and invalid fields (spec "Form view", story 6): a field with `nullTest="error"` and
//! no value is missing; a value its pictures (its `validate`'s, display or edit picture) don't
//! fit, or a date, time or number that isn't one, is invalid. Only fields the reader can
//! change count: shown, and not read-only.

use std::time::Duration;

use xfa::{DATA_NAMESPACE, Form, Packets, Problem, Scripts};

/// The form of a template whose root subform `F` holds `body`, with data `data` (under
/// `xfa:data`).
fn form(body: &str, data: &str) -> Form {
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" layout="tb">{body}</subform></template>"#
    );
    let datasets = format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data>{data}</xfa:data></xfa:datasets>"#);
    Form::read(&Packets { template: template.as_bytes(), datasets: Some(datasets.as_bytes()), ..Packets::default() })
        .unwrap()
}

/// The problems of `form`, by path.
fn problems(form: &Form) -> Vec<(String, Problem)> {
    form.problems().into_iter().map(|(id, p)| (path(form, id), p)).collect()
}

fn path(form: &Form, id: xfa::NodeId) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(n) = at {
        names.extend(form.node(n).name.clone());
        at = form.node(n).parent;
    }
    names.reverse();
    names.join(".")
}

const REQUIRED: &str = r#"<field name="A"><ui><textEdit/></ui><validate nullTest="error"/></field>"#;

#[test]
fn a_required_field_without_a_value_is_missing_and_with_one_is_not() {
    let empty = form(REQUIRED, "<F><A/></F>");
    assert_eq!(problems(&empty), [("F.A".to_string(), Problem::Missing)]);
    assert!(empty.is_required(empty.resolve("F.A").unwrap()));
    let filled = form(REQUIRED, "<F><A>Ada</A></F>");
    assert_eq!(problems(&filled), []);
}

#[test]
fn hidden_and_read_only_fields_are_left_out() {
    let hidden = format!(r#"<subform name="S" presence="hidden">{REQUIRED}</subform>"#);
    assert_eq!(problems(&form(&hidden, "<F><S><A/></S></F>")), []);
    let invisible = REQUIRED.replace(r#"name="A""#, r#"name="A" presence="invisible""#);
    assert_eq!(problems(&form(&invisible, "<F><A/></F>")), []);
    let read_only = format!(r#"<subform name="S" access="readOnly">{REQUIRED}</subform>"#);
    assert_eq!(problems(&form(&read_only, "<F><S><A/></S></F>")), []);
}

#[test]
fn a_required_radio_group_with_none_on_is_missing() {
    let group = r#"<exclGroup name="G"><validate nullTest="error"/>
        <field name="Y"><ui><checkButton shape="round"/></ui><items><text>y</text></items></field>
        <field name="N"><ui><checkButton shape="round"/></ui><items><text>n</text></items></field></exclGroup>"#;
    let mut f = form(group, "<F><G/></F>");
    assert_eq!(problems(&f), [("F.G".to_string(), Problem::Missing)]);
    f.check(f.resolve("F.G.N").unwrap(), true);
    assert_eq!(problems(&f), []);
}

/// The problems of one field `F.A` holding `field` (its `ui`, pictures, `value`) with value
/// `value`.
fn of_field(field: &str, value: &str) -> Vec<(String, Problem)> {
    problems(&form(&format!(r#"<field name="A">{field}</field>"#), &format!("<F><A>{value}</A></F>")))
}

fn invalid() -> Vec<(String, Problem)> {
    vec![("F.A".to_string(), Problem::Invalid)]
}

#[test]
fn a_value_its_validate_picture_does_not_fit_is_invalid() {
    let field =
        r#"<ui><dateTimeEdit/></ui><value><date/></value><validate><picture>date{DD.MM.YYYY}</picture></validate>"#;
    assert_eq!(of_field(field, "2026-02-01"), []);
    assert_eq!(of_field(field, "31.02.2026"), invalid(), "stored as typed: no such day");
    assert_eq!(of_field(field, "2026-02-31"), invalid(), "no such day, even as ISO");
    let either = r#"<ui><textEdit/></ui><validate><picture>text{999}|text{AAA}</picture></validate>"#;
    assert_eq!(of_field(either, "abc"), [], "the second alternative fits");
    assert_eq!(of_field(either, "ab1"), invalid(), "neither fits");
}

#[test]
fn a_value_its_display_or_edit_picture_does_not_fit_is_invalid() {
    let display =
        r#"<ui><dateTimeEdit/></ui><value><date/></value><format><picture>date{D. MMMM YYYY}</picture></format>"#;
    assert_eq!(of_field(display, "2026-12-04"), []);
    assert_eq!(of_field(display, "next week"), invalid());
    let digits = r#"<ui><numericEdit/></ui><value><integer/></value><format><picture>num{zz9}</picture></format>"#;
    assert_eq!(of_field(digits, "123"), []);
    assert_eq!(of_field(digits, "12345"), invalid(), "more digits than places");
    let pattern = r#"<ui><textEdit/></ui><format><picture>text{99-999}</picture></format>"#;
    assert_eq!(of_field(pattern, "12345"), []);
    assert_eq!(of_field(pattern, "12ab5"), invalid());
    let edit = r#"<ui><textEdit/><picture>text{999}</picture></ui>"#;
    assert_eq!(of_field(edit, "123"), []);
    assert_eq!(of_field(edit, "12x"), invalid());
}

#[test]
fn a_date_time_or_number_without_a_picture_must_be_one() {
    let date = r#"<ui><dateTimeEdit/></ui><value><date/></value>"#;
    assert_eq!(of_field(date, "2026-12-04"), []);
    assert_eq!(of_field(date, "soon"), invalid());
    let time = r#"<ui><dateTimeEdit/></ui><value><time/></value>"#;
    assert_eq!(of_field(time, "14:30"), []);
    assert_eq!(of_field(time, "14:30:15"), [], "as Reader may store it");
    assert_eq!(of_field(time, "25:00"), invalid());
    let number = r#"<ui><numericEdit/></ui>"#;
    assert_eq!(of_field(number, "-12.5"), []);
    assert_eq!(of_field(number, "12a"), invalid());
    let text = r#"<ui><textEdit/></ui>"#;
    assert_eq!(of_field(text, "anything"), []);
}

#[test]
fn a_list_value_is_not_checked_against_a_picture() {
    let list = r#"<ui><choiceList open="always"/></ui><items><text>One</text></items><validate><picture>num{9}</picture></validate>"#;
    assert_eq!(of_field(list, "One"), []);
}

/// The form of `body` and `data` (as [`form`]) with its scripts, opened.
fn with_scripts(body: &str, data: &str) -> (Form, Scripts) {
    let mut f = form(body, data);
    let mut scripts = Scripts::new(&f).time_limit(Duration::from_millis(300));
    scripts.open(&mut f);
    (f, scripts)
}

/// A button whose click writes what `xfa.form.execValidate()` gives into unbound field `Out`.
const VALIDATE_BUTTON: &str = r#"<field name="Out"><ui><textEdit/></ui><bind match="none"/></field>
    <field name="Go"><ui><button/></ui><bind match="none"/><event activity="click"><script contentType="application/x-javascript">Out.rawValue = String(xfa.form.execValidate());</script></event></field>"#;

#[test]
fn exec_validate_gives_whether_the_form_has_no_problems_and_asks_for_them_to_show() {
    let body = format!("{REQUIRED}{VALIDATE_BUTTON}");
    let (mut f, mut scripts) = with_scripts(&body, "<F><A/></F>");
    assert!(!scripts.take_validated(), "nothing asked yet");
    let (go, out, a) = (f.resolve("F.Go").unwrap(), f.resolve("F.Out").unwrap(), f.resolve("F.A").unwrap());
    scripts.press(&mut f, go);
    assert_eq!(f.value(out).as_deref(), Some("false"));
    assert!(scripts.take_validated());
    assert!(!scripts.take_validated(), "taken");
    scripts.commit(&mut f, a, Some("Ada".into()));
    scripts.press(&mut f, go);
    assert_eq!(f.value(out).as_deref(), Some("true"));
}

#[test]
fn exec_validate_when_the_form_opens_asks_for_the_problems_to_show() {
    let body = format!(
        r#"{REQUIRED}<event activity="docReady" ref="$host"><script contentType="application/x-javascript">xfa.form.execValidate();</script></event>"#
    );
    let (_, mut scripts) = with_scripts(&body, "<F><A/></F>");
    assert!(scripts.take_validated());
}

#[test]
fn a_required_field_the_reader_cant_fill_in_is_left_out() {
    for ui in ["<signature/>", "<imageEdit/>", "<button/>"] {
        let body = format!(r#"<field name="A"><ui>{ui}</ui><validate nullTest="error"/></field>"#);
        assert_eq!(problems(&form(&body, "<F><A/></F>")), [], "{ui}");
    }
}

#[test]
fn a_radio_buttons_own_null_test_is_its_groups_business() {
    let group = r#"<exclGroup name="G">
        <field name="Y"><ui><checkButton shape="round"/></ui><items><text>y</text></items><validate nullTest="error"/></field>
        <field name="N"><ui><checkButton shape="round"/></ui><items><text>n</text></items></field></exclGroup>"#;
    let mut f = form(group, "<F><G/></F>");
    let yes = f.resolve("F.G.Y").unwrap();
    assert!(!f.is_required(yes));
    assert_eq!(problems(&f), []);
    f.check(yes, true);
    assert_eq!(problems(&f), []);
}

#[test]
fn fields_on_page_areas_are_left_out_but_for_the_first_ones_header() {
    let pages = format!(
        r#"<pageSet>
        <pageArea name="First"><contentArea x="0mm" y="20mm" w="190mm" h="250mm"/>
          <field name="Top" x="0mm" y="5mm" w="50mm" h="8mm"><ui><textEdit/></ui><validate nullTest="error"/></field>
          <field name="Foot" x="0mm" y="280mm" w="50mm" h="8mm"><ui><textEdit/></ui><validate nullTest="error"/></field></pageArea>
        <pageArea name="Next"><contentArea x="0mm" y="20mm" w="190mm" h="250mm"/>
          <field name="Again" x="0mm" y="5mm" w="50mm" h="8mm"><ui><textEdit/></ui><validate nullTest="error"/></field></pageArea>
        </pageSet>{REQUIRED}"#
    );
    let f = form(&pages, "<F><A/><Top/><Foot/><Again/></F>");
    let found: Vec<String> = problems(&f).into_iter().map(|(p, _)| p).collect();
    assert_eq!(found, ["F.First.Top", "F.A"], "the header shows on top; the footer and later pages don't show");
}
