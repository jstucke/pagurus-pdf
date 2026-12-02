//! Printing: `pages_to_print` cuts the chosen pages out of a document's bytes (as edits left
//! them) for the print service, and `Document::allows_printing` reads an encrypted document's
//! print permission.

// `&[1..=1]` is a list of one page range, as a print dialog returns them, not a range to collect.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;

mod common;

use common::{qpdf_check, qpdf_check_but};
use pdfcore::{Bytes, Document, Edit, PrintError, apply_edits, pages_to_print};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The main fixture: an xref table, three pages (612 x 792, 612 x 792 cropped to 512 x 692,
/// and 792 x 612 by `/Rotate 90`).
const TABLE: &str = "viewer-test.pdf";

/// Each page's first line of text, as `doc` reads it.
fn first_lines(doc: &Document) -> Vec<String> {
    (0..doc.page_count()).map(|p| doc.text(p).text().lines().next().unwrap_or_default().to_string()).collect()
}

#[test]
fn the_chosen_pages_print_in_document_order_each_once() {
    let out = pages_to_print(&fixture(TABLE), "", &[2..=2, 0..=0, 2..=2]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(first_lines(&doc), ["Viewer Test Document", "Back to the first page."]);
    assert_eq!(doc.page_sizes(), [[612.0, 792.0], [792.0, 612.0]]);
}

/// The xref-stream fixture: compressed objects, and a second page that inherits `/Rotate 90`
/// from its own page tree node and `/MediaBox` and `/Resources` from the root.
const STREAM: &str = "viewer-test-xref-stream.pdf";

#[test]
fn a_subset_of_either_xref_kind_passes_qpdf_check() {
    qpdf_check(&pages_to_print(&fixture(TABLE), "", &[1..=2]).unwrap(), "subset-table.pdf");
    qpdf_check(&pages_to_print(&fixture(STREAM), "", &[1..=1]).unwrap(), "subset-stream.pdf");
}

#[test]
fn a_page_that_inherits_its_rotation_keeps_it_alone() {
    let out = pages_to_print(&fixture(STREAM), "", &[1..=1]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(first_lines(&doc), ["The turned page inherits its rotation."]);
    assert_eq!(doc.page_sizes(), [[792.0, 612.0]]);
}

#[test]
fn pages_past_the_end_are_left_out() {
    let out = pages_to_print(&fixture(TABLE), "", &[1..=1, 2..=60]).unwrap();
    assert_eq!(first_lines(&Document::open(out).unwrap()), ["2 Second Page", "Back to the first page."]);
}

#[test]
fn ranges_wholly_past_the_end_leave_nothing_to_print() {
    let err = pages_to_print(&fixture(TABLE), "", &[49..=59, 3..=3]).unwrap_err();
    assert_eq!(err, PrintError::NothingToPrint { page_count: 3 });
    assert_eq!(err.to_string(), "Nothing to print: the document has 3 pages");
    assert_eq!(pages_to_print(&fixture(TABLE), "", &[]), Err(PrintError::NothingToPrint { page_count: 3 }));
}

#[test]
fn every_page_prints_the_bytes_unchanged() {
    for name in [TABLE, STREAM] {
        let base = fixture(name);
        assert!(Arc::ptr_eq(&pages_to_print(&base, "", &[1..=9, 0..=1]).unwrap(), &base), "{name}");
    }
}

#[test]
fn an_xref_stream_document_leaves_out_pages_past_the_end_and_may_have_nothing_left() {
    let out = pages_to_print(&fixture(STREAM), "", &[1..=5]).unwrap();
    assert_eq!(first_lines(&Document::open(out).unwrap()), ["The turned page inherits its rotation."]);
    assert_eq!(pages_to_print(&fixture(STREAM), "", &[2..=3]), Err(PrintError::NothingToPrint { page_count: 2 }));
}

/// The merge-source fixture: three pages, the second and third under a node of their own that
/// gives them a 400 x 500 `/MediaBox`, which the third overrides with 612 x 792.
const NESTED: &str = "viewer-test-merge-source.pdf";

#[test]
fn a_page_that_inherits_its_media_box_from_a_node_keeps_it() {
    let out = pages_to_print(&fixture(NESTED), "", &[1..=1]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(first_lines(&doc), ["Merge source page two."]);
    assert_eq!(doc.page_sizes(), [[400.0, 500.0]]);
    qpdf_check(&out, "subset-nested.pdf");
}

/// Encrypted with an owner password only (opens with the empty user password); allows printing.
const ENCRYPTED: &str = "viewer-test-encrypted.pdf";

/// The same, but forbidding printing too (`/P -48`).
const NO_PRINT: &str = "viewer-test-encrypted-no-print.pdf";

#[test]
fn an_encrypted_document_that_allows_printing_prints_its_chosen_pages_still_encrypted() {
    let base = fixture(ENCRYPTED);
    let out = pages_to_print(&base, "", &[1..=1]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(first_lines(&doc), ["The second page, turned sideways."]);
    assert_eq!(doc.attached_file_data(0).as_deref(), Some(b"Kept under lock.".as_slice()), "decrypts as before");
    assert_eq!(doc.restrictions(), Document::open(base).unwrap().restrictions());
    qpdf_check(&out, "subset-encrypted.pdf");
}

#[test]
fn only_an_encrypted_document_whose_permissions_say_so_forbids_printing() {
    let allows = |name| Document::open(fixture(name)).unwrap().allows_printing();
    assert!(allows(TABLE), "not encrypted");
    assert!(allows(STREAM), "not encrypted, xref stream");
    assert!(allows(ENCRYPTED), "/P -44: bit 3 set");
    assert!(!allows(NO_PRINT), "/P -48: bit 3 clear");
}

#[test]
fn a_subset_of_an_encrypted_document_keeps_its_print_permission() {
    let out = pages_to_print(&fixture(NO_PRINT), "", &[0..=0]).unwrap();
    assert!(!Document::open(out).unwrap().allows_printing());
}

#[test]
fn an_encrypted_document_without_a_file_identifier_still_decrypts_once_cut() {
    // Its key comes from an empty identifier; a new one in the update would change it.
    let out = pages_to_print(&fixture("viewer-test-encrypted-no-id.pdf"), "", &[1..=1]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(first_lines(&doc), ["The second page, turned sideways."]);
    assert_eq!(doc.attached_file_data(0).as_deref(), Some(b"Kept under lock.".as_slice()));
    qpdf_check_but(&out, "subset-encrypted-no-id.pdf", Some("invalid /ID in trailer dictionary"));
}

/// `name`'s bytes with `startxref` pointing past the end: hayro rebuilds the cross-reference
/// data and opens it anyway.
fn with_damaged_xref_offset(name: &str) -> Bytes {
    let mut bytes = fixture(name).to_vec();
    let mut at = bytes.windows(10).rposition(|w| w == b"startxref\n").expect("startxref") + 10;
    while bytes[at].is_ascii_digit() {
        bytes[at] = b'9';
        at += 1;
    }
    Arc::new(bytes)
}

#[test]
fn a_damaged_encrypted_document_whose_permissions_cant_be_read_doesnt_print() {
    for name in [ENCRYPTED, NO_PRINT] {
        let bytes = with_damaged_xref_offset(name);
        assert!(!Document::open(bytes.clone()).unwrap().allows_printing(), "{name}");
        assert_eq!(pages_to_print(&bytes, "", &[0..=0]), Err(PrintError::Damaged), "{name}");
    }
}

#[test]
fn pages_under_the_same_node_as_a_left_out_one_keep_what_they_inherit() {
    // Page 3 shares page 2's node, which gives a 400 x 500 media box; page 3 overrides it.
    let out = pages_to_print(&fixture(NESTED), "", &[0..=0, 2..=2]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(first_lines(&doc), ["Merge source page one.", "Merge source page three: the chapter."]);
    assert_eq!(doc.page_sizes(), [[612.0, 792.0], [612.0, 792.0]]);
    qpdf_check(&out, "subset-nested-apart.pdf");
}

#[test]
fn unsaved_edits_print_as_they_show() {
    // Page 1 turned, then the turned page and page 3 chosen.
    let edited = apply_edits(&fixture(TABLE), &[Edit::RotatePages { pages: vec![0], delta_deg: 90 }]).unwrap();
    let out = pages_to_print(&edited, "", &[0..=0, 2..=2]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert!(doc.text(0).text().contains("Viewer Test Document"));
    assert_eq!(first_lines(&doc)[1], "Back to the first page.");
    assert_eq!(doc.page_sizes(), [[792.0, 612.0], [792.0, 612.0]]);
    qpdf_check(&out, "subset-edited.pdf");
}

#[test]
fn a_one_page_document_and_a_backwards_range_have_nothing_to_print() {
    let err = pages_to_print(&fixture("viewer-test-outline-open.pdf"), "", &[1..=1]).unwrap_err();
    assert_eq!(err.to_string(), "Nothing to print: the document has 1 page");
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 2..=1;
    assert_eq!(pages_to_print(&fixture(TABLE), "", &[backwards]), Err(PrintError::NothingToPrint { page_count: 3 }));
}

/// Needs a password (user password `user`, owner password `owner`); forbids printing. 128-bit RC4
/// and AES-256.
const PROTECTED: [&str; 2] = ["viewer-test-password.pdf", "viewer-test-password-aes256.pdf"];

/// Every page, as a print dialog's "all pages" asks for.
const ALL: [std::ops::RangeInclusive<usize>; 1] = [0..=usize::MAX];

/// Is the file in `bytes` encrypted? The decrypted copy must not name any encryption.
fn names_encryption(bytes: &[u8]) -> bool {
    holds(bytes, "/Encrypt")
}

#[test]
fn the_owner_password_prints_a_decrypted_copy_of_a_document_the_print_service_couldnt_open() {
    for name in [PROTECTED[0], PROTECTED[1], NO_PRINT] {
        let base = fixture(name);
        let original = Document::open_with_password(base.clone(), "owner").unwrap();
        let out = pages_to_print(&base, "owner", &ALL).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!names_encryption(&out), "{name}");
        let doc = Document::open(out.clone()).unwrap_or_else(|e| panic!("{name} without a password: {e}"));
        assert!(doc.allows_printing(), "{name}");
        assert_eq!(doc.page_sizes(), original.page_sizes(), "{name}");
        for page in 0..2 {
            assert_eq!(doc.text(page).text(), original.text(page).text(), "{name}");
        }
        assert!(doc.attached_files().is_empty(), "{name}: printing doesn't need them");
        qpdf_check(&out, &format!("decrypted-{name}"));
    }
}

/// Does `bytes` hold the text `needle`?
fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn a_decrypted_copy_holds_only_the_chosen_pages() {
    for name in PROTECTED {
        // The fixtures' content streams aren't compressed, so decrypted text shows in the bytes.
        let all = pages_to_print(&fixture(name), "owner", &ALL).unwrap();
        assert!(holds(&all, "first of two pages") && holds(&all, "turned sideways"), "{name}");
        let out = pages_to_print(&fixture(name), "owner", &[1..=1]).unwrap();
        assert!(!holds(&out, "first of two pages"), "{name}: page 1 is gone");
        assert_eq!(first_lines(&Document::open(out.clone()).unwrap()), ["The second page, turned sideways."], "{name}");
        qpdf_check(&out, &format!("decrypted-subset-{name}"));
    }
}

#[test]
fn without_the_owner_password_a_document_that_forbids_printing_is_never_decrypted() {
    for (name, password) in [
        (PROTECTED[0], "user"),
        (PROTECTED[1], "user"),
        (NO_PRINT, ""),
        (NO_PRINT, "wrong"),
        ("viewer-test-encrypted-empty-owner.pdf", ""),
    ] {
        for ranges in [ALL, [0..=0]] {
            let out = pages_to_print(&fixture(name), password, &ranges).unwrap();
            assert!(names_encryption(&out), "{name} with {password:?}");
        }
    }
    let wrong = pages_to_print(&fixture(PROTECTED[0]), "wrong", &ALL);
    assert_eq!(wrong, Err(PrintError::Open(pdfcore::OpenError::WrongPassword)));
}

/// Needs a password as [`PROTECTED`] do (AES-256), but allows printing. Page 1's text is also in a
/// form, a structure tree, an outline and more, marked `FIRST`; page 2's is marked `SECOND`.
const FORM: &str = "viewer-test-password-form.pdf";

#[test]
fn the_user_password_prints_a_decrypted_copy_if_the_permissions_allow_printing() {
    let out = pages_to_print(&fixture(FORM), "user", &ALL).unwrap();
    assert!(!names_encryption(&out));
    assert_eq!(Document::open(out).unwrap().page_count(), 2);
}

#[test]
fn a_decrypted_copy_holds_nothing_of_the_other_pages_in_the_form_or_the_documents_other_parts() {
    let out = pages_to_print(&fixture(FORM), "user", &[1..=1]).unwrap();
    let text = String::from_utf8_lossy(&out);
    let left: Vec<&str> = text.lines().filter(|l| l.contains("FIRST")).collect();
    assert!(left.is_empty(), "{left:#?}");
    qpdf_check(&out, "decrypted-form.pdf");
}

#[test]
fn a_decrypted_copy_keeps_the_chosen_pages_form_fields() {
    let out = pages_to_print(&fixture(FORM), "user", &[1..=1]).unwrap();
    for kept in ["(SECOND field)", "(SECOND answer) Tj", "(SHARED answer)", "(/F3 11 Tf 0 g)", "/Fields"] {
        assert!(holds(&out, kept), "{kept}");
    }
    let all = pages_to_print(&fixture(FORM), "user", &ALL).unwrap();
    for kept in ["(FIRST answer) Tj", "(FIRST field)", "(FIRST widget)", "(SECOND field)"] {
        assert!(holds(&all, kept), "{kept}");
    }
}

#[test]
fn an_encrypted_document_the_print_service_can_print_is_handed_over_as_it_is() {
    let base = fixture(ENCRYPTED);
    for password in ["", "owner"] {
        assert!(Arc::ptr_eq(&pages_to_print(&base, password, &ALL).unwrap(), &base), "{password:?}");
    }
}

#[test]
fn a_document_too_damaged_to_decrypt_for_printing_says_so() {
    for name in [PROTECTED[0], PROTECTED[1], NO_PRINT] {
        for ranges in [ALL, [0..=0]] {
            let err = pages_to_print(&with_damaged_xref_offset(name), "owner", &ranges).unwrap_err();
            assert_eq!(err.to_string(), "This encrypted PDF is too damaged to print.", "{name}");
        }
    }
}

/// The AES-256 fixture with page 1's content stream replaced, in an incremental update, by
/// `content`, unencrypted, whose dictionary has `entries` (the `/Crypt` filter that says so).
fn with_unencrypted_content(entries: &str, content: &str) -> Bytes {
    let mut bytes = fixture(PROTECTED[1]).to_vec();
    let text = String::from_utf8_lossy(&bytes);
    let prev: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
    let at = bytes.len();
    let object = format!("5 0 obj\n<< {entries} /Length {} >>\nstream\n{content}\nendstream\nendobj\n", content.len());
    let xref = at + object.len();
    bytes.extend_from_slice(object.as_bytes());
    let id = "[(PagurusEncrypted) (PagurusEncrypted)]";
    bytes.extend_from_slice(
        format!(
            "xref\n5 1\n{at:010} 00000 n\r\ntrailer\n<< /Size 12 /Root 1 0 R /Encrypt 11 0 R /ID {id} /Prev {prev} >>\n\
             startxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    Arc::new(bytes)
}

#[test]
fn a_stream_with_a_crypt_filter_loses_it_in_the_decrypted_copy() {
    let content = "BT /F2 12 Tf 72 700 Td (Never encrypted) Tj ET";
    let hex: String = content.bytes().map(|b| format!("{b:02x}")).chain([">".into()]).collect();
    let alone = ("/Filter /Crypt /DecodeParms << /Type /CryptFilterDecodeParms /Name /Identity >>", content);
    let first = ("/Filter [/Crypt /ASCIIHexDecode] /DecodeParms [<< /Name /Identity >> null]", hex.as_str());
    for (entries, data) in [alone, first] {
        let base = with_unencrypted_content(entries, data);
        let original = Document::open_with_password(base.clone(), "owner").unwrap();
        assert_eq!(original.text(0).text().trim_end(), "Never encrypted", "{entries}: the test's file");
        let out = pages_to_print(&base, "owner", &ALL).unwrap();
        assert!(!holds(&out, "/Crypt"), "{entries}");
        assert_eq!(Document::open(out.clone()).unwrap().text(0).text().trim_end(), "Never encrypted", "{entries}");
        qpdf_check(&out, "decrypted-crypt-filter.pdf");
    }
}
