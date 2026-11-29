//! Round trips of a text mark's colour set with `Edit::SetColour`: the result reopened, its
//! comments read and its pages drawn, on both xref kinds.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

mod common;

use pdfcore::{
    Bytes, Colour, Comment, CommentKind, Document, Edit, EditError, EditRestrictions, LocalTime, Point, TextMark,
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

/// The underline's colour in the fixture, as another app wrote it ([0 0.5 0]): off the palette.
const OFF_PALETTE_GREEN: Colour = Colour { r: 0, g: 128, b: 0 };
/// The palette's blue, as the viewer writes it.
const BLUE: Colour = Colour { r: 80, g: 170, b: 255 };
/// The palette's red.
const RED: Colour = Colour { r: 235, g: 50, b: 50 };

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

/// Setting the colour of the text mark on page `page` at place `order` to `colour`, now.
fn set_colour(page: usize, order: usize, colour: Colour) -> Edit {
    Edit::SetColour { page, order, colour, time: now() }
}

/// `bytes` with `edits` applied, reopened.
fn after(bytes: &Bytes, edits: &[Edit]) -> Document {
    Document::open(apply_edits(bytes, edits).unwrap()).unwrap()
}

#[test]
fn a_mark_from_another_app_reads_back_its_new_colour_dated_now_its_text_and_author_kept() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let underline = by_text(&doc, 0, "Is this the right word?");
    assert_eq!(underline.colour, Some(OFF_PALETTE_GREEN));
    let recoloured = at(&after(&base, &[set_colour(0, underline.order, BLUE)]), 0, underline.order);
    assert_eq!(recoloured.colour, Some(BLUE));
    assert_eq!(recoloured.kind, CommentKind::Underline);
    assert_eq!(recoloured.date.map(|d| d.to_string()).as_deref(), Some("2026-11-29 10:00"));
    assert_eq!((recoloured.text, recoloured.author), (underline.text, underline.author));
    assert_eq!(recoloured.area, underline.area, "it marks the same words");
}

/// The colours drawn over `comment`'s first part (the first line of its words) on page `page`.
fn colours_over(doc: &Document, page: usize, comment: &Comment) -> Vec<[u8; 3]> {
    // At four pixels per page point, so that a thin line shows its colour whole.
    const SCALE: f64 = 4.0;
    let img = doc.render(page, SCALE as f32);
    let r = comment.area.part_bounds()[0].scale_from_origin(SCALE);
    let mut colours = Vec::new();
    for y in (r.y0.ceil() as u32)..(r.y1.floor() as u32) {
        for x in (r.x0.ceil() as u32)..(r.x1.floor() as u32) {
            let i = ((y * img.width + x) * 4) as usize;
            colours.push([img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]);
        }
    }
    colours
}

/// Is `got` `want`, give or take rounding?
fn about(got: [u8; 3], want: Colour) -> bool {
    got.iter().zip([want.r, want.g, want.b]).all(|(&g, w)| g.abs_diff(w) <= 2)
}

#[test]
fn a_recoloured_highlight_is_drawn_in_its_new_colour_its_words_still_dark() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    // Anna's highlight without text, yellow ([1 0.9 0]).
    let plain = doc
        .comments(0)
        .into_iter()
        .find(|c| c.kind == CommentKind::Highlight && c.text.is_none())
        .expect("the plain highlight");
    let yellow = Colour { r: 255, g: 230, b: 0 };
    assert!(colours_over(&doc, 0, &plain).iter().any(|&c| about(c, yellow)), "yellow before");
    let edited = after(&base, &[set_colour(0, plain.order, BLUE)]);
    let colours = colours_over(&edited, 0, &plain);
    assert!(colours.iter().any(|&c| about(c, BLUE)), "blue after");
    assert!(!colours.iter().any(|&c| about(c, yellow)), "no yellow left");
    assert!(colours.iter().any(|c| c.iter().all(|&v| v < 80)), "its words still dark, under it");
}

#[test]
fn a_mark_made_earlier_in_the_list_takes_its_colour_on_both_xref_kinds() {
    let quad = [Point::new(72.0, 720.0), Point::new(200.0, 720.0), Point::new(72.0, 708.0), Point::new(200.0, 708.0)];
    let mark = Edit::AddTextMark(TextMark {
        kind: TextMarkKind::StrikeOut,
        colour: BLUE,
        author: Some("Anna".into()),
        time: now(),
        pages: vec![(0, vec![quad])],
    });
    for name in [COMMENTS, STREAM] {
        let base = fixture(name);
        let order = after(&base, std::slice::from_ref(&mark)).comments(0).last().expect("the mark").order;
        let edited = after(&base, &[mark.clone(), set_colour(0, order, RED)]);
        let now = at(&edited, 0, order);
        assert_eq!((now.kind, now.colour), (CommentKind::StrikeOut, Some(RED)), "{name}");
        assert!(colours_over(&edited, 0, &now).iter().any(|&c| about(c, RED)), "{name}: struck out in red");
    }
}

#[test]
fn only_a_text_mark_takes_a_colour() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let note = by_text(&doc, 0, "Please check this sentence.");
    assert_eq!(
        apply_edits(&base, &[set_colour(0, note.order, RED)]),
        Err(EditError::NotATextMark { page: 0, order: note.order })
    );
    let past = doc.comments(1).last().unwrap().order + 1;
    assert_eq!(apply_edits(&base, &[set_colour(1, past, RED)]), Err(EditError::NoSuchComment { page: 1, order: past }));
    assert_eq!(apply_edits(&base, &[set_colour(9, 0, RED)]), Err(EditError::NoSuchPage(9)));
}

#[test]
fn setting_a_colour_changes_only_its_page_and_follows_the_comments_restriction() {
    let edit = set_colour(2, 0, RED);
    assert_eq!(edit.changed_pages(), [2]);
    for r in [
        EditRestrictions::None,
        EditRestrictions::Encrypted,
        EditRestrictions::CertifiedDocMdp { p: 1 },
        EditRestrictions::CertifiedDocMdp { p: 3 },
        EditRestrictions::HasApprovalSignature,
    ] {
        assert_eq!(edit.allowed_by(r), r.can_edit_comments(), "{r:?}");
    }
}

#[test]
fn colour_edits_pass_qpdf_check_on_both_xref_kinds() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let underline = by_text(&doc, 0, "Is this the right word?");
    let head = by_text(&doc, 0, "The highlight and the note are one comment.");
    let out = apply_edits(&base, &[set_colour(0, underline.order, BLUE), set_colour(0, head.order, RED)]).unwrap();
    common::qpdf_check(&out, "comment-colour-table.pdf");

    let stream = fixture(STREAM);
    let quad = [Point::new(72.0, 720.0), Point::new(200.0, 720.0), Point::new(72.0, 708.0), Point::new(200.0, 708.0)];
    let mark = Edit::AddTextMark(TextMark {
        kind: TextMarkKind::Squiggly,
        colour: BLUE,
        author: Some("Anna".into()),
        time: now(),
        pages: vec![(0, vec![quad])],
    });
    let order = after(&stream, std::slice::from_ref(&mark)).comments(0).last().unwrap().order;
    let out = apply_edits(&stream, &[mark, set_colour(0, order, RED)]).unwrap();
    common::qpdf_check(&out, "comment-colour-stream.pdf");
}
