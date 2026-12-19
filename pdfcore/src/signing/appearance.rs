//! What a visible signature looks like on its page: text saying who signed, when and why, in
//! Helvetica (not embedded: every viewer has one like it). It's as large as [`MAX_SIZE`] or as
//! fits its box, words wrapped, and upright as the page is seen, which `/Rotate` may turn.

use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::page::Rotation;
use hayro::kurbo::Rect;

use super::document::SigningDetails;
use crate::appearance::{fmt, rect_value};
use crate::pdf_date::offset_parts;
use crate::text_string::one_line;
use crate::writer::{Dict, Obj, Update, Value, alloc, write_value};

/// The largest font size, in points: it's smaller where the text wouldn't fit its box.
const MAX_SIZE: f64 = 10.0;
/// The font size words aren't broken above: where one doesn't fit its line, all get smaller first.
const MIN_WHOLE_WORDS_SIZE: f64 = 5.0;
/// The smallest font size tried: what doesn't fit its box then is cut off.
const MIN_SIZE: f64 = 0.5;
/// How tall a line is, and how far its baseline is below its top, as shares of the font size.
const LINE_HEIGHT: f64 = 1.15;
const BASELINE: f64 = 0.9;

/// The lines a signature by `signer` with `details` shows, before any wrapping.
pub(super) fn text(signer: Option<&str>, details: &SigningDetails) -> Vec<String> {
    let clock = details.time.clock();
    let (sign, zone_hours, zone_minutes) = offset_parts(details.time.utc_offset_minutes);
    let date = format!(
        "Date: {:04}-{:02}-{:02} {:02}:{:02} {sign}{zone_hours:02}:{zone_minutes:02}",
        clock.year, clock.month, clock.day, clock.hour, clock.minute
    );
    let shown = |text: Option<&str>| text.map(one_line).filter(|t| !t.is_empty());
    let signed = shown(signer).map_or("Digitally signed".to_string(), |name| format!("Digitally signed by {name}"));
    let reason = shown(details.reason.as_deref());
    [signed, date].into_iter().chain(reason.map(|r| format!("Reason: {r}"))).collect()
}

/// Writes into `update` the appearance showing `text` in the widget whose `/Rect` is `rect`, on a
/// page turned by `rotation`; its objects are numbered from `next`. The form.
pub(super) fn write(
    text: &[String],
    rect: Rect,
    rotation: Rotation,
    next: &mut u32,
    update: &mut Update,
) -> ObjectIdentifier {
    let (w, h) = (rect.width(), rect.height());
    // The box as it's seen, from 0 0, and what turns it into the one on the page.
    let (width, height, matrix) = match rotation {
        Rotation::None => (w, h, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        Rotation::Horizontal => (h, w, [0.0, 1.0, -1.0, 0.0, w, 0.0]),
        Rotation::Flipped => (w, h, [-1.0, 0.0, 0.0, -1.0, w, h]),
        Rotation::FlippedHorizontal => (h, w, [0.0, -1.0, 1.0, 0.0, 0.0, h]),
    };
    let name = |n: &[u8]| Value::Name(n.to_vec());
    let dict = |entries: Vec<(&[u8], Value)>| {
        let mut dict = Dict::default();
        entries.into_iter().for_each(|(k, v)| dict.set(k, v));
        dict
    };
    let (form, font) = (alloc(next), alloc(next));
    let helvetica = dict(vec![
        (b"Type", name(b"Font")),
        (b"Subtype", name(b"Type1")),
        (b"BaseFont", name(b"Helvetica")),
        (b"Encoding", name(b"WinAnsiEncoding")),
    ]);
    update.set(font, Obj::Value(Value::Dict(helvetica)));
    let fonts = dict(vec![(b"Helv", Value::Ref(font))]);
    let form_dict = dict(vec![
        (b"Type", name(b"XObject")),
        (b"Subtype", name(b"Form")),
        (b"BBox", rect_value(Rect::new(0.0, 0.0, width, height))),
        (b"Matrix", Value::Array(matrix.map(Value::Real).to_vec())),
        (b"Resources", Value::Dict(dict(vec![(b"Font", Value::Dict(fonts))]))),
    ]);
    update.set(form, Obj::Stream { dict: form_dict, data: content(text, width, height) });
    form
}

/// The content stream showing `text` in a box of `width` and `height` from 0 0: at its left,
/// halfway up; from its top if it doesn't fit.
fn content(text: &[String], width: f64, height: f64) -> Vec<u8> {
    let text: Vec<Vec<u8>> = text.iter().map(|t| win_ansi(t)).collect();
    let margin = (0.08 * width.min(height)).min(3.0);
    let (size, lines) = fit(&text, width - 2.0 * margin, height - 2.0 * margin);
    let line_height = LINE_HEIGHT * size;
    let top = ((height + line_height * lines.len() as f64) / 2.0).min(height - margin);
    let first = top - BASELINE * size;
    let mut out =
        format!("BT\n/Helv {} Tf\n0 g\n{} TL\n{} {} Td\n", fmt(size), fmt(line_height), fmt(margin), fmt(first))
            .into_bytes();
    for (i, line) in lines.into_iter().enumerate() {
        write_value(&mut out, &Value::String(line));
        out.extend_from_slice(if i == 0 { b" Tj\n" } else { b" '\n" });
    }
    out.extend_from_slice(b"ET\n");
    out
}

/// The largest font size at which `text`, wrapped, fits `width` and `height`, and its lines then.
fn fit(text: &[Vec<u8>], width: f64, height: f64) -> (f64, Vec<Vec<u8>>) {
    let widest = text.iter().flatten().map(|&b| byte_width(b)).fold(0.0, f64::max);
    let mut size = MAX_SIZE;
    loop {
        let line_width = width / size * 1000.0;
        let (lines, whole_words) = wrap(text, line_width);
        let fits = LINE_HEIGHT * size * lines.len() as f64 <= height && widest <= line_width;
        if fits && (whole_words || size < MIN_WHOLE_WORDS_SIZE) || size <= MIN_SIZE {
            return (size, lines);
        }
        size = (size * 0.95).max(MIN_SIZE);
    }
}

/// `text`'s lines wrapped at spaces to `width` (in thousandths of the font size), and whether
/// every word stayed whole: one wider than that is broken.
fn wrap(text: &[Vec<u8>], width: f64) -> (Vec<Vec<u8>>, bool) {
    let (mut lines, mut whole_words) = (Vec::new(), true);
    for text in text {
        let (mut line, mut used) = (Vec::new(), 0.0);
        for word in text.split(|&b| b == b' ').filter(|w| !w.is_empty()) {
            let word_width: f64 = word.iter().map(|&b| byte_width(b)).sum();
            if !line.is_empty() {
                if used + byte_width(b' ') + word_width <= width {
                    line.push(b' ');
                    used += byte_width(b' ');
                } else {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
            }
            for &b in word {
                if !line.is_empty() && used + byte_width(b) > width {
                    lines.push(std::mem::take(&mut line));
                    (used, whole_words) = (0.0, false);
                }
                line.push(b);
                used += byte_width(b);
            }
        }
        lines.push(line);
    }
    (lines, whole_words)
}

/// `text` in WinAnsiEncoding, "?" for each character it hasn't.
fn win_ansi(text: &str) -> Vec<u8> {
    text.chars().map(|c| win_ansi_byte(c).unwrap_or(b'?')).collect()
}

/// `c`'s byte in WinAnsiEncoding (ISO 32000-1, annex D.2), which has Latin-1 but for 0x80 to 0x9F.
fn win_ansi_byte(c: char) -> Option<u8> {
    #[rustfmt::skip]
    const HIGH: [char; 32] = [
        '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0',
        '\0', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
    ];
    match c {
        ' '..='~' | '\u{A0}'..='\u{FF}' => u8::try_from(c).ok(),
        '\0' => None,
        _ => HIGH.iter().position(|&h| h == c).map(|i| 0x80 + i as u8),
    }
}

/// How wide `byte` is in Helvetica with WinAnsiEncoding, in thousandths of the font size.
fn byte_width(byte: u8) -> f64 {
    byte.checked_sub(0x20).map_or(0.0, |i| f64::from(HELVETICA_WIDTHS[usize::from(i)]))
}

/// The widths of Helvetica's characters 0x20 to 0xFF in WinAnsiEncoding, as Adobe's font metrics
/// have them; 0 for the bytes that encode none.
#[rustfmt::skip]
const HELVETICA_WIDTHS: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0,
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use hayro::hayro_syntax::object::FromBytes;

    use super::*;
    use crate::links::tests::pdf_bytes_with;
    use crate::writer::{self, BaseXref};
    use crate::{Document, LocalTime};

    #[test]
    fn the_text_says_who_when_in_the_signers_time_zone_and_why() {
        let details = |utc_offset_minutes, reason: Option<&str>| {
            let time = LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_797_685_380), utc_offset_minutes };
            SigningDetails { time, reason: reason.map(str::to_string), location: Some("Bonn".into()), contact: None }
        };
        let lines = text(Some("Ben\nB."), &details(-210, Some("Seen\nand agreed")));
        assert_eq!(lines, ["Digitally signed by Ben B.", "Date: 2026-12-19 09:33 -03:30", "Reason: Seen and agreed"]);
        assert_eq!(text(Some("\u{1}"), &details(0, None))[0], "Digitally signed", "a name of control characters");
        let lines = text(None, &details(0, Some(" \t")));
        assert_eq!(lines, ["Digitally signed", "Date: 2026-12-19 13:03 +00:00"]);
    }

    #[test]
    fn text_that_fits_at_no_size_starts_at_the_top_so_that_the_signer_shows() {
        let reason = format!("Reason: {}", "Approved after reading all of it. ".repeat(500));
        let content = String::from_utf8(content(&["Digitally signed by Ben".into(), reason], 72.0, 24.0)).unwrap();
        // The margin is 1.92, and the first baseline 0.9 of the font size below it.
        assert!(
            content.starts_with("BT\n/Helv 0.5 Tf\n0 g\n0.575 TL\n1.92 21.63 Td\n(Digitally"),
            "{}",
            &content[..80]
        );
    }

    #[test]
    fn text_shrinks_until_its_widest_character_fits_too() {
        let (size, lines) = fit(&[win_ansi("Mr. Ben")], 3.0, 400.0);
        assert!(size * byte_width(b'M') / 1000.0 <= 3.0, "{size}");
        assert_eq!(lines.concat(), b"Mr.Ben");
    }

    #[test]
    fn the_characters_and_widths_are_those_the_text_is_drawn_with() {
        // Every byte that encodes a character to see, far apart on page 1 of a document.
        let bytes: Vec<u8> = (0x21..=0xFF).filter(|&b| byte_width(b) > 0.0 && b != 0xA0 && b != 0xAD).collect();
        assert_eq!(bytes.len(), 224 - 3 - 6, "all but two spaces, the soft hyphen and six that encode none");
        let mut data = b"BT /Helv 10 Tf 1 0 0 1 20 780 Tm ".to_vec();
        for row in bytes.chunks(16) {
            for &b in row {
                write_value(&mut data, &Value::String(vec![b]));
                data.extend_from_slice(format!(" Tj {} 0 Td ", 30).as_bytes());
            }
            data.extend_from_slice(format!("{} -20 Td ", -30 * row.len() as i32).as_bytes());
        }
        data.extend_from_slice(b"ET");
        let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
        let base = pdf_bytes_with("", &[font], &[] as &[&str], 0);
        let doc = Document::open(base.clone()).unwrap();
        let (page, contents) = (ObjectIdentifier::new(3, 0), ObjectIdentifier::new(4, 0));
        let mut update = Update::default();
        let mut dict = writer::current_dict(&update, doc.pdf.xref(), page).unwrap();
        let resources = FromBytes::from_bytes(b"<< /Font << /Helv 7 0 R >> >>").unwrap();
        dict.set(b"Resources", Value::Dict(Dict::from_hayro(&resources)));
        update.set(page, Obj::Value(Value::Dict(dict)));
        update.set(contents, Obj::Stream { dict: Dict::default(), data });
        let drawn = writer::append(&base, &BaseXref::read(&base).unwrap(), &update, None).unwrap().bytes;

        let text = Document::open(Arc::new(drawn)).unwrap().text(0);
        let drawn: BTreeMap<u8, f64> = text
            .glyphs
            .iter()
            .map(|g| (win_ansi_byte(g.text.chars().next().unwrap()).unwrap_or_default(), g.advance / g.size * 1000.0))
            .collect();
        assert_eq!(drawn.keys().copied().collect::<Vec<_>>(), bytes);
        for (b, width) in drawn {
            assert!((width - byte_width(b)).abs() < 1.0, "{b:#x}: {width}, not {}", byte_width(b));
        }
    }
}
