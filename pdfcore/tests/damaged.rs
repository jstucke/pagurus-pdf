//! Files whose cross-reference data leaves out objects they use: an edit asks for a repair, which
//! finds them, and nothing is lost unnoticed. Wrong offsets alone need none.

// `&[1..=1]` is a list of one page range, as a print dialog returns them, not a range to collect.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;

mod common;

use common::{content, qpdf_check, table_of, without_entries};
use pdfcore::{
    Bytes, CantSign, Damage, Document, Edit, EditError, NewFile, PrintError, SaveOutcome, apply_edits, pages_to_print,
    prepare_save, repair,
};

const PLAIN: &str = "viewer-test.pdf";
const COMMENTS: &str = "viewer-test-comments.pdf";

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
}

fn damage(pdf: &Bytes) -> Damage {
    Document::open(pdf.clone()).unwrap().damage()
}

fn edits() -> Vec<Edit> {
    vec![
        Edit::InsertPages { at: 1, sources: vec![fixture("viewer-test-merge-source.pdf")] },
        Edit::AttachFiles { files: vec![NewFile::new("new.txt", b"new", None)] },
        Edit::RotatePages { pages: vec![0], delta_deg: 90 },
    ]
}

/// `base` takes no edit until it's repaired, and then has all that `right` has, also once saved.
fn needs_a_repair(base: &Bytes, right: &Bytes, what: &str) {
    assert_eq!(damage(base), Damage::Repairable, "{what}");
    let repaired = repair(base).unwrap();
    assert_eq!(damage(&repaired), Damage::None, "{what}");
    assert!(content(&repaired) == content(right), "{what}: repaired");
    qpdf_check(&repaired, "repaired.pdf");
    for edit in edits() {
        let edit = [edit];
        assert_eq!(apply_edits(base, &edit).err(), Some(EditError::NeedsRepair), "{what}");
        let edited = apply_edits(&repaired, &edit).unwrap();
        let expected = content(&apply_edits(right, &edit).unwrap());
        assert!(content(&edited) == expected, "{what}: edited");
        let saved = prepare_save(&edited);
        assert_eq!(saved.outcome, SaveOutcome::Compacted, "{what}");
        assert!(content(&saved.bytes) == expected, "{what}: saved");
    }
}

#[test]
fn objects_that_show_only_as_the_data_is_rebuilt_need_a_repair() {
    for (name, missing) in [(PLAIN, 15), (PLAIN, 30), (COMMENTS, 15)] {
        let right = fixture(name);
        let base = without_entries(&right, missing, &[1]);
        assert!(content(&base) == content(&right), "{name}: opens whole");
        needs_a_repair(&base, &right, name);
    }
}

#[test]
fn objects_that_dont_show_for_want_of_an_entry_need_a_repair() {
    let right = fixture(PLAIN);
    let base = without_entries(&right, 25, &[]);
    assert_eq!([&base, &right].map(|b| Document::open(b.clone()).unwrap().page_count()), [2, 3]);
    needs_a_repair(&base, &right, "a page");

    let right = fixture(COMMENTS);
    needs_a_repair(&without_entries(&right, 15, &[]), &right, "comments");
}

#[test]
fn wrong_offsets_alone_need_no_repair() {
    let right = fixture(PLAIN);
    let (_, count) = table_of(&right);
    for astray in (1..count).map(|n| vec![n]).chain([(1..count).collect()]) {
        let base = without_entries(&right, 0, &astray);
        assert_eq!(damage(&base), Damage::None, "{astray:?}");
        for edit in edits() {
            let edit = [edit];
            let edited = apply_edits(&base, &edit).unwrap();
            let expected = content(&apply_edits(&right, &edit).unwrap());
            assert!(content(&edited) == expected && content(&prepare_save(&edited).bytes) == expected, "{astray:?}");
        }
    }
}

#[test]
fn objects_that_nothing_uses_need_no_repair() {
    let right = fixture(PLAIN);
    let (entries, _) = table_of(&right);
    let table = right[..entries].windows(6).rposition(|w| w == b"\nxref\n").unwrap() + 1;
    let left_over = b"900 0 obj\n(left over)\nendobj\n";
    let with_object = [&right[..table], left_over, &right[table..]].concat();
    // `startxref` still says where the table was.
    let at = common::after_last(&with_object, b"startxref\n");
    let start = format!("{}\n%%EOF\n", table + left_over.len());
    let base: Bytes = Arc::new([&with_object[..at], start.as_bytes()].concat());
    assert_eq!(damage(&base), Damage::None);
    assert_eq!(damage(&without_entries(&base, 0, &[1])), Damage::None, "nor where hayro finds it");
}

#[test]
fn every_fixture_that_isnt_damaged_needs_no_repair() {
    let dir = format!("{}/../fixtures", env!("CARGO_MANIFEST_DIR"));
    let mut looked_at = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "pdf") {
            continue;
        }
        let bytes: Bytes = Arc::new(std::fs::read(&path).unwrap());
        let doc = ["", "user"].into_iter().find_map(|p| Document::open_with_password(bytes.clone(), p).ok());
        let Some(doc) = doc else { continue };
        assert_eq!(doc.damage(), Damage::None, "{}", path.display());
        looked_at += 1;
    }
    assert!(looked_at > 20, "{looked_at}");
}

#[test]
fn a_file_of_several_revisions_is_repaired_to_its_last() {
    // Two updates, saved without compacting: what they change has several versions in the file.
    let turn = |pages: Vec<usize>| [Edit::RotatePages { pages, delta_deg: 90 }];
    let first = without_entries(&fixture(COMMENTS), 15, &[]);
    let updated = |base: &Bytes| {
        let twice = apply_edits(&apply_edits(base, &turn(vec![0, 1])).unwrap(), &turn(vec![0])).unwrap();
        apply_edits(&twice, &edits()[1..2]).unwrap()
    };
    let right = updated(&fixture(COMMENTS));
    // The first revision's table, in the updated file, loses entries, their place taken by white space.
    let lost = |astray: bool| -> Bytes {
        let end = fixture(COMMENTS).len();
        let mut table = first.to_vec();
        let at = common::after_last(&table, b"\nxref\n0 ");
        let (entries, _) = table_of(&table);
        if astray {
            table[entries + 20..entries + 30].copy_from_slice(b"0000000003");
        }
        let trailer = common::after_last(&table, b"\ntrailer") - 7;
        let pad = vec![b' '; end - table.len()];
        assert!(at < trailer);
        let base = [&table[..trailer], &pad, &table[trailer..], &right[end..]].concat();
        assert_eq!(base.len(), right.len());
        Arc::new(base)
    };
    needs_a_repair(&lost(false), &right, "not shown");
    needs_a_repair(&lost(true), &right, "shown");
}

#[test]
fn signed_encrypted_and_usage_rights_documents_cant_be_repaired() {
    for name in ["viewer-test-signed.pdf", "viewer-test-certified.pdf", "viewer-test-usage-rights.pdf"] {
        let right = fixture(name);
        // Without a wrong offset hayro doesn't look for the objects, so that the signature or the
        // usage rights may not show.
        for astray in [&[1][..], &[]] {
            let all = (1..table_len(&right)).map(|n| without_entries(&right, n, astray));
            let damaged: Vec<Bytes> = all.filter(opens_damaged).collect();
            assert!(!damaged.is_empty(), "{name}: no damage");
            for base in damaged {
                assert_eq!(damage(&base), Damage::Beyond, "{name}");
                assert_eq!(repair(&base).err(), Some(EditError::Damaged), "{name}");
                assert_eq!(apply_edits(&base, &edits()[2..]).err(), Some(EditError::Damaged), "{name}");
                assert_eq!(prepare_save(&base).bytes, base, "{name}");
            }
        }
    }
    let right = fixture("viewer-test-form-encrypted.pdf");
    let base = (1..table_len(&right)).map(|n| without_entries(&right, n, &[]));
    let base = base.into_iter().find(opens_damaged).expect("damage");
    assert_eq!(damage(&base), Damage::Beyond, "encrypted");
    assert_eq!(apply_edits(&base, &edits()[1..2]).err(), Some(EditError::Damaged), "encrypted");
}

fn table_len(pdf: &Bytes) -> usize {
    table_of(pdf).1
}

fn opens_damaged(pdf: &Bytes) -> bool {
    Document::open(pdf.clone()).is_ok_and(|d| d.damage() != Damage::None)
}

#[test]
fn a_file_that_needs_a_repair_is_saved_as_it_is_and_neither_cut_nor_signed() {
    let base = without_entries(&fixture(PLAIN), 15, &[1]);
    let saved = prepare_save(&base);
    assert_eq!((saved.bytes, saved.outcome), (base.clone(), SaveOutcome::Damaged));
    assert_eq!(pages_to_print(&base, "", &[0..=0]).err(), Some(PrintError::Damaged));
    let may_sign = Document::open(base).unwrap().may_sign();
    assert_eq!(may_sign.in_new_field, Err(CantSign::Damaged));
}

#[test]
fn repairing_what_needs_none_changes_nothing() {
    let right = fixture(PLAIN);
    assert_eq!(repair(&right).unwrap(), right);
}

/// A PDF put together object by object, whose xref section has the entries it's told to.
#[derive(Default)]
struct File {
    bytes: Vec<u8>,
    /// Each entry of an xref stream: number, kind, and the other two fields.
    entries: Vec<(u32, u8, u32, u16)>,
}

impl File {
    fn new() -> File {
        File { bytes: b"%PDF-1.7\n".to_vec(), entries: Vec::new() }
    }

    /// Adds object `number`, with an entry.
    fn object(&mut self, number: u32, body: &str) {
        self.entries.push((number, 1, self.bytes.len() as u32, 0));
        self.without_entry(number, body);
    }

    /// Adds object `number`, without one.
    fn without_entry(&mut self, number: u32, body: &str) {
        self.bytes.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    /// Adds object stream `number` with `objects`, and an entry for it but not for them.
    fn object_stream(&mut self, number: u32, objects: &[(u32, &str)]) {
        let (mut head, mut data) = (String::new(), String::new());
        for (n, body) in objects {
            head.push_str(&format!("{n} {} ", data.len()));
            data.push_str(&format!("{body} "));
        }
        let (count, first, length) = (objects.len(), head.len(), head.len() + data.len());
        let dict = format!("<< /Type /ObjStm /N {count} /First {first} /Length {length} >>");
        self.object(number, &format!("{dict}\nstream\n{head}{data}\nendstream"));
    }

    /// The file, object 1 its catalog, with an xref stream.
    fn finish(mut self) -> Bytes {
        let at = self.bytes.len();
        let mut data = Vec::new();
        let mut index = String::new();
        for (number, kind, second, third) in &self.entries {
            index.push_str(&format!("{number} 1 "));
            data.push(*kind);
            data.extend_from_slice(&second.to_be_bytes());
            data.extend_from_slice(&third.to_be_bytes());
        }
        let dict = format!("/Type /XRef /Size 99 /Root 1 0 R /W [1 4 2] /Index [{index}] /Length {}", data.len());
        self.bytes.extend_from_slice(format!("98 0 obj\n<< {dict} >>\nstream\n").as_bytes());
        self.bytes.extend_from_slice(&data);
        self.bytes.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
        Arc::new(self.bytes)
    }
}

/// A page `width` points wide.
fn page(width: u32) -> String {
    format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] >>")
}

fn pages(kids: &str) -> String {
    format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", kids.matches('R').count())
}

fn widths(pdf: &Bytes) -> Vec<f32> {
    Document::open(pdf.clone()).unwrap().page_sizes().iter().map(|s| s[0]).collect()
}

/// An attached PDF, uncompressed, with objects numbered as the document's; its `/Length` is another
/// object if `length` names one.
fn attached(length: Option<u32>) -> (String, usize) {
    let mut inner = File::new();
    inner.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    // Its end isn't the attached PDF's.
    inner.without_entry(6, "<< /Length 3 >>\nstream\nabc\nendstream");
    inner.object(2, &pages("3 0 R 4 0 R 20 0 R"));
    for n in [3, 4, 20] {
        inner.object(n, &page(7));
    }
    // As text: the test's files are ASCII but for the xref stream, which it can do without.
    let inner = String::from_utf8(inner.bytes).unwrap();
    let says = length.map_or(inner.len().to_string(), |n| format!("{n} 0 R"));
    (format!("<< /Length {says} >>\nstream\n{inner}\nendstream"), inner.len())
}

#[test]
fn a_repair_takes_nothing_from_an_attached_pdf() {
    // Its length in the stream itself, in an object, and in one without an entry.
    for (length, has_entry) in [(None, true), (Some(9), true), (Some(9), false)] {
        let mut file = File::new();
        file.object(1, "<< /Type /Catalog /Pages 2 0 R /AF 5 0 R >>");
        file.object(2, &pages("3 0 R 4 0 R"));
        file.object(3, &page(100));
        file.without_entry(4, &page(200));
        let (body, len) = attached(length);
        file.object(5, &body);
        match has_entry {
            true => file.object(9, &len.to_string()),
            false => file.without_entry(9, &len.to_string()),
        }
        let base = file.finish();
        assert_eq!(widths(&base), [100.0], "one doesn't show");
        assert_eq!(damage(&base), Damage::Repairable);
        assert_eq!(widths(&repair(&base).unwrap()), [100.0, 200.0], "{length:?}, {has_entry}");
    }
}

#[test]
fn what_only_an_attached_pdf_has_needs_no_repair() {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R /AF 5 0 R /Gone 20 0 R >>");
    file.object(2, &pages("3 0 R"));
    file.object(3, &page(100));
    file.object(5, &attached(None).0);
    assert_eq!(damage(&file.finish()), Damage::None);
}

#[test]
fn a_freed_object_that_something_still_names_needs_no_repair() {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R /Gone 20 0 R >>");
    file.object(2, &pages("3 0 R"));
    file.object(3, &page(100));
    file.without_entry(20, "(deleted)");
    file.entries.push((20, 0, 0, 1));
    assert_eq!(damage(&file.finish()), Damage::None);
}

#[test]
fn objects_in_object_streams_without_an_entry_are_found_the_last_version_first() {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    file.object(2, &pages("3 0 R 4 0 R"));
    file.object(3, &page(100));
    file.without_entry(4, &page(7));
    let (new, unused) = (page(200), page(8));
    file.object_stream(10, &[(3, &unused), (4, &new)]);
    let base = file.finish();
    assert_eq!(widths(&base), [100.0], "one doesn't show");
    assert_eq!(damage(&base), Damage::Repairable);
    // The first page as its entry says, though there's another version after it.
    assert_eq!(widths(&repair(&base).unwrap()), [100.0, 200.0]);
}

#[test]
fn the_right_entries_of_an_object_stream_stay() {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let (kids, first, last) = (pages("3 0 R 4 0 R 5 0 R"), page(100), page(300));
    file.object_stream(10, &[(2, &kids), (3, &first), (5, &last)]);
    file.entries.extend([(2, 2, 10, 0), (3, 2, 10, 1), (5, 2, 10, 2)]);
    file.without_entry(4, &page(200));
    let base = file.finish();
    assert_eq!(widths(&base), [100.0, 300.0]);
    let repaired = repair(&base).unwrap();
    assert_eq!(widths(&repaired), [100.0, 200.0, 300.0]);
    assert_eq!(damage(&repaired), Damage::None);
}

/// Objects 1 to 3: a document with a first page (3), and one or more after it, `kids`.
fn with_first_page(kids: &str) -> File {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R /Gone 20 0 R >>");
    file.object(2, &pages(&format!("3 0 R {kids}")));
    file.object(3, &page(100));
    file
}

#[test]
fn what_only_looks_like_an_object_isnt_taken_for_one() {
    let lookalikes = |n: u32| {
        [
            format!("% {n} 0 obj"),
            format!("10 0 obj\n[(see {n} 0 obj)]\nendobj"),
            format!("10 0 obj\n(a \\) (nested) {n} 0 obj)\nendobj"),
            format!("10 0 obj\n<< /A (( {n} 0 obj) /B (\\({n} 0 obj) >>\nendobj"),
        ]
    };
    for text in &lookalikes(20)[..3] {
        let mut file = with_first_page("");
        file.bytes.extend_from_slice(format!("{text}\n").as_bytes());
        assert_eq!(damage(&file.finish()), Damage::None, "{text}");
    }
    for text in lookalikes(4) {
        let mut file = with_first_page("4 0 R");
        file.without_entry(4, &page(200));
        file.bytes.extend_from_slice(format!("{text}\n").as_bytes());
        let base = file.finish();
        assert_eq!(damage(&base), Damage::Repairable, "{text}");
        assert_eq!(widths(&repair(&base).unwrap()), [100.0, 200.0], "{text}");
    }
}

#[test]
fn the_last_version_that_can_be_read_is_taken() {
    let mut file = with_first_page("4 0 R");
    file.without_entry(4, &page(200));
    file.bytes.extend_from_slice(b"4 0 obj\n<< /Type /Page /Parent\n");
    assert_eq!(widths(&repair(&file.finish()).unwrap()), [100.0, 200.0]);
}

#[test]
fn objects_run_together_are_found() {
    let mut file = with_first_page("4 0 R 5 0 R");
    file.bytes.extend_from_slice(format!("%%EOF4 0 obj{}endobj5 0 obj{}endobj\n", page(200), page(300)).as_bytes());
    assert_eq!(widths(&repair(&file.finish()).unwrap()), [100.0, 200.0, 300.0]);
}

#[test]
fn entries_that_lead_nowhere_need_a_repair() {
    // In an object stream that isn't there, or in an object that is none; of another generation.
    for (entry, what) in [((4, 2, 99, 0), "no stream"), ((4, 2, 3, 0), "a page"), ((4, 1, 0, 1), "generation")] {
        let mut file = with_first_page("4 0 R");
        let at = file.bytes.len() as u32;
        match what {
            "generation" => file.without_entry(4, &page(200)),
            _ => file.object_stream(10, &[(4, &page(200))]),
        }
        file.entries.push(if what == "generation" { (entry.0, entry.1, at, entry.3) } else { entry });
        let base = file.finish();
        assert_eq!(widths(&base), [100.0], "{what}: one doesn't show");
        assert_eq!(damage(&base), Damage::Repairable, "{what}");
        let repaired = repair(&base).unwrap();
        assert_eq!((widths(&repaired), damage(&repaired)), (vec![100.0, 200.0], Damage::None), "{what}");
    }
}

#[test]
fn an_object_replaced_by_a_newer_generation_needs_no_repair() {
    let mut file = with_first_page("");
    file.without_entry(20, "(old)");
    file.entries.push((20, 1, file.bytes.len() as u32, 1));
    file.bytes.extend_from_slice(b"20 1 obj\n(new)\nendobj\n");
    assert_eq!(damage(&file.finish()), Damage::None);
}

#[test]
fn an_object_stream_may_name_its_filter_and_count_in_other_objects() {
    for packed in [3, 4] {
        // The first page is in the object stream, with a right entry, or the second, without one.
        let mut file = File::new();
        file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
        file.object(2, &pages("3 0 R 4 0 R"));
        file.object(11, "/ASCIIHexDecode");
        file.object(12, "1");
        let (first, second) = (page(100), page(200));
        let head = format!("{packed} 0 ");
        let data = format!("{head}{}", if packed == 3 { &first } else { &second });
        let hex: String = data.bytes().map(|b| format!("{b:02x}")).collect();
        let dict = format!("/Type /ObjStm /N 12 0 R /First {} /Filter 11 0 R /Length {}", head.len(), hex.len());
        file.object(10, &format!("<< {dict} >>\nstream\n{hex}\nendstream"));
        match packed {
            3 => {
                file.entries.push((3, 2, 10, 0));
                file.without_entry(4, &second);
            }
            _ => file.object(3, &first),
        }
        let base = file.finish();
        assert_eq!(widths(&base), [100.0], "{packed}");
        assert_eq!(damage(&base), Damage::Repairable, "{packed}");
        assert_eq!(widths(&repair(&base).unwrap()), [100.0, 200.0], "{packed}");
    }
}

#[test]
fn an_object_that_an_object_stream_has_nowhere_keeps_its_place() {
    let mut file = File::new();
    file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    file.object(2, &pages("3 0 R 4 0 R"));
    // Object 99 starts where the one before does.
    let (head, data) = ("2 0 99 0 3 5 ", format!("null {}", page(100)));
    let dict = format!("/Type /ObjStm /N 3 /First {} /Length {}", head.len(), head.len() + data.len());
    file.object(10, &format!("<< {dict} >>\nstream\n{head}{data}\nendstream"));
    // As if it had no place.
    file.entries.push((3, 2, 10, 1));
    file.without_entry(4, &page(200));
    let base = file.finish();
    assert_eq!(damage(&base), Damage::Repairable);
    assert_eq!(widths(&repair(&base).unwrap()), [100.0, 200.0]);
}

#[test]
fn a_file_made_to_be_slow_is_looked_through_in_time() {
    let many = |text: &str| {
        let mut file = with_first_page("");
        (0..20_000).for_each(|_| file.bytes.extend_from_slice(text.as_bytes()));
        file.finish()
    };
    let started = std::time::Instant::now();
    for text in [
        "9 0 obj << /A (",
        "9 0 obj << /A <",
        "9 0 obj % ",
        "9 0 obj << /Length 9 0 R >> stream\n",
        "9 0 obj << /Length 8 0 R >> stream\nendstream 8 0 obj 1 ",
        "9 0 obj [ << ",
    ] {
        damage(&many(text));
    }
    // Seconds each when an object without an end is read again and again.
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}
