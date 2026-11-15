//! Writes `fixtures/viewer-test.pdf`, the small document the tests run against:
//! `cargo run -p pdfcore --example make_fixture`.
//!
//! Hand-written PDF objects with the standard fonts (nothing embedded), so the file is tiny,
//! deterministic and free to commit. It has what the tests exercise:
//! - page 1: a title, two columns (reading order), a paragraph wrapping over three lines
//!   (multi-line selection), a heading, a word followed by punctuation (double click), a
//!   filled rectangle (vector graphics), and three links (see [`LINKS`]);
//! - page 2: a second page of text (selection across pages);
//! - page 3: a landscape page that ends the document with a known line (select all).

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
        (TITLE, 13.0, 72.0, 540.0, "3 Conclusions"),
        (BODY, 11.0, 72.0, 518.0, "This page is landscape, wider than the others."),
        (BODY, 11.0, 72.0, 504.0, "The last line ends here: 9813083220"),
    ]
}

/// The links on page 1, over the words drawn for them: their `/Rect` (PDF points) and what
/// they lead to, with `{p2}` and `{p3}` standing for the second and third pages' references.
/// A link to a page (`/Fit`, no position), to an exact place (an `/XYZ` GoTo action: left 72,
/// top 520, above "The last line ends here"), and to a height (`/FitH` 700, above "Selections
/// can continue").
const LINKS: [([f32; 4], &str); 3] = [
    ([70.0, 416.0, 190.0, 431.0], "/Dest [{p2} /Fit]"),
    ([70.0, 402.0, 190.0, 417.0], "/A << /S /GoTo /D [{p3} /XYZ 72 520 0] >>"),
    ([70.0, 388.0, 190.0, 403.0], "/Dest [{p2} /FitH 700]"),
];

/// A content stream drawing `lines` after `graphics`.
fn content(lines: &[Line], graphics: &str) -> String {
    let mut s = graphics.to_string();
    for (font, size, x, y, text) in lines {
        let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        writeln!(s, "BT /{font} {size} Tf {x} {y} Td ({escaped}) Tj ET").unwrap();
    }
    s
}

fn main() {
    let (p1_lines, p1_graphics) = page1();
    let pages = [
        ([612.0, 792.0], content(&p1_lines, &p1_graphics)),
        ([612.0, 792.0], content(&page2(), "")),
        ([792.0, 612.0], content(&page3(), "")),
    ];

    // Objects: 1 catalog, 2 page tree, 3-5 fonts, then a page and its content per page, then
    // page 1's link annotations.
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
    let first_link = 6 + 2 * pages.len();
    let annots: Vec<String> = (0..LINKS.len()).map(|k| format!("{} 0 R", first_link + k)).collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()));
    for base in ["Helvetica", "Helvetica-Bold", "Times-Roman"] {
        objects.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"));
    }
    for (i, (size, stream)) in pages.iter().enumerate() {
        let contents = 7 + 2 * i;
        let annots = if i == 0 { format!(" /Annots [{}]", annots.join(" ")) } else { String::new() };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {contents} 0 R{annots} >>",
            size[0], size[1]
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
    }
    for (rect, action) in LINKS {
        let action = action.replace("{p2}", &kids[1]).replace("{p3}", &kids[2]);
        let [x0, y0, x1, y1] = rect;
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
