//! Opening encrypted documents with a password: `Document::open_with_password`, the errors that
//! tell a missing password from a wrong one, and what the owner password lifts.

use std::sync::Arc;

use pdfcore::{
    Bytes, Document, Edit, EditError, EditRestrictions, OpenError, SaveOutcome, apply_edits, prepare_save,
    source_page_count,
};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The password-protected fixtures (user password `user`, owner password `owner`, printing
/// forbidden), each with its title: 128-bit RC4 (revision 3) and AES-256 (revision 6).
const PROTECTED: [(&str, &str); 2] = [
    ("viewer-test-password.pdf", "Password-protected, RC4"),
    ("viewer-test-password-aes256.pdf", "Password-protected, AES-256"),
];

#[test]
fn a_password_protected_document_opens_with_its_user_or_owner_password() {
    for (name, title) in PROTECTED {
        for password in ["user", "owner"] {
            let doc = Document::open_with_password(fixture(name), password)
                .unwrap_or_else(|e| panic!("{name} with {password}: {e}"));
            assert_eq!(doc.page_sizes(), [[612.0, 792.0], [792.0, 612.0]], "{name}");
            assert_eq!(doc.text(0).text().trim_end(), format!("{title}\n\nThe first of two pages."), "{name}");
            assert_eq!(doc.text(1).text().trim_end(), "The second page, turned sideways.", "{name}");
            // Files may change only with the owner password: bit 4 of `/P` is clear.
            let attach_files = password == "owner";
            assert_eq!(
                doc.restrictions(),
                EditRestrictions::Encrypted { fill_forms: true, attach_files, approval_signed: false },
                "{name}: bit 9 of /P"
            );
            assert_eq!(doc.attached_files()[0].name, "notes.txt", "{name}: strings decrypt");
            assert_eq!(doc.attached_file_data(0).as_deref(), Some(b"Kept under lock.".as_slice()), "{name}");
        }
    }
}

/// Why `bytes` doesn't open with `password`.
fn refusal(bytes: Bytes, password: &str) -> OpenError {
    Document::open_with_password(bytes, password).err().expect("doesn't open")
}

#[test]
fn a_missing_password_is_told_from_a_wrong_one() {
    for (name, _) in PROTECTED {
        assert_eq!(Document::open(fixture(name)).err(), Some(OpenError::PasswordRequired), "{name}");
        assert_eq!(refusal(fixture(name), ""), OpenError::PasswordRequired, "{name}");
        assert_eq!(refusal(fixture(name), "User"), OpenError::WrongPassword, "{name}");
    }
}

/// `name`'s bytes with the first `from` replaced by `to`, as long, so the offsets hold.
fn patched(name: &str, from: &str, to: &str) -> Bytes {
    assert_eq!(from.len(), to.len());
    let mut bytes = fixture(name).to_vec();
    let at = bytes.windows(from.len()).position(|w| w == from.as_bytes()).expect(from);
    bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
    Arc::new(bytes)
}

#[test]
fn an_encryption_that_isnt_supported_says_so_whatever_the_password() {
    let other_handler = patched("viewer-test-password.pdf", "/Filter /Standard", "/Filter /Pagurus_");
    let no_owner_entry = patched("viewer-test-password.pdf", "/O <", "/X <");
    for bytes in [other_handler, no_owner_entry] {
        for password in ["", "user"] {
            let e = refusal(bytes.clone(), password);
            assert_eq!(e, OpenError::UnsupportedEncryption);
            assert_eq!(e.to_string(), "This PDF uses an encryption that isn't supported.");
        }
    }
}

#[test]
fn a_password_protected_document_is_neither_edited_nor_inserted_and_is_saved_as_given() {
    for (name, _) in PROTECTED {
        let base = fixture(name);
        let edit = Edit::RotatePages { pages: vec![0], delta_deg: 90 };
        assert_eq!(apply_edits(&base, &[edit]), Err(EditError::Encrypted), "{name}");
        let saved = prepare_save(&base);
        assert_eq!(saved.outcome, SaveOutcome::Incremental, "{name}");
        assert!(Arc::ptr_eq(&saved.bytes, &base), "{name}");
        assert_eq!(source_page_count(&base), Err(EditError::SourceEncrypted), "{name}");
    }
}

/// Encrypted, but opening without a password.
const OPEN_ENCRYPTED: [&str; 4] = [
    "viewer-test-encrypted.pdf",
    "viewer-test-encrypted-no-print.pdf",
    "viewer-test-encrypted-no-id.pdf",
    "viewer-test-encrypted-empty-owner.pdf",
];

#[test]
fn only_a_document_that_needs_a_password_to_open_is_password_protected() {
    let protected =
        |name, password| Document::open_with_password(fixture(name), password).expect("opens").is_password_protected();
    for (name, _) in PROTECTED {
        assert!(protected(name, "user") && protected(name, "owner"), "{name}");
    }
    for name in OPEN_ENCRYPTED {
        for password in ["", "owner", "wrong"] {
            assert!(!protected(name, password), "{name} with {password:?}");
        }
    }
    assert!(!protected("viewer-test.pdf", "") && !protected("viewer-test.pdf", "user"), "not encrypted");
}

/// May `name` be printed, opened with `password`?
fn allows_printing(name: &str, password: &str) -> bool {
    Document::open_with_password(fixture(name), password).expect("opens").allows_printing()
}

#[test]
fn the_owner_password_lifts_the_print_permission_and_the_user_password_doesnt() {
    for (name, _) in PROTECTED {
        assert!(!allows_printing(name, "user"), "{name}");
        assert!(allows_printing(name, "owner"), "{name}");
    }
    let no_print = "viewer-test-encrypted-no-print.pdf";
    assert!(!allows_printing(no_print, ""));
    assert!(!allows_printing(no_print, "wrong"), "opens with the empty user password");
    assert!(allows_printing(no_print, "owner"));
}

#[test]
fn an_empty_owner_password_doesnt_lift_the_print_permission() {
    for password in ["", "wrong"] {
        assert!(!allows_printing("viewer-test-encrypted-empty-owner.pdf", password), "{password:?}");
    }
}

/// `name`'s bytes with `startxref` pointing past the end: hayro rebuilds the cross-reference data.
fn with_damaged_xref_offset(name: &str) -> Bytes {
    let mut bytes = fixture(name).to_vec();
    let at = bytes.windows(10).rposition(|w| w == b"startxref\n").expect("startxref") + 10;
    bytes[at..].iter_mut().take_while(|b| b.is_ascii_digit()).for_each(|b| *b = b'9');
    Arc::new(bytes)
}

#[test]
fn the_owner_password_lifts_the_print_permission_of_a_damaged_document_too() {
    // Its permissions can't be read.
    let bytes = with_damaged_xref_offset("viewer-test-encrypted-no-print.pdf");
    let allows = |password| Document::open_with_password(bytes.clone(), password).expect("opens").allows_printing();
    assert!(!allows("") && !allows("wrong"));
    assert!(allows("owner"));
}

#[test]
fn a_damaged_password_protected_document_asks_for_its_password_too() {
    for (name, _) in PROTECTED {
        let bytes = with_damaged_xref_offset(name);
        assert_eq!(refusal(bytes.clone(), ""), OpenError::PasswordRequired, "{name}");
        assert_eq!(refusal(bytes.clone(), "wrong"), OpenError::WrongPassword, "{name}");
        for password in ["user", "owner"] {
            let doc = Document::open_with_password(bytes.clone(), password).expect("opens");
            assert!(doc.is_password_protected(), "{name} with {password}");
        }
        assert_eq!(source_page_count(&bytes), Err(EditError::SourceEncrypted), "{name}");
    }
}
