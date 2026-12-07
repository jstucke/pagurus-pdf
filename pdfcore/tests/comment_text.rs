//! Round trips of a comment's text set with `Edit::SetText`: the result reopened and its comments
//! read, on both xref kinds.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use pdfcore::{
    Bytes, Color, Comment, CommentKind, Document, Edit, EditError, EditRestrictions, LocalTime, Point, TextMark,
    TextMarkKind, apply_edits,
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
const TIMESTAMP: u64 = 1_795_942_800;

/// [`TIMESTAMP`] in a time zone an hour ahead of UTC: 10:00 there.
fn now() -> LocalTime {
    LocalTime { time: UNIX_EPOCH + Duration::from_secs(TIMESTAMP), utc_offset_minutes: 60 }
}

/// The comment on page `page` of `doc` whose text starts with `start`.
fn by_text(doc: &Document, page: usize, start: &str) -> Comment {
    doc.comments(page)
        .into_iter()
        .find(|c| c.text.as_deref().is_some_and(|t| t.starts_with(start)))
        .unwrap_or_else(|| panic!("no comment saying {start:?} on page {page}"))
}

/// The comment at place `order` on page `page` of `doc`.
fn at(doc: &Document, page: usize, order: usize) -> Comment {
    doc.comments(page).into_iter().find(|c| c.order == order).unwrap_or_else(|| panic!("no comment {order}"))
}

/// Setting the text of the comment on page `page` at place `order` to `text`, now.
fn set_text(page: usize, order: usize, text: &str) -> Edit {
    Edit::SetText { page, order, text: text.into(), time: now() }
}

/// `bytes` with `edits` applied, reopened.
fn after(bytes: &Bytes, edits: &[Edit]) -> Document {
    Document::open(apply_edits(bytes, edits).unwrap()).unwrap()
}

#[test]
fn a_comments_new_text_reads_back_its_author_kept_and_its_date_now() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = by_text(&doc, 0, "Please check this sentence.");
    let edited = after(&base, &[set_text(0, note.order, "Checked:\nit reads well.")]);
    let now = at(&edited, 0, note.order);
    assert_eq!(now.text.as_deref(), Some("Checked:\nit reads well."), "its line break kept");
    assert_eq!(now.author.as_deref(), Some("Anna"));
    assert_eq!(now.date.map(|d| d.to_string()).as_deref(), Some("2026-11-29 10:00"));
    assert_eq!(now.replies, note.replies, "its replies untouched");
}

#[test]
fn new_text_drops_the_rich_text_that_other_viewers_would_show_instead() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let underline = by_text(&doc, 0, "Is this the right word?");
    assert!(String::from_utf8_lossy(&base).contains("/RC (<body>"), "the fixture's underline has rich text");
    let out = apply_edits(&base, &[set_text(0, underline.order, "The right word.")]).unwrap();
    let update = String::from_utf8_lossy(&out[base.len()..]);
    assert!(update.contains("(The right word.)"), "the new text is in the update");
    assert!(!update.contains("/RC"), "its rich text isn't: {update}");
    assert!(!update.contains("/Annots"), "nor its page, whose annotations stay as they were: {update}");
    assert_eq!(at(&Document::open(out).unwrap(), 0, underline.order).text.as_deref(), Some("The right word."));
}

#[test]
fn clearing_a_comments_text_leaves_it_a_comment_without_text() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = by_text(&doc, 0, "Please check this sentence.");
    let cleared = at(&after(&base, &[set_text(0, note.order, " \n ")]), 0, note.order);
    assert_eq!((cleared.kind, cleared.text, cleared.author.as_deref()), (CommentKind::Note, None, Some("Anna")));
}

#[test]
fn a_groups_text_is_its_heads_and_the_group_stays_one_comment() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let head = by_text(&doc, 0, "The highlight and the note are one comment.");
    let edited = after(&base, &[set_text(0, head.order, "Still one comment.")]);
    let now = at(&edited, 0, head.order);
    assert_eq!(now.text.as_deref(), Some("Still one comment."));
    assert_eq!(now.area, head.area, "the note grouped with it still is");
    assert_eq!(edited.comments(0).len(), doc.comments(0).len());
}

/// A yellow highlight by Anna over one made-up line near the top of page `page`.
fn mark_on(page: usize) -> Edit {
    let quad = [Point::new(72.0, 720.0), Point::new(200.0, 720.0), Point::new(72.0, 708.0), Point::new(200.0, 708.0)];
    Edit::AddTextMark(TextMark {
        kind: TextMarkKind::Highlight,
        color: Color { r: 255, g: 230, b: 0 },
        author: Some("Anna".into()),
        time: now(),
        pages: vec![(page, vec![quad])],
    })
}

#[test]
fn a_mark_made_earlier_in_the_list_takes_its_text_on_both_xref_kinds() {
    for name in [COMMENTS, STREAM] {
        let base = fixture(name);
        let marked = after(&base, &[mark_on(0)]);
        let order = marked.comments(0).last().expect("the mark").order;
        let edited = after(&base, &[mark_on(0), set_text(0, order, "Marked, then said why.")]);
        let mark = at(&edited, 0, order);
        assert_eq!(
            (mark.kind, mark.text.as_deref()),
            (CommentKind::Highlight, Some("Marked, then said why.")),
            "{name}"
        );
    }
}

#[test]
fn a_comment_on_a_moved_page_is_named_by_the_pages_number_after_the_move() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let sideways = by_text(&doc, 1, "Sideways, and still here.");
    // Page 2 is first after the reorder.
    let mut new_order: Vec<usize> = (0..doc.page_count()).collect();
    new_order.swap(0, 1);
    let edited =
        after(&base, &[Edit::ReorderPages { new_order }, set_text(0, sideways.order, "Moved, and still here.")]);
    assert_eq!(at(&edited, 0, sideways.order).text.as_deref(), Some("Moved, and still here."));
}

#[test]
fn a_comment_the_page_doesnt_have_is_an_error() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let past = doc.comments(1).last().unwrap().order + 1;
    assert_eq!(
        apply_edits(&base, &[set_text(1, past, "No one.")]),
        Err(EditError::NoSuchComment { page: 1, order: past })
    );
    assert_eq!(apply_edits(&base, &[set_text(9, 0, "No page.")]), Err(EditError::NoSuchPage(9)));
}

#[test]
fn setting_text_changes_only_its_page_and_follows_the_comments_restriction() {
    let edit = set_text(2, 0, "Text.");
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
fn text_in_any_script_keeps_its_lines_written_as_acrobat_writes_them() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = by_text(&doc, 0, "Please check this sentence.");
    let out = apply_edits(&base, &[set_text(0, note.order, "Zoë\nGrüße\r\nდიახ")]).unwrap();
    // UTF-16 with its byte order mark, which the writer escapes: a line break is `\000\r`.
    let update = String::from_utf8_lossy(&out[base.len()..]);
    assert!(update.contains("(\\376\\377\\000Z"), "UTF-16: {update}");
    assert_eq!(update.matches("\\000\\r").count(), 2, "lines a \\r apart: {update}");
    assert!(!update.contains("\\000\\n"), "no \\n: {update}");
    let edited = Document::open(out).unwrap();
    assert_eq!(at(&edited, 0, note.order).text.as_deref(), Some("Zoë\nGrüße\nდიახ"));
}

#[test]
fn a_comment_on_an_inserted_page_takes_its_text_and_one_on_a_deleted_page_goes_with_it() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let n = doc.page_count();
    let note = by_text(&doc, 0, "Please check this sentence.");
    // The document's own pages again, after it: its first page is page `n` now.
    let insert = Edit::InsertPages { at: n, sources: vec![base.clone()] };
    let edited = after(&base, &[insert.clone(), set_text(n, note.order, "On the copy.")]);
    assert_eq!(at(&edited, n, note.order).text.as_deref(), Some("On the copy."));
    assert_eq!(at(&edited, 0, note.order).text.as_deref(), Some("Please check this sentence."), "not on page 1");
    // Its text set, then its page deleted: nothing of it is left to show.
    let gone = after(&base, &[set_text(0, note.order, "Then deleted."), Edit::DeletePages { pages: vec![0] }]);
    assert_eq!(gone.page_count(), n - 1);
    assert!((0..n - 1).all(|p| gone.comments(p).iter().all(|c| c.text.as_deref() != Some("Then deleted."))));
}

#[test]
fn comment_text_edits_pass_qpdf_check_on_both_xref_kinds() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = by_text(&doc, 0, "Please check this sentence.");
    let underline = by_text(&doc, 0, "Is this the right word?");
    let head = by_text(&doc, 0, "The highlight and the note are one comment.");
    let out = apply_edits(
        &base,
        &[
            set_text(0, note.order, "Zoë\nGrüße\nდიახ"),
            set_text(0, underline.order, "Plain text now."),
            set_text(0, head.order, ""),
        ],
    )
    .unwrap();
    common::qpdf_check(&out, "comment-text-table.pdf");

    let stream = fixture(STREAM);
    let stream_doc = Document::open(stream.clone()).unwrap();
    let stream_note = by_text(&stream_doc, 0, "A note on page one").order;
    let out = apply_edits(&stream, &[set_text(0, stream_note, "Updated:\ncompressed note.")]).unwrap();
    common::qpdf_check(&out, "comment-text-stream.pdf");
}
