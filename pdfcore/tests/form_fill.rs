//! Filling in a dynamic form ([`Edit::FillForm`]): the new datasets and form packets go in as
//! new versions of the packets' streams, in an incremental update over the unchanged original,
//! so its usage rights stay valid, and a save keeps it so; a compacted rewrite (of a form
//! without them) keeps every packet.

use std::sync::Arc;

mod common;

use common::{qpdf_check, qpdf_check_with_password, qpdf_decrypted};
use pdfcore::{Bytes, Document, Edit, EditError, EditRestrictions, apply_edits, apply_edits_with_password};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

fn fill(datasets: &str) -> Edit {
    Edit::FillForm { datasets: Arc::new(datasets.as_bytes().to_vec()), form: Arc::new(NEW_FORM.as_bytes().to_vec()) }
}

const NEW_FORM: &str =
    r#"<form checksum="x" xmlns="http://www.xfa.org/schema/xfa-form/2.8/"><subform name="Form1"/></form>"#;

const NEW_DATA: &str = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><Form1><Title>New</Title></Form1></xfa:data></xfa:datasets>"#;

#[test]
fn the_new_datasets_and_form_packets_replace_the_old_and_the_rest_stays() {
    let base = fixture("viewer-test-form.pdf");
    let before = Document::open(base.clone()).unwrap().form_packets().unwrap().unwrap();
    let out = apply_edits(&base, &[fill("<old/>"), fill(NEW_DATA)]).unwrap();
    assert_eq!(&out[..base.len()], &base[..], "an incremental update over the original's bytes");
    let doc = Document::open(out.clone()).unwrap();
    let after = doc.form_packets().unwrap().unwrap();
    assert_eq!(after.get("datasets"), Some(NEW_DATA.as_bytes()), "the last fill counts");
    assert_eq!(after.get("form"), Some(NEW_FORM.as_bytes()));
    let names = |p: &pdfcore::FormPackets| p.packets.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&after), names(&before));
    for name in ["preamble", "config", "template", "localeSet", "postamble"] {
        assert_eq!(after.get(name), before.get(name), "{name} unchanged");
    }
    assert_eq!(doc.restrictions(), EditRestrictions::UsageRights, "the usage rights stay");
    qpdf_check(&out, "form-filled.pdf");
}

/// `bytes`, the form fixture or an update of it, without its usage rights: the catalog's
/// `/Perms` names its signature by another key (the same length, so the offsets hold).
fn without_usage_rights(bytes: &Bytes) -> Bytes {
    let (from, to) = (b"/Perms << /UR3".as_slice(), b"/Perms << /UR0".as_slice());
    let at = bytes.windows(from.len()).position(|w| w == from).expect("usage rights");
    let out: Bytes = Arc::new([&bytes[..at], to, &bytes[at + from.len()..]].concat());
    assert_eq!(Document::open(out.clone()).unwrap().restrictions(), EditRestrictions::None);
    out
}

#[test]
fn a_compacted_rewrite_of_a_filled_form_keeps_every_packet() {
    let filled = apply_edits(&fixture("viewer-test-form.pdf"), &[fill(NEW_DATA)]).unwrap();
    let before = Document::open(filled.clone()).unwrap().form_packets().unwrap().unwrap();
    let saved = pdfcore::prepare_save(&without_usage_rights(&filled));
    assert_eq!(saved.outcome, pdfcore::SaveOutcome::Compacted);
    let after = Document::open(saved.bytes.clone()).unwrap().form_packets().unwrap().unwrap();
    assert_eq!(after, before);
    let names: Vec<&str> = after.packets.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["preamble", "config", "template", "localeSet", "datasets", "form", "postamble"]);
    qpdf_check(&saved.bytes, "form-filled-compacted.pdf");
}

#[test]
fn only_a_document_that_takes_form_filling_takes_a_fill() {
    let edit = fill(NEW_DATA);
    assert!(edit.changed_pages().is_empty());
    for (r, takes) in [
        (EditRestrictions::None, true),
        (EditRestrictions::UsageRights, true),
        (EditRestrictions::HasApprovalSignature, true),
        (EditRestrictions::CertifiedDocMdp { p: 2 }, true),
        (EditRestrictions::CertifiedDocMdp { p: 1 }, false),
        (EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false }, false),
        (EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: false }, true),
    ] {
        assert_eq!(edit.allowed_by(r), takes, "{r:?}");
    }
}

/// The encrypted copies of the form fixture whose permissions allow filling in, each with the
/// password that allows it: AES-128 (bit 9 of `/P`, the empty user password), AES-256 (bit 6;
/// either password; no form packet, so a save adds one and its name to `/XFA`) and RC4 (the
/// owner password, as the permissions forbid it).
const ENCRYPTED_FORMS: [(&str, &str); 4] = [
    ("viewer-test-form-encrypted.pdf", ""),
    ("viewer-test-form-encrypted-aes256.pdf", "user"),
    ("viewer-test-form-encrypted-aes256.pdf", "owner"),
    ("viewer-test-form-encrypted-rc4.pdf", "owner"),
];

#[test]
fn an_encrypted_form_that_allows_filling_in_is_saved_encrypted_as_an_incremental_update() {
    for (name, password) in ENCRYPTED_FORMS {
        let base = fixture(name);
        let before = Document::open_with_password(base.clone(), password).unwrap().form_packets().unwrap().unwrap();
        let out =
            apply_edits_with_password(&base, password, &[fill(NEW_DATA)]).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&out[..base.len()], &base[..], "{name}: an incremental update over the original's bytes");
        let tail = &out[base.len()..];
        let has = |needle: &[u8]| tail.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"/Encrypt"), "{name}: the trailer keeps /Encrypt");
        // Read back by another reader than hayro, whose decryption `encrypt` mirrors.
        if let Some(decrypted) = qpdf_decrypted(&out, password) {
            let holds = |needle: &[u8]| decrypted.windows(needle.len()).any(|w| w == needle);
            assert!(holds(NEW_DATA.as_bytes()) && holds(NEW_FORM.as_bytes()), "{name}: qpdf decrypts the packets");
            if before.get("form").is_none() {
                assert!(holds(b"(form)"), "{name}: and the new packet's name in /XFA");
            }
        }
        let doc = Document::open_with_password(out.clone(), password).unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = doc.form_packets().unwrap().unwrap();
        assert_eq!(after.get("datasets"), Some(NEW_DATA.as_bytes()), "{name}");
        assert_eq!(after.get("form"), Some(NEW_FORM.as_bytes()), "{name}");
        for name in ["preamble", "config", "template", "localeSet", "postamble"] {
            assert_eq!(after.get(name), before.get(name), "{name} unchanged");
        }
        // Files too where bit 4 of `/P` allows changes, or the owner password opened it.
        let attach_files = password == "owner" || name == "viewer-test-form-encrypted.pdf";
        assert_eq!(
            doc.restrictions(),
            EditRestrictions::Encrypted { fill_forms: true, attach_files, approval_signed: false },
            "{name}"
        );
        qpdf_check_with_password(&out, name, password);
        // And filled in again, over the update.
        let again = apply_edits_with_password(&out, password, &[fill("<again/>")]).unwrap();
        let doc = Document::open_with_password(again, password).unwrap();
        assert_eq!(doc.form_packets().unwrap().unwrap().get("datasets"), Some(&b"<again/>"[..]), "{name}");
    }
}

#[test]
fn an_encrypted_form_takes_no_fill_its_permissions_forbid_nor_other_edits() {
    let rc4 = fixture("viewer-test-form-encrypted-rc4.pdf");
    assert_eq!(apply_edits_with_password(&rc4, "user", &[fill(NEW_DATA)]), Err(EditError::Encrypted));
    for (name, password) in ENCRYPTED_FORMS {
        let rotate = Edit::RotatePages { pages: vec![0], delta_deg: 90 };
        let got = apply_edits_with_password(&fixture(name), password, &[fill(NEW_DATA), rotate]);
        assert_eq!(got, Err(EditError::Encrypted), "{name}");
    }
}

#[test]
fn an_encrypted_form_without_its_password_takes_no_fill() {
    let edit = fill(NEW_DATA);
    assert_eq!(apply_edits(&fixture("viewer-test-form-encrypted-rc4.pdf"), &[edit]), Err(EditError::Encrypted));
}
