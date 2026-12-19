//! Text marks a reader makes from a selection (see the glossary: Text mark), for
//! [`Edit::AddTextMark`]: a highlight, an underline, a squiggly underline or a strike-out.
//!
//! A mark is one annotation per page its words are on, written as Acrobat writes one: `/Type
//! /Annot`, its `/Subtype`, `/Rect` around its quads, `/QuadPoints` (one quad per line), `/C`, `/T`
//! (the author), `/M` and `/CreationDate` (when it was made, in the reader's time zone), `/NM` (a
//! name of its own, from that time), `/P` (its page) and `/F 4` (Print), and an appearance that
//! other viewers draw as it is: a form over `/Rect` (with `/BBox` the same, so its space is the
//! page's) drawing each quad in the mark's color. A highlight fills it, multiplied with what's
//! under it so the words stay readable; an underline is a line near its bottom edge, a squiggly
//! one a zigzag along it, a strike-out a line through its middle, each as thick as the quad is
//! tall allows (as Acrobat's are). It is appended to a new version of the page's `/Annots`, so
//! it's drawn on top.
//!
//! [`Edit::AddTextMark`]: crate::Edit::AddTextMark

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use hayro::hayro_syntax::object::{Array, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;
use hayro::kurbo::{Point, Rect};

use crate::pdf_date::pdf_date;
use crate::text_string::text_bytes;
use crate::writer::{Dict, Obj, Update, Value, alloc};

/// What a text mark does to its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextMarkKind {
    /// Colors them, as a highlighter pen does.
    Highlight,
    /// Underlines them.
    Underline,
    /// Underlines them with a wavy line.
    Squiggly,
    /// Strikes them out.
    StrikeOut,
}

impl TextMarkKind {
    /// Every kind, in the order the viewer offers them.
    pub const ALL: [TextMarkKind; 4] =
        [TextMarkKind::Highlight, TextMarkKind::Underline, TextMarkKind::Squiggly, TextMarkKind::StrikeOut];

    /// How thick its line is, as a share of the height of the quad it's in (none for a
    /// highlight, which fills its quads).
    fn line_width(self) -> f64 {
        match self {
            TextMarkKind::Highlight => 0.0,
            TextMarkKind::Underline | TextMarkKind::StrikeOut => LINE_WIDTH,
            TextMarkKind::Squiggly => SQUIGGLE_WIDTH,
        }
    }

    /// The kind of text mark an annotation of subtype `subtype` is, if it's one.
    pub(crate) fn of_subtype(subtype: &[u8]) -> Option<TextMarkKind> {
        TextMarkKind::ALL.into_iter().find(|k| k.subtype() == subtype)
    }

    fn subtype(self) -> &'static [u8] {
        match self {
            TextMarkKind::Highlight => b"Highlight",
            TextMarkKind::Underline => b"Underline",
            TextMarkKind::Squiggly => b"Squiggly",
            TextMarkKind::StrikeOut => b"StrikeOut",
        }
    }
}

/// A color in RGB, 0 to 255 each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Color {
    /// Its components from 0 to 1, as PDF colors go, to three places.
    fn components(self) -> [f64; 3] {
        [self.r, self.g, self.b].map(|c| round(f64::from(c) / 255.0))
    }
}

/// A moment, and the time zone it's written in: `utc_offset_minutes` ahead of UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// The moment.
    pub time: SystemTime,
    /// How far ahead of UTC its time zone is, in minutes (negative behind it).
    pub utc_offset_minutes: i32,
}

/// A text mark to make: what it does, in which color, by whom and when, over which words.
#[derive(Clone, Debug, PartialEq)]
pub struct TextMark {
    /// What it does to its words.
    pub kind: TextMarkKind,
    /// Its color (`/C`).
    pub color: Color,
    /// Who makes it, if known.
    pub author: Option<String>,
    /// When.
    pub time: LocalTime,
    /// The words it marks: for each page they're on (numbered as [`crate::Edit`] numbers pages),
    /// one quad per line, in the PDF's user space, each one's corners as Acrobat writes them (see
    /// [`crate::TextPage::mark_quads`]). A page without quads gets no mark.
    pub pages: Vec<(usize, Vec<[Point; 4]>)>,
}

impl TextMark {
    /// The pages it marks, each with its quads there: those of [`TextMark::pages`] with quads.
    pub(crate) fn marked_pages(&self) -> impl Iterator<Item = (usize, &[[Point; 4]])> {
        self.pages.iter().filter(|(_, quads)| !quads.is_empty()).map(|(p, quads)| (*p, quads.as_slice()))
    }
}

/// `v` to three places, as marks and signatures write their numbers.
pub(crate) fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Writes into `update` the annotation of `mark` over `quads` on page `page` (its object),
/// whose `/Annots` are `annots`, appending it there; `nth` (its place among the marks the update
/// writes) makes its `/NM` one of its own, with the mark's time. New objects are numbered from
/// `next`.
pub(crate) fn write(
    mark: &TextMark,
    quads: &[[Point; 4]],
    nth: usize,
    page: ObjectIdentifier,
    annots: &mut Vec<Value>,
    next: &mut u32,
    update: &mut Update,
) {
    let quads = marked_quads(quads);
    let Some(rect) = drawn_rect(mark.kind, &quads) else { return };
    let [r, g, b] = mark.color.components();
    let num = Value::Real;
    let appearance = write_appearance(mark.kind, mark.color, &quads, rect, alloc(next), update);

    let date = pdf_date(mark.time.time, mark.time.utc_offset_minutes).map(|d| Value::String(d.into_bytes()));
    let since = mark.time.time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut dict = Dict::default();
    dict.set(b"Type", Value::Name(b"Annot".to_vec()));
    dict.set(b"Subtype", Value::Name(mark.kind.subtype().to_vec()));
    dict.set(b"Rect", rect_value(rect));
    dict.set(b"QuadPoints", Value::Array(quads.iter().flatten().flat_map(|p| [num(p.x), num(p.y)]).collect()));
    dict.set(b"C", Value::Array([r, g, b].map(num).to_vec()));
    if let Some(author) = &mark.author {
        dict.set(b"T", Value::String(text_bytes(author)));
    }
    if let Some(date) = date {
        dict.set(b"M", date.clone());
        dict.set(b"CreationDate", date);
    }
    let name = format!("pagurus-{}{:09}-{nth}", since.as_secs(), since.subsec_nanos());
    dict.set(b"NM", Value::String(name.into_bytes()));
    dict.set(b"P", Value::Ref(page));
    dict.set(b"F", Value::Int(4));
    dict.set(b"AP", appearance_dict(appearance));
    let id = alloc(next);
    update.set(id, Obj::Value(Value::Dict(dict)));
    annots.push(Value::Ref(id));
}

/// The area a mark of `kind` over `quads` draws in: their bounds, and as far past them as half a
/// line's stroke reaches (a squiggle's ends do); None without quads.
fn drawn_rect(kind: TextMarkKind, quads: &[[Point; 4]]) -> Option<Rect> {
    let tallest = quads.iter().filter_map(|&q| height(q)).fold(0.0, f64::max);
    let half = round(kind.line_width() * tallest / 2.0);
    Some(bounds(quads)?.inflate(half, half))
}

/// Where a mark is, on a page: the page turned by `rotation` degrees clockwise (its `/Rotate`
/// as the file has it, which tells which way its words read), whose objects are `xref`'s.
#[derive(Clone, Copy)]
pub(crate) struct OnPage<'a> {
    pub(crate) rotation: i32,
    pub(crate) xref: &'a XRef,
}

/// Recolors text mark annotation `dict`, of `kind`, to `color` at `time`: its `/C`, its `/M`,
/// and a new appearance (written into `update`) drawing it over its quads (see [`quads_of`]),
/// else over its `/Rect` as one quad, its words read as the page shows them. Without anything to
/// draw over it keeps the one it has (a mark without a `/Rect` is no comment that reacts). Its
/// `/Rect` grows to take in its lines' strokes, which a tight one from another app would cut
/// off. An appearance this update wrote for it already is written over; a new one is numbered
/// from `next`.
pub(crate) fn recolor(
    dict: &mut Dict,
    kind: TextMarkKind,
    color: Color,
    time: LocalTime,
    page: OnPage<'_>,
    next: &mut u32,
    update: &mut Update,
) {
    let xref = page.xref;
    dict.set(b"C", Value::Array(color.components().map(Value::Real).to_vec()));
    if let Some(date) = pdf_date(time.time, time.utc_offset_minutes) {
        dict.set(b"M", Value::String(date.into_bytes()));
    }
    let Some(rect) = rect_of(dict, xref) else { return };
    let quads = marked_quads(&quads_of(dict, rect, xref).unwrap_or_else(|| vec![rect_quad(rect, page.rotation)]));
    let Some(drawn) = drawn_rect(kind, &quads) else { return };
    let rect = drawn.union(rect);
    dict.set(b"Rect", rect_value(rect));
    let own = match dict.get(b"AP") {
        Some(Value::Dict(ap)) => match ap.get(b"N") {
            Some(&Value::Ref(id)) => update.mark_appearances.contains(&id).then_some(id),
            _ => None,
        },
        _ => None,
    };
    let appearance = write_appearance(kind, color, &quads, rect, own.unwrap_or_else(|| alloc(next)), update);
    dict.set(b"AP", appearance_dict(appearance));
}

/// Rect `rect` as a quad (see [`TextMark::pages`]) over words that read as a page turned by
/// `rotation` degrees clockwise shows them: its top-left corner the one that shows top-left.
fn rect_quad(rect: Rect, rotation: i32) -> [Point; 4] {
    let corners =
        [(rect.x0, rect.y0), (rect.x1, rect.y0), (rect.x0, rect.y1), (rect.x1, rect.y1)].map(|(x, y)| Point::new(x, y));
    // Where each shows, y down: the page turned, then flipped.
    let turn = hayro::kurbo::Affine::FLIP_Y * hayro::kurbo::Affine::rotate(-f64::from(rotation).to_radians());
    let shown = |p: Point| turn * p;
    let pick = |score: &dyn Fn(Point) -> f64| {
        corners.into_iter().max_by(|a, b| score(shown(*a)).total_cmp(&score(shown(*b)))).unwrap_or(corners[0])
    };
    [pick(&|p| -p.x - p.y), pick(&|p| p.x - p.y), pick(&|p| p.y - p.x), pick(&|p| p.x + p.y)]
}

/// Quad `q`'s corners in the order Acrobat writes them (top-left, top-right, bottom-left,
/// bottom-right), from any of the orders apps write: Acrobat's, or its bottom edge first; or
/// around the quad, as the PDF standard has it (from the bottom-left, counterclockwise), clockwise
/// from the top-left, or counterclockwise from it. In the PDF's space (y up) the words' top edge
/// runs clockwise round the quad, whichever way the page turns; around it, the longer of its
/// first two edges is along the words.
fn acrobat_order(q: [Point; 4]) -> [Point; 4] {
    let [a, b, c, d] = q;
    // Twice the signed area of the quad around `p` in its order: negative clockwise; None unless
    // it's convex, every turn the same way.
    let around = |p: [Point; 4]| {
        let turns: Vec<f64> = (0..4).map(|i| (p[(i + 1) % 4] - p[i]).cross(p[(i + 2) % 4] - p[(i + 1) % 4])).collect();
        let convex = turns.iter().all(|&t| t > 0.0) || turns.iter().all(|&t| t < 0.0);
        convex.then(|| (0..4).map(|i| p[i].to_vec2().cross(p[(i + 1) % 4].to_vec2())).sum::<f64>())
    };
    if let Some(area) = around([a, b, d, c]) {
        // A Z: the top edge first (Acrobat's, clockwise round), else the bottom edge.
        if area < 0.0 { q } else { [c, d, a, b] }
    } else if let Some(area) = around(q) {
        if area < 0.0 {
            // Clockwise from the top-left.
            [a, b, d, c]
        } else if (b - a).hypot() >= (c - b).hypot() {
            // Counterclockwise from the bottom-left, along the words first.
            [d, c, a, b]
        } else {
            // Counterclockwise from the top-left, down first.
            [a, d, b, c]
        }
    } else {
        q
    }
}

/// The number `v` is, if it's one written in place.
fn number(v: &Value) -> Option<f64> {
    match *v {
        Value::Int(i) => Some(i as f64),
        Value::Real(r) => Some(r),
        _ => None,
    }
}

/// The numbers of `dict`'s array `key`, if it's an array of numbers only: written in place, or
/// as an object of its own (read through `xref`).
fn numbers_of(dict: &Dict, key: &[u8], xref: &XRef) -> Option<Vec<f64>> {
    match dict.get(key)? {
        Value::Array(a) => a.iter().map(number).collect(),
        &Value::Ref(id) => {
            let a = xref.get::<Array<'_>>(id)?;
            let nums: Vec<f64> = a.iter::<f64>().collect();
            (nums.len() == a.raw_iter().count()).then_some(nums)
        }
        _ => None,
    }
}

/// Annotation `dict`'s `/Rect`, whichever way round its corners come.
fn rect_of(dict: &Dict, xref: &XRef) -> Option<Rect> {
    let &[x0, y0, x1, y1] = numbers_of(dict, b"Rect", xref)?.as_slice() else { return None };
    let r = Rect::new(x0, y0, x1, y1).abs();
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()).then_some(r)
}

/// Annotation `dict`'s `/QuadPoints`, their corners put as Acrobat writes them (top-left,
/// top-right, bottom-left, bottom-right; see [`acrobat_order`]): None unless each quad has a height to mark (see [`height`]) and
/// every corner is inside `rect` (give or take a point), as the comment's area takes them.
fn quads_of(dict: &Dict, rect: Rect, xref: &XRef) -> Option<Vec<[Point; 4]>> {
    let nums = numbers_of(dict, b"QuadPoints", xref)?;
    if nums.is_empty() || !nums.len().is_multiple_of(8) {
        return None;
    }
    let slack = rect.inflate(1.0, 1.0);
    let quads: Vec<[Point; 4]> = nums
        .as_chunks::<8>()
        .0
        .iter()
        .map(|q| acrobat_order([0, 2, 4, 6].map(|i| Point::new(q[i], q[i + 1]))))
        .collect();
    quads.iter().all(|&q| height(q).is_some() && q.iter().all(|p| slack.contains(*p))).then_some(quads)
}

/// `quads` as a mark draws them: their numbers to three places, those without a height to mark
/// left out.
fn marked_quads(quads: &[[Point; 4]]) -> Vec<[Point; 4]> {
    quads.iter().map(|q| q.map(|p| Point::new(round(p.x), round(p.y)))).filter(|&q| height(q).is_some()).collect()
}

/// `rect` as an array of numbers.
pub(crate) fn rect_value(rect: Rect) -> Value {
    Value::Array([rect.x0, rect.y0, rect.x1, rect.y1].map(Value::Real).to_vec())
}

/// An annotation's `/AP` whose normal appearance is form `appearance`.
pub(crate) fn appearance_dict(appearance: ObjectIdentifier) -> Value {
    let mut ap = Dict::default();
    ap.set(b"N", Value::Ref(appearance));
    Value::Dict(ap)
}

/// Writes into `update`, as object `id`, the appearance of a mark of `kind` in `color` over
/// `quads`: a form over `rect` (with `/BBox` the same, so its space is the page's), a
/// highlight's multiplied with what's under it. Its object.
fn write_appearance(
    kind: TextMarkKind,
    color: Color,
    quads: &[[Point; 4]],
    rect: Rect,
    id: ObjectIdentifier,
    update: &mut Update,
) -> ObjectIdentifier {
    let content = appearance(kind, color.components(), quads);
    let mut resources = Dict::default();
    if kind == TextMarkKind::Highlight {
        let mut gs = Dict::default();
        gs.set(b"Type", Value::Name(b"ExtGState".to_vec()));
        gs.set(b"BM", Value::Name(b"Multiply".to_vec()));
        let mut ext = Dict::default();
        ext.set(b"GS0", Value::Dict(gs));
        resources.set(b"ExtGState", Value::Dict(ext));
    }
    let mut form = Dict::default();
    form.set(b"Type", Value::Name(b"XObject".to_vec()));
    form.set(b"Subtype", Value::Name(b"Form".to_vec()));
    form.set(b"BBox", rect_value(rect));
    form.set(b"Resources", Value::Dict(resources));
    update.set(id, Obj::Stream { dict: form, data: content.into_bytes() });
    update.mark_appearances.insert(id);
    id
}

/// How far above a quad's bottom edge an underline runs, as a share of the quad's height. The
/// text layer's quads reach a fifth of the em below the baseline: this is just under it.
const UNDERLINE_AT: f64 = 0.1;
/// How thick an underline or strike-out is, as a share of its quad's height.
const LINE_WIDTH: f64 = 0.07;
/// How thick a squiggly underline's line is, as a share of its quad's height.
const SQUIGGLE_WIDTH: f64 = 0.05;
/// How far it swings above and below its middle, as a share of its quad's height.
const SQUIGGLE_SWING: f64 = 0.05;
/// How long one swing is along it, as a share of its quad's height.
const SQUIGGLE_STEP: f64 = 0.12;
/// The most swings a squiggle takes in one quad.
const MAX_SQUIGGLE_STEPS: usize = 2000;
/// The least height, in points, a quad needs to be marked (the text layer leaves out smaller
/// glyphs); and it has to have some length.
const MIN_HEIGHT: f64 = 0.5;

/// The height of quad `q` (top-left, top-right, bottom-left, bottom-right) at its start, if it's
/// one to mark: every corner a number, at least [`MIN_HEIGHT`] tall, of some length.
fn height([tl, _, bl, br]: [Point; 4]) -> Option<f64> {
    let (h, length) = ((tl - bl).hypot(), (br - bl).hypot());
    (h.is_finite() && length.is_finite() && h >= MIN_HEIGHT && length > 0.0).then_some(h)
}

/// The content stream drawing a mark of `kind` in color `rgb` over `quads` (each top-left,
/// top-right, bottom-left, bottom-right), in the page's space.
fn appearance(kind: TextMarkKind, [r, g, b]: [f64; 3], quads: &[[Point; 4]]) -> String {
    let color = format!("{} {} {}", fmt(r), fmt(g), fmt(b));
    match kind {
        TextMarkKind::Highlight => fill(&color, quads),
        TextMarkKind::Underline => {
            stroke(&color, quads, kind.line_width(), |a, b, _| vec![a(UNDERLINE_AT), b(UNDERLINE_AT)])
        }
        TextMarkKind::StrikeOut => stroke(&color, quads, kind.line_width(), |a, b, _| vec![a(0.5), b(0.5)]),
        TextMarkKind::Squiggly => stroke(&color, quads, kind.line_width(), |a, b, steps| {
            (0..=steps)
                .map(|i| {
                    let swing = if i % 2 == 0 { -SQUIGGLE_SWING } else { SQUIGGLE_SWING };
                    let (start, end) = (a(UNDERLINE_AT + swing), b(UNDERLINE_AT + swing));
                    start.lerp(end, i as f64 / steps as f64)
                })
                .collect()
        }),
    }
}

/// Writes point `p` and operator `op` to content stream `s`.
fn point(s: &mut String, op: &str, p: Point) {
    write!(s, "{} {} {op} ", fmt(p.x), fmt(p.y)).unwrap();
}

/// A highlight's content: `quads` filled in `color`, multiplied with the page (`/GS0`).
fn fill(color: &str, quads: &[[Point; 4]]) -> String {
    let mut s = format!("/GS0 gs {color} rg\n");
    for &[tl, tr, bl, br] in quads {
        for (op, p) in [("m", tl), ("l", tr), ("l", br), ("l", bl)] {
            point(&mut s, op, p);
        }
        s.push_str("h\n");
    }
    s.push_str("f\n");
    s
}

/// A line mark's content: in each of `quads`, a line `width` of its height thick in `color`
/// through the points `path` gives. `path` gets the points a share of the way up the quad's
/// start edge and up its end edge (each edge its own height: a line ending in a superscript is
/// shorter there), and how many swings of a squiggle fit along it.
fn stroke(
    color: &str,
    quads: &[[Point; 4]],
    width: f64,
    path: impl Fn(&dyn Fn(f64) -> Point, &dyn Fn(f64) -> Point, usize) -> Vec<Point>,
) -> String {
    let mut s = format!("{color} RG 1 j\n");
    for &[tl, tr, bl, br] in quads {
        let Some(h) = height([tl, tr, bl, br]) else { continue };
        let start = |t: f64| bl.lerp(tl, t);
        let end = |t: f64| br.lerp(tr, t);
        let steps = ((br - bl).hypot() / (SQUIGGLE_STEP * h)).ceil().clamp(1.0, MAX_SQUIGGLE_STEPS as f64) as usize;
        write!(s, "{} w ", fmt(width * h)).unwrap();
        for (i, p) in path(&start, &end, steps).into_iter().enumerate() {
            point(&mut s, if i == 0 { "m" } else { "l" }, p);
        }
        s.push_str("S\n");
    }
    s
}

/// The entries of page dictionary `page`'s `/Annots` as the update so far leaves them: written in
/// the page or in an array object of their own (as `update` or else `xref` has it).
pub(crate) fn annots(page: &Dict, update: &Update, xref: &XRef) -> Vec<Value> {
    match page.get(b"Annots") {
        Some(Value::Array(a)) => a.clone(),
        Some(&Value::Ref(id)) => match update.get(id) {
            Some(Obj::Value(Value::Array(a))) => a.clone(),
            Some(_) => Vec::new(),
            None => xref
                .get::<Array<'_>>(id)
                .map_or_else(Vec::new, |a| a.raw_iter().map(|v| Value::from_hayro(&v)).collect()),
        },
        _ => Vec::new(),
    }
}

/// The smallest rectangle around every corner of `quads`; None without any.
fn bounds(quads: &[[Point; 4]]) -> Option<Rect> {
    let mut points = quads.iter().flatten();
    let first = *points.next()?;
    Some(points.fold(Rect::from_points(first, first), |r, p| r.union_pt(*p)))
}

/// `v` as a content stream number: up to three places, no trailing zeros.
pub(crate) fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;
    use std::sync::Arc;
    use std::time::Duration;

    use hayro::hayro_syntax::object::{Dict as HayroDict, Name, Object, Stream, String as PdfString};

    use super::*;
    use crate::{Bytes, Document, Edit, TextPage, apply_edits, source_page_count};

    fn fixture(name: &str) -> Bytes {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name);
        Arc::new(std::fs::read(path).unwrap())
    }

    /// The comments fixture: page 2 turned by `/Rotate 90`, page 3 with two paragraphs of plain
    /// text (lines at y 680 and 666, then 640, in 11 point Times from x 72).
    const COMMENTS: &str = "viewer-test-comments.pdf";

    const YELLOW: Color = Color { r: 255, g: 230, b: 0 };
    /// 2026-11-16 13:03 UTC.
    const AT: u64 = 1_794_834_180;

    /// The glyphs of `text` that spell `needle` (spaces left out).
    fn find(text: &TextPage, needle: &str) -> Range<usize> {
        let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
        let flat: String = text.glyphs.iter().map(|g| g.text.as_str()).collect();
        let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on the page"));
        let starts: Vec<usize> = text
            .glyphs
            .iter()
            .scan(0, |len, g| {
                *len += g.text.len();
                Some(*len - g.text.len())
            })
            .collect();
        let first = starts.iter().position(|&s| s == at).unwrap();
        let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
        first..last + 1
    }

    fn highlight(doc: &Document, author: Option<&str>, pages: &[(usize, &str)]) -> Edit {
        Edit::AddTextMark(TextMark {
            kind: TextMarkKind::Highlight,
            color: YELLOW,
            author: author.map(str::to_string),
            time: LocalTime { time: UNIX_EPOCH + Duration::from_secs(AT), utc_offset_minutes: 60 },
            pages: pages
                .iter()
                .map(|&(p, needle)| {
                    let text = doc.text(p);
                    (p, text.mark_quads(find(&text, needle)))
                })
                .collect(),
        })
    }

    /// The annotations of page `page` of `doc`, in `/Annots` order.
    fn annots(doc: &Document, page: usize) -> Vec<HayroDict<'_>> {
        let page = &doc.pdf.pages()[page];
        page.raw().get::<Array<'_>>(b"Annots").map_or_else(Vec::new, |a| a.iter::<HayroDict<'_>>().collect())
    }

    fn numbers(dict: &HayroDict<'_>, key: &[u8]) -> Vec<f64> {
        dict.get::<Array<'_>>(key).map_or_else(Vec::new, |a| a.iter::<f64>().collect())
    }

    fn string(dict: &HayroDict<'_>, key: &[u8]) -> Option<String> {
        dict.get::<PdfString<'_>>(key).map(|s| String::from_utf8_lossy(s.as_bytes()).into_owned())
    }

    /// The content stream of `mark`'s appearance.
    fn appearance_of(mark: &HayroDict<'_>) -> String {
        let ap = mark.get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        String::from_utf8(ap.decoded().unwrap().to_vec()).unwrap()
    }

    /// The first line width (`w`) `content` sets.
    fn line_width(content: &str) -> f64 {
        content.split(" w").next().unwrap().rsplit(char::is_whitespace).next().unwrap().parse().unwrap()
    }

    fn near(got: f64, want: f64) -> bool {
        (got - want).abs() < 0.6
    }

    #[test]
    fn a_highlight_across_a_line_break_is_one_annotation_with_a_quad_per_line() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let before = annots(&doc, 2).len();
        let words = "runs over the end of this line and on to the next one";
        let out = apply_edits(&base, &[highlight(&doc, Some("Zoë"), &[(2, words)])]).unwrap();
        let doc = Document::open(out).unwrap();
        let annots = annots(&doc, 2);
        assert_eq!(annots.len(), before + 1, "appended");
        let mark = annots.last().unwrap();
        let name = |k: &[u8]| mark.get::<Name<'_>>(k).map(|n| n.as_ref().to_vec());
        assert_eq!(name(b"Type").as_deref(), Some(&b"Annot"[..]));
        assert_eq!(name(b"Subtype").as_deref(), Some(&b"Highlight"[..]));
        assert_eq!(numbers(mark, b"C"), [1.0, 0.902, 0.0]);
        assert_eq!(crate::text_string::text_entry(mark, b"T").as_deref(), Some("Zoë"));
        assert_eq!(string(mark, b"M").as_deref(), Some("D:20261116140300+01'00'"));
        assert_eq!(string(mark, b"CreationDate").as_deref(), Some("D:20261116140300+01'00'"));
        assert!(string(mark, b"NM").is_some_and(|n| n.starts_with("pagurus-")), "a name of its own");
        assert_eq!(mark.get::<i64>(b"F"), Some(4), "printed");
        assert_eq!(mark.get_ref(b"P").map(|r| r.obj_number), doc.pdf.pages()[2].raw().obj_id().map(|i| i.obj_number));
        // Two quads, top-left, top-right, bottom-left, bottom-right: the first line's from "runs" to
        // its end at baseline 680, the second's from the line's start at 666. An em box of 11 points
        // reaches 8.8 above the baseline and 2.2 below.
        let q = numbers(mark, b"QuadPoints");
        assert_eq!(q.len(), 16, "{q:?}");
        let (line1, line2) = (&q[..8], &q[8..]);
        for (line, base) in [(line1, 680.0), (line2, 666.0)] {
            let [tlx, tly, trx, try_, blx, bly, brx, bry] = line.try_into().unwrap();
            assert!(near(tly, base + 8.8) && near(try_, base + 8.8), "top {line:?}");
            assert!(near(bly, base - 2.2) && near(bry, base - 2.2), "bottom {line:?}");
            assert!(near(tlx, blx) && near(trx, brx) && trx > tlx + 50.0, "left then right {line:?}");
        }
        assert!(line1[0] > 150.0, "line 1 starts at \"runs\": {line1:?}");
        assert!(near(line2[0], 72.0), "line 2 at the margin: {line2:?}");
        // The rect holds the quads, and the appearance fills them over the rect.
        let rect = numbers(mark, b"Rect");
        assert!(near(rect[0], 72.0) && near(rect[1], 663.8) && near(rect[3], 688.8), "{rect:?}");
        let ap = mark.get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        assert_eq!(numbers(ap.dict(), b"BBox"), rect);
        let content = String::from_utf8(ap.decoded().unwrap().to_vec()).unwrap();
        assert!(content.starts_with("/GS0 gs 1 0.902 0 rg\n") && content.ends_with("f\n"), "{content}");
        assert_eq!(content.matches(" h\n").count(), 2, "a path per quad: {content}");
        let gs = ap.dict().get::<HayroDict<'_>>(b"Resources").unwrap();
        let gs = gs.get::<HayroDict<'_>>(b"ExtGState").unwrap().get::<HayroDict<'_>>(b"GS0").unwrap();
        assert_eq!(gs.get::<Name<'_>>(b"BM").map(|n| n.as_ref().to_vec()).as_deref(), Some(&b"Multiply"[..]));
    }

    #[test]
    fn each_kind_is_written_with_its_subtype_and_an_appearance_of_its_own() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let text = doc.text(2);
        let quads = text.mark_quads(find(&text, "The second paragraph"));
        let mark = |kind| {
            Edit::AddTextMark(TextMark {
                kind,
                color: Color { r: 0, g: 0, b: 255 },
                author: None,
                time: LocalTime { time: UNIX_EPOCH + Duration::from_secs(AT), utc_offset_minutes: 0 },
                pages: vec![(2, quads.clone())],
            })
        };
        let edits: Vec<Edit> = TextMarkKind::ALL.into_iter().map(mark).collect();
        let doc = Document::open(apply_edits(&base, &edits).unwrap()).unwrap();
        let annots = annots(&doc, 2);
        let written = &annots[annots.len() - 4..];
        let mut contents = Vec::new();
        for (mark, subtype) in written.iter().zip(["Highlight", "Underline", "Squiggly", "StrikeOut"]) {
            let name = mark.get::<Name<'_>>(b"Subtype").map(|n| String::from_utf8_lossy(n.as_ref()).into_owned());
            assert_eq!(name.as_deref(), Some(subtype));
            assert_eq!(numbers(mark, b"C"), [0.0, 0.0, 1.0], "{subtype}");
            contents.push(appearance_of(mark));
        }
        assert!(contents[0].contains(" rg") && contents[0].ends_with("f\n"), "a fill: {}", contents[0]);
        for (kind, content) in contents.iter().enumerate().skip(1) {
            assert!(content.starts_with("0 0 1 RG") && content.ends_with("S\n"), "a stroke: {content}");
            assert!(!content.contains("gs"), "drawn as it is, not multiplied: {content}");
            // As thick as the line is tall allows: 11 points tall, so under a point.
            let width = line_width(content);
            assert!((0.4..1.0).contains(&width), "kind {kind}: {width}");
        }
        assert!(contents[2].matches(" l ").count() > 10, "a zigzag of many segments: {}", contents[2]);
    }

    /// The one mark of `kind` over `quads` (corners as Acrobat writes them) on page 3 of the
    /// comments fixture, written and read back.
    fn written(kind: TextMarkKind, quads: Vec<[Point; 4]>) -> (Vec<f64>, String) {
        let base = fixture(COMMENTS);
        let edit = Edit::AddTextMark(TextMark {
            kind,
            color: YELLOW,
            author: None,
            time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
            pages: vec![(2, quads)],
        });
        let doc = Document::open(apply_edits(&base, &[edit]).unwrap()).unwrap();
        let mark = annots(&doc, 2).pop().unwrap();
        (numbers(&mark, b"Rect"), appearance_of(&mark))
    }

    /// Every point a content stream moves or draws to.
    fn path_points(content: &str) -> Vec<Point> {
        let words: Vec<&str> = content.split_whitespace().collect();
        (2..words.len())
            .filter(|&i| words[i] == "m" || words[i] == "l")
            .map(|i| Point::new(words[i - 2].parse().unwrap(), words[i - 1].parse().unwrap()))
            .collect()
    }

    #[test]
    fn a_line_through_a_quad_whose_end_is_shorter_stays_inside_it() {
        // A 16 point word and a superscript after it: the line's quad is taller at its start.
        let quad =
            [Point::new(100.0, 692.8), Point::new(200.0, 692.1), Point::new(100.0, 676.8), Point::new(200.0, 685.1)];
        for kind in [TextMarkKind::StrikeOut, TextMarkKind::Underline, TextMarkKind::Squiggly] {
            let (_, content) = written(kind, vec![quad]);
            let end = *path_points(&content).last().unwrap();
            assert!(end.y < 692.1 && end.y > 685.1, "{kind:?} ends inside the quad's end edge: {end:?}");
        }
    }

    #[test]
    fn a_line_marks_rect_holds_its_stroke() {
        let quad =
            [Point::new(100.0, 711.0), Point::new(300.0, 711.0), Point::new(100.0, 700.0), Point::new(300.0, 700.0)];
        for kind in [TextMarkKind::Underline, TextMarkKind::Squiggly, TextMarkKind::StrikeOut] {
            let (rect, content) = written(kind, vec![quad]);
            let half = line_width(&content) / 2.0;
            for p in path_points(&content) {
                assert!(rect[0] <= p.x - half && p.x + half <= rect[2], "{kind:?}: {p:?} in {rect:?}");
                assert!(rect[1] <= p.y - half && p.y + half <= rect[3], "{kind:?}: {p:?} in {rect:?}");
            }
        }
    }

    #[test]
    fn a_flat_or_broken_quad_draws_nothing_and_takes_no_room() {
        let flat = [
            Point::new(100.0, 700.001),
            Point::new(600.0, 700.001),
            Point::new(100.0, 700.0),
            Point::new(600.0, 700.0),
        ];
        let base = fixture(COMMENTS);
        let edit = Edit::AddTextMark(TextMark {
            kind: TextMarkKind::Squiggly,
            color: YELLOW,
            author: None,
            time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
            pages: vec![(2, vec![flat])],
        });
        let doc = Document::open(apply_edits(&base, &[edit]).unwrap()).unwrap();
        assert!(annots(&doc, 2).is_empty(), "a flat quad alone makes no mark");
        let nan =
            [Point::new(f64::NAN, 711.0), Point::new(300.0, 711.0), Point::new(100.0, 700.0), Point::new(300.0, 700.0)];
        let ok =
            [Point::new(100.0, 611.0), Point::new(300.0, 611.0), Point::new(100.0, 600.0), Point::new(300.0, 600.0)];
        let (rect, content) = written(TextMarkKind::Underline, vec![nan, ok]);
        assert!(!content.contains("NaN") && rect.iter().all(|v| v.is_finite()), "{rect:?} {content}");
        assert!(rect[3] < 620.0, "only the good quad: {rect:?}");
    }

    #[test]
    fn a_thicker_line_marks_taller_words() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        // Page 1's title is 20 points tall, its body 11.
        let width = |needle: &str| {
            let text = doc.text(0);
            let edit = Edit::AddTextMark(TextMark {
                kind: TextMarkKind::Underline,
                color: YELLOW,
                author: None,
                time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
                pages: vec![(0, text.mark_quads(find(&text, needle)))],
            });
            let doc = Document::open(apply_edits(&base, &[edit]).unwrap()).unwrap();
            line_width(&appearance_of(&annots(&doc, 0).pop().unwrap()))
        };
        let (title, body) = (width("Comments"), width("A note with a reply"));
        assert!((title / body - 20.0 / 11.0).abs() < 0.05, "{title} for 20 points, {body} for 11");
    }

    #[test]
    fn a_highlight_on_a_turned_page_has_its_quads_in_the_pages_own_space() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let words = "Plain words on the turned page, to mark.";
        let out = apply_edits(&base, &[highlight(&doc, None, &[(1, words)])]).unwrap();
        let doc = Document::open(out).unwrap();
        let mark = annots(&doc, 1).pop().unwrap();
        assert!(mark.get::<Object<'_>>(b"T").is_none(), "no author, no /T");
        // Drawn up the page's own space from (152, 72) (the line shows at x 72, 460 points up the
        // 612 point tall turned page), its top 8.8 points left of the baseline.
        let q = numbers(&mark, b"QuadPoints");
        let [tlx, tly, trx, try_, blx, bly, _, bry]: [f64; 8] = q.try_into().unwrap();
        assert!(near(tlx, 143.2) && near(tly, 72.0), "top-left {tlx} {tly}");
        assert!(near(trx, 143.2) && try_ > 200.0, "top-right {trx} {try_}");
        assert!(near(blx, 154.2) && near(bly, 72.0) && near(bry, try_), "bottom {blx} {bly} {bry}");
    }

    #[test]
    fn marks_made_at_the_same_moment_have_names_of_their_own() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let (a, b) = (highlight(&doc, None, &[(2, "Page 3")]), highlight(&doc, None, &[(2, "longer")]));
        let doc = Document::open(apply_edits(&base, &[a, b]).unwrap()).unwrap();
        let names: Vec<Option<String>> = annots(&doc, 2).iter().rev().take(2).map(|m| string(m, b"NM")).collect();
        assert!(names.iter().all(Option::is_some));
        assert_ne!(names[0], names[1]);
    }

    #[test]
    fn a_selection_across_pages_is_one_edit_with_a_mark_on_each_page_in_one_update() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let counts = |doc: &Document| [1, 2].map(|p| annots(doc, p).len());
        let before = counts(&doc);
        let edit = highlight(&doc, None, &[(1, "turned page"), (2, "Page 3 is here")]);
        assert_eq!(edit.changed_pages(), [1, 2]);
        let out = apply_edits(&base, &[edit]).unwrap();
        assert_eq!(out[base.len()..].windows(9).filter(|w| w == b"startxref").count(), 1, "one update");
        let doc = Document::open(out).unwrap();
        assert_eq!(counts(&doc), before.map(|n| n + 1));
        let names: Vec<Option<String>> = [1, 2].map(|p| string(annots(&doc, p).last().unwrap(), b"NM")).into();
        assert_ne!(names[0], names[1], "each its own name");
    }

    #[test]
    fn a_mark_follows_its_page_and_goes_with_it() {
        let base = fixture(COMMENTS);
        let doc = Document::open(base.clone()).unwrap();
        let mark = highlight(&doc, None, &[(2, "Page 3 is here")]);
        let count = |out: &Bytes, page| annots(&Document::open(out.clone()).unwrap(), page).len();
        let before = annots(&doc, 2).len();
        // Moved to the front by a reorder after it: on page 1 now.
        let out =
            apply_edits(&base, &[mark.clone(), Edit::ReorderPages { new_order: vec![2, 0, 1, 3, 4, 5] }]).unwrap();
        assert_eq!(count(&out, 0), before + 1);
        // Turned after it: still there.
        let out = apply_edits(&base, &[mark.clone(), Edit::RotatePages { pages: vec![2], delta_deg: 90 }]).unwrap();
        assert_eq!(count(&out, 2), before + 1);
        // Deleted after it: gone with its page, and nothing else changed.
        let out = apply_edits(&base, &[mark, Edit::DeletePages { pages: vec![2] }]).unwrap();
        assert!(!String::from_utf8_lossy(&out[base.len()..]).contains("/Highlight"), "never written");
    }

    #[test]
    fn a_mark_on_an_inserted_page_is_appended_to_its_copy() {
        let base = fixture(COMMENTS);
        let source = fixture("viewer-test-merge-source.pdf");
        assert!(source_page_count(&source).unwrap() >= 1);
        let insert = Edit::InsertPages { at: 0, sources: vec![source.clone()] };
        let inserted = Document::open(apply_edits(&base, std::slice::from_ref(&insert)).unwrap()).unwrap();
        let before = annots(&inserted, 0).len();
        let first_word = inserted.text(0).text().split_whitespace().next().unwrap().to_string();
        let mark = highlight(&inserted, None, &[(0, &first_word)]);
        let out = apply_edits(&base, &[insert, mark]).unwrap();
        let doc = Document::open(out).unwrap();
        let annots = annots(&doc, 0);
        assert_eq!(annots.len(), before + 1);
        let last = annots.last().unwrap();
        assert_eq!(last.get::<Name<'_>>(b"Subtype").map(|n| n.as_ref().to_vec()).as_deref(), Some(&b"Highlight"[..]));
        assert_eq!(last.get_ref(b"P").map(|r| r.obj_number), doc.pdf.pages()[0].raw().obj_id().map(|i| i.obj_number));
    }

    #[test]
    fn a_mark_without_quads_changes_nothing() {
        let base = fixture(COMMENTS);
        let edit = Edit::AddTextMark(TextMark {
            kind: TextMarkKind::Highlight,
            color: YELLOW,
            author: None,
            time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
            pages: vec![(2, Vec::new())],
        });
        assert!(edit.changed_pages().is_empty());
        assert!(Arc::ptr_eq(&apply_edits(&base, &[edit]).unwrap(), &base));
    }

    #[test]
    fn text_marks_follow_the_comments_restriction() {
        use crate::EditRestrictions;
        let doc = Document::open(fixture(COMMENTS)).unwrap();
        let edit = highlight(&doc, None, &[(2, "Page 3")]);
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
}
