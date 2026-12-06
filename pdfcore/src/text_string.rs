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

/// `text` as a text string's bytes: as it is if every character is printable ASCII (which
/// PDFDocEncoding has as ASCII does), else UTF-16BE with a byte order mark.
pub(crate) fn text_bytes(text: &str) -> Vec<u8> {
    if text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return text.as_bytes().to_vec();
    }
    let mut out = vec![0xFE, 0xFF];
    out.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    out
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

/// `c`'s byte in PDFDocEncoding, as a password is encoded; None for a character it hasn't,
/// and for control characters other than tab and line breaks.
pub(crate) fn pdf_doc_byte(c: char) -> Option<u8> {
    if c == char::REPLACEMENT_CHARACTER || c == '\u{AD}' || c.is_control() && !matches!(c, '\t' | '\n' | '\r') {
        return None;
    }
    (0..=255).find(|&b| pdf_doc_char(b) == c)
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

#[cfg(test)]
mod tests {
    use super::{text_bytes, text_string};

    #[test]
    fn text_bytes_are_printable_ascii_or_utf16_and_read_back() {
        assert_eq!(text_bytes("a.txt"), b"a.txt");
        assert_eq!(text_bytes("ë"), [0xFE, 0xFF, 0x00, 0xEB]);
        assert_eq!(text_bytes("a\u{18}"), [0xFE, 0xFF, 0, b'a', 0, 0x18], "0x18 is no ASCII in PDFDocEncoding");
        for text in ["a.txt", "Zoë's notes.txt", "a\u{18}", "tab\there"] {
            assert_eq!(text_string(&text_bytes(text)), text);
        }
    }
}
