//! Attaching files to and removing them from an encrypted document, where its permissions allow
//! changing it (`/P` bit 4) or its owner password opened it: the update is encrypted as the
//! document is, the embedded file streams and the strings (`/F`, `/UF`, the name tree's keys)
//! too, so another reader decrypts them.

use std::sync::Arc;

mod common;

use common::{qpdf_check_with_password, qpdf_decrypted};
use pdfcore::{Bytes, Document, Edit, EditError, NewFile, apply_edits_with_password};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The data of the file the tests attach: long enough that the compressed stream isn't text.
const DATA: &[u8] = b"Receipts, kept with the form: 12 km, 3.60 EUR. Receipts, kept with the form: 12 km, 3.60 EUR.";

fn attach(name: &str) -> Edit {
    Edit::AttachFiles { files: vec![NewFile::new(name, DATA, None)] }
}

/// The encrypted forms that take attached files, each with the password that allows it:
/// AES-128 (`/P` bit 4, the empty user password), AES-256 and RC4 (the owner password, as the
/// permissions forbid it).
const CHANGEABLE: [(&str, &str); 3] = [
    ("viewer-test-form-encrypted.pdf", ""),
    ("viewer-test-form-encrypted-aes256.pdf", "owner"),
    ("viewer-test-form-encrypted-rc4.pdf", "owner"),
];

#[test]
fn a_file_attached_to_an_encrypted_form_is_listed_and_reads_back_after_reopening() {
    for (name, password) in CHANGEABLE {
        let base = fixture(name);
        let doc = Document::open_with_password(base.clone(), password).unwrap();
        assert!(doc.restrictions().can_edit_attached_files(), "{name}");
        let out = apply_edits_with_password(&base, password, &[attach("Receipts – März.txt")])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&out[..base.len()], &base[..], "{name}: an incremental update over the original's bytes");
        let tail = &out[base.len()..];
        let has = |needle: &[u8]| tail.windows(needle.len()).any(|w| w == needle);
        assert!(!has(b"Receipts"), "{name}: no name in clear text");
        let doc = Document::open_with_password(out.clone(), password).unwrap_or_else(|e| panic!("{name}: {e}"));
        let files = doc.attached_files();
        assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Receipts – März.txt"], "{name}");
        assert_eq!(doc.attached_file_data(0).as_deref(), Some(DATA), "{name}");
        // Read back by another reader than hayro, whose decryption `encrypt` mirrors.
        if let Some(decrypted) = qpdf_decrypted(&out, password) {
            let holds = |needle: &[u8]| decrypted.windows(needle.len()).any(|w| w == needle);
            assert!(holds(DATA), "{name}: qpdf decrypts the embedded file");
            assert!(holds(b"(Receipts _ M_rz.txt)"), "{name}: and its /F");
        }
        qpdf_check_with_password(&out, name, password);
        // And taken out again, over the update.
        let removed = apply_edits_with_password(&out, password, &[Edit::RemoveAttachedFile { index: 0 }]).unwrap();
        let doc = Document::open_with_password(removed.clone(), password).unwrap();
        assert!(doc.attached_files().is_empty(), "{name}");
        qpdf_check_with_password(&removed, name, password);
    }
}

#[test]
fn a_form_filled_in_and_a_file_attached_save_in_one_update() {
    let base = fixture("viewer-test-form-encrypted.pdf");
    let datasets: &[u8] = br#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><Form1/></xfa:data></xfa:datasets>"#;
    let fill = Edit::FillForm { datasets: Arc::new(datasets.to_vec()), form: Arc::new(b"<form/>".to_vec()) };
    let out = apply_edits_with_password(&base, "", &[fill, attach("a.txt")]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.form_packets().unwrap().unwrap().get("datasets"), Some(datasets));
    assert_eq!(doc.attached_file_data(0).as_deref(), Some(DATA));
}

#[test]
fn an_encrypted_form_whose_permissions_forbid_changes_takes_no_file_with_the_user_password() {
    for name in ["viewer-test-form-encrypted-rc4.pdf", "viewer-test-form-encrypted-aes256.pdf"] {
        let base = fixture(name);
        let doc = Document::open_with_password(base.clone(), "user").unwrap();
        assert!(!doc.restrictions().can_edit_attached_files(), "{name}");
        assert_eq!(apply_edits_with_password(&base, "user", &[attach("a.txt")]), Err(EditError::Encrypted), "{name}");
    }
}

#[test]
fn the_files_an_encrypted_document_had_keep_their_names_and_data_beside_a_new_one() {
    // RC4 and AES-256, each with a file whose name tree, specification and stream the update
    // writes anew (read decrypted, encrypted again); bit 4 is clear, so with the owner password.
    for name in ["viewer-test-password.pdf", "viewer-test-password-aes256.pdf"] {
        let out = apply_edits_with_password(&fixture(name), "owner", &[attach("receipt.txt")])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        for password in ["user", "owner"] {
            let doc = Document::open_with_password(out.clone(), password).unwrap();
            let files = doc.attached_files();
            let data = |file: &str| {
                let i = files.iter().position(|f| f.name == file).unwrap_or_else(|| panic!("{name}: {file}"));
                doc.attached_file_data(i)
            };
            assert_eq!(files.len(), 2, "{name}");
            assert_eq!(data("notes.txt").as_deref(), Some(&b"Kept under lock."[..]), "{name}");
            assert_eq!(data("receipt.txt").as_deref(), Some(DATA), "{name}");
        }
        qpdf_check_with_password(&out, name, "user");
    }
}
