//! What fields store for what the reader types: read back through their pictures (the edit
//! picture, `<ui><picture>`, then the display picture, `<format><picture>`), the inverse of
//! what they show. Dates are stored `YYYY-MM-DD`, times `HH:MM`, numbers and patterns as plain
//! digits; typing that fits no picture is stored as typed. And what a field takes as it's typed:
//! a number field what numbers are written with and its pictures' literals as they show.

use xfa::{DATA_NAMESPACE, Form, Packets};

/// German month names and number and currency symbols, as Designer writes them into the `localeSet` packet.
const DE: &str = r#"<localeSet xmlns="http://www.xfa.org/schema/xfa-locale-set/2.7/"><locale name="de_DE"><calendarSymbols name="gregorian"><monthNames><month>Januar</month><month>Februar</month><month>März</month><month>April</month><month>Mai</month><month>Juni</month><month>Juli</month><month>August</month><month>September</month><month>Oktober</month><month>November</month><month>Dezember</month></monthNames><monthNames abbr="1"><month>Jan</month><month>Feb</month><month>Mrz</month><month>Apr</month><month>Mai</month><month>Jun</month><month>Jul</month><month>Aug</month><month>Sep</month><month>Okt</month><month>Nov</month><month>Dez</month></monthNames></calendarSymbols><numberSymbols><numberSymbol name="decimal">,</numberSymbol><numberSymbol name="grouping">.</numberSymbol></numberSymbols><currencySymbols><currencySymbol name="symbol">€</currencySymbol><currencySymbol name="isoname">EUR</currencySymbol><currencySymbol name="decimal">,</currencySymbol></currencySymbols></locale></localeSet>"#;

/// The form of one field `F.X` with `ui` control `ui` (its content: `<dateTimeEdit/>`, maybe
/// an edit picture), value element `value` (none if empty) and display picture `picture`, in
/// German.
fn form(ui: &str, value: &str, picture: Option<&str>) -> Form {
    let format = picture.map_or(String::new(), |p| format!("<format><picture>{p}</picture></format>"));
    let value = if value.is_empty() { String::new() } else { format!("<value><{value}/></value>") };
    form_of(&format!("<ui>{ui}</ui>{format}{value}"))
}

/// The form of one field `F.X` holding `field` (its `ui`, `items`…), in German.
fn form_of(field: &str) -> Form {
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" locale="de_DE"><field name="X">{field}</field></subform></template>"#
    );
    let datasets =
        format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data><F><X/></F></xfa:data></xfa:datasets>"#);
    Form::read(&Packets {
        template: template.as_bytes(),
        datasets: Some(datasets.as_bytes()),
        form: None,
        locale_set: Some(DE.as_bytes()),
    })
    .unwrap()
}

/// What `F.X` stores for `typed`.
fn stored(ui: &str, value: &str, picture: Option<&str>, typed: &str) -> Option<String> {
    let mut form = form(ui, value, picture);
    let x = form.resolve("F.X").unwrap();
    form.commit_text(x, typed);
    form.value(x)
}

fn date(picture: &str, typed: &str) -> Option<String> {
    stored("<dateTimeEdit/>", "date", Some(picture), typed)
}

#[test]
fn a_date_typed_in_its_pictures_format_is_stored_as_iso() {
    assert_eq!(date("date{D. MMMM YYYY}", "4. Dezember 2026").as_deref(), Some("2026-12-04"));
    assert_eq!(date("date{DD.MM.YYYY}", "01.02.2026").as_deref(), Some("2026-02-01"));
    assert_eq!(date("date{DD.MM.YYYY}", "1.2.2026").as_deref(), Some("2026-02-01"), "digits without padding");
    assert_eq!(date("date{D. MMM YY}", "4. Mrz 26").as_deref(), Some("2026-03-04"));
}

#[test]
fn a_date_that_fits_no_picture_is_stored_as_typed_unless_it_is_iso() {
    assert_eq!(date("date{DD.MM.YYYY}", "2026-12-04").as_deref(), Some("2026-12-04"));
    assert_eq!(date("date{DD.MM.YYYY}", " next week ").as_deref(), Some("next week"));
    assert_eq!(date("date{DD.MM.YYYY}", "31.02.2026").as_deref(), Some("31.02.2026"), "no such day");
    assert_eq!(date("date{DD.MM.YYYY}", "  "), None, "nothing typed is null");
}

#[test]
fn an_edit_picture_reads_before_the_display_picture() {
    let ui = "<picture>date{DD.MM.YYYY}</picture><dateTimeEdit/>";
    let both = |typed| stored(ui, "date", Some("date{D. MMMM YYYY}"), typed);
    assert_eq!(both("04.12.2026").as_deref(), Some("2026-12-04"));
    assert_eq!(both("4. Dezember 2026").as_deref(), Some("2026-12-04"), "the display picture too");
}

#[test]
fn a_time_is_stored_in_hours_and_minutes() {
    let time = |picture, typed| stored("<dateTimeEdit/>", "time", Some(picture), typed);
    assert_eq!(time("time{HH:MM}", "14:30").as_deref(), Some("14:30"));
    assert_eq!(time("time{H:MM}", "9:05").as_deref(), Some("09:05"));
    assert_eq!(time("time{h:MM A}", "2:30 PM").as_deref(), Some("14:30"));
    assert_eq!(time("time{HH:MM:SS}", "14:30:15").as_deref(), Some("14:30:15"));
    assert_eq!(time("time{HH:MM}", "25:00").as_deref(), Some("25:00"), "no such hour: as typed");
    assert_eq!(stored("<dateTimeEdit/>", "time", None, "8:15").as_deref(), Some("08:15"), "without a picture");
}

#[test]
fn a_number_is_stored_as_its_digits_with_a_point() {
    let num = |picture, typed| stored("<numericEdit/>", "decimal", picture, typed);
    assert_eq!(num(Some("num{z,zz9.99}"), "1.234,50").as_deref(), Some("1234.50"));
    assert_eq!(num(Some("num{99-99999}"), "12-34567").as_deref(), Some("1234567"), "its literals go");
    assert_eq!(num(Some("num{99-99999}"), "1234567").as_deref(), Some("1234567"));
    assert_eq!(num(Some("num{99-99999}"), "123456789").as_deref(), Some("123456789"), "too many digits: as typed");
    assert_eq!(num(None, "3,5").as_deref(), Some("3.5"), "the locale's decimal without a picture");
    assert_eq!(num(None, "-12").as_deref(), Some("-12"));
}

#[test]
fn a_text_pattern_is_stored_without_its_literals() {
    let text = |typed| stored("<textEdit/>", "text", Some("text{99-99999-9999}"), typed);
    assert_eq!(text("12-34567-8901").as_deref(), Some("12345678901"));
    assert_eq!(text("12345678901").as_deref(), Some("12345678901"), "only its characters");
    assert_eq!(text("12-345").as_deref(), Some("12-345"), "too few: as typed");
    assert_eq!(stored("<textEdit/>", "text", None, " plain ").as_deref(), Some("plain"));
}

#[test]
fn a_numbers_quoted_literals_go_whole_and_leave_its_digits() {
    let num = |picture, typed| stored("<numericEdit/>", "decimal", Some(picture), typed);
    assert_eq!(num("num{'Nr 1 '9999}", "Nr 1 1215").as_deref(), Some("1215"));
    assert_eq!(num("num{'.'9999}", ".12").as_deref(), Some("12"));
    assert_eq!(num("num{zzz9.99}", "12,").as_deref(), Some("12"), "no point without a fraction");
}

#[test]
fn twelve_in_a_twelve_hour_picture_without_a_meridiem_is_noon() {
    let time = |picture, typed| stored("<dateTimeEdit/>", "time", Some(picture), typed);
    assert_eq!(time("time{h:MM}", "12:30").as_deref(), Some("12:30"));
    assert_eq!(time("time{h:MM A}", "12:30 AM").as_deref(), Some("00:30"));
}

#[test]
fn a_field_without_a_value_element_reads_as_its_control_says() {
    assert_eq!(stored("<numericEdit/>", "", None, "3,5").as_deref(), Some("3.5"));
    assert_eq!(stored("<dateTimeEdit/>", "", Some("date{DD.MM.YYYY}"), "04.12.2026").as_deref(), Some("2026-12-04"));
}

#[test]
fn a_number_keeps_its_sign_beside_literals() {
    let num = |picture, typed| stored("<numericEdit/>", "decimal", Some(picture), typed);
    assert_eq!(num("num{'EUR 'z,zz9.99}", "EUR -12,50").as_deref(), Some("-12.50"));
    assert_eq!(num("num{99-99999}", "-12-34567").as_deref(), Some("-1234567"));
}

#[test]
fn a_dropdowns_item_matches_with_its_spaces() {
    let mut form = form_of(
        "<ui><choiceList/></ui><items><text>Anderer Ort </text><text>Zuhause</text></items><items save=\"1\"><text>3</text><text>1</text></items>",
    );
    let x = form.resolve("F.X").unwrap();
    form.commit_text(x, "Anderer Ort ");
    assert_eq!(form.value(x).as_deref(), Some("3"));
    form.commit_text(x, "Zuhause");
    assert_eq!(form.value(x).as_deref(), Some("1"));
}

#[test]
fn a_number_is_read_with_or_without_the_locales_currency_symbol() {
    let num = |picture, typed| stored("<numericEdit/>", "decimal", Some(picture), typed);
    assert_eq!(num("num{z,zzz,zz9.99 $}", "12,50 €").as_deref(), Some("12.50"));
    assert_eq!(num("num{$z,zz9.99}", "€12,50").as_deref(), Some("12.50"));
    assert_eq!(num("num{z,zz9.99 $$}", "12,50 EUR").as_deref(), Some("12.50"));
}

/// What `F.X`, holding `field`, keeps of `typed` as it's typed (see [`Form::limit_typed`]).
fn kept(field: &str, typed: &str) -> String {
    let form = form_of(field);
    let x = form.resolve("F.X").unwrap();
    let kept = form.limit_typed(x, typed);
    for &(at, c) in &kept {
        assert_eq!(typed[at..].chars().next(), Some(c), "each with its byte offset in {typed:?}");
    }
    kept.into_iter().map(|(_, c)| c).collect()
}

#[test]
fn a_currency_field_takes_the_locales_symbol_and_not_its_pictures_syntax() {
    let currency =
        "<ui><numericEdit/></ui><format><picture>num{$ z,zz9.99}</picture></format><value><decimal/></value>";
    assert_eq!(kept(currency, "€ 1.234,56"), "€ 1.234,56", "the symbol `$` shows in de_DE, digits and separators");
    assert_eq!(kept(currency, "-12,5"), "-12,5");
    assert_eq!(kept(currency, "num{z}$ 3"), " 3", "the picture's syntax isn't what's typed");
    let iso = "<ui><numericEdit/></ui><format><picture>num{z,zz9.99 $$}</picture></format><value><decimal/></value>";
    assert_eq!(kept(iso, "12,50 EUR"), "12,50 EUR", "`$$` is the ISO name");
    assert_eq!(kept(iso, "12,50 CHF"), "12,50 ", "not another's");
    let quoted = "<ui><numericEdit/></ui><format><picture>num{'Fr. 'z9}</picture></format><value><decimal/></value>";
    assert_eq!(kept(quoted, "Fr. 12x"), "Fr. 12", "a quoted literal's characters");
    assert_eq!(kept("<ui><numericEdit/></ui><value><decimal/></value>", "3,5 kg"), "3,5 ", "only a number");
}

#[test]
fn a_text_field_takes_what_its_comb_or_max_chars_allows() {
    let comb = r#"<ui><textEdit><comb numberOfCells="3"/></textEdit></ui><value><text maxChars="5"/></value>"#;
    assert_eq!(kept(comb, "abcdef"), "abc", "a comb's cells");
    let max = r#"<ui><textEdit/></ui><value><text maxChars="4"/></value>"#;
    assert_eq!(kept(max, "num{z}€"), "num{", "any character, at most maxChars");
    let pictured =
        r#"<ui><textEdit/></ui><format><picture>text{99-99}</picture></format><value><text maxChars="4"/></value>"#;
    assert_eq!(kept(pictured, "12-34"), "12-34", "a display picture's literals don't count");
}

#[test]
fn a_number_field_takes_the_literals_of_its_edit_picture_and_every_alternative() {
    let edit = "<ui><picture>num{z9' Stk.'}</picture><numericEdit/></ui><value><decimal/></value>";
    assert_eq!(kept(edit, "12 Stk.x"), "12 Stk.", "the edit picture's literal");
    let either =
        "<ui><numericEdit/></ui><format><picture>num{z9' kg'}|num{z9' t'}</picture></format><value><decimal/></value>";
    assert_eq!(kept(either, "3 kg 4 tx"), "3 kg 4 t", "both alternatives' literals");
}

#[test]
fn a_number_field_with_a_text_pattern_takes_what_its_places_do() {
    let pattern = "<ui><numericEdit/></ui><format><picture>text{AA-99}</picture></format><value><text/></value>";
    assert_eq!(kept(pattern, "AB-12"), "AB-12", "a letter for `A`, as format and parse take it");
    assert_eq!(kept(pattern, "A€B"), "AB", "nothing a place or literal takes");
}

#[test]
fn an_edit_pictures_literals_dont_count_against_max_chars() {
    let edit = r#"<ui><picture>text{99-99}</picture><textEdit/></ui><value><text maxChars="4"/></value>"#;
    assert_eq!(kept(edit, "12-34"), "12-34");
}
