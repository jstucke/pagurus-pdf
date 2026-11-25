//! Printing: `pages_to_print` cuts the chosen pages out of a document's bytes (as edits left
//! them) for the print service, and `Document::allows_printing` reads an encrypted document's
//! print permission.

// `&[1..=1]` is a list of one page range, as a print dialog returns them, not a range to collect.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;

use pdfcore::{Bytes, Document, PrintError, pages_to_print};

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
    let out = pages_to_print(&fixture(TABLE), &[2..=2, 0..=0, 2..=2]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(first_lines(&doc), ["Viewer Test Document", "Back to the first page."]);
    assert_eq!(doc.page_sizes(), [[612.0, 792.0], [792.0, 612.0]]);
}

/// The xref-stream fixture: compressed objects, and a second page that inherits `/Rotate 90`
/// from its own page tree node and `/MediaBox` and `/Resources` from the root.
const STREAM: &str = "viewer-test-xref-stream.pdf";

/// Runs `qpdf --check` on `pdf`: it must find no errors and no warnings. Skipped (with a note)
/// where qpdf isn't installed.
fn qpdf_check(pdf: &[u8], name: &str) {
    let dir = std::env::temp_dir().join(format!("pdfcore-print-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    let out = match std::process::Command::new("qpdf").arg("--check").arg(&path).output() {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("qpdf isn't installed: skipping its check of {name}");
            return;
        }
        Err(e) => panic!("running qpdf: {e}"),
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && !text.to_lowercase().contains("warning"), "qpdf --check {name}:\n{text}");
    std::fs::remove_file(path).ok();
}

#[test]
fn a_subset_of_either_xref_kind_passes_qpdf_check() {
    qpdf_check(&pages_to_print(&fixture(TABLE), &[1..=2]).unwrap(), "subset-table.pdf");
    qpdf_check(&pages_to_print(&fixture(STREAM), &[1..=1]).unwrap(), "subset-stream.pdf");
}

#[test]
fn a_page_that_inherits_its_rotation_keeps_it_alone() {
    let out = pages_to_print(&fixture(STREAM), &[1..=1]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(first_lines(&doc), ["The turned page inherits its rotation."]);
    assert_eq!(doc.page_sizes(), [[792.0, 612.0]]);
}

#[test]
fn pages_past_the_end_are_left_out() {
    let out = pages_to_print(&fixture(TABLE), &[1..=1, 2..=60]).unwrap();
    assert_eq!(first_lines(&Document::open(out).unwrap()), ["2 Second Page", "Back to the first page."]);
}

#[test]
fn ranges_wholly_past_the_end_leave_nothing_to_print() {
    let err = pages_to_print(&fixture(TABLE), &[49..=59, 3..=3]).unwrap_err();
    assert_eq!(err, PrintError::NothingToPrint { page_count: 3 });
    assert_eq!(err.to_string(), "Nothing to print: the document has 3 pages");
    assert_eq!(pages_to_print(&fixture(TABLE), &[]), Err(PrintError::NothingToPrint { page_count: 3 }));
}

#[test]
fn every_page_prints_the_bytes_unchanged() {
    let base = fixture(TABLE);
    assert!(Arc::ptr_eq(&pages_to_print(&base, &[2..=9, 0..=1]).unwrap(), &base));
}

/// The merge-source fixture: three pages, the second and third under a node of their own that
/// gives them a 400 x 500 `/MediaBox`, which the third overrides with 612 x 792.
const NESTED: &str = "viewer-test-merge-source.pdf";

#[test]
fn a_page_that_inherits_its_media_box_from_a_node_keeps_it() {
    let out = pages_to_print(&fixture(NESTED), &[1..=1]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(first_lines(&doc), ["Merge source page two."]);
    assert_eq!(doc.page_sizes(), [[400.0, 500.0]]);
    qpdf_check(&out, "subset-nested.pdf");
}

/// Encrypted with an owner password only (opens with the empty user password); allows printing.
const ENCRYPTED: &str = "viewer-test-encrypted.pdf";

#[test]
fn an_encrypted_document_that_allows_printing_prints_its_chosen_pages_still_encrypted() {
    let base = fixture(ENCRYPTED);
    let out = pages_to_print(&base, &[1..=1]).unwrap();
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
    assert!(!allows("viewer-test-encrypted-no-print.pdf"), "/P -48: bit 3 clear");
}

#[test]
fn a_subset_of_an_encrypted_document_keeps_its_print_permission() {
    let out = pages_to_print(&fixture("viewer-test-encrypted-no-print.pdf"), &[0..=0]).unwrap();
    assert!(!Document::open(out).unwrap().allows_printing());
}
