//! Comments (see the glossary): what people added to a page for readers, such as notes,
//! highlights and drawings, with their replies.
//!
//! Replies are comments that answer another one; the viewer never draws them on the page, and
//! the comment card lists them under the comment they answer, with its review states. Comments
//! a reviewer grouped act as the group's first (its head). Nor does it draw the
//! document's own popups: every card starts closed, and the viewer places its own. hayro is told
//! to leave both out (ADR 0002).
//!
//! Positions are page points, as for links (see `links.rs`).

use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, ObjRef, String as PdfString};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Point};

use crate::links::{Quad, annotations, page_transform, quad_area, rect_area};
use crate::text_string::text_string;

/// What kind of comment it is: its annotation's subtype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    /// A note (`/Text`): an icon that holds text.
    Note,
    /// A text box (`/FreeText`): text written onto the page. Its text is already there to read,
    /// so it reacts only with replies or review states.
    TextBox,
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
            b"FreeText" => CommentKind::TextBox,
            b"Highlight" => CommentKind::Highlight,
            b"Underline" => CommentKind::Underline,
            b"Squiggly" => CommentKind::Squiggly,
            b"StrikeOut" => CommentKind::StrikeOut,
            _ => return None,
        })
    }
}

/// A comment that reacts to the reader: it isn't hidden, and has text (unless it's a text box),
/// replies or review states.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    /// What kind of comment it is.
    pub kind: CommentKind,
    /// Who wrote it (`/T`), if the document says.
    pub author: Option<String>,
    /// When it was last changed (`/M`), else made (`/CreationDate`), if the document says.
    pub date: Option<Date>,
    /// What it says (`/Contents`), its lines a `\n` apart, without spaces around it; None if it
    /// says nothing.
    pub text: Option<String>,
    /// Each reviewer's latest verdict on it, in date order (see [`ReviewState`]).
    pub review_states: Vec<ReviewState>,
    /// The replies to it and to its replies, in date order (undated ones last, in the page's
    /// annotation order).
    pub replies: Vec<Reply>,
    /// The area that takes the pointer, in page points: a text mark's quads (one per line its
    /// words take), else its `/Rect`; then those of the comments grouped with it.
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

/// A reply (see the glossary) to a comment or to one of its replies.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// Who wrote it, if the document says.
    pub author: Option<String>,
    /// When, if the document says.
    pub date: Option<Date>,
    /// What it says, as a comment's text.
    pub text: String,
}

/// A reviewer's verdict on a comment (see the glossary).
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewState {
    /// What the reviewer decided.
    pub verdict: Verdict,
    /// The reviewer, if the document says.
    pub author: Option<String>,
}

/// What a review state says of a comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The reviewer agrees with it.
    Accepted,
    /// The reviewer disagrees with it.
    Rejected,
    /// It no longer applies.
    Cancelled,
    /// What it asked for is done.
    Completed,
}

/// A date as a PDF writes it, in the time zone it was written in: no conversion. Dates compare
/// as written, earlier first (a day without a time before that day's times).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

/// How many comments a group can chain through to its head; real ones have one.
const MAX_GROUP_DEPTH: usize = 32;

/// One of a page's annotations, as [`read`] sees it.
struct Annotation<'a> {
    /// Its dictionary.
    dict: Dict<'a>,
    /// Its place in the page's annotation order.
    order: usize,
    /// The annotation it answers or is grouped with (`/IRT`), by its index among the page's
    /// annotations; None if it names none on the page.
    in_reply_to: Option<usize>,
    /// Is it grouped with that one (`/RT /Group`), rather than answering it?
    grouped: bool,
    /// Its date (see [`Comment::date`]).
    date: Option<Date>,
}

impl Annotation<'_> {
    /// Is it on the screen: neither Hidden nor NoView?
    fn shown(&self) -> bool {
        !self.dict.get::<i64>(b"F").is_some_and(|f| f & HIDDEN != 0)
    }

    /// Is it a member of a group, grouped with an annotation on the page?
    fn member(&self) -> bool {
        self.grouped && self.in_reply_to.is_some()
    }
}

/// Page `page`'s comments that react, in its annotation order.
pub(crate) fn read(page: &Page<'_>) -> Vec<Comment> {
    let to_page = page_transform(page);
    // Each annotation's reference, by its place in the order, for `/IRT` to point at.
    let refs: Vec<Option<ObjRef>> = page.raw().get::<Array<'_>>(b"Annots").map_or_else(Vec::new, |a| {
        a.raw_iter()
            .map(|e| match e {
                MaybeRef::Ref(r) => Some(r),
                MaybeRef::NotRef(_) => None,
            })
            .collect()
    });
    let dicts: Vec<(usize, Dict<'_>)> = annotations(page).collect();
    let index_of = |r: ObjRef| dicts.iter().position(|(order, _)| refs.get(*order).copied().flatten() == Some(r));
    let annots: Vec<Annotation<'_>> = dicts
        .iter()
        .map(|(order, dict)| Annotation {
            dict: dict.clone(),
            order: *order,
            in_reply_to: dict.get_ref(b"IRT").and_then(index_of),
            grouped: is_grouped(dict),
            date: date(dict),
        })
        .collect();
    (0..annots.len())
        .filter_map(|head| {
            let a = &annots[head];
            let kind = kind_of(&a.dict)?;
            if !a.shown() || is_reply(&a.dict) || a.member() {
                return None;
            }
            // The group it heads: itself, then its members.
            let group: Vec<usize> = std::iter::once(head).chain((0..annots.len()).filter(|&m| annots[m].member() && head_of(&annots, m) == Some(head))).collect();
            let mut area = area(&a.dict, kind, to_page)?;
            for member in group[1..].iter().map(|&m| &annots[m]).filter(|m| m.shown()) {
                area.extend(kind_of(&member.dict).and_then(|k| self::area(&member.dict, k, to_page)).unwrap_or_default());
            }
            let (review_states, replies) = review_states_and_replies(&annots, &group);
            let text = contents(&a.dict);
            let reacts = (text.is_some() && kind != CommentKind::TextBox) || !replies.is_empty() || !review_states.is_empty();
            reacts.then(|| Comment { kind, author: text_entry(&a.dict, b"T"), date: a.date, text, review_states, replies, area, order: a.order })
        })
        .collect()
}

/// The kind of comment `annot` is, if it's one.
fn kind_of(annot: &Dict<'_>) -> Option<CommentKind> {
    CommentKind::of(annot.get::<Name<'_>>(b"Subtype")?.as_ref())
}

/// The area of `annot`, a comment of `kind` (see [`Comment::area`]); None without a `/Rect`.
fn area(annot: &Dict<'_>, kind: CommentKind, to_page: Affine) -> Option<Vec<Quad>> {
    match kind {
        CommentKind::Note | CommentKind::TextBox => rect_area(annot, to_page),
        CommentKind::Highlight | CommentKind::Underline | CommentKind::Squiggly | CommentKind::StrikeOut => quad_area(annot, to_page),
    }
}

/// When `annot` was last changed (`/M`), else made (`/CreationDate`), if it says.
fn date(annot: &Dict<'_>) -> Option<Date> {
    [&b"M"[..], b"CreationDate"].iter().find_map(|k| Date::parse(&text_entry(annot, k)?))
}

/// What `annot` says (`/Contents`), its line breaks as `\n` (see [`Comment::text`]).
fn contents(annot: &Dict<'_>) -> Option<String> {
    text_entry(annot, b"Contents").map(|t| t.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The head of the group that `member` belongs to: the annotation its `/IRT` leads to through
/// grouped ones, the first that isn't grouped with one on the page. None if `member` names none
/// on the page, or the chain loops.
fn head_of(annots: &[Annotation<'_>], member: usize) -> Option<usize> {
    let mut at = annots[member].in_reply_to?;
    for _ in 0..MAX_GROUP_DEPTH {
        match annots[at].in_reply_to.filter(|_| annots[at].grouped) {
            Some(next) => at = next,
            None => return Some(at),
        }
    }
    None
}

/// The review states and the replies of the comment `group` (its head, then its members): the
/// annotations that answer one of them, or one of those answers, without being grouped. An
/// answer to the group in the Review state model that sets a `/State` is a review state (each
/// reviewer's latest counts; `None` clears it); in another model (Marked), or answering a reply,
/// it counts for nothing.
fn review_states_and_replies(annots: &[Annotation<'_>], group: &[usize]) -> (Vec<ReviewState>, Vec<Reply>) {
    // Breadth first from the group, so each answer is found once whatever loops the document has.
    let mut thread = group.to_vec();
    let mut next = 0;
    while next < thread.len() {
        let answered = thread[next];
        let answers: Vec<usize> = (0..annots.len()).filter(|&r| annots[r].in_reply_to == Some(answered) && !annots[r].grouped && !thread.contains(&r)).collect();
        thread.extend(answers);
        next += 1;
    }
    let mut answers: Vec<&Annotation<'_>> = thread[group.len()..].iter().map(|&r| &annots[r]).collect();
    answers.sort_by_key(|a| (a.date.is_none(), a.date, a.order));
    // Each reviewer's latest verdict so far; None once cleared.
    let mut verdicts: Vec<(Option<String>, Option<Verdict>)> = Vec::new();
    let mut replies = Vec::new();
    for a in answers {
        let author = text_entry(&a.dict, b"T");
        let model = name_or_text(&a.dict, b"StateModel");
        let state = name_or_text(&a.dict, b"State");
        match (model.as_deref(), state) {
            (Some("Review"), Some(state)) => {
                let on_the_comment = a.in_reply_to.is_some_and(|c| group.contains(&c));
                let verdict = match state.as_str() {
                    "Accepted" => Some(Verdict::Accepted),
                    "Rejected" => Some(Verdict::Rejected),
                    "Cancelled" => Some(Verdict::Cancelled),
                    "Completed" => Some(Verdict::Completed),
                    "None" => None,
                    _ => continue,
                };
                if on_the_comment {
                    verdicts.retain(|(by, _)| *by != author);
                    verdicts.push((author, verdict));
                }
            }
            (Some("Review") | None, _) => replies.extend(contents(&a.dict).map(|text| Reply { author, date: a.date, text })),
            (Some(_), _) => {}
        }
    }
    let states = verdicts.into_iter().filter_map(|(author, verdict)| Some(ReviewState { verdict: verdict?, author })).collect();
    (states, replies)
}

/// The name or text string under `key` in `annot` (writers use either for a review state).
fn name_or_text(annot: &Dict<'_>, key: &[u8]) -> Option<String> {
    match annot.get::<Name<'_>>(key) {
        Some(name) => Some(String::from_utf8_lossy(name.as_ref()).into_owned()),
        None => text_entry(annot, key),
    }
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
    annot.get::<Dict<'_>>(b"IRT").is_some() && !is_grouped(annot)
}

/// Is `annot` grouped with the annotation its `/IRT` names (`/RT /Group`), rather than answering it?
fn is_grouped(annot: &Dict<'_>) -> bool {
    annot.get::<Name<'_>>(b"RT").is_some_and(|rt| rt.as_ref() == b"Group")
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
        assert_eq!(note("/Contents (  First line\\r\\nsecond\\rthird\\nfourth \\n)").text.as_deref(), Some("First line\nsecond\nthird\nfourth"));
        // As other text strings: UTF-16 here.
        assert_eq!(note(&format!("/Contents {}", utf16("Grüße\r\nAnna"))).text.as_deref(), Some("Grüße\nAnna"));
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
            assert_eq!(bounds(c), [crate::Rect::new(72.0, 77.0, 200.0, 92.0)], "{:?}", c.text);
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

    /// Each of `comment`'s replies as "author: text".
    fn replies(comment: &Comment) -> Vec<String> {
        comment.replies.iter().map(|r| format!("{}: {}", r.author.as_deref().unwrap_or("?"), r.text)).collect()
    }

    #[test]
    fn replies_and_replies_to_them_are_listed_under_the_comment_in_date_order() {
        // Page 1's annotations are objects 8, 9, ... (after `comments_of`'s note at 7), so they
        // can answer each other as `8 0 R`...
        let got = comments_of(&[
            "/Subtype /Text /T (Anna) /Contents (A note) /M (D:20261116100000)",
            // Object 9, answering 10, which comes later in the page but is older.
            "/Subtype /Text /T (Anna) /Contents (Thanks.) /IRT 10 0 R /M (D:20261116120000)",
            "/Subtype /Text /T (Ben) /Contents (Checked.) /IRT 8 0 R /M (D:20261116110000)",
            "/Subtype /Text /T (Zoe) /Contents (Me too.) /IRT 8 0 R /RT /R /M (D:20261116113000)",
        ], 0);
        assert_eq!(got.len(), 1, "replies don't react on their own");
        assert_eq!(replies(&got[0]), ["Ben: Checked.", "Zoe: Me too.", "Anna: Thanks."]);
        assert_eq!(got[0].replies[0].date.map(|d| d.to_string()).as_deref(), Some("2026-11-16 11:00"));
    }

    #[test]
    fn undated_replies_come_last_in_page_order_and_replies_without_text_are_left_out() {
        let got = comments_of(&[
            "/Subtype /Text /Contents (A note)",
            "/Subtype /Text /T (A) /Contents (Undated first) /IRT 8 0 R",
            "/Subtype /Text /T (B) /IRT 8 0 R /M (D:20261116)",
            "/Subtype /Text /T (C) /Contents (Dated) /IRT 12 0 R /M (D:20261117)",
            "/Subtype /Text /T (D) /Contents (Undated second) /IRT 8 0 R",
            "/Subtype /Text /T (E) /Contents (Dated earlier) /IRT 8 0 R /M (D:20261115)",
        ], 0);
        // B's reply has no text, but C answers it.
        assert_eq!(replies(&got[0]), ["E: Dated earlier", "C: Dated", "A: Undated first", "D: Undated second"]);
    }

    #[test]
    fn replies_that_loop_end() {
        let got = comments_of(&[
            "/Subtype /Text /Contents (A note)",
            "/Subtype /Text /T (A) /Contents (One) /IRT 10 0 R",
            "/Subtype /Text /T (B) /Contents (Two) /IRT 9 0 R",
        ], 0);
        assert_eq!(got.len(), 1);
        assert_eq!(replies(&got[0]), [] as [&str; 0], "they answer each other, not the note");
    }

    /// Each of `comment`'s review states as "state by author".
    fn states(comment: &Comment) -> Vec<String> {
        comment.review_states.iter().map(|r| format!("{:?} by {}", r.verdict, r.author.as_deref().unwrap_or("?"))).collect()
    }

    #[test]
    fn each_reviewers_latest_review_state_counts_and_none_clears_it() {
        let state = |author: &str, state: &str, date: &str| format!("/Subtype /Text /T ({author}) /IRT 8 0 R /StateModel (Review) /State ({state}) /M (D:{date}) /Contents ({state} set by {author})");
        let annots = [
            "/Subtype /Text /Contents (A note)".to_string(),
            state("Anna", "Rejected", "20261116100000"),
            state("Ben", "Completed", "20261116100000"),
            state("Anna", "Accepted", "20261116110000"),
            state("Zoe", "Cancelled", "20261116100000"),
            state("Ben", "None", "20261116120000"),
            // Names work as well as strings; a model of marks is no review.
            "/Subtype /Text /T (Kim) /IRT 8 0 R /StateModel /Review /State /Rejected".to_string(),
            "/Subtype /Text /T (Lu) /IRT 8 0 R /StateModel (Marked) /State (Marked) /Contents (Marked)".to_string(),
            "/Subtype /Text /T (Mo) /IRT 8 0 R /StateModel (Review) /State (Unknown)".to_string(),
            "/Subtype /Text /IRT 8 0 R /StateModel (Review) /State (Accepted)".to_string(),
            // Object 18, a reply: a verdict on it isn't one on the note. A review that sets no
            // state is a reply.
            "/Subtype /Text /T (Ben) /Contents (A reply) /IRT 8 0 R".to_string(),
            "/Subtype /Text /T (Nia) /IRT 18 0 R /StateModel (Review) /State (Rejected)".to_string(),
            "/Subtype /Text /T (Oz) /IRT 8 0 R /StateModel (Review) /Contents (No state given)".to_string(),
        ];
        let got = comments_of(&annots, 0);
        assert_eq!(got.len(), 1);
        assert_eq!(states(&got[0]), ["Cancelled by Zoe", "Accepted by Anna", "Rejected by Kim", "Accepted by ?"]);
        assert_eq!(replies(&got[0]), ["Ben: A reply", "Oz: No state given"], "review states aren't replies");
    }

    #[test]
    fn a_comment_with_replies_or_a_review_state_reacts_without_text_and_a_text_box_only_so() {
        let got = comments_of(&[
            "/Subtype /Highlight",
            "/Subtype /Text /T (Ben) /Contents (On a plain highlight) /IRT 8 0 R",
            "/Subtype /FreeText /Contents (Words on the page)",
            "/Subtype /FreeText /Contents (Words on the page too)",
            "/Subtype /Text /T (Ben) /Contents (On a text box) /IRT 11 0 R",
            "/Subtype /Underline",
            "/Subtype /Text /T (Ben) /IRT 13 0 R /StateModel (Review) /State (Accepted)",
        ], 0);
        let summary: Vec<(CommentKind, Option<&str>, usize)> = got.iter().map(|c| (c.kind, c.text.as_deref(), c.replies.len() + c.review_states.len())).collect();
        use CommentKind::*;
        assert_eq!(summary, [(Highlight, None, 1), (TextBox, Some("Words on the page too"), 1), (Underline, None, 1)]);
    }

    #[test]
    fn grouped_comments_act_as_their_head_whose_area_takes_in_theirs() {
        let got = comments_of(&[
            "/Subtype /Highlight /T (Anna) /Contents (The head) /Rect [72 700 200 715]",
            "/Subtype /Text /T (Anna) /Contents (A member) /IRT 8 0 R /RT /Group /Rect [300 700 320 720]",
            // A member of the member belongs to the head too; a hidden one adds nothing.
            "/Subtype /Text /IRT 9 0 R /RT /Group /Rect [400 700 420 720]",
            "/Subtype /Text /IRT 8 0 R /RT /Group /Rect [500 700 520 720] /F 2",
            "/Subtype /Text /T (Ben) /Contents (A reply) /IRT 8 0 R",
            // A group whose head isn't there is an ordinary comment.
            "/Subtype /Text /Contents (Headless) /IRT 99 0 R /RT /Group /Rect [72 600 92 620]",
            // A reply to the member answers the group.
            "/Subtype /Text /T (Kim) /Contents (On the member) /IRT 9 0 R",
        ], 0);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].kind, got[0].text.as_deref()), (CommentKind::Highlight, Some("The head")));
        assert_eq!(bounds(&got[0]), [crate::Rect::new(72.0, 77.0, 200.0, 92.0), crate::Rect::new(300.0, 72.0, 320.0, 92.0), crate::Rect::new(400.0, 72.0, 420.0, 92.0)]);
        assert!(got[0].contains(Point::new(310.0, 80.0)), "on the member");
        assert_eq!(replies(&got[0]), ["Ben: A reply", "Kim: On the member"]);
        assert_eq!(got[1].text.as_deref(), Some("Headless"));
    }

    #[test]
    fn the_fixtures_comments_that_react_are_its_shown_ones_with_something_to_say() {
        let doc = open("viewer-test-comments.pdf");
        let summary = |page: usize| -> Vec<(CommentKind, Option<String>, Option<String>, usize)> {
            doc.comments(page).into_iter().map(|c| (c.kind, c.author, c.date.map(|d| d.to_string()), c.area.len())).collect()
        };
        use CommentKind::*;
        let s = |x: &str| Some(x.to_string());
        // Not the replies, the review states, the plain highlight, the hidden note, the text box
        // without replies or the grouped note; the two highlights after the notes overlap links,
        // and the last one takes in its group's note.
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
                (TextBox, s("Ben"), s("2026-11-16 16:10"), 1),
                (Highlight, s("Anna"), s("2026-11-16 16:20"), 2),
            ]
        );
        let note = &doc.comments(0)[0];
        assert_eq!(replies(note), ["Ben: Checked, it reads well.", "Anna: Thank you, then it stays."]);
        assert_eq!(states(note), ["Accepted by Ben"], "Zoë took hers back");
        assert_eq!(replies(&doc.comments(0)[8]), ["Anna: A reply to the text box."]);
        assert_eq!(doc.comments(0)[4].text.as_deref(), Some("First, the numbers on page 2.\nSecond, the chart.\nThird, the summary.\nFourth, the appendix.\nFifth, the references."));
        assert_eq!(summary(1), [(Highlight, s("Anna"), s("2026-11-16 14:20"), 1)]);
        // Shown sideways, the highlight's word is where the page's text layer has it.
        let words = doc.text(1);
        let on: String = words.glyphs.iter().filter(|g| doc.comments(1)[0].contains(g.bbox().center())).map(|g| g.text.as_str()).collect();
        assert_eq!(on, "highlight");
    }
}
