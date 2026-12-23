//! Files whose trailer's `/Size` is lower than their highest object number + 1, which hayro
//! opens all the same: what an edit, a print copy or a signature adds takes no existing
//! object's place, and the result has the right `/Size`.

// `&[1..=1]` is a list of one page range, as a print dialog returns them, not a range to collect.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use common::{after_last, qpdf_check, size_of, with_size};
use pdfcore::{
    Bytes, Color, Comment, Document, Edit, EditError, LocalTime, NewFile, PrintError, SaveOutcome, TextMark,
    TextMarkKind, apply_edits, apply_edits_with_password, pages_to_print, prepare_save,
};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// An xref table, with comments, and an xref stream with compressed objects.
const TABLE: &str = "viewer-test-comments.pdf";
const STREAM: &str = "viewer-test-xref-stream.pdf";

/// What a document shows and holds: each page's size, text, comments and look, and its files.
type Content = (Vec<([f32; 2], String, Vec<Comment>, Vec<u8>)>, Vec<(String, Option<Vec<u8>>)>);

fn content(pdf: &Bytes) -> Content {
    let doc = Document::open(pdf.clone()).unwrap();
    let sizes = doc.page_sizes();
    let page = |p| (sizes[p], doc.text(p).text().to_string(), doc.comments(p), doc.render(p, 0.5).rgba);
    let files = doc.attached_files().into_iter().enumerate();
    let files = files.map(|(i, f)| (f.name, doc.attached_file_data(i))).collect();
    ((0..sizes.len()).map(page).collect(), files)
}

fn now() -> LocalTime {
    LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_794_834_180), utc_offset_minutes: 60 }
}

const BLUE: Color = Color { r: 0, g: 0, b: 255 };

fn highlight(pdf: &Bytes) -> Edit {
    let text = Document::open(pdf.clone()).unwrap().text(0);
    Edit::AddTextMark(TextMark {
        kind: TextMarkKind::Highlight,
        color: BLUE,
        author: Some("Anna".into()),
        time: now(),
        pages: vec![(0, text.mark_quads(0..5))],
    })
}

/// Every kind of edit of `pdf` that adds objects, by name.
fn adding_edits(pdf: &Bytes) -> Vec<(&'static str, Vec<Edit>)> {
    let mark = highlight(pdf);
    let place = |pdf: &Bytes| Document::open(pdf.clone()).unwrap().comments(0).last().unwrap().order;
    let order = place(&apply_edits(pdf, std::slice::from_ref(&mark)).unwrap());
    let red = Color { r: 255, g: 0, b: 0 };
    vec![
        ("insert", vec![Edit::InsertPages { at: 1, sources: vec![fixture("viewer-test-merge-source.pdf")] }]),
        ("attach", vec![Edit::AttachFiles { files: vec![NewFile::new("new.txt", b"new", None)] }]),
        ("mark", vec![mark.clone()]),
        ("recolor", vec![mark, Edit::SetColor { page: 0, order, color: red, time: now() }]),
    ]
}

#[test]
fn edits_that_add_objects_keep_the_existing_ones() {
    for name in [TABLE, STREAM] {
        let right = fixture(name);
        let (size, _) = size_of(&right);
        for (kind, edits) in adding_edits(&right) {
            let expected = content(&apply_edits(&right, &edits).unwrap());
            for low in [4, size / 2, size - 1] {
                let what = format!("{name}, {kind}, /Size {low}");
                let base = with_size(&right, low);
                assert_eq!(content(&base), content(&right), "{what}: opens whole");
                let edited = apply_edits(&base, &edits).unwrap();
                assert!(content(&edited) == expected, "{what}");
                assert!(size_of(&edited).0 > size, "{what}: the right /Size now");
                let saved = prepare_save(&edited);
                assert_eq!(saved.outcome, SaveOutcome::Compacted, "{what}");
                assert!(content(&saved.bytes) == expected, "{what}, saved");
                qpdf_check(&saved.bytes, "size-too-low.pdf");
            }
        }
    }
}

#[test]
fn filling_in_a_form_keeps_the_existing_objects() {
    // It has no form packet, so that's a new object.
    let right = fixture("viewer-test-form-encrypted-aes256.pdf");
    let fill =
        [Edit::FillForm { datasets: Arc::new(b"<new/>".to_vec()), form: Arc::new(b"<form checksum=\"x\"/>".to_vec()) }];
    let edit = |pdf: &Bytes| {
        let filled = apply_edits_with_password(pdf, "owner", &fill).unwrap();
        assert!(size_of(&filled).0 > size_of(&right).0, "a new object, and the right /Size");
        let doc = Document::open_with_password(filled, "owner").unwrap();
        let pages: Vec<String> = (0..doc.page_count()).map(|p| doc.text(p).text().to_string()).collect();
        (pages, doc.form_packets().unwrap().unwrap().packets)
    };
    assert_eq!(edit(&with_size(&right, 4)), edit(&right));
}

#[test]
fn an_edit_without_new_objects_mends_the_size_too() {
    for name in [TABLE, STREAM] {
        let right = fixture(name);
        let turn = [Edit::RotatePages { pages: vec![0], delta_deg: 90 }];
        let turned = apply_edits(&with_size(&right, 4), &turn).unwrap();
        assert!(content(&turned) == content(&apply_edits(&right, &turn).unwrap()), "{name}");
        assert!(size_of(&turned).0 >= size_of(&right).0, "{name}");
    }
}

#[test]
fn chosen_pages_print_with_all_their_objects() {
    // The update that cuts the document to them has an xref stream, an object of its own.
    let right = fixture(STREAM);
    let cut = |pdf: &Bytes| content(&pages_to_print(pdf, "", &[0..=0]).unwrap());
    for low in 1..size_of(&right).0 {
        assert!(cut(&with_size(&right, low)) == cut(&right), "/Size {low}");
    }
}

/// `TABLE` with an entry of 19 bytes in its table, which hayro can't read: it finds the objects itself.
fn with_short_entry() -> Bytes {
    let base = fixture(TABLE);
    let entry = after_last(&base, b"\nxref\n0 ");
    let line = entry + base[entry..].iter().position(|&b| b == b'\n').unwrap() + 1;
    Arc::new([&base[..line + 18], &base[line + 19..]].concat())
}

#[test]
fn a_table_that_cant_be_read_still_takes_edits() {
    let (right, unreadable) = (fixture(TABLE), with_short_entry());
    for base in [with_size(&unreadable, 4), unreadable] {
        assert_eq!(content(&base), content(&right), "opens whole");
        for (kind, edits) in adding_edits(&right) {
            let expected = content(&apply_edits(&right, &edits).unwrap());
            let edited = apply_edits(&base, &edits).unwrap();
            assert!(content(&edited) == expected, "{kind}");
            assert!(content(&prepare_save(&edited).bytes) == expected, "{kind}, saved");
        }
    }
}

#[test]
fn edits_that_could_lose_objects_unnoticed_are_refused() {
    let right = fixture(STREAM);
    let replaced = |from: &str, to: &str| -> Bytes {
        let end = after_last(&right, from.as_bytes());
        Arc::new([&right[..end - from.len()], to.as_bytes(), &right[end..]].concat())
    };
    let (size, _) = size_of(&right);
    let edits = [highlight(&right)];
    for (what, base) in [
        ("entries hidden", replaced(&format!("/Size {size}"), "/Size 4")),
        ("entries hidden by the /Index", replaced(&format!("/Size {size}"), "/Size 4 /Index [0 4]")),
        ("compressed objects, unreadable", replaced("/W [1 4 2]", "/W [1 4 5]")),
    ] {
        assert_eq!(content(&base), content(&right), "{what}: opens whole");
        assert_eq!(apply_edits(&base, &edits).err(), Some(EditError::Damaged), "{what}");
    }
    // Only the xref stream's own entry is.
    let base = replaced(&format!("/Size {size}"), &format!("/Size {}", size - 1));
    assert!(content(&apply_edits(&base, &edits).unwrap()) == content(&apply_edits(&right, &edits).unwrap()));
}

#[test]
fn objects_without_an_entry_keep_their_numbers() {
    // hayro finds the objects itself, as the catalog's offset is wrong.
    let right = fixture("viewer-test.pdf");
    let (size, _) = size_of(&right);
    let entries = after_last(&right, b"\nxref\n0 ");
    let first = entries + right[entries..].iter().position(|&b| b == b'\n').unwrap() + 1;
    let kept = size as usize - 10;
    let count = format!("{kept}\n");
    let base = [
        &right[..entries],
        count.as_bytes(),
        &right[first..first + 20],
        b"0000000003",
        &right[first + 30..first + 20 * kept],
        &right[first + 20 * size as usize..],
    ];
    let base = with_size(&base.concat(), kept as u32);
    assert_eq!(content(&base), content(&right), "opens whole");
    let edits = [highlight(&right)];
    assert!(content(&apply_edits(&base, &edits).unwrap()) == content(&apply_edits(&right, &edits).unwrap()));
}

#[test]
fn an_encrypted_document_keeps_its_objects() {
    let right = fixture("viewer-test-form-encrypted.pdf");
    let attach = [Edit::AttachFiles { files: vec![NewFile::new("new.txt", b"new", None)] }];
    let edit = |pdf: &Bytes| {
        let edited = apply_edits(pdf, &attach).unwrap();
        let packets = Document::open(edited.clone()).unwrap().form_packets().unwrap().unwrap().packets;
        (content(&edited), packets)
    };
    assert!(edit(&with_size(&right, 4)) == edit(&right));
}

#[test]
fn numbers_near_the_highest_a_reader_takes_are_refused() {
    for name in [TABLE, STREAM] {
        let base = with_size(&fixture(name), i32::MAX as u32 - 2);
        assert_eq!(apply_edits(&base, &[highlight(&base)]).err(), Some(EditError::Damaged), "{name}");
        assert_eq!(pages_to_print(&base, "", &[0..=0]).err(), Some(PrintError::Damaged), "{name}");
    }
}

#[test]
fn the_highest_number_there_is_doesnt_overflow() {
    // The second page's, in a table that can't be read, as the entry has 19 bytes.
    let pdf: Bytes = Arc::new(
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
          2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4294967295 0 R] /MediaBox [0 0 9 9] >>\nendobj\n\
          3 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
          4294967295 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
          xref\n0 1\n0000000000 65535 f\ntrailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n253\n%%EOF\n"
            .to_vec(),
    );
    assert!(pdf[253..].starts_with(b"xref"), "{:?}", pdf.windows(5).position(|w| w == b"\nxref"));
    assert_eq!(Document::open(pdf.clone()).unwrap().page_count(), 2);
    let turn = Edit::RotatePages { pages: vec![1], delta_deg: 90 };
    assert_eq!(apply_edits(&pdf, &[turn]).err(), Some(EditError::Damaged));
    assert_eq!(pages_to_print(&pdf, "", &[1..=1]).err(), Some(PrintError::Damaged));
}
