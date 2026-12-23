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
        let base = (1..table_len(&right)).map(|n| without_entries(&right, n, &[1]));
        let base = base.into_iter().find(opens_damaged).unwrap_or_else(|| panic!("{name}: no damage"));
        assert_eq!(damage(&base), Damage::Beyond, "{name}");
        assert_eq!(repair(&base).err(), Some(EditError::Damaged), "{name}");
        assert_eq!(apply_edits(&base, &edits()[2..]).err(), Some(EditError::Damaged), "{name}");
        assert_eq!(prepare_save(&base).bytes, base, "{name}");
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
