//! FormCalc scripts (the subset, ADR 0008): parsed when the form opens, evaluated in Rust in the
//! calculation loop and on events, as JavaScript ones run.

use std::time::Duration;

use xfa::{DATA_NAMESPACE, Form, Packets, ReadError, Scripts};

/// The form of a template whose root subform `F` holds `body`, with data `data` (under
/// `xfa:data`).
fn read(body: &str, data: &str) -> Result<Form, ReadError> {
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="F" layout="tb">{body}</subform></template>"#
    );
    let datasets = format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data>{data}</xfa:data></xfa:datasets>"#);
    Form::read(&Packets { template: template.as_bytes(), datasets: Some(datasets.as_bytes()), ..Packets::default() })
}

/// [`read`]'s form with its scripts, opened.
fn inline(body: &str, data: &str) -> (Form, Scripts) {
    let mut form = read(body, data).unwrap_or_else(|e| panic!("{e:?}"));
    let mut scripts = Scripts::new(&form).time_limit(Duration::from_millis(300));
    scripts.open(&mut form);
    (form, scripts)
}

fn at(form: &Form, path: &str) -> xfa::NodeId {
    form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn value(form: &Form, path: &str) -> Option<String> {
    form.value(at(form, path))
}

/// A decimal field named `name`, with a FormCalc calculation `calc` if it's not empty.
fn decimal(name: &str, calc: &str) -> String {
    let calculate = match calc {
        "" => String::new(),
        c => format!(r#"<calculate><script contentType="application/x-formcalc">{c}</script></calculate>"#),
    };
    format!(r#"<field name="{name}"><ui><numericEdit/></ui><value><decimal/></value>{calculate}</field>"#)
}

#[test]
fn kilometers_times_the_allowance() {
    let body = format!(
        "{}{}{}",
        decimal("Cost", "$ = Kilometer * Pauschale"),
        decimal("Kilometer", ""),
        r#"<field name="Pauschale" presence="hidden" access="readOnly"><ui><numericEdit/></ui><value><decimal>0.3</decimal></value></field>"#
    );
    let (mut form, mut scripts) = inline(&body, "<F/>");
    assert_eq!(value(&form, "F.Cost").as_deref(), Some("0"), "an empty field counts as 0");
    let km = at(&form, "F.Kilometer");
    scripts.commit(&mut form, km, Some("12".into()));
    assert_eq!(value(&form, "F.Cost").as_deref(), Some("3.6"), "not 3.5999999999999996");
    assert_eq!(scripts.take_errors(), Vec::<String>::new());
}

#[test]
fn a_sum_of_qualified_references_with_some_fields_empty_and_one_hidden() {
    let terms: Vec<String> = (1..=7).map(|i| format!("F.Costs.C{i}")).collect();
    let fields: String = (1..=7).map(|i| decimal(&format!("C{i}"), "")).collect();
    let body = format!(
        r#"<subform name="Costs" layout="tb">{fields}</subform>{}"#,
        decimal("Total", &format!("$ = {}", terms.join(" + ")))
    )
    .replace(r#"<field name="C7">"#, r#"<field name="C7" presence="hidden">"#);
    let (mut form, mut scripts) =
        inline(&body, "<F><Costs><C1>10.5</C1><C3>2</C3><C7>0.25</C7></Costs><Total>99</Total></F>");
    assert_eq!(value(&form, "F.Total").as_deref(), Some("12.75"), "numbers added, the hidden one too");
    let c1 = at(&form, "F.Costs.C1");
    scripts.commit(&mut form, c1, None);
    assert_eq!(value(&form, "F.Total").as_deref(), Some("2.25"));
    for c in ["F.Costs.C3", "F.Costs.C7"] {
        let id = at(&form, c);
        scripts.commit(&mut form, id, None);
    }
    assert_eq!(value(&form, "F.Total"), None, "null when every operand is");
}

#[test]
fn the_subset_operators_strings_and_assignments() {
    let cases = [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("-A + 10", "8"),
        ("- -A", "2"),
        ("7 / 2", "3.5"),
        ("1.5e2 - .5", "149.5"),
        (r#""4" + A"#, "6"),
        (r#""x" * 3"#, "0"),
        ("\"say \"\"hi\"\"\"", "say \"hi\""),
        ("A = 5\nA * 2", "10"),
        ("$ = 1 ; a comment: $ = 2\n// another\n", "1"),
        ("; Designer ends lines with CR\r$ = 4 // and here\r$ = $ + 1", "5"),
        ("// a comment\n$ = 6", "6"),
        (r#"+"05""#, "5"),
        (r#"+"x""#, "0"),
        ("$.rawValue = A.rawValue * 3", "6"),
        ("$ = F.A.rawValue + xfa.form.F.A", "4"),
        ("B = A + 1 $ = B", "3"),
    ];
    for (code, expected) in cases {
        let code = code.replace("&", "&amp;").replace('<', "&lt;").replace('"', "&quot;").replace('\r', "&#xD;");
        let body = format!(
            r#"<field name="A"><ui><numericEdit/></ui><value><integer>2</integer></value></field>
              <field name="B"><ui><textEdit/></ui></field>
              <field name="Out"><ui><textEdit/></ui><calculate><script>{code}</script></calculate></field>"#
        );
        let (form, mut scripts) = inline(&body, "<F/>");
        assert_eq!(value(&form, "F.Out").as_deref(), Some(expected), "{code}");
        assert_eq!(scripts.take_errors(), Vec::<String>::new(), "{code}");
    }
}

#[test]
fn an_event_script_in_formcalc_runs_on_its_event() {
    let body = r#"<field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-formcalc">Out = "pressed"</script></event></field>"#;
    let (mut form, mut scripts) = inline(body, "<F/>");
    let go = at(&form, "F.Go");
    assert!(scripts.has_event(&form, go, "click"));
    scripts.press(&mut form, go);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("pressed"));
}

#[test]
fn a_reference_to_nothing_or_dividing_by_zero_is_logged_and_the_field_keeps_its_value() {
    for code in ["Missing * 2", "A / 0", "F = 1", "1e308 * 10"] {
        let body = format!(
            r#"<field name="A"><ui><numericEdit/></ui><value><integer>2</integer></value></field>
              <field name="Out"><ui><textEdit/></ui><calculate><script contentType="application/x-formcalc">{code}</script></calculate></field>"#
        );
        let (form, mut scripts) = inline(&body, "<F><Out>kept</Out></F>");
        assert_eq!(value(&form, "F.Out").as_deref(), Some("kept"), "{code}");
        let errors = scripts.take_errors();
        assert_eq!(errors.len(), 1, "{code}: {errors:?}");
        assert!(errors[0].starts_with("F.Out.#calculate.#script: "), "{errors:?}");
    }
    // What a script assigned before its error stays, as with JavaScript.
    let body = r#"<field name="A"><ui><textEdit/></ui></field>
      <field name="Out"><ui><textEdit/></ui><calculate><script>A = "set" Missing</script></calculate></field>"#;
    let (form, mut scripts) = inline(body, "<F/>");
    assert_eq!(value(&form, "F.A").as_deref(), Some("set"));
    // Logged on each calculation pass (the assignment changed the form, so there's another).
    let errors = scripts.take_errors();
    assert!(!errors.is_empty() && errors.iter().all(|e| e.ends_with("Missing names nothing")), "{errors:?}");
}

#[test]
fn a_formcalc_script_outside_the_subset_is_a_gap() {
    for code in [
        "Sum(A, B)",
        "if (A > 1) then 1 else 2 endif",
        "var x = 1",
        "A & B",
        "A == 1",
        "$ = A[*]",
        "$record.A",
        "$ = ",
        "(1 + 2",
        "\"open",
        "A.rawValue.length()",
        "Row[+1]",
        "1e309",
        "Row[-1]",
        "$.parent",
        "A.presence = \"hidden\"",
        "A.rawValue.B",
        "xfa.event.newText",
        "xfa.datasets.data.F.A",
    ] {
        let body = format!(
            r#"<field name="A"><calculate><script>{}</script></calculate></field>"#,
            code.replace('&', "&amp;").replace('>', "&gt;")
        );
        assert_eq!(read(&body, "").err(), Some(ReadError::Unsupported(vec!["FormCalc scripts".into()])), "{code}");
    }
    let objects = r#"<variables><script name="Lib" contentType="application/x-formcalc">1</script></variables>"#;
    assert_eq!(
        read(objects, "").err(),
        Some(ReadError::Unsupported(vec!["FormCalc scripts".into()])),
        "script objects"
    );
}
