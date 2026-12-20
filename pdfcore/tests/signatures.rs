//! A signed document's signatures, checked ([`Signature`]): the fixtures signed for real with
//! the test-only keys (`fixtures/test-signer-*.pem`), each intact, broken or can't be checked
//! as it was made to be.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use pdfcore::{
    BrokenReason, CantCheckReason, Document, Edit, LocalTime, Rect, Signature, SignatureKind, SignatureOutcome,
    SigningTime, TimeSource,
};

fn signatures(name: &str) -> Vec<Signature> {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)"));
    Document::open(Arc::new(bytes)).expect("opens").signatures(&[])
}

/// 2026-12-14 09:30:00 UTC, when the fixtures' first signatures were made, and `hours` after.
fn signed_at(hours: u64) -> LocalTime {
    LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_797_240_600 + hours * 3600), utc_offset_minutes: 0 }
}

#[test]
fn the_signed_and_certified_fixtures_are_intact() {
    for (name, certifying) in [
        ("viewer-test-signed.pdf", false),
        ("viewer-test-certified.pdf", true),
        ("viewer-test-certified-comments.pdf", true),
    ] {
        let [s] = &signatures(name)[..] else { panic!("{name}: one signature") };
        assert_eq!(s.outcome, SignatureOutcome::Intact, "{name}");
        assert_eq!((s.certifying, s.changed_after), (certifying, false), "{name}");
        assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"), "{name}");
        assert_eq!(s.time, Some(SigningTime { at: signed_at(0), source: TimeSource::SignerComputer }), "{name}");
        assert_eq!((s.reason.as_deref(), s.location.as_deref()), (Some("Agreed"), Some("Bonn")), "{name}");
        assert_eq!((s.field.as_str(), s.page, s.rect), ("Signature1", Some(0), None), "{name}: no spot to show");
    }
}

#[test]
fn a_document_signed_in_three_revisions_lists_them_oldest_first() {
    let all = signatures("viewer-test-signed-twice.pdf");
    let fields: Vec<&str> = all.iter().map(|s| s.field.as_str()).collect();
    assert_eq!(fields, ["First", "Second", "Timestamp"], "revision order, not /Fields order");
    assert!(all.iter().all(|s| s.outcome == SignatureOutcome::Intact && !s.certifying), "{all:?}");
    let changed_after: Vec<bool> = all.iter().map(|s| s.changed_after).collect();
    assert_eq!(changed_after, [true, true, false]);

    let [first, second, stamp] = &all[..] else { unreachable!() };
    assert_eq!(first.kind, SignatureKind::Signature);
    assert_eq!(first.signer.as_deref(), Some("Test Signer EC"));
    assert_eq!((first.format.digest, first.format.key.as_deref()), (Some("SHA-256"), Some("ECDSA P-256")));
    assert_eq!((first.page, first.rect), (Some(0), Some(Rect::new(72.0, 182.0, 272.0, 232.0))));

    assert_eq!(second.signer.as_deref(), Some("Test Signer RSA"));
    assert_eq!(second.format.sub_filter, "ETSI.CAdES.detached");
    assert_eq!((second.format.digest, second.format.key.as_deref()), (Some("SHA-512"), Some("RSA-PSS 2048")));
    assert_eq!(second.time, Some(SigningTime { at: signed_at(1), source: TimeSource::SignerComputer }));
    assert_eq!(second.reason.as_deref(), Some("Seen"));
    // Page 2 is turned sideways: [100 72 300 122] runs down its left side as it shows.
    assert_eq!((second.page, second.rect), (Some(1), Some(Rect::new(72.0, 100.0, 122.0, 300.0))));

    assert_eq!(stamp.kind, SignatureKind::DocumentTimestamp);
    assert_eq!(stamp.signer.as_deref(), Some("Test Timestamp Service"));
    assert_eq!(stamp.time, Some(SigningTime { at: signed_at(2), source: TimeSource::TimestampService }));
    assert_eq!((stamp.format.digest, stamp.format.key.as_deref()), (Some("SHA-384"), Some("ECDSA P-384")));
    assert_eq!((stamp.page, stamp.rect), (Some(0), None));
}

#[test]
fn a_document_changed_inside_the_signed_bytes_is_broken() {
    let [s] = &signatures("viewer-test-signed-broken.pdf")[..] else { panic!("one signature") };
    assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::Changed });
    assert_eq!(BrokenReason::Changed.to_string(), "Changed or damaged since signing");
    assert!(!s.changed_after, "changed inside, not after");
}

#[test]
fn a_byte_range_leaving_out_more_than_the_signature_is_broken_though_its_signature_matches() {
    let [s] = &signatures("viewer-test-signed-byterange.pdf")[..] else { panic!("one signature") };
    assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange });
    assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"), "what its CMS says is still read");
    assert_eq!(s.time, Some(SigningTime { at: signed_at(0), source: TimeSource::SignerComputer }));
}

#[test]
fn a_signature_in_a_format_that_isnt_checked_says_so() {
    let [s] = &signatures("viewer-test-signed-unsupported.pdf")[..] else { panic!("one signature") };
    let reason = CantCheckReason::UnsupportedFormat("adbe.x509.rsa_sha1".into());
    assert_eq!(s.outcome, SignatureOutcome::CantCheck { reason });
    assert!(!s.changed_after);
    let at = LocalTime { utc_offset_minutes: 60, ..signed_at(0) };
    assert_eq!(s.time, Some(SigningTime { at, source: TimeSource::SignerComputer }), "the dictionary's /M");
}

#[test]
fn an_encrypted_signed_document_is_checked_as_any_other() {
    let [s] = &signatures("viewer-test-signed-encrypted.pdf")[..] else { panic!("one signature") };
    assert_eq!(s.outcome, SignatureOutcome::Intact);
    assert_eq!(s.reason.as_deref(), Some("Agreed"), "decrypted");
}

#[test]
fn documents_without_signatures_have_none_and_usage_rights_arent_one() {
    for name in ["viewer-test.pdf", "viewer-test-usage-rights.pdf", "viewer-test-form.pdf", "viewer-test-encrypted.pdf"]
    {
        assert_eq!(signatures(name), [], "{name}");
    }
}

#[test]
fn an_encrypted_signed_document_whose_byte_range_is_broken_still_tells_its_signer() {
    let path = format!("{}/../fixtures/viewer-test-signed-encrypted.pdf", env!("CARGO_MANIFEST_DIR"));
    let mut bytes = std::fs::read(path).unwrap();
    let at = bytes.windows(13).position(|w| w == b"/ByteRange [0").unwrap();
    bytes[at + 12] = b'1';
    let [s] = &Document::open(Arc::new(bytes)).unwrap().signatures(&[])[..] else { panic!("one signature") };
    assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange });
    assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"), "its /Contents read as written, not decrypted");
}

#[test]
fn a_signatures_spot_is_read_without_checking_it_where_its_field_is_now() {
    let path = format!("{}/../fixtures/viewer-test-signed-twice.pdf", env!("CARGO_MANIFEST_DIR"));
    let bytes = Arc::new(std::fs::read(path).unwrap());
    let document = Document::open(bytes.clone()).unwrap();
    let spots = document.signature_spots();
    let checked = document.signatures(&[]);
    for s in &checked {
        let spot = spots.iter().find(|p| p.field == s.field).unwrap_or_else(|| panic!("{}", s.field));
        assert_eq!((spot.page, spot.rect), (s.page, s.rect), "{}", s.field);
    }
    assert_eq!(spots.len(), checked.len());
    // The pages turned around: page 2's spot is on page 1 now.
    let swapped = pdfcore::apply_edits(&bytes, &[Edit::ReorderPages { new_order: vec![1, 0] }]).unwrap();
    let spots = Document::open(swapped).unwrap().signature_spots();
    let second = spots.iter().find(|p| p.field == "Second").unwrap();
    assert_eq!(second.page, Some(0));
}

#[test]
fn each_signature_and_spot_knows_its_fields_place_in_the_field_tree() {
    let path = format!("{}/../fixtures/viewer-test-signed-twice.pdf", env!("CARGO_MANIFEST_DIR"));
    let document = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    let mut checked: Vec<(String, usize)> =
        document.signatures(&[]).into_iter().map(|s| (s.field, s.field_order)).collect();
    let mut spots: Vec<(String, usize)> =
        document.signature_spots().into_iter().map(|s| (s.field, s.field_order)).collect();
    checked.sort_by_key(|(_, o)| *o);
    spots.sort_by_key(|(_, o)| *o);
    assert_eq!(checked, spots);
    assert_eq!(checked.iter().map(|(_, o)| *o).collect::<Vec<_>>(), [0, 1, 2]);
}
