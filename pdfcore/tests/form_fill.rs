//! Filling in a dynamic form ([`Edit::FillForm`]): the new datasets and form packets go in as
//! new versions of the packets' streams, in an incremental update over the unchanged original,
//! so its usage rights stay valid; a compacted rewrite (of a form without them) keeps every
//! packet.

use std::sync::Arc;

mod common;

use common::qpdf_check;
use pdfcore::{Bytes, Document, Edit, EditRestrictions, apply_edits};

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

#[test]
fn a_compacted_rewrite_of_a_filled_form_keeps_every_packet() {
    let filled = apply_edits(&fixture("viewer-test-form.pdf"), &[fill(NEW_DATA)]).unwrap();
    let before = Document::open(filled.clone()).unwrap().form_packets().unwrap().unwrap();
    let compacted = pdfcore::compact(&filled).unwrap();
    let after = Document::open(compacted.bytes.clone()).unwrap().form_packets().unwrap().unwrap();
    assert_eq!(after, before);
    let names: Vec<&str> = compacted.inventory.form_packets.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["preamble", "config", "template", "localeSet", "datasets", "form", "postamble"]);
    assert_eq!(compacted.inventory, Document::open(filled).unwrap().inventory(), "what a save checks");
    qpdf_check(&compacted.bytes, "form-filled-compacted.pdf");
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
        (EditRestrictions::Encrypted, false),
    ] {
        assert_eq!(edit.allowed_by(r), takes, "{r:?}");
    }
}
