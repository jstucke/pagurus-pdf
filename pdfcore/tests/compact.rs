//! What a save writes ([`prepare_save`]): for a document that's neither signed, certified,
//! encrypted nor carries usage rights, the compacted rewrite (ADR 0007): only what the document
//! still uses, renumbered, as one revision, which opens as the document it came from; for the
//! others, and for one the rewrite fails on, the bytes as given.

use std::sync::Arc;

mod common;

use common::qpdf_check;
use pdfcore::{Bytes, Document, Edit, SaveOutcome, apply_edits, prepare_save};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// What a save of `bytes` writes, which is their compacted rewrite.
fn compacted(bytes: &Bytes) -> Bytes {
    let saved = prepare_save(bytes);
    assert_eq!(saved.outcome, SaveOutcome::Compacted);
    saved.bytes
}

/// Asserts that a save of `bytes` writes them as given, for `outcome`'s reason.
#[track_caller]
fn assert_saved_as_given(bytes: &Bytes, outcome: SaveOutcome) {
    let saved = prepare_save(bytes);
    assert_eq!(saved.outcome, outcome);
    assert!(Arc::ptr_eq(&saved.bytes, bytes), "the bytes as given");
}

/// Three pages; page 2's text, a note on page 1 and the attached file `secret.txt` each hold a
/// marker, and an object nothing names holds one too.
const REMOVAL: &str = "viewer-test-removal.pdf";
/// The same, with its dictionaries in an object stream and an xref stream.
const REMOVAL_XREF_STREAM: &str = "viewer-test-removal-xref-stream.pdf";
/// Both removal documents, one per xref kind.
const REMOVALS: [&str; 2] = [REMOVAL, REMOVAL_XREF_STREAM];
const PAGE_MARKER: &str = "PAGE-MARKER-2b9e";
const COMMENT_MARKER: &str = "COMMENT-MARKER-5c1d";
const FILE_MARKER: &str = "FILE-MARKER-8a4f";
const ORPHAN_MARKER: &str = "ORPHAN-MARKER-3e7a";

/// Does `bytes` hold `marker`, as it is or in a Flate-compressed stream?
fn holds(bytes: &[u8], marker: &str) -> bool {
    let found = |b: &[u8]| b.windows(marker.len()).any(|w| w == marker.as_bytes());
    found(bytes)
        || streams(bytes).any(|data| miniz_oxide::inflate::decompress_to_vec_zlib(data).is_ok_and(|d| found(&d)))
}

/// The data of each stream in `bytes`, roughly: from each `stream` keyword to the next
/// `endstream`.
fn streams(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let start = rest.windows(7).position(|w| w == b"stream\n" || w == b"stream\r")?;
        let data = &rest[start + 7..];
        // `stream` and then CR LF, or LF only.
        let data = if rest[start + 6] == b'\r' { data.strip_prefix(b"\n").unwrap_or(data) } else { data };
        let end = data.windows(9).position(|w| w == b"endstream")?;
        rest = &data[end + 9..];
        Some(&data[..end])
    })
}

/// The text of `bytes`' last xref section and what follows it: the table and trailer, or the
/// xref stream.
fn last_xref_section(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let at = text.rfind("startxref").unwrap();
    let offset: usize = text[at + 9..].split_whitespace().next().unwrap().parse().unwrap();
    String::from_utf8_lossy(&bytes[offset..]).into_owned()
}

#[test]
fn compacting_drops_an_object_nothing_names_and_keeps_the_rest() {
    for name in REMOVALS {
        let base = fixture(name);
        assert!(holds(&base, ORPHAN_MARKER), "{name}");
        let out = compacted(&base);
        qpdf_check(&out, &format!("compacted-{name}"));
        assert!(!holds(&out, ORPHAN_MARKER), "{name}: the object nothing names is gone");
        for kept in [PAGE_MARKER, COMMENT_MARKER, FILE_MARKER] {
            assert!(holds(&out, kept), "{name}: {kept} is kept");
        }
        let doc = Document::open(out).unwrap();
        assert_eq!(doc.page_count(), 3, "{name}");
    }
}

/// `edit` applied to each removal document, as incremental bytes and compacted, with the
/// document's name.
fn edited(edit: Edit) -> impl Iterator<Item = (&'static str, Bytes, Bytes)> {
    REMOVALS.into_iter().map(move |name| {
        let incremental = apply_edits(&fixture(name), std::slice::from_ref(&edit)).unwrap();
        let out = compacted(&incremental);
        (name, incremental, out)
    })
}

#[test]
fn a_deleted_page_is_gone_from_the_compacted_file_though_a_link_and_a_named_destination_name_it() {
    for (name, incremental, out) in edited(Edit::DeletePages { pages: vec![1] }) {
        assert!(holds(&incremental, PAGE_MARKER), "{name}: the incremental bytes keep it, so the test can fail");
        assert!(!holds(&out, PAGE_MARKER), "{name}: the deleted page's text is gone");
        qpdf_check(&out, &format!("page-deleted-{name}"));
        let doc = Document::open(out.clone()).unwrap();
        assert_eq!(doc.page_count(), 2, "{name}");
        assert!(doc.text(1).text().contains("Removal test, page three"), "{name}");
        assert!(doc.links(0).is_empty(), "{name}: the link to the deleted page leads nowhere");
    }
}

#[test]
fn a_deleted_comment_is_gone_from_the_compacted_file() {
    for (name, incremental, out) in edited(Edit::DeleteComment { page: 0, order: 0 }) {
        assert!(holds(&incremental, COMMENT_MARKER), "{name}: the incremental bytes keep it, so the test can fail");
        assert!(!holds(&out, COMMENT_MARKER), "{name}: the deleted comment's text is gone");
        qpdf_check(&out, &format!("comment-deleted-{name}"));
        let doc = Document::open(out).unwrap();
        assert_eq!((0..3).map(|i| doc.comments(i).len()).collect::<Vec<_>>(), [0, 0, 0], "{name}");
    }
}

#[test]
fn a_removed_attached_file_is_gone_from_the_compacted_file() {
    for (name, incremental, out) in edited(Edit::RemoveAttachedFile { index: 0 }) {
        assert!(holds(&incremental, FILE_MARKER), "{name}: the incremental bytes keep it, so the test can fail");
        assert!(!holds(&out, FILE_MARKER), "{name}: the removed file's data is gone");
        qpdf_check(&out, &format!("file-removed-{name}"));
        assert!(Document::open(out).unwrap().attached_files().is_empty(), "{name}");
    }
}

/// The page texts, comments (with their text) and attached files of `doc`.
fn everything(doc: &Document) -> (Vec<String>, Vec<Vec<Option<String>>>, Vec<String>) {
    let pages = 0..doc.page_count();
    (
        pages.clone().map(|i| doc.text(i).text()).collect(),
        pages.map(|i| doc.comments(i).into_iter().map(|c| c.text).collect()).collect(),
        doc.attached_files().into_iter().map(|f| f.name).collect(),
    )
}

#[test]
fn a_compacted_file_opens_as_the_document_it_came_from() {
    for name in [
        "viewer-test.pdf",
        "viewer-test-comments.pdf",
        "viewer-test-attached-files.pdf",
        "viewer-test-merge-source.pdf",
        "viewer-test-xref-stream.pdf",
        REMOVAL_XREF_STREAM,
    ] {
        let base = fixture(name);
        let out = compacted(&base);
        qpdf_check(&out, &format!("compacted-{name}"));
        let (before, after) = (Document::open(base.clone()).unwrap(), Document::open(out.clone()).unwrap());
        assert_eq!(everything(&after), everything(&before), "{name}");
        assert_eq!(after.page_sizes(), before.page_sizes(), "{name}");
        assert_eq!(after.outline(), before.outline(), "{name}");
        for i in 0..before.page_count() {
            assert_eq!(after.links(i), before.links(i), "{name}, page {}", i + 1);
        }
        for i in 0..before.attached_files().len() {
            assert_eq!(after.attached_file_data(i), before.attached_file_data(i), "{name}, file {}", i + 1);
        }
        assert!(out.len() <= base.len(), "{name}: {} bytes from {}", out.len(), base.len());
    }
}

fn count(bytes: &[u8], what: &str) -> usize {
    bytes.windows(what.len()).filter(|w| *w == what.as_bytes()).count()
}

#[test]
fn inserted_pages_keep_their_contents_and_resources_and_the_file_is_one_revision() {
    let source = fixture("viewer-test-merge-source.pdf");
    // Each base's page count after the merge, and its last page (deleted).
    for (name, pages, last) in [("viewer-test.pdf", 5, 5), ("viewer-test-xref-stream.pdf", 4, 4)] {
        let edits =
            [Edit::InsertPages { at: 1, sources: vec![source.clone()] }, Edit::DeletePages { pages: vec![last] }];
        let incremental = apply_edits(&fixture(name), &edits).unwrap();
        assert_eq!(count(&incremental, "%%EOF"), 2, "{name}: an earlier revision to drop");
        let out = compacted(&incremental);
        qpdf_check(&out, &format!("merged-{name}"));
        assert_eq!(count(&out, "%%EOF"), 1, "{name}");
        assert!(!last_xref_section(&out).contains("/Prev"), "{name}: no earlier xref section");
        assert_eq!(count(&out, "startxref"), 1, "{name}: one xref section");
        let before = Document::open(incremental.clone()).unwrap();
        let after = Document::open(out.clone()).unwrap();
        assert_eq!(after.page_count(), pages, "{name}");
        assert_eq!(everything(&after), everything(&before), "{name}");
        assert!(after.text(1).text().contains("Merge source page one."), "{name}");
        for i in 0..after.page_count() {
            assert_eq!(after.links(i), before.links(i), "{name}, page {}", i + 1);
        }
        assert_eq!(after.outline(), before.outline(), "{name}");
        assert!(out.len() <= incremental.len(), "{name}: {} bytes from {}", out.len(), incremental.len());
    }
}

/// The `/ID` strings of `bytes`' last trailer, in hex.
fn file_id(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let at = text.rfind("/ID").expect("an /ID");
    let ids = &text[at..text[at..].find(']').unwrap() + at];
    ids.split(['<', '>']).skip(1).step_by(2).map(str::to_string).collect()
}

#[test]
fn the_compacted_file_keeps_the_header_line_and_the_first_file_identifier_with_a_new_second() {
    let base = fixture("viewer-test.pdf");
    let incremental = apply_edits(&base, &[Edit::RotatePages { pages: vec![0], delta_deg: 90 }]).unwrap();
    let out = compacted(&incremental);
    assert!(out.starts_with(b"%PDF-1.7\n"));
    let (before, after) = (file_id(&incremental), file_id(&out));
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], before[0], "the permanent identifier stays");
    assert_ne!(after[1], before[1], "the revision's identifier is new");
    let trailer = String::from_utf8_lossy(&out[out.len() - 200..]).into_owned();
    assert!(trailer.contains("/Root 1 0 R") && trailer.contains("/Size "), "{trailer}");

    // The same length, so the offsets hold.
    let older: Bytes = Arc::new([b"%PDF-1.4\n".as_slice(), &base[b"%PDF-1.7\n".len()..]].concat());
    assert!(compacted(&older).starts_with(b"%PDF-1.4\n"));
}

#[test]
fn the_compacted_removal_document_keeps_its_info() {
    for name in REMOVALS {
        let out = compacted(&fixture(name));
        assert!(holds(&out, "/Title (Removal test)"), "{name}");
        let trailer = last_xref_section(&out);
        assert!(trailer.contains("/Info "), "{name}: {trailer}");
    }
}

#[test]
fn a_file_whose_last_xref_section_is_a_stream_is_compacted_into_object_streams_and_an_xref_stream() {
    let base = fixture("viewer-test-xref-stream.pdf");
    let incremental = apply_edits(&base, &[Edit::RotatePages { pages: vec![0], delta_deg: 90 }]).unwrap();
    let out = compacted(&incremental);
    qpdf_check(&out, "compacted-xref-stream.pdf");
    assert!(out.starts_with(b"%PDF-1.5\n"));
    let xref = last_xref_section(&out);
    assert!(xref.contains("/Type /XRef") && xref.contains("/Root ") && xref.contains("/Info "), "{xref}");
    assert!(xref.contains("/Filter /FlateDecode"), "the xref stream is compressed: {xref}");
    assert_eq!(count(&out, "trailer") + count(&out, "\nxref"), 0, "no xref table");
    assert_eq!(count(&out, "/Type /ObjStm"), 1);
    assert_eq!(count(&out, "/Type /Catalog"), 0, "the dictionaries are compressed");
    assert!(holds(&out, "/Type /Catalog"));
    let (before, after) = (file_id(&incremental), file_id(&out));
    assert_eq!(after[0], before[0], "the permanent identifier stays");
    assert_ne!(after[1], before[1], "the revision's identifier is new");
    let sizes = Document::open(incremental.clone()).unwrap().page_sizes();
    assert_eq!(sizes, [[792.0, 612.0], [792.0, 612.0]], "both pages turned");
    assert_eq!(Document::open(out.clone()).unwrap().page_sizes(), sizes);
    assert!(out.len() <= incremental.len(), "{} bytes from {}", out.len(), incremental.len());
}

#[test]
fn a_compacted_xref_stream_file_takes_an_edit_and_compacts_again() {
    let once = compacted(&fixture(REMOVAL_XREF_STREAM));
    let edited = apply_edits(&once, &[Edit::DeletePages { pages: vec![1] }]).unwrap();
    qpdf_check(&edited, "compacted-then-edited.pdf");
    assert!(holds(&edited, PAGE_MARKER), "the update keeps it, so the test can fail");
    let twice = compacted(&edited);
    qpdf_check(&twice, "compacted-twice.pdf");
    assert!(!holds(&twice, PAGE_MARKER), "the deleted page's text is gone");
    assert_eq!(Document::open(twice.clone()).unwrap().page_count(), 2);
    let (before, after) = (file_id(&once), file_id(&twice));
    assert_eq!(after[0], before[0], "the permanent identifier stays");
    assert_ne!(after[1], before[1]);
}

#[test]
fn more_than_a_hundred_objects_are_packed_into_several_object_streams() {
    let comments = fixture("viewer-test-comments.pdf");
    let sources = vec![fixture("viewer-test.pdf"), comments.clone(), comments];
    let incremental = apply_edits(&fixture("viewer-test-xref-stream.pdf"), &[Edit::InsertPages { at: 2, sources }]);
    let incremental = incremental.unwrap();
    let out = compacted(&incremental);
    qpdf_check(&out, "compacted-many-objects.pdf");
    assert_eq!(count(&out, "/Type /ObjStm"), 2);
    assert_eq!(count(&out, "/N 100/"), 1, "the first one full");
    let (before, after) = (Document::open(incremental).unwrap(), Document::open(out.clone()).unwrap());
    assert_eq!(everything(&after), everything(&before));
    assert_eq!(after.outline(), before.outline());
}

#[test]
fn an_encrypted_signed_certified_or_usage_rights_document_is_saved_as_given() {
    for name in [
        "viewer-test-encrypted.pdf",
        "viewer-test-signed.pdf",
        "viewer-test-certified.pdf",
        "viewer-test-certified-comments.pdf",
        "viewer-test-usage-rights.pdf",
        "viewer-test-form.pdf",
    ] {
        assert_saved_as_given(&fixture(name), SaveOutcome::Incremental);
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
fn a_document_whose_cross_reference_data_is_damaged_is_saved_as_opened() {
    let base = with_damaged_xref_offset("viewer-test.pdf");
    assert!(Document::open(base.clone()).is_ok(), "hayro rebuilds it");
    assert_saved_as_given(&base, SaveOutcome::Damaged);
}

#[test]
fn a_popup_that_only_its_comment_names_is_kept() {
    for name in REMOVALS {
        // The removal document with the note's popup taken out of page 1's `/Annots` (the same
        // length, so the offsets hold): only the note's `/Popup` names it.
        let base = fixture(name);
        let (from, to) = (b"/Annots [11 0 R 12 0 R 13 0 R]".as_slice(), b"/Annots [11 0 R        13 0 R]".as_slice());
        let at = base.windows(from.len()).position(|w| w == from).unwrap();
        let edited: Bytes = Arc::new([&base[..at], to, &base[at + from.len()..]].concat());
        let out = compacted(&edited);
        assert!(!holds(&out, "/Popup null"), "{name}: the popup is kept");
        assert!(holds(&out, "/Subtype /Popup"), "{name}");
    }
}

/// A PDF of `objects` (object 1 the catalog, 2 the page tree, 3 its only page) after `header`,
/// with one xref table.
fn pdf(header: &[u8], objects: &[&str]) -> Bytes {
    let mut out = header.to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend_from_slice(trailer.as_bytes());
    Arc::new(out)
}

const CATALOG: &str = "<< /Type /Catalog /Pages 2 0 R >>";
const PAGES: &str = "<< /Type /Pages /Kids [3 0 R] /Count 1 >>";

#[test]
fn a_reply_whose_comment_is_in_no_page_stays_a_reply() {
    let base = pdf(
        b"%PDF-1.7\n",
        &[
            CATALOG,
            PAGES,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>",
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (The comment) >>",
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 4 0 R /Contents (A reply) >>",
        ],
    );
    assert!(Document::open(base.clone()).unwrap().comments(0).is_empty(), "the reply isn't a comment of its own");
    assert!(Document::open(compacted(&base)).unwrap().comments(0).is_empty(), "nor once compacted");
}

#[test]
fn a_dictionary_of_another_type_with_a_subtype_and_a_rect_is_kept() {
    let base = pdf(
        b"%PDF-1.7\n",
        &[
            "<< /Type /Catalog /Pages 2 0 R /Extra 4 0 R >>",
            PAGES,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            "<< /Type /Custom /Subtype /Thing /Rect [0 0 1 1] /Keep (KEPT-MARKER-91c2) >>",
        ],
    );
    assert!(holds(&compacted(&base), "KEPT-MARKER-91c2"));
}

#[test]
fn the_header_line_is_the_version_only() {
    let objects = [CATALOG, PAGES, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"];
    let out = compacted(&pdf(b"%PDF-1.6%\xE2\xE3\xCF\xD3\n", &objects));
    assert!(out.starts_with(b"%PDF-1.6\n"), "{:?}", String::from_utf8_lossy(&out[..20]));
}

#[test]
fn a_document_without_pages_is_saved_as_given_with_the_reason() {
    let base = pdf(b"%PDF-1.7\n", &[CATALOG, "<< /Type /Pages /Kids [] /Count 0 >>"]);
    assert_saved_as_given(&base, SaveOutcome::Fallback { reason: "This PDF has no pages.".into() });
}
