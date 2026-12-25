//! App tests for text marks (see the glossary): Ctrl+H highlights the selection and clears it,
//! as one undo step however many pages it covers, mixed with page edits and across saves, and
//! only where the document allows comments. Checked in what other viewers see: the document's
//! bytes as they stand, rendered afresh.

use std::fs;
use std::ops::Range;

use pdfcore::{Document, Rect};

use super::edits::{redo_key, sizes, undo_key};
use super::pages::{SIX_PAGES, open_pages};
use super::read_only::{CERTIFIED, CERTIFIED_COMMENTS, ENCRYPTED, SIGNED};
use super::save::{TempDir, ctrl_s};
use super::*;
use crate::selection::{Caret, Selection};

/// The open document as its bytes now stand, opened afresh.
pub(super) fn reopened(rt: &Runtime<State>) -> Document {
    Document::open(rt.state.doc.as_ref().unwrap().bytes.clone()).unwrap()
}

/// The glyphs of page `page`'s text that spell `needle` (spaces left out).
pub(super) fn glyphs(doc: &Document, page: usize, needle: &str) -> Range<usize> {
    let text = doc.text(page);
    let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
    let flat: String = text.glyphs.iter().map(|g| g.text.as_str()).collect();
    let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on page {}", page + 1));
    let mut starts = Vec::new();
    let mut len = 0;
    for g in &text.glyphs {
        starts.push(len);
        len += g.text.len();
    }
    let first = starts.iter().position(|&s| s == at).unwrap();
    let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
    first..last + 1
}

/// Selects from the start of `from` on its page to the end of `to` on its page.
pub(super) fn select(rt: &mut Runtime<State>, (page_a, from): (usize, &str), (page_b, to): (usize, &str)) {
    let doc = reopened(rt);
    let anchor = Caret { page: page_a, idx: glyphs(&doc, page_a, from).start };
    let focus = Caret { page: page_b, idx: glyphs(&doc, page_b, to).end };
    rt.update(|s, _| s.per_doc.sel = Some(Selection { anchor, focus }));
    rt.frame(1.0 / 60.0);
}

pub(super) fn select_on(rt: &mut Runtime<State>, page: usize, words: &str) {
    select(rt, (page, words), (page, words));
}

pub(super) fn ctrl_h(rt: &mut Runtime<State>) {
    command(rt, 'h');
    settle(rt);
}

/// Are words `needle` on page `page` highlighted in yellow, as a fresh render of the document's
/// bytes shows them: most of their first line's box?
fn highlighted(rt: &Runtime<State>, page: usize, needle: &str) -> bool {
    highlighted_in(&reopened(rt), page, needle)
}

/// [`highlighted`] in document `doc`.
fn highlighted_in(doc: &Document, page: usize, needle: &str) -> bool {
    let text = doc.text(page);
    let [_, be, _, ts] = text.quads(glyphs(doc, page, needle))[0];
    let area = Rect::from_points(ts, be);
    let image = doc.render(page, 1.0);
    let (mut yellow, mut all) = (0, 0);
    for y in area.y0.ceil() as u32..area.y1.floor() as u32 {
        for x in area.x0.ceil() as u32..area.x1.floor() as u32 {
            let i = ((y * image.width + x) * 4) as usize;
            let [r, g, b] = [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]];
            yellow += usize::from(r > 230 && g > 200 && b < 60);
            all += 1;
        }
    }
    yellow * 2 > all
}

/// The comments document's page 3: two paragraphs of plain text, the first over a line break.
const FIRST: &str = "The first paragraph to mark runs over the end of this line";
const FIRST_END: &str = "and on to the next one, where it ends.";
const SECOND: &str = "The second paragraph to mark is one line.";

#[test]
fn ctrl_h_highlights_the_selection_line_by_line_in_yellow_and_clears_it() {
    let mut rt = app_on(SIX_PAGES);
    rt.state.author = Some("Test Reader".into());
    select(&mut rt, (2, FIRST), (2, FIRST_END));
    assert!(!highlighted(&rt, 2, FIRST));
    ctrl_h(&mut rt);
    assert!(highlighted(&rt, 2, FIRST), "the first line");
    assert!(highlighted(&rt, 2, FIRST_END), "the second line");
    assert!(!highlighted(&rt, 2, SECOND), "only what was selected");
    assert!(rt.state.per_doc.sel.is_none(), "the selection cleared");
    assert_eq!(rt.state.window_title().as_deref(), Some("• viewer-test-comments.pdf – Pagurus PDF"));
    let bytes = rt.state.doc.as_ref().unwrap().bytes.clone();
    assert!(String::from_utf8_lossy(&bytes).contains("/T (Test Reader)"), "by the reader");
}

#[test]
fn a_highlight_renders_only_its_page_and_thumbnail_again() {
    let mut rt = app_on(SIX_PAGES);
    open_pages(&mut rt);
    let page = |rt: &Runtime<State>, i: usize| {
        let p = &rt.state.doc.as_ref().unwrap().pages[i];
        (p.id, p.pixels.clone(), p.thumb.clone(), p.text.clone().expect("its text"))
    };
    let (id, pixels, thumb, text) = page(&rt, 1);
    let (_, pixels0, thumb0, _) = page(&rt, 0);
    select_on(&mut rt, 0, "A note with a reply");
    ctrl_h(&mut rt);
    assert!(highlighted(&rt, 0, "A note with a reply"));
    let (id2, pixels2, thumb2, text2) = page(&rt, 1);
    assert_eq!(id2, id);
    // What's set in the old images shows in page 2's: the same ones, not rendered again.
    pixels.set(3, 3, vec![0; 36]);
    thumb.set(5, 5, vec![0; 100]);
    assert_eq!((pixels2.size(), thumb2.size()), ((3, 3), (5, 5)), "page 2 not rendered again");
    assert!(Arc::ptr_eq(&text, &text2), "nor its text extracted again");
    // Page 1's came again: setting the old ones doesn't show in them.
    let (_, pixels1, thumb1, _) = page(&rt, 0);
    pixels0.set(3, 3, vec![0; 36]);
    thumb0.set(5, 5, vec![0; 100]);
    assert_ne!(pixels1.size(), (3, 3), "page 1 rendered again");
    assert_ne!(thumb1.size(), (5, 5), "and its thumbnail");
}

#[test]
fn a_highlight_across_pages_is_one_undo_step() {
    let mut rt = app_on(SIX_PAGES);
    let (on_2, on_3) = ("Plain words on the turned page", "Page 3 is here");
    select(&mut rt, (1, on_2), (2, on_3));
    ctrl_h(&mut rt);
    assert!(highlighted(&rt, 1, on_2) && highlighted(&rt, 2, on_3), "a mark on each page");
    undo_key(&mut rt);
    assert!(!highlighted(&rt, 1, on_2) && !highlighted(&rt, 2, on_3), "both gone");
    assert!(!rt.state.can_undo() && !rt.state.dirty());
    redo_key(&mut rt);
    assert!(highlighted(&rt, 1, on_2) && highlighted(&rt, 2, on_3), "both back");
}

#[test]
fn a_highlight_undoes_and_redoes_in_turn_with_a_page_rotation() {
    let mut rt = app_on(SIX_PAGES);
    let before = sizes(&rt);
    select_on(&mut rt, 2, SECOND);
    ctrl_h(&mut rt);
    rt.update(|s, tx| s.rotate_pages(vec![2], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    let turned = sizes(&rt);
    assert_eq!(turned[2], [before[2][1], before[2][0]]);
    assert!(highlighted(&rt, 2, SECOND), "turned with its page");
    undo_key(&mut rt);
    assert_eq!(sizes(&rt), before, "the rotation undone first");
    assert!(highlighted(&rt, 2, SECOND));
    undo_key(&mut rt);
    assert!(!highlighted(&rt, 2, SECOND), "then the highlight");
    redo_key(&mut rt);
    redo_key(&mut rt);
    assert_eq!(sizes(&rt), turned);
    assert!(highlighted(&rt, 2, SECOND));
}

#[test]
fn a_saved_highlight_is_in_the_file_and_still_undoes() {
    let dir = TempDir::new("highlight");
    let path = dir.copy_fixture(SIX_PAGES, "marked.pdf");
    let mut rt = app_on(path.to_str().unwrap());
    select_on(&mut rt, 2, SECOND);
    ctrl_h(&mut rt);
    ctrl_s(&mut rt);
    // The first save in place asks first.
    press_key(&mut rt, Key::Enter);
    assert!(!rt.state.dirty());
    let saved = Document::open(Arc::new(fs::read(&path).unwrap())).unwrap();
    assert!(highlighted_in(&saved, 2, SECOND), "in the saved file");
    undo_key(&mut rt);
    assert!(!highlighted(&rt, 2, SECOND), "undone after the save");
    assert!(rt.state.dirty());
}

#[test]
fn ctrl_h_without_a_selection_does_nothing() {
    let mut rt = app_on(SIX_PAGES);
    ctrl_h(&mut rt);
    assert!(!rt.state.dirty() && !rt.state.can_undo());
}

#[test]
fn ctrl_h_marks_nothing_where_comments_cant_change() {
    for path in [ENCRYPTED, CERTIFIED] {
        let mut rt = app_on(path);
        let first = reopened(&rt).text(0).text().split_whitespace().next().unwrap().to_string();
        select_on(&mut rt, 0, &first);
        ctrl_h(&mut rt);
        assert!(!rt.state.dirty(), "{path}: nothing marked");
        assert!(rt.state.per_doc.sel.is_some(), "{path}: the selection stays");
    }
}

#[test]
fn ctrl_h_marks_a_document_certified_to_allow_comments_and_an_approval_signed_one() {
    for path in [CERTIFIED_COMMENTS, SIGNED] {
        let mut rt = app_on(path);
        let first = reopened(&rt).text(0).text().split_whitespace().next().unwrap().to_string();
        select_on(&mut rt, 0, &first);
        ctrl_h(&mut rt);
        assert!(rt.state.dirty(), "{path}: marked");
        assert!(highlighted(&rt, 0, &first), "{path}");
    }
}

#[test]
fn select_all_then_ctrl_h_waits_for_every_pages_text_and_highlights_them_all_as_one_step() {
    let mut rt = app_on(SIX_PAGES);
    // Only page 1 near the view, and no page's text there yet.
    rt.state.viewport = [WINDOW.0, 200.0];
    rt.state.doc.as_mut().unwrap().pages.iter_mut().for_each(|p| p.text = None);
    command(&mut rt, 'a');
    ctrl_h(&mut rt);
    assert!(rt.state.per_doc.mark_pending.is_none());
    assert!(highlighted(&rt, 2, SECOND) && highlighted(&rt, 5, "Page 6 is here"), "far pages too");
    undo_key(&mut rt);
    assert!(!rt.state.can_undo(), "one step");
    assert!(!highlighted(&rt, 5, "Page 6 is here"));
}

#[test]
fn a_highlight_and_its_undo_keep_the_view_where_it_was() {
    let mut rt = app_on(SIX_PAGES);
    // Partway down page 1, its marked line still in view.
    key(&mut rt, Key::Down);
    settle(&mut rt);
    let at = rt.state.scroll.get();
    assert!(at[1] > 0.0, "scrolled down: {at:?}");
    select_on(&mut rt, 0, "An underlined phrase");
    ctrl_h(&mut rt);
    assert!(highlighted(&rt, 0, "An underlined phrase"));
    assert_eq!(rt.state.scroll.get(), at, "the view stays");
    undo_key(&mut rt);
    assert_eq!(rt.state.scroll.get(), at, "on undo too");
}

#[test]
fn a_highlight_waiting_for_text_is_dropped_when_the_selection_changes() {
    let mut rt = app_on(SIX_PAGES);
    // Ctrl+H waiting for the far pages' text to highlight everything (as on a long document),
    // when the reader selects something else.
    let everything = Selection { anchor: Caret { page: 0, idx: 0 }, focus: Caret { page: 5, idx: usize::MAX } };
    let words = glyphs(&reopened(&rt), 0, "An underlined phrase");
    let other = Selection { anchor: Caret { page: 0, idx: words.start }, focus: Caret { page: 0, idx: words.end } };
    rt.update(|s, _| {
        s.per_doc.mark_pending = Some(crate::marks::PendingMark {
            sel: everything,
            kind: pdfcore::TextMarkKind::Highlight,
            swatch: crate::marks::Swatch::Yellow,
        });
        s.per_doc.sel = Some(other);
    });
    settle(&mut rt);
    assert!(!rt.state.dirty(), "the new selection isn't marked");
    assert!(rt.state.per_doc.mark_pending.is_none(), "the wait is over");
    assert!(rt.state.per_doc.sel.is_some(), "the new selection stays");
}

#[test]
fn the_frame_a_waiting_highlight_lands_in_renders_its_page_again() {
    let mut rt = app_on(SIX_PAGES);
    let words = glyphs(&reopened(&rt), 0, "An underlined phrase");
    let sel = Selection { anchor: Caret { page: 0, idx: words.start }, focus: Caret { page: 0, idx: words.end } };
    // Its text has just arrived: the next poll makes the highlight.
    rt.update(|s, _| {
        s.per_doc.sel = Some(sel);
        s.per_doc.mark_pending = Some(crate::marks::PendingMark {
            sel,
            kind: pdfcore::TextMarkKind::Highlight,
            swatch: crate::marks::Swatch::Yellow,
        });
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.dirty(), "highlighted");
    let page = &rt.state.doc.as_ref().unwrap().pages[0];
    assert!(page.rendered_scale() > 0.0, "page 1 asked for and rendered again in the same frame");
}

/// The comments document on page 2 (turned sideways, with a highlight and plain words to mark).
pub(super) fn comments_doc() -> Runtime<State> {
    let mut rt = app_on(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf"));
    key(&mut rt, Key::Right);
    settle(&mut rt);
    rt
}

#[test]
fn the_card_stays_on_its_comment_after_a_mark_on_its_page_and_a_page_reorder() {
    use super::comments::{card, click_comment, leave_card_text};
    let mut rt = comments_doc();
    // Page 2's highlight; keys go to the document, not to the card's field.
    click_comment(&mut rt, 1, 0);
    let open = card(&rt).expect("the highlight's card");
    leave_card_text(&mut rt);
    let id = rt.state.per_doc.card;
    select_on(&mut rt, 1, "Plain words");
    ctrl_h(&mut rt);
    assert_eq!(rt.state.doc.as_ref().unwrap().pages[1].comments.len(), 2, "the mark is a comment too");
    assert_eq!((rt.state.per_doc.card, card(&rt)), (id, Some(open.clone())), "the card stayed on the highlight");
    // Page 2 first: the card goes with it.
    let n = rt.state.page_count();
    let mut order: Vec<usize> = (0..n).collect();
    order.swap(0, 1);
    rt.update(|s, tx| {
        s.reorder_pages(order, tx);
    });
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.card.map(|c| c.page), Some(0));
    assert_eq!(card(&rt), Some(open.clone()), "on its page, moved");
    // Its page turned: it stays, over the comment as it now shows.
    rt.update(|s, tx| s.rotate_pages(vec![0], crate::edit::Rotation::Right, tx));
    settle(&mut rt);
    assert_eq!(card(&rt), Some(open.clone()), "on its page, turned");
    // Undoing the turn, the reorder and the mark keeps it: the highlight was there before all.
    undo_key(&mut rt);
    undo_key(&mut rt);
    undo_key(&mut rt);
    assert_eq!((rt.state.per_doc.card, card(&rt)), (id, Some(open)));
}

#[test]
fn the_card_on_a_new_mark_closes_when_an_undo_takes_the_mark_away() {
    use super::comments::{click_comment, leave_card_text};
    let mut rt = comments_doc();
    rt.state.author = Some("Test Reader".into());
    select_on(&mut rt, 1, "Plain words");
    ctrl_h(&mut rt);
    // The new mark reacts: its card opens, saying who made it and when.
    click_comment(&mut rt, 1, 1);
    assert!(rt.presented("card").is_some(), "the new mark's card");
    let byline = shown_text(&rt, "card-byline");
    assert!(byline.starts_with("Test Reader · "), "author and date: {byline}");
    leave_card_text(&mut rt);
    undo_key(&mut rt);
    assert_eq!((rt.state.per_doc.card, rt.presented("card")), (None, None), "the mark is gone, and so is its card");
    // Redone, the mark is back, its card still closed.
    redo_key(&mut rt);
    assert_eq!(rt.state.doc.as_ref().unwrap().pages[1].comments.len(), 2);
    assert_eq!(rt.presented("card"), None);
}
