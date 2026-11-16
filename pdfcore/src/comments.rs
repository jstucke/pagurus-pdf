//! Comments (see the glossary): what people added to a page for readers, such as notes,
//! highlights and drawings, with their replies.
//!
//! Replies are comments that answer another one; the viewer never draws them on the page, and
//! the comment card will list them under the comment they answer. Nor does it draw the
//! document's own popups: every card starts closed, and the viewer places its own. hayro is told
//! to leave both out (ADR 0002).
//!
//! Positions are page points, as for links (see `links.rs`).

use std::fmt;

use hayro::hayro_syntax::object::{Dict, Name, String as PdfString};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Point;

use crate::links::{Quad, annotations, page_transform, quad_area, rect_area};
use crate::text_string::text_string;

/// What kind of comment it is: its annotation's subtype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    /// A note (`/Text`): an icon that holds text.
    Note,
    /// A text mark that colours words, as a highlighter pen does.
    Highlight,
    /// A text mark that underlines words.
    Underline,
    /// A text mark that underlines words with a wavy line.
    Squiggly,
    /// A text mark that strikes words out.
    StrikeOut,
}

impl CommentKind {
    /// The kind of comment an annotation of subtype `subtype` is, if it's one.
    fn of(subtype: &[u8]) -> Option<CommentKind> {
        Some(match subtype {
            b"Text" => CommentKind::Note,
            b"Highlight" => CommentKind::Highlight,
            b"Underline" => CommentKind::Underline,
            b"Squiggly" => CommentKind::Squiggly,
            b"StrikeOut" => CommentKind::StrikeOut,
            _ => return None,
        })
    }
}

/// A comment that reacts to the reader: it isn't hidden and has text.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    /// What kind of comment it is.
    pub kind: CommentKind,
    /// Who wrote it (`/T`), if the document says.
    pub author: Option<String>,
    /// When it was last changed (`/M`), else made (`/CreationDate`), if the document says.
    pub date: Option<Date>,
    /// What it says (`/Contents`), its lines a `\n` apart, without spaces around it.
    pub text: String,
    /// The area that takes the pointer, in page points: a text mark's quads (one per line its
    /// words take), else its `/Rect`.
    pub area: Vec<Quad>,
    /// Its place in the page's annotation order (see [`crate::Link::order`]).
    pub order: usize,
}

impl Comment {
    /// Is page point `p` on the comment?
    pub fn contains(&self, p: Point) -> bool {
        self.area.iter().any(|q| q.contains(p))
    }
}

/// A date as a PDF writes it, in the time zone it was written in: no conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
    /// Hour and minute, when the date has a time.
    time: Option<(u8, u8)>,
}

impl Date {
    /// A PDF date (`D:YYYYMMDDHHmmSSOHH'mm'`, every part after the year optional, the `D:` too),
    /// if `s` is one. The time zone and seconds are left out: dates show as written.
    fn parse(s: &str) -> Option<Date> {
        let s = s.trim();
        let s = s.strip_prefix("D:").unwrap_or(s);
        // Digits, two per part after the year, then nothing or the time zone (`Z`, or `+` or
        // `-` and its hours and minutes).
        let (digits, zone) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
        let zone_ok = zone.is_empty() || (zone.starts_with(['Z', '+', '-']) && zone[1..].chars().all(|c| c.is_ascii_digit() || c == '\''));
        if !zone_ok || digits.len() < 4 || digits.len() % 2 != 0 {
            return None;
        }
        let part = |i: usize| digits.get(4 + 2 * i..6 + 2 * i).map(|d| d.parse::<u8>().expect("two digits"));
        let year = digits[..4].parse().expect("four digits");
        let (month, day) = (part(0).unwrap_or(1), part(1).unwrap_or(1));
        let time = part(2).map(|h| (h, part(3).unwrap_or(0)));
        let valid = (1..=12).contains(&month) && (1..=31).contains(&day) && time.is_none_or(|(h, m)| h < 24 && m < 60);
        valid.then_some(Date { year, month, day, time })
    }
}

impl fmt::Display for Date {
    /// `2026-11-16 14:03`, or `2026-11-16` without a time.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)?;
        match self.time {
            Some((h, m)) => write!(f, " {h:02}:{m:02}"),
            None => Ok(()),
        }
    }
}

/// `/F` flags that keep an annotation off the screen: Hidden and NoView.
const HIDDEN: i64 = 2 | 32;

/// Page `page`'s comments that react, in its annotation order.
pub(crate) fn read(page: &Page<'_>) -> Vec<Comment> {
    let to_page = page_transform(page);
    annotations(page)
        .filter_map(|(order, a)| {
            let kind = CommentKind::of(a.get::<Name<'_>>(b"Subtype")?.as_ref())?;
            if a.get::<i64>(b"F").is_some_and(|f| f & HIDDEN != 0) || is_reply(&a) {
                return None;
            }
            let text = text_entry(&a, b"Contents")?;
            let area = match kind {
                CommentKind::Note => rect_area(&a, to_page)?,
                _ => quad_area(&a, to_page)?,
            };
            let date = [&b"M"[..], b"CreationDate"].iter().find_map(|k| Date::parse(&text_entry(&a, k)?));
            Some(Comment { kind, author: text_entry(&a, b"T"), date, text: text.replace("\r\n", "\n").replace('\r', "\n"), area, order })
        })
        .collect()
}

/// The text string under `key` in `annot`, without spaces around it; None if there's none left.
fn text_entry(annot: &Dict<'_>, key: &[u8]) -> Option<String> {
    let s = text_string(annot.get::<PdfString<'_>>(key)?.as_bytes());
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Should `annot` be drawn on the page: it's neither a reply nor a popup?
pub(crate) fn drawn(annot: &Dict<'_>) -> bool {
    !is_reply(annot) && !annot.get::<Name<'_>>(b"Subtype").is_some_and(|s| s.as_ref() == b"Popup")
}

/// Is `annot` a reply: it answers another annotation that exists (`/IRT`), and isn't merely
/// grouped with it (`/RT /Group`)? One whose `/IRT` is null or leads nowhere (the comment it
/// answered was deleted) is an ordinary comment, or nothing would show it.
pub(crate) fn is_reply(annot: &Dict<'_>) -> bool {
    annot.get::<Dict<'_>>(b"IRT").is_some() && !annot.get::<Name<'_>>(b"RT").is_some_and(|rt| rt.as_ref() == b"Group")
}

#[cfg(test)]
mod tests {
    use hayro::hayro_syntax::object::{Dict, ObjectIdentifier};

    use super::*;
    use crate::Document;
    use crate::links::tests::{pdf_with, utf16};

    fn open(name: &str) -> Document {
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name)).unwrap();
        Document::open(std::sync::Arc::new(bytes)).unwrap()
    }

    /// The colour drawn at (x, y) in PDF points (origin bottom-left) on page 1 of the comments
    /// document, rendered at one pixel per point.
    fn colour_at(x: u32, y: u32) -> [u8; 3] {
        let page = open("viewer-test-comments.pdf").render(0, 1.0);
        let i = (((page.height - y) * page.width + x) * 4) as usize;
        [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
    }

    #[test]
    fn a_reply_is_not_drawn_though_it_has_an_appearance() {
        // The reply's icon (blue, at 540..560 x 674..694) would show apart from its note's.
        assert_eq!(colour_at(550, 684), [255, 255, 255], "page colour where the reply sits");
    }

    #[test]
    fn the_comment_a_reply_answers_is_drawn() {
        assert_eq!(colour_at(510, 684), [255, 204, 0], "the note's yellow icon");
    }

    /// Whether each of `annots` (objects 7, 8, ... of a small PDF, after a note at object 7
    /// that they can answer as `7 0 R`) would be drawn.
    fn drawn_of(annots: &[&str]) -> Vec<bool> {
        let mut objects = vec!["<< /Type /Annot /Subtype /Text /Rect [72 700 92 720] /Contents (A note) >>"];
        objects.extend(annots);
        let doc = pdf_with("", &objects, &[] as &[&str], 0);
        (0..annots.len())
            .map(|k| drawn(&doc.pdf.xref().get::<Dict<'_>>(ObjectIdentifier::new(8 + k as u32, 0)).expect("an annotation")))
            .collect()
    }

    #[test]
    fn replies_and_popups_are_not_drawn() {
        let annots = [
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 7 0 R /Contents (A reply) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 7 0 R /RT /R /Contents (A reply, said so) >>",
            "<< /Type /Annot /Subtype /Popup /Rect [0 0 200 100] /Parent 7 0 R /Open true >>",
        ];
        assert_eq!(drawn_of(&annots), [false, false, false]);
    }

    #[test]
    fn comments_that_answer_nothing_or_are_grouped_are_drawn() {
        let annots = [
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (Answers nothing) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT null /Contents (Answers null) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 99 0 R /Contents (Answers a deleted note) >>",
            "<< /Type /Annot /Subtype /Highlight /Rect [0 0 20 20] /IRT 7 0 R /RT /Group >>",
        ];
        assert_eq!(drawn_of(&annots), [true, true, true, true]);
    }

    /// Page 1's comments in a small PDF (see [`pdf_with`]) whose page 1 has `annots`, after a
    /// note at object 7 that isn't on the page (so they can answer it as `7 0 R`), its pages
    /// turned by `rotate` degrees.
    fn comments_of(annots: &[impl AsRef<str>], rotate: u32) -> Vec<Comment> {
        pdf_with("", &["<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (Not on the page) >>"], annots, rotate).comments(0)
    }

    #[test]
    fn notes_and_text_marks_with_text_are_comments() {
        let annots = ["Text", "Highlight", "Underline", "Squiggly", "StrikeOut"].map(|k| format!("/Subtype /{k} /Contents (Some text)"));
        let kinds: Vec<CommentKind> = comments_of(&annots, 0).iter().map(|c| c.kind).collect();
        use CommentKind::*;
        assert_eq!(kinds, [Note, Highlight, Underline, Squiggly, StrikeOut]);
    }

    #[test]
    fn links_popups_form_fields_and_unknown_annotations_are_not_comments() {
        let annots = ["Link", "Popup", "Widget", "Redact", "Sound", "Unknown"].map(|k| format!("/Subtype /{k} /Contents (Some text)"));
        assert_eq!(comments_of(&annots, 0), []);
    }

    #[test]
    fn comments_without_text_hidden_ones_and_replies_dont_react() {
        let annots = [
            "/Subtype /Highlight",
            "/Subtype /Text /Contents ()",
            "/Subtype /Text /Contents ( \r\n\t )",
            "/Subtype /Text /Contents (Hidden) /F 2",
            "/Subtype /Text /Contents (Not for the screen) /F 32",
            "/Subtype /Text /Contents (Hidden and printed) /F 6",
            "/Subtype /Text /Contents (A reply) /IRT 7 0 R",
        ];
        assert_eq!(comments_of(&annots, 0), []);
        // Printed, NoZoom and NoRotate (as Acrobat writes notes) change nothing; nor does an
        // answer to nothing.
        let annots = ["/Subtype /Text /Contents (Printed) /F 4", "/Subtype /Text /Contents (As Acrobat) /F 28", "/Subtype /Text /Contents (Answers nothing) /IRT 99 0 R"];
        assert_eq!(comments_of(&annots, 0).len(), 3);
    }

    /// The one comment of a note with `entries` (and text, unless they give it).
    fn note(entries: &str) -> Comment {
        let contents = if entries.contains("/Contents") { "" } else { "/Contents (Text) " };
        let mut got = comments_of(&[format!("/Subtype /Text {contents}{entries}")], 0);
        assert_eq!(got.len(), 1, "{entries}");
        got.remove(0)
    }

    #[test]
    fn text_keeps_its_line_breaks_but_not_the_spaces_around_it() {
        assert_eq!(note("/Contents (  First line\\r\\nsecond\\rthird\\nfourth \\n)").text, "First line\nsecond\nthird\nfourth");
        // As other text strings: UTF-16 here.
        assert_eq!(note(&format!("/Contents {}", utf16("Grüße\r\nAnna"))).text, "Grüße\nAnna");
    }

    #[test]
    fn the_author_is_who_the_document_says_wrote_it() {
        assert_eq!(note("/T (Anna)").author.as_deref(), Some("Anna"));
        assert_eq!(note(&format!("/T {}", utf16("Zoë"))).author.as_deref(), Some("Zoë"));
        assert_eq!(note("").author, None);
        assert_eq!(note("/T (  )").author, None);
    }

    /// The date note `entries` shows.
    fn date(entries: &str) -> Option<String> {
        note(entries).date.map(|d| d.to_string())
    }

    #[test]
    fn dates_show_as_written_in_their_own_time_zone() {
        for m in ["D:20261116140359+01'00'", "D:20261116140300Z", "D:20261116140300-08'00", "D:20261116140300", "20261116140300", "D:202611161403"] {
            assert_eq!(date(&format!("/M ({m})")).as_deref(), Some("2026-11-16 14:03"), "{m}");
        }
        // Parts after the year left out: the first month, day and minute; no time.
        let parts = [("D:2026111614", "2026-11-16 14:00"), ("D:20261116", "2026-11-16"), ("D:202611", "2026-11-01"), ("D:2026", "2026-01-01")];
        for (m, want) in parts {
            assert_eq!(date(&format!("/M ({m})")).as_deref(), Some(want), "{m}");
        }
    }

    #[test]
    fn the_date_is_when_it_was_changed_else_when_it_was_made() {
        assert_eq!(date("/M (D:20261116) /CreationDate (D:20250101)").as_deref(), Some("2026-11-16"));
        assert_eq!(date("/CreationDate (D:20250101)").as_deref(), Some("2025-01-01"));
        assert_eq!(date("/M (yesterday) /CreationDate (D:20250101)").as_deref(), Some("2025-01-01"), "/M unreadable");
    }

    #[test]
    fn dates_that_arent_dates_are_none() {
        for m in ["yesterday", "D:26", "D:20261", "D:20261316", "D:20261100", "D:20261132", "D:202611162400", "D:202611161460", "D:2026-11-16", ""] {
            assert_eq!(date(&format!("/M ({m})")), None, "{m}");
        }
    }

    /// The bounds of each quad of `comment`'s area.
    fn bounds(comment: &Comment) -> Vec<crate::Rect> {
        comment.area.iter().map(Quad::bounds).collect()
    }

    /// A highlight over the end of one line (x 200..300, y 702..715) and the start of the next
    /// (x 72..150, y 680..693), with its `/Rect` around both lines.
    const TWO_LINES: &str = "/Subtype /Highlight /Contents (Two lines) /Rect [72 680 300 715] /QuadPoints [200 715 300 715 200 702 300 702 72 693 150 693 72 680 150 680]";

    #[test]
    fn a_text_marks_area_is_its_words_and_a_notes_its_rect() {
        let got = comments_of(&[TWO_LINES, "/Subtype /Text /Contents (A note) /Rect [400 674 420 694] /QuadPoints [400 690 410 690 400 680 410 680]"], 0);
        // Page points are y down from 792.
        assert_eq!(bounds(&got[0]), [crate::Rect::new(200.0, 77.0, 300.0, 90.0), crate::Rect::new(72.0, 99.0, 150.0, 112.0)]);
        assert!(got[0].contains(Point::new(250.0, 83.0)) && got[0].contains(Point::new(100.0, 105.0)), "on its words");
        assert!(!got[0].contains(Point::new(250.0, 95.0)), "the gap between the lines");
        assert!(!got[0].contains(Point::new(100.0, 83.0)), "the first line before it");
        assert_eq!(bounds(&got[1]), [crate::Rect::new(400.0, 98.0, 420.0, 118.0)], "a note's quads count for nothing");
    }

    #[test]
    fn text_marks_without_fitting_quads_take_their_rect() {
        let got = comments_of(&["/Subtype /Underline /Contents (No quads) /Rect [72 700 200 715]", "/Subtype /StrikeOut /Contents (Too few) /Rect [72 700 200 715] /QuadPoints [72 700 200 700]"], 0);
        for c in &got {
            assert_eq!(bounds(c), [crate::Rect::new(72.0, 77.0, 200.0, 92.0)], "{}", c.text);
        }
    }

    #[test]
    fn on_a_page_turned_sideways_areas_cover_what_shows() {
        // Turned clockwise: shown, the page's own x runs down and its own y right.
        let got = comments_of(&[TWO_LINES, "/Subtype /Text /Contents (A note) /Rect [400 674 420 694]"], 90);
        assert_eq!(bounds(&got[0]), [crate::Rect::new(702.0, 200.0, 715.0, 300.0), crate::Rect::new(680.0, 72.0, 693.0, 150.0)]);
        assert!(!got[0].contains(Point::new(698.0, 250.0)), "between the lines");
        assert_eq!(bounds(&got[1]), [crate::Rect::new(674.0, 400.0, 694.0, 420.0)]);
    }

    #[test]
    fn comments_know_their_place_among_all_the_pages_annotations() {
        // A link, a highlight without text (inert), a note, a popup, a highlight.
        let annots = ["/Dest [{p2} /Fit]", "/Subtype /Highlight", "/Subtype /Text /Contents (A note)", "/Subtype /Popup", "/Subtype /Highlight /Contents (Marked)"];
        let order: Vec<usize> = comments_of(&annots, 0).iter().map(|c| c.order).collect();
        assert_eq!(order, [2, 4]);
    }

    #[test]
    fn the_fixtures_comments_that_react_are_its_shown_notes_and_text_marks_with_text() {
        let doc = open("viewer-test-comments.pdf");
        let summary = |page: usize| -> Vec<(CommentKind, Option<String>, Option<String>, usize)> {
            doc.comments(page).into_iter().map(|c| (c.kind, c.author, c.date.map(|d| d.to_string()), c.area.len())).collect()
        };
        use CommentKind::*;
        let s = |x: &str| Some(x.to_string());
        // Not the reply, the plain highlight or the hidden note; the last two overlap links.
        assert_eq!(
            summary(0),
            [
                (Note, s("Anna"), s("2026-11-16 14:03"), 1),
                (Highlight, s("Ben"), s("2026-11-16 14:30"), 2),
                (Underline, s("Anna"), s("2026-11-16 14:10"), 1),
                (StrikeOut, s("Ben"), s("2026-11-16 15:15"), 1),
                (Note, s("Zoë"), s("2026-11-15 09:30"), 1),
                (Note, None, s("2026-11-14"), 1),
                (Highlight, s("Ben"), s("2026-11-16 15:20"), 1),
                (Highlight, s("Anna"), s("2026-11-16 15:25"), 1),
            ]
        );
        assert_eq!(doc.comments(0)[4].text, "First, the numbers on page 2.\nSecond, the chart.\nThird, the summary.\nFourth, the appendix.\nFifth, the references.");
        assert_eq!(summary(1), [(Highlight, s("Anna"), s("2026-11-16 14:20"), 1)]);
        // Shown sideways, the highlight's word is where the page's text layer has it.
        let words = doc.text(1);
        let on: String = words.glyphs.iter().filter(|g| doc.comments(1)[0].contains(g.bbox().center())).map(|g| g.text.as_str()).collect();
        assert_eq!(on, "highlight");
    }
}
