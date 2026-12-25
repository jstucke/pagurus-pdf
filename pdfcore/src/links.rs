//! Links (see the glossary): the areas of a page that lead somewhere when clicked, read from its
//! `/Link` annotations, and the destinations they lead to.
//!
//! Positions are page points with the origin at the top-left, y down, after the page's rotation
//! and crop box, as in the text layer.

use std::collections::{HashMap, HashSet};

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::xref::XRef;
use hayro::kurbo::{Affine, Point, Rect};

use crate::objects::{dicts, resolve};
use crate::text_string::text_string;

/// A place in the document: page `page` (0-based) and, where the document gives them, the left
/// edge and the top of the place on it, in the page's own points (y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Destination {
    pub page: usize,
    pub left: Option<f64>,
    pub top: Option<f64>,
}

/// What a link does when clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Jump to a place in the document (a GoTo action or a `/Dest`).
    Jump(Destination),
    /// Open a web address outside the viewer (a URI action).
    Open(WebAddress),
}

/// A web address a link opens: an http, https or mailto address, as the document gives it.
/// Nothing else (`javascript:`, `file:`, ...) is one, so a document can't use a link to run
/// something on the reader's computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebAddress(String);

impl WebAddress {
    /// `address`, less the spaces and line breaks around it, if it's one: its scheme is http,
    /// https or mailto (in any case), and it has no control characters, which could hide part
    /// of it.
    pub fn new(address: &str) -> Option<WebAddress> {
        let address = address.trim();
        let (scheme, _) = address.split_once(':')?;
        let known = ["http", "https", "mailto"].iter().any(|s| scheme.eq_ignore_ascii_case(s));
        (known && !address.chars().any(char::is_control)).then(|| WebAddress(address.to_string()))
    }

    /// The address, as the document gives it (less the spaces around it).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Is it an email address (mailto), rather than a web page?
    pub fn is_email(&self) -> bool {
        self.0.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("mailto"))
    }
}

/// A link on a page: the area that takes the click, and what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The area, in page points: one quad per line its words take (the annotation's
    /// `/QuadPoints`), or its `/Rect` as the only one.
    pub quads: Vec<Quad>,
    pub action: Action,
    /// Its place in the page's annotation order: its index in the page's `/Annots`, every
    /// annotation counted from 0. Where a link and a comment overlap, the later one is drawn on
    /// top.
    pub order: usize,
}

impl Link {
    /// Is page point `p` on the link?
    pub fn contains(&self, p: Point) -> bool {
        self.quads.iter().any(|q| q.contains(p))
    }
}

/// A four-cornered part of a link's or a comment's area, in page points: a rectangle around words, unless the
/// text runs at an angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// The corners, in order around the quad.
    corners: [Point; 4],
}

impl Quad {
    /// A quad with these corners, in whatever order: PDF writers don't agree on one.
    fn new(mut corners: [Point; 4]) -> Quad {
        let c = corners.iter().fold(Point::ZERO, |c, p| c + p.to_vec2() / 4.0);
        corners.sort_by(|p, q| (*p - c).atan2().total_cmp(&(*q - c).atan2()));
        Quad { corners }
    }

    /// The quad of rectangle `r`.
    pub(crate) fn from_rect(r: Rect) -> Quad {
        Quad::new([Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)])
    }

    /// The quad taken through `t`.
    pub(crate) fn transformed(self, t: Affine) -> Quad {
        Quad::new(self.corners.map(|p| t * p))
    }

    /// The smallest rectangle around it.
    pub fn bounds(&self) -> Rect {
        let [a, rest @ ..] = self.corners;
        rest.iter().fold(Rect::from_points(a, a), |r, p| r.union_pt(*p))
    }

    /// Is `p` inside (even-odd rule)?
    pub fn contains(&self, p: Point) -> bool {
        encloses(self.sides(), p)
    }

    /// Does it cover any area at all (the shoelace formula)?
    fn has_area(&self) -> bool {
        self.sides().map(|(a, b)| a.to_vec2().cross(b.to_vec2())).sum::<f64>() != 0.0
    }

    /// Its sides, each from a corner to the next.
    fn sides(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        (0..4).map(|i| (self.corners[i], self.corners[(i + 1) % 4]))
    }
}

/// Is `p` inside the closed line that `segments` make, each from a point to the next (even-odd
/// rule)?
pub(crate) fn encloses(segments: impl Iterator<Item = (Point, Point)>, p: Point) -> bool {
    let crosses =
        |(a, b): &(Point, Point)| (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
    segments.filter(crosses).count() % 2 == 1
}

/// What destinations resolve against: the pages, each page's index by its object id (explicit
/// destinations name their page by reference), and the catalog, with the named destinations.
pub(crate) struct Resolver<'a> {
    pub(crate) pages: &'a [Page<'a>],
    pub(crate) index_of: &'a HashMap<ObjectIdentifier, usize>,
    /// The document's cross-reference table, which named destinations are resolved through.
    pub(crate) xref: &'a XRef,
    pub(crate) catalog: Option<Dict<'a>>,
}

/// How deep a name tree may go: real ones have two or three levels.
pub(crate) const MAX_TREE_DEPTH: usize = 32;

impl<'a> Resolver<'a> {
    /// Page `page`'s links that lead somewhere, in the order the page lists them.
    pub(crate) fn links(&self, page: usize) -> Vec<Link> {
        let page = &self.pages[page];
        let to_page = page_transform(page);
        annotations(page, self.xref)
            .filter(|(_, a)| a.get::<Name<'_>>(b"Subtype").is_some_and(|s| s.as_ref() == b"Link"))
            .filter_map(|(order, a)| {
                let action = self.action(&a)?;
                Some(Link { quads: quad_area(&a, to_page)?, action, order })
            })
            .collect()
    }

    /// What link annotation or outline item `annot` does: its `/Dest`, or its `/A` GoTo or URI
    /// action. None if it leads nowhere the viewer follows.
    pub(crate) fn action(&self, annot: &Dict<'a>) -> Option<Action> {
        let dest = match annot.get::<Object<'a>>(b"Dest") {
            Some(dest) => dest,
            None => {
                let a = annot.get::<Dict<'a>>(b"A")?;
                match a.get::<Name<'_>>(b"S")?.as_ref() {
                    b"GoTo" => a.get::<Object<'a>>(b"D")?,
                    b"URI" => {
                        let uri = a.get::<PdfString<'_>>(b"URI")?;
                        return WebAddress::new(&text_string(uri.as_bytes())).map(Action::Open);
                    }
                    _ => return None,
                }
            }
        };
        self.destination(dest).map(Action::Jump)
    }

    /// A destination: explicit (an array), or named (a name or a string).
    fn destination(&self, dest: Object<'a>) -> Option<Destination> {
        let explicit = match dest {
            Object::Array(arr) => arr,
            Object::Name(name) => self.named(name.as_ref())?,
            Object::String(name) => self.named(name.as_bytes())?,
            _ => return None,
        };
        self.explicit(&explicit)
    }

    /// The explicit destination named `name`, from the catalog's `/Names /Dests` name tree or
    /// its old-style `/Dests` dictionary (whichever has it; names given as names and as strings
    /// look in both). Its value is the array, or a dictionary with the array as `/D`.
    fn named(&self, name: &[u8]) -> Option<Array<'a>> {
        named_destination(self.xref, name)
    }

    /// An explicit destination: `[page /Form numbers...]`, the page by reference. Every form is
    /// reduced to a left and a top (zooms are ignored), then taken into its page's own points.
    fn explicit(&self, arr: &Array<'_>) -> Option<Destination> {
        let mut items = arr.raw_iter();
        let MaybeRef::Ref(page) = items.next()? else { return None };
        let page = *self.index_of.get(&page.into())?;
        let MaybeRef::NotRef(Object::Name(form)) = items.next()? else { return None };
        // The numbers after the form; `null` (or anything else) is None.
        let nums: Vec<Option<f64>> = items
            .map(|item| match item {
                MaybeRef::NotRef(Object::Number(n)) => Some(n.as_f64()),
                _ => None,
            })
            .collect();
        let num = |i: usize| nums.get(i).copied().flatten();
        // Left and top in PDF user space (y up).
        let (left, top) = match form.as_ref() {
            b"XYZ" => (num(0), num(1)),
            b"Fit" | b"FitB" => (None, None),
            b"FitH" | b"FitBH" => (None, num(0)),
            b"FitV" | b"FitBV" => (num(0), None),
            // left bottom right top, whichever way round the corners come.
            b"FitR" => (min(num(0), num(2)), max(num(1), num(3))),
            _ => return None,
        };
        // Through the page's transform. Pages turn by quarter turns only, so each of the page's
        // axes comes from one of the PDF's: on a page turned sideways, the PDF's x gives the top.
        let t = page_transform(&self.pages[page]);
        let p = t * Point::new(left.unwrap_or(0.0), top.unwrap_or(0.0));
        let [a, b, ..] = t.as_coeffs();
        let sideways = b.abs() > a.abs();
        let (left, top) =
            if sideways { (top.map(|_| p.x), left.map(|_| p.y)) } else { (left.map(|_| p.x), top.map(|_| p.y)) };
        Some(Destination { page, left, top })
    }
}

/// The explicit destination named `name` in the document whose cross-reference table is `xref`
/// (see [`Resolver::named`]).
pub(crate) fn named_destination<'a>(xref: &'a XRef, name: &[u8]) -> Option<Array<'a>> {
    let catalog = xref.get::<Dict<'a>>(xref.root_id())?;
    let in_tree = || {
        let names = catalog.get::<Dict<'a>>(b"Names")?;
        let id = names.get_ref(b"Dests").map(|r| ObjectIdentifier::new(r.obj_number, r.gen_number));
        tree_lookup(&names.get::<Dict<'a>>(b"Dests")?, id, name, xref, 0, &mut HashSet::new())
    };
    let value = in_tree().or_else(|| catalog.get::<Dict<'a>>(b"Dests")?.get::<Object<'a>>(name))?;
    match value {
        Object::Array(arr) => Some(arr),
        Object::Dict(d) => d.get::<Array<'a>>(b"D"),
        _ => None,
    }
}

/// Page `page`'s annotations in the page's annotation order (its `/Annots`, in which each is
/// drawn over the ones before it), each with its place in that order, counting from 0, its
/// references resolved through `xref`. An entry that isn't an annotation (a `null`, a reference
/// to no object) keeps its place, so the ones after it still count.
pub(crate) fn annotations<'a>(page: &Page<'a>, xref: &'a XRef) -> impl Iterator<Item = (usize, Dict<'a>)> {
    let annots = page.raw().get::<Array<'a>>(b"Annots").into_iter().flat_map(|annots| annots.raw_iter().enumerate());
    annots.filter_map(move |(order, a)| match resolve(a, xref)? {
        Object::Dict(a) => Some((order, a)),
        _ => None,
    })
}

/// Annotation `annot`'s `/Rect` in page points (`to_page` takes its page's user space there),
/// as a quad. None without one.
pub(crate) fn rect_area(annot: &Dict<'_>, to_page: Affine) -> Option<Vec<Quad>> {
    Some(vec![Quad::from_rect(annot_rect(annot)?).transformed(to_page)])
}

/// Annotation `annot`'s area in page points: its `/QuadPoints` (one quad per line its words
/// take), or its `/Rect` if they're missing or don't fit it. None without a `/Rect`.
pub(crate) fn quad_area(annot: &Dict<'_>, to_page: Affine) -> Option<Vec<Quad>> {
    let rect = annot_rect(annot)?;
    let quads = quads(annot, rect).unwrap_or_else(|| vec![Quad::from_rect(rect)]);
    Some(quads.into_iter().map(|q| q.transformed(to_page)).collect())
}

/// Annotation `annot`'s `/Rect`, in the PDF's user space, whichever way round its corners come.
/// None if a number in it is too large to be one.
pub(crate) fn annot_rect(annot: &Dict<'_>) -> Option<Rect> {
    let r = annot.get::<hayro::hayro_syntax::object::Rect>(b"Rect")?;
    Some(Rect::new(r.x0, r.y0, r.x1, r.y1).abs()).filter(Rect::is_finite)
}

/// Annotation `annot`'s `/QuadPoints`, in the PDF's user space: eight numbers per quad,
/// every corner inside its `/Rect` (`rect`, give or take a point of rounding) and every quad with
/// an area. None if it has none, or they aren't all so.
fn quads(annot: &Dict<'_>, rect: Rect) -> Option<Vec<Quad>> {
    let arr = annot.get::<Array<'_>>(b"QuadPoints")?;
    // `iter` stops at the first item that isn't a number: count them all as well.
    let nums = arr.iter::<f64>().collect::<Vec<_>>();
    if nums.is_empty() || nums.len() != arr.raw_iter().count() || nums.len() % 8 != 0 {
        return None;
    }
    let slack = rect.inflate(1.0, 1.0);
    let quads: Vec<Quad> =
        nums.as_chunks::<8>().0.iter().map(|q| Quad::new([0, 2, 4, 6].map(|i| Point::new(q[i], q[i + 1])))).collect();
    quads.iter().all(|q| q.has_area() && q.corners.iter().all(|p| slack.contains(*p))).then_some(quads)
}

/// The value for `key` in the name tree under `node` (object `id`, if it's an object of its
/// own): a leaf's `/Names` pairs, or the `/Kids` whose `/Limits` take in `key`, references
/// resolved through `xref` and entries that lead nowhere skipped (see `objects`). `seen` holds
/// the nodes already looked in, so a tree that loops ends.
fn tree_lookup<'a>(
    node: &Dict<'a>,
    id: Option<ObjectIdentifier>,
    key: &[u8],
    xref: &'a XRef,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
) -> Option<Object<'a>> {
    if depth > MAX_TREE_DEPTH || id.is_some_and(|id| !seen.insert(id)) {
        return None;
    }
    if let Some(names) = node.get::<Array<'a>>(b"Names") {
        let mut pairs = names.raw_iter();
        while let (Some(k), Some(v)) = (pairs.next(), pairs.next()) {
            if matches!(k, MaybeRef::NotRef(Object::String(ref k)) if k.as_bytes() == key) {
                return resolve(v, xref);
            }
        }
        return None;
    }
    dicts(node.get::<Array<'a>>(b"Kids")?, xref).find_map(|(id, kid)| {
        if let Some(limits) = kid.get::<Array<'a>>(b"Limits") {
            let mut ends = limits.iter::<PdfString<'a>>();
            if let (Some(first), Some(last)) = (ends.next(), ends.next())
                && (key < first.as_bytes() || key > last.as_bytes())
            {
                return None;
            }
        }
        tree_lookup(&kid, id, key, xref, depth + 1, seen)
    })
}

/// From the PDF's user space of `page` to its page points (y down, rotation and crop box applied).
pub(crate) fn page_transform(page: &Page<'_>) -> Affine {
    page.initial_transform(true).to_kurbo()
}

fn min(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => a.or(b),
    }
}

fn max(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        _ => a.or(b),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Document;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf");

    fn fixture() -> Document {
        Document::open(std::sync::Arc::new(std::fs::read(FIXTURE).unwrap())).unwrap()
    }

    #[test]
    fn the_fixtures_link_across_two_lines_takes_only_its_words() {
        let doc = fixture();
        let link = &doc.links(0)[4];
        assert_eq!(bounds(link), [Rect::new(170.0, 422.0, 262.0, 435.0), Rect::new(70.0, 440.0, 112.0, 453.0)]);
        assert_eq!(words_on(link, &doc.text(0)), "alinkthatrunsovertwolines");
    }

    /// The glyphs of `text` whose middles are on `link`, run together.
    fn words_on(link: &Link, text: &crate::TextPage) -> String {
        text.glyphs.iter().filter(|g| link.contains(g.bbox().center())).map(|g| g.text.as_str()).collect()
    }

    /// The bounds of each of `link`'s quads.
    fn bounds(link: &Link) -> Vec<Rect> {
        link.quads.iter().map(Quad::bounds).collect()
    }

    #[test]
    fn the_fixtures_links_lead_to_their_pages_and_places_in_page_points() {
        let links = fixture().links(0);
        let goto = |l: &Link| match &l.action {
            Action::Jump(d) => *d,
            other => panic!("not a jump: {other:?}"),
        };
        // Seven: the GoToR, the Launch, the missing name and the script make none.
        assert_eq!(links.len(), 7, "{links:?}");
        // Page 1 is 792 points tall: /Rect [70 416 190 431] spans y 361..376 from the top.
        assert_eq!(bounds(&links[0]), [Rect::new(70.0, 361.0, 190.0, 376.0)]);
        assert_eq!(goto(&links[0]), Destination { page: 1, left: None, top: None }, "/Fit: the page");
        // Page 3 is a portrait page turned by /Rotate 90: /XYZ 92 72 is 72 points from its
        // left and 92 from its top as it shows.
        assert_eq!(
            goto(&links[1]),
            Destination { page: 2, left: Some(72.0), top: Some(92.0) },
            "/XYZ through a GoTo action"
        );
        // Page 2's crop box starts 50 points up: /FitH 750 is 92 points from its top.
        assert_eq!(goto(&links[2]), Destination { page: 1, left: None, top: Some(92.0) }, "/FitH");
        // Named destinations from the name tree: page 3's title, and page 2.
        assert_eq!(goto(&links[3]), Destination { page: 2, left: Some(72.0), top: Some(56.0) }, "(conclusions)");
        assert_eq!(goto(&links[4]), Destination { page: 1, left: None, top: None }, "(second)");
        assert_eq!(
            address(&links[5]),
            "https://example.com/pagurus-pdf/viewer-test/links?from=fixture&page=1#web-links"
        );
        assert_eq!(address(&links[6]), "mailto:someone@example.com");
        assert!(fixture().links(1).is_empty());
    }

    #[test]
    fn a_link_on_a_page_turned_sideways_covers_its_words_as_they_show() {
        let doc = fixture();
        let links = doc.links(2);
        assert_eq!(links.len(), 1, "{links:?}");
        // /Rect [31 70 46 190] on the portrait page: across the top of the page as it shows.
        assert_eq!(bounds(&links[0]), [Rect::new(70.0, 31.0, 190.0, 46.0)]);
        assert_eq!(links[0].action, Action::Jump(Destination { page: 0, left: None, top: None }));
        // And over the words drawn for it.
        assert_eq!(words_on(&links[0], &doc.text(2)), "Backtothefirstpage.");
    }

    /// A two-page PDF, both pages 612 x 792 points and turned by `rotate` degrees.
    /// `catalog` adds entries to the catalog, and `objects` are objects 7, 8, ... Page 1 has one
    /// annotation per entry of `links`, in their order: a link (unless the entry gives its own
    /// `/Subtype`) with `/Rect [72 700 200 715]` (unless it gives its own), plus that entry's
    /// text; an entry `null` is a `null` in `/Annots` instead, and `missing` a reference to no
    /// object. In all three, `{p2}` stands for
    /// the second page's reference.
    pub(crate) fn pdf_with(catalog: &str, objects: &[&str], links: &[impl AsRef<str>], rotate: u32) -> Document {
        Document::open(pdf_bytes_with(catalog, objects, links, rotate)).expect("a valid PDF")
    }

    /// The bytes of the PDF [`pdf_with`] opens.
    pub(crate) fn pdf_bytes_with(
        catalog: &str,
        objects: &[&str],
        links: &[impl AsRef<str>],
        rotate: u32,
    ) -> crate::Bytes {
        let first = 7 + objects.len();
        let annots: Vec<String> = links
            .iter()
            .enumerate()
            .map(|(k, l)| match l.as_ref() {
                "null" => "null".into(),
                "missing" => "999 0 R".into(),
                _ => format!("{} 0 R", first + k),
            })
            .collect();
        let mut all = vec![
            format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
            "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".into(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {rotate} /Contents 4 0 R /Annots [{}] >>",
                annots.join(" ")
            ),
            "<< /Length 0 >>\nstream\nendstream".into(),
            "<< /Length 0 >>\nstream\nendstream".into(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {rotate} /Contents 5 0 R >>"),
        ];
        all.extend(objects.iter().map(|o| o.to_string()));
        for l in links.iter().map(AsRef::as_ref) {
            let subtype = if l.contains("/Subtype") { "" } else { "/Subtype /Link " };
            let rect = if l.contains("/Rect") { "" } else { "/Rect [72 700 200 715] " };
            all.push(format!("<< /Type /Annot {subtype}{rect}{l} >>"));
        }
        let mut pdf = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in all.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, body.replace("{p2}", "6 0 R")));
        }
        let xref = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", all.len() + 1));
        for off in offsets {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", all.len() + 1));
        std::sync::Arc::new(pdf.into_bytes())
    }

    /// [`pdf_with`] page 1 linking to each of `dests` (`/Dest` values).
    fn pdf_with_links(dests: &[&str], rotate: u32) -> Document {
        let links: Vec<String> = dests.iter().map(|d| format!("/Dest {d}")).collect();
        pdf_with("", &[], &links, rotate)
    }

    /// Where each of page 1's links leads on page 2, as (left, top).
    fn jumps(doc: &Document) -> Vec<(Option<f64>, Option<f64>)> {
        doc.links(0)
            .iter()
            .map(|l| match &l.action {
                Action::Jump(d) => {
                    assert_eq!(d.page, 1);
                    (d.left, d.top)
                }
                other => panic!("not a jump: {other:?}"),
            })
            .collect()
    }

    /// Where each destination in `dests` leads on the second page, turned by `rotate` degrees,
    /// as (left, top); each must make a link.
    fn lands(dests: &[&str], rotate: u32) -> Vec<(Option<f64>, Option<f64>)> {
        let got = jumps(&pdf_with_links(dests, rotate));
        assert_eq!(got.len(), dests.len(), "every destination makes a link: {got:?}");
        got
    }

    #[test]
    fn every_destination_form_becomes_a_left_and_a_top() {
        let forms = [
            ("[{p2} /XYZ 72 700 1.5]", (Some(72.0), Some(92.0))), // zoom ignored
            ("[{p2} /XYZ null 700 null]", (None, Some(92.0))),
            ("[{p2} /XYZ 72 null 0]", (Some(72.0), None)),
            ("[{p2} /Fit]", (None, None)),
            ("[{p2} /FitB]", (None, None)),
            ("[{p2} /FitH 700]", (None, Some(92.0))),
            ("[{p2} /FitBH 700]", (None, Some(92.0))),
            ("[{p2} /FitH null]", (None, None)),
            ("[{p2} /FitV 72]", (Some(72.0), None)),
            ("[{p2} /FitBV 72]", (Some(72.0), None)),
            // A rectangle as left bottom right top, and with its corners the other way round.
            ("[{p2} /FitR 72 600 300 700]", (Some(72.0), Some(92.0))),
            ("[{p2} /FitR 300 700 72 600]", (Some(72.0), Some(92.0))),
        ];
        let dests: Vec<&str> = forms.iter().map(|f| f.0).collect();
        for ((src, want), got) in forms.iter().zip(lands(&dests, 0)) {
            assert_eq!(got, *want, "{src}");
        }
    }

    #[test]
    fn on_a_page_turned_sideways_left_and_top_swap() {
        // /Rotate 90 turns the page clockwise: the PDF's left edge becomes the top, and its
        // bottom edge the left.
        let got = lands(&["[{p2} /XYZ 10 20 0]", "[{p2} /FitH 20]", "[{p2} /FitV 10]"], 90);
        assert_eq!(got[0], (Some(20.0), Some(10.0)));
        assert_eq!(got[1], (Some(20.0), None), "a height becomes a left");
        assert_eq!(got[2], (None, Some(10.0)), "a left becomes a top");
    }

    #[test]
    fn destinations_that_lead_nowhere_make_no_link() {
        let dead = ["[7 0 R /Fit]", "[1 /Fit]", "[{p2} /Zoom 2]", "[{p2}]", "[]"];
        // Not a page; a page number (only links into other files give one); an unknown form;
        // no form; nothing.
        assert!(pdf_with_links(&dead, 0).links(0).is_empty(), "{:?}", pdf_with_links(&dead, 0).links(0));
    }

    #[test]
    fn named_destinations_come_from_the_name_tree_and_the_old_dests_dictionary() {
        // The name tree: a root with two leaves, the second's values in a dictionary's /D.
        let tree = [
            "<< /Kids [8 0 R 9 0 R] >>",
            "<< /Limits [(alpha) (beta)] /Names [(alpha) [{p2} /XYZ 72 700 0] (beta) [{p2} /FitH 600]] >>",
            "<< /Limits [(gamma) (zeta)] /Names [(gamma) << /D [{p2} /FitV 30] >> (zeta) [{p2} /Fit]] >>",
        ];
        let catalog = "/Names << /Dests 7 0 R >> /Dests << /old [{p2} /FitH 500] >>";
        let links = [
            "/Dest (alpha)",
            "/A << /S /GoTo /D (beta) >>",
            "/Dest (gamma)",
            "/Dest (zeta)",
            // Names (as PDF 1.1 gives them) and strings both look in both places.
            "/Dest /old",
            "/Dest (old)",
            "/A << /S /GoTo /D /alpha >>",
        ];
        let got = jumps(&pdf_with(catalog, &tree, &links, 0));
        let want = [
            (Some(72.0), Some(92.0)),
            (None, Some(192.0)),
            (Some(30.0), None),
            (None, None),
            (None, Some(292.0)),
            (None, Some(292.0)),
            (Some(72.0), Some(92.0)),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn names_that_arent_there_make_no_link() {
        let tree = [
            "<< /Kids [8 0 R] >>",
            "<< /Limits [(a) (b)] /Names [(a) [{p2} /Fit] (b) [7 0 R /Fit]] >>",
            "<< /Kids [9 0 R] >>",
        ];
        // Missing; outside the leaf's limits; leading to something that isn't a page; no tree at all.
        let doc = pdf_with("/Names << /Dests 7 0 R >>", &tree, &["/Dest (missing)", "/Dest (c)", "/Dest (b)"], 0);
        assert!(doc.links(0).is_empty(), "{:?}", doc.links(0));
        assert!(pdf_with("", &[], &["/Dest (a)", "/Dest /a"], 0).links(0).is_empty());
        // A tree whose node is its own kid ends.
        let looping = pdf_with("/Names << /Dests 9 0 R >>", &tree, &["/Dest (a)"], 0);
        assert!(looping.links(0).is_empty());
    }

    #[test]
    fn named_destinations_in_direct_kids_and_after_entries_that_lead_nowhere_are_found() {
        let found =
            |tree: &[&str], name: &str| !jumps(&pdf_with("/Names << /Dests 7 0 R >>", tree, &[name], 0)).is_empty();
        let leaf = "<< /Limits [(c) (c)] /Names [(c) [{p2} /FitH 500]] >>";
        assert!(found(&["<< /Kids [<< /Names [(a) [{p2} /Fit]] >>] >>"], "/Dest (a)"), "a leaf inside the root");
        assert!(found(&["<< /Kids [99 0 R 8 0 R] >>", leaf], "/Dest (c)"), "after a kid leading nowhere");
        assert!(found(&["<< /Kids [5 8 0 R] >>", leaf], "/Dest (c)"), "after a kid that isn't a node");
        let pairs = "<< /Names [(b) 99 0 R (c) [{p2} /FitH 500]] >>";
        assert!(found(&[pairs], "/Dest (c)"), "after a value leading nowhere");
    }

    #[test]
    fn a_link_with_quads_takes_clicks_only_on_them() {
        // Two lines' worth: the end of one line (x 200..300, y 702..715) and the start of the
        // next (x 72..150, y 680..693), inside a /Rect around both lines. Page points are y down
        // from 792. Acrobat writes each quad's corners top-left, top-right, bottom-left,
        // bottom-right; the standard says counterclockwise. Both mean the same.
        let rect = "/Rect [72 680 300 715]";
        let z_order = "[200 715 300 715 200 702 300 702 72 693 150 693 72 680 150 680]";
        let counterclockwise = "[200 702 300 702 300 715 200 715 72 680 150 680 150 693 72 693]";
        let links = [
            format!("{rect} /QuadPoints {z_order} /Dest [{{p2}} /Fit]"),
            format!("{rect} /QuadPoints {counterclockwise} /Dest [{{p2}} /Fit]"),
        ];
        let doc = pdf_with("", &[], &links, 0);
        let links = doc.links(0);
        assert_eq!(links.len(), 2);
        for link in &links {
            assert_eq!(bounds(link), [Rect::new(200.0, 77.0, 300.0, 90.0), Rect::new(72.0, 99.0, 150.0, 112.0)]);
            assert!(link.contains(Point::new(250.0, 83.0)), "the first line's link words");
            assert!(link.contains(Point::new(100.0, 105.0)), "the second line's");
            assert!(!link.contains(Point::new(100.0, 83.0)), "the first line before the link");
            assert!(!link.contains(Point::new(250.0, 95.0)), "the gap between the lines");
            assert!(!link.contains(Point::new(250.0, 105.0)), "the second line after the link");
        }
    }

    #[test]
    fn quads_on_a_page_turned_sideways_cover_their_words_as_they_show() {
        // As in the test above, on a page turned clockwise: shown, its own x runs down and its
        // own y right.
        let link = "/Rect [72 680 300 715] /QuadPoints [200 715 300 715 200 702 300 702 72 693 150 693 72 680 150 680] /Dest [{p2} /Fit]";
        let doc = pdf_with("", &[], &[link], 90);
        let link = &doc.links(0)[0];
        assert_eq!(bounds(link), [Rect::new(702.0, 200.0, 715.0, 300.0), Rect::new(680.0, 72.0, 693.0, 150.0)]);
        assert!(link.contains(Point::new(708.0, 250.0)), "the first line's link words");
        assert!(!link.contains(Point::new(708.0, 100.0)), "the first line before them");
        assert!(!link.contains(Point::new(698.0, 250.0)), "between the lines");
    }

    #[test]
    fn quads_are_polygons() {
        // A diamond: its middle is on the link, the corners of its bounding box aren't.
        let doc = pdf_with(
            "",
            &[],
            &["/Rect [100 600 200 700] /QuadPoints [150 700 200 650 150 600 100 650] /Dest [{p2} /Fit]"],
            0,
        );
        let link = &doc.links(0)[0];
        assert!(link.contains(Point::new(150.0, 142.0)));
        assert!(link.contains(Point::new(190.0, 142.0)));
        assert!(!link.contains(Point::new(105.0, 97.0)));
        assert!(!link.contains(Point::new(195.0, 187.0)));
    }

    #[test]
    fn quads_that_dont_fit_the_rect_give_way_to_it() {
        // Too few numbers; a point outside the /Rect; not numbers; none at all; a quad of no area.
        let bad = [
            "[72 700 200 700 72 715]",
            "[72 700 400 700 72 715 400 715]",
            "[(a) (b) (c) (d) (e) (f) (g) (h)]",
            "[]",
            "[72 700 72 700 72 700 72 700]",
        ];
        let links: Vec<String> = bad.iter().map(|q| format!("/QuadPoints {q} /Dest [{{p2}} /Fit]")).collect();
        let doc = pdf_with("", &[], &links, 0);
        let links = doc.links(0);
        assert_eq!(links.len(), bad.len());
        for (link, q) in links.iter().zip(bad) {
            assert_eq!(bounds(link), [Rect::new(72.0, 77.0, 200.0, 92.0)], "{q}");
            assert!(link.contains(Point::new(80.0, 80.0)), "{q}");
        }
    }

    /// The web address `link` opens.
    fn address(link: &Link) -> String {
        match &link.action {
            Action::Open(a) => a.as_str().to_string(),
            other => panic!("not a web link: {other:?}"),
        }
    }

    /// The web address each of page 1's links in `doc` opens.
    fn addresses(doc: &Document) -> Vec<String> {
        doc.links(0).iter().map(address).collect()
    }

    /// A [`pdf_with`] whose page 1 has a URI action for each of `uris` (PDF strings).
    fn pdf_with_uris(uris: &[&str]) -> Document {
        let links: Vec<String> = uris.iter().map(|u| format!("/A << /S /URI /URI {u} >>")).collect();
        pdf_with("", &[], &links, 0)
    }

    #[test]
    fn web_links_open_http_https_and_mailto_addresses_whatever_their_case() {
        let doc = pdf_with_uris(&[
            "(https://example.com/a?b=1#c)",
            "(HTTP://EXAMPLE.COM)",
            "(mailto:someone@example.com)",
            "(MailTo:x@example.com)",
        ]);
        assert_eq!(
            addresses(&doc),
            ["https://example.com/a?b=1#c", "HTTP://EXAMPLE.COM", "mailto:someone@example.com", "MailTo:x@example.com"]
        );
    }

    #[test]
    fn mailto_addresses_are_email_addresses_whatever_their_case() {
        let doc = pdf_with_uris(&[
            "(mailto:someone@example.com)",
            "(MailTo:x@example.com)",
            "(https://example.com/mailto:x)",
            "(http://mailto.example.com)",
        ]);
        let email: Vec<bool> = doc
            .links(0)
            .iter()
            .map(|l| match &l.action {
                Action::Open(a) => a.is_email(),
                other => panic!("not a web link: {other:?}"),
            })
            .collect();
        assert_eq!(email, [true, true, false, false]);
    }

    #[test]
    fn web_links_to_other_kinds_of_address_make_no_link() {
        let dead = [
            "(javascript:app.alert\\(1\\))",
            "(JavaScript:void 0)",
            "(file:///etc/passwd)",
            "(ftp://example.com/)",
            "(data:text/html,hi)",
            // No scheme: a relative address, a bare host, nothing.
            "(www.example.com)",
            "(/docs/index.html)",
            "()",
            // A scheme that only starts like one.
            "(https-evil:x)",
            "(xhttps://example.com)",
            // Control characters, which could hide part of the address in the dialog.
            "(https://example.com/\\naway)",
            "<68747470733A2F2F6578616D706C652E636F6D2F00>",
        ];
        let doc = pdf_with_uris(&dead);
        assert!(doc.links(0).is_empty(), "{:?}", doc.links(0));
        // A URI action without its address, or with a number for it.
        let doc = pdf_with("", &[], &["/A << /S /URI >>", "/A << /S /URI /URI 12 >>"], 0);
        assert!(doc.links(0).is_empty(), "{:?}", doc.links(0));
    }

    /// `s` as a PDF hex string in UTF-16BE with its byte order mark.
    pub(crate) fn utf16(s: &str) -> String {
        let units: String = s.encode_utf16().map(|u| format!("{u:04X}")).collect();
        format!("<FEFF{units}>")
    }

    #[test]
    fn web_addresses_are_read_as_the_documents_text_strings() {
        let uris = [
            utf16("https://example.com/straße"),
            // UTF-8 with its byte order mark: "https://example.com/é".
            "<EFBBBF68747470733A2F2F6578616D706C652E636F6D2FC3A9>".to_string(),
            // PDFDocEncoding: 0xA0 is the euro sign, 0x80 a bullet, 0xE9 é as in Latin-1.
            "(https://example.com/\\240\\200\\351)".to_string(),
            // Spaces and line breaks around the address are dropped.
            "( https://example.com/x\\n)".to_string(),
        ];
        let uris: Vec<&str> = uris.iter().map(String::as_str).collect();
        let doc = pdf_with_uris(&uris);
        assert_eq!(
            addresses(&doc),
            ["https://example.com/straße", "https://example.com/é", "https://example.com/€•é", "https://example.com/x"]
        );
    }

    #[test]
    fn links_know_their_place_among_all_the_pages_annotations() {
        // A note, a link that leads nowhere, a link, a highlight, a link: every annotation
        // counts, whether or not it makes a link.
        let annots = [
            "/Subtype /Text /Contents (A note)",
            "/Dest (missing)",
            "/Dest [{p2} /Fit]",
            "/Subtype /Highlight",
            "/Dest [{p2} /FitH 700]",
        ];
        let doc = pdf_with("", &[], &annots, 0);
        let order: Vec<usize> = doc.links(0).iter().map(|l| l.order).collect();
        assert_eq!(order, [2, 4]);
    }

    #[test]
    fn an_annots_entry_that_isnt_an_annotation_keeps_its_place_and_the_rest_still_count() {
        // A null, as a writer may leave where an annotation was.
        let doc = pdf_with("", &[], &["/Dest [{p2} /Fit]", "null", "/Dest [{p2} /Fit]"], 0);
        let order: Vec<usize> = doc.links(0).iter().map(|l| l.order).collect();
        assert_eq!(order, [0, 2]);
    }

    #[test]
    fn an_annots_entry_leading_nowhere_keeps_its_place_and_the_rest_still_count() {
        let annots = ["/Dest [{p2} /Fit]", "missing", "/Dest [{p2} /Fit]", "/Subtype /Text /Contents (A note)"];
        let doc = pdf_with("", &[], &annots, 0);
        let order: Vec<usize> = doc.links(0).iter().map(|l| l.order).collect();
        assert_eq!(order, [0, 2], "the link after it");
        let notes: Vec<Option<String>> = doc.comments(0).into_iter().map(|c| c.text).collect();
        assert_eq!(notes, [Some("A note".to_string())], "the comment after it");
    }

    #[test]
    fn a_link_with_a_destination_and_a_web_address_jumps() {
        let doc = pdf_with("", &[], &["/Dest [{p2} /Fit] /A << /S /URI /URI (https://example.com) >>"], 0);
        assert_eq!(doc.links(0)[0].action, Action::Jump(Destination { page: 1, left: None, top: None }));
    }

    #[test]
    fn actions_the_viewer_doesnt_follow_make_no_link() {
        let dead = [
            "/A << /S /GoToR /F (other.pdf) /D [0 /Fit] >>",
            "/A << /S /Launch /F (program) >>",
            "/A << /S /Named /N /NextPage >>",
            "/A << /S /JavaScript /JS (app.alert\\(1\\)) >>",
            "/A << /S /GoTo >>",
            "/A << /D [{p2} /Fit] >>",
        ];
        let doc = pdf_with("", &[], &dead, 0);
        assert!(doc.links(0).is_empty(), "{:?}", doc.links(0));
    }
}
