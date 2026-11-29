//! Dev helper: runs `qpdf --check` (zero errors, zero warnings) on PDFs edited by `pdfcore` or
//! saved by the viewer.
//!
//! - Without arguments (`cargo run -p pdfcore --example check_edits`): applies page edits and
//!   comment edits (add text marks of every kind, set text, set colour, delete, and a combined
//!   session) to the main, comments, xref-stream, signed and P=3 certified fixtures, writes the
//!   results to `target/edits/` for a look in other viewers, and checks each with `qpdf --check`.
//! - With file paths (`cargo run -p pdfcore --example check_edits -- saved.pdf ...`): runs
//!   `qpdf --check` on each given file.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use pdfcore::{Bytes, Colour, CommentKind, Document, Edit, LocalTime, TextMark, TextMarkKind, TextPage, apply_edits};

/// The viewer's five mark colours (`viewer/src/marks.rs`).
const YELLOW: Colour = Colour { r: 255, g: 230, b: 0 };
const GREEN: Colour = Colour { r: 100, g: 220, b: 90 };
const BLUE: Colour = Colour { r: 80, g: 170, b: 255 };
const PINK: Colour = Colour { r: 255, g: 120, b: 200 };
const RED: Colour = Colour { r: 235, g: 50, b: 50 };

/// Fixed timestamp (2026-11-29 10:00+01:00) so outputs are repeatable.
fn timestamp() -> LocalTime {
    LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_795_942_800), utc_offset_minutes: 60 }
}

fn read_fixture(root: &Path, name: &str) -> Bytes {
    Arc::new(
        std::fs::read(root.join("fixtures").join(name))
            .unwrap_or_else(|e| panic!("reading fixture {name} (run make_fixture): {e}")),
    )
}

/// Runs `qpdf --check` on `path`: clean iff qpdf exits 0 with no warnings.
fn qpdf_check(path: &Path) -> bool {
    let check = match Command::new("qpdf").arg("--check").arg("--").arg(path).output() {
        Ok(out) => out,
        Err(e) => {
            eprintln!("FAIL {} (running qpdf: {e}; is qpdf installed?)", path.display());
            return false;
        }
    };
    let text = format!("{}{}", String::from_utf8_lossy(&check.stdout), String::from_utf8_lossy(&check.stderr));
    let clean = check.status.success() && !text.lines().any(|l| l.starts_with("WARNING:"));
    println!("{} {}", if clean { "ok  " } else { "FAIL" }, path.display());
    if !clean {
        println!("{text}");
    }
    clean
}

/// Applies `edits` to `base`, verifies the incremental update keeps `base` intact as a prefix,
/// writes `out_dir/name`, and runs `qpdf --check` on it.
fn write_and_check(out_dir: &Path, name: &str, base: &Bytes, edits: &[Edit]) -> bool {
    let out = out_dir.join(name);
    let pdf = match apply_edits(base, edits) {
        Ok(pdf) => pdf,
        Err(e) => {
            eprintln!("FAIL {} ({e})", out.display());
            return false;
        }
    };
    if !pdf.starts_with(base) {
        eprintln!("FAIL {} (update modified bytes of base document)", out.display());
        return false;
    }
    std::fs::write(&out, &*pdf).expect("writing the output");
    qpdf_check(&out)
}

/// The glyph range of `text` that spells the first occurrence of `needle` (ignoring whitespace);
/// assumes `needle` starts on a glyph boundary (true for the fixtures' plain Latin text).
fn find_glyphs(text: &TextPage, needle: &str) -> Range<usize> {
    let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
    let mut starts = Vec::with_capacity(text.glyphs.len());
    let mut flat = String::new();
    for g in &text.glyphs {
        starts.push(flat.len());
        flat.push_str(&g.text);
    }
    let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on the page"));
    let first = starts.iter().position(|&s| s == at).expect("starts on a glyph");
    let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
    first..last + 1
}

/// One `Edit::AddTextMark` over each `(page, needle)` of `doc`.
fn mark(doc: &Document, kind: TextMarkKind, colour: Colour, author: Option<&str>, pages: &[(usize, &str)]) -> Edit {
    Edit::AddTextMark(TextMark {
        kind,
        colour,
        author: author.map(str::to_string),
        time: timestamp(),
        pages: pages
            .iter()
            .map(|&(p, needle)| {
                let text = doc.text(p);
                (p, text.mark_quads(find_glyphs(&text, needle)))
            })
            .collect(),
    })
}

/// The place in `/Annots` of the comment on `page` of `doc` whose text starts with `start`.
fn order_of(doc: &Document, page: usize, start: &str) -> usize {
    doc.comments(page)
        .into_iter()
        .find(|c| c.text.as_deref().is_some_and(|t| t.starts_with(start)))
        .unwrap_or_else(|| panic!("no comment saying {start:?} on page {page}"))
        .order
}

/// The place in `/Annots` of the last comment on `page` after applying `edits` to `base` (new
/// marks are appended to `/Annots`, and `Document::comments` excludes links and non-comment
/// annotations, returning each comment's `/Annots` index in `Comment::order`).
fn last_order(base: &Bytes, edits: &[Edit], page: usize) -> usize {
    let doc = Document::open(apply_edits(base, edits).expect("edits apply")).expect("edited doc opens");
    doc.comments(page).last().expect("page has a comment").order
}

fn check_page_edits(root: &Path, out_dir: &Path) -> bool {
    let source = read_fixture(root, "viewer-test-merge-source.pdf");
    let edits = [
        (
            "rotated",
            vec![
                Edit::RotatePages { pages: vec![0], delta_deg: 90 },
                Edit::RotatePages { pages: vec![1], delta_deg: -90 },
            ],
        ),
        ("deleted", vec![Edit::DeletePages { pages: vec![0] }]),
    ];
    let mut ok = true;
    for (fixture, reorder) in [("viewer-test.pdf", vec![2, 0, 1]), ("viewer-test-xref-stream.pdf", vec![1, 0])] {
        let base = read_fixture(root, fixture);
        let more = [
            ("reordered", vec![Edit::ReorderPages { new_order: reorder }]),
            ("inserted", vec![Edit::InsertPages { at: 1, sources: vec![source.clone()] }]),
        ];
        for (what, list) in edits.iter().chain(&more) {
            ok &= write_and_check(out_dir, &format!("{what}-{fixture}"), &base, list);
        }
    }
    ok
}

fn check_main_comments(root: &Path, out_dir: &Path) -> bool {
    let fixture = "viewer-test.pdf";
    let base = read_fixture(root, fixture);
    let doc = Document::open(base.clone()).unwrap();
    let t = timestamp();
    let mut ok = true;

    // Tickets 01–02: all four kinds, palette colours, non-ASCII author, multi-line, cross-page,
    // cropped page 2, rotated page 3.
    let marked = vec![
        mark(
            &doc,
            TextMarkKind::Highlight,
            YELLOW,
            Some("Zoë"),
            &[(0, "This is the first column of the test document. It wraps over several lines")],
        ),
        mark(
            &doc,
            TextMarkKind::Underline,
            GREEN,
            Some("Anna"),
            &[(0, "The left column ends with this line."), (1, "2 Second Page")],
        ),
        mark(&doc, TextMarkKind::Squiggly, BLUE, Some("Zoë"), &[(1, "Selections can continue from the first page")]),
        mark(
            &doc,
            TextMarkKind::StrikeOut,
            RED,
            Some("Anna"),
            &[(2, "This page is landscape, wider than the others.")],
        ),
    ];
    ok &= write_and_check(out_dir, &format!("marked-{fixture}"), &base, &marked);

    // Ticket 04: set multiline Unicode text on a new mark and clear another to empty.
    let m1 = mark(&doc, TextMarkKind::Highlight, YELLOW, Some("Zoë"), &[(0, "Viewer Test Document")]);
    let m2 = mark(&doc, TextMarkKind::Underline, PINK, Some("Anna"), &[(0, "1 Introduction")]);
    let o1 = last_order(&base, std::slice::from_ref(&m1), 0);
    let o2 = last_order(&base, &[m1.clone(), m2.clone()], 0);
    let text_edits = vec![
        m1.clone(),
        m2.clone(),
        Edit::SetText { page: 0, order: o1, text: "Checked:\nZoë — Grüße".into(), time: t },
        Edit::SetText { page: 0, order: o2, text: " \n ".into(), time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-text-{fixture}"), &base, &text_edits);

    // Ticket 05: recolour newly added marks (upright and rotated).
    let m3 = mark(&doc, TextMarkKind::Squiggly, GREEN, Some("Zoë"), &[(2, "3 Conclusions")]);
    let o3 = last_order(&base, std::slice::from_ref(&m3), 2);
    let colour_edits = vec![
        m1.clone(),
        m3.clone(),
        Edit::SetColour { page: 0, order: o1, colour: BLUE, time: t },
        Edit::SetColour { page: 2, order: o3, colour: RED, time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-colour-{fixture}"), &base, &colour_edits);

    // Ticket 06: delete one of two added marks, and add-recolour-delete another in the same list.
    let deleted = vec![
        m1.clone(),
        m2.clone(),
        Edit::SetColour { page: 0, order: o2, colour: RED, time: t },
        Edit::DeleteComment { page: 0, order: o2 },
    ];
    ok &= write_and_check(out_dir, &format!("comment-deleted-{fixture}"), &base, &deleted);

    // Combined session on the main fixture: all four mark kinds, multiline text on page 1's
    // highlight, recolouring page 3's strike-out, and adding then deleting a mark in the same list.
    let first_mark_order = last_order(&base, &marked[..1], 0);
    let p3_mark_order = last_order(&base, &marked, 2);
    let mut combined = marked;
    combined.push(Edit::SetText {
        page: 0,
        order: first_mark_order,
        text: "Multi-line highlight.\nSecond line of comment.".into(),
        time: t,
    });
    combined.push(Edit::SetColour { page: 2, order: p3_mark_order, colour: PINK, time: t });
    combined.push(m2);
    let temp_order = last_order(&base, &combined, 0);
    combined.push(Edit::DeleteComment { page: 0, order: temp_order });
    ok &= write_and_check(out_dir, &format!("comments-all-{fixture}"), &base, &combined);
    ok
}

fn check_comments_fixture(root: &Path, out_dir: &Path) -> bool {
    let fixture = "viewer-test-comments.pdf";
    let base = read_fixture(root, fixture);
    let doc = Document::open(base.clone()).unwrap();
    let t = timestamp();
    let mut ok = true;

    let note = order_of(&doc, 0, "Please check this sentence.");
    let rc_underline = order_of(&doc, 0, "Is this the right word?");
    let group_head = order_of(&doc, 0, "The highlight and the note are one comment.");
    let plain_highlight = doc
        .comments(0)
        .into_iter()
        .find(|c| c.kind == CommentKind::Highlight && c.text.is_none())
        .expect("plain highlight")
        .order;

    // Tickets 01–02: all four kinds across rotated page 2 and plain-text page 3.
    let marked = vec![
        mark(
            &doc,
            TextMarkKind::Highlight,
            YELLOW,
            Some("Zoë"),
            &[(2, "The first paragraph to mark runs over the end of this line and on to the next one, where it ends.")],
        ),
        mark(&doc, TextMarkKind::Underline, GREEN, Some("Anna"), &[(2, "The second paragraph to mark is one line.")]),
        mark(&doc, TextMarkKind::Squiggly, BLUE, Some("Zoë"), &[(1, "Plain words on the turned page, to mark.")]),
        mark(&doc, TextMarkKind::StrikeOut, RED, Some("Anna"), &[(1, "turned page"), (2, "Page 3 is here")]),
    ];
    ok &= write_and_check(out_dir, &format!("marked-{fixture}"), &base, &marked);

    // Ticket 04: edit note (multiline Unicode), edit /RC underline (dropping /RC), clear a
    // comment's text, edit a group head, and add a mark then set its text.
    let extra_mark = mark(&doc, TextMarkKind::Highlight, PINK, Some("Zoë"), &[(2, "Page 3 is here")]);
    let extra_order = last_order(&base, std::slice::from_ref(&extra_mark), 2);
    let strike = order_of(&doc, 0, "Delete this phrase.");
    let text_edits = vec![
        Edit::SetText { page: 0, order: note, text: "Checked:\nZoë — Grüße".into(), time: t },
        Edit::SetText { page: 0, order: rc_underline, text: "The right word (plain text now).".into(), time: t },
        Edit::SetText { page: 0, order: strike, text: String::new(), time: t },
        Edit::SetText { page: 0, order: group_head, text: "Group head updated.".into(), time: t },
        extra_mark,
        Edit::SetText { page: 2, order: extra_order, text: "Added, then commented.".into(), time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-text-{fixture}"), &base, &text_edits);

    // Ticket 05: recolour off-palette foreign underline, plain highlight, group head, and new mark.
    let new_squiggle = mark(&doc, TextMarkKind::Squiggly, YELLOW, Some("Anna"), &[(2, "one line.")]);
    let new_squiggle_order = last_order(&base, std::slice::from_ref(&new_squiggle), 2);
    let colour_edits = vec![
        Edit::SetColour { page: 0, order: rc_underline, colour: BLUE, time: t },
        Edit::SetColour { page: 0, order: plain_highlight, colour: PINK, time: t },
        Edit::SetColour { page: 0, order: group_head, colour: RED, time: t },
        new_squiggle,
        Edit::SetColour { page: 2, order: new_squiggle_order, colour: GREEN, time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-colour-{fixture}"), &base, &colour_edits);

    // Ticket 06: delete Anna's note (replies, review states, popup), delete the group head (taking
    // its grouped note), and add-then-delete a new mark in the same list.
    let after_note_delete =
        Document::open(apply_edits(&base, &[Edit::DeleteComment { page: 0, order: note }]).unwrap()).unwrap();
    let shifted_group = order_of(&after_note_delete, 0, "The highlight and the note are one comment.");
    let ephemeral = mark(&doc, TextMarkKind::Highlight, YELLOW, Some("Anna"), &[(2, "Page 3")]);
    let ephemeral_order = last_order(&base, std::slice::from_ref(&ephemeral), 2);
    let deleted = vec![
        Edit::DeleteComment { page: 0, order: note },
        Edit::DeleteComment { page: 0, order: shifted_group },
        ephemeral,
        Edit::DeleteComment { page: 2, order: ephemeral_order },
    ];
    ok &= write_and_check(out_dir, &format!("comment-deleted-{fixture}"), &base, &deleted);

    // Combined session on the comments fixture (ideal file for checking by eye in other viewers):
    // - new Highlight (yellow, Zoë), Underline (green, Anna), Squiggly (blue, Zoë, rotated p2),
    //   StrikeOut (red, Anna, cross-page p2->p3)
    // - new highlight given multiline comment text
    // - foreign /RC underline recoloured blue and its text edited (/RC dropped)
    // - plain yellow highlight recoloured pink
    // - Anna's note (with replies, review states and popup) and the grouped highlight+note deleted
    let p3_highlight_order = last_order(&base, &marked[..1], 2);
    let mut combined = marked;
    combined.push(Edit::SetText {
        page: 2,
        order: p3_highlight_order,
        text: "Highlighted in Pagurus PDF.\nSecond line of text.".into(),
        time: t,
    });
    combined.push(Edit::SetText {
        page: 0,
        order: rc_underline,
        text: "Edited in Pagurus PDF (rich text dropped).".into(),
        time: t,
    });
    combined.push(Edit::SetColour { page: 0, order: rc_underline, colour: BLUE, time: t });
    combined.push(Edit::SetColour { page: 0, order: plain_highlight, colour: PINK, time: t });
    combined.push(Edit::DeleteComment { page: 0, order: note });
    combined.push(Edit::DeleteComment { page: 0, order: shifted_group });
    ok &= write_and_check(out_dir, &format!("comments-all-{fixture}"), &base, &combined);
    ok
}

fn check_xref_stream_comments(root: &Path, out_dir: &Path) -> bool {
    let fixture = "viewer-test-xref-stream.pdf";
    let base = read_fixture(root, fixture);
    let doc = Document::open(base.clone()).unwrap();
    let t = timestamp();
    let mut ok = true;

    let note = order_of(&doc, 0, "A note on page one");

    // Tickets 01–02: all four kinds across upright p1 and inherited-rotate p2, incl. cross-page.
    let marked = vec![
        mark(&doc, TextMarkKind::Highlight, YELLOW, Some("Zoë"), &[(0, "Compressed objects, page one.")]),
        mark(&doc, TextMarkKind::Underline, GREEN, Some("Anna"), &[(0, "To the turned page."), (1, "The turned page")]),
        mark(&doc, TextMarkKind::Squiggly, BLUE, Some("Zoë"), &[(1, "inherits its rotation.")]),
        mark(&doc, TextMarkKind::StrikeOut, RED, Some("Anna"), &[(0, "page one.")]),
    ];
    ok &= write_and_check(out_dir, &format!("marked-{fixture}"), &base, &marked);

    // Ticket 04: edit compressed-object note + new mark text.
    let new_mark = mark(&doc, TextMarkKind::Highlight, YELLOW, Some("Zoë"), &[(0, "Compressed objects")]);
    let new_order = last_order(&base, std::slice::from_ref(&new_mark), 0);
    let text_edits = vec![
        Edit::SetText { page: 0, order: note, text: "Updated note:\ncompressed object shadowed.".into(), time: t },
        new_mark.clone(),
        Edit::SetText { page: 0, order: new_order, text: "Text on new mark.".into(), time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-text-{fixture}"), &base, &text_edits);

    // Ticket 05: recolour new marks on p1 and rotated p2.
    let p2_mark = mark(&doc, TextMarkKind::Underline, GREEN, Some("Anna"), &[(1, "The turned page")]);
    let p2_order = last_order(&base, std::slice::from_ref(&p2_mark), 1);
    let colour_edits = vec![
        new_mark.clone(),
        p2_mark,
        Edit::SetColour { page: 0, order: new_order, colour: PINK, time: t },
        Edit::SetColour { page: 1, order: p2_order, colour: RED, time: t },
    ];
    ok &= write_and_check(out_dir, &format!("comment-colour-{fixture}"), &base, &colour_edits);

    // Ticket 06: delete compressed-object note + add-then-delete new mark.
    let deleted =
        vec![new_mark, Edit::DeleteComment { page: 0, order: new_order }, Edit::DeleteComment { page: 0, order: note }];
    ok &= write_and_check(out_dir, &format!("comment-deleted-{fixture}"), &base, &deleted);

    // Combined session on the xref-stream fixture.
    let p1_mark_order = last_order(&base, &marked[..1], 0);
    let p2_mark_order = last_order(&base, &marked[..3], 1);
    let mut combined = marked;
    combined.push(Edit::SetText { page: 0, order: p1_mark_order, text: "Xref-stream highlight.".into(), time: t });
    combined.push(Edit::SetColour { page: 1, order: p2_mark_order, colour: PINK, time: t });
    combined.push(Edit::DeleteComment { page: 0, order: note });
    ok &= write_and_check(out_dir, &format!("comments-all-{fixture}"), &base, &combined);
    ok
}

fn check_signed_comments(root: &Path, out_dir: &Path) -> bool {
    let t = timestamp();
    let mut ok = true;
    for (fixture, needle) in [
        ("viewer-test-signed.pdf", "Signed for approval"),
        ("viewer-test-certified-comments.pdf", "Certified, comments allowed"),
    ] {
        let base = read_fixture(root, fixture);
        let doc = Document::open(base.clone()).unwrap();
        let hl = mark(&doc, TextMarkKind::Highlight, YELLOW, Some("Zoë"), &[(0, needle)]);
        let ul = mark(&doc, TextMarkKind::Underline, GREEN, Some("Anna"), &[(0, needle)]);
        let o1 = last_order(&base, std::slice::from_ref(&hl), 0);
        let o2 = last_order(&base, &[hl.clone(), ul.clone()], 0);
        let edits = vec![
            hl,
            ul,
            Edit::SetText { page: 0, order: o1, text: "Reviewed after signing.".into(), time: t },
            Edit::SetColour { page: 0, order: o1, colour: BLUE, time: t },
            Edit::DeleteComment { page: 0, order: o2 },
        ];
        ok &= write_and_check(out_dir, &format!("comments-all-{fixture}"), &base, &edits);
    }
    ok
}

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let ok = if !args.is_empty() {
        args.iter().fold(true, |acc, path| acc & qpdf_check(path))
    } else {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let out_dir = root.join("target/edits");
        std::fs::create_dir_all(&out_dir).expect("creating target/edits");
        check_page_edits(&root, &out_dir)
            & check_main_comments(&root, &out_dir)
            & check_comments_fixture(&root, &out_dir)
            & check_xref_stream_comments(&root, &out_dir)
            & check_signed_comments(&root, &out_dir)
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
