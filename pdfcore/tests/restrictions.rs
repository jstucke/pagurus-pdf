//! What a document allows to change ([`EditRestrictions`]): encrypted documents only filling
//! in forms, where their permissions allow it, certified ones (a DocMDP signature) no page
//! changes and comments only at `/P 3`, approval signed ones anything, flagged so a save can say
//! readers will see the change, and ones with usage rights anything, unflagged.

use std::sync::Arc;

use pdfcore::{Bytes, Document, Edit, EditError, EditRestrictions, NewFile, apply_edits};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

fn restrictions(bytes: Bytes) -> EditRestrictions {
    Document::open(bytes).expect("opens").restrictions()
}

#[test]
fn a_plain_document_allows_every_change() {
    for name in ["viewer-test.pdf", "viewer-test-xref-stream.pdf", "viewer-test-comments.pdf"] {
        let r = restrictions(fixture(name));
        assert_eq!(r, EditRestrictions::None, "{name}");
        assert!(r.can_edit_pages() && r.can_edit_comments() && !r.has_approval_signature(), "{name}");
    }
}

#[test]
fn a_document_encrypted_with_an_empty_user_password_opens_but_allows_no_changes() {
    let doc = Document::open(fixture("viewer-test-encrypted.pdf")).expect("opens with the empty password");
    assert!(doc.text(0).text().contains("Encrypted, no user password"), "and decrypts");
    let r = doc.restrictions();
    assert_eq!(r, EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false });
    assert!(!r.can_edit_pages());
    assert!(!r.can_edit_comments());
}

#[test]
fn a_certifying_signature_allowing_no_changes_allows_neither_page_changes_nor_comments() {
    let r = restrictions(fixture("viewer-test-certified.pdf"));
    assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 1 });
    assert!(!r.can_edit_pages());
    assert!(!r.can_edit_comments());
}

#[test]
fn a_certifying_signature_allowing_comments_allows_comments_but_not_page_changes() {
    let r = restrictions(fixture("viewer-test-certified-comments.pdf"));
    assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 3 });
    assert!(!r.can_edit_pages());
    assert!(r.can_edit_comments());
}

#[test]
fn a_certifying_signature_without_a_level_allows_form_filling_only() {
    // The same file with its `/P 1` blanked out (same length, so the offsets hold).
    let mut bytes = fixture("viewer-test-certified.pdf").to_vec();
    let at = bytes.windows(5).position(|w| w == b"/P 1 ").expect("the level");
    bytes[at..at + 4].copy_from_slice(b"    ");
    let r = restrictions(Arc::new(bytes));
    assert_eq!(r, EditRestrictions::CertifiedDocMdp { p: 2 });
    assert!(!r.can_edit_pages());
    assert!(!r.can_edit_comments());
}

#[test]
fn an_approval_signature_allows_every_change_but_is_flagged() {
    let r = restrictions(fixture("viewer-test-signed.pdf"));
    assert_eq!(r, EditRestrictions::HasApprovalSignature);
    assert!(r.can_edit_pages());
    assert!(r.can_edit_comments());
    assert!(r.has_approval_signature());
}

#[test]
fn usage_rights_allow_every_change_and_arent_flagged_as_a_signature() {
    let r = restrictions(fixture("viewer-test-usage-rights.pdf"));
    assert_eq!(r, EditRestrictions::UsageRights);
    assert!(r.can_edit_pages() && r.can_edit_attached_files() && r.can_edit_comments());
    assert!(!r.has_approval_signature());
}

#[test]
fn usage_rights_stay_after_edits_that_rewrite_the_catalog() {
    let edits = [
        Edit::AttachFiles { files: vec![NewFile::new("notes.txt", b"Filled in.", None)] },
        Edit::DeletePages { pages: vec![1] },
    ];
    let edited = apply_edits(&fixture("viewer-test-usage-rights.pdf"), &edits).expect("edits apply");
    assert_eq!(restrictions(edited), EditRestrictions::UsageRights);
}

#[test]
fn an_encrypted_document_whose_xref_offset_is_damaged_still_reads_as_encrypted() {
    // `startxref` pointing past the end: hayro rebuilds the cross-reference data and opens it
    // anyway.
    let mut bytes = fixture("viewer-test-encrypted.pdf").to_vec();
    let mut at = bytes.windows(10).rposition(|w| w == b"startxref\n").expect("startxref") + 10;
    while bytes[at].is_ascii_digit() {
        bytes[at] = b'9';
        at += 1;
    }
    let doc = Document::open(Arc::new(bytes)).expect("opens");
    assert!(doc.text(0).text().contains("Encrypted, no user password"), "and decrypts");
    assert_eq!(
        doc.restrictions(),
        EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false }
    );
}

#[test]
fn a_trailer_with_a_null_encrypt_entry_isnt_encrypted() {
    // `/Encrypt null` added to the trailer, after the xref table, so no offset moves.
    let bytes = fixture("viewer-test.pdf").to_vec();
    let at = bytes.windows(11).rposition(|w| w == b"/Root 1 0 R").expect("the trailer's /Root") + 11;
    let bytes = Arc::new([&bytes[..at], b" /Encrypt null", &bytes[at..]].concat());
    assert_eq!(restrictions(bytes.clone()), EditRestrictions::None);
    assert!(apply_edits(&bytes, &[Edit::RotatePages { pages: vec![0], delta_deg: 90 }]).is_ok(), "and it can change");
}

#[test]
fn a_linearized_encrypted_document_with_a_damaged_xref_offset_reads_as_encrypted() {
    // Its first-page trailer names `/Encrypt`; the last one, at the end, doesn't. Made by qpdf,
    // where it's installed.
    let dir = std::env::temp_dir().join(format!("pdfcore-restrictions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("encrypted.pdf"), dir.join("linearized.pdf"));
    std::fs::write(&src, fixture("viewer-test-encrypted.pdf").as_slice()).unwrap();
    match std::process::Command::new("qpdf").arg("--linearize").arg(&src).arg(&out).status() {
        Ok(s) => assert!(s.success(), "qpdf --linearize"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return eprintln!("qpdf isn't installed: skipping"),
        Err(e) => panic!("running qpdf: {e}"),
    }
    let mut bytes = std::fs::read(&out).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let mut at = bytes.windows(10).rposition(|w| w == b"startxref\n").expect("startxref") + 10;
    while bytes[at].is_ascii_digit() {
        bytes[at] = b'9';
        at += 1;
    }
    assert_eq!(
        restrictions(Arc::new(bytes)),
        EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false }
    );
}

#[test]
fn edits_to_an_encrypted_document_are_refused() {
    let edit = Edit::RotatePages { pages: vec![0], delta_deg: 90 };
    assert_eq!(apply_edits(&fixture("viewer-test-encrypted.pdf"), &[edit]), Err(EditError::Encrypted));
}

#[test]
fn an_encrypted_document_whose_permissions_allow_filling_in_forms_takes_only_that_and_files_where_allowed() {
    // Bits 9 and 4 of `/P` (with an empty user password), bit 6, and none but with the owner
    // password, which allows files too.
    for (name, password, attach_files) in [
        ("viewer-test-form-encrypted.pdf", "", true),
        ("viewer-test-form-encrypted-aes256.pdf", "user", false),
        ("viewer-test-form-encrypted-rc4.pdf", "owner", true),
    ] {
        let doc = Document::open_with_password(fixture(name), password).unwrap();
        let r = doc.restrictions();
        assert_eq!(r, EditRestrictions::Encrypted { fill_forms: true, attach_files, approval_signed: false }, "{name}");
        assert!(r.can_fill_forms(), "{name}");
        assert!(!r.can_edit_pages() && !r.can_edit_comments(), "{name}");
    }
}

#[test]
fn an_encrypted_document_whose_permissions_forbid_filling_in_forms_takes_nothing() {
    let doc = Document::open_with_password(fixture("viewer-test-form-encrypted-rc4.pdf"), "user").unwrap();
    assert_eq!(
        doc.restrictions(),
        EditRestrictions::Encrypted { fill_forms: false, attach_files: false, approval_signed: false }
    );
    assert!(!doc.restrictions().can_fill_forms());
}
