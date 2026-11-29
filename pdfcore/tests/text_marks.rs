//! Round trips of text marks (see the glossary): words of a page's text layer marked with
//! `Edit::AddTextMark`, the result reopened and rendered, on both xref kinds, and printed.

// Print ranges are page ranges, one of them a list of one.
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use pdfcore::{
    Bytes, Colour, Document, Edit, LocalTime, Rendered, TextMark, TextMarkKind, TextPage, apply_edits, pages_to_print,
};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The comments fixture: page 2 turned by `/Rotate 90`, page 3 with two paragraphs of plain text.
const COMMENTS: &str = "viewer-test-comments.pdf";
/// The xref stream fixture, its objects compressed.
const STREAM: &str = "viewer-test-xref-stream.pdf";

const YELLOW: Colour = Colour { r: 255, g: 230, b: 0 };

/// The glyphs of `text` that spell `needle` (spaces left out).
fn find(text: &TextPage, needle: &str) -> Range<usize> {
    let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
    let mut starts = Vec::new();
    let mut flat = String::new();
    for g in &text.glyphs {
        starts.push(flat.len());
        flat.push_str(&g.text);
    }
    let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on the page"));
    let first = starts.iter().position(|&s| s == at).expect("starts on a glyph");
    let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
    first..last + 1
}

/// A highlight by Anna over `needle` on each of `pages` of `doc`.
fn highlight(doc: &Document, pages: &[(usize, &str)]) -> Edit {
    Edit::AddTextMark(TextMark {
        kind: TextMarkKind::Highlight,
        colour: YELLOW,
        author: Some("Anna".into()),
        time: LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_794_834_180), utc_offset_minutes: 60 },
        pages: pages
            .iter()
            .map(|&(p, needle)| {
                let text = doc.text(p);
                (p, text.mark_quads(find(&text, needle)))
            })
            .collect(),
    })
}

const FIRST_PARAGRAPH: &str =
    "The first paragraph to mark runs over the end of this line and on to the next one, where it ends.";

/// The colour at page point (x, y) (origin top-left, as the page shows) of `page`, rendered at one
/// pixel per point.
fn colour_at(page: &Rendered, x: f64, y: f64) -> [u8; 3] {
    let i = ((y as u32 * page.width + x as u32) * 4) as usize;
    [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
}

/// Every pixel of `page` inside `r` (page points, as the page shows).
fn pixels_in(page: &Rendered, r: pdfcore::Rect) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    for y in r.y0.ceil() as u32..r.y1.floor() as u32 {
        for x in r.x0.ceil() as u32..r.x1.floor() as u32 {
            out.push(colour_at(page, f64::from(x), f64::from(y)));
        }
    }
    out
}

fn is_yellow([r, g, b]: [u8; 3]) -> bool {
    r > 230 && g > 200 && b < 60
}

/// Is it ink: dark in red, which a yellow highlight multiplies by 1 and so leaves as it was?
fn is_dark([r, _, _]: [u8; 3]) -> bool {
    r < 128
}

#[test]
fn a_highlight_tints_its_words_and_leaves_them_dark() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let text = doc.text(2);
    // The words as the selection shows them: the first line of the paragraph.
    let line = text.quads(find(&text, "The first paragraph to mark runs over the end of this line"))[0];
    let area = pdfcore::Rect::from_points(line[3], line[1]).inset(-1.0);
    let before = pixels_in(&doc.render(2, 1.0), area);
    assert!(!before.iter().any(|&c| is_yellow(c)), "no yellow before");
    let out = apply_edits(&base, &[highlight(&doc, &[(2, FIRST_PARAGRAPH)])]).unwrap();
    let after = pixels_in(&Document::open(out).unwrap().render(2, 1.0), area);
    let yellow = after.iter().filter(|&&c| is_yellow(c)).count();
    assert!(yellow * 2 > after.len(), "mostly yellow: {yellow} of {}", after.len());
    assert_eq!(
        before.iter().filter(|&&c| is_dark(c)).count(),
        after.iter().filter(|&&c| is_dark(c)).count(),
        "the words' ink as dark as before"
    );
}

#[test]
fn a_highlight_on_a_cropped_page_covers_its_words_as_they_show() {
    // The main fixture's page 2: a crop box 50 points in from the media box's corner.
    let base = fixture("viewer-test.pdf");
    let doc = Document::open(base.clone()).unwrap();
    let text = doc.text(1);
    let words = "Selections can continue from the first page onto";
    let shown = text.quads(find(&text, words))[0];
    let area = pdfcore::Rect::from_points(shown[3], shown[1]);
    let out = apply_edits(&base, &[highlight(&doc, &[(1, words)])]).unwrap();
    let after = pixels_in(&Document::open(out).unwrap().render(1, 1.0), area.inset(-1.0));
    let yellow = after.iter().filter(|&&c| is_yellow(c)).count();
    assert!(yellow * 2 > after.len(), "mostly yellow: {yellow} of {}", after.len());
}

#[test]
fn a_highlight_on_a_turned_page_covers_its_words_as_they_show() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let text = doc.text(1);
    let words = "Plain words on the turned page, to mark.";
    let shown = text.quads(find(&text, words))[0];
    let area = pdfcore::Rect::from_points(shown[3], shown[1]);
    assert!(area.width() > 5.0 * area.height(), "the words show across the turned page: {area:?}");
    let out = apply_edits(&base, &[highlight(&doc, &[(1, words)])]).unwrap();
    let after = pixels_in(&Document::open(out).unwrap().render(1, 1.0), area.inset(-1.0));
    let yellow = after.iter().filter(|&&c| is_yellow(c)).count();
    assert!(yellow * 2 > after.len(), "mostly yellow: {yellow} of {}", after.len());
}

#[test]
fn a_highlight_on_the_xref_stream_document_passes_qpdf_check_and_shows() {
    let base = fixture(STREAM);
    let doc = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[highlight(&doc, &[(0, "Compressed objects")])]).unwrap();
    qpdf_check(&out, "highlight-stream.pdf");
    let text = doc.text(0);
    let shown = text.quads(find(&text, "Compressed objects"))[0];
    let page = Document::open(out).unwrap().render(0, 1.0);
    let c = pdfcore::Rect::from_points(shown[3], shown[1]).center();
    // Between the lines of a letter, or on one: yellow or dark, not white.
    assert!(pixels_in(&page, pdfcore::Rect::from_center_size(c, (6.0, 4.0))).iter().any(|&c| is_yellow(c)));
}

#[test]
fn a_highlight_on_the_xref_table_document_passes_qpdf_check() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[highlight(&doc, &[(2, FIRST_PARAGRAPH), (1, "turned page")])]).unwrap();
    qpdf_check(&out, "highlight-table.pdf");
}

#[test]
fn a_printed_page_holds_its_new_highlight() {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[highlight(&doc, &[(2, FIRST_PARAGRAPH)])]).unwrap();
    let printed = Document::open(pages_to_print(&out, &[2..=2]).unwrap()).unwrap();
    assert_eq!(printed.page_count(), 1);
    let text = doc.text(2);
    let first = text.quads(find(&text, "The first paragraph"))[0];
    let page = printed.render(0, 1.0);
    let area = pdfcore::Rect::from_points(first[3], first[1]);
    assert!(pixels_in(&page, area).iter().filter(|&&c| is_yellow(c)).count() > 50, "the highlight prints");
}

/// Runs `qpdf --check` on `pdf`: it must find no errors and no warnings. Skipped (with a note)
/// where qpdf isn't installed.
fn qpdf_check(pdf: &[u8], name: &str) {
    let dir = std::env::temp_dir().join(format!("pdfcore-text-marks-{}", std::process::id()));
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

const BLUE: Colour = Colour { r: 0, g: 0, b: 255 };

/// Marks "The second paragraph…" on the comments fixture's page 3 with a blue mark of `kind`,
/// renders it at 4 pixels per point, and gives for each blue pixel in the line's box how far up
/// the box it is (0 its bottom, 1 its top), and the box's width in pixels.
fn blue_heights(kind: TextMarkKind) -> (Vec<f64>, f64) {
    let base = fixture(COMMENTS);
    let doc = Document::open(base.clone()).unwrap();
    let text = doc.text(2);
    let words = find(&text, "The second paragraph to mark is one line.");
    let [bs, be, _, ts] = text.quads(words.clone())[0];
    let edit = Edit::AddTextMark(TextMark {
        kind,
        colour: BLUE,
        author: None,
        time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
        pages: vec![(2, text.mark_quads(words))],
    });
    let page = Document::open(apply_edits(&base, &[edit]).unwrap()).unwrap().render(2, 4.0);
    let (top, bottom) = (ts.y * 4.0, bs.y * 4.0);
    let mut heights = Vec::new();
    for y in top.floor() as u32..bottom.ceil() as u32 {
        for x in (bs.x * 4.0) as u32..(be.x * 4.0) as u32 {
            let i = ((y * page.width + x) * 4) as usize;
            let [r, g, b] = [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]];
            if b > 200 && r < 120 && g < 120 {
                heights.push((bottom - (f64::from(y) + 0.5)) / (bottom - top));
            }
        }
    }
    (heights, (be.x - bs.x) * 4.0)
}

#[test]
fn an_underline_is_a_line_just_above_the_bottom_of_its_words() {
    let (heights, width) = blue_heights(TextMarkKind::Underline);
    assert!(heights.len() as f64 > width, "a line along the words: {} pixels", heights.len());
    assert!(heights.iter().all(|&h| (0.0..0.2).contains(&h)), "near the bottom: {heights:?}");
}

#[test]
fn a_strike_out_is_a_line_through_the_middle_of_its_words() {
    let (heights, width) = blue_heights(TextMarkKind::StrikeOut);
    assert!(heights.len() as f64 > width, "a line along the words: {} pixels", heights.len());
    assert!(heights.iter().all(|&h| (0.4..0.6).contains(&h)), "through the middle: {heights:?}");
}

#[test]
fn a_squiggly_underline_zigzags_along_the_bottom_of_its_words() {
    let (heights, width) = blue_heights(TextMarkKind::Squiggly);
    assert!(heights.len() as f64 > width, "along the words: {} pixels", heights.len());
    assert!(heights.iter().all(|&h| (0.0..0.25).contains(&h)), "near the bottom: {heights:?}");
    let (low, high) = heights.iter().fold((1.0f64, 0.0f64), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    let thickness = 0.05;
    assert!(high - low > thickness * 1.5, "it swings up and down: {low}..{high}");
}

#[test]
fn a_highlight_has_nothing_but_its_fill() {
    let (heights, _) = blue_heights(TextMarkKind::Highlight);
    // Blue multiplied with white is blue: the whole box.
    assert!(heights.iter().any(|&h| h > 0.8) && heights.iter().any(|&h| h < 0.2));
}

/// Each of page `page`'s comments that react, as (its place in `/Annots`, kind, author).
fn places(doc: &Document, page: usize) -> Vec<(usize, pdfcore::CommentKind, Option<String>)> {
    doc.comments(page).into_iter().map(|c| (c.order, c.kind, c.author)).collect()
}

/// `doc`'s bytes after `edits`, reopened.
fn after(doc: &Bytes, edits: &[Edit]) -> Document {
    Document::open(apply_edits(doc, edits).expect("the edits apply")).expect("the result opens")
}

#[test]
fn a_new_mark_reacts_at_the_end_of_its_pages_annotations_and_the_others_keep_their_places() {
    let bytes = fixture(COMMENTS);
    let doc = Document::open(bytes.clone()).unwrap();
    let before = places(&doc, 1);
    assert!(!before.is_empty(), "page 2 has a comment already");
    let mark = highlight(&doc, &[(1, "turned page")]);
    let marked = after(&bytes, std::slice::from_ref(&mark));
    let got = places(&marked, 1);
    assert_eq!(got[..before.len()], before[..], "the comments already there keep their places");
    let annots = got.len();
    assert_eq!(annots, before.len() + 1, "the new mark reacts, though it has no text");
    let (order, kind, author) = &got[annots - 1];
    assert_eq!((kind, author.as_deref()), (&pdfcore::CommentKind::Highlight, Some("Anna")));
    assert!(*order > before.last().unwrap().0, "last in the page's annotation order: {order}");
    // Two marks on the page: each keeps the place it got.
    let second = highlight(&doc, &[(1, "Plain words")]);
    let twice = places(&after(&bytes, &[mark.clone(), second]), 1);
    assert_eq!(twice[..annots], got[..], "the first mark stays where it was");
    assert_eq!(twice.len(), annots + 1);
}

#[test]
fn comments_keep_their_places_on_their_pages_as_pages_move_go_and_come_in() {
    let bytes = fixture(COMMENTS);
    let doc = Document::open(bytes.clone()).unwrap();
    let (first, second) = (places(&doc, 0), places(&doc, 1));
    let mark = highlight(&doc, &[(1, "turned page")]);
    let marked = places(&after(&bytes, std::slice::from_ref(&mark)), 1);
    // Page 2 (marked) first, then page 1.
    let n = doc.page_count();
    let mut new_order: Vec<usize> = (0..n).collect();
    new_order.swap(0, 1);
    let reordered = after(&bytes, &[mark.clone(), Edit::ReorderPages { new_order }]);
    assert_eq!((places(&reordered, 0), places(&reordered, 1)), (marked.clone(), first.clone()));
    // Page 1 deleted: page 2 is the first.
    let deleted = after(&bytes, &[mark.clone(), Edit::DeletePages { pages: vec![0] }]);
    assert_eq!(places(&deleted, 0), marked);
    // The comments document inserted before itself: its pages' comments come in with theirs.
    let inserted = after(&bytes, &[Edit::InsertPages { at: 0, sources: vec![bytes.clone()] }, mark_on(&doc, n + 1)]);
    assert_eq!((places(&inserted, 0), places(&inserted, 1)), (first.clone(), second.clone()));
    assert_eq!(places(&inserted, n), first, "the document's own first page, after the inserted ones");
    assert_eq!(places(&inserted, n + 1), marked, "a mark on a page after inserted ones");
}

/// A highlight over "turned page" on what is page 2 of `doc`, now page `page` of the edited document.
fn mark_on(doc: &Document, page: usize) -> Edit {
    let Edit::AddTextMark(mut mark) = highlight(doc, &[(1, "turned page")]) else { unreachable!() };
    mark.pages[0].0 = page;
    Edit::AddTextMark(mark)
}
