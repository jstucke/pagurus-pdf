//! Writes `fixtures/viewer-test.pdf`, the small document the tests run against:
//! `cargo run -p pdfcore --example make_fixture`.
//!
//! Hand-written PDF objects with the standard fonts (nothing embedded), so the file is tiny,
//! deterministic and free to commit. It has what the tests exercise:
//! - page 1: a title, two columns (reading order), a paragraph wrapping over three lines
//!   (multi-line selection), a heading, a word followed by punctuation (double click), a
//!   filled rectangle (vector graphics), and three links (see [`LINKS`]);
//! - page 2: a second page of text (selection across pages), with a crop box that doesn't
//!   start at the media box's origin;
//! - page 3: a landscape page that ends the document with a known line (select all): a portrait
//!   page turned by `/Rotate 90`, its text drawn sideways, and a link back to page 1.
//!
//! Pages 2 and 3 show exactly as if they were plain 612 x 792 and 792 x 612 pages: the lines and
//! links below are given as they show (PDF points, origin bottom-left), and [`Placement`]
//! takes them into each page's own space.

use std::fmt::Write as _;
use std::path::Path;

/// One line of text: font resource, size, x, y (PDF points, origin bottom-left), text.
type Line = (&'static str, f32, f32, f32, &'static str);

const TITLE: &str = "F2";
const BODY: &str = "F3";

fn page1() -> (Vec<Line>, String) {
    let lines = vec![
        (TITLE, 20.0, 72.0, 712.0, "Viewer Test Document"),
        // Left column.
        (BODY, 11.0, 72.0, 660.0, "This is the first column of the test"),
        (BODY, 11.0, 72.0, 646.0, "document. It wraps over several lines so"),
        (BODY, 11.0, 72.0, 632.0, "that a drag can select across them."),
        (TITLE, 13.0, 72.0, 600.0, "1 Introduction"),
        (BODY, 11.0, 72.0, 582.0, "A word followed by punctuation: template."),
        (BODY, 11.0, 72.0, 568.0, "The left column ends with this line."),
        // Right column.
        (BODY, 11.0, 324.0, 660.0, "The second column starts here and must"),
        (BODY, 11.0, 324.0, 646.0, "be read after the whole first column."),
        (BODY, 9.0, 324.0, 470.0, "Figure 1: a grey box drawn as a path."),
        // Under the left column: the links' words (see `LINKS`).
        (BODY, 11.0, 72.0, 420.0, "Go to the second page."),
        (BODY, 11.0, 72.0, 406.0, "Jump to the last line."),
        (BODY, 11.0, 72.0, 392.0, "Selections continue here."),
    ];
    // A filled rectangle in the right column: Figure 1.
    let graphics = "0.75 g 324 490 216 130 re f 0 g\n".to_string();
    (lines, graphics)
}

fn page2() -> Vec<Line> {
    vec![
        (TITLE, 13.0, 72.0, 712.0, "2 Second Page"),
        (BODY, 11.0, 72.0, 690.0, "Selections can continue from the first page onto"),
        (BODY, 11.0, 72.0, 676.0, "this one, and copying keeps the order of the pages."),
    ]
}

fn page3() -> Vec<Line> {
    vec![
        // Above the title, on its own line: the link's words (see `LINKS`).
        (BODY, 11.0, 72.0, 570.0, "Back to the first page."),
        (TITLE, 13.0, 72.0, 540.0, "3 Conclusions"),
        (BODY, 11.0, 72.0, 518.0, "This page is landscape, wider than the others."),
        (BODY, 11.0, 72.0, 504.0, "The last line ends here: 9813083220"),
    ]
}

/// How a page's own space relates to the way it shows.
#[derive(Clone, Copy)]
enum Placement {
    /// Media box and crop box from the origin: shows as drawn.
    Upright,
    /// The crop box starts this far up and right in a media box this much larger on every side.
    Cropped(f32),
    /// A portrait page as tall as this page shows wide, turned clockwise by `/Rotate 90`.
    Sideways,
}

impl Placement {
    /// The page dict's boxes and rotation, for a page that shows `size` points.
    fn boxes(self, [w, h]: [f32; 2]) -> String {
        match self {
            Placement::Upright => format!("/MediaBox [0 0 {w} {h}]"),
            Placement::Cropped(o) => format!("/MediaBox [0 0 {} {}] /CropBox [{o} {o} {} {}]", w + 2.0 * o, h + 2.0 * o, w + o, h + o),
            Placement::Sideways => format!("/MediaBox [0 0 {h} {w}] /Rotate 90"),
        }
    }

    /// The text matrix (`Tm` operands) for a line starting at (x, y) as the page shows, `h`
    /// points tall. Turned clockwise, the page's own x runs down the shown page and its y right.
    fn text_matrix(self, x: f32, y: f32, h: f32) -> String {
        match self {
            Placement::Upright => format!("1 0 0 1 {x} {y}"),
            Placement::Cropped(o) => format!("1 0 0 1 {} {}", x + o, y + o),
            Placement::Sideways => format!("0 1 -1 0 {} {x}", h - y),
        }
    }

    /// A rectangle as the page shows, `h` points tall, in the page's own space.
    fn rect(self, [x0, y0, x1, y1]: [f32; 4], h: f32) -> [f32; 4] {
        match self {
            Placement::Upright => [x0, y0, x1, y1],
            Placement::Cropped(o) => [x0 + o, y0 + o, x1 + o, y1 + o],
            Placement::Sideways => [h - y1, x0, h - y0, x1],
        }
    }
}

/// The pages: their size as they show, and how their own space is placed.
const PAGES: [([f32; 2], Placement); 3] =
    [([612.0, 792.0], Placement::Upright), ([612.0, 792.0], Placement::Cropped(50.0)), ([792.0, 612.0], Placement::Sideways)];

/// The links, over the words drawn for them: their page, their `/Rect` as the page shows, and
/// what they lead to, with `{p1}`, `{p2}` and `{p3}` standing for the pages' references.
/// Destinations are in their page's own space. On page 1: a link to a page (`/Fit`, no
/// position), to an exact place (an `/XYZ` GoTo action to 72 points from page 3's left and 92
/// from its top as it shows, above "The last line ends here"; turned sideways, its own x is the
/// shown top), and to a height (`/FitH` 750: 92 points from page 2's top, as its crop box starts
/// 50 points up). On page 3, turned sideways: a link back to page 1.
const LINKS: [(usize, [f32; 4], &str); 4] = [
    (0, [70.0, 416.0, 190.0, 431.0], "/Dest [{p2} /Fit]"),
    (0, [70.0, 402.0, 190.0, 417.0], "/A << /S /GoTo /D [{p3} /XYZ 92 72 0] >>"),
    (0, [70.0, 388.0, 190.0, 403.0], "/Dest [{p2} /FitH 750]"),
    (2, [70.0, 566.0, 190.0, 581.0], "/Dest [{p1} /Fit]"),
];

/// A content stream drawing `lines` after `graphics`, on a page placed as `placement` that shows
/// `h` points tall.
fn content(lines: &[Line], graphics: &str, placement: Placement, h: f32) -> String {
    let mut s = graphics.to_string();
    for (font, size, x, y, text) in lines {
        let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        let tm = placement.text_matrix(*x, *y, h);
        writeln!(s, "BT /{font} {size} Tf {tm} Tm ({escaped}) Tj ET").unwrap();
    }
    s
}

fn main() {
    let (p1_lines, p1_graphics) = page1();
    let streams = [(p1_lines, p1_graphics), (page2(), String::new()), (page3(), String::new())];
    let pages: Vec<String> =
        streams.iter().zip(PAGES).map(|((lines, graphics), (size, placement))| content(lines, graphics, placement, size[1])).collect();

    // Objects: 1 catalog, 2 page tree, 3-5 fonts, then a page and its content per page, then
    // the link annotations.
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
    let first_link = 6 + 2 * pages.len();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()));
    for base in ["Helvetica", "Helvetica-Bold", "Times-Roman"] {
        objects.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"));
    }
    for (i, (stream, (size, placement))) in pages.iter().zip(PAGES).enumerate() {
        let contents = 7 + 2 * i;
        let annots: Vec<String> =
            LINKS.iter().enumerate().filter(|(_, l)| l.0 == i).map(|(k, _)| format!("{} 0 R", first_link + k)).collect();
        let annots = if annots.is_empty() { String::new() } else { format!(" /Annots [{}]", annots.join(" ")) };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {contents} 0 R{annots} >>",
            placement.boxes(size)
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
    }
    for (page, rect, action) in LINKS {
        let (size, placement) = PAGES[page];
        let action = action.replace("{p1}", &kids[0]).replace("{p2}", &kids[1]).replace("{p3}", &kids[2]);
        let [x0, y0, x1, y1] = placement.rect(rect, size[1]);
        objects.push(format!("<< /Type /Annot /Subtype /Link /Rect [{x0} {y0} {x1} {y1}] /Border [0 0 0] {action} >>"));
    }

    let mut pdf = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        write!(pdf, "{} 0 obj\n{body}\nendobj\n", i + 1).unwrap();
    }
    let xref = pdf.len();
    write!(pdf, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for off in offsets {
        writeln!(pdf, "{off:010} 00000 n ").unwrap();
    }
    write!(pdf, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).unwrap();

    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test.pdf");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, pdf).unwrap();
    println!("wrote {}", out.display());
}
