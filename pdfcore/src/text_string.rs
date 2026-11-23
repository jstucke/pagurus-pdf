//! Text strings: the strings a PDF gives for people to read (web addresses, outline titles),
//! which hayro-syntax hands over as bytes. They are UTF-16BE with a byte order mark,
//! UTF-8 with one (PDF 2.0), or else PDFDocEncoding.

use hayro::hayro_syntax::object::{Dict, String as PdfString};

/// The text string under `key` in `dict`, without spaces around it; None if there's none left.
pub(crate) fn text_entry(dict: &Dict<'_>, key: &[u8]) -> Option<String> {
    let s = text_string(dict.get::<PdfString<'_>>(key)?.as_bytes());
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// `text` on one line: line breaks and other control characters become spaces, and the spaces
/// around it go.
pub(crate) fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// `bytes` as text. Bytes that don't decode become U+FFFD.
pub(crate) fn text_string(bytes: &[u8]) -> String {
    if let Some(utf16) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = utf16.chunks(2).map(|u| u16::from_be_bytes([u[0], *u.get(1).unwrap_or(&0)]));
        return char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    }
    if let Some(utf8) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(utf8).into_owned();
    }
    bytes.iter().map(|&b| pdf_doc_char(b)).collect()
}

/// PDFDocEncoding (ISO 32000-2, annex D.2): Latin-1, but for accents in 0x18..0x20 and
/// punctuation, ligatures and a few letters in 0x80..0xA1.
fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] =
        ['\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}'];
    #[rustfmt::skip]
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}',
        '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
        '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}',
        '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}', '\u{017E}',
        char::REPLACEMENT_CHARACTER, '\u{20AC}',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x7F => char::REPLACEMENT_CHARACTER,
        0x80..=0xA0 => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}
