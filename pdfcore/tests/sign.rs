//! Signing a document ([`pdfcore::sign`]), each signed copy read back with the signature check
//! ([`Document::signatures`]) and, where they're installed, by qpdf.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use common::{qpdf_check, qpdf_check_but_with_password, qpdf_check_with_password, qpdf_decrypted};
use pdfcore::{
    Bytes, CantSign, Document, Edit, LocalTime, P12Identity, SaveOutcome, SignError, Signature, SignatureKind,
    SignatureOutcome, SignaturePlace, SigningAlgorithm, SigningDetails, SigningError, SigningIdentity, SigningTime,
    TimeSource, apply_edits, save_and_sign, sign,
};

fn file(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

fn identity(name: &str) -> P12Identity {
    pdfcore::signing::p12::open(&file(name), "test").expect("a test identity")
}

fn rsa() -> P12Identity {
    identity("test-signer-rsa.p12")
}

/// Signed 2026-12-19 14:03:00 in a time zone an hour ahead of UTC, and nothing entered.
fn details() -> SigningDetails {
    let time = LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_797_685_380), utc_offset_minutes: 60 };
    SigningDetails { time, reason: None, location: None, contact: None }
}

const PAGE_1: SignaturePlace = SignaturePlace::Invisible { page: 0 };

/// `base` signed on page 1 by the RSA identity.
fn signed(base: &Bytes, password: &str) -> Result<Bytes, SignError> {
    sign(base, password, &rsa(), PAGE_1, &details())
}

fn signatures(bytes: &Bytes, password: &str) -> Vec<Signature> {
    Document::open_with_password(bytes.clone(), password).expect("opens").signatures()
}

#[test]
fn a_document_signed_on_a_page_reads_as_intact_with_its_details() {
    let details = SigningDetails {
        reason: Some("Agreed".into()),
        location: Some("Köln".into()),
        contact: Some("ben@example.com".into()),
        ..details()
    };
    let base = file("viewer-test.pdf");
    let signed = sign(&base, "", &rsa(), SignaturePlace::Invisible { page: 1 }, &details).unwrap();
    assert!(signed.starts_with(&base), "an incremental update");
    qpdf_check(&signed, "signed.pdf");
    let [s] = &signatures(&signed, "")[..] else { panic!("one signature") };
    assert_eq!(s.outcome, SignatureOutcome::Intact);
    assert_eq!((s.kind, s.certifying, s.changed_after), (SignatureKind::Signature, false, false));
    assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"));
    assert_eq!(s.time, Some(SigningTime { at: details.time, source: TimeSource::SignerComputer }), "/M's");
    assert_eq!(
        (s.reason.as_deref(), s.location.as_deref(), s.contact.as_deref()),
        (Some("Agreed"), Some("Köln"), Some("ben@example.com"))
    );
    assert_eq!(s.format.sub_filter, "ETSI.CAdES.detached");
    assert_eq!((s.format.digest, s.format.key.as_deref()), (Some("SHA-256"), Some("RSA 2048")));
    assert_eq!((s.field.as_str(), s.page, s.rect), ("Signature1", Some(1), None));
}

/// Asserts that `signed` has signatures in fields `fields`, oldest first, all intact, and only the
/// last not changed after.
#[track_caller]
fn assert_intact(signed: &Bytes, password: &str, fields: &[&str]) {
    let all = signatures(signed, password);
    assert_eq!(all.iter().map(|s| s.field.as_str()).collect::<Vec<_>>(), fields);
    for (i, s) in all.iter().enumerate() {
        assert_eq!(s.outcome, SignatureOutcome::Intact, "{}", s.field);
        assert_eq!(s.changed_after, i + 1 < all.len(), "{}", s.field);
    }
}

#[test]
fn a_document_with_an_xref_stream_is_signed() {
    let base = file("viewer-test-xref-stream.pdf");
    let signed = signed(&base, "").unwrap();
    assert!(signed.starts_with(&base));
    qpdf_check(&signed, "signed-xref-stream.pdf");
    assert_intact(&signed, "", &["Signature1"]);
}

/// Is what follows the CMS in the last `/Contents` zeros only, as written where nothing encrypted
/// them?
fn contents_are_plain(signed: &[u8]) -> bool {
    let at = signed.windows(11).rposition(|w| w == b"/Contents <").unwrap() + 11;
    let hex = std::str::from_utf8(&signed[at..])
        .unwrap_or_else(|e| std::str::from_utf8(&signed[at..at + e.valid_up_to()]).unwrap());
    let hex = &hex[..hex.find('>').unwrap()];
    // A DER SEQUENCE with its length in two bytes.
    let length = usize::from_str_radix(&hex[4..8], 16).unwrap();
    hex.starts_with("3082") && hex[2 * (4 + length)..].bytes().all(|b| b == b'0')
}

#[test]
fn an_encrypted_document_is_signed_with_its_owner_password() {
    let details = SigningDetails { reason: Some("Agreed under lock".into()), ..details() };
    // RC4 with 40 and 128 bits, AES-128 (signed before) and AES-256.
    const AES_128: &str = "viewer-test-signed-encrypted.pdf";
    for (name, fields) in [
        ("viewer-test-encrypted.pdf", &["Signature1"][..]),
        ("viewer-test-password.pdf", &["Signature1"]),
        (AES_128, &["Signature1", "Signature2"]),
        ("viewer-test-password-aes256.pdf", &["Signature1"]),
    ] {
        let signed = sign(&file(name), "owner", &rsa(), PAGE_1, &details).unwrap_or_else(|e| panic!("{name}: {e}"));
        if name == AES_128 {
            // The fixture's own attached file has a wrong length.
            qpdf_check_but_with_password(&signed, name, "stream", "owner");
        } else {
            qpdf_check_with_password(&signed, name, "owner");
        }
        assert_intact(&signed, "owner", fields);
        assert!(contents_are_plain(&signed), "{name}");
        let reason = &signatures(&signed, "owner").pop().unwrap().reason;
        assert_eq!(reason.as_deref(), Some("Agreed under lock"), "{name}");
        let holds = |bytes: &[u8]| bytes.windows(17).any(|w| w == b"Agreed under lock");
        assert!(!holds(&signed), "{name}: the reason is encrypted");
        // qpdf's reading of it, too.
        assert!(name == AES_128 || qpdf_decrypted(&signed, "owner").is_none_or(|d| holds(&d)), "{name}");
    }
}

#[test]
fn signing_again_leaves_earlier_signatures_intact() {
    let base = file("viewer-test-signed-twice.pdf");
    let signed = signed(&base, "").unwrap();
    assert_intact(&signed, "", &["First", "Second", "Timestamp", "Signature1"]);
    let again = sign(&signed, "", &identity("test-signer-ec.p12"), PAGE_1, &details()).unwrap();
    qpdf_check(&again, "signed-again.pdf");
    assert_intact(&again, "", &["First", "Second", "Timestamp", "Signature1", "Signature2"]);
    assert_eq!(signatures(&again, "")[4].format.key.as_deref(), Some("ECDSA P-256"));
}

#[test]
fn a_certified_document_is_signed_where_its_level_allows_it() {
    let signed_copy = signed(&file("viewer-test-certified-comments.pdf"), "").unwrap();
    assert_intact(&signed_copy, "", &["Signature1", "Signature2"]);
    let certifying: Vec<bool> = signatures(&signed_copy, "").iter().map(|s| s.certifying).collect();
    assert_eq!(certifying, [true, false], "still the first one");
    let refused = signed(&file("viewer-test-certified.pdf"), "");
    assert_eq!(refused, Err(SignError::CantSign(CantSign::Certified)));
}

#[test]
fn a_document_with_usage_rights_is_signed_if_they_include_it() {
    let base = file("viewer-test-usage-rights.pdf");
    assert_eq!(signed(&base, ""), Err(SignError::CantSign(CantSign::UsageRights)));
    // Rights for signatures in place of those for comments (as long, so the offsets hold).
    let annots = b"/Annots [/Create /Delete /Modify /Copy /Import /Export]";
    let at = base.windows(annots.len()).position(|w| w == annots).unwrap();
    let rights = format!("{:<width$}", "/Signature [/Modify]", width = annots.len());
    let base = Arc::new([&base[..at], rights.as_bytes(), &base[at + annots.len()..]].concat());
    let signed = signed(&base, "").unwrap();
    qpdf_check(&signed, "signed-usage-rights.pdf");
    assert_intact(&signed, "", &["Signature1"]);
}

#[test]
fn what_a_save_would_write_is_signed_so_deleted_pages_are_gone() {
    const MARKER: &[u8] = b"PAGE-MARKER-2b9e";
    let holds = |bytes: &[u8]| bytes.windows(MARKER.len()).any(|w| w == MARKER);
    let edited = apply_edits(&file("viewer-test-removal.pdf"), &[Edit::DeletePages { pages: vec![1] }]).unwrap();
    assert!(holds(&edited), "in the revision before");
    let saved = save_and_sign(&edited, "", &rsa(), PAGE_1, &details()).unwrap();
    assert_eq!(saved.outcome, SaveOutcome::Compacted);
    assert!(!holds(&saved.bytes));
    qpdf_check(&saved.bytes, "signed-compacted.pdf");
    assert_intact(&saved.bytes, "", &["Signature1"]);
    assert_eq!(Document::open(saved.bytes).unwrap().page_count(), 2);

    let signed_before = file("viewer-test-signed.pdf");
    let saved = save_and_sign(&signed_before, "", &rsa(), PAGE_1, &details()).unwrap();
    assert_eq!(saved.outcome, SaveOutcome::Incremental);
    assert!(saved.bytes.starts_with(&signed_before));
}

#[test]
fn a_damaged_document_isnt_signed() {
    let mut bytes = file("viewer-test.pdf").to_vec();
    let at = bytes.windows(10).rposition(|w| w == b"startxref\n").unwrap() + 10;
    bytes[at] = b'9';
    bytes.truncate(at + 1);
    let bytes = Arc::new(bytes);
    assert!(Document::open(bytes.clone()).is_ok(), "opens, its cross-reference data rebuilt");
    let damaged = SignError::CantSign(CantSign::Damaged);
    assert_eq!(signed(&bytes, ""), Err(damaged.clone()));
    assert_eq!(save_and_sign(&bytes, "", &rsa(), PAGE_1, &details()).map(|s| s.bytes), Err(damaged));
    assert_eq!(pdfcore::prepare_save(&bytes).outcome, SaveOutcome::Damaged, "a save says so too");
}

#[test]
fn what_cant_be_signed_is_refused_with_its_reason() {
    let plain = file("viewer-test-comments.pdf");
    let nowhere = SignaturePlace::Invisible { page: 99 };
    assert_eq!(sign(&plain, "", &rsa(), nowhere, &details()), Err(SignError::NoSuchPage(99)));
    let before_1970 = LocalTime { time: UNIX_EPOCH - Duration::from_secs(1), utc_offset_minutes: 0 };
    let details_then = SigningDetails { time: before_1970, ..details() };
    assert_eq!(sign(&plain, "", &rsa(), PAGE_1, &details_then), Err(SignError::Time));
    let refused = |name, password| signed(&file(name), password).unwrap_err();
    assert_eq!(refused("viewer-test-encrypted.pdf", ""), SignError::CantSign(CantSign::Permissions));
    assert_eq!(refused("viewer-test-form.pdf", ""), SignError::CantSign(CantSign::DynamicForm));
    assert_eq!(refused("viewer-test-password.pdf", "wrong"), SignError::Open(pdfcore::OpenError::WrongPassword));
}

#[test]
fn signing_the_same_at_the_same_time_gives_the_same_file() {
    for name in ["viewer-test.pdf", "viewer-test-xref-stream.pdf", "viewer-test-password-aes256.pdf"] {
        assert_eq!(signed(&file(name), "owner"), signed(&file(name), "owner"), "{name}");
    }
}

/// An identity that counts how often it signs, and signs with `signature` if it's given.
struct Counting {
    identity: P12Identity,
    signed: Cell<usize>,
    signature: Option<Result<Vec<u8>, SigningError>>,
}

impl Counting {
    fn new(signature: Option<Result<Vec<u8>, SigningError>>) -> Counting {
        Counting { identity: identity("test-signer-ec.p12"), signed: Cell::new(0), signature }
    }
}

impl SigningIdentity for Counting {
    fn certificates(&self) -> &[Vec<u8>] {
        self.identity.certificates()
    }

    fn algorithm(&self) -> SigningAlgorithm {
        self.identity.algorithm()
    }

    fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SigningError> {
        self.signed.set(self.signed.get() + 1);
        self.signature.clone().unwrap_or_else(|| self.identity.sign(bytes))
    }
}

#[test]
fn the_identity_signs_once_and_not_at_all_if_the_document_cant_be_signed() {
    let counting = Counting::new(None);
    let signed = sign(&file("viewer-test.pdf"), "", &counting, PAGE_1, &details()).unwrap();
    assert_intact(&signed, "", &["Signature1"]);
    assert_eq!(counting.signed.get(), 1);
    sign(&file("viewer-test-certified.pdf"), "", &counting, PAGE_1, &details()).unwrap_err();
    assert_eq!(counting.signed.get(), 1);
}

#[test]
fn an_identity_that_fails_or_gives_too_long_a_signature_signs_nothing() {
    let base = file("viewer-test.pdf");
    let failed = SigningError("the card was taken out".into());
    let refused = sign(&base, "", &Counting::new(Some(Err(failed.clone()))), PAGE_1, &details());
    assert_eq!(refused, Err(SignError::Identity(failed)));
    let refused = sign(&base, "", &Counting::new(Some(Ok(vec![1; 73]))), PAGE_1, &details());
    assert!(matches!(refused, Err(SignError::Identity(_))), "{refused:?}");
    assert!(sign(&base, "", &Counting::new(Some(Ok(vec![1; 72]))), PAGE_1, &details()).is_ok(), "the longest one fits");
}
