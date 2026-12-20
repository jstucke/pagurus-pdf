//! Writes `fixtures/viewer-test.pdf`, the small document the tests run against:
//! `cargo run -p pdfcore --example make_fixture`.
//!
//! Hand-written PDF objects with the standard fonts (nothing embedded), so the file is tiny,
//! deterministic and free to commit. It has what the tests exercise:
//! - page 1: a title, two columns (reading order), a paragraph wrapping over three lines
//!   (multi-line selection), a heading, a word followed by punctuation (double click), a
//!   filled rectangle (vector graphics), and links: to pages and places, to named destinations
//!   (one across two lines), to a web address and an email address, and four the viewer
//!   doesn't follow (see [`LINKS`]);
//! - page 2: a second page of text (selection across pages), with a crop box that doesn't
//!   start at the media box's origin;
//! - page 3: a landscape page that ends the document with a known line (select all): a portrait
//!   page turned by `/Rotate 90`, its text drawn sideways, and a link back to page 1;
//! - an outline of two levels (see [`OUTLINE`]).
//!
//! It also writes `fixtures/viewer-test-outline-open.pdf`, a one-page document with a one-entry
//! outline that asks to open with its outline shown (`/PageMode /UseOutlines`), and
//! `fixtures/viewer-test-comments.pdf`, a document of comments (see [`ANNOTATIONS`]) on its first
//! two pages, the second turned sideways (with plain text to mark too), then four pages that
//! make it long, the first of them with two paragraphs of plain text to mark, with a one-entry
//! outline; kept apart so that the main document's pages and text stay as its tests expect.
//!
//! And `fixtures/viewer-test-xref-stream.pdf`, for edits on the other xref kind (see
//! [`xref_stream`]): a PDF 1.5 file whose cross-reference data is an xref stream and whose
//! dictionaries sit compressed in an object stream, with a page that inherits `/Rotate 90`
//! from its page tree node, a link and a note.
//!
//! And `fixtures/viewer-test-removal.pdf`, with marker bytes in a page, a comment, an attached
//! file and an object nothing names (see [`removal`]), and
//! `fixtures/viewer-test-removal-xref-stream.pdf`, the same with its dictionaries in an object
//! stream and an xref stream.
//!
//! And `fixtures/viewer-test-merge-source.pdf`, the document inserted into others (see
//! [`merge_source`]): three pages in a nested page tree, an outline, direct and named internal
//! links, a note with its popup, and a content stream kept `/ASCIIHexDecode`-encoded.
//!
//! And `fixtures/viewer-test-attached-files.pdf`, a one-page document with attached files in a
//! nested name tree (see [`attached_files`]), and `fixtures/viewer-test-attached-files-open.pdf`,
//! one with a single attached file that asks to open with its attached files shown
//! (`/PageMode /UseAttachments`).
//!
//! The read-only documents, two pages each, the second turned sideways:
//! - `fixtures/viewer-test-encrypted.pdf`, encrypted with an owner password only, so it opens
//!   with the empty user password (see [`encrypted`]), and
//!   `fixtures/viewer-test-encrypted-no-print.pdf`, the same but forbidding printing too, and
//!   `fixtures/viewer-test-encrypted-no-id.pdf`, one without a file identifier (`/ID`), and
//!   `fixtures/viewer-test-encrypted-empty-owner.pdf`, one forbidding printing whose owner
//!   password is empty too;
//! - `fixtures/viewer-test-password.pdf` (128-bit RC4) and
//!   `fixtures/viewer-test-password-aes256.pdf` (AES-256), password-protected: user password
//!   `user`, owner password `owner`, printing forbidden, and
//!   `fixtures/viewer-test-password-form.pdf` (AES-256, same passwords, printing allowed), whose
//!   first page's text is also in a form, a structure tree and more (see [`encrypted_form`]);
//! - `fixtures/viewer-test-certified.pdf` and `fixtures/viewer-test-certified-comments.pdf`,
//!   with a certifying (DocMDP) signature allowing no changes (`/P 1`) or comments (`/P 3`), and
//!   `fixtures/viewer-test-signed.pdf`, with an approval signature only (see [`signed`]). Each is
//!   signed for real (RSA, SHA-256) and intact.
//!
//! The signed documents, signed with the test-only keys in `fixtures/test-signer-*.pem` (see
//! `pdfcore/src/signatures/test_signing.rs`, which signs deterministically):
//! - `fixtures/viewer-test-signed-twice.pdf`, signed with ECDSA P-256, then in an incremental
//!   update with RSA-PSS / SHA-512, then given a document timestamp (see [`signed_twice`]);
//! - `fixtures/viewer-test-signed-issued.pdf`, signed with a certificate issued under an
//!   intermediate, which it carries, under the test root, `fixtures/test-root.pem`; and
//!   `fixtures/viewer-test-signed-issued-twice.pdf`, the same with the RSA signer's signature added
//!   in an update (see [`signed_issued`]);
//! - `fixtures/viewer-test-signed-broken.pdf`, the approval-signed document with a byte of its
//!   page changed after signing;
//! - `fixtures/viewer-test-signed-byterange.pdf`, one whose byte range leaves out more than its
//!   `/Contents` (signed over the bytes it names, so only the range itself is wrong);
//! - `fixtures/viewer-test-signed-unsupported.pdf`, signed as `adbe.x509.rsa_sha1`, which isn't
//!   checked;
//! - `fixtures/viewer-test-signed-encrypted.pdf`, the approval-signed document encrypted (AES-128,
//!   empty user password), signed after encryption as signers do.
//!
//! The documents with empty signature fields (see [`signature_fields`]), `Seller` signed by
//! `pdfcore::sign` in the first two and the last:
//! - `fixtures/viewer-test-signature-field.pdf`;
//! - `fixtures/viewer-test-signature-field-certified.pdf`, certified first, allowing to fill in
//!   forms and to sign (`/P 2`), so its empty fields can be signed but it takes no new ones;
//! - `fixtures/viewer-test-signature-field-unsigned.pdf`, the first before it's signed, with empty
//!   fields only;
//! - `fixtures/viewer-test-signature-field-certified-final.pdf`, certified allowing no changes
//!   (`/P 1`), so none of its fields can be signed, `Seller` empty too;
//! - `fixtures/viewer-test-signature-field-encrypted.pdf`, encrypted (AES-128, empty user
//!   password, owner password `owner`) with permission to print and fill in forms only (bits 3 and 9
//!   of `/P`, but neither 6 nor 4), which allows the same.
//!
//! `fixtures/viewer-test-signature-field-xfa.pdf` has one, empty, in a form that shows its page but
//! whose fields Acrobat builds from its template, so it takes no new ones (see
//! [`signature_field_from_template`]).
//!
//! `fixtures/viewer-test-usage-rights.pdf`, two pages like the read-only ones, carries usage
//! rights (`/Perms /UR3`, see [`usage_rights`]), so a save appends an incremental update. Its
//! signature's contents are zeros too.
//!
//! `fixtures/viewer-test-form.pdf` is a dynamic form (see [`FORM_TEMPLATE`]): the reader lays
//! it out from its packets (`/NeedsRendering true`), and its one stored page is a placeholder.
//! It covers the subset of dynamic forms the form view supports, and carries data, a form
//! state whose checksum matches, and usage rights (signature contents are zeros).
//! `fixtures/viewer-test-form-unsupported.pdf` is one with a barcode, which the subset lacks.
//! `fixtures/viewer-test-form-inline.pdf` is the supported form with `/AcroForm` written inline
//! in the catalog and no datasets or form packet, so filling it in would change the catalog.
//!
//! Pages 2 and 3 show exactly as if they were plain 612 x 792 and 792 x 612 pages: the lines and
//! links below are given as they show (PDF points, origin bottom-left), and [`Placement`]
//! takes them into each page's own space.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

#[path = "../src/signatures/test_signing.rs"]
mod test_signing;

use aes::cipher::{Block, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use pdfcore::{LocalTime, SignaturePlace, SigningDetails};
use sha2::{Digest, Sha256, Sha384, Sha512};
use test_signing::{Cert, Cms, Content, SIGNING_TIME, Signer, pem_file, sign_last, sign_last_with_gap, signature_dict};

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
        (BODY, 11.0, 72.0, 378.0, "See the conclusions."),
        // A paragraph spaced wider, so a gap shows between the lines of the link across them.
        (BODY, 11.0, 72.0, 360.0, "Plain words first, then a link that runs over"),
        (BODY, 11.0, 72.0, 342.0, "two lines, and plain words after it."),
        // Links the viewer doesn't follow.
        (BODY, 11.0, 72.0, 322.0, "A link to another file."),
        (BODY, 11.0, 72.0, 308.0, "A link that starts a program."),
        (BODY, 11.0, 72.0, 294.0, "A link to a place that isn't there."),
        // Web links, and one the viewer doesn't follow.
        (BODY, 11.0, 72.0, 274.0, "Read more on the example website."),
        (BODY, 11.0, 72.0, 260.0, "Write to someone at example.com."),
        (BODY, 11.0, 72.0, 246.0, "A link that runs a script."),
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
            Placement::Cropped(o) => {
                format!("/MediaBox [0 0 {} {}] /CropBox [{o} {o} {} {}]", w + 2.0 * o, h + 2.0 * o, w + o, h + o)
            }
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
const PAGES: [([f32; 2], Placement); 3] = [
    ([612.0, 792.0], Placement::Upright),
    ([612.0, 792.0], Placement::Cropped(50.0)),
    ([792.0, 612.0], Placement::Sideways),
];

/// A link, over the words drawn for it: its page, its `/Rect` and `/QuadPoints` (one rectangle
/// per line, none for the `/Rect` alone) as the page shows, and what it leads to, with `{p1}`,
/// `{p2}` and `{p3}` standing for the pages' references.
struct FixtureLink {
    page: usize,
    rect: [f32; 4],
    quads: &'static [[f32; 4]],
    action: &'static str,
}

/// Destinations are in their page's own space. On page 1: a link to a page (`/Fit`, no
/// position), to an exact place (an `/XYZ` GoTo action to 72 points from page 3's left and 92
/// from its top as it shows, above "The last line ends here"; turned sideways, its own x is the
/// shown top), to a height (`/FitH` 750: 92 points from page 2's top, as its crop box starts
/// 50 points up), to named destinations (see [`NAMES`]), one of them over the end of a line and
/// the start of the next, three the viewer doesn't follow (into another file, starting a
/// program, and a name the document doesn't have), a web address (long enough to wrap in the
/// viewer's dialog), an email address, and a script, which the viewer doesn't follow either. On
/// page 3, turned sideways: a link back to page 1.
const LINKS: [FixtureLink; 12] = [
    FixtureLink { page: 0, rect: [70.0, 416.0, 190.0, 431.0], quads: &[], action: "/Dest [{p2} /Fit]" },
    FixtureLink {
        page: 0,
        rect: [70.0, 402.0, 190.0, 417.0],
        quads: &[],
        action: "/A << /S /GoTo /D [{p3} /XYZ 92 72 0] >>",
    },
    FixtureLink { page: 0, rect: [70.0, 388.0, 190.0, 403.0], quads: &[], action: "/Dest [{p2} /FitH 750]" },
    FixtureLink { page: 0, rect: [70.0, 374.0, 190.0, 389.0], quads: &[], action: "/Dest (conclusions)" },
    FixtureLink {
        page: 0,
        rect: [70.0, 339.0, 262.0, 370.0],
        quads: &[[170.0, 357.0, 262.0, 370.0], [70.0, 339.0, 112.0, 352.0]],
        action: "/A << /S /GoTo /D (second) >>",
    },
    FixtureLink {
        page: 0,
        rect: [70.0, 318.0, 190.0, 333.0],
        quads: &[],
        action: "/A << /S /GoToR /F (other.pdf) /D [0 /Fit] >>",
    },
    FixtureLink { page: 0, rect: [70.0, 304.0, 190.0, 319.0], quads: &[], action: "/A << /S /Launch /F (program) >>" },
    FixtureLink { page: 0, rect: [70.0, 290.0, 190.0, 305.0], quads: &[], action: "/Dest (missing)" },
    FixtureLink { page: 0, rect: [70.0, 270.0, 240.0, 285.0], quads: &[], action: WEB_LINK },
    FixtureLink {
        page: 0,
        rect: [70.0, 256.0, 240.0, 271.0],
        quads: &[],
        action: "/A << /S /URI /URI (mailto:someone@example.com) >>",
    },
    FixtureLink {
        page: 0,
        rect: [70.0, 242.0, 190.0, 257.0],
        quads: &[],
        action: "/A << /S /URI /URI (javascript:app.alert\\(1\\)) >>",
    },
    FixtureLink { page: 2, rect: [70.0, 566.0, 190.0, 581.0], quads: &[], action: "/Dest [{p1} /Fit]" },
];

/// The web link's action (see [`LINKS`]).
const WEB_LINK: &str =
    "/A << /S /URI /URI (https://example.com/pagurus-pdf/viewer-test/links?from=fixture&page=1#web-links) >>";

/// The named destinations, in a name tree of a root and two leaves (keys sorted, as the tree
/// needs): "conclusions" is page 3's title, 56 points from its top as it shows; "second" is page
/// 2, as a dictionary with the destination as `/D`.
const NAMES: [(&str, &str); 2] = [("conclusions", "[{p3} /XYZ 56 72 0]"), ("second", "<< /D [{p2} /Fit] >>")];

/// An outline entry: its title, its action (what choosing it does: a `/Dest` or an `/A` entry, with
/// `{p1}`... as in [`LINKS`]; None for a heading that leads nowhere), whether its entries show
/// when the document opens, and its entries.
struct Entry {
    title: &'static str,
    action: Option<&'static str>,
    open: bool,
    children: &'static [Entry],
}

const fn entry(title: &'static str, action: Option<&'static str>, open: bool, children: &'static [Entry]) -> Entry {
    Entry { title, action, open, children }
}

/// The outline: the title (page 1's top) with the introduction's heading under it (16 points
/// above its baseline), page 2's heading, which starts closed, with a place lower on that page
/// under it (the crop box starts 50 points up: 92 and 112 points from its top), and a heading
/// that leads nowhere, with the conclusions (by name) and a web address under it.
const OUTLINE: &[Entry] = &[
    entry(
        "Viewer Test Document",
        Some("/Dest [{p1} /Fit]"),
        true,
        &[entry("1 Introduction", Some("/Dest [{p1} /XYZ 72 616 0]"), false, &[])],
    ),
    entry(
        "2 Second Page",
        Some("/Dest [{p2} /FitH 750]"),
        false,
        &[entry("Copying across pages keeps the order the pages come in", Some("/Dest [{p2} /FitH 730]"), false, &[])],
    ),
    entry(
        "Appendix",
        None,
        true,
        &[
            entry("3 Conclusions", Some("/Dest (conclusions)"), false, &[]),
            entry(
                "The project on the web",
                Some("/A << /S /URI /URI (https://example.com/pagurus-pdf) >>"),
                false,
                &[],
            ),
        ],
    ),
];

/// How many of `entries` show: each, and the ones under the open ones that show.
fn shown(entries: &[Entry]) -> usize {
    entries.iter().map(|e| 1 + if e.open { shown(e.children) } else { 0 }).sum()
}

fn count(entries: &[Entry]) -> usize {
    entries.iter().map(|e| 1 + count(e.children)).sum()
}

/// The outline items for `entries`, under `parent`, as objects numbered from `ids` up (siblings
/// first, then each one's entries), pushed onto `objects` in that order. `with_pages` writes
/// the page references into an entry's action. Returns the first and last of `entries`.
fn outline_items(
    entries: &[Entry],
    parent: usize,
    ids: &mut usize,
    objects: &mut Vec<String>,
    with_pages: &dyn Fn(&str) -> String,
) -> (usize, usize) {
    let first = *ids;
    *ids += entries.len();
    let mut items = Vec::new();
    for (k, e) in entries.iter().enumerate() {
        let id = first + k;
        let mut item = format!("<< /Title ({}) /Parent {parent} 0 R", e.title);
        if k > 0 {
            write!(item, " /Prev {} 0 R", id - 1).unwrap();
        }
        if k + 1 < entries.len() {
            write!(item, " /Next {} 0 R", id + 1).unwrap();
        }
        if let Some(action) = e.action {
            write!(item, " {}", with_pages(action)).unwrap();
        }
        let mut below = Vec::new();
        if !e.children.is_empty() {
            let (f, l) = outline_items(e.children, id, ids, &mut below, with_pages);
            // The count's sign says whether it starts open.
            let n = shown(e.children) as i64;
            write!(item, " /First {f} 0 R /Last {l} 0 R /Count {}", if e.open { n } else { -n }).unwrap();
        }
        item.push_str(" >>");
        items.push((item, below));
    }
    let (mine, below): (Vec<String>, Vec<Vec<String>>) = items.into_iter().unzip();
    objects.extend(mine);
    objects.extend(below.into_iter().flatten());
    (first, first + entries.len() - 1)
}

/// An outline root at object `root` and its items after it, with the outline's top-level count.
fn outline_objects(entries: &[Entry], root: usize, with_pages: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut items = Vec::new();
    let (first, last) = outline_items(entries, root, &mut (root + 1), &mut items, with_pages);
    let mut objects =
        vec![format!("<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {} >>", shown(entries))];
    objects.extend(items);
    objects
}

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
    let pages: Vec<String> = streams
        .iter()
        .zip(PAGES)
        .map(|((lines, graphics), (size, placement))| content(lines, graphics, placement, size[1]))
        .collect();

    // Objects: 1 catalog, 2 page tree, 3-5 fonts, then a page and its content per page, the
    // link annotations, the name tree's root and leaves, and the outline's root and items.
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
    let first_link = 6 + 2 * pages.len();
    let names = first_link + LINKS.len();
    let pages_ref = |s: &str| with_page_refs(s, &kids);
    let outline = names + 1 + NAMES.len();
    objects.push(format!("<< /Type /Catalog /Pages 2 0 R /Names << /Dests {names} 0 R >> /Outlines {outline} 0 R >>"));
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()));
    for base in ["Helvetica", "Helvetica-Bold", "Times-Roman"] {
        objects.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"));
    }
    for (i, (stream, (size, placement))) in pages.iter().zip(PAGES).enumerate() {
        let contents = 7 + 2 * i;
        let annots: Vec<String> = LINKS
            .iter()
            .enumerate()
            .filter(|(_, l)| l.page == i)
            .map(|(k, _)| format!("{} 0 R", first_link + k))
            .collect();
        let annots = if annots.is_empty() { String::new() } else { format!(" /Annots [{}]", annots.join(" ")) };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {contents} 0 R{annots} >>",
            placement.boxes(size)
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
    }
    for link in &LINKS {
        let (size, placement) = PAGES[link.page];
        let [x0, y0, x1, y1] = placement.rect(link.rect, size[1]);
        // Each quad's corners as Acrobat writes them: top-left, top-right, bottom-left,
        // bottom-right (of the page as it's drawn, which on these is as it shows).
        let quads: Vec<String> = link
            .quads
            .iter()
            .map(|&q| {
                let [x0, y0, x1, y1] = placement.rect(q, size[1]);
                format!("{x0} {y1} {x1} {y1} {x0} {y0} {x1} {y0}")
            })
            .collect();
        let quads = if quads.is_empty() { String::new() } else { format!(" /QuadPoints [{}]", quads.join(" ")) };
        let action = pages_ref(link.action);
        objects.push(format!(
            "<< /Type /Annot /Subtype /Link /Rect [{x0} {y0} {x1} {y1}]{quads} /Border [0 0 0] {action} >>"
        ));
    }
    // The name tree: a root, and a leaf per name.
    let leaves: Vec<String> = (0..NAMES.len()).map(|k| format!("{} 0 R", names + 1 + k)).collect();
    objects.push(format!("<< /Kids [{}] >>", leaves.join(" ")));
    for (name, dest) in NAMES {
        objects.push(format!("<< /Limits [({name}) ({name})] /Names [({name}) {}] >>", pages_ref(dest)));
    }
    assert_eq!(objects.len() + 1, outline);
    objects.extend(outline_objects(OUTLINE, outline, &pages_ref));
    assert_eq!(objects.len(), outline + count(OUTLINE));
    write_pdf(&objects, "viewer-test.pdf");

    write_pdf(&outline_open(), "viewer-test-outline-open.pdf");
    write_pdf(&comments(), "viewer-test-comments.pdf");
    write_file(&xref_stream(), "viewer-test-xref-stream.pdf");
    let id = b"PagurusEncrypted";
    write_file(&encrypted("Encrypted, no user password", &rc4_40("owner", -44, id)), "viewer-test-encrypted.pdf");
    write_file(&encrypted("Encrypted, no printing", &rc4_40("owner", -48, id)), "viewer-test-encrypted-no-print.pdf");
    write_file(
        &encrypted("Encrypted, no file identifier", &rc4_40("owner", -44, b"")),
        "viewer-test-encrypted-no-id.pdf",
    );
    write_file(
        &encrypted("Encrypted, empty owner password", &rc4_40("", -48, id)),
        "viewer-test-encrypted-empty-owner.pdf",
    );
    write_file(&encrypted("Password-protected, RC4", &rc4_128("user", "owner", -48, id)), "viewer-test-password.pdf");
    write_file(
        &encrypted("Password-protected, AES-256", &aes_256("user", "owner", -48, id)),
        "viewer-test-password-aes256.pdf",
    );
    write_file(&encrypted_form(&aes_256("user", "owner", -44, id)), "viewer-test-password-form.pdf");
    let rsa = Cms::new(Signer::Rsa, test_signing::Digest::Sha256);
    let signed_with = |objects: &[String], cms: &Cms| {
        let mut bytes = pdf_bytes(&as_bytes(objects), "");
        sign_last(&mut bytes, cms);
        bytes
    };
    write_file(&signed_with(&signed(Some(1)), &rsa), "viewer-test-certified.pdf");
    write_file(&signed_with(&signed(Some(3)), &rsa), "viewer-test-certified-comments.pdf");
    let approval = signed_with(&signed(None), &rsa);
    write_file(&approval, "viewer-test-signed.pdf");
    write_file(&signed_twice(), "viewer-test-signed-twice.pdf");
    let [issued, issued_twice] = signed_issued();
    write_file(&issued, "viewer-test-signed-issued.pdf");
    write_file(&issued_twice, "viewer-test-signed-issued-twice.pdf");
    let root = format!("{}{}", TEST_ROOT_NOTE, pem_file(&Cert::root().make()));
    write_file(root.as_bytes(), "test-root.pem");
    // One byte of the first page's text, inside the signed range.
    let at = approval.windows(9).position(|w| w == b"The first").expect("the page's text");
    let mut broken = approval.clone();
    broken[at + 4] = b'F';
    write_file(&broken, "viewer-test-signed-broken.pdf");
    let mut byte_range = pdf_bytes(&as_bytes(&signed(None)), "");
    sign_last_with_gap(&mut byte_range, 1, |signed| rsa.build(signed));
    write_file(&byte_range, "viewer-test-signed-byterange.pdf");
    let mut unsupported = signed(None);
    let cert = hex(&der::Encode::to_der(&Signer::Rsa.certificate()).unwrap());
    unsupported[8] = signature_dict("adbe.x509.rsa_sha1", &format!(" /M (D:20261214103000+01'00') /Cert <{cert}>"));
    let mut unsupported = pdf_bytes(&as_bytes(&unsupported), "");
    sign_last_with_gap(&mut unsupported, 0, test_signing::x509_rsa_sha1);
    write_file(&unsupported, "viewer-test-signed-unsupported.pdf");
    write_file(&signed_encrypted(&aes_128("", "owner", -44, id), &rsa), "viewer-test-signed-encrypted.pdf");
    let fields = pdf_bytes(&as_bytes(&signature_fields(None)), "");
    write_file(&fields, "viewer-test-signature-field-unsigned.pdf");
    write_file(&sign_seller(fields), "viewer-test-signature-field.pdf");
    let certified = signed_with(&signature_fields(Some(2)), &rsa);
    write_file(&sign_seller(certified), "viewer-test-signature-field-certified.pdf");
    write_file(&signed_with(&signature_fields(Some(1)), &rsa), "viewer-test-signature-field-certified-final.pdf");
    // Permission to print (bit 3) and fill in forms (bit 9).
    let fill_in = aes_128("", "owner", -3904 + 4 + 256, id);
    write_file(
        &sign_seller(encrypted_objects(&signature_fields(None), &fill_in)),
        "viewer-test-signature-field-encrypted.pdf",
    );
    write_pdf(&signature_field_from_template(), "viewer-test-signature-field-xfa.pdf");
    write_pdf(&usage_rights(), "viewer-test-usage-rights.pdf");
    let state = FORM_STATE.replace("{checksum}", &xfa::checksum(FORM_TEMPLATE.as_bytes(), FORM_DATASETS.as_bytes()));
    let packets = [
        ("preamble", FORM_PREAMBLE),
        ("config", FORM_CONFIG),
        ("template", FORM_TEMPLATE),
        ("localeSet", FORM_LOCALE_SET),
        ("datasets", FORM_DATASETS),
        ("form", &state),
        ("postamble", "</xdp:xdp>"),
    ];
    write_pdf(&dynamic_form(&packets, true, false), "viewer-test-form.pdf");
    // Encrypted copies, without usage rights: filling in allowed by bit 9 of `/P` and changes
    // (attached files) by bit 4 (with an empty user password, as the forms people get to fill in),
    // by none (only the owner password allows it), and by bit 6, the last without a form packet
    // (a save adds one, with its name, to `/XFA`). All print (bit 3).
    let (fill_in, nothing, annotations) = (-3904 + 4 + 8 + 256, -3904 + 4, -3904 + 4 + 32);
    let form = dynamic_form(&packets, false, false);
    write_file(&encrypted_dynamic_form(&form, &aes_128("", "owner", fill_in, id)), "viewer-test-form-encrypted.pdf");
    let rc4 = rc4_128("user", "owner", nothing, id);
    write_file(&encrypted_dynamic_form(&form, &rc4), "viewer-test-form-encrypted-rc4.pdf");
    let aes256 = aes_256("user", "owner", annotations, id);
    let stateless: Vec<_> = packets.iter().copied().filter(|(name, _)| *name != "form").collect();
    let stateless = dynamic_form(&stateless, false, false);
    write_file(&encrypted_dynamic_form(&stateless, &aes256), "viewer-test-form-encrypted-aes256.pdf");
    let inline: Vec<_> = packets.iter().copied().filter(|(name, _)| !matches!(*name, "datasets" | "form")).collect();
    write_pdf(&dynamic_form(&inline, false, true), "viewer-test-form-inline.pdf");
    let packets = [
        ("preamble", FORM_PREAMBLE),
        ("config", FORM_CONFIG),
        ("template", UNSUPPORTED_FORM_TEMPLATE),
        ("datasets", "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data/></xfa:datasets>"),
        ("postamble", "</xdp:xdp>"),
    ];
    write_pdf(&dynamic_form(&packets, false, false), "viewer-test-form-unsupported.pdf");
    write_pdf(&merge_source(), "viewer-test-merge-source.pdf");
    write_pdf(&attached_files(), "viewer-test-attached-files.pdf");
    write_pdf(&attached_files_open(), "viewer-test-attached-files-open.pdf");
    write_pdf_with_trailer(&removal(), " /Info 16 0 R", "viewer-test-removal.pdf");
    let removal: Vec<Vec<u8>> = removal().into_iter().map(String::into_bytes).collect();
    write_file(&xref_stream_bytes(&removal, " /Info 16 0 R"), "viewer-test-removal-xref-stream.pdf");
}

/// One page whose title is `title`, as objects 2-5 (page tree, page, contents, font) after the
/// caller's catalog; `page` adds entries to the page.
fn one_page(title: &'static str, page: &str) -> Vec<String> {
    let stream = content(&[(TITLE, 20.0, 72.0, 712.0, title)], "", Placement::Upright, 792.0);
    vec![
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F2 5 0 R >> >> /Contents 4 0 R{page} >>"
        ),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
    ]
}

/// An embedded file stream of `data`, with `params` (`/Size`, `/ModDate`) and `filter` added to
/// its dictionary.
fn embedded_file(data: &str, params: &str, filter: &str) -> String {
    format!(
        "<< /Type /EmbeddedFile{filter} /Params << {params} >> /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// The attached files document: six files in a two-level name tree (keys sorted as a name tree
/// wants, so upper case first), in an order other than by name:
/// - a leaf (6) with `Summary.txt` (a description, no size), `broken.bin` (its data claims
///   `/FlateDecode` but isn't, so it can't be decoded) and `budget.xlsx` (size, description and
///   date);
/// - a node (7) over a leaf (8) with `notes.txt`, named `Zoë's notes.txt` by its `/UF` (nothing
///   else), and two files named `report.pdf` under keys `report.pdf` and `report.pdf (2)`.
///
/// The page lists a file of its own (`/AF`), one file has related files (`/RF`) and the catalog
/// has a `/Collection`: none of them changes what's listed.
fn attached_files() -> Vec<String> {
    let budget = "year,amount\n".to_string() + &"2027,1000\n".repeat(205);
    let zoe = "<FEFF005A006F00EB002700730020006E006F007400650073002E007400780074>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 9 0 R >> /Collection << /Type /Collection >> >>"
            .to_string(),
    ];
    objects.extend(one_page("A document with attached files", " /AF [<< /Type /Filespec /F (page-level.txt) >>]"));
    objects.extend([
        // 6: the first leaf.
        "<< /Limits [(Summary.txt) (budget.xlsx)] /Names [(Summary.txt) 10 0 R (broken.bin) 11 0 R (budget.xlsx) 13 0 R] >>".to_string(),
        // 7: the node over the second leaf.
        "<< /Limits [(notes.txt) (report.pdf \\(2\\))] /Kids [8 0 R] >>".to_string(),
        // 8: the second leaf.
        "<< /Limits [(notes.txt) (report.pdf \\(2\\))] /Names [(notes.txt) 15 0 R (report.pdf) 16 0 R (report.pdf \\(2\\)) 18 0 R] >>".to_string(),
        // 9: the root.
        "<< /Kids [6 0 R 7 0 R] >>".to_string(),
        // 10: Summary.txt, without an embedded file's size.
        "<< /Type /Filespec /F (Summary.txt) /Desc (What the report found, in one page.) >>".to_string(),
        // 11, 12: broken.bin.
        "<< /Type /Filespec /F (broken.bin) /UF (broken.bin) /Desc (Its data can't be decoded.) /EF << /F 12 0 R >> >>".to_string(),
        embedded_file("this is not deflate data", "/Size 64", " /Filter /FlateDecode"),
        // 13, 14: budget.xlsx, with related files.
        "<< /Type /Filespec /F (budget.xlsx) /Desc (Next year's budget, for the meeting.) /EF << /F 14 0 R >> /RF << /F [(budget-old.xlsx) 12 0 R] >> >>".to_string(),
        embedded_file(&budget, &format!("/Size {} /ModDate (D:20261116140300+01'00')", budget.len()), ""),
        // 15: notes.txt.
        format!("<< /Type /Filespec /F (notes.txt) /UF {zoe} >>"),
        // 16, 17: the first report.pdf.
        "<< /Type /Filespec /F (report.pdf) /Desc (First draft) /EF << /F 17 0 R >> >>".to_string(),
        embedded_file("%PDF-1.7 draft", "/Size 14 /ModDate (D:20261101)", ""),
        // 18, 19: the second report.pdf.
        "<< /Type /Filespec /F (report.pdf) /Desc (Final) /EF << /F 19 0 R >> >>".to_string(),
        embedded_file("%PDF-1.7 final", "/Size 14 /ModDate (D:20261120)", ""),
    ]);
    objects
}

/// A one-page document with one attached file, `readme.txt`, that asks to open with its attached
/// files shown.
fn attached_files_open() -> Vec<String> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(readme.txt) 6 0 R] >> >> /PageMode /UseAttachments >>".to_string(),
    ];
    objects.extend(one_page("Opens with its attached files", ""));
    objects.extend([
        "<< /Type /Filespec /F (readme.txt) /EF << /F 7 0 R >> >>".to_string(),
        embedded_file("Read me first.", "/Size 14", ""),
    ]);
    objects
}

/// The document inserted into others: three pages, A (612 x 792) right under the root, then B
/// (400 x 500, a media box it inherits from its own node) and C (612 x 792) under a second node.
/// Every page inherits its font from the root. A's content stream is `/ASCIIHexDecode`-encoded
/// (copied as it is). A links to C directly and has a note (with its popup and appearance, naming A as `/P`), B
/// links to C by the named destination `chapter`, C links back to A with a GoTo action. The
/// outline: "Source one" (A), "Source chapter" (`chapter`, so C) with "Source two" (B) under it.
fn merge_source() -> Vec<String> {
    let a = content(&[(BODY, 11.0, 72.0, 712.0, "Merge source page one.")], "", Placement::Upright, 792.0);
    let b = content(&[(BODY, 11.0, 40.0, 440.0, "Merge source page two.")], "", Placement::Upright, 500.0);
    let c =
        content(&[(BODY, 11.0, 72.0, 700.0, "Merge source page three: the chapter.")], "", Placement::Upright, 792.0);
    let hex: String = a.bytes().map(|b| format!("{b:02X}")).collect::<String>() + ">";
    let stream = |s: &str| format!("<< /Length {} >>\nstream\n{s}endstream", s.len());
    vec![
        "<< /Type /Catalog /Pages 2 0 R /Names << /Dests << /Names [(chapter) [9 0 R /XYZ 72 712 0]] >> >> /Outlines 16 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 3 /MediaBox [0 0 612 792] /Resources << /Font << /F3 5 0 R >> >> >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Annots [10 0 R 11 0 R 12 0 R] >>".to_string(),
        "<< /Type /Pages /Parent 2 0 R /Kids [7 0 R 9 0 R] /Count 2 /MediaBox [0 0 400 500] >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
        format!("<< /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}\nendstream", hex.len() + 1),
        "<< /Type /Page /Parent 4 0 R /Contents 8 0 R /Annots [13 0 R] >>".to_string(),
        stream(&b),
        "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] /Contents 14 0 R /Annots [15 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [70 708 200 723] /Border [0 0 0] /Dest [9 0 R /XYZ 72 712 0] >>".to_string(),
        "<< /Type /Annot /Subtype /Text /Rect [300 700 320 720] /P 3 0 R /T (Bo) /Contents (A note on the merged page) /Name /Comment /C [1 0.8 0] /F 28 /Popup 12 0 R /AP << /N 20 0 R >> >>".to_string(),
        "<< /Type /Annot /Subtype /Popup /Rect [320 600 500 700] /Parent 11 0 R >>".to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [38 436 180 451] /Border [0 0 0] /Dest (chapter) >>".to_string(),
        stream(&c),
        "<< /Type /Annot /Subtype /Link /Rect [70 696 260 711] /Border [0 0 0] /A << /S /GoTo /D [3 0 R /Fit] >> >>".to_string(),
        "<< /Type /Outlines /First 17 0 R /Last 18 0 R /Count 3 >>".to_string(),
        "<< /Title (Source one) /Parent 16 0 R /Next 18 0 R /Dest [3 0 R /Fit] >>".to_string(),
        "<< /Title (Source chapter) /Parent 16 0 R /Prev 17 0 R /A << /S /GoTo /D (chapter) >> /First 19 0 R /Last 19 0 R /Count 1 >>".to_string(),
        "<< /Title (Source two) /Parent 18 0 R /Dest [7 0 R /Fit] >>".to_string(),
        note_appearance("1 0.8 0"),
    ]
}

/// The marker bytes of [`removal`]: each is in the file once, in what it names, so that the
/// tests can tell whether a saved file still holds it.
const REMOVAL_MARKERS: [&str; 4] =
    ["PAGE-MARKER-2b9e", "COMMENT-MARKER-5c1d", "FILE-MARKER-8a4f", "ORPHAN-MARKER-3e7a"];

/// The removal document: three pages (2 the page tree, 3 and 4 the fonts, 5-10 the pages and
/// their contents). Page 2's text holds the page marker; page 1 has a note (11) holding the
/// comment marker with its popup (12), and a link (13) to page 2, which the named destination
/// `gone` leads to too; the attached file `secret.txt` (14, 15) holds the file marker. Object 16
/// is `/Info`; object 17, which nothing names, holds the orphan marker.
fn removal() -> Vec<String> {
    let [page_marker, comment_marker, file_marker, orphan_marker] = REMOVAL_MARKERS;
    let pages = [
        content(&[(TITLE, 20.0, 72.0, 712.0, "Removal test, page one")], "", Placement::Upright, 792.0),
        content(&[(BODY, 11.0, 72.0, 712.0, page_marker)], "", Placement::Upright, 792.0),
        content(&[(BODY, 11.0, 72.0, 712.0, "Removal test, page three")], "", Placement::Upright, 792.0),
    ];
    let fonts = "/Resources << /Font << /F2 3 0 R /F3 4 0 R >> >>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Names << /Dests << /Names [(gone) [7 0 R /Fit]] >> /EmbeddedFiles << /Names [(secret.txt) 14 0 R] >> >> >>".to_string(),
        "<< /Type /Pages /Kids [5 0 R 7 0 R 9 0 R] /Count 3 >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    for (i, page) in pages.iter().enumerate() {
        let annots = if i == 0 { " /Annots [11 0 R 12 0 R 13 0 R]" } else { "" };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {fonts} /Contents {} 0 R{annots} >>",
            6 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{page}endstream", page.len()));
    }
    objects.extend([
        format!("<< /Type /Annot /Subtype /Text /Rect [300 700 320 720] /P 5 0 R /T (Ann) /Contents ({comment_marker}) /Name /Comment /C [1 0.8 0] /F 28 /Popup 12 0 R >>"),
        "<< /Type /Annot /Subtype /Popup /Rect [320 600 500 700] /Parent 11 0 R >>".to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [70 600 200 615] /Border [0 0 0] /Dest [7 0 R /Fit] >>".to_string(),
        "<< /Type /Filespec /F (secret.txt) /UF (secret.txt) /EF << /F 15 0 R >> >>".to_string(),
        embedded_file(file_marker, &format!("/Size {}", file_marker.len()), ""),
        "<< /Title (Removal test) /Producer (make_fixture) >>".to_string(),
        format!("<< /Leftover ({orphan_marker}) >>"),
    ]);
    objects
}

/// The xref stream document: two pages, the first upright with a link to the second and a note,
/// the second turned by a `/Rotate 90` it inherits from its own page tree node. Every
/// dictionary is compressed in one object stream (12); only the streams (the pages' contents,
/// the note's appearance 13, the object stream and the xref stream 14) are plain objects. `/Info` and `/ID` are in the xref
/// stream's dictionary, as its trailer.
fn xref_stream() -> Vec<u8> {
    let page1 = content(
        &[(BODY, 11.0, 72.0, 712.0, "Compressed objects, page one."), (BODY, 11.0, 72.0, 680.0, "To the turned page.")],
        "",
        Placement::Upright,
        792.0,
    );
    let page2 =
        content(&[(BODY, 11.0, 72.0, 540.0, "The turned page inherits its rotation.")], "", Placement::Sideways, 612.0);
    // Objects 1-6 and 9-11, in the object stream.
    let compressed: [(usize, &str); 9] = [
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 612 792] /Resources << /Font << /F3 5 0 R >> >> >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R /Annots [9 0 R 10 0 R] >>"),
        (4, "<< /Type /Pages /Parent 2 0 R /Kids [6 0 R] /Count 1 /Rotate 90 >>"),
        (5, "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"),
        (6, "<< /Type /Page /Parent 4 0 R /Contents 8 0 R >>"),
        (9, "<< /Type /Annot /Subtype /Link /Rect [70 676 190 692] /Border [0 0 0] /Dest [6 0 R /Fit] >>"),
        (
            10,
            "<< /Type /Annot /Subtype /Text /Rect [300 700 320 720] /T (Anna) /Contents (A note on page one) /Name /Comment /C [0 0.4 1] /F 28 /AP << /N 13 0 R >> >>",
        ),
        (11, "<< /Title (Xref stream fixture) >>"),
    ];
    let mut header = String::new();
    let mut body = String::new();
    for (n, dict) in compressed {
        write!(header, "{n} {} ", body.len()).unwrap();
        body.push_str(dict);
        body.push('\n');
    }
    let objstm_data = format!("{header}\n{body}");

    let mut pdf: Vec<u8> = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = [0usize; 15];
    let mut plain = |pdf: &mut Vec<u8>, n: usize, obj: String| {
        offsets[n] = pdf.len();
        pdf.extend_from_slice(format!("{n} 0 obj\n{obj}\nendobj\n").as_bytes());
    };
    plain(&mut pdf, 7, format!("<< /Length {} >>\nstream\n{page1}endstream", page1.len()));
    plain(&mut pdf, 8, format!("<< /Length {} >>\nstream\n{page2}endstream", page2.len()));
    plain(&mut pdf, 13, note_appearance("0 0.4 1"));
    plain(
        &mut pdf,
        12,
        format!(
            "<< /Type /ObjStm /N {} /First {} /Length {} >>\nstream\n{objstm_data}\nendstream",
            compressed.len(),
            header.len() + 1,
            objstm_data.len()
        ),
    );
    let xref_at = pdf.len();
    // Entries: type, field 2 (offset, or object stream number), field 3 (generation, or index).
    let mut data = Vec::new();
    for (n, &offset) in offsets.iter().enumerate() {
        let (kind, f2, f3) = match compressed.iter().position(|(m, _)| *m == n) {
            Some(index) => (2u8, 12usize, index),
            None if n == 0 => (0, 0, 65535),
            None if n == 14 => (1, xref_at, 0),
            None => (1, offset, 0),
        };
        data.push(kind);
        data.extend_from_slice(&(f2 as u32).to_be_bytes());
        data.extend_from_slice(&(f3 as u16).to_be_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "14 0 obj\n<< /Type /XRef /Size 15 /W [1 4 2] /Root 1 0 R /Info 11 0 R /ID [<5061677572757320504446> <5061677572757320504446>] /Length {} >>\nstream\n",
            data.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(&data);
    pdf.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());
    pdf
}

/// A note's appearance: a 20 x 20 square filled with color `rgb` (as the comments fixture draws
/// its notes).
fn note_appearance(rgb: &str) -> String {
    let data = format!("{rgb} rg 0 0 20 20 re f");
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length {} >>\nstream\n{data}\nendstream",
        data.len() + 1
    )
}

/// A one-page document whose one-entry outline it asks to show when it opens.
fn outline_open() -> Vec<String> {
    let stream = content(&[(TITLE, 20.0, 72.0, 712.0, "Opens with its outline")], "", Placement::Upright, 792.0);
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /PageMode /UseOutlines >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F2 5 0 R >> >> /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    objects.extend(outline_objects(
        &[entry("Opens with its outline", Some("/Dest [3 0 R /Fit]"), false, &[])],
        6,
        &|d: &str| d.to_string(),
    ));
    objects
}

/// `s` with `{p1}`, `{p2}`... standing for `pages`' references.
fn with_page_refs(s: &str, pages: &[String]) -> String {
    pages.iter().enumerate().fold(s.to_string(), |s, (i, page)| s.replace(&format!("{{p{}}}", i + 1), page))
}

/// The comments document's pages: their words (under the comments, see [`ANNOTATIONS`]), their
/// size as they show, and how their own space is placed.
fn comment_pages() -> Vec<(Vec<Line>, [f32; 2], Placement)> {
    vec![
        (
            vec![
                (TITLE, 20.0, 72.0, 712.0, "Comments"),
                (BODY, 11.0, 72.0, 680.0, "A note with a reply sits to the right of this line."),
                (BODY, 11.0, 72.0, 650.0, "This paragraph has a highlight that runs from the end of this line"),
                (BODY, 11.0, 72.0, 634.0, "over the start of the next one, with a comment on it."),
                (BODY, 11.0, 72.0, 610.0, "An underlined phrase and a struck-out phrase, each with a comment."),
                (BODY, 11.0, 72.0, 590.0, "A plain highlight without text is only colour."),
                (
                    BODY,
                    11.0,
                    72.0,
                    530.0,
                    "Above: a note by Zoe in several lines, one without an author, and a hidden one.",
                ),
                (BODY, 11.0, 72.0, 500.0, "A link to page 2, with a comment drawn over its middle."),
                (BODY, 11.0, 72.0, 480.0, "A comment, with a link to page 3 drawn over its middle."),
                (BODY, 11.0, 72.0, 455.0, "Below: a text box without replies, and one with a reply."),
                (BODY, 11.0, 72.0, 395.0, "A highlight grouped with the note to its right."),
                // Inside the red circle (see `CIRCLE`), page: selectable, no comment.
                (BODY, 11.0, 72.0, 340.0, "A red circle goes around these two lines,"),
                (BODY, 11.0, 72.0, 326.0, "with a comment on the circle only."),
                (BODY, 11.0, 72.0, 262.0, "Above: an ink stroke with a comment. Below: a filled square with one."),
                (BODY, 11.0, 72.0, 180.0, "Right of the square: an attached file with a comment, and one without."),
                (BODY, 11.0, 72.0, 150.0, "Below: a stamp with a comment. Right: a caret, and a word replaced."),
                (BODY, 11.0, 250.0, 120.0, "A caret:"),
                (BODY, 11.0, 250.0, 100.0, "In room twelve."),
            ],
            [612.0, 792.0],
            Placement::Upright,
        ),
        (
            vec![
                (BODY, 11.0, 72.0, 500.0, "A highlight on a page turned sideways."),
                // Plain text to mark on a turned page.
                (BODY, 11.0, 72.0, 460.0, "Plain words on the turned page, to mark."),
            ],
            [792.0, 612.0],
            Placement::Sideways,
        ),
        // Plain text to mark: two paragraphs, the first over a line break.
        (
            vec![
                (BODY, 11.0, 72.0, 712.0, "Page 3 is here to make the document longer."),
                (BODY, 11.0, 72.0, 680.0, "The first paragraph to mark runs over the end of this line"),
                (BODY, 11.0, 72.0, 666.0, "and on to the next one, where it ends."),
                (BODY, 11.0, 72.0, 640.0, "The second paragraph to mark is one line."),
            ],
            [612.0, 792.0],
            Placement::Upright,
        ),
        filler_page("Page 4 is here to make the document longer."),
        filler_page("Page 5 is here to make the document longer."),
        filler_page("Page 6 is here to make the document longer."),
    ]
}

/// A page of the comments document with one line, `text`, there to make the document long and
/// so put the comments far from the view.
fn filler_page(text: &'static str) -> (Vec<Line>, [f32; 2], Placement) {
    (vec![(BODY, 11.0, 72.0, 712.0, text)], [612.0, 792.0], Placement::Upright)
}

/// An annotation of the comments document, a comment as Acrobat writes one or a link: its page
/// (0-based), its `/Subtype`, its `/Rect` and `/QuadPoints` (one rectangle per line, none for the
/// `/Rect` alone; PDF points, as the page shows), further entries (`{aN}` stands for annotation
/// N's reference, `{pN}` for page N's, `{fN}` for embedded file N's in [`EMBEDDED_FILES`]),
/// and its appearance: content drawn from the rect's
/// bottom-left in a form as large as the rect, or none to have one drawn for its kind over its
/// quads (see [`text_mark`]; nothing for a link, which has no quads).
struct FixtureAnnotation {
    page: usize,
    subtype: &'static str,
    rect: [f32; 4],
    quads: &'static [[f32; 4]],
    entries: &'static str,
    appearance: &'static str,
}

/// On page 1: a note with text by Anna, near the right edge (no room for its card on its right),
/// and a reply to it as Acrobat writes one (its own
/// appearance, no hidden flag, `/F 28`: Print, NoZoom and NoRotate), placed apart from the note
/// so it would show if it were drawn; a highlight with a long text over the end of one line
/// and the start of the next; an underline with text (rich text too: `/RC`) and a strike-out
/// with text; a highlight without any; a note by Zoë (her name in UTF-16) in five lines, with
/// only a creation date; a note without an author; and a hidden note. Then a link with a
/// highlight with text drawn over its middle, and a highlight with text with a link drawn over
/// its middle. On page 2, turned
/// sideways: a highlight with text. Back on page 1: Anna's answer to Ben's reply, and three
/// review states of her note (see [`REJECTED_BY_ZOE`]); a text box without replies and one with
/// a reply; a highlight heading a group with a note; three drawings with text that react
/// only near their stroke: a red circle around a paragraph, an ink stroke and a filled square;
/// two file attachments: one with a name, a size and a text, one with just a name; a
/// stamp, a caret and a "Replace text" mark (a caret heading a group with a strike-out over a
/// word, as Acrobat writes one), each with text; and a dimension line with leader lines (`/LL`,
/// `/LLE` and `/LLO`). Last, the popup of Anna's note.
const ANNOTATIONS: [FixtureAnnotation; 34] = [
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [500.0, 674.0, 520.0, 694.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116140300+01'00') /Contents (Please check this sentence.) /Name /Comment /C [1 0.8 0] /F 28 /Popup {a33}",
        appearance: "1 0.8 0 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [540.0, 674.0, 560.0, 694.0],
        quads: &[],
        entries: "/IRT {a0} /T (Ben) /M (D:20261116150000+01'00') /Contents (Checked, it reads well.) /Name /Comment /C [0 0.4 1] /F 28",
        appearance: "0 0.4 1 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Highlight",
        rect: [72.0, 631.0, 356.0, 659.0],
        quads: &[[166.0, 647.0, 356.0, 659.0], [72.0, 631.0, 130.0, 643.0]],
        entries: LONG_TEXT,
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Underline",
        rect: [88.0, 607.0, 167.0, 619.0],
        quads: &[[88.0, 607.0, 167.0, 619.0]],
        entries: "/T (Anna) /M (D:20261116141000+01'00') /Contents (Is this the right word?) /RC (<body><p>Is this the <b>right</b> word?</p></body>) /C [0 0.5 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "StrikeOut",
        rect: [195.0, 607.0, 275.0, 619.0],
        quads: &[[195.0, 607.0, 275.0, 619.0]],
        entries: "/T (Ben) /M (D:20261116151500+01'00') /Contents (Delete this phrase.) /C [0.8 0 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Highlight",
        rect: [82.0, 587.0, 148.0, 599.0],
        quads: &[[82.0, 587.0, 148.0, 599.0]],
        entries: "/T (Anna) /M (D:20261116141500+01'00') /C [1 0.9 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [72.0, 548.0, 92.0, 568.0],
        quads: &[],
        entries: "/T <FEFF005A006F00EB> /CreationDate (D:20261115093000Z) /Contents (First, the numbers on page 2.\\rSecond, the chart.\\r\\nThird, the summary.\\nFourth, the appendix.\\rFifth, the references.) /Name /Comment /F 28",
        appearance: "0.2 0.7 0.3 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [110.0, 548.0, 130.0, 568.0],
        quads: &[],
        entries: "/M (D:20261114) /Contents (Nobody signed this one.) /Name /Comment /F 28",
        appearance: "0.6 0.6 0.6 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [150.0, 548.0, 170.0, 568.0],
        quads: &[],
        entries: "/T (Anna) /Contents (Hidden away.) /Name /Comment /F 30",
        appearance: "1 0 0 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 1,
        subtype: "Highlight",
        rect: [82.0, 497.0, 123.0, 509.0],
        quads: &[[82.0, 497.0, 123.0, 509.0]],
        entries: "/T (Anna) /M (D:20261116142000+01'00') /Contents (Sideways, and still here.) /C [1 0.9 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Link",
        rect: [72.0, 497.0, 330.0, 509.0],
        quads: &[],
        entries: "/Border [0 0 0] /Dest [{p2} /Fit]",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Highlight",
        rect: [150.0, 497.0, 250.0, 509.0],
        quads: &[[150.0, 497.0, 250.0, 509.0]],
        entries: "/T (Ben) /M (D:20261116152000+01'00') /Contents (Drawn over the link.) /C [1 0.9 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Highlight",
        rect: [72.0, 477.0, 330.0, 489.0],
        quads: &[[72.0, 477.0, 330.0, 489.0]],
        entries: "/T (Anna) /M (D:20261116152500+01'00') /Contents (Under the link.) /C [1 0.9 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Link",
        rect: [150.0, 477.0, 250.0, 489.0],
        quads: &[],
        entries: "/Border [0 0 0] /Dest [{p3} /Fit]",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [540.0, 674.0, 560.0, 694.0],
        quads: &[],
        entries: "/IRT {a1} /T (Anna) /M (D:20261116151000+01'00') /Contents (Thank you, then it stays.) /Name /Comment /C [1 0.8 0] /F 28",
        appearance: "1 0.8 0 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [500.0, 674.0, 520.0, 694.0],
        quads: &[],
        entries: REJECTED_BY_ZOE,
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [500.0, 674.0, 520.0, 694.0],
        quads: &[],
        entries: ACCEPTED_BY_BEN,
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [500.0, 674.0, 520.0, 694.0],
        quads: &[],
        entries: NONE_BY_ZOE,
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "FreeText",
        rect: [72.0, 415.0, 192.0, 440.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116160500+01'00') /Contents (Words written onto the page.) /DA (0 g /Helv 10 Tf) /F 4",
        appearance: TEXT_BOX,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "FreeText",
        rect: [210.0, 415.0, 330.0, 440.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116161000+01'00') /Contents (More words on the page.) /DA (0 g /Helv 10 Tf) /F 4",
        appearance: TEXT_BOX,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [335.0, 420.0, 355.0, 440.0],
        quads: &[],
        entries: "/IRT {a19} /T (Anna) /M (D:20261116161500+01'00') /Contents (A reply to the text box.) /Name /Comment /F 28",
        appearance: "0 0.4 1 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Highlight",
        rect: [72.0, 392.0, 161.0, 404.0],
        quads: &[[72.0, 392.0, 161.0, 404.0]],
        entries: "/T (Anna) /M (D:20261116162000+01'00') /Contents (The highlight and the note are one comment.) /C [1 0.9 0] /F 4",
        appearance: "",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Text",
        rect: [300.0, 388.0, 320.0, 408.0],
        quads: &[],
        entries: "/IRT {a21} /RT /Group /T (Anna) /M (D:20261116162000+01'00') /Contents (The note's own text.) /Name /Comment /F 28",
        appearance: "0.5 0.3 0.9 rg 0 0 20 20 re f",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Circle",
        rect: [12.0, 314.0, 372.0, 358.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116163000+01'00') /Contents (Is this paragraph needed?) /C [1 0 0] /BS << /W 1.5 >> /F 4",
        appearance: CIRCLE,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Ink",
        rect: [70.0, 278.0, 224.0, 302.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116163500+01'00') /Contents (Drawn with a pen.) /InkList [[72 290 102 300 132 280 162 300 192 280 222 290]] /C [0 0 0.8] /BS << /W 2 >> /F 4",
        appearance: "0 0 0.8 RG 2 w 1 J 1 j 2 12 m 32 22 l 62 2 l 92 22 l 122 2 l 152 12 l S",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Square",
        rect: [72.0, 200.0, 132.0, 250.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116164000+01'00') /Contents (A filled square.) /IC [0.7 0.85 1] /C [0 0 0.6] /BS << /W 1 >> /F 4",
        appearance: "0.7 0.85 1 rg 0 0 0.6 RG 1 w 0.5 0.5 59 49 re B",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "FileAttachment",
        rect: [160.0, 215.0, 176.0, 235.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116164500+01'00') /Contents (Next year's budget, for the meeting.) /Name /Paperclip \
/FS << /Type /Filespec /F (budget.xlsx) /UF (budget.xlsx) /EF << /F {f0} >> >> /F 28",
        appearance: ATTACHMENT,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "FileAttachment",
        rect: [200.0, 215.0, 216.0, 235.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116165000+01'00') /Name /Paperclip /FS << /Type /Filespec /F (notes.txt) /EF << /F {f1} >> >> /F 28",
        appearance: ATTACHMENT,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Stamp",
        rect: [72.0, 95.0, 172.0, 135.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116165500+01'00') /Name /Approved /Contents (Approved for print.) /F 4",
        appearance: "0.9 1 0.9 rg 0 0.5 0 RG 2 w 1 1 98 38 re B",
    },
    FixtureAnnotation {
        page: 0,
        subtype: "Caret",
        rect: [287.0, 114.0, 297.0, 126.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116170000+01'00') /Contents (Something goes in here.) /Sy /P /F 4",
        appearance: CARET,
    },
    // "In room twelve.": the caret after "twelve" (x 288..317) holds the new word, the strike-out
    // through it is grouped under the caret.
    FixtureAnnotation {
        page: 0,
        subtype: "Caret",
        rect: [314.0, 88.0, 324.0, 98.0],
        quads: &[],
        entries: "/T (Anna) /M (D:20261116170500+01'00') /Contents (fourteen) /F 4",
        appearance: CARET,
    },
    FixtureAnnotation {
        page: 0,
        subtype: "StrikeOut",
        rect: [287.0, 97.0, 318.0, 109.0],
        quads: &[[287.5, 97.0, 317.5, 109.0]],
        entries: "/IRT {a30} /RT /Group /T (Anna) /M (D:20261116170500+01'00') /F 4",
        appearance: "",
    },
    // A dimension line below the stamp: `/L` sits at y = 40, positive `/LL 24` with `/LLO 6` and
    // `/LLE 6` puts the drawn line at y = 70 and its two leader lines from y = 46 to y = 76.
    FixtureAnnotation {
        page: 0,
        subtype: "Line",
        rect: [70.0, 44.0, 194.0, 78.0],
        quads: &[],
        entries: "/T (Ben) /M (D:20261116171000+01'00') /Contents (120 pt wide.) /L [72 40 192 40] /LL 24 /LLE 6 /LLO 6 /IT /LineDimension /C [0 0.4 0.4] /BS << /W 1.5 >> /F 4",
        appearance: DIMENSION_LINE,
    },
    // Anna's note's popup, last so that no other annotation's place moves; it draws nothing.
    FixtureAnnotation {
        page: 0,
        subtype: "Popup",
        rect: [380.0, 600.0, 560.0, 670.0],
        quads: &[],
        entries: "/Parent {a0} /Open false /F 28",
        appearance: " ",
    },
];

/// The dimension line's appearance in its 124 x 34 rect (origin at 70, 44): the offset line at
/// y = 26 (PDF 70) and the two leader lines from y = 2 to 32 (PDF 46..76) at x = 2 and 122.
const DIMENSION_LINE: &str = "0 0.4 0.4 RG 1.5 w 2 26 m 122 26 l 2 2 m 2 32 l 122 2 m 122 32 l S";

/// A caret's appearance: a blue wedge pointing up, as wide and tall as its rect (10 x 10 or 12).
const CARET: &str = "0 0 0.8 rg 0 0 m 5 10 l 10 0 l f";

/// The files the attachments carry: the entries of each one's stream dictionary, and its data
/// (which the viewer never reads). The budget says how large it is; the notes don't.
const EMBEDDED_FILES: [(&str, &str); 2] = [
    (
        "/Subtype /application#2Fvnd.openxmlformats-officedocument.spreadsheetml.sheet /Params << /Size 12345 >>",
        "Not a spreadsheet.",
    ),
    ("", "Notes."),
];

/// An attachment's appearance: a gray paper with a darker edge.
const ATTACHMENT: &str = "0.85 g 0.3 G 1 w 2.5 0.5 11 19 re B";

/// The red circle's appearance: an ellipse 1.5 points wide inside its 360 x 44 rect, in four
/// Bézier curves.
const CIRCLE: &str = "1 0 0 RG 1.5 w 359.25 22 m 359.25 33.74 279 43.25 180 43.25 c 81 43.25 0.75 33.74 0.75 22 c \
0.75 10.26 81 0.75 180 0.75 c 279 0.75 359.25 10.26 359.25 22 c S";

/// The review states of Anna's note, as Acrobat writes them (hidden replies, each saying what
/// it set): Zoë rejects it, Ben accepts it, then Zoë takes hers back (`None`).
const REJECTED_BY_ZOE: &str = "/IRT {a0} /T <FEFF005A006F00EB> /M (D:20261116153000+01'00') /State (Rejected) /StateModel (Review) /Contents (Rejected set by Zoe) /F 30";
const ACCEPTED_BY_BEN: &str = "/IRT {a0} /T (Ben) /M (D:20261116154000+01'00') /State (Accepted) /StateModel (Review) /Contents (Accepted set by Ben) /F 30";
const NONE_BY_ZOE: &str = "/IRT {a0} /T <FEFF005A006F00EB> /M (D:20261116160000+01'00') /State (None) /StateModel (Review) /Contents (None set by Zoe) /F 30";

/// A text box's appearance: a pale box with a border (its words aren't drawn, so the page's
/// text stays as it is).
const TEXT_BOX: &str = "0.95 g 0 0 120 25 re f 0 G 0.5 w 0.25 0.25 119.5 24.5 re S";

/// The two-line highlight's entries: by Ben, its text longer than a tooltip shows.
const LONG_TEXT: &str = "/T (Ben) /M (D:20261116143000+01'00') /C [1 0.9 0] /F 4 /Contents (This highlight runs over two \
lines, and so does its text, which goes on for a good while longer than any tooltip should show: it explains at length why \
the sentence matters, what the reviewer thinks of it, how it could read better, and what else in the document says the same \
thing in other words, so that whoever reads it next has everything in one place. The end.)";

/// The appearance drawn for a text mark of `subtype` over `quads` (in its form's space): a
/// highlight's color multiplied with the page's, an underline's line under the words, a
/// strike-out's through them.
fn text_mark(subtype: &str, quads: &[[f32; 4]]) -> String {
    let mut s = String::new();
    for [x0, y0, x1, y1] in quads {
        match subtype {
            "Highlight" => writeln!(s, "/GS0 gs 1 0.9 0 rg {x0} {y0} {} {} re f", x1 - x0, y1 - y0).unwrap(),
            "Underline" => writeln!(s, "0 0.5 0 RG 1 w {x0} {} m {x1} {} l S", y0 + 1.5, y0 + 1.5).unwrap(),
            "StrikeOut" => {
                writeln!(s, "0.8 0 0 RG 1 w {x0} {} m {x1} {} l S", (y0 + y1) / 2.0, (y0 + y1) / 2.0).unwrap()
            }
            other => panic!("no appearance for a {other}"),
        }
    }
    s
}

/// The comments document: [`comment_pages`] with [`ANNOTATIONS`] on them, and an outline whose one
/// entry leads to page 1.
fn comments() -> Vec<String> {
    let pages = comment_pages();
    // Objects: 1 catalog, 2 page tree, 3-4 fonts, then a page and its content per page, then
    // each annotation and its appearance, then the embedded files, then the outline's root and
    // entry.
    let page_ref = |i: usize| format!("{} 0 R", 5 + 2 * i);
    let first = 5 + 2 * pages.len();
    let annot = |k: usize| format!("{} 0 R", first + 2 * k);
    let file = |n: usize| format!("{} 0 R", first + 2 * ANNOTATIONS.len() + n);
    let outline = first + 2 * ANNOTATIONS.len() + EMBEDDED_FILES.len();
    assert!(ANNOTATIONS.iter().all(|c| c.page < pages.len()), "every annotation is on a page");
    let kids: Vec<String> = (0..pages.len()).map(page_ref).collect();
    let with_pages = |s: &str| with_page_refs(s, &kids);
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /Outlines {outline} 0 R >>"),
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    for (i, (lines, size, placement)) in pages.iter().enumerate() {
        let annots: Vec<String> = (0..ANNOTATIONS.len()).filter(|&k| ANNOTATIONS[k].page == i).map(annot).collect();
        let stream = content(lines, "", *placement, size[1]);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << /Font << /F2 3 0 R /F3 4 0 R >> >> /Contents {} 0 R /Annots [{}] >>",
            placement.boxes(*size),
            6 + 2 * i,
            annots.join(" ")
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
    }
    for (k, c) in ANNOTATIONS.iter().enumerate() {
        let (_, size, placement) = &pages[c.page];
        let [x0, y0, x1, y1] = placement.rect(c.rect, size[1]);
        let mut entries = with_pages(c.entries);
        let refs = (0..ANNOTATIONS.len())
            .map(|j| (format!("{{a{j}}}"), annot(j)))
            .chain((0..EMBEDDED_FILES.len()).map(|n| (format!("{{f{n}}}"), file(n))));
        for (placeholder, reference) in refs {
            entries = entries.replace(&placeholder, &reference);
        }
        // The quads in the page's own space; each one's corners as Acrobat writes them (see
        // `main`), and relative to the rect for the appearance.
        let quads: Vec<[f32; 4]> = c.quads.iter().map(|&q| placement.rect(q, size[1])).collect();
        if !quads.is_empty() {
            let points: Vec<String> =
                quads.iter().map(|[a, b, c, d]| format!("{a} {d} {c} {d} {a} {b} {c} {b}")).collect();
            write!(entries, " /QuadPoints [{}]", points.join(" ")).unwrap();
        }
        let appearance = if c.appearance.is_empty() {
            text_mark(c.subtype, &quads.iter().map(|[a, b, c, d]| [a - x0, b - y0, c - x0, d - y0]).collect::<Vec<_>>())
        } else {
            c.appearance.to_string()
        };
        objects.push(format!(
            "<< /Type /Annot /Subtype /{} /Rect [{x0} {y0} {x1} {y1}] /P {} {entries} /AP << /N {} 0 R >> >>",
            c.subtype,
            page_ref(c.page),
            first + 2 * k + 1
        ));
        objects.push(format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 {} {}] /Resources << /ExtGState << /GS0 << /BM /Multiply >> >> >> /Length {} >>\nstream\n{}\nendstream",
            x1 - x0,
            y1 - y0,
            appearance.len() + 1,
            appearance
        ));
    }
    for (dict, data) in EMBEDDED_FILES {
        objects.push(format!("<< /Type /EmbeddedFile {dict} /Length {} >>\nstream\n{data}\nendstream", data.len() + 1));
    }
    assert_eq!(objects.len() + 1, outline);
    objects.extend(outline_objects(&[entry("Comments", Some("/Dest [{p1} /Fit]"), false, &[])], outline, &with_pages));
    objects
}

/// Writes `objects` (object 1 the catalog) as `fixtures/{name}`.
fn write_pdf(objects: &[String], name: &str) {
    write_pdf_with_trailer(objects, "", name);
}

/// [`write_pdf`], with `trailer` added to the trailer's entries.
fn write_pdf_with_trailer(objects: &[String], trailer: &str, name: &str) {
    let objects: Vec<Vec<u8>> = objects.iter().map(|o| o.clone().into_bytes()).collect();
    write_file(&pdf_bytes(&objects, trailer), name);
}

/// A PDF of `objects` (object 1 the catalog), with `trailer` added to its trailer's entries.
fn pdf_bytes(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let mut s = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for off in offsets {
        writeln!(s, "{off:010} 00000 n ").unwrap();
    }
    write!(s, "trailer\n<< /Size {} /Root 1 0 R{trailer} >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).unwrap();
    pdf.extend_from_slice(s.as_bytes());
    pdf
}

/// [`pdf_bytes`], but PDF 1.5 with an xref stream (object `objects.len() + 2`) and every
/// object that isn't a stream in one uncompressed object stream (object `objects.len() + 1`).
fn xref_stream_bytes(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let is_stream = |o: &[u8]| o.windows(8).any(|w| w == b"\nstream\n");
    let (objstm, xref_obj) = (objects.len() + 1, objects.len() + 2);
    let mut header = String::new();
    let mut body = Vec::new();
    // Each object's entry: type, field 2 (offset, or object stream number), field 3 (index).
    let mut entries = vec![(0u8, 0usize, 65535usize)];
    let mut pdf = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut n_packed = 0;
    for (i, o) in objects.iter().enumerate() {
        if is_stream(o) {
            entries.push((1, pdf.len(), 0));
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(o);
            pdf.extend_from_slice(b"\nendobj\n");
        } else {
            write!(header, "{} {} ", i + 1, body.len()).unwrap();
            body.extend_from_slice(o);
            body.push(b'\n');
            entries.push((2, objstm, n_packed));
            n_packed += 1;
        }
    }
    let data = [format!("{header}\n").as_bytes(), &body].concat();
    entries.push((1, pdf.len(), 0));
    pdf.extend_from_slice(
        format!(
            "{objstm} 0 obj\n<< /Type /ObjStm /N {n_packed} /First {} /Length {} >>\nstream\n",
            header.len() + 1,
            data.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(&data);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
    let xref_at = pdf.len();
    entries.push((1, xref_at, 0));
    let mut xref = Vec::new();
    for (kind, field2, field3) in entries {
        xref.push(kind);
        xref.extend_from_slice(&(field2 as u32).to_be_bytes());
        xref.extend_from_slice(&(field3 as u16).to_be_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "{xref_obj} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root 1 0 R{trailer} /Length {} >>\nstream\n",
            xref_obj + 1,
            xref.len()
        )
        .as_bytes(),
    );
    pdf.extend_from_slice(&xref);
    pdf.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());
    pdf
}

/// Writes `bytes` as `fixtures/{name}`.
fn write_file(bytes: &[u8], name: &str) {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name);
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, bytes).unwrap();
    println!("wrote {}", out.display());
}

/// The read-only documents' objects 3-8: two pages, the second turned sideways by `/Rotate 90`,
/// with the first page's annotations `annots` (`""` for none, else ` /Annots [...]`). Objects 1
/// (the catalog) and 2 (the page tree, kids 4 and 6) are the caller's; 3 and 8 are the fonts,
/// 4-7 the pages and their contents.
fn two_pages(title: &'static str, annots: &str) -> Vec<String> {
    let page1 = content(
        &[(TITLE, 20.0, 72.0, 712.0, title), (BODY, 11.0, 72.0, 680.0, "The first of two pages.")],
        "",
        Placement::Upright,
        792.0,
    );
    let page2 =
        content(&[(BODY, 11.0, 72.0, 540.0, "The second page, turned sideways.")], "", Placement::Sideways, 612.0);
    let fonts = "/Resources << /Font << /F2 3 0 R /F3 8 0 R >> >>";
    vec![
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {fonts} /Contents 5 0 R{annots} >>"),
        format!("<< /Length {} >>\nstream\n{page1}endstream", page1.len()),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate 90 {fonts} /Contents 7 0 R >>"),
        format!("<< /Length {} >>\nstream\n{page2}endstream", page2.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
    ]
}

/// A signed document: a signature field (10, its own widget, on page 1) whose value is signature
/// 9. `docmdp` makes it a certifying signature allowing changes of that level (`/P`: 1 none,
/// 2 forms, 3 forms and comments), named by the catalog's `/Perms /DocMDP`; `None` an approval
/// signature. The document carries one attached file, `terms.txt` (11, 12).
fn signed(docmdp: Option<u8>) -> Vec<String> {
    let (title, perms, reference) = match docmdp {
        Some(p) => (
            match p {
                1 => "Certified, no changes",
                2 => "Certified, forms allowed",
                _ => "Certified, comments allowed",
            },
            " /Perms << /DocMDP 9 0 R >>",
            docmdp_reference(p),
        ),
        None => ("Signed for approval", "", String::new()),
    };
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] /SigFlags 3 >>{perms} /Names << /EmbeddedFiles << /Names [(terms.txt) 11 0 R] >> >> >>"
        ),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string(),
    ];
    objects.extend(two_pages(title, " /Annots [10 0 R]"));
    objects.push(signature_dict(
        "adbe.pkcs7.detached",
        &format!(" /M (D:20261214103000+01'00') /Reason (Agreed) /Location (Bonn){reference}"),
    ));
    objects.push(
        "<< /FT /Sig /T (Signature1) /V 9 0 R /Type /Annot /Subtype /Widget /Rect [0 0 0 0] /F 132 /P 4 0 R >>"
            .to_string(),
    );
    // 11, 12: the attached file terms.txt.
    objects.push("<< /Type /Filespec /F (terms.txt) /EF << /F 12 0 R >> >>".to_string());
    objects.push(embedded_file("Signed as agreed.", "/Size 17", ""));
    objects
}

/// A certifying signature's `/Reference` entry, allowing changes of level `p`.
fn docmdp_reference(p: u8) -> String {
    format!(
        " /Reference [<< /Type /SigRef /TransformMethod /DocMDP /TransformParams << /Type /TransformParams /P {p} /V /1.2 >> >>]"
    )
}

/// What `fixtures/test-root.pem` says before the certificate.
const TEST_ROOT_NOTE: &str = "\
TEST ONLY: the test root's certificate, written by pdfcore/examples/make_fixture.rs.
Never trust it but in a test: its private key is public.

";

/// A document signed by "Test Signer Issued" in field `First` (10, on page 1), whose certificate an
/// intermediate under the test root issued; and that one signed by "Test Signer RSA" too, an hour
/// later, in field `Second` (12, on page 2).
fn signed_issued() -> [Vec<u8>; 2] {
    let catalog =
        |fields: &str| format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] /SigFlags 3 >> >>");
    let mut objects = vec![catalog("10 0 R"), "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string()];
    objects.extend(two_pages("Signed with an issued certificate", " /Annots [10 0 R]"));
    let page2 = objects[5].strip_suffix(" >>").unwrap().to_string() + " /Annots [12 0 R] >>";
    objects.push(signature_dict("adbe.pkcs7.detached", ""));
    objects.push(
        "<< /FT /Sig /T (First) /V 9 0 R /Type /Annot /Subtype /Widget /Rect [72 560 272 610] /F 4 /P 4 0 R >>"
            .to_string(),
    );
    let mut once = pdf_bytes(&as_bytes(&objects), "");
    let issued = Cms {
        certificate: Some(Cert::issued().make()),
        carried: vec![Cert::intermediate().make()],
        ..Cms::new(Signer::Ec, test_signing::Digest::Sha256)
    };
    sign_last(&mut once, &issued);

    let mut twice = once.clone();
    append_update(
        &mut twice,
        &[
            (1, catalog("10 0 R 12 0 R")),
            (6, page2),
            (11, signature_dict("adbe.pkcs7.detached", "")),
            (12, "<< /FT /Sig /T (Second) /V 11 0 R /Type /Annot /Subtype /Widget /Rect [100 72 300 122] /F 4 /P 6 0 R >>".to_string()),
        ],
        13,
    );
    let rsa = Cms { time: SIGNING_TIME + 3600, ..Cms::new(Signer::Rsa, test_signing::Digest::Sha256) };
    sign_last(&mut twice, &rsa);
    [once, twice]
}

/// A document signed three times, each in a revision of its own: field `First` (10, on page 1)
/// signed with ECDSA P-256 / SHA-256 (9); then field `Second` (12, on page 2) with RSA-PSS /
/// SHA-512 (11, `ETSI.CAdES.detached`), listed first in `/Fields`, so the order the signatures
/// are found in isn't their revisions'; then field `Timestamp` (14, no spot on page 1) with a
/// document timestamp (13). Each an hour after the one before.
fn signed_twice() -> Vec<u8> {
    let catalog =
        |fields: &str| format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] /SigFlags 3 >> >>");
    let mut objects = vec![catalog("10 0 R"), "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string()];
    objects.extend(two_pages("Signed twice, and timestamped", " /Annots [10 0 R]"));
    let page2 = objects[5].clone();
    objects.push(signature_dict("adbe.pkcs7.detached", ""));
    objects.push(
        "<< /FT /Sig /T (First) /V 9 0 R /Type /Annot /Subtype /Widget /Rect [72 560 272 610] /F 4 /P 4 0 R >>"
            .to_string(),
    );
    let mut pdf = pdf_bytes(&as_bytes(&objects), "");
    sign_last(&mut pdf, &Cms::new(Signer::Ec, test_signing::Digest::Sha256));

    let pss = Cms { pss: true, time: SIGNING_TIME + 3600, ..Cms::new(Signer::Rsa, test_signing::Digest::Sha512) };
    let page2 = page2.strip_suffix(" >>").unwrap().to_string() + " /Annots [12 0 R] >>";
    append_update(
        &mut pdf,
        &[
            (1, catalog("12 0 R 10 0 R")),
            (6, page2),
            (11, signature_dict("ETSI.CAdES.detached", " /Reason (Seen)")),
            (12, "<< /FT /Sig /T (Second) /V 11 0 R /Type /Annot /Subtype /Widget /Rect [100 72 300 122] /F 4 /P 6 0 R >>".to_string()),
        ],
        13,
    );
    sign_last(&mut pdf, &pss);

    let page1 = objects[3].replace(" /Annots [10 0 R]", " /Annots [10 0 R 14 0 R]");
    let stamp = Cms {
        content: Content::Timestamp,
        time: SIGNING_TIME + 7200,
        ..Cms::new(Signer::Tsa, test_signing::Digest::Sha384)
    };
    append_update(
        &mut pdf,
        &[
            (1, catalog("12 0 R 10 0 R 14 0 R")),
            (4, page1),
            (13, signature_dict("ETSI.RFC3161", "").replace("/Type /Sig", "/Type /DocTimeStamp")),
            (
                14,
                "<< /FT /Sig /T (Timestamp) /V 13 0 R /Type /Annot /Subtype /Widget /Rect [0 0 0 0] /F 132 /P 4 0 R >>"
                    .to_string(),
            ),
        ],
        15,
    );
    sign_last(&mut pdf, &stamp);
    pdf
}

/// Appends to `pdf` an incremental update writing `objects` (each with its number), with an
/// xref section and a trailer pointing back to the one before; `size` is one more than the
/// highest object number in the file.
fn append_update(pdf: &mut Vec<u8>, objects: &[(usize, String)], size: usize) {
    let tail = String::from_utf8_lossy(&pdf[pdf.len().saturating_sub(64)..]).into_owned();
    let prev: usize = tail.rsplit("startxref").next().unwrap().split_whitespace().next().unwrap().parse().unwrap();
    let mut xref = String::from("xref\n");
    for (n, body) in objects {
        write!(xref, "{n} 1\n{:010} 00000 n \n", pdf.len()).unwrap();
        pdf.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let at = pdf.len();
    write!(xref, "trailer\n<< /Size {size} /Root 1 0 R /Prev {prev} >>\nstartxref\n{at}\n%%EOF\n").unwrap();
    pdf.extend_from_slice(xref.as_bytes());
}

/// The approval-signed document encrypted with `security`, then signed with `cms`.
fn signed_encrypted(security: &Security, cms: &Cms) -> Vec<u8> {
    let mut pdf = encrypted_objects(&signed(None), security);
    sign_last(&mut pdf, cms);
    pdf
}

/// A PDF of `objects` encrypted with `security`: their literal strings and streams sealed, their
/// hex strings (a signature's `/Contents`) not, as signatures' never are.
fn encrypted_objects(objects: &[String], security: &Security) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = objects.iter().enumerate().map(|(i, o)| seal_object(security, i + 1, o)).collect();
    objects.push(security.dict.clone().into_bytes());
    let encrypt = objects.len();
    pdf_bytes(&objects, &format!(" /Encrypt {encrypt} 0 R /ID [<{0}> <{0}>]", hex(&security.id)))
}

/// A form with a text field `Amount` (9) and signature fields, all empty: on page 1 `Seller` (10)
/// and `Buyer` (11), whose appearance (12) says "Sign here", and `Witness` (13) without a spot to
/// see; on page 2 (turned sideways) `Approver`, whose `/Lock` names `Amount` (14, its widget an
/// object of its own, 15). `docmdp` certifies it with a signature (17) in a field `Author` (16)
/// without a spot, allowing changes of that level.
fn signature_fields(docmdp: Option<u8>) -> Vec<String> {
    let (title, author, perms, flags) = match docmdp {
        Some(_) => ("Signature fields, certified", " 16 0 R", " /Perms << /DocMDP 17 0 R >>", 3),
        None => ("Signature fields", "", "", 0),
    };
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [9 0 R 10 0 R 11 0 R 13 0 R 14 0 R{author}] /SigFlags {flags} /DA (/F3 11 Tf 0 g) /DR << /Font << /F3 8 0 R >> >> >>{perms} >>"
        ),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string(),
    ];
    objects.extend(two_pages(title, &format!(" /Annots [9 0 R 10 0 R 11 0 R 13 0 R{author}]")));
    objects[5] = objects[5].replace("/Rotate 90", "/Rotate 90 /Annots [15 0 R]");
    let widget = |page: usize, rect: &str, rest: &str| {
        format!("<< /Type /Annot /Subtype /Widget /P {page} 0 R /Rect [{rect}] {rest} >>")
    };
    let appearance = |text: &str, (w, h): (u32, u32)| {
        let data = format!("0.9 g 0 0 {w} {h} re f 0 g BT /F3 11 Tf 5 {} Td ({text}) Tj ET\n", h / 2 - 4);
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 {w} {h}] /Resources << /Font << /F3 8 0 R >> >> /Length {} >>\nstream\n{data}endstream",
            data.len()
        )
    };
    objects.extend([
        widget(4, "72 620 272 640", "/FT /Tx /T (Amount) /V (100 euros) /F 4 /AP << /N 18 0 R >>"),
        widget(4, "72 540 272 590", "/FT /Sig /T (Seller) /F 4 /AP << /N 12 0 R >>"),
        widget(4, "312 540 512 590", "/FT /Sig /T (Buyer) /F 4 /AP << /N 12 0 R >>"),
        appearance("Sign here", (200, 50)),
        widget(4, "0 0 0 0", "/FT /Sig /T (Witness) /F 132"),
        "<< /FT /Sig /T (Approver) /Kids [15 0 R] /Lock << /Type /SigFieldLock /Action /Include /Fields [(Amount)] >> >>"
            .to_string(),
        // As it shows: 200 points wide and 50 tall.
        widget(6, "100 72 150 272", "/Parent 14 0 R /F 4"),
    ]);
    match docmdp {
        Some(p) => objects.extend([
            widget(4, "0 0 0 0", "/FT /Sig /T (Author) /V 17 0 R /F 132"),
            signature_dict("adbe.pkcs7.detached", &format!(" /M (D:20261214103000+01'00'){}", docmdp_reference(p))),
        ]),
        None => objects.extend(["null".to_string(), "null".to_string()]),
    }
    objects.push(appearance("100 euros", (200, 20)));
    objects
}

/// A form as Acrobat leaves a dynamic one it has signed: its page is drawn and the catalog doesn't
/// ask to lay it out, but `/AcroForm` (6) keeps its packets (10 on), whose config says
/// `dynamicRender` `required`. Its empty signature field `Approval` (8, its appearance 9) is also
/// in the template, at the same place, with the name Acrobat gives such a field: below the
/// template's subform (7).
fn signature_field_from_template() -> Vec<String> {
    let packets = [
        ("preamble", FORM_PREAMBLE),
        ("config", FORM_CONFIG),
        ("template", SIGNATURE_TEMPLATE),
        (
            "datasets",
            "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data><Form1/></xfa:data></xfa:datasets>",
        ),
        ("postamble", "</xdp:xdp>"),
    ];
    let (xfa, streams) = xfa_packets(&packets, 10);
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 6 0 R /Extensions << /ADBE << /BaseVersion /1.7 /ExtensionLevel 3 >> >> >>"
            .to_string(),
    ];
    objects.extend(one_page("Signed as drawn", " /Annots [8 0 R]"));
    let appearance = "0.9 g 0 0 200 50 re f\n";
    objects.extend([
        format!("<< /Fields [7 0 R] /DA (/Helv 0 Tf 0 g) /XFA {xfa} >>"),
        "<< /T (Form1[0]) /Kids [8 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /P 3 0 R /Rect [72 540 272 590] /Parent 7 0 R /FT /Sig /T (Approval[0]) /F 4 /AP << /N 9 0 R >> >>"
            .to_string(),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 200 50] /Length {} >>\nstream\n{appearance}endstream",
            appearance.len()
        ),
    ]);
    objects.extend(streams);
    objects
}

/// `/XFA`'s array of `packets` (name, XML), and their streams, to be objects `first` on.
fn xfa_packets(packets: &[(&str, &str)], first: usize) -> (String, Vec<String>) {
    let array: Vec<String> =
        packets.iter().enumerate().map(|(i, (name, _))| format!("({name}) {} 0 R", first + i)).collect();
    let stream = |(_, xml): &(&str, &str)| format!("<< /Length {} >>\nstream\n{xml}\nendstream", xml.len());
    (format!("[{}]", array.join(" ")), packets.iter().map(stream).collect())
}

/// The template of [`signature_field_from_template`]: what its page shows, a heading and the
/// signature field.
const SIGNATURE_TEMPLATE: &str = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/">
<subform name="Form1" layout="position" locale="en_US" w="612pt" h="792pt">
  <pageSet>
    <pageArea name="Page1" id="Page1">
      <contentArea x="0pt" y="0pt" w="612pt" h="792pt"/>
      <medium stock="letter" short="612pt" long="792pt"/>
    </pageArea>
  </pageSet>
  <draw name="Heading" x="72pt" y="60pt" w="300pt" h="30pt">
    <value><text>Signed as drawn</text></value>
    <font typeface="Arial" size="20pt" weight="bold"/>
  </draw>
  <field name="Approval" x="72pt" y="202pt" w="200pt" h="50pt">
    <ui><signature><border><fill><color value="230,230,230"/></fill></border></signature></ui>
  </field>
</subform>
</template>"#;

/// `pdf`, a document of [`signature_fields`], signed in its field `Seller` by `pdfcore::sign` with
/// the RSA test identity, an hour after it was certified, if it was.
fn sign_seller(pdf: Vec<u8>) -> Vec<u8> {
    let identity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/test-signer-rsa.p12");
    let identity = pdfcore::signing::p12::open(&std::fs::read(identity).unwrap(), "test").unwrap();
    let details = SigningDetails {
        time: LocalTime { time: UNIX_EPOCH + Duration::from_secs(SIGNING_TIME + 3600), utc_offset_minutes: 60 },
        reason: Some("Sold as agreed".to_string()),
        location: None,
        contact: None,
    };
    let seller = SignaturePlace::EmptyField { field: "Seller".to_string(), field_order: 0 };
    pdfcore::sign(&Arc::new(pdf), "", &identity, &seller, &details).unwrap().to_vec()
}

/// `objects` as bytes.
fn as_bytes(objects: &[String]) -> Vec<Vec<u8>> {
    objects.iter().map(|o| o.clone().into_bytes()).collect()
}

/// A document with usage rights: the catalog's `/Perms /UR3` names signature 9, which lets
/// Adobe Reader fill in forms, comment and save. It has no signature field (usage rights don't
/// take one).
fn usage_rights() -> Vec<String> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Perms << /UR3 9 0 R >> >>".to_string(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string(),
    ];
    objects.extend(two_pages("Usage rights", ""));
    objects.push(signature(
        " /Reference [<< /Type /SigRef /TransformMethod /UR3 /TransformParams << /Type /TransformParams /V /2.2 /Document [/FullSave] /Form [/FillIn /Add /Delete] /Annots [/Create /Delete /Modify /Copy /Import /Export] >> >>]",
    ));
    objects
}

/// A dynamic form of XFA `packets` (name, XML), with usage rights if `usage_rights`: the
/// catalog asks to lay it out from the packets (`/NeedsRendering true`, `/AcroForm` 6 holds
/// the `/XFA` array, or the catalog itself if `inline`, 6 then being null), and the one stored
/// page (3) says to wait, as Designer's placeholder does. Objects 7 on are the packets, then
/// the usage rights' signature.
fn dynamic_form(packets: &[(&str, &str)], usage_rights: bool, inline: bool) -> Vec<String> {
    let signature_ref = 7 + packets.len();
    let perms = if usage_rights { format!(" /Perms << /UR3 {signature_ref} 0 R >>") } else { String::new() };
    let (xfa, streams) = xfa_packets(packets, 7);
    let acroform = format!("<< /Fields [] /XFA {xfa} >>");
    let (in_catalog, object_6) = if inline { (acroform, "null".to_string()) } else { ("6 0 R".to_string(), acroform) };
    let mut objects = vec![format!(
        "<< /Type /Catalog /Pages 2 0 R /NeedsRendering true /AcroForm {in_catalog}{perms} /Extensions << /ADBE << /BaseVersion /1.7 /ExtensionLevel 3 >> >> >>"
    )];
    objects.extend(one_page("Please wait...", ""));
    objects.push(object_6);
    objects.extend(streams);
    if usage_rights {
        objects.push(signature(
            " /Reference [<< /Type /SigRef /TransformMethod /UR3 /TransformParams << /Type /TransformParams /V /2.2 /Document [/FullSave] /Form [/FillIn /Add /Delete /SpawnTemplate] >> >>]",
        ));
    }
    objects
}

const FORM_PREAMBLE: &str = r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/" timeStamp="2026-12-04T12:00:00Z" uuid="7a1c0f3e-0000-4000-8000-000000000001">"#;

const FORM_CONFIG: &str = r#"<config xmlns="http://www.xfa.org/schema/xci/3.0/">
<agent name="designer"><destination>pdf</destination></agent>
<present><pdf><version>1.7</version><adobeExtensionLevel>3</adobeExtensionLevel><renderPolicy>client</renderPolicy><scriptModel>XFA</scriptModel></pdf><xdp><packets>*</packets></xdp><destination>pdf</destination><script><runScripts>server</runScripts></script></present>
<acrobat><acrobat7><dynamicRender>required</dynamicRender></acrobat7><validate>preSubmit</validate></acrobat>
</config>"#;

/// The test form's template, inside the subset: a header on the first page area with a field bound
/// `global`; a script object (`Rules`); `Person` with a required field, the same global field, a
/// date with a picture clause, a comb field, a number field and a FormCalc calculation from it
/// (`Fee`); `Travel` with a dropdown (display and save items) whose `change` shows the hidden
/// `Address`, and a field with a `calculate`;
/// `Trip` (a required place), repeating 0 to 3 times from data groups, with "+"/"-" buttons in a
/// positioned box (the "+" says so at the limit, in a message box) beside an "Add file" button
/// (`app.execMenuItem("AddFileAttachment")`), a "Send" button (`event.target.mailDoc`, its
/// subject from a date's `formattedValue` and a place) and an unbound currency field (`Deposit`:
/// `$`, the locale's `€`); `Meals`, a table whose rows (up to 5) are
/// transparent, their fields flat in `Form1`'s data; `Costs`, a table of unbound rows (only in the
/// form state) with a bound, required field each (the second empty), also flat; an unbound field
/// (`Note`), radio buttons (`Choice`), a hidden draw (`Hint`), a line, rich text, and `Extra`,
/// bound by a plain reference (`$.More.Extra`).
const FORM_TEMPLATE: &str = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><?templateDesigner DefaultLanguage JavaScript?>
<subform name="Form1" layout="tb" locale="de_DE" restoreState="auto" w="190mm">
  <pageSet>
    <pageArea name="Page1" id="Page1">
      <contentArea x="10mm" y="20mm" w="190mm" h="267mm"/>
      <medium stock="a4" short="210mm" long="297mm"/>
      <draw name="Heading" x="10mm" y="8mm" w="110mm" h="8mm">
        <value><text>Pagurus PDF test form</text></value>
        <font typeface="Arial" size="14pt" weight="bold"/>
      </draw>
      <field name="Title" x="120mm" y="8mm" w="80mm" h="8mm" access="readOnly">
        <ui><textEdit/></ui>
        <bind match="global"/>
      </field>
    </pageArea>
  </pageSet>
  <variables>
    <script name="Rules" contentType="application/x-javascript">
      function show(node, on) { node.presence = on ? "visible" : "hidden"; }
    </script>
  </variables>
  <subform name="Person" layout="lr-tb" w="190mm">
    <field name="Name" w="90mm" minH="9mm">
      <ui><textEdit/></ui>
      <caption placement="top" reserve="4mm"><value><text>Name</text></value></caption>
      <validate nullTest="error"/>
    </field>
    <field name="Title" w="90mm" minH="9mm">
      <ui><textEdit/></ui>
      <caption placement="top" reserve="4mm"><value><text>Title</text></value></caption>
      <bind match="global"/>
    </field>
    <field name="Born" w="60mm" h="9mm">
      <ui><dateTimeEdit/></ui>
      <caption placement="left" reserve="20mm"><value><text>Born</text></value></caption>
      <format><picture>date{D. MMMM YYYY}</picture></format>
      <value><date/></value>
    </field>
    <field name="Code" w="60mm" h="9mm">
      <ui><textEdit><comb numberOfCells="5"/></textEdit></ui>
      <caption placement="left" reserve="20mm"><value><text>Code</text></value></caption>
      <value><text maxChars="5"/></value>
    </field>
    <field name="Count" w="40mm" h="9mm">
      <ui><numericEdit/></ui>
      <caption placement="left" reserve="20mm"><value><text>Count</text></value></caption>
      <value><integer/></value>
    </field>
    <field name="Fee" w="25mm" h="9mm" access="readOnly">
      <ui><numericEdit/></ui>
      <caption placement="left" reserve="10mm"><value><text>Fee</text></value></caption>
      <value><decimal/></value>
      <calculate><script contentType="application/x-formcalc">$ = Count * 2.5 ; FormCalc</script></calculate>
    </field>
  </subform>
  <subform name="Travel" layout="tb" w="190mm">
    <field name="Mode" w="80mm" h="9mm">
      <ui><choiceList/></ui>
      <caption placement="left" reserve="20mm"><value><text>Travel by</text></value></caption>
      <items><text>Train</text><text>Car</text><text>Other place</text></items>
      <items save="1" presence="hidden"><text>train</text><text>car</text><text>other</text></items>
      <event activity="change" name="event__change">
        <script contentType="application/x-javascript">Rules.show(Address, this.boundItem(xfa.event.newText) == "other");</script>
      </event>
    </field>
    <subform name="Address" layout="lr-tb" w="190mm" presence="hidden">
      <field name="Street" w="120mm" h="9mm">
        <ui><textEdit/></ui>
        <caption placement="top" reserve="4mm"><value><text>Street</text></value></caption>
      </field>
    </subform>
    <field name="Documents" w="190mm" h="9mm" access="readOnly">
      <ui><textEdit/></ui>
      <caption placement="left" reserve="20mm"><value><text>Documents</text></value></caption>
      <value><text>Ticket</text></value>
      <calculate override="error">
        <script contentType="application/x-javascript">this.rawValue = Mode.rawValue == "car" ? "Logbook" : "Ticket";</script>
      </calculate>
    </field>
  </subform>
  <subform name="Trip" layout="lr-tb" w="190mm">
    <occur min="0" max="3"/>
    <field name="Place" w="90mm" h="9mm">
      <ui><textEdit/></ui>
      <caption placement="left" reserve="20mm"><value><text>Place</text></value></caption>
      <validate nullTest="error"/>
    </field>
  </subform>
  <subform w="190mm" h="9mm">
    <field name="AddTrip" x="0mm" y="0mm" w="20mm" h="8mm">
      <ui><button highlight="inverted"/></ui>
      <caption><value><text>+</text></value></caption>
      <bind match="none"/>
      <event activity="click" name="event__click">
        <script contentType="application/x-javascript">if (_Trip.count &lt; _Trip.occur.max) _Trip.addInstance(1); else xfa.host.messageBox("Three trips at most.", "Add trip");</script>
      </event>
    </field>
    <field name="RemoveTrip" x="25mm" y="0mm" w="20mm" h="8mm">
      <ui><button highlight="inverted"/></ui>
      <caption><value><text>-</text></value></caption>
      <bind match="none"/>
      <event activity="click" name="event__click">
        <script contentType="application/x-javascript">if (_Trip.count &gt; _Trip.occur.min) _Trip.removeInstance(_Trip.count - 1);</script>
      </event>
    </field>
    <field name="AddFile" x="50mm" y="0mm" w="30mm" h="8mm">
      <ui><button highlight="inverted"/></ui>
      <caption><value><text>Add file</text></value></caption>
      <bind match="none"/>
      <event activity="click" name="event__click">
        <script contentType="application/x-javascript">app.execMenuItem("AddFileAttachment");</script>
      </event>
    </field>
    <field name="Send" x="85mm" y="0mm" w="25mm" h="8mm">
      <ui><button highlight="inverted"/></ui>
      <caption><value><text>Send</text></value></caption>
      <bind match="none"/>
      <event activity="click" name="event__click">
        <script contentType="application/x-javascript">event.target.mailDoc({bUI: true, cTo: "office@example.com; not an address", cSubject: "Trip " + xfa.resolveNode("Form1.Person.Born").formattedValue + " " + xfa.resolveNode("Form1.Trip.Place").rawValue, cMsg: "The form is attached."});</script>
      </event>
    </field>
    <field name="Deposit" x="115mm" y="0mm" w="75mm" h="8mm">
      <ui><numericEdit/></ui>
      <caption placement="left" reserve="20mm"><value><text>Deposit</text></value></caption>
      <format><picture>num{$ z,zz9.99}</picture></format>
      <value><decimal/></value>
      <bind match="none"/>
    </field>
  </subform>
  <subform name="Meals" layout="table" columnWidths="40mm 30mm 30mm" w="100mm">
    <bind match="none"/>
    <subform name="Head" layout="row">
      <bind match="none"/>
      <draw w="40mm" h="7mm"><value><text>Day</text></value></draw>
      <draw w="30mm" h="7mm"><value><text>Lunch</text></value></draw>
      <draw w="30mm" h="7mm"><value><text>Dinner</text></value></draw>
    </subform>
    <subform name="Row" layout="row">
      <bind match="none"/>
      <occur max="5"/>
      <field name="Day" h="7mm">
        <ui><dateTimeEdit/></ui>
        <format><picture>date{DD.MM.YYYY}</picture></format>
        <value><date/></value>
      </field>
      <field name="Lunch" h="7mm">
        <ui><checkButton mark="cross"/></ui>
        <items><integer>1</integer><integer>0</integer></items>
        <value><integer>0</integer></value>
      </field>
      <field name="Dinner" h="7mm">
        <ui><checkButton mark="cross"/></ui>
        <items><integer>1</integer><integer>0</integer></items>
        <value><integer>0</integer></value>
      </field>
    </subform>
  </subform>
  <subform name="Costs" layout="table" columnWidths="60mm 60mm -1" w="190mm">
    <bind match="none"/>
    <subform name="Cost" layout="row">
      <bind match="none"/>
      <occur max="-1"/>
      <field name="Kind" h="7mm">
        <ui><choiceList/></ui>
        <items><text>Hotel</text><text>Fee</text></items>
        <bind match="none"/>
      </field>
      <field name="Amount" h="7mm">
        <ui><textEdit/></ui>
        <bind match="none"/>
      </field>
      <field name="Receipt" h="7mm">
        <ui><textEdit/></ui>
        <validate nullTest="error"/>
      </field>
    </subform>
  </subform>
  <field name="Note" w="190mm" minH="18mm">
    <ui><textEdit multiLine="1"/></ui>
    <caption placement="top" reserve="4mm"><value><text>Note</text></value></caption>
    <bind match="none"/>
  </field>
  <exclGroup name="Choice" layout="lr-tb" w="190mm">
    <caption placement="left" reserve="25mm"><value><text>Choice</text></value></caption>
    <field name="Yes" w="30mm" h="7mm">
      <ui><checkButton shape="round"/></ui>
      <caption placement="right" reserve="20mm"><value><text>Yes</text></value></caption>
      <items><text>yes</text></items>
    </field>
    <field name="No" w="30mm" h="7mm">
      <ui><checkButton shape="round"/></ui>
      <caption placement="right" reserve="20mm"><value><text>No</text></value></caption>
      <items><text>no</text></items>
    </field>
  </exclGroup>
  <draw name="Hint" w="190mm" h="7mm" presence="hidden">
    <value><text>Shown by the form state.</text></value>
  </draw>
  <draw name="Rule" w="190mm" h="2mm">
    <value><line/></value>
    <margin bottomInset="2mm"/>
  </draw>
  <draw name="Rich" w="190mm" minH="7mm">
    <value><exData contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p>Plain, <span style="font-weight:bold">bold</span> and <span style="font-style:italic">italic</span>.<br/>A second line.</p></body></exData></value>
  </draw>
  <subform name="Extra" layout="tb" w="190mm">
    <bind match="dataRef" ref="$.More.Extra"/>
    <field name="Inner" w="90mm" h="9mm">
      <ui><textEdit/></ui>
    </field>
  </subform>
</subform>
</template>"#;

/// The test form's locale: German month and day names, and number and currency symbols.
const FORM_LOCALE_SET: &str = r#"<localeSet xmlns="http://www.xfa.org/schema/xfa-locale-set/2.7/"><locale name="de_DE" desc="German (Germany)"><calendarSymbols name="gregorian"><monthNames><month>Januar</month><month>Februar</month><month>März</month><month>April</month><month>Mai</month><month>Juni</month><month>Juli</month><month>August</month><month>September</month><month>Oktober</month><month>November</month><month>Dezember</month></monthNames><monthNames abbr="1"><month>Jan</month><month>Feb</month><month>Mrz</month><month>Apr</month><month>Mai</month><month>Jun</month><month>Jul</month><month>Aug</month><month>Sep</month><month>Okt</month><month>Nov</month><month>Dez</month></monthNames><dayNames><day>Sonntag</day><day>Montag</day><day>Dienstag</day><day>Mittwoch</day><day>Donnerstag</day><day>Freitag</day><day>Samstag</day></dayNames><meridiemNames><meridiem>AM</meridiem><meridiem>PM</meridiem></meridiemNames><eraNames><era>v. Chr.</era><era>n. Chr.</era></eraNames></calendarSymbols><numberSymbols><numberSymbol name="decimal">,</numberSymbol><numberSymbol name="grouping">.</numberSymbol><numberSymbol name="percent">%</numberSymbol><numberSymbol name="minus">-</numberSymbol><numberSymbol name="zero">0</numberSymbol></numberSymbols><currencySymbols><currencySymbol name="symbol">€</currencySymbol><currencySymbol name="isoname">EUR</currencySymbol><currencySymbol name="decimal">,</currencySymbol></currencySymbols></locale></localeSet>"#;

/// The test form's data: two trips, two meal rows lying flat in `Form1`, one cost row's
/// receipt, and what the other fields hold.
const FORM_DATASETS: &str = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/">
<xfa:data>
<Form1>
<Title>Test form</Title>
<Person><Name>Ada Lovelace</Name><Born>1815-12-10</Born><Code>12345</Code><Count>3</Count><Fee>0</Fee></Person>
<Travel><Mode>other</Mode><Address><Street>Main Street 1</Street></Address><Documents>Ticket</Documents></Travel>
<Trip><Place>Berlin</Place></Trip>
<Trip><Place>Paris</Place></Trip>
<Day>2026-12-01</Day><Lunch>1</Lunch><Dinner>0</Dinner>
<Day>2026-12-02</Day><Lunch>0</Lunch><Dinner>1</Dinner>
<Receipt>Invoice</Receipt>
<Choice>no</Choice>
<More><Extra><Inner>Found by reference</Inner></Extra></More>
</Form1>
</xfa:data>
</xfa:datasets>"#;

/// The test form's state, as Reader writes it (`{checksum}` is filled in): `Address` and `Hint`
/// shown, two cost rows with their unbound values, and the unbound note.
const FORM_STATE: &str = r#"<form checksum="{checksum}" xmlns="http://www.xfa.org/schema/xfa-form/2.8/">
<subform name="Form1">
<instanceManager name="_Person"/><subform name="Person"/>
<instanceManager name="_Travel"/><subform name="Travel"><instanceManager name="_Address"/><subform name="Address" presence="visible"/></subform>
<instanceManager name="_Trip"/><subform name="Trip"/><subform name="Trip"/>
<subform/>
<instanceManager name="_Meals"/><subform name="Meals"><instanceManager name="_Head"/><subform name="Head"/><instanceManager name="_Row"/><subform name="Row"/><subform name="Row"/></subform>
<instanceManager name="_Costs"/><subform name="Costs"><instanceManager name="_Cost"/>
<subform name="Cost"><field name="Kind"><value override="1"><text>Hotel</text></value></field><field name="Amount"><value override="1"><text>120,00 EUR</text></value></field></subform>
<subform name="Cost"><field name="Kind"><value override="1"><text>Fee</text></value></field><field name="Amount"><value override="1"><text>45,50 EUR</text></value></field></subform>
</subform>
<field name="Note"><value override="1"><text>Kept in the form state.</text></value></field>
<draw name="Hint" presence="visible"/>
<instanceManager name="_Extra"/><subform name="Extra"/>
<pageSet><pageArea name="Page1"/></pageSet>
</subform>
</form>"#;

/// A dynamic form outside the subset: one with a barcode field.
const UNSUPPORTED_FORM_TEMPLATE: &str = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/">
<subform name="Form1" layout="tb" w="190mm">
  <pageSet><pageArea name="Page1"><contentArea x="10mm" y="10mm" w="190mm" h="277mm"/><medium stock="a4" short="210mm" long="297mm"/></pageArea></pageSet>
  <field name="Name" w="90mm" h="9mm"><ui><textEdit/></ui></field>
  <field name="Code" w="60mm" h="30mm"><ui><barcode type="QRCode" moduleWidth="1mm"/></ui><bind match="none"/></field>
</subform>
</template>"#;

/// A signature dictionary whose contents are zeros, with `entries` (its `/Reference`) added.
fn signature(entries: &str) -> String {
    let zeros = "0".repeat(64);
    format!(
        "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 0 0 0] /Contents <{zeros}>{entries} >>"
    )
}

/// The padding a password is filled up to 32 bytes with (ISO 32000-1, 7.6.3.3).
const PASSWORD_PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00,
    0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// How a document is encrypted: what the standard security handler needs to open it, and the key.
struct Security {
    /// The `/Encrypt` dictionary.
    dict: String,
    /// The file key.
    key: Vec<u8>,
    /// The file identifier, empty for none (the trailer then has no `/ID`, as in old files). RC4
    /// keys come from it too.
    id: Vec<u8>,
    /// How strings and streams are encrypted.
    cipher: Cipher,
}

/// The cipher of a [`Security`].
#[derive(Clone, Copy, PartialEq)]
enum Cipher {
    /// RC4 with a key for each object.
    Rc4,
    /// AES-128 (AESV2) with a key for each object.
    Aes128,
    /// AES-256 (AESV3) with the file key itself.
    Aes256,
}

impl Security {
    /// Object `n`'s string or stream data `data`, encrypted.
    fn seal(&self, n: usize, data: &[u8]) -> Vec<u8> {
        let mut object_key = self.key.clone();
        object_key.extend_from_slice(&(n as u32).to_le_bytes()[..3]);
        object_key.extend_from_slice(&[0, 0]);
        if self.cipher == Cipher::Aes128 {
            object_key.extend_from_slice(b"sAlT");
        }
        let object_key = &md5(&object_key)[..(self.key.len() + 5).min(16)];
        if self.cipher == Cipher::Rc4 {
            return rc4(object_key, data);
        }
        // The initialization vector comes first; the same one each time the fixture is made.
        let iv = md5(&[&(n as u32).to_le_bytes()[..], data].concat());
        let padding = 16 - data.len() % 16;
        let padded = [data, &vec![padding as u8; padding][..]].concat();
        let sealed = match self.cipher {
            Cipher::Aes128 => aes_cbc::<Aes128>(object_key, iv, &padded),
            _ => aes_cbc::<Aes256>(&self.key, iv, &padded),
        };
        [&iv[..], &sealed].concat()
    }
}

/// `b` as hexadecimal digits.
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// `password` padded or cut to 32 bytes, as revisions 2 to 4 take it.
fn pad_password(password: &str) -> [u8; 32] {
    let mut padded = password.as_bytes().to_vec();
    padded.extend_from_slice(&PASSWORD_PAD);
    padded[..32].try_into().unwrap()
}

/// Revision 2 (40-bit RC4) with the empty user password and owner password `owner`, permissions
/// `p` and file identifier `id`: `-44` forbids changes and comments, as files "protected" against
/// editing are, and `-48` printing too (bit 3 clear).
fn rc4_40(owner: &str, p: i32, id: &[u8]) -> Security {
    // The owner entry: the user password, encrypted with a key from the owner password.
    let o = rc4(&md5(&pad_password(owner))[..5], &PASSWORD_PAD);
    // The file key from the (empty) user password, the owner entry, the permissions and the id.
    let key = md5(&[&PASSWORD_PAD[..], &o, &p.to_le_bytes(), id].concat())[..5].to_vec();
    let u = rc4(&key, &PASSWORD_PAD);
    let dict = format!("<< /Filter /Standard /V 1 /R 2 /Length 40 /O <{}> /U <{}> /P {p} >>", hex(&o), hex(&u));
    Security { dict, key, id: id.to_vec(), cipher: Cipher::Rc4 }
}

/// Revision 3 (128-bit RC4) with passwords `user` and `owner`, permissions `p` and file
/// identifier `id` (ISO 32000-1, 7.6.3.3 and 7.6.3.4: Algorithms 2, 3 and 5).
fn rc4_128(user: &str, owner: &str, p: i32, id: &[u8]) -> Security {
    let (o, u, key) = rev_3_4(user, owner, p, id);
    let dict = format!("<< /Filter /Standard /V 2 /R 3 /Length 128 /O <{}> /U <{}> /P {p} >>", hex(&o), hex(&u));
    Security { dict, key, id: id.to_vec(), cipher: Cipher::Rc4 }
}

/// Revision 4 with AES-128 (AESV2) for strings and streams, passwords `user` and `owner`,
/// permissions `p` and file identifier `id`: keys and entries as revision 3's.
fn aes_128(user: &str, owner: &str, p: i32, id: &[u8]) -> Security {
    let (o, u, key) = rev_3_4(user, owner, p, id);
    let dict = format!(
        "<< /Filter /Standard /V 4 /R 4 /Length 128 /O <{}> /U <{}> /P {p} \
         /CF << /StdCF << /AuthEvent /DocOpen /CFM /AESV2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF >>",
        hex(&o),
        hex(&u)
    );
    Security { dict, key, id: id.to_vec(), cipher: Cipher::Aes128 }
}

/// The owner and user entries and the 128-bit file key of revisions 3 and 4 (metadata
/// encrypted) with passwords `user` and `owner`, permissions `p` and file identifier `id`
/// (ISO 32000-1, 7.6.3.3 and 7.6.3.4: Algorithms 2, 3 and 5).
fn rev_3_4(user: &str, owner: &str, p: i32, id: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let md5_51 = |data: &[u8]| (0..50).fold(md5(data), |h, _| md5(&h));
    // RC4 twenty times over, each with the key's bytes XORed with the round's number.
    let rc4_20 = |key: &[u8], data: &[u8]| {
        (0..20u8).fold(data.to_vec(), |d, i| rc4(&key.iter().map(|b| b ^ i).collect::<Vec<u8>>(), &d))
    };
    let o = rc4_20(&md5_51(&pad_password(owner)), &pad_password(user));
    let key = md5_51(&[&pad_password(user)[..], &o, &p.to_le_bytes(), id].concat()).to_vec();
    // The last 16 bytes of the user entry are arbitrary.
    let u = [rc4_20(&key, &md5(&[&PASSWORD_PAD[..], id].concat())), vec![0; 16]].concat();
    (o, u, key)
}

/// Revision 6 (AES-256) with passwords `user` and `owner`, permissions `p` and file identifier
/// `id` (ISO 32000-2, 7.6.4.4.7 to 7.6.4.4.9: Algorithms 8, 9 and 10). The key and salts,
/// random in real files, are fixed.
fn aes_256(user: &str, owner: &str, p: i32, id: &[u8]) -> Security {
    let key = b"Pagurus PDF's fixture file key 1".to_vec();
    // A password's entry (hash, validation salt, key salt) and the file key encrypted with it.
    let entries = |password: &str, salts: &[u8; 16], user_entry: &[u8]| {
        let (validation, key_salt) = salts.split_at(8);
        let hash = hash_r6(password, validation, user_entry);
        let wrapping_key = hash_r6(password, key_salt, user_entry);
        ([&hash[..], salts].concat(), aes_cbc::<Aes256>(&wrapping_key, [0; 16], &key))
    };
    let (u, ue) = entries(user, b"user-valuser-key", b"");
    let (o, oe) = entries(owner, b"ownervalownerkey", &u);
    // One block of AES in ECB mode is the same as in CBC mode with a zero vector.
    let perms = [&p.to_le_bytes()[..], &[0xFF; 4], b"Tadb", b"rand"].concat();
    let perms = aes_cbc::<Aes256>(&key, [0; 16], &perms);
    let dict = format!(
        "<< /Filter /Standard /V 5 /R 6 /Length 256 /O <{}> /U <{}> /OE <{}> /UE <{}> /Perms <{}> /P {p} \
         /CF << /StdCF << /AuthEvent /DocOpen /CFM /AESV3 /Length 32 >> >> /StmF /StdCF /StrF /StdCF >>",
        hex(&o),
        hex(&u),
        hex(&oe),
        hex(&ue),
        hex(&perms)
    );
    Security { dict, key, id: id.to_vec(), cipher: Cipher::Aes256 }
}

/// Revision 6's hash of `password` with `salt` and, for the owner password, the user entry (ISO
/// 32000-2, 7.6.4.3.4: Algorithm 2.B).
fn hash_r6(password: &str, salt: &[u8], user_entry: &[u8]) -> Vec<u8> {
    let mut k = Sha256::digest([password.as_bytes(), salt, user_entry].concat()).to_vec();
    for round in 0.. {
        let k1 = [password.as_bytes(), &k, user_entry].concat().repeat(64);
        let e = aes_cbc::<Aes128>(&k[..16], k[16..32].try_into().unwrap(), &k1);
        // The first 16 bytes as a number modulo 3, which is their sum's (256 is 1 modulo 3).
        k = match e[..16].iter().map(|&b| u32::from(b)).sum::<u32>() % 3 {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        if round >= 63 && i32::from(*e.last().unwrap()) <= round - 31 {
            break;
        }
    }
    k.truncate(32);
    k
}

/// `data` (whole blocks) encrypted with AES in CBC mode, without padding.
fn aes_cbc<C: KeyInit + BlockCipherEncrypt>(key: &[u8], iv: [u8; 16], data: &[u8]) -> Vec<u8> {
    let cipher = C::new_from_slice(key).unwrap();
    let mut last = iv;
    let mut out = Vec::with_capacity(data.len());
    for block in data.as_chunks::<16>().0 {
        for (l, b) in last.iter_mut().zip(block) {
            *l ^= b;
        }
        let mut block = Block::<C>::try_from(&last[..]).unwrap();
        cipher.encrypt_block(&mut block);
        last.copy_from_slice(&block);
        out.extend_from_slice(&last);
    }
    out
}

/// A document titled `title`, encrypted with `security`. Its content streams hold encrypted data,
/// and so do its one attached file, `notes.txt` (objects 9 and 10), and that file's name.
fn encrypted(title: &'static str, security: &Security) -> Vec<u8> {
    // `dict`'s `/Length` becomes the encrypted data's (AES makes it longer).
    let stream = |n: usize, dict: &str, data: &[u8]| {
        let sealed = security.seal(n, data);
        let dict = dict.replace(&format!("/Length {}", data.len()), &format!("/Length {}", sealed.len()));
        let mut bytes = format!("{dict}stream\n").into_bytes();
        bytes.extend_from_slice(&sealed);
        bytes.extend_from_slice(b"endstream");
        bytes
    };

    let mut objects: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [<{}> 9 0 R] >> >> >>",
            hex(&security.seal(1, b"notes.txt"))
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_vec(),
    ];
    for (i, obj) in two_pages(title, "").into_iter().enumerate() {
        let n = i + 3;
        let obj = match obj.split_once("stream\n") {
            Some((dict, rest)) => stream(n, dict, rest.strip_suffix("endstream").unwrap().as_bytes()),
            None => obj.into_bytes(),
        };
        objects.push(obj);
    }
    // 9, 10: the attached file notes.txt.
    let name = hex(&security.seal(9, b"notes.txt"));
    objects.push(format!("<< /Type /Filespec /F <{name}> /EF << /F 10 0 R >> >>").into_bytes());
    let notes = b"Kept under lock.";
    objects.push(stream(
        10,
        &format!("<< /Type /EmbeddedFile /Params << /Size {0} >> /Length {0} >>\n", notes.len()),
        notes,
    ));
    objects.push(security.dict.clone().into_bytes());
    let encrypt = objects.len();
    let id = match &security.id[..] {
        [] => String::new(),
        id => format!(" /ID [<{0}> <{0}>]", hex(id)),
    };
    pdf_bytes(&objects, &format!(" /Encrypt {encrypt} 0 R{id}"))
}

/// A document encrypted with `security` whose pages are named by more than the page tree: form
/// fields (9 on page 1, 13 on page 2, and 12 with a widget on each), a structure tree (14, 17)
/// that a link on page 2 names too, an outline (16, 19), an article thread (18, 20), a script, a
/// metadata stream that an appearance names, and `/Info`; the page tree's root holds a string.
/// What's only page 1's or the whole document's says `FIRST`, what's page 2's `SECOND`.
fn encrypted_form(security: &Security) -> Vec<u8> {
    let widget = |page: usize, y: i32, rest: &str| {
        format!("<< /Type /Annot /Subtype /Widget /F 4 /P {page} 0 R /Rect [72 {y} 272 {}] {rest} >>", y + 20)
    };
    let appearance = |text: &str| {
        let data = format!("/Tx BMC BT /F3 11 Tf 2 5 Td ({text}) Tj ET EMC\n");
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << /Font << /F3 8 0 R >> >> \
             /Length {} >>\nstream\n{data}endstream",
            data.len()
        )
    };
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 14 0 R /Outlines 16 0 R /Threads [18 0 R] \
         /OpenAction << /S /JavaScript /JS (FIRST script) >> /AcroForm << /Fields [9 0 R 12 0 R 13 0 R] \
         /DA (/F3 11 Tf 0 g) /DR << /Font << /F3 8 0 R >> >> >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 \
         /Resources << /Properties << /MC0 << /ActualText (SHARED property) >> >> >> >>"
            .to_string(),
    ];
    objects.extend(two_pages("Password-protected form", " /Annots [9 0 R 10 0 R]"));
    objects[5] = objects[5].replace("/Rotate 90", "/Rotate 90 /Annots [11 0 R 13 0 R 22 0 R] /B [20 0 R]");
    objects.extend([
        widget(4, 600, "/FT /Tx /T (FIRST field) /V (FIRST answer) /AP << /N 21 0 R >>"),
        widget(4, 560, "/Parent 12 0 R /TU (FIRST widget)"),
        widget(6, 560, "/Parent 12 0 R"),
        "<< /FT /Tx /T (SHARED field) /V (SHARED answer) /Kids [10 0 R 11 0 R] >>".to_string(),
        widget(6, 600, "/FT /Tx /T (SECOND field) /V (SECOND answer) /AP << /N 15 0 R >>"),
        "<< /Type /StructTreeRoot /K 17 0 R >>".to_string(),
        appearance("SECOND answer").replace("/BBox", "/Metadata 24 0 R /BBox"),
        "<< /Type /Outlines /First 19 0 R /Last 19 0 R /Count 1 >>".to_string(),
        "<< /S /P /P 14 0 R /Pg 4 0 R /ActualText (FIRST text) >>".to_string(),
        "<< /Type /Thread /F 20 0 R /I << /Title (FIRST thread) >> >>".to_string(),
        "<< /Title (FIRST chapter) /Parent 16 0 R /Dest [4 0 R /Fit] >>".to_string(),
        "<< /Type /Bead /T 18 0 R /N 20 0 R /V 20 0 R /P 6 0 R /R [72 72 540 720] >>".to_string(),
        appearance("FIRST answer"),
        "<< /Type /Annot /Subtype /Link /Rect [72 500 272 520] /Border [0 0 0] \
         /A << /S /GoTo /D [4 0 R /Fit] /SD [17 0 R /Fit] >> >>"
            .to_string(),
        "<< /Title (FIRST title) >>".to_string(),
        "<< /Type /Metadata /Subtype /XML /Length 15 >>\nstream\nFIRST metadata\nendstream".to_string(),
    ]);
    let info = objects.len() - 1;
    let mut sealed: Vec<Vec<u8>> =
        objects.iter().enumerate().map(|(i, obj)| seal_object(security, i + 1, obj)).collect();
    sealed.push(security.dict.clone().into_bytes());
    let id = hex(&security.id);
    pdf_bytes(&sealed, &format!(" /Info {info} 0 R /Encrypt {} 0 R /ID [<{id}> <{id}>]", sealed.len()))
}

/// The dynamic form of `objects` ([`dynamic_form`]'s, object 1 the catalog) encrypted with
/// `security`, with an `/ID`.
fn encrypted_dynamic_form(objects: &[String], security: &Security) -> Vec<u8> {
    let mut sealed: Vec<Vec<u8>> = objects
        .iter()
        .enumerate()
        // A packet's (objects 7 on) line break before `endstream` isn't counted in its `/Length`.
        .map(|(i, obj)| match i {
            6.. => seal_object(security, i + 1, &obj.replace("\nendstream", "endstream")),
            _ => seal_object(security, i + 1, obj),
        })
        .collect();
    sealed.push(security.dict.clone().into_bytes());
    let id = hex(&security.id);
    pdf_bytes(&sealed, &format!(" /Encrypt {} 0 R /ID [<{id}> <{id}>]", sealed.len()))
}

/// Object `n`, `obj`, with its strings (literals without parentheses or escapes in them) and its
/// stream's data encrypted.
fn seal_object(security: &Security, n: usize, obj: &str) -> Vec<u8> {
    let (dict, data) = match obj.split_once("stream\n") {
        Some((dict, rest)) => (dict, rest.strip_suffix("endstream")),
        None => (obj, None),
    };
    let mut out = String::new();
    let mut rest = dict;
    while let Some((before, after)) = rest.split_once('(') {
        let (string, after) = after.split_once(')').unwrap();
        write!(out, "{before}<{}>", hex(&security.seal(n, string.as_bytes()))).unwrap();
        rest = after;
    }
    out += rest;
    let Some(data) = data else { return out.into_bytes() };
    let sealed = security.seal(n, data.as_bytes());
    let out = out.replace(&format!("/Length {}", data.len()), &format!("/Length {}", sealed.len()));
    [out.as_bytes(), b"stream\n", &sealed, b"endstream"].concat()
}

/// RC4 of `data` with `key`.
fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

/// The MD5 digest of `data` (RFC 1321).
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    let mut h = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 16];
    for (i, w) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}
