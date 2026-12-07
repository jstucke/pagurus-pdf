//! An encrypted document's permissions (`/P`) read the same whether its `/Encrypt` dictionary
//! gives them directly or by reference to an integer object, as hayro takes either: printing,
//! filling in and attaching files are allowed alike, and an update written into it is encrypted
//! with the key the permissions go into.

use std::sync::Arc;

mod common;

use common::qpdf_check_with_password;
use pdfcore::{Bytes, Document, Edit, NewFile, apply_edits_with_password};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The position of the first `needle` in `bytes` from `from` on.
fn find(bytes: &[u8], needle: &[u8], from: usize) -> usize {
    from + bytes[from..].windows(needle.len()).position(|w| w == needle).expect("in the fixture")
}

/// The number after `key` in `text`.
fn number_after(text: &str, key: &str) -> usize {
    let rest = &text[text.find(key).expect(key) + key.len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
}

/// Fixture `name` with an incremental update that writes its `/Encrypt` dictionary again with
/// `/P` given by reference, to a new object holding the same number.
fn with_indirect_permissions(name: &str) -> Bytes {
    let mut bytes = fixture(name).to_vec();
    let startxref = bytes.windows(10).rposition(|w| w == b"startxref\n").unwrap();
    let trailer = find(&bytes, b"trailer", startxref.saturating_sub(400));
    let trailer = String::from_utf8(bytes[trailer..startxref].to_vec()).unwrap();
    let prev = number_after(&String::from_utf8_lossy(&bytes[startxref..]), "startxref\n");
    let (size, encrypt) = (number_after(&trailer, "/Size "), number_after(&trailer, "/Encrypt "));
    let start = find(&bytes, format!("\n{encrypt} 0 obj\n").as_bytes(), 0) + 1;
    let end = find(&bytes, b"endobj", start);
    let dict = String::from_utf8(bytes[start..end].to_vec()).unwrap();
    let p = number_after(&dict.replace("/P -", "/P "), "/P ");
    let dict = dict.replacen(&format!("/P -{p}"), &format!("/P {size} 0 R"), 1);
    assert!(dict.contains(&format!("/P {size} 0 R")), "{name}: negative permissions, as written");

    let at = bytes.len();
    bytes.extend_from_slice(dict.as_bytes());
    bytes.extend_from_slice(b"endobj\n");
    let p_at = bytes.len();
    bytes.extend_from_slice(format!("{size} 0 obj\n-{p}\nendobj\n").as_bytes());
    let xref = bytes.len();
    let id = &trailer[trailer.find("/ID").unwrap()..trailer.rfind(">>").unwrap()];
    bytes.extend_from_slice(
        format!(
            "xref\n{encrypt} 1\n{at:010} 00000 n\r\n{size} 1\n{p_at:010} 00000 n\r\ntrailer\n\
             << /Size {} /Root 1 0 R /Encrypt {encrypt} 0 R {id}/Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n",
            size + 1
        )
        .as_bytes(),
    );
    Arc::new(bytes)
}

/// Encrypted fixtures with the password that opens them: fill in and attach files by bits 9 and
/// 4 (AES-128), fill in by bit 6 (AES-256), and nothing, not even print (RC4).
const ENCRYPTED: [(&str, &str); 3] = [
    ("viewer-test-form-encrypted.pdf", ""),
    ("viewer-test-form-encrypted-aes256.pdf", "user"),
    ("viewer-test-encrypted-no-print.pdf", ""),
];

#[test]
fn permissions_given_by_reference_allow_what_the_same_ones_given_directly_do() {
    for (name, password) in ENCRYPTED {
        let open = |bytes| Document::open_with_password(bytes, password).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (direct, indirect) = (open(fixture(name)), open(with_indirect_permissions(name)));
        assert_eq!(indirect.restrictions(), direct.restrictions(), "{name}");
        assert_eq!(indirect.allows_printing(), direct.allows_printing(), "{name}");
    }
    let doc = Document::open(fixture(ENCRYPTED[0].0)).unwrap();
    assert!(doc.restrictions().can_edit_attached_files() && doc.allows_printing(), "the test's fixture");
}

#[test]
fn a_form_filled_in_and_a_file_attached_under_permissions_given_by_reference_read_back() {
    let base = with_indirect_permissions(ENCRYPTED[0].0);
    let datasets: &[u8] = br#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><Form1/></xfa:data></xfa:datasets>"#;
    let fill = Edit::FillForm { datasets: Arc::new(datasets.to_vec()), form: Arc::new(b"<form/>".to_vec()) };
    let attach = Edit::AttachFiles { files: vec![NewFile::new("a.txt", b"Kept with the form.", None)] };
    let out = apply_edits_with_password(&base, "", &[fill, attach]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(doc.form_packets().unwrap().unwrap().get("datasets"), Some(datasets));
    assert_eq!(doc.attached_file_data(0).as_deref(), Some(&b"Kept with the form."[..]));
    qpdf_check_with_password(&out, "indirect-permissions.pdf", "");
}
