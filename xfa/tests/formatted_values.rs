//! What fields show: their values through their display pictures (`<format><picture>`), with
//! the month and day names of the form's locale (the `localeSet` packet).

use xfa::{DATA_NAMESPACE, Form, Packets};

/// German month and day names and number and currency symbols, as Designer writes them into the `localeSet` packet.
const DE: &str = r#"<localeSet xmlns="http://www.xfa.org/schema/xfa-locale-set/2.7/"><locale name="de_DE" desc="German (Germany)"><calendarSymbols name="gregorian"><monthNames><month>Januar</month><month>Februar</month><month>März</month><month>April</month><month>Mai</month><month>Juni</month><month>Juli</month><month>August</month><month>September</month><month>Oktober</month><month>November</month><month>Dezember</month></monthNames><monthNames abbr="1"><month>Jan</month><month>Feb</month><month>Mrz</month><month>Apr</month><month>Mai</month><month>Jun</month><month>Jul</month><month>Aug</month><month>Sep</month><month>Okt</month><month>Nov</month><month>Dez</month></monthNames><dayNames><day>Sonntag</day><day>Montag</day><day>Dienstag</day><day>Mittwoch</day><day>Donnerstag</day><day>Freitag</day><day>Samstag</day></dayNames><dayNames abbr="1"><day>So</day><day>Mo</day><day>Di</day><day>Mi</day><day>Do</day><day>Fr</day><day>Sa</day></dayNames></calendarSymbols><numberSymbols><numberSymbol name="decimal">,</numberSymbol><numberSymbol name="grouping">.</numberSymbol></numberSymbols><currencySymbols><currencySymbol name="symbol">€</currencySymbol><currencySymbol name="isoname">EUR</currencySymbol><currencySymbol name="decimal">,</currencySymbol></currencySymbols></locale></localeSet>"#;

/// What field `F.X` shows: a field with `ui` control `ui`, value element `value` (`date`,
/// `text`…), display picture `picture` and data value `data`, in a form whose locale set is
/// `locales`.
fn shown(ui: &str, value: &str, picture: Option<&str>, data: &str, locales: Option<&str>) -> Option<String> {
    let format = picture.map_or(String::new(), |p| format!("<format><picture>{p}</picture></format>"));
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" locale="de_DE"><field name="X"><ui><{ui}/></ui>{format}<value><{value}/></value></field></subform></template>"#
    );
    let datasets = format!(
        r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data><F><X>{data}</X></F></xfa:data></xfa:datasets>"#
    );
    let form = Form::read(&Packets {
        template: template.as_bytes(),
        datasets: Some(datasets.as_bytes()),
        form: None,
        locale_set: locales.map(str::as_bytes),
    })
    .unwrap();
    form.formatted_value(form.resolve("F.X").unwrap())
}

fn date(picture: &str, data: &str) -> Option<String> {
    shown("dateTimeEdit", "date", Some(picture), data, Some(DE))
}

#[test]
fn a_date_shows_through_its_picture_with_the_locales_month_names() {
    assert_eq!(date("date{D. MMMM YYYY}", "2026-12-04").as_deref(), Some("4. Dezember 2026"));
    assert_eq!(date("date{DD.MM.YYYY}", "2026-03-04").as_deref(), Some("04.03.2026"));
}

#[test]
fn a_time_shows_through_its_picture() {
    let time = |p: &str, data: &str| shown("dateTimeEdit", "time", Some(p), data, Some(DE));
    assert_eq!(time("time{HH:MM}", "14:30").as_deref(), Some("14:30"));
    assert_eq!(time("time{HH:MM}", "09:05:00").as_deref(), Some("09:05"));
    assert_eq!(time("time{h:MM A}", "14:30").as_deref(), Some("2:30 PM"));
}

#[test]
fn a_number_pattern_shows_its_literals_between_the_digits() {
    let num = |p: &str, data: &str| shown("textEdit", "text", Some(p), data, Some(DE));
    assert_eq!(num("num{99-99999-9999-99999}", "1234567890123456").as_deref(), Some("12-34567-8901-23456"));
    assert_eq!(num("num{zzz9}", "42").as_deref(), Some("42"), "z: nothing for a leading zero");
    assert_eq!(num("num{ZZZ9}", "42").as_deref(), Some("  42"), "Z: a space");
    assert_eq!(num("num{z,zz9}", "42").as_deref(), Some("42"), "no grouping before the first digit");
    assert_eq!(num("num{9.zz}", "1.5").as_deref(), Some("1,5"), "nor for a trailing zero");
    assert_eq!(num("num{z,zz9.99}", "1234.5").as_deref(), Some("1.234,50"), "the locale's symbols");
    assert_eq!(num("num{99}", "12345").as_deref(), Some("12345"), "too many digits: as stored");
}

#[test]
fn a_text_pattern_places_the_values_characters() {
    let text = |p: &str, data: &str| shown("textEdit", "text", Some(p), data, None);
    assert_eq!(text("text{999-AA}", "123xy").as_deref(), Some("123-xy"));
    assert_eq!(text("text{'Nr. 'XXX}", "a1b").as_deref(), Some("Nr. a1b"));
    assert_eq!(text("text{999}", "12a").as_deref(), Some("12a"), "a letter for a digit: as stored");
}

#[test]
fn a_picture_without_a_category_takes_the_values() {
    assert_eq!(date("DD.MM.YY", "2026-12-04").as_deref(), Some("04.12.26"));
}

#[test]
fn the_first_of_several_pictures_formats() {
    assert_eq!(date("date{DD-MM-YY}|date{DD/MM/YY}", "2026-12-04").as_deref(), Some("04-12-26"));
}

#[test]
fn without_a_locale_set_months_are_english() {
    let shown = shown("dateTimeEdit", "date", Some("date{MMMM D, YYYY}"), "2026-12-04", None);
    assert_eq!(shown.as_deref(), Some("December 4, 2026"));
}

#[test]
fn a_value_the_picture_doesnt_fit_or_without_a_picture_shows_as_stored() {
    assert_eq!(date("date{D. MMMM YYYY}", "soon").as_deref(), Some("soon"));
    assert_eq!(shown("dateTimeEdit", "date", None, "2026-12-04", Some(DE)).as_deref(), Some("2026-12-04"));
    assert_eq!(date("date{D. MMMM YYYY}", ""), None, "null shows nothing");
}

#[test]
fn trailing_zeros_quoted_literals_and_whitespace_around_a_picture() {
    let num = |p: &str, data: &str| shown("textEdit", "text", Some(p), data, Some(DE));
    assert_eq!(num("num{9.zz}", "1.50").as_deref(), Some("1,5"), "a stored trailing zero is one too");
    assert_eq!(num("num{9.zz}", "1").as_deref(), Some("1"), "no radix without fraction digits");
    assert_eq!(num("num{'Nr. 'z,zz9}", "42").as_deref(), Some("Nr. 42"));
    assert_eq!(num("num{'ID1 'z,zz9}", "42").as_deref(), Some("ID1 42"));
    assert_eq!(date("\n date{DD.MM.YYYY}\n", "2026-12-04").as_deref(), Some("04.12.2026"));
    assert_eq!(date("date{EEEE}", "2000000000-01-01").as_deref(), Some("2000000000-01-01"), "no such year");
}

#[test]
fn a_currency_sign_is_the_locales_symbol_where_the_picture_puts_it() {
    let num = |p: &str, data: &str, locales| shown("textEdit", "text", Some(p), data, locales);
    assert_eq!(num("num{z,zzz,zz9.99 $}", "0", Some(DE)).as_deref(), Some("0,00 €"));
    assert_eq!(num("num{z,zzz,zz9.99 $}", "1234.5", None).as_deref(), Some("1,234.50 $"), "built in: US dollars");
    assert_eq!(num("num{$z,zz9.99}", "1234.5", Some(DE)).as_deref(), Some("€1.234,50"), "before the digits");
    assert_eq!(num("num{$ z,zzz,zz9.99}", "0", Some(DE)).as_deref(), Some("€ 0,00"), "a space isn't Z padding");
    assert_eq!(num("num{$$ z,zz9.99}", "12.5", Some(DE)).as_deref(), Some("EUR 12,50"));
    assert_eq!(num("num{s$z,zz9.99}", "12.5", Some(DE)).as_deref(), Some(" €12,50"), "nor a plus sign's space");
    assert_eq!(num("num{z,zz9.99 $$}", "12.5", Some(DE)).as_deref(), Some("12,50 EUR"), "$$: the ISO name");
    assert_eq!(num("num{z,zz9.99 $$}", "12.5", None).as_deref(), Some("12.50 USD"));
    assert_eq!(num("num{z,zz9.99' $'}", "12.5", Some(DE)).as_deref(), Some("12,50 $"), "a quoted $ is a dollar");
}
