//! Files whose trailer's `/Size` is lower than their highest object number + 1, which hayro
//! opens all the same: what an edit, a print copy or a signature adds takes no existing
//! object's place, and the result has the right `/Size`.

// `&[1..=1]` is a list of one page range, as a print dialog returns them, not a range to collect.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use common::qpdf_check;
use pdfcore::{
    Bytes, Color, Comment, Document, Edit, EditError, LocalTime, NewFile, SaveOutcome, TextMark, TextMarkKind,
    apply_edits, pages_to_print, prepare_save,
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

/// Where the last `needle` in `pdf` ends.
fn after_last(pdf: &[u8], needle: &[u8]) -> usize {
    pdf.windows(needle.len()).rposition(|w| w == needle).unwrap() + needle.len()
}

/// The last trailer's `/Size`, and where its digits are.
fn size_of(pdf: &[u8]) -> (u32, std::ops::Range<usize>) {
    let at = after_last(pdf, b"/Size ");
    let end = at + pdf[at..].iter().take_while(|b| b.is_ascii_digit()).count();
    (std::str::from_utf8(&pdf[at..end]).unwrap().parse().unwrap(), at..end)
}

/// `pdf` with `size` as its last trailer's `/Size`. An xref stream gets an `/Index` that names
/// all its entries, which would end at the `/Size` without one. The section starts where it did.
fn with_size(pdf: &[u8], size: u32) -> Bytes {
    let (right, at) = size_of(pdf);
    let is_stream = pdf[at.start..].starts_with(format!("{right} /W").as_bytes());
    let index = if is_stream { format!(" /Index [0 {right}]") } else { String::new() };
    Arc::new([&pdf[..at.start], format!("{size}{index}").as_bytes(), &pdf[at.end..]].concat())
}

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
    let right = fixture("viewer-test-form.pdf");
    let fill =
        Edit::FillForm { datasets: Arc::new(b"<new/>".to_vec()), form: Arc::new(b"<form checksum=\"x\"/>".to_vec()) };
    let packets = |pdf: Bytes| Document::open(pdf).unwrap().form_packets().unwrap().unwrap().packets;
    let edit = |pdf: &Bytes| packets(apply_edits(pdf, std::slice::from_ref(&fill)).unwrap());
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
        ("compressed objects, unreadable", replaced("/W [1 4 2]", "/W [1 4 5]")),
    ] {
        assert_eq!(content(&base), content(&right), "{what}: opens whole");
        assert_eq!(apply_edits(&base, &edits).err(), Some(EditError::Damaged), "{what}");
    }
    // Only the xref stream's own entry is.
    let base = replaced(&format!("/Size {size}"), &format!("/Size {}", size - 1));
    assert!(content(&apply_edits(&base, &edits).unwrap()) == content(&apply_edits(&right, &edits).unwrap()));
}
