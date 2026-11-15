//! Links (see the glossary): the areas of a page that lead somewhere when clicked, read from its
//! `/Link` annotations, and the destinations they lead to.
//!
//! Positions are page points with the origin at the top-left, y down, after the page's rotation
//! and crop box, as in the text layer.

use std::collections::HashMap;

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Point, Rect};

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
}

/// A link on a page: the area that takes the click, in page points, and what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub area: Rect,
    pub action: Action,
}

/// Page `page`'s links that lead somewhere, in the order the page lists them.
pub(crate) fn links(page: &Page<'_>, pages: &[Page<'_>], index_of: &HashMap<ObjectIdentifier, usize>) -> Vec<Link> {
    let Some(annots) = page.raw().get::<Array<'_>>(b"Annots") else { return Vec::new() };
    let to_page = page_transform(page);
    let to_dest_page = |i: usize| page_transform(&pages[i]);
    annots
        .iter::<Dict<'_>>()
        .filter(|a| a.get::<Name<'_>>(b"Subtype").is_some_and(|s| s.as_ref() == b"Link"))
        .filter_map(|a| {
            let area = a.get::<hayro::hayro_syntax::object::Rect>(b"Rect")?;
            let area = to_page.transform_rect_bbox(Rect::new(area.x0, area.y0, area.x1, area.y1));
            let action = action(&a, index_of, to_dest_page)?;
            Some(Link { area, action })
        })
        .collect()
}

/// From the PDF's user space of `page` to its page points (y down, rotation and crop box applied).
fn page_transform(page: &Page<'_>) -> Affine {
    page.initial_transform(true).to_kurbo()
}

/// What link annotation `annot` does: its `/Dest`, or its `/A` GoTo action. None if it leads
/// nowhere the viewer follows.
fn action(annot: &Dict<'_>, index_of: &HashMap<ObjectIdentifier, usize>, to_page: impl Fn(usize) -> Affine) -> Option<Action> {
    let dest = match annot.get::<Array<'_>>(b"Dest") {
        Some(dest) => dest,
        None => {
            let a = annot.get::<Dict<'_>>(b"A")?;
            if a.get::<Name<'_>>(b"S")?.as_ref() != b"GoTo" {
                return None;
            }
            a.get::<Array<'_>>(b"D")?
        }
    };
    destination(&dest, index_of, to_page).map(Action::Jump)
}

/// An explicit destination: `[page /Form numbers...]`, the page by reference. Every form is
/// reduced to a left and a top (zooms are ignored), then taken into its page's own points.
fn destination(arr: &Array<'_>, index_of: &HashMap<ObjectIdentifier, usize>, to_page: impl Fn(usize) -> Affine) -> Option<Destination> {
    let mut items = arr.raw_iter();
    let MaybeRef::Ref(page) = items.next()? else { return None };
    let page = *index_of.get(&page.into())?;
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
    // Through the page's transform. Pages turn by quarter turns only, so each of the page's axes
    // comes from one of the PDF's: on a page turned sideways, the PDF's x gives the top.
    let t = to_page(page);
    let p = t * Point::new(left.unwrap_or(0.0), top.unwrap_or(0.0));
    let [a, b, ..] = t.as_coeffs();
    let sideways = b.abs() > a.abs();
    let (left, top) = if sideways { (top.map(|_| p.x), left.map(|_| p.y)) } else { (left.map(|_| p.x), top.map(|_| p.y)) };
    Some(Destination { page, left, top })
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
mod tests {
    use super::*;
    use crate::Document;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf");

    fn fixture() -> Document {
        Document::open(std::sync::Arc::new(std::fs::read(FIXTURE).unwrap())).unwrap()
    }

    #[test]
    fn the_fixtures_links_lead_to_their_pages_and_places_in_page_points() {
        let links = fixture().links(0);
        let goto = |l: &Link| match &l.action {
            Action::Jump(d) => *d,
        };
        assert_eq!(links.len(), 3, "{links:?}");
        // Page 1 is 792 points tall: /Rect [70 416 190 431] spans y 361..376 from the top.
        assert_eq!(links[0].area, Rect::new(70.0, 361.0, 190.0, 376.0));
        assert_eq!(goto(&links[0]), Destination { page: 1, left: None, top: None }, "/Fit: the page");
        // Page 3 is a portrait page turned by /Rotate 90: /XYZ 92 72 is 72 points from its
        // left and 92 from its top as it shows.
        assert_eq!(goto(&links[1]), Destination { page: 2, left: Some(72.0), top: Some(92.0) }, "/XYZ through a GoTo action");
        // Page 2's crop box starts 50 points up: /FitH 750 is 92 points from its top.
        assert_eq!(goto(&links[2]), Destination { page: 1, left: None, top: Some(92.0) }, "/FitH");
        assert!(fixture().links(1).is_empty());
    }

    #[test]
    fn a_link_on_a_page_turned_sideways_covers_its_words_as_they_show() {
        let doc = fixture();
        let links = doc.links(2);
        assert_eq!(links.len(), 1, "{links:?}");
        // /Rect [31 70 46 190] on the portrait page: across the top of the page as it shows.
        assert_eq!(links[0].area, Rect::new(70.0, 31.0, 190.0, 46.0));
        assert_eq!(links[0].action, Action::Jump(Destination { page: 0, left: None, top: None }));
        // And over the words drawn for it.
        let text = doc.text(2);
        let words = text.glyphs.iter().filter(|g| links[0].area.contains(g.bbox().center())).map(|g| g.text.as_str()).collect::<String>();
        assert_eq!(words, "Backtothefirstpage.");
    }

    /// A two-page PDF, both pages 612 x 792 points, the second turned by `rotate` degrees;
    /// page 1 has one link per entry of `dests`, each leading to `dests[k]` with `{p2}` standing
    /// for the second page's reference (`6 0 R`).
    fn pdf_with_links(dests: &[&str], rotate: u32) -> Document {
        let first = 7;
        let annots: Vec<String> = (0..dests.len()).map(|k| format!("{} 0 R", first + k)).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".into(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [{}] >>", annots.join(" ")),
            "<< /Length 0 >>\nstream\nendstream".into(),
            "<< /Length 0 >>\nstream\nendstream".into(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {rotate} /Contents 5 0 R >>"),
        ];
        for d in dests {
            objects.push(format!("<< /Type /Annot /Subtype /Link /Rect [72 700 200 715] /Dest {} >>", d.replace("{p2}", "6 0 R")));
        }
        let mut pdf = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
        for off in offsets {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
        Document::open(std::sync::Arc::new(pdf.into_bytes())).expect("a valid PDF")
    }

    /// Where each destination in `dests` leads on the second page, turned by `rotate` degrees,
    /// as (left, top); `None` for one that makes no link.
    fn lands(dests: &[&str], rotate: u32) -> Vec<Option<(Option<f64>, Option<f64>)>> {
        let doc = pdf_with_links(dests, rotate);
        let links = doc.links(0);
        dests
            .iter()
            .enumerate()
            .map(|(k, _)| {
                // Links that lead nowhere are left out; the others keep their order, and each
                // test passes either only good or only bad destinations.
                links.get(k).map(|l| match l.action {
                    Action::Jump(d) => {
                        assert_eq!(d.page, 1);
                        (d.left, d.top)
                    }
                })
            })
            .collect()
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
            assert_eq!(got, Some(*want), "{src}");
        }
    }

    #[test]
    fn on_a_page_turned_sideways_left_and_top_swap() {
        // /Rotate 90 turns the page clockwise: the PDF's left edge becomes the top, and its
        // bottom edge the left.
        let got = lands(&["[{p2} /XYZ 10 20 0]", "[{p2} /FitH 20]", "[{p2} /FitV 10]"], 90);
        assert_eq!(got[0], Some((Some(20.0), Some(10.0))));
        assert_eq!(got[1], Some((Some(20.0), None)), "a height becomes a left");
        assert_eq!(got[2], Some((None, Some(10.0))), "a left becomes a top");
    }

    #[test]
    fn destinations_that_lead_nowhere_make_no_link() {
        let dead = ["[7 0 R /Fit]", "[1 /Fit]", "[{p2} /Zoom 2]", "[{p2}]", "[]"];
        // Not a page; a page number (only links into other files give one); an unknown form;
        // no form; nothing.
        assert!(pdf_with_links(&dead, 0).links(0).is_empty(), "{:?}", pdf_with_links(&dead, 0).links(0));
    }
}
