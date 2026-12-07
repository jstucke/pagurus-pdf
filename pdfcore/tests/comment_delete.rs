//! Round trips of `Edit::DeleteComment`: the comment goes with its replies, popup and group, the
//! result reopened and its comments read, on both xref kinds.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use pdfcore::{
    Bytes, Color, Document, Edit, EditError, EditRestrictions, LocalTime, Point, TextMark, TextMarkKind, apply_edits,
};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The comments fixture.
const COMMENTS: &str = "viewer-test-comments.pdf";
/// The xref stream fixture, its objects compressed.
const STREAM: &str = "viewer-test-xref-stream.pdf";

/// 2026-11-29 09:00 UTC.
fn now() -> LocalTime {
    LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_795_942_800), utc_offset_minutes: 60 }
}

/// Deleting the comment on page `page` at place `order`.
fn delete(page: usize, order: usize) -> Edit {
    Edit::DeleteComment { page, order }
}

/// `bytes` with `edits` applied, reopened.
fn after(bytes: &Bytes, edits: &[Edit]) -> Document {
    Document::open(apply_edits(bytes, edits).unwrap()).unwrap()
}

/// The texts of page `page`'s comments, in order (`-` for one without).
fn texts(doc: &Document, page: usize) -> Vec<String> {
    doc.comments(page).into_iter().map(|c| c.text.unwrap_or_else(|| "-".into())).collect()
}

/// The place of the comment on page 1 of `doc` whose text starts with `start`.
fn order_of(doc: &Document, start: &str) -> usize {
    doc.comments(0)
        .into_iter()
        .find(|c| c.text.as_deref().is_some_and(|t| t.starts_with(start)))
        .unwrap_or_else(|| panic!("no comment saying {start:?}"))
        .order
}

#[test]
fn a_deleted_note_goes_with_its_replies_review_states_and_popup_the_rest_staying() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = order_of(&doc, "Please check this sentence.");
    // The note, Ben's reply, Anna's answer to it, three review states, and the popup (last). Page
    // 2's highlight is among the fixture's annotations, so the places after it are one less.
    assert_eq!(doc.deleted_with(0, note), [0, 1, 13, 14, 15, 16, 32]);
    let edited = after(&base, &[delete(0, note)]);
    let mut want = texts(&doc, 0);
    want.remove(0);
    assert_eq!(texts(&edited, 0), want);
    // The later ones moved up by the entries that went before them.
    assert_eq!(order_of(&edited, "Delete this phrase."), order_of(&doc, "Delete this phrase.") - 2);
    assert_eq!(order_of(&edited, "Words written onto"), order_of(&doc, "Words written onto") - 6);
    assert_eq!(texts(&edited, 1), texts(&doc, 1), "the other pages keep theirs");
}

#[test]
fn a_deleted_group_head_takes_its_members_and_a_text_box_its_reply() {
    let doc = Document::open(fixture(COMMENTS)).unwrap();
    // The highlight heading a group with a note, and the text box with a reply.
    assert_eq!(doc.deleted_with(0, order_of(&doc, "The highlight and the note")), [20, 21]);
    assert_eq!(doc.deleted_with(0, order_of(&doc, "More words on the page.")), [18, 19]);
    assert_eq!(doc.deleted_with(0, order_of(&doc, "Delete this phrase.")), [4], "alone");
    assert!(doc.deleted_with(0, 99).is_empty(), "no annotation there");
}

#[test]
fn a_comment_edited_then_deleted_is_gone_and_one_deleted_names_the_places_it_left() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = order_of(&doc, "Please check this sentence.");
    let strike = order_of(&doc, "Delete this phrase.");
    let set_text = Edit::SetText { page: 0, order: note, text: "Changed first.".into(), time: now() };
    // After the note's delete, the strike-out is two places up.
    let edited = after(&base, &[set_text, delete(0, note), delete(0, strike - 2)]);
    let want: Vec<String> = texts(&doc, 0)
        .into_iter()
        .filter(|t| t != "Please check this sentence." && t != "Delete this phrase.")
        .collect();
    assert_eq!(texts(&edited, 0), want);
}

/// A blue highlight on page `page`, over the top of the page.
fn mark_on(page: usize) -> Edit {
    let quad = [Point::new(72.0, 720.0), Point::new(200.0, 720.0), Point::new(72.0, 708.0), Point::new(200.0, 708.0)];
    Edit::AddTextMark(TextMark {
        kind: TextMarkKind::Highlight,
        color: Color { r: 80, g: 170, b: 255 },
        author: Some("Anna".into()),
        time: now(),
        pages: vec![(page, vec![quad])],
    })
}

#[test]
fn a_mark_added_and_deleted_in_one_list_is_never_written_on_both_xref_kinds() {
    for name in [COMMENTS, STREAM] {
        let base = fixture(name);
        let doc = Document::open(base.clone()).unwrap();
        let order = after(&base, &[mark_on(0)]).comments(0).last().expect("the mark").order;
        let recolor = Edit::SetColor { page: 0, order, color: Color { r: 235, g: 50, b: 50 }, time: now() };
        let out = apply_edits(&base, &[mark_on(0), recolor, delete(0, order)]).unwrap();
        let update = String::from_utf8_lossy(&out[base.len()..]);
        assert!(!update.contains("/Highlight") && !update.contains("/Form"), "{name}: {update}");
        let edited = Document::open(out).unwrap();
        assert_eq!(texts(&edited, 0), texts(&doc, 0), "{name}");
    }
}

#[test]
fn a_comment_deleted_on_the_xref_stream_kind_goes() {
    let base = fixture(STREAM);
    let doc = Document::open(base.clone()).unwrap();
    let first = doc.comments(0).first().expect("a comment").order;
    let edited = after(&base, &[delete(0, first)]);
    assert_eq!(edited.comments(0).len(), doc.comments(0).len() - 1);
}

#[test]
fn a_comment_the_page_doesnt_have_is_an_error() {
    let base = fixture(COMMENTS);
    assert_eq!(apply_edits(&base, &[delete(0, 99)]), Err(EditError::NoSuchComment { page: 0, order: 99 }));
    assert_eq!(apply_edits(&base, &[delete(9, 0)]), Err(EditError::NoSuchPage(9)));
}

#[test]
fn deleting_changes_only_its_page_and_follows_the_comments_restriction() {
    let edit = delete(2, 0);
    assert_eq!(edit.changed_pages(), [2]);
    for r in [
        EditRestrictions::None,
        EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: false },
        EditRestrictions::CertifiedDocMdp { p: 1 },
        EditRestrictions::CertifiedDocMdp { p: 3 },
        EditRestrictions::HasApprovalSignature,
        EditRestrictions::UsageRights,
    ] {
        assert_eq!(edit.allowed_by(r), r.can_edit_comments(), "{r:?}");
    }
}

#[test]
fn comment_deletions_and_signed_comment_updates_pass_qpdf_check() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = order_of(&doc, "Please check this sentence.");
    let out = apply_edits(&base, &[delete(0, note)]).unwrap();
    common::qpdf_check(&out, "comment-delete-table.pdf");

    let stream = fixture(STREAM);
    let stream_doc = Document::open(stream.clone()).unwrap();
    let first = order_of(&stream_doc, "A note on page one");
    let out = apply_edits(&stream, &[delete(0, first)]).unwrap();
    common::qpdf_check(&out, "comment-delete-stream.pdf");

    // Signed and P=3 certified documents keep every original byte untouched as an exact prefix.
    for name in ["viewer-test-signed.pdf", "viewer-test-certified-comments.pdf"] {
        let signed = fixture(name);
        let first_order = after(&signed, &[mark_on(0)]).comments(0).last().unwrap().order;
        let second_order = after(&signed, &[mark_on(0), mark_on(0)]).comments(0).last().unwrap().order;
        let out = apply_edits(
            &signed,
            &[
                mark_on(0),
                mark_on(0),
                Edit::SetText { page: 0, order: first_order, text: "Checked.".into(), time: now() },
                Edit::SetColor { page: 0, order: first_order, color: Color { r: 235, g: 50, b: 50 }, time: now() },
                delete(0, second_order),
            ],
        )
        .unwrap();
        assert!(out.starts_with(&signed), "{name}: incremental update keeps every signed byte intact");
        common::qpdf_check(&out, name);
    }
}
