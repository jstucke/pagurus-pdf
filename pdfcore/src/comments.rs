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

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, ObjRef};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::xref::XRef;
use hayro::kurbo::{Affine, Point, Rect, Vec2};

use crate::area::{Area, Stroke};
use crate::attached_files::{FileSize, file_name, file_size};
use crate::links::{annot_rect, annotations, page_transform, quad_area, rect_area};
use crate::mark::Colour;
use crate::text_string::text_entry;

/// What kind of comment it is: its annotation's subtype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    /// A note (`/Text`): an icon that holds text.
    Note,
    /// A text box (`/FreeText`): text written onto the page. Its text is already there to read,
    /// so its tooltip leaves it out.
    TextBox,
    /// A text mark that colours words, as a highlighter pen does.
    Highlight,
    /// A text mark that underlines words.
    Underline,
    /// A text mark that underlines words with a wavy line.
    Squiggly,
    /// A text mark that strikes words out.
    StrikeOut,
    /// A straight line (`/Line`).
    Line,
    /// A rectangle (`/Square`).
    Square,
    /// An ellipse (`/Circle`).
    Circle,
    /// A closed shape of straight sides (`/Polygon`).
    Polygon,
    /// Straight lines joined end to end (`/PolyLine`).
    PolyLine,
    /// A freehand drawing (`/Ink`), in one or more strokes of the pen.
    Ink,
    /// A stamp (`/Stamp`): a picture or label put on the page, such as "Approved" or "Draft".
    Stamp,
    /// Inserted text (`/Caret`): a wedge that marks where text is to go in; its text is what goes
    /// there.
    InsertedText,
    /// Replaced text: inserted text heading a group with a shown strike-out (as Acrobat writes
    /// "Replace text"), the struck-out words to be replaced by its text. No subtype is this kind:
    /// [`Document::comments`](crate::Document::comments) tells it by the group.
    ReplacedText,
    /// A file attachment (`/FileAttachment`): an icon that carries a file (see [`Attachment`]).
    Attachment,
}

impl CommentKind {
    /// Is it a text mark: a highlight, an underline, a squiggly underline or a strike-out?
    pub fn is_text_mark(self) -> bool {
        matches!(self, CommentKind::Highlight | CommentKind::Underline | CommentKind::Squiggly | CommentKind::StrikeOut)
    }

    /// The kind of comment an annotation of subtype `subtype` is, if it's one.
    fn of(subtype: &[u8]) -> Option<CommentKind> {
        Some(match subtype {
            b"Text" => CommentKind::Note,
            b"FreeText" => CommentKind::TextBox,
            b"Highlight" => CommentKind::Highlight,
            b"Underline" => CommentKind::Underline,
            b"Squiggly" => CommentKind::Squiggly,
            b"StrikeOut" => CommentKind::StrikeOut,
            b"Line" => CommentKind::Line,
            b"Square" => CommentKind::Square,
            b"Circle" => CommentKind::Circle,
            b"Polygon" => CommentKind::Polygon,
            b"PolyLine" => CommentKind::PolyLine,
            b"Ink" => CommentKind::Ink,
            b"Stamp" => CommentKind::Stamp,
            b"Caret" => CommentKind::InsertedText,
            b"FileAttachment" => CommentKind::Attachment,
            _ => return None,
        })
    }
}

/// A comment that reacts to the reader, whatever it says: any that isn't hidden or a reply.
/// Grouped comments react as one, their head. Drawings react only with what they draw.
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
    /// Its colour (`/C`), if the document gives it in RGB, each component to the nearest of 0 to
    /// 255.
    pub colour: Option<Colour>,
    /// The file it carries, if it's an attachment that names one.
    pub attachment: Option<Attachment>,
    /// Each reviewer's latest verdict on it, in date order (see [`ReviewState`]).
    pub review_states: Vec<ReviewState>,
    /// The replies to it and to its replies, in date order (undated ones last, in the page's
    /// annotation order).
    pub replies: Vec<Reply>,
    /// The area that takes the pointer, in page points: a text mark's quads (one per line its
    /// words take), a drawing's strokes, else its `/Rect`; then those of the comments grouped
    /// with it.
    pub area: Area,
    /// Its place in the page's annotation order (see [`crate::Link::order`]).
    pub order: usize,
}

impl Comment {
    /// Is page point `p` on the comment: on its area, or within `tolerance` page points of its
    /// strokes (see [`Area::contains`])?
    pub fn contains(&self, p: Point, tolerance: f64) -> bool {
        self.area.contains(p, tolerance)
    }
}

/// The file an attachment comment carries, as its file specification names it. Never its
/// content: the viewer neither reads, opens nor saves the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    /// The file's name: the file specification's `/UF`, else its `/F` (or the file specification
    /// itself, when it's just a name).
    pub name: String,
    /// Its size, if the document says (the embedded file's `/Params /Size`).
    pub size: Option<FileSize>,
}

impl fmt::Display for Attachment {
    /// Its name and size: "budget.xlsx (12 KB)"; without a size just the name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.size {
            Some(size) => write!(f, "{} ({size})", self.name),
            None => write!(f, "{}", self.name),
        }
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
    pub(crate) fn parse(s: &str) -> Option<Date> {
        let s = s.trim();
        let s = s.strip_prefix("D:").unwrap_or(s);
        // Digits, two per part after the year, then nothing or the time zone (`Z`, or `+` or
        // `-` and its hours and minutes).
        let (digits, zone) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
        let zone_ok = zone.is_empty()
            || (zone.starts_with(['Z', '+', '-']) && zone[1..].chars().all(|c| c.is_ascii_digit() || c == '\''));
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

/// Page `page`'s comments that react, in its annotation order; `xref` is its document's
/// cross-reference table.
pub(crate) fn read<'a>(page: &Page<'a>, xref: &'a XRef) -> Vec<Comment> {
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
    let dicts: Vec<(usize, Dict<'_>)> = annotations(page, xref).collect();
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
            let group: Vec<usize> = std::iter::once(head)
                .chain((0..annots.len()).filter(|&m| annots[m].member() && head_of(&annots, m) == Some(head)))
                .collect();
            let mut area = area(&a.dict, kind, to_page)?;
            let members: Vec<(&Annotation<'_>, Option<CommentKind>)> =
                group[1..].iter().map(|&m| &annots[m]).filter(|m| m.shown()).map(|m| (m, kind_of(&m.dict))).collect();
            for (member, k) in &members {
                area.extend(k.and_then(|k| self::area(&member.dict, k, to_page)).unwrap_or_default());
            }
            let kind = if kind == CommentKind::InsertedText
                && members.iter().any(|(_, k)| *k == Some(CommentKind::StrikeOut))
            {
                CommentKind::ReplacedText
            } else {
                kind
            };
            let (review_states, replies) = review_states_and_replies(&annots, &group);
            let text = contents(&a.dict);
            let attachment = if kind == CommentKind::Attachment { attachment(&a.dict) } else { None };
            Some(Comment {
                kind,
                author: text_entry(&a.dict, b"T"),
                date: a.date,
                text,
                colour: colour(&a.dict),
                attachment,
                review_states,
                replies,
                area,
                order: a.order,
            })
        })
        .collect()
}

/// The kind of comment `annot` is, if it's one.
fn kind_of(annot: &Dict<'_>) -> Option<CommentKind> {
    CommentKind::of(annot.get::<Name<'_>>(b"Subtype")?.as_ref())
}

/// The area of `annot`, a comment of `kind` (see [`Comment::area`]); None without a `/Rect`, or
/// for a drawing without what it draws.
fn area(annot: &Dict<'_>, kind: CommentKind, to_page: Affine) -> Option<Area> {
    let width = border_width(annot);
    let filled = || annot.get::<Array<'_>>(b"IC").is_some_and(|c| c.iter::<f64>().next().is_some());
    let on_page = |points: Vec<Point>| -> Vec<Point> { points.into_iter().map(|p| to_page * p).collect() };
    let vertices = || points(&annot.get::<Array<'_>>(b"Vertices")?);
    Some(match kind {
        CommentKind::Note
        | CommentKind::TextBox
        | CommentKind::Stamp
        | CommentKind::InsertedText
        | CommentKind::ReplacedText
        | CommentKind::Attachment => Area::quads(rect_area(annot, to_page)?),
        CommentKind::Highlight | CommentKind::Underline | CommentKind::Squiggly | CommentKind::StrikeOut => {
            Area::quads(quad_area(annot, to_page)?)
        }
        CommentKind::Line => {
            let ends = points(&annot.get::<Array<'_>>(b"L")?)?;
            let [a, b] = ends.as_slice() else {
                return None;
            };
            Area::strokes(
                line_strokes(annot, *a, *b).into_iter().map(|pts| Stroke::open(on_page(pts), width)).collect(),
            )
        }
        CommentKind::Polygon => Area::strokes(vec![Stroke::closed(on_page(vertices()?), filled(), width)]),
        CommentKind::PolyLine => Area::strokes(vec![Stroke::open(on_page(vertices()?), width)]),
        CommentKind::Ink => {
            let paths = annot.get::<Array<'_>>(b"InkList")?;
            let strokes: Vec<Stroke> = paths
                .iter::<Array<'_>>()
                .filter_map(|path| Some(Stroke::open(on_page(points(&path)?), width)))
                .collect();
            if strokes.is_empty() {
                return None;
            }
            Area::strokes(strokes)
        }
        CommentKind::Square | CommentKind::Circle => {
            let r = outline_rect(annot, width)?;
            let points = match kind {
                CommentKind::Circle => ellipse(r),
                _ => {
                    vec![Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)]
                }
            };
            Area::strokes(vec![Stroke::closed(on_page(points), filled(), width)])
        }
    })
}

/// The strokes of a line annotation in the PDF's user space: the line from `a` to `b` (`/L`),
/// or with leader lines (`/LL` non-zero, optionally `/LLE` and `/LLO`) the offset line first,
/// then the two leader lines (ISO 32000-1 12.5.6.7, Table 175 & Figure 60; unchanged in
/// ISO 32000-2 Table 178).
fn line_strokes(annot: &Dict<'_>, a: Point, b: Point) -> Vec<Vec<Point>> {
    let num = |k: &[u8]| annot.get::<f64>(k).filter(|v| v.is_finite()).unwrap_or(0.0);
    let ll = num(b"LL");
    let d = b - a;
    let len = d.hypot();
    if ll == 0.0 || len == 0.0 {
        return vec![vec![a, b]];
    }
    let lle = num(b"LLE").max(0.0);
    let llo = num(b"LLO").max(0.0);
    // Positive `/LL` means the leader lines hang clockwise from the drawn line back toward `/L`,
    // so the drawn line sits counterclockwise (`(-d.y, d.x)`) from `a -> b`; negative `/LL` flips
    // to the clockwise side.
    let side = Vec2::new(-d.y, d.x) * (ll.signum() / len);
    let leader = ll.abs();
    let offset = side * (llo + leader);
    let start = side * llo;
    let end = side * (llo + leader + lle);
    vec![vec![a + offset, b + offset], vec![a + start, a + end], vec![b + start, b + end]]
}

/// How wide `annot`'s strokes are: its border style's `/W`; without a border style, the width
/// in its `/Border` array; else 1.
fn border_width(annot: &Dict<'_>) -> f64 {
    match annot.get::<Dict<'_>>(b"BS") {
        Some(style) => style.get::<f64>(b"W"),
        None => annot.get::<Array<'_>>(b"Border").and_then(|b| b.iter::<f64>().nth(2)),
    }
    .unwrap_or(1.0)
}

/// The points in `arr`, a flat list of x and y; None unless it's all numbers, in pairs, at least one.
fn points(arr: &Array<'_>) -> Option<Vec<Point>> {
    let nums: Vec<f64> = arr.iter::<f64>().collect();
    if nums.is_empty() || nums.len() != arr.raw_iter().count() || !nums.len().is_multiple_of(2) {
        return None;
    }
    Some(nums.as_chunks::<2>().0.iter().map(|[x, y]| Point::new(*x, *y)).collect())
}

/// How many points of an ellipse its outline goes through.
const ELLIPSE_POINTS: usize = 64;

/// Where a square's or circle's outline `width` wide runs, in the PDF's user space: the middle of
/// its stroke, inside its `/Rect` by what `/RD` says lies between them (if it says so sensibly),
/// and by half the width. None without a `/Rect`.
fn outline_rect(annot: &Dict<'_>, width: f64) -> Option<Rect> {
    let rect = annot_rect(annot)?;
    let rd: Vec<f64> = annot.get::<Array<'_>>(b"RD").map_or_else(Vec::new, |a| a.iter::<f64>().collect());
    let [left, bottom, right, top] = match rd.as_slice() {
        &[l, b, r, t] if [l, b, r, t].iter().all(|d| *d >= 0.0) && l + r < rect.width() && b + t < rect.height() => {
            [l, b, r, t]
        }
        _ => [0.0; 4],
    };
    let inner = Rect::new(rect.x0 + left, rect.y0 + bottom, rect.x1 - right, rect.y1 - top);
    let half = (width / 2.0).min(inner.width() / 2.0).min(inner.height() / 2.0).max(0.0);
    Some(inner.inset(-half))
}

/// The points of the ellipse inside `r`, from its top clockwise (in the PDF's user space, y up).
fn ellipse(r: Rect) -> Vec<Point> {
    let (c, rx, ry) = (r.center(), r.width() / 2.0, r.height() / 2.0);
    (0..ELLIPSE_POINTS)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / ELLIPSE_POINTS as f64;
            Point::new(c.x + rx * a.sin(), c.y + ry * a.cos())
        })
        .collect()
}

/// `annot`'s colour (see [`Comment::colour`]): its `/C`, if that's three numbers from 0 to 1.
fn colour(annot: &Dict<'_>) -> Option<Colour> {
    let c = annot.get::<Array<'_>>(b"C")?;
    let nums: Vec<f64> = c.iter::<f64>().collect();
    let &[r, g, b] = nums.as_slice() else { return None };
    if c.raw_iter().count() != 3 || ![r, g, b].iter().all(|v| (0.0..=1.0).contains(v)) {
        return None;
    }
    let byte = |v: f64| (v * 255.0).round() as u8;
    Some(Colour { r: byte(r), g: byte(g), b: byte(b) })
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
        let answers: Vec<usize> = (0..annots.len())
            .filter(|&r| annots[r].in_reply_to == Some(answered) && !annots[r].grouped && !thread.contains(&r))
            .collect();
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
            (Some("Review") | None, _) => {
                replies.extend(contents(&a.dict).map(|text| Reply { author, date: a.date, text }))
            }
            (Some(_), _) => {}
        }
    }
    let states =
        verdicts.into_iter().filter_map(|(author, verdict)| Some(ReviewState { verdict: verdict?, author })).collect();
    (states, replies)
}

/// The file attachment `annot` carries (see [`Attachment`]), if its file specification (`/FS`)
/// names one. Of the embedded file only its stream's dictionary is read, never its data.
fn attachment(annot: &Dict<'_>) -> Option<Attachment> {
    let Some(fs) = annot.get::<Dict<'_>>(b"FS") else {
        return Some(Attachment { name: text_entry(annot, b"FS")?, size: None });
    };
    let (name, size) = (file_name(&fs)?, file_size(&fs));
    Some(Attachment { name, size })
}

/// The name or text string under `key` in `annot` (writers use either for a review state).
fn name_or_text(annot: &Dict<'_>, key: &[u8]) -> Option<String> {
    match annot.get::<Name<'_>>(key) {
        Some(name) => Some(String::from_utf8_lossy(name.as_ref()).into_owned()),
        None => text_entry(annot, key),
    }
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
        let bytes =
            std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name)).unwrap();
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
            .map(|k| {
                drawn(&doc.pdf.xref().get::<Dict<'_>>(ObjectIdentifier::new(8 + k as u32, 0)).expect("an annotation"))
            })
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
        pdf_with(
            "",
            &["<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (Not on the page) >>"],
            annots,
            rotate,
        )
        .comments(0)
    }

    #[test]
    fn notes_and_text_marks_with_text_are_comments() {
        let annots = ["Text", "Highlight", "Underline", "Squiggly", "StrikeOut"]
            .map(|k| format!("/Subtype /{k} /Contents (Some text)"));
        let kinds: Vec<CommentKind> = comments_of(&annots, 0).iter().map(|c| c.kind).collect();
        use CommentKind::*;
        assert_eq!(kinds, [Note, Highlight, Underline, Squiggly, StrikeOut]);
    }

    #[test]
    fn stamps_and_inserted_texts_are_comments_on_their_rect() {
        let got = comments_of(
            &[
                "/Subtype /Stamp /Name /Approved /Contents (Signed off) /Rect [72 600 222 650]",
                "/Subtype /Caret /Contents (a missing word) /Rect [300 700 310 712]",
                // Without text too.
                "/Subtype /Stamp /Name /Draft /Rect [72 500 222 550]",
                "/Subtype /Caret /Rect [300 600 310 612]",
            ],
            0,
        );
        let kinds: Vec<CommentKind> = got.iter().map(|c| c.kind).collect();
        use CommentKind::*;
        assert_eq!(kinds, [Stamp, InsertedText, Stamp, InsertedText]);
        assert_eq!(bounds(&got[0]), [crate::Rect::new(72.0, 142.0, 222.0, 192.0)]);
        assert_eq!(bounds(&got[1]), [crate::Rect::new(300.0, 80.0, 310.0, 92.0)]);
    }

    #[test]
    fn inserted_text_heading_a_strike_out_is_replaced_text_taking_in_the_struck_words() {
        // As Acrobat writes "Replace text": the inserted text (`/Caret`) holds the new words, the
        // strike-out over the old ones is grouped under it.
        let got = comments_of(
            &[
                "/Subtype /Caret /T (Anna) /Contents (fourteen) /Rect [118 698 128 710]",
                "/Subtype /StrikeOut /T (Anna) /IRT 8 0 R /RT /Group /Rect [72 700 120 712]",
                // Grouped with something else, or with a hidden strike-out, it stays inserted text.
                "/Subtype /Caret /Contents (here) /Rect [300 698 310 710]",
                "/Subtype /Text /IRT 10 0 R /RT /Group /Rect [320 698 340 718]",
                "/Subtype /Caret /Contents (there) /Rect [300 598 310 610]",
                "/Subtype /StrikeOut /IRT 12 0 R /RT /Group /Rect [250 600 300 612] /F 2",
                // A strike-out heading it, the other way round, stays a strike-out.
                "/Subtype /StrikeOut /Contents (Gone) /Rect [72 500 120 512]",
                "/Subtype /Caret /IRT 14 0 R /RT /Group /Rect [118 498 128 510]",
            ],
            0,
        );
        let kinds: Vec<(CommentKind, Option<&str>)> = got.iter().map(|c| (c.kind, c.text.as_deref())).collect();
        use CommentKind::*;
        assert_eq!(
            kinds,
            [
                (ReplacedText, Some("fourteen")),
                (InsertedText, Some("here")),
                (InsertedText, Some("there")),
                (StrikeOut, Some("Gone"))
            ]
        );
        assert_eq!(
            bounds(&got[2]),
            [crate::Rect::new(300.0, 182.0, 310.0, 194.0)],
            "the hidden strike-out adds nothing"
        );
        assert_eq!(
            bounds(&got[0]),
            [crate::Rect::new(118.0, 82.0, 128.0, 94.0), crate::Rect::new(72.0, 80.0, 120.0, 92.0)]
        );
        assert!(got[0].contains(Point::new(90.0, 86.0), 0.0), "on the struck words");
    }

    #[test]
    fn links_popups_form_fields_and_unknown_annotations_are_not_comments() {
        let annots = ["Link", "Popup", "Widget", "Redact", "Sound", "Unknown"]
            .map(|k| format!("/Subtype /{k} /Contents (Some text)"));
        assert_eq!(comments_of(&annots, 0), []);
    }

    #[test]
    fn comments_without_text_react_but_hidden_ones_and_replies_dont() {
        let annots = [
            "/Subtype /Highlight",
            "/Subtype /Text /Contents ()",
            "/Subtype /Text /Contents ( \r\n\t )",
            "/Subtype /FreeText /Contents (Words on the page)",
            "/Subtype /Stamp /Name /Draft",
            "/Subtype /Text /Contents (Hidden) /F 2",
            "/Subtype /Text /Contents (Not for the screen) /F 32",
            "/Subtype /Text /Contents (Hidden and printed) /F 6",
            "/Subtype /Text /Contents (A reply) /IRT 7 0 R",
        ];
        let comments = comments_of(&annots, 0);
        let got: Vec<(CommentKind, Option<&str>, usize)> =
            comments.iter().map(|c| (c.kind, c.text.as_deref(), c.order)).collect();
        use CommentKind::*;
        assert_eq!(
            got,
            [
                (Highlight, None, 0),
                (Note, None, 1),
                (Note, None, 2),
                (TextBox, Some("Words on the page"), 3),
                (Stamp, None, 4)
            ]
        );
        // Printed, NoZoom and NoRotate (as Acrobat writes notes) change nothing; nor does an
        // answer to nothing.
        let annots = [
            "/Subtype /Text /Contents (Printed) /F 4",
            "/Subtype /Text /Contents (As Acrobat) /F 28",
            "/Subtype /Text /Contents (Answers nothing) /IRT 99 0 R",
        ];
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
        assert_eq!(
            note("/Contents (  First line\\r\\nsecond\\rthird\\nfourth \\n)").text.as_deref(),
            Some("First line\nsecond\nthird\nfourth")
        );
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
        for m in [
            "D:20261116140359+01'00'",
            "D:20261116140300Z",
            "D:20261116140300-08'00",
            "D:20261116140300",
            "20261116140300",
            "D:202611161403",
        ] {
            assert_eq!(date(&format!("/M ({m})")).as_deref(), Some("2026-11-16 14:03"), "{m}");
        }
        // Parts after the year left out: the first month, day and minute; no time.
        let parts = [
            ("D:2026111614", "2026-11-16 14:00"),
            ("D:20261116", "2026-11-16"),
            ("D:202611", "2026-11-01"),
            ("D:2026", "2026-01-01"),
        ];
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
        for m in [
            "yesterday",
            "D:26",
            "D:20261",
            "D:20261316",
            "D:20261100",
            "D:20261132",
            "D:202611162400",
            "D:202611161460",
            "D:2026-11-16",
            "",
        ] {
            assert_eq!(date(&format!("/M ({m})")), None, "{m}");
        }
    }

    /// The bounds of each quad of `comment`'s area.
    fn bounds(comment: &Comment) -> Vec<crate::Rect> {
        comment.area.part_bounds()
    }

    /// A highlight over the end of one line (x 200..300, y 702..715) and the start of the next
    /// (x 72..150, y 680..693), with its `/Rect` around both lines.
    const TWO_LINES: &str = "/Subtype /Highlight /Contents (Two lines) /Rect [72 680 300 715] /QuadPoints [200 715 300 715 200 702 300 702 72 693 150 693 72 680 150 680]";

    #[test]
    fn a_text_marks_area_is_its_words_and_a_notes_its_rect() {
        let got = comments_of(
            &[
                TWO_LINES,
                "/Subtype /Text /Contents (A note) /Rect [400 674 420 694] /QuadPoints [400 690 410 690 400 680 410 680]",
            ],
            0,
        );
        // Page points are y down from 792.
        assert_eq!(
            bounds(&got[0]),
            [crate::Rect::new(200.0, 77.0, 300.0, 90.0), crate::Rect::new(72.0, 99.0, 150.0, 112.0)]
        );
        assert!(
            got[0].contains(Point::new(250.0, 83.0), 0.0) && got[0].contains(Point::new(100.0, 105.0), 0.0),
            "on its words"
        );
        assert!(!got[0].contains(Point::new(250.0, 95.0), 0.0), "the gap between the lines");
        assert!(!got[0].contains(Point::new(100.0, 83.0), 0.0), "the first line before it");
        assert_eq!(bounds(&got[1]), [crate::Rect::new(400.0, 98.0, 420.0, 118.0)], "a note's quads count for nothing");
    }

    #[test]
    fn text_marks_without_fitting_quads_take_their_rect() {
        let got = comments_of(
            &[
                "/Subtype /Underline /Contents (No quads) /Rect [72 700 200 715]",
                "/Subtype /StrikeOut /Contents (Too few) /Rect [72 700 200 715] /QuadPoints [72 700 200 700]",
            ],
            0,
        );
        for c in &got {
            assert_eq!(bounds(c), [crate::Rect::new(72.0, 77.0, 200.0, 92.0)], "{:?}", c.text);
        }
    }

    #[test]
    fn on_a_page_turned_sideways_areas_cover_what_shows() {
        // Turned clockwise: shown, the page's own x runs down and its own y right.
        let got = comments_of(&[TWO_LINES, "/Subtype /Text /Contents (A note) /Rect [400 674 420 694]"], 90);
        assert_eq!(
            bounds(&got[0]),
            [crate::Rect::new(702.0, 200.0, 715.0, 300.0), crate::Rect::new(680.0, 72.0, 693.0, 150.0)]
        );
        assert!(!got[0].contains(Point::new(698.0, 250.0), 0.0), "between the lines");
        assert_eq!(bounds(&got[1]), [crate::Rect::new(674.0, 400.0, 694.0, 420.0)]);
    }

    /// The one comment `entries` (with text) make.
    fn comment_with_text(entries: &str) -> Comment {
        let mut got = comments_of(&[format!("{entries} /Contents (Drawn)")], 0);
        assert_eq!(got.len(), 1, "{entries}");
        got.remove(0)
    }

    #[test]
    fn a_line_reacts_only_near_its_stroke() {
        // From (100, 92) to (200, 92) in page points, 1 point wide (the default).
        let line = comment_with_text("/Subtype /Line /L [100 700 200 700]");
        assert_eq!(line.kind, CommentKind::Line);
        assert!(line.contains(Point::new(150.0, 92.4), 0.0), "on the stroke");
        assert!(!line.contains(Point::new(150.0, 96.0), 0.0), "beside it");
        assert!(line.contains(Point::new(150.0, 96.0), 4.0), "beside it, within the tolerance");
        assert!(
            line.contains(Point::new(203.0, 92.0), 4.0) && !line.contains(Point::new(205.0, 92.0), 4.0),
            "past its end"
        );
        // A wider stroke reaches further.
        let wide = comment_with_text("/Subtype /Line /L [100 700 200 700] /BS << /W 6 >>");
        assert!(wide.contains(Point::new(150.0, 94.9), 0.0) && !wide.contains(Point::new(150.0, 95.1), 0.0));
        // The old `/Border` counts only without a border style, which is 1 wide unless it says.
        let border = comment_with_text("/Subtype /Line /L [100 700 200 700] /Border [0 0 6]");
        assert!(border.contains(Point::new(150.0, 94.9), 0.0));
        let style_first = comment_with_text("/Subtype /Line /L [100 700 200 700] /Border [0 0 6] /BS << /S /D >>");
        assert!(!style_first.contains(Point::new(150.0, 94.9), 0.0));
    }

    #[test]
    fn a_line_with_leader_lines_reacts_on_its_offset_line_and_leaders_not_on_l() {
        // `/L` runs left-to-right at y = 600 (page y = 192). Positive `/LL` offsets counterclockwise
        // (up, smaller page y): offset line at y = 600 + 5 + 30 = 635 (page y = 157); leader lines
        // at x = 100 and x = 200 from y = 605 (page y = 187) to y = 645 (page y = 147).
        let pos = comment_with_text("/Subtype /Line /L [100 600 200 600] /LL 30 /LLE 10 /LLO 5 /BS << /W 2 >>");
        assert_eq!(pos.area.part_bounds().len(), 3, "offset line and two leader lines");
        assert!(pos.contains(Point::new(150.0, 157.0), 0.0), "on the offset line");
        assert!(
            pos.contains(Point::new(150.0, 157.9), 0.0) && !pos.contains(Point::new(150.0, 158.1), 0.0),
            "stroke width on offset line"
        );
        assert!(
            pos.contains(Point::new(100.0, 172.0), 0.0) && pos.contains(Point::new(200.0, 172.0), 0.0),
            "on both leader lines"
        );
        assert!(
            pos.contains(Point::new(100.0, 148.0), 0.0) && !pos.contains(Point::new(100.0, 145.5), 0.0),
            "on the extension, not past it"
        );
        assert!(
            pos.contains(Point::new(100.9, 172.0), 0.0) && !pos.contains(Point::new(101.1, 172.0), 0.0),
            "stroke width on leader line"
        );
        assert!(!pos.contains(Point::new(150.0, 192.0), 4.0), "not on /L");
        assert!(!pos.contains(Point::new(100.0, 192.0), 3.0), "not in the /LLO gap");
        assert!(!pos.contains(Point::new(150.0, 172.0), 4.0), "not between the leaders");

        // Negative `/LL` offsets clockwise (down, larger page y): offset line at y = 600 - 5 - 30 = 565
        // (page y = 227); leader lines from y = 595 (page y = 197) to y = 555 (page y = 237).
        let neg = comment_with_text("/Subtype /Line /L [100 600 200 600] /LL -30 /LLE 10 /LLO 5 /BS << /W 2 >>");
        assert_eq!(neg.area.part_bounds().len(), 3);
        assert!(neg.contains(Point::new(150.0, 227.0), 0.0), "negative /LL: on the offset line");
        assert!(
            neg.contains(Point::new(100.0, 212.0), 0.0) && neg.contains(Point::new(200.0, 212.0), 0.0),
            "negative /LL: on leader line"
        );
        assert!(
            neg.contains(Point::new(200.0, 236.0), 0.0) && !neg.contains(Point::new(200.0, 238.5), 0.0),
            "negative /LL: extension"
        );
        assert!(!neg.contains(Point::new(150.0, 192.0), 4.0), "negative /LL: not on /L");
        assert!(!neg.contains(Point::new(100.0, 192.0), 3.0), "negative /LL: not in /LLO gap");

        // Without `/LLE` and `/LLO`: leader lines run from `/L` straight to the offset line.
        let bare = comment_with_text("/Subtype /Line /L [100 600 200 600] /LL 30 /BS << /W 0 >>");
        assert!(bare.contains(Point::new(150.0, 162.0), 0.0), "offset line at y = 630 (page y = 162)");
        assert!(bare.contains(Point::new(100.0, 192.0), 0.0), "leader starts right at /L");
        assert!(!bare.contains(Point::new(100.0, 160.0), 0.5), "no extension past the offset line");

        // Negative `/LLE` and `/LLO` are invalid per spec and count as 0.
        let clamped = comment_with_text("/Subtype /Line /L [100 600 200 600] /LL 30 /LLE -10 /LLO -5 /BS << /W 0 >>");
        assert_eq!(clamped.area, bare.area);

        // Diagonal line: (100, 600) -> (130, 640), length 50, unit (0.6, 0.8), ccw normal (-0.8, 0.6).
        // With /LL 20 /LLO 5 /LLE 10: offset line (80, 615) -> (110, 655) (page: (80, 177) -> (110, 137));
        // leader 1 (96, 603) -> (72, 621) (page: (96, 189) -> (72, 171)).
        let diag = comment_with_text("/Subtype /Line /L [100 600 130 640] /LL 20 /LLO 5 /LLE 10 /BS << /W 0 >>");
        assert!(diag.contains(Point::new(95.0, 157.0), 0.01), "midpoint of diagonal offset line");
        assert!(diag.contains(Point::new(72.0, 171.0), 0.01), "far end of diagonal leader extension");
        assert!(!diag.contains(Point::new(115.0, 172.0), 4.0), "midpoint of diagonal /L is off");

        // `/LL 0` (even with `/LLE` and `/LLO`) stays a single stroke on `/L`; zero-length `/L` stays a dot.
        let zero_ll = comment_with_text("/Subtype /Line /L [100 600 200 600] /LL 0 /LLE 10 /LLO 5");
        assert_eq!(zero_ll.area.part_bounds().len(), 1);
        assert!(zero_ll.contains(Point::new(150.0, 192.0), 0.0));
        let dot = comment_with_text("/Subtype /Line /L [100 600 100 600] /LL 30 /BS << /W 2 >>");
        assert_eq!(dot.area.part_bounds().len(), 1);
        assert!(dot.contains(Point::new(100.0, 192.0), 0.0));
    }

    #[test]
    fn a_square_or_circle_reacts_on_its_outline_and_inside_only_when_filled() {
        // In page points the rect is 100..200 x 92..192; strokes 2 points wide, their middle a
        // point inside it.
        for subtype in ["Square", "Circle"] {
            let entries = format!("/Subtype /{subtype} /Rect [100 600 200 700] /BS << /W 2 >>");
            let outline = comment_with_text(&entries);
            assert!(outline.contains(Point::new(150.0, 93.0), 0.0), "{subtype}: the top of its outline");
            assert!(outline.contains(Point::new(101.0, 142.0), 0.0), "{subtype}: the left of its outline");
            assert!(!outline.contains(Point::new(150.0, 142.0), 4.0), "{subtype}: inside");
            let filled = comment_with_text(&format!("{entries} /IC [1 0.9 0.6]"));
            assert!(filled.contains(Point::new(150.0, 142.0), 0.0), "{subtype}: filled, inside");
            assert!(!filled.contains(Point::new(150.0, 80.0), 4.0), "{subtype}: filled, outside");
            // An empty colour array is no colour.
            let empty = comment_with_text(&format!("{entries} /IC []"));
            assert!(!empty.contains(Point::new(150.0, 142.0), 0.0), "{subtype}: /IC []");
        }
        // The circle's outline is an ellipse: its rect's corner is off it, the middle of its
        // right side on it.
        let circle = comment_with_text("/Subtype /Circle /Rect [100 600 300 700] /IC [1 0 0]");
        assert!(!circle.contains(Point::new(102.0, 94.0), 4.0), "the rect's corner");
        assert!(circle.contains(Point::new(299.5, 142.0), 0.0), "the ellipse's right end");
        assert!(circle.contains(Point::new(200.0, 92.5), 0.0), "the ellipse's top");
        // Where the document says the drawing sits inside the rect (`/RD`), the outline is there.
        let inset = comment_with_text("/Subtype /Square /Rect [100 600 200 700] /RD [10 10 10 10] /BS << /W 0 >>");
        assert!(
            inset.contains(Point::new(150.0, 102.0), 0.0) && !inset.contains(Point::new(150.0, 92.0), 4.0),
            "inset by 10"
        );
    }

    #[test]
    fn a_polygon_is_closed_a_polyline_open_and_ink_its_strokes() {
        // A triangle from (100, 92) to (200, 92) to (150, 192), in page points.
        let vertices = "/Vertices [100 700 200 700 150 600]";
        let polygon = comment_with_text(&format!("/Subtype /Polygon {vertices}"));
        let polyline = comment_with_text(&format!("/Subtype /PolyLine {vertices}"));
        assert_eq!((polygon.kind, polyline.kind), (CommentKind::Polygon, CommentKind::PolyLine));
        let closing_side = Point::new(125.0, 142.0);
        assert!(
            polygon.contains(closing_side, 0.0) && !polyline.contains(closing_side, 4.0),
            "from the last vertex back to the first"
        );
        assert!(polyline.contains(Point::new(175.0, 142.0), 0.0), "a side both have");
        assert!(!polygon.contains(Point::new(150.0, 120.0), 4.0), "inside, not filled");
        let filled = comment_with_text(&format!("/Subtype /Polygon {vertices} /IC [0 0 1]"));
        assert!(filled.contains(Point::new(150.0, 120.0), 0.0), "inside, filled");

        // Two strokes of the pen, apart: on each, not between them.
        let ink = comment_with_text("/Subtype /Ink /InkList [[100 700 200 700] [100 600 150 650 200 600]]");
        assert_eq!(ink.kind, CommentKind::Ink);
        assert!(
            ink.contains(Point::new(150.0, 92.0), 0.0)
                && ink.contains(Point::new(150.0, 142.0), 0.0)
                && ink.contains(Point::new(200.0, 192.0), 0.0)
        );
        assert!(!ink.contains(Point::new(150.0, 120.0), 4.0), "between them");
        // A dot is a stroke too; a path that isn't pairs of numbers counts for nothing.
        let dot = comment_with_text("/Subtype /Ink /InkList [[100 700] [1 2 3] [1 /x]]");
        assert!(dot.contains(Point::new(103.0, 92.0), 3.0) && !dot.contains(Point::new(105.0, 92.0), 3.0));
    }

    #[test]
    fn on_a_page_turned_sideways_a_stroke_reacts_where_it_shows() {
        // Turned clockwise: the page's own x runs down, its own y right.
        let got = comments_of(
            &[
                "/Subtype /Line /L [100 700 200 700] /Contents (Sideways)",
                "/Subtype /Line /L [100 600 200 600] /LL 30 /LLE 10 /LLO 5 /BS << /W 0 >> /Contents (Sideways leader)",
                "/Subtype /Line /L [100 600 200 600] /LL -30 /BS << /W 0 >> /Contents (Sideways negative bare)",
            ],
            90,
        );
        assert!(got[0].contains(Point::new(700.0, 150.0), 0.0) && !got[0].contains(Point::new(700.0, 205.0), 4.0));
        // PDF (100..200, 635) turns to page (635, 100..200); leaders run along x = 605..645 at y = 100 and 200.
        assert!(got[1].contains(Point::new(635.0, 150.0), 0.0), "rotated offset line");
        assert!(
            got[1].contains(Point::new(620.0, 100.0), 0.0) && got[1].contains(Point::new(645.0, 200.0), 0.0),
            "rotated leader lines"
        );
        assert!(!got[1].contains(Point::new(600.0, 150.0), 4.0), "rotated /L is off");
        // Negative `/LL` without `/LLE` or `/LLO`: PDF (100..200, 570) -> page (570, 100..200), leaders along x = 570..600.
        assert!(got[2].contains(Point::new(570.0, 150.0), 0.0), "rotated negative offset line");
        assert!(
            got[2].contains(Point::new(585.0, 100.0), 0.0) && got[2].contains(Point::new(600.0, 200.0), 0.0),
            "rotated negative bare leader"
        );
        assert!(!got[2].contains(Point::new(565.0, 100.0), 0.5), "no extension without /LLE");
        assert!(!got[2].contains(Point::new(600.0, 150.0), 4.0), "rotated negative /L is off");
    }

    #[test]
    fn boxes_along_a_stroke_cover_stretches_of_it_grown_by_the_tolerance() {
        // 100 points long: five stretches of 20, each a point wide (the stroke's half width and
        // the tolerance on either side).
        let line = comment_with_text("/Subtype /Line /L [100 700 200 700]");
        let want: Vec<crate::Rect> = (0..5)
            .map(|k| crate::Rect::new(99.0 + 20.0 * k as f64, 91.0, 101.0 + 20.0 * k as f64 + 20.0, 93.0))
            .collect();
        assert_eq!(line.area.boxes(0.5, 24.0), want);
        // Round a corner: the stretch that turns it takes in both sides.
        let corner = comment_with_text("/Subtype /PolyLine /Vertices [100 700 110 700 110 690] /BS << /W 0 >>");
        assert_eq!(corner.area.boxes(1.0, 24.0), [crate::Rect::new(99.0, 91.0, 111.0, 103.0)]);
        // A filled shape in bands across it, each as wide as the shape in it; a quad its bounds,
        // whatever the tolerance.
        let filled = comment_with_text("/Subtype /Square /Rect [100 600 200 700] /IC [1 0 0] /BS << /W 0 >>");
        let bands: Vec<crate::Rect> =
            (0..5).map(|k| crate::Rect::new(98.0, 90.0 + 20.0 * k as f64, 202.0, 114.0 + 20.0 * k as f64)).collect();
        assert_eq!(filled.area.boxes(2.0, 24.0), bands);
        let ellipse = comment_with_text("/Subtype /Circle /Rect [100 600 300 700] /IC [1 0 0] /BS << /W 0 >>");
        let boxes = ellipse.area.boxes(0.0, 24.0);
        for corner in
            [Point::new(105.0, 97.0), Point::new(295.0, 97.0), Point::new(105.0, 187.0), Point::new(295.0, 187.0)]
        {
            assert!(!boxes.iter().any(|b| b.contains(corner)), "the rect's corner {corner:?} is off the ellipse");
        }
        for p in [Point::new(200.0, 142.0), Point::new(101.0, 142.0), Point::new(200.0, 93.0), Point::new(200.0, 191.0)]
        {
            assert!(boxes.iter().any(|b| b.contains(p)), "{p:?} on the ellipse");
        }
        let note = comment_with_text("/Subtype /Text /Rect [100 600 120 620]");
        assert_eq!(note.area.boxes(2.0, 24.0), [crate::Rect::new(100.0, 172.0, 120.0, 192.0)]);
        // Every point of a circle's outline is in one of its boxes.
        let circle = comment_with_text("/Subtype /Circle /Rect [100 600 300 700] /BS << /W 0 >>");
        let boxes = circle.area.boxes(0.0, 24.0);
        assert_eq!(boxes.len(), 21, "about 484 points round, in 24-point stretches at most");
        for k in 0..360 {
            let a = (k as f64).to_radians();
            let p = Point::new(200.0 + 99.9 * a.cos(), 142.0 + 49.9 * a.sin());
            assert!(boxes.iter().any(|b| b.inflate(0.1, 0.1).contains(p)), "{p:?}");
        }
    }

    #[test]
    fn drawings_without_what_they_draw_dont_react_those_without_text_do() {
        let annots = [
            "/Subtype /Line /Contents (No ends)",
            "/Subtype /Line /L [100 700 200] /Contents (Three numbers)",
            "/Subtype /Polygon /Contents (No vertices)",
            "/Subtype /PolyLine /Vertices [] /Contents (None)",
            "/Subtype /Ink /Contents (No strokes)",
            "/Subtype /Ink /InkList [[1 2 3]] /Contents (Not a point)",
            // Without text, but drawing something.
            "/Subtype /Ink /InkList [[100 700 200 700]]",
            "/Subtype /Circle /Rect [100 600 200 700]",
        ];
        let kinds: Vec<(CommentKind, usize)> = comments_of(&annots, 0).iter().map(|c| (c.kind, c.order)).collect();
        assert_eq!(kinds, [(CommentKind::Ink, 6), (CommentKind::Circle, 7)]);
    }

    #[test]
    fn comments_know_their_place_among_all_the_pages_annotations() {
        // A link, a highlight without text, a note, a popup, a highlight.
        let annots = [
            "/Dest [{p2} /Fit]",
            "/Subtype /Highlight",
            "/Subtype /Text /Contents (A note)",
            "/Subtype /Popup",
            "/Subtype /Highlight /Contents (Marked)",
        ];
        let order: Vec<usize> = comments_of(&annots, 0).iter().map(|c| c.order).collect();
        assert_eq!(order, [1, 2, 4]);
    }

    /// Each of `comment`'s replies as "author: text".
    fn replies(comment: &Comment) -> Vec<String> {
        comment.replies.iter().map(|r| format!("{}: {}", r.author.as_deref().unwrap_or("?"), r.text)).collect()
    }

    #[test]
    fn replies_and_replies_to_them_are_listed_under_the_comment_in_date_order() {
        // Page 1's annotations are objects 8, 9, ... (after `comments_of`'s note at 7), so they
        // can answer each other as `8 0 R`...
        let got = comments_of(
            &[
                "/Subtype /Text /T (Anna) /Contents (A note) /M (D:20261116100000)",
                // Object 9, answering 10, which comes later in the page but is older.
                "/Subtype /Text /T (Anna) /Contents (Thanks.) /IRT 10 0 R /M (D:20261116120000)",
                "/Subtype /Text /T (Ben) /Contents (Checked.) /IRT 8 0 R /M (D:20261116110000)",
                "/Subtype /Text /T (Zoe) /Contents (Me too.) /IRT 8 0 R /RT /R /M (D:20261116113000)",
            ],
            0,
        );
        assert_eq!(got.len(), 1, "replies don't react on their own");
        assert_eq!(replies(&got[0]), ["Ben: Checked.", "Zoe: Me too.", "Anna: Thanks."]);
        assert_eq!(got[0].replies[0].date.map(|d| d.to_string()).as_deref(), Some("2026-11-16 11:00"));
    }

    #[test]
    fn undated_replies_come_last_in_page_order_and_replies_without_text_are_left_out() {
        let got = comments_of(
            &[
                "/Subtype /Text /Contents (A note)",
                "/Subtype /Text /T (A) /Contents (Undated first) /IRT 8 0 R",
                "/Subtype /Text /T (B) /IRT 8 0 R /M (D:20261116)",
                "/Subtype /Text /T (C) /Contents (Dated) /IRT 12 0 R /M (D:20261117)",
                "/Subtype /Text /T (D) /Contents (Undated second) /IRT 8 0 R",
                "/Subtype /Text /T (E) /Contents (Dated earlier) /IRT 8 0 R /M (D:20261115)",
            ],
            0,
        );
        // B's reply has no text, but C answers it.
        assert_eq!(replies(&got[0]), ["E: Dated earlier", "C: Dated", "A: Undated first", "D: Undated second"]);
    }

    #[test]
    fn replies_that_loop_end() {
        let got = comments_of(
            &[
                "/Subtype /Text /Contents (A note)",
                "/Subtype /Text /T (A) /Contents (One) /IRT 10 0 R",
                "/Subtype /Text /T (B) /Contents (Two) /IRT 9 0 R",
            ],
            0,
        );
        assert_eq!(got.len(), 1);
        assert_eq!(replies(&got[0]), [] as [&str; 0], "they answer each other, not the note");
    }

    /// Each of `comment`'s review states as "state by author".
    fn states(comment: &Comment) -> Vec<String> {
        comment
            .review_states
            .iter()
            .map(|r| format!("{:?} by {}", r.verdict, r.author.as_deref().unwrap_or("?")))
            .collect()
    }

    #[test]
    fn each_reviewers_latest_review_state_counts_and_none_clears_it() {
        let state = |author: &str, state: &str, date: &str| {
            format!(
                "/Subtype /Text /T ({author}) /IRT 8 0 R /StateModel (Review) /State ({state}) /M (D:{date}) /Contents ({state} set by {author})"
            )
        };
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
    fn comments_with_replies_or_review_states_and_text_boxes_react_with_or_without_them() {
        let got = comments_of(
            &[
                "/Subtype /Highlight",
                "/Subtype /Text /T (Ben) /Contents (On a plain highlight) /IRT 8 0 R",
                "/Subtype /FreeText /Contents (Words on the page)",
                "/Subtype /FreeText /Contents (Words on the page too)",
                "/Subtype /Text /T (Ben) /Contents (On a text box) /IRT 11 0 R",
                "/Subtype /Underline",
                "/Subtype /Text /T (Ben) /IRT 13 0 R /StateModel (Review) /State (Accepted)",
            ],
            0,
        );
        let summary: Vec<(CommentKind, Option<&str>, usize)> =
            got.iter().map(|c| (c.kind, c.text.as_deref(), c.replies.len() + c.review_states.len())).collect();
        use CommentKind::*;
        assert_eq!(
            summary,
            [
                (Highlight, None, 1),
                (TextBox, Some("Words on the page"), 0),
                (TextBox, Some("Words on the page too"), 1),
                (Underline, None, 1)
            ]
        );
    }

    #[test]
    fn grouped_comments_act_as_their_head_whose_area_takes_in_theirs() {
        let got = comments_of(
            &[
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
            ],
            0,
        );
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].kind, got[0].text.as_deref()), (CommentKind::Highlight, Some("The head")));
        assert_eq!(
            bounds(&got[0]),
            [
                crate::Rect::new(72.0, 77.0, 200.0, 92.0),
                crate::Rect::new(300.0, 72.0, 320.0, 92.0),
                crate::Rect::new(400.0, 72.0, 420.0, 92.0)
            ]
        );
        assert!(got[0].contains(Point::new(310.0, 80.0), 0.0), "on the member");
        assert_eq!(replies(&got[0]), ["Ben: A reply", "Kim: On the member"]);
        assert_eq!(got[1].text.as_deref(), Some("Headless"));
    }

    /// Page 1's comments where that is one file attachment with `entries`, its file
    /// specification able to point at an embedded file whose stream has `file` (dictionary
    /// entries) as `8 0 R`.
    fn attachments(entries: &str, file: &str) -> Vec<Comment> {
        let note = "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (Not on the page) >>";
        let file = format!("<< /Type /EmbeddedFile {file} /Length 9 >>\nstream\nNot read.\nendstream");
        pdf_with("", &[note, &file], &[format!("/Subtype /FileAttachment /Rect [72 700 88 720] {entries}")], 0)
            .comments(0)
    }

    /// The name of the file (see [`Attachment::name`]) that an attachment whose file
    /// specification is `fs` carries.
    fn attached_name(fs: &str) -> Option<String> {
        attachments(&format!("/FS {fs}"), "").into_iter().next()?.attachment.map(|a| a.name)
    }

    #[test]
    fn an_attachment_is_named_by_its_file_specification() {
        let got = attachments("/T (Anna) /Contents (The budget.) /FS << /Type /Filespec /F (budget.xlsx) >>", "");
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].kind, got[0].text.as_deref()), (CommentKind::Attachment, Some("The budget.")));
        assert_eq!(got[0].area.part_bounds(), [crate::Rect::new(72.0, 72.0, 88.0, 92.0)], "its rect");
        // The name in Unicode (`/UF`) comes first; both are text strings.
        let both = format!("<< /Type /Filespec /F (Zoe.txt) /UF {} >>", utf16("Zoë.txt"));
        assert_eq!(attached_name(&both).as_deref(), Some("Zoë.txt"));
        assert_eq!(attached_name(&format!("<< /F {} >>", utf16("Zoë.txt"))).as_deref(), Some("Zoë.txt"));
        // A file specification can be just the name.
        assert_eq!(attached_name("(plain.pdf)").as_deref(), Some("plain.pdf"));
    }

    /// How the file an attachment carries shows, its embedded file's stream having `file`.
    fn attached(file: &str) -> String {
        let got = attachments("/FS << /F (budget.xlsx) /EF << /F 8 0 R >> >>", file);
        got[0].attachment.as_ref().expect("an attachment").to_string()
    }

    #[test]
    fn an_attachment_shows_its_name_and_size_in_bytes_kilobytes_or_megabytes() {
        assert_eq!(attached("/Params << /Size 12345 >>"), "budget.xlsx (12 KB)");
        assert_eq!(attached("/Params << /Size 0 >>"), "budget.xlsx (0 B)");
        assert_eq!(attached("/Params << /Size 1023 >>"), "budget.xlsx (1023 B)");
        assert_eq!(attached("/Params << /Size 1024 >>"), "budget.xlsx (1 KB)");
        assert_eq!(attached("/Params << /Size 1535 >>"), "budget.xlsx (1 KB)");
        assert_eq!(attached("/Params << /Size 1536 >>"), "budget.xlsx (2 KB)");
        assert_eq!(attached("/Params << /Size 5000000 >>"), "budget.xlsx (5 MB)");
        // What would round to 1024 KB is 1 MB.
        assert_eq!(attached("/Params << /Size 1048063 >>"), "budget.xlsx (1023 KB)");
        assert_eq!(attached("/Params << /Size 1048064 >>"), "budget.xlsx (1 MB)");
        assert_eq!(attached("/Params << /Size 1048575 >>"), "budget.xlsx (1 MB)");
        assert_eq!(attached("/Params << /Size 3221225472 >>"), "budget.xlsx (3072 MB)");
        // Without a size, or one that isn't one, just the name. The stream's own length isn't
        // the file's size: it may be compressed.
        assert_eq!(attached(""), "budget.xlsx");
        assert_eq!(attached("/Params << >>"), "budget.xlsx");
        assert_eq!(attached("/Params << /Size -1 >>"), "budget.xlsx");
        assert_eq!(attached("/Params << /Size (12) >>"), "budget.xlsx");
        // Not embedded: there's a name but no file to have a size.
        let got = attachments("/FS << /F (budget.xlsx) >>", "/Params << /Size 12345 >>");
        assert_eq!(got[0].attachment.as_ref().unwrap().to_string(), "budget.xlsx");
    }

    #[test]
    fn an_attachment_reacts_with_or_without_text_or_a_file_name() {
        let named = attachments("/FS << /F (budget.xlsx) >>", "");
        assert_eq!(named.len(), 1, "a file name is enough");
        assert_eq!(named[0].text, None);
        let unnamed = attachments("/Contents (A file without a name.) /FS << /F () /UF ( ) >>", "");
        assert_eq!((unnamed.len(), unnamed[0].attachment.as_ref()), (1, None), "its text is enough");
        let neither = attachments("/FS << /F () >>", "");
        assert_eq!(
            (neither.len(), neither[0].attachment.as_ref(), neither[0].text.as_ref()),
            (1, None, None),
            "neither"
        );
        assert_eq!(attachments("", "").len(), 1, "no file specification at all");
        // Other comments have no attachment line.
        assert_eq!(note("/FS << /F (budget.xlsx) >>").attachment, None);
    }

    #[test]
    fn the_fixtures_comments_that_react_are_its_shown_ones_that_arent_replies() {
        let doc = open("viewer-test-comments.pdf");
        let summary = |page: usize| -> Vec<(CommentKind, Option<String>, Option<String>, usize)> {
            doc.comments(page)
                .into_iter()
                .map(|c| (c.kind, c.author, c.date.map(|d| d.to_string()), c.area.part_bounds().len()))
                .collect()
        };
        use CommentKind::*;
        let s = |x: &str| Some(x.to_string());
        // Not the replies, the review states, the hidden note or the grouped note; the plain
        // highlight and the text box without replies too. The two highlights after the notes
        // overlap links, and the last one takes in its group's note. Then the drawings, the attachments, a
        // stamp, an inserted text, a replaced text (a struck-out word) and a dimension line.
        assert_eq!(
            summary(0),
            [
                (Note, s("Anna"), s("2026-11-16 14:03"), 1),
                (Highlight, s("Ben"), s("2026-11-16 14:30"), 2),
                (Underline, s("Anna"), s("2026-11-16 14:10"), 1),
                (StrikeOut, s("Ben"), s("2026-11-16 15:15"), 1),
                (Highlight, s("Anna"), s("2026-11-16 14:15"), 1),
                (Note, s("Zoë"), s("2026-11-15 09:30"), 1),
                (Note, None, s("2026-11-14"), 1),
                (Highlight, s("Ben"), s("2026-11-16 15:20"), 1),
                (Highlight, s("Anna"), s("2026-11-16 15:25"), 1),
                (TextBox, s("Anna"), s("2026-11-16 16:05"), 1),
                (TextBox, s("Ben"), s("2026-11-16 16:10"), 1),
                (Highlight, s("Anna"), s("2026-11-16 16:20"), 2),
                (Circle, s("Ben"), s("2026-11-16 16:30"), 1),
                (Ink, s("Anna"), s("2026-11-16 16:35"), 1),
                (Square, s("Ben"), s("2026-11-16 16:40"), 1),
                (Attachment, s("Anna"), s("2026-11-16 16:45"), 1),
                (Attachment, s("Ben"), s("2026-11-16 16:50"), 1),
                (Stamp, s("Ben"), s("2026-11-16 16:55"), 1),
                (InsertedText, s("Anna"), s("2026-11-16 17:00"), 1),
                (ReplacedText, s("Anna"), s("2026-11-16 17:05"), 2),
                (Line, s("Ben"), s("2026-11-16 17:10"), 3),
            ]
        );
        // The dimension line is drawn at PDF y = 70 (page y = 722), not at `/L` (y = 40 / page 752).
        let dim = &doc.comments(0)[20];
        assert_ne!(colour_at(132, 70), [255, 255, 255], "the offset line's stroke is drawn");
        assert_ne!(colour_at(72, 60), [255, 255, 255], "the leader line's stroke is drawn");
        assert_eq!(colour_at(132, 40), [255, 255, 255], "nothing drawn at /L");
        assert!(dim.contains(Point::new(132.0, 722.0), 0.0) && !dim.contains(Point::new(132.0, 752.0), 4.0));
        // The replaced text's text is the new word; it takes in the word it strikes out.
        let replaced = &doc.comments(0)[19];
        assert_eq!(replaced.text.as_deref(), Some("fourteen"));
        let words = doc.text(0);
        let struck: String = words
            .glyphs
            .iter()
            .filter(|g| replaced.contains(g.bbox().center(), 0.0))
            .map(|g| g.text.as_str())
            .collect();
        assert_eq!(struck, "twelve");
        // The attachments: one with a size and a text, one with just its name.
        let attached = |k: usize| doc.comments(0)[k].attachment.as_ref().map(|a| a.to_string());
        assert_eq!(
            (attached(15), doc.comments(0)[15].text.as_deref()),
            (s("budget.xlsx (12 KB)"), Some("Next year's budget, for the meeting."))
        );
        assert_eq!((attached(16), doc.comments(0)[16].text.as_deref()), (s("notes.txt"), None));
        // The circle's paragraph is inside it, not on it; the square's middle is on it, filled.
        let words = doc.text(0);
        let inside: String = words
            .glyphs
            .iter()
            .filter(|g| g.bbox().center().y > 440.0 && g.bbox().center().y < 470.0)
            .map(|g| g.text.as_str())
            .collect();
        assert_eq!(inside, "Aredcirclegoesaroundthesetwolines,withacommentonthecircleonly.");
        assert!(
            words.glyphs.iter().all(|g| !doc.comments(0)[12].contains(g.bbox().center(), 4.0)),
            "no word of it is on the circle"
        );
        assert!(doc.comments(0)[14].contains(Point::new(102.0, 567.0), 0.0), "the square's middle");
        let note = &doc.comments(0)[0];
        assert_eq!(replies(note), ["Ben: Checked, it reads well.", "Anna: Thank you, then it stays."]);
        assert_eq!(states(note), ["Accepted by Ben"], "Zoë took hers back");
        assert_eq!(replies(&doc.comments(0)[10]), ["Anna: A reply to the text box."]);
        assert_eq!(
            doc.comments(0)[5].text.as_deref(),
            Some(
                "First, the numbers on page 2.\nSecond, the chart.\nThird, the summary.\nFourth, the appendix.\nFifth, the references."
            )
        );
        assert_eq!(summary(1), [(Highlight, s("Anna"), s("2026-11-16 14:20"), 1)]);
        // Shown sideways, the highlight's word is where the page's text layer has it.
        let words = doc.text(1);
        let on: String = words
            .glyphs
            .iter()
            .filter(|g| doc.comments(1)[0].contains(g.bbox().center(), 0.0))
            .map(|g| g.text.as_str())
            .collect();
        assert_eq!(on, "highlight");
    }
}
