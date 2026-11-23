//! Round trips through the edit list: `apply_edits` over a fixture's bytes, then
//! `Document::open` on the result, on both xref kinds (a traditional xref table, and an xref
//! stream with compressed objects).

use std::sync::Arc;

use pdfcore::{Bytes, Document, Edit, EditError, NewFile, apply_edits};

fn fixture(name: &str) -> Bytes {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    Arc::new(
        std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{path}: {e} (run `cargo run -p pdfcore --example make_fixture`)")),
    )
}

/// The main fixture: an xref table, three pages (612 x 792, 612 x 792 cropped to 512 x 692,
/// and 792 x 612 by `/Rotate 90`).
const TABLE: &str = "viewer-test.pdf";

fn rotate(pages: &[usize], delta_deg: i32) -> Edit {
    Edit::RotatePages { pages: pages.to_vec(), delta_deg }
}

#[test]
fn rotating_a_page_a_quarter_turn_swaps_its_size_and_leaves_the_others() {
    let base = fixture(TABLE);
    let before = Document::open(base.clone()).unwrap().page_sizes();
    let out = apply_edits(&base, &[rotate(&[0], 90)]).unwrap();
    let after = Document::open(out).unwrap().page_sizes();
    assert_eq!(after[0], [before[0][1], before[0][0]]);
    assert_eq!(after[1..], before[1..]);
}

/// Runs `qpdf --check` on `pdf`: it must find no errors and no warnings. Skipped (with a note)
/// where qpdf isn't installed.
fn qpdf_check(pdf: &[u8], name: &str) {
    let dir = std::env::temp_dir().join(format!("pdfcore-edits-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    let out = match std::process::Command::new("qpdf").arg("--check").arg(&path).output() {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("qpdf isn't installed: skipping its check of {name}");
            return;
        }
        Err(e) => panic!("running qpdf: {e}"),
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && !text.to_lowercase().contains("warning"), "qpdf --check {name}:\n{text}");
    std::fs::remove_file(path).ok();
}

#[test]
fn a_rotated_xref_table_document_passes_qpdf_check() {
    let out = apply_edits(&fixture(TABLE), &[rotate(&[0, 2], 90)]).unwrap();
    qpdf_check(&out, "rotated-table.pdf");
}

#[test]
fn rotations_add_up_modulo_360_and_one_update_holds_them_all() {
    let base = fixture(TABLE);
    let before = Document::open(base.clone()).unwrap().page_sizes();
    // Page 3 is already turned by /Rotate 90: three more quarter turns bring it to 0.
    let out =
        apply_edits(&base, &[rotate(&[2], 90), rotate(&[2], 180), rotate(&[0], -90), rotate(&[0], -270)]).unwrap();
    let after = Document::open(out.clone()).unwrap().page_sizes();
    assert_eq!(after[2], [before[2][1], before[2][0]], "upright again: portrait");
    assert_eq!(after[0], before[0], "a full turn back");
    let tail = &out[base.len()..];
    assert_eq!(tail.windows(9).filter(|w| w == b"startxref").count(), 1, "one update");
    assert!(String::from_utf8_lossy(tail).contains("/Rotate 0"));
    assert!(apply_edits(&base, &[]).unwrap() == base, "no edits, no update");
}

/// The xref stream fixture: two pages whose dictionaries are compressed in an object stream;
/// page 1 upright with a link to page 2 and a note, page 2 turned by an inherited `/Rotate 90`.
const STREAM: &str = "viewer-test-xref-stream.pdf";

#[test]
fn an_xref_stream_document_gets_an_xref_stream_update_that_passes_qpdf_check() {
    let base = fixture(STREAM);
    // Page 1's dictionary is compressed; page 2's rotation is inherited from its tree node.
    let out = apply_edits(&base, &[rotate(&[0], 90), rotate(&[1], -90)]).unwrap();
    qpdf_check(&out, "rotated-stream.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/Type /XRef") && !tail.contains("trailer"), "an xref stream, not a table:\n{tail}");
    for kept in ["/Root 1 0 R", "/Info 11 0 R", "/ID [", "/Prev "] {
        assert!(tail.contains(kept), "{kept} in the update:\n{tail}");
    }
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.page_sizes(), [[792.0, 612.0], [612.0, 792.0]], "page 1 turned, page 2 upright again");
}

#[test]
fn a_rotated_page_keeps_its_text_links_and_comments_on_both_xref_kinds() {
    // Comments on an xref table: the comments fixture, whose first page has them.
    let cases = [
        (STREAM, "Compressed objects, page one."),
        (TABLE, "Viewer Test Document"),
        ("viewer-test-comments.pdf", "Comments"),
    ];
    for (name, words) in cases {
        let page = 0;
        let base = fixture(name);
        let before = Document::open(base.clone()).unwrap();
        let after = Document::open(apply_edits(&base, &[rotate(&[page], 270)]).unwrap()).unwrap();
        assert!(after.text(page).text().contains(words), "{name}: {:?}", after.text(page).text());
        let actions = |d: &Document| d.links(page).into_iter().map(|l| l.action).collect::<Vec<_>>();
        assert_eq!(actions(&after), actions(&before), "{name}: the links lead where they did");
        assert!(!actions(&after).is_empty(), "{name} has links");
        let texts = |d: &Document| d.comments(page).into_iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(texts(&after), texts(&before), "{name}: the comments");
        assert!(name == TABLE || !texts(&after).is_empty(), "{name} has comments");
    }
    let doc = Document::open(apply_edits(&fixture(STREAM), &[rotate(&[0], 90)]).unwrap()).unwrap();
    assert_eq!(doc.comments(0)[0].text.as_deref(), Some("A note on page one"));
}

/// Page `index` of `doc` at a quarter of its size, as grey levels, with its width and height.
fn grey(doc: &Document, index: usize) -> (usize, usize, Vec<u8>) {
    let r = doc.render(index, 0.25);
    (
        r.width as usize,
        r.height as usize,
        r.rgba.chunks(4).map(|p| ((p[0] as u16 + p[1] as u16 + p[2] as u16) / 3) as u8).collect(),
    )
}

#[test]
fn a_page_turned_clockwise_renders_as_its_image_turned_clockwise() {
    for name in [STREAM, TABLE] {
        turns_clockwise(name);
    }
}

fn turns_clockwise(name: &str) {
    let base = fixture(name);
    let (w, h, upright) = grey(&Document::open(base.clone()).unwrap(), 0);
    let (tw, th, turned) = grey(&Document::open(apply_edits(&base, &[rotate(&[0], 90)]).unwrap()).unwrap(), 0);
    assert_eq!((tw, th), (h, w));
    // Mean difference (antialiasing differs a little) from the upright image turned clockwise (new (x, y) = old (y, h-1-x))
    // and counter-clockwise (new (x, y) = old (w-1-y, x)).
    let diff = |old_at: &dyn Fn(usize, usize) -> u8| {
        let total: u64 = (0..th)
            .flat_map(|y| (0..tw).map(move |x| (x, y)))
            .map(|(x, y)| turned[y * tw + x].abs_diff(old_at(x, y)) as u64)
            .sum();
        total as f64 / (tw * th) as f64
    };
    let clockwise = diff(&|x, y| upright[(h - 1 - x) * w + y]);
    let counter = diff(&|x, y| upright[x * w + (w - 1 - y)]);
    assert!(clockwise < 3.0 && counter > 4.0 * clockwise, "{name}: clockwise {clockwise}, counter-clockwise {counter}");
}

#[test]
fn an_edit_that_changes_no_page_adds_no_update_and_one_page_named_twice_turns_once() {
    let base = fixture(TABLE);
    assert!(apply_edits(&base, &[rotate(&[], 90)]).unwrap() == base, "nothing to write");
    let before = Document::open(base.clone()).unwrap().page_sizes();
    let after = Document::open(apply_edits(&base, &[rotate(&[0, 0], 90)]).unwrap()).unwrap().page_sizes();
    assert_eq!(after[0], [before[0][1], before[0][0]], "a quarter turn, not two");
    assert!(apply_edits(&base, &[rotate(&[0], 2_147_483_610)]).is_ok(), "a huge multiple of 90 doesn't overflow");
}

/// `base` with its last `startxref` offset written as `offset`.
fn with_startxref(base: &[u8], offset: &str) -> Bytes {
    let at = base.windows(9).rposition(|w| w == b"startxref").unwrap();
    let mut out = base[..at].to_vec();
    out.extend_from_slice(format!("startxref\n{offset}\n%%EOF\n").as_bytes());
    Arc::new(out)
}

#[test]
fn a_damaged_startxref_is_an_error_and_comments_before_the_xref_are_read_past() {
    let base = fixture(TABLE);
    for bad in ["18446744073709551615", "999999999"] {
        let damaged = with_startxref(&base, bad);
        assert!(Document::open(damaged.clone()).is_ok(), "hayro rebuilds the xref");
        assert_eq!(
            apply_edits(&damaged, &[rotate(&[0], 90)]).err(),
            Some(pdfcore::EditError::Damaged),
            "startxref {bad}"
        );
    }
    // A comment between `startxref` and its offset, as the syntax allows.
    let xref_at = std::str::from_utf8(&base[base.len() - 20..]).unwrap().split_whitespace().nth(1).unwrap().to_string();
    let commented = with_startxref(&base, &format!("% the offset\n{xref_at}"));
    let out = apply_edits(&commented, &[rotate(&[0], 90)]).unwrap();
    qpdf_check(&out, "commented-startxref.pdf");
}

/// Extracts the two `/ID` hex-string elements from the last `/ID [...]` array in `pdf`.
fn last_id(pdf: &[u8]) -> Option<[Vec<u8>; 2]> {
    let at = pdf.windows(3).rposition(|w| w == b"/ID")? + 3;
    let rest = &pdf[at..];
    let open = rest.iter().position(|&b| b == b'[')?;
    let close = rest[open..].iter().position(|&b| b == b']')?;
    let inside = &rest[open + 1..open + close];
    let mut parts = Vec::new();
    let mut i = 0;
    while i < inside.len() {
        if inside[i] == b'<' {
            let end = inside[i + 1..].iter().position(|&b| b == b'>')? + i + 1;
            let hex = &inside[i + 1..end];
            let mut bytes = Vec::with_capacity(hex.len() / 2);
            for pair in hex.as_chunks::<2>().0 {
                let s = std::str::from_utf8(pair).ok()?;
                bytes.push(u8::from_str_radix(s, 16).ok()?);
            }
            parts.push(bytes);
            i = end + 1;
        } else {
            i += 1;
        }
    }
    parts.try_into().ok()
}

#[test]
fn updates_keep_the_first_id_and_mint_a_deterministic_fresh_second_id() {
    // Base with an existing /ID (xref stream): first element is kept, second changes.
    let base_stream = fixture(STREAM);
    let orig_id = last_id(&base_stream).expect("stream fixture has /ID");
    let out1 = apply_edits(&base_stream, &[rotate(&[0], 90)]).unwrap();
    let out1_again = apply_edits(&base_stream, &[rotate(&[0], 90)]).unwrap();
    let out2 = apply_edits(&base_stream, &[rotate(&[0], 180)]).unwrap();
    let id1 = last_id(&out1).expect("updated stream has /ID");
    let id1_again = last_id(&out1_again).expect("repeated update has /ID");
    let id2 = last_id(&out2).expect("different edit has /ID");
    assert_eq!(id1[0], orig_id[0], "first /ID element kept");
    assert_ne!(id1[1], orig_id[1], "second /ID element changed");
    assert_eq!(id1, id1_again, "same edit list yields the same /ID");
    assert_eq!(id2[0], orig_id[0], "different edit still keeps first element");
    assert_ne!(id2[1], id1[1], "different edit yields a different second element");
    qpdf_check(&out1, "id-stream.pdf");

    // Base without /ID (xref table): gets a new two-element /ID; chaining keeps the first.
    let base_table = fixture(TABLE);
    assert!(last_id(&base_table).is_none(), "table fixture starts without /ID");
    let t1 = apply_edits(&base_table, &[rotate(&[0], 90)]).unwrap();
    let t1_again = apply_edits(&base_table, &[rotate(&[0], 90)]).unwrap();
    let t2 = apply_edits(&base_table, &[rotate(&[1], 90)]).unwrap();
    let tid1 = last_id(&t1).expect("table without /ID gets one");
    let tid1_again = last_id(&t1_again).expect("repeated table update has /ID");
    let tid2 = last_id(&t2).expect("different table edit has /ID");
    assert!(!tid1[0].is_empty() && !tid1[1].is_empty());
    assert_eq!(tid1, tid1_again, "same edit list yields the same /ID");
    assert_eq!(tid2[0], tid1[0], "same base without /ID keeps first element");
    assert_ne!(tid2[1], tid1[1], "different edit yields a different second element");
    qpdf_check(&t1, "id-table.pdf");

    // Chaining a second incremental update onto a table PDF that now has /ID keeps its first.
    let t1_next = apply_edits(&t1, &[rotate(&[2], 90)]).unwrap();
    let tid_next = last_id(&t1_next).expect("chained update has /ID");
    assert_eq!(tid_next[0], tid1[0], "chained xref-table update keeps first element");
    assert_ne!(tid_next[1], tid1[1], "chained xref-table update changes second element");
    qpdf_check(&t1_next, "id-table-chained.pdf");
}

fn delete(pages: &[usize]) -> Edit {
    Edit::DeletePages { pages: pages.to_vec() }
}

#[test]
fn deleting_a_page_drops_it_and_the_others_keep_their_order_and_text() {
    let base = fixture(TABLE);
    let before = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[delete(&[1])]).unwrap();
    let after = Document::open(out.clone()).unwrap();
    assert_eq!(after.page_count(), 2);
    let sizes = before.page_sizes();
    assert_eq!(after.page_sizes(), [sizes[0], sizes[2]]);
    assert_eq!(after.text(1).text(), before.text(2).text());
    qpdf_check(&out, "deleted-table.pdf");
}

#[test]
fn deleting_from_a_nested_page_tree_keeps_what_the_other_pages_inherited() {
    // Page 2 hangs under a node of its own with `/Rotate 90`, and inherits its media box and
    // fonts from the root.
    let base = fixture(STREAM);
    let before = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[delete(&[0])]).unwrap();
    qpdf_check(&out, "deleted-stream.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/Type /XRef") && !tail.contains("trailer"), "an xref stream update:\n{tail}");
    let after = Document::open(out).unwrap();
    assert_eq!(after.page_sizes(), [[792.0, 612.0]], "still turned sideways");
    assert_eq!(after.text(0).text(), before.text(1).text(), "its fonts still found");
    assert!(!after.text(0).text().is_empty());
    assert_eq!(grey(&after, 0), grey(&before, 1), "it renders as it did");
}

/// The dictionary of the outline item titled `title` that `pdf`'s last update wrote, if it did.
fn updated_item(base: &[u8], pdf: &[u8], title: &str) -> Option<String> {
    let tail = String::from_utf8_lossy(&pdf[base.len()..]).into_owned();
    tail.lines().find(|l| l.contains(&format!("/Title ({title})"))).map(str::to_string)
}

/// Every outline entry in `doc`, depth-first, as `(title, page)` (`None` for headings or web
/// links).
fn outline_pages(doc: &Document) -> Vec<(String, Option<usize>)> {
    fn walk(es: &[pdfcore::OutlineEntry], out: &mut Vec<(String, Option<usize>)>) {
        for e in es {
            let page = match &e.action {
                Some(pdfcore::Action::Jump(d)) => Some(d.page),
                _ => None,
            };
            out.push((e.title.clone(), page));
            walk(&e.children, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.outline(), &mut out);
    out
}

/// The destination page numbers (0-based) of internal links on `page` of `doc`.
fn jump_pages(doc: &Document, page: usize) -> Vec<usize> {
    doc.links(page)
        .into_iter()
        .filter_map(|l| match l.action {
            pdfcore::Action::Jump(d) => Some(d.page),
            _ => None,
        })
        .collect()
}

#[test]
fn outline_entries_leading_to_a_deleted_page_stay_as_headings_with_their_entries_under_them() {
    let base = fixture(TABLE);
    let out = apply_edits(&base, &[delete(&[1])]).unwrap();
    for title in ["2 Second Page", "Copying across pages keeps the order the pages come in"] {
        let item = updated_item(&base, &out, title).unwrap_or_else(|| panic!("{title} rewritten"));
        assert!(!item.contains("/Dest") && !item.contains("/A "), "{title} leads nowhere: {item}");
    }
    let heading = updated_item(&base, &out, "2 Second Page").unwrap();
    for kept in ["/First 32 0 R", "/Last 32 0 R", "/Next 30 0 R", "/Prev 28 0 R", "/Count -1"] {
        assert!(heading.contains(kept), "{kept}: {heading}");
    }
    assert_eq!(updated_item(&base, &out, "1 Introduction"), None, "an entry for a kept page stays as it was");
    let after = outline_pages(&Document::open(out.clone()).unwrap());
    assert_eq!(after.len(), 7, "every entry still there: {after:?}");
    assert!(after.contains(&("3 Conclusions".to_string(), Some(1))), "page 3 is page 2 now: {after:?}");
    qpdf_check(&out, "deleted-outline.pdf");

    // A named destination's entry too, for page 3.
    let out = apply_edits(&base, &[delete(&[2])]).unwrap();
    let item = updated_item(&base, &out, "3 Conclusions").expect("rewritten");
    assert!(!item.contains("/Dest") && item.contains("/Next 34 0 R"), "{item}");
}

#[test]
fn links_to_a_deleted_page_lead_nowhere_and_the_others_follow_their_pages() {
    let base = fixture(TABLE);
    assert_eq!(jump_pages(&Document::open(base.clone()).unwrap(), 0), [1, 2, 1, 2, 1]);
    let after = Document::open(apply_edits(&base, &[delete(&[1])]).unwrap()).unwrap();
    assert_eq!(jump_pages(&after, 0), [1, 1], "the links to page 3, now page 2");
}

#[test]
fn deleting_every_page_is_refused_and_pages_count_as_the_edits_before_left_them() {
    let base = fixture(TABLE);
    assert_eq!(apply_edits(&base, &[delete(&[0, 1, 2])]), Err(pdfcore::EditError::NoPagesLeft));
    assert_eq!(apply_edits(&base, &[delete(&[0]), delete(&[0, 1])]), Err(pdfcore::EditError::NoPagesLeft));
    assert_eq!(apply_edits(&base, &[delete(&[3])]), Err(pdfcore::EditError::NoSuchPage(3)));
    assert_eq!(apply_edits(&base, &[delete(&[0]), delete(&[2])]), Err(pdfcore::EditError::NoSuchPage(2)));
    // Page 1 named twice goes once; then page 3 is page 1, and turns.
    let before = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[delete(&[0, 0]), delete(&[0]), rotate(&[0], 90)]).unwrap();
    let after = Document::open(out.clone()).unwrap();
    assert_eq!(after.page_count(), 1);
    assert!(after.text(0).text().contains("3 Conclusions"), "{:?}", after.text(0).text());
    let [w, h] = before.page_sizes()[2];
    assert_eq!(after.page_sizes(), [[h, w]]);
    qpdf_check(&out, "deleted-rotated.pdf");
    let tail = &out[base.len()..];
    assert_eq!(tail.windows(9).filter(|w| w == b"startxref").count(), 1, "one update");
}

/// A PDF of `objects` (object 1 the catalog), with an xref table.
fn pdf_of(objects: &[&str]) -> Bytes {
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
    Arc::new(pdf.into_bytes())
}

#[test]
fn a_page_keeps_the_crop_box_and_media_box_it_inherited_two_levels_down() {
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 600 800] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [5 0 R] /Count 1 /CropBox [0 0 300 400] >>",
        "<< /Type /Pages /Parent 4 0 R /Kids [6 0 R] /Count 1 /MediaBox [0 0 500 700] >>",
        "<< /Type /Page /Parent 5 0 R /Contents 7 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ]);
    let before = Document::open(base.clone()).unwrap();
    assert_eq!(before.page_sizes(), [[600.0, 800.0], [300.0, 400.0]]);
    let out = apply_edits(&base, &[delete(&[0])]).unwrap();
    qpdf_check(&out, "deleted-nested.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/CropBox [0 0 300 400]") && tail.contains("/MediaBox [0 0 500 700]"), "{tail}");
    assert_eq!(Document::open(out).unwrap().page_sizes(), [[300.0, 400.0]]);
}

#[test]
fn a_null_entry_inherits_as_if_it_werent_there() {
    // Page 2's node turns it a quarter turn; its own `/Rotate null`, and the node in between's
    // `/MediaBox null`, are no values.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 600 800] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [5 0 R] /Count 1 /Rotate 90 >>",
        "<< /Type /Pages /Parent 4 0 R /Kids [6 0 R] /Count 1 /MediaBox null >>",
        "<< /Type /Page /Parent 5 0 R /Rotate null /Contents 7 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ]);
    assert_eq!(Document::open(base.clone()).unwrap().page_sizes()[1], [800.0, 600.0]);
    let out = apply_edits(&base, &[delete(&[0])]).unwrap();
    qpdf_check(&out, "deleted-null.pdf");
    assert_eq!(Document::open(out).unwrap().page_sizes(), [[800.0, 600.0]]);
}

fn reorder(new_order: &[usize]) -> Edit {
    Edit::ReorderPages { new_order: new_order.to_vec() }
}

#[test]
fn reordering_pages_moves_their_content_sizes_and_renders_on_xref_table() {
    let base = fixture(TABLE);
    let before = Document::open(base.clone()).unwrap();
    let before_sizes = before.page_sizes();
    let before_texts: Vec<String> = (0..3).map(|i| before.text(i).text().to_string()).collect();
    let before_grey: Vec<_> = (0..3).map(|i| grey(&before, i)).collect();

    let out = apply_edits(&base, &[reorder(&[2, 0, 1])]).unwrap();
    qpdf_check(&out, "reordered-table.pdf");
    let after = Document::open(out).unwrap();
    assert_eq!(after.page_count(), 3);
    assert_eq!(after.page_sizes(), [before_sizes[2], before_sizes[0], before_sizes[1]]);
    assert_eq!(after.text(0).text(), before_texts[2]);
    assert_eq!(after.text(1).text(), before_texts[0]);
    assert_eq!(after.text(2).text(), before_texts[1]);
    assert_eq!(grey(&after, 0), before_grey[2]);
    assert_eq!(grey(&after, 1), before_grey[0]);
    assert_eq!(grey(&after, 2), before_grey[1]);
}

#[test]
fn reordering_a_nested_xref_stream_document_keeps_inherited_attributes_and_passes_qpdf() {
    let base = fixture(STREAM);
    let before = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[reorder(&[1, 0])]).unwrap();
    qpdf_check(&out, "reordered-stream.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/Type /XRef") && !tail.contains("trailer"), "an xref stream update:\n{tail}");
    let after = Document::open(out).unwrap();
    assert_eq!(after.page_sizes(), [[792.0, 612.0], [612.0, 792.0]], "inherited rotation kept on moved page");
    assert_eq!(after.text(0).text(), before.text(1).text());
    assert_eq!(after.text(1).text(), before.text(0).text());
    assert_eq!(grey(&after, 0), grey(&before, 1));
    assert_eq!(grey(&after, 1), grey(&before, 0));
    // Page 1 (now page 2) had a link to page 2 (now page 1).
    assert_eq!(jump_pages(&after, 1), [0], "link followed the moved page");
}

#[test]
fn outline_entries_and_links_follow_moved_pages_without_rewriting_them() {
    let base = fixture(TABLE);
    // Original pages [0, 1, 2] -> [2, 0, 1]: old 0 -> 1, old 1 -> 2, old 2 -> 0.
    let out = apply_edits(&base, &[reorder(&[2, 0, 1])]).unwrap();
    qpdf_check(&out, "reordered-outline.pdf");
    // No outline items needed rewriting because every page kept its object reference.
    assert_eq!(updated_item(&base, &out, "1 Introduction"), None);
    assert_eq!(updated_item(&base, &out, "2 Second Page"), None);
    assert_eq!(updated_item(&base, &out, "3 Conclusions"), None);

    let after = Document::open(out).unwrap();
    let entries = outline_pages(&after);
    assert!(entries.contains(&("1 Introduction".to_string(), Some(1))), "old page 1 -> 2: {entries:?}");
    assert!(entries.contains(&("2 Second Page".to_string(), Some(2))), "old page 2 -> 3: {entries:?}");
    // "3 Conclusions" uses a named destination pointing to old page 3 (now page 1).
    assert!(entries.contains(&("3 Conclusions".to_string(), Some(0))), "named dest followed: {entries:?}");

    // Old page 1 (now index 1) had links to [1, 2, 1, 2, 1] -> now [2, 0, 2, 0, 2].
    assert_eq!(jump_pages(&after, 1), [2, 0, 2, 0, 2]);
}

#[test]
fn invalid_reorders_are_refused_and_identity_or_chained_edits_compose() {
    let base = fixture(TABLE);
    assert_eq!(apply_edits(&base, &[reorder(&[0, 1, 3])]), Err(pdfcore::EditError::NoSuchPage(3)));
    assert_eq!(apply_edits(&base, &[reorder(&[0, 1])]), Err(pdfcore::EditError::BadOrder));
    assert_eq!(apply_edits(&base, &[reorder(&[0, 0, 1])]), Err(pdfcore::EditError::BadOrder));
    assert_eq!(apply_edits(&base, &[reorder(&[])]), Err(pdfcore::EditError::BadOrder));
    // After a delete leaves 2 pages, a reorder must match the shortened page count.
    assert_eq!(apply_edits(&base, &[delete(&[1]), reorder(&[0, 1, 2])]), Err(pdfcore::EditError::NoSuchPage(2)));
    assert_eq!(apply_edits(&base, &[delete(&[1]), reorder(&[0, 0])]), Err(pdfcore::EditError::BadOrder));
    // Identity reorder writes no update.
    assert!(apply_edits(&base, &[reorder(&[0, 1, 2])]).unwrap() == base);
    // Delete followed by reorder indexes into the shortened order.
    let before = Document::open(base.clone()).unwrap();
    let del_reord = apply_edits(&base, &[delete(&[1]), reorder(&[1, 0])]).unwrap();
    let after_dr = Document::open(del_reord.clone()).unwrap();
    assert_eq!(after_dr.page_count(), 2);
    assert_eq!(after_dr.text(0).text(), before.text(2).text());
    assert_eq!(after_dr.text(1).text(), before.text(0).text());
    qpdf_check(&del_reord, "deleted-then-reordered.pdf");
    // Reorder then rotate then delete composes in one incremental update.
    let out = apply_edits(&base, &[reorder(&[2, 1, 0]), rotate(&[0], 90), delete(&[1])]).unwrap();
    let after = Document::open(out.clone()).unwrap();
    assert_eq!(after.page_count(), 2);
    // Page 0 is old page 2 rotated +90; page 1 is old page 0.
    let sizes = before.page_sizes();
    assert_eq!(after.page_sizes(), [[sizes[2][1], sizes[2][0]], sizes[0]]);
    assert_eq!(after.text(1).text(), before.text(0).text());
    qpdf_check(&out, "reordered-chained.pdf");
    let tail = &out[base.len()..];
    assert_eq!(tail.windows(9).filter(|w| w == b"startxref").count(), 1, "one update");
}

/// The merge source: three pages (612 x 792, 400 x 500 inherited from a nested node, 612 x 792),
/// an outline, direct and named links, a note (see `make_fixture`).
const SOURCE: &str = "viewer-test-merge-source.pdf";

fn insert(at: usize, sources: &[&str]) -> Edit {
    Edit::InsertPages { at, sources: sources.iter().map(|s| fixture(s)).collect() }
}

fn first_line(doc: &Document, page: usize) -> String {
    doc.text(page).text().lines().next().unwrap_or_default().to_string()
}

#[test]
fn inserting_a_pdf_puts_its_pages_with_their_text_and_sizes_at_the_slot() {
    let doc = Document::open(apply_edits(&fixture(TABLE), &[insert(1, &[SOURCE])]).unwrap()).unwrap();
    assert_eq!(doc.page_count(), 6);
    let sizes = doc.page_sizes();
    assert_eq!(sizes[1..4], [[612.0, 792.0], [400.0, 500.0], [612.0, 792.0]]);
    assert_eq!(sizes[5], [792.0, 612.0], "the base's sideways page 3 last");
    assert_eq!(first_line(&doc, 0), "Viewer Test Document");
    assert_eq!(first_line(&doc, 1), "Merge source page one.", "an /ASCIIHexDecode stream still decodes");
    assert_eq!(first_line(&doc, 2), "Merge source page two.");
    assert_eq!(first_line(&doc, 3), "Merge source page three: the chapter.");
    let base = Document::open(fixture(TABLE)).unwrap();
    assert_eq!(doc.text(4).text(), base.text(1).text(), "the base's page 2 after them");
}

#[test]
fn inserted_pages_keep_their_comments_and_links_lead_to_the_copies_named_ones_too() {
    let base = fixture(TABLE);
    let out = apply_edits(&base, &[insert(1, &[SOURCE])]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    // Source page A links to C directly, B to C by the name "chapter", C back to A by GoTo.
    assert_eq!(jump_pages(&doc, 1), [3]);
    assert_eq!(jump_pages(&doc, 2), [3], "the named destination, resolved in the source");
    assert_eq!(jump_pages(&doc, 3), [1]);
    let to_c = doc.links(1).into_iter().next().unwrap().action;
    assert_eq!(to_c, pdfcore::Action::Jump(pdfcore::Destination { page: 3, left: Some(72.0), top: Some(80.0) }));
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(!tail.contains("(chapter)"), "no name left that the document doesn't have:\n{tail}");
    let notes: Vec<_> = doc.comments(1).into_iter().map(|c| c.text).collect();
    assert_eq!(notes, [Some("A note on the merged page".to_string())]);
    // The base's links follow their pages: page 1's first goes to page 2, now page 5.
    let before = Document::open(base).unwrap();
    assert_eq!(jump_pages(&before, 0)[0], 1);
    assert_eq!(jump_pages(&doc, 0)[0], 4);
    assert_eq!(jump_pages(&doc, 5), [0], "the base's page 3 still links to page 1");
}

/// The source's outline as `outline_pages` gives it, its pages counted from `first` (where its
/// page A ended up).
fn source_outline(first: usize) -> Vec<(String, Option<usize>)> {
    vec![
        ("Source one".into(), Some(first)),
        ("Source chapter".into(), Some(first + 2)),
        ("Source two".into(), Some(first + 1)),
    ]
}

#[test]
fn the_sources_outline_is_appended_to_the_documents_and_both_pass_qpdf() {
    let base = fixture(TABLE);
    let before = outline_pages(&Document::open(base.clone()).unwrap());
    let out = apply_edits(&base, &[insert(3, &[SOURCE])]).unwrap();
    qpdf_check(&out, "inserted-table.pdf");
    let doc = Document::open(out).unwrap();
    let mut want = before.clone();
    want.extend(source_outline(3));
    assert_eq!(outline_pages(&doc), want);
    let top: Vec<String> = doc.outline().into_iter().map(|e| e.title).collect();
    assert_eq!(top, ["Viewer Test Document", "2 Second Page", "Appendix", "Source one", "Source chapter"]);
}

#[test]
fn a_document_without_an_outline_gets_the_sources_on_an_xref_stream_that_passes_qpdf() {
    let base = fixture(STREAM);
    assert!(Document::open(base.clone()).unwrap().outline().is_empty());
    let out = apply_edits(&base, &[insert(0, &[SOURCE])]).unwrap();
    qpdf_check(&out, "inserted-stream.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/Type /XRef") && !tail.contains("trailer"), "an xref stream update");
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.page_count(), 5);
    assert_eq!(outline_pages(&doc), source_outline(0));
    assert_eq!(first_line(&doc, 3), "Compressed objects, page one.");
    assert_eq!(doc.page_sizes()[4], [792.0, 612.0], "the base's inherited /Rotate 90 kept");
    assert_eq!(doc.page_sizes()[1], [400.0, 500.0], "the source's inherited media box kept");
}

#[test]
fn several_sources_go_in_order_and_each_outline_is_appended() {
    let out = apply_edits(&fixture(STREAM), &[insert(2, &[SOURCE, SOURCE])]).unwrap();
    qpdf_check(&out, "inserted-twice.pdf");
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.page_count(), 8);
    assert_eq!(first_line(&doc, 2), "Merge source page one.");
    assert_eq!(first_line(&doc, 5), "Merge source page one.");
    assert_eq!(jump_pages(&doc, 5), [7], "the second copy's links lead within it");
    let mut want = source_outline(2);
    want.extend(source_outline(5));
    assert_eq!(outline_pages(&doc), want);
}

#[test]
fn encrypted_and_invalid_sources_are_refused() {
    let base = fixture(TABLE);
    let encrypted = insert(0, &["viewer-test-encrypted.pdf"]);
    assert_eq!(apply_edits(&base, &[encrypted]), Err(pdfcore::EditError::SourceEncrypted));
    let junk = Edit::InsertPages { at: 0, sources: vec![Arc::new(b"not a pdf".to_vec())] };
    assert_eq!(apply_edits(&base, &[junk]), Err(pdfcore::EditError::SourceInvalid));
    assert_eq!(pdfcore::source_page_count(&fixture(SOURCE)), Ok(3));
    assert_eq!(
        pdfcore::source_page_count(&fixture("viewer-test-encrypted.pdf")),
        Err(pdfcore::EditError::SourceEncrypted)
    );
    assert_eq!(apply_edits(&base, &[insert(4, &[SOURCE])]), Err(pdfcore::EditError::NoSuchPage(4)));
}

#[test]
fn inserted_pages_take_later_edits_and_a_deleted_ones_entries_become_headings() {
    let base = fixture(TABLE);
    // Turn source page A (now page 1), then delete source page C (now page 3).
    let out = apply_edits(&base, &[insert(1, &[SOURCE]), rotate(&[1], 90), delete(&[3])]).unwrap();
    qpdf_check(&out, "inserted-edited.pdf");
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.page_count(), 5);
    assert_eq!(doc.page_sizes()[1], [792.0, 612.0], "page A turned");
    assert!(jump_pages(&doc, 1).is_empty(), "A's link to the deleted C leads nowhere");
    let outline = outline_pages(&doc);
    assert_eq!(
        outline[outline.len() - 3..],
        [
            ("Source one".to_string(), Some(1)),
            ("Source chapter".to_string(), None),
            ("Source two".to_string(), Some(2)),
        ]
    );
    // Moving an inserted page to the front.
    let out = apply_edits(&base, &[insert(3, &[SOURCE]), reorder(&[4, 0, 1, 2, 3, 5])]).unwrap();
    let doc = Document::open(out).unwrap();
    assert_eq!(first_line(&doc, 0), "Merge source page two.");
}

#[test]
fn an_inserted_page_inherits_nothing_from_the_documents_root_node() {
    // The document's root node turns, crops and gives resources to its pages; the source's page
    // has none of those of its own, so must stay upright, uncropped and without them.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] /CropBox [0 0 300 400] /Rotate 90 /Resources << /Font << >> >> >>",
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ]);
    let source = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ]);
    let ins = Edit::InsertPages { at: 1, sources: vec![source] };
    let out = apply_edits(&base, std::slice::from_ref(&ins)).unwrap();
    qpdf_check(&out, "inserted-under-inheriting-root.pdf");
    assert_eq!(Document::open(out).unwrap().page_sizes(), [[400.0, 300.0], [200.0, 100.0]]);
    let out = apply_edits(&base, &[ins, rotate(&[1], 90)]).unwrap();
    assert_eq!(Document::open(out).unwrap().page_sizes()[1], [100.0, 200.0], "a quarter turn from upright");
}

/// A two-page source whose first page links to the second by an indirect named destination,
/// and whose one outline entry leads to the second by an indirect GoTo action.
fn indirect_source() -> Bytes {
    pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /Dests << /Names [(far) [4 0 R /Fit]] >> >> /Outlines 8 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >>",
        "<< /Type /Page /Parent 2 0 R /Annots [5 0 R] >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Annot /Subtype /Link /Rect [0 0 50 50] /Dest 6 0 R >>",
        "(far)",
        "<< /S /GoTo /D [4 0 R /Fit] >>",
        "<< /Type /Outlines /First 9 0 R /Last 9 0 R /Count 1 >>",
        "<< /Title (Far) /Parent 8 0 R /A 7 0 R >>",
    ])
}

#[test]
fn indirect_destinations_and_actions_resolve_and_lead_nowhere_once_their_page_goes() {
    // The document's outline has two entries and no /Count, as one where none is open may.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Outlines /First 6 0 R /Last 7 0 R >>",
        "<< /Title (A) /Parent 5 0 R /Next 7 0 R /Dest [3 0 R /Fit] >>",
        "<< /Title (B) /Parent 5 0 R /Prev 6 0 R /Dest [3 0 R /Fit] >>",
    ]);
    let ins = Edit::InsertPages { at: 1, sources: vec![indirect_source()] };
    let out = apply_edits(&base, std::slice::from_ref(&ins)).unwrap();
    qpdf_check(&out, "inserted-indirect.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/Count 3"), "two entries before, one more:\n{tail}");
    let doc = Document::open(out).unwrap();
    assert_eq!(jump_pages(&doc, 1), [2], "the indirect name resolved");
    assert_eq!(outline_pages(&doc)[2], ("Far".to_string(), Some(2)), "the indirect action followed");
    let out = apply_edits(&base, &[ins, delete(&[2])]).unwrap();
    qpdf_check(&out, "inserted-indirect-deleted.pdf");
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(!tail.contains("null"), "no destination left leading to null:\n{tail}");
    let doc = Document::open(out).unwrap();
    assert_eq!(outline_pages(&doc)[2], ("Far".to_string(), None), "a heading now");
}

/// One edit attaching `files` (name, data), with no modification date.
fn attach(files: &[(&str, &[u8])]) -> Edit {
    Edit::AttachFiles { files: files.iter().map(|(name, data)| NewFile::new(name, data, None)).collect() }
}

/// Each attached file of `doc` as "name | size", in the document's order.
fn files(doc: &Document) -> Vec<String> {
    doc.attached_files()
        .iter()
        .map(|f| format!("{} | {}", f.name, f.size.map_or("-".into(), |s| s.0.to_string())))
        .collect()
}

/// The data of `doc`'s attached files named `name`, in the document's order.
fn data_of(doc: &Document, name: &str) -> Vec<Option<Vec<u8>>> {
    let files = doc.attached_files();
    (0..files.len()).filter(|&i| files[i].name == name).map(|i| doc.attached_file_data(i)).collect()
}

#[test]
fn a_file_attached_to_a_document_without_names_is_listed_and_reads_back() {
    let base = fixture(TABLE);
    let out = apply_edits(&base, &[attach(&[("notes.txt", b"Remember the milk.")])]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(files(&doc), ["notes.txt | 18"]);
    assert_eq!(data_of(&doc, "notes.txt"), [Some(b"Remember the milk.".to_vec())]);
    assert_eq!(doc.page_count(), 3, "the pages stay");
    let tail = String::from_utf8_lossy(&out[base.len()..]);
    assert!(tail.contains("/FlateDecode"), "the file is compressed");
    assert!(tail.contains("/Type /EmbeddedFile") && !tail.contains("/Subtype"), "{tail}");
    qpdf_check(&out, "attached-table.pdf");
}

#[test]
fn a_file_joins_a_nested_tree_and_one_of_a_name_already_there_goes_alongside() {
    let base = fixture("viewer-test-attached-files.pdf");
    let before = Document::open(base.clone()).unwrap();
    let out = apply_edits(&base, &[attach(&[("report.pdf", b"%PDF-1.7 third")])]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    let mut names: Vec<String> = doc.attached_files().into_iter().map(|f| f.name).collect();
    names.sort();
    assert_eq!(
        names,
        ["Summary.txt", "Zoë's notes.txt", "broken.bin", "budget.xlsx", "report.pdf", "report.pdf", "report.pdf"]
    );
    let reports: Vec<Option<Vec<u8>>> = data_of(&doc, "report.pdf");
    for report in [b"%PDF-1.7 draft", b"%PDF-1.7 final", b"%PDF-1.7 third"] {
        assert!(reports.contains(&Some(report.to_vec())), "{}", String::from_utf8_lossy(report));
    }
    assert_eq!(data_of(&doc, "budget.xlsx"), data_of(&before, "budget.xlsx"), "the others read as before");
    qpdf_check(&out, "attached-nested.pdf");
}

#[test]
fn files_attached_by_several_edits_on_an_xref_stream_document_all_stay() {
    let base = fixture(STREAM);
    let edits =
        [attach(&[("a.txt", b"first"), ("Zoë.txt", b"second")]), insert(1, &[SOURCE]), attach(&[("a.txt", b"third")])];
    let out = apply_edits(&base, &edits).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    let mut listed = files(&doc);
    listed.sort();
    assert_eq!(listed, ["Zoë.txt | 6", "a.txt | 5", "a.txt | 5"]);
    assert_eq!(data_of(&doc, "Zoë.txt"), [Some(b"second".to_vec())]);
    let mut a = data_of(&doc, "a.txt");
    a.sort();
    assert_eq!(a, [Some(b"first".to_vec()), Some(b"third".to_vec())]);
    assert!(doc.outline().iter().any(|e| e.title == "Source one"), "the inserted outline stays in the catalog");
    qpdf_check(&out, "attached-stream.pdf");
}

#[test]
fn an_attached_file_keeps_its_modification_date_and_an_empty_file_its_size() {
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_794_834_180);
    let edit = Edit::AttachFiles {
        files: vec![NewFile::new("dated.txt", b"x", Some(modified)), NewFile::new("empty.txt", b"", None)],
    };
    let doc = Document::open(apply_edits(&fixture(TABLE), &[edit]).unwrap()).unwrap();
    let dated = doc.attached_files().into_iter().find(|f| f.name == "dated.txt").unwrap();
    assert_eq!(dated.modified.map(|d| d.to_string()).as_deref(), Some("2026-11-16 13:03"));
    assert_eq!(data_of(&doc, "empty.txt"), [Some(Vec::new())]);
}

#[test]
fn attaching_needs_a_document_that_can_change() {
    let edit = attach(&[("a.txt", b"a")]);
    assert_eq!(apply_edits(&fixture("viewer-test-encrypted.pdf"), &[edit]), Err(EditError::Encrypted));
    assert!(apply_edits(&fixture(TABLE), &[Edit::AttachFiles { files: Vec::new() }]).unwrap() == fixture(TABLE));
}

#[test]
fn a_names_object_of_its_own_gets_the_files_and_keeps_its_other_trees() {
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names 5 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Annots [6 0 R] >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Dests << /Names [(top) [3 0 R /XYZ 0 800 0]] >> >>",
        "<< /Type /Annot /Subtype /Link /Rect [0 0 100 100] /Dest (top) >>",
    ]);
    let out = apply_edits(&base, &[attach(&[("a.txt", b"a")])]).unwrap();
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(
        tail.contains("5 0 obj") && !tail.contains("1 0 obj"),
        "the /Names object changes, not the catalog: {tail}"
    );
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(files(&doc), ["a.txt | 1"]);
    assert_eq!(doc.links(0).len(), 1, "the named destination still leads somewhere");
    qpdf_check(&out, "attached-names-object.pdf");
}

#[test]
fn an_entry_whose_key_is_an_object_of_its_own_stays_when_a_file_is_attached() {
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [5 0 R 6 0 R] >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "(old.txt)",
        "<< /Type /Filespec /F (old.txt) >>",
    ]);
    assert_eq!(files(&Document::open(base.clone()).unwrap()), ["old.txt | -"], "listed before");
    let doc = Document::open(apply_edits(&base, &[attach(&[("new.txt", b"n")])]).unwrap()).unwrap();
    assert_eq!(files(&doc), ["new.txt | 1", "old.txt | -"]);
}

#[test]
fn a_key_that_reads_as_a_new_files_name_isnt_written_twice() {
    // Key bytes 0x18 read as "˘" in PDFDocEncoding; a file named "a\u{18}" mustn't take them.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(a\\030) << /F (x.txt) >>] >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ]);
    let out = apply_edits(&base, &[attach(&[("a\u{18}", b"n"), ("a˘", b"m")])]).unwrap();
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert_eq!(tail.matches("(a\\030)").count(), 1, "the old key once: {tail}");
    assert_eq!(Document::open(out).unwrap().attached_files().len(), 3);
    qpdf_check(&apply_edits(&base, &[attach(&[("a˘", b"m")])]).unwrap(), "attached-key-clash.pdf");
}

#[test]
fn a_name_with_nothing_to_show_is_attached_as_attachment() {
    let doc = Document::open(apply_edits(&fixture(TABLE), &[attach(&[(" \n ", b"n")])]).unwrap()).unwrap();
    assert_eq!(files(&doc), ["attachment | 1"]);
    assert_eq!(NewFile::new(" a\nb ", b"", None).name(), "a b", "on one line, as listed");
}

/// One edit removing the attached file at `index` in the document's order.
fn remove_file(index: usize) -> Edit {
    Edit::RemoveAttachedFile { index }
}

#[test]
fn a_file_removed_from_a_nested_tree_goes_and_the_others_stay() {
    let base = fixture("viewer-test-attached-files.pdf");
    let before = Document::open(base.clone()).unwrap();
    let names = |doc: &Document| doc.attached_files().into_iter().map(|f| f.name).collect::<Vec<_>>();
    assert_eq!(names(&before)[2], "budget.xlsx");
    let out = apply_edits(&base, &[remove_file(2)]).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    let mut left = names(&doc);
    left.sort();
    assert_eq!(left, ["Summary.txt", "Zoë's notes.txt", "broken.bin", "report.pdf", "report.pdf"]);
    let mut reports = data_of(&doc, "report.pdf");
    reports.sort();
    assert_eq!(reports, [Some(b"%PDF-1.7 draft".to_vec()), Some(b"%PDF-1.7 final".to_vec())]);
    assert_eq!(doc.page_count(), 1);
    qpdf_check(&out, "removed-nested.pdf");
}

/// A one-page document whose catalog says `catalog_extra`, with attached files `a.txt` (object
/// 5) and `b.txt` (6) and then `objects_extra` from object 7 on.
fn two_files(catalog_extra: &str, objects_extra: &[&str]) -> Bytes {
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(a.txt) 5 0 R (b.txt) 6 0 R] >> >>{catalog_extra} >>"
    );
    let mut objects = vec![
        catalog.as_str(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Filespec /F (a.txt) >>",
        "<< /Type /Filespec /F (b.txt) >>",
    ];
    objects.extend_from_slice(objects_extra);
    pdf_of(&objects)
}

#[test]
fn a_removed_file_leaves_the_catalogs_associated_files_too() {
    let base = two_files(" /AF [5 0 R 6 0 R]", &[]);
    let out = apply_edits(&base, &[remove_file(0)]).unwrap();
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/AF [6 0 R]"), "{tail}");
    assert_eq!(files(&Document::open(out.clone()).unwrap()), ["b.txt | -"]);
    qpdf_check(&out, "removed-af.pdf");

    // An /AF array that's an object of its own changes there.
    let base = two_files(" /AF 7 0 R", &["[5 0 R 6 0 R]"]);
    let out = apply_edits(&base, &[remove_file(1)]).unwrap();
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("7 0 obj\n[5 0 R]"), "{tail}");
    assert_eq!(files(&Document::open(out.clone()).unwrap()), ["a.txt | -"]);
    qpdf_check(&out, "removed-af-object.pdf");
}

#[test]
fn a_files_place_counts_only_listed_files_as_the_edits_before_left_them() {
    // An entry that leads nowhere comes first: it isn't listed, so place 0 is a.txt.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(0.txt) 9 0 R (a.txt) 5 0 R (b.txt) 6 0 R] >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Filespec /F (a.txt) >>",
        "<< /Type /Filespec /F (b.txt) >>",
    ]);
    let doc = |edits: &[Edit]| Document::open(apply_edits(&base, edits).unwrap()).unwrap();
    assert_eq!(files(&doc(&[remove_file(0)])), ["b.txt | -"]);
    // After an attach the list is by key: a.txt, aa.txt, b.txt. 0.txt leads nowhere, and
    // isn't written: the update's new objects could take its number (9 here).
    let edits = [attach(&[("aa.txt", b"new")]), remove_file(1)];
    assert_eq!(files(&doc(&edits)), ["a.txt | -", "b.txt | -"], "the new file went");
    // A file removed frees its name.
    let out = apply_edits(&base, &[remove_file(0), attach(&[("a.txt", b"again")])]).unwrap();
    assert!(!String::from_utf8_lossy(&out).contains("a.txt (2)"));
    assert_eq!(files(&Document::open(out).unwrap()), ["a.txt | 5", "b.txt | -"]);
    assert_eq!(apply_edits(&base, &[remove_file(2)]), Err(EditError::NoSuchFile(2)));
    assert_eq!(apply_edits(&base, &[remove_file(0), remove_file(1)]), Err(EditError::NoSuchFile(1)));
}

#[test]
fn files_attached_and_removed_on_an_xref_stream_document_pass_qpdf_check() {
    let base = fixture(STREAM);
    let edits = [attach(&[("a.txt", b"first"), ("b.txt", b"second")]), remove_file(0), attach(&[("c.txt", b"c")])];
    let out = apply_edits(&base, &edits).unwrap();
    let doc = Document::open(out.clone()).unwrap();
    assert_eq!(files(&doc), ["b.txt | 6", "c.txt | 1"]);
    assert_eq!(data_of(&doc, "b.txt"), [Some(b"second".to_vec())]);
    qpdf_check(&out, "removed-stream.pdf");
}

#[test]
fn removing_needs_a_document_that_can_change() {
    let base = fixture("viewer-test-encrypted.pdf");
    assert_eq!(apply_edits(&base, &[remove_file(0)]), Err(EditError::Encrypted));
}

#[test]
fn an_empty_attach_changes_nothing_among_other_edits() {
    // A tree out of key order: place 0 is b.txt until an edit rewrites the tree.
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(b.txt) 5 0 R (a.txt) 6 0 R] >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Filespec /F (b.txt) >>",
        "<< /Type /Filespec /F (a.txt) >>",
    ]);
    let none = Edit::AttachFiles { files: Vec::new() };
    let out = apply_edits(&base, &[none.clone(), remove_file(0)]).unwrap();
    assert_eq!(files(&Document::open(out).unwrap()), ["a.txt | -"], "b.txt went, as listed first");
    let out = apply_edits(&fixture(TABLE), &[rotate(&[0], 90), none]).unwrap();
    assert!(!String::from_utf8_lossy(&out).contains("/EmbeddedFiles"), "no tree written");
}

#[test]
fn a_file_specification_another_key_still_names_stays_in_the_associated_files() {
    let base = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(a.txt) 5 0 R (b.txt) 5 0 R] >> >> /AF [5 0 R] >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Filespec /F (shared.txt) >>",
    ]);
    let out = apply_edits(&base, &[remove_file(0)]).unwrap();
    let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
    assert!(tail.contains("/AF [5 0 R]"), "the catalog's /AF keeps it: {tail}");
    assert_eq!(Document::open(out).unwrap().attached_files().len(), 1);
}

#[test]
fn removing_the_last_associated_file_takes_af_out_rather_than_leaving_it_empty() {
    for (catalog, objects) in [(" /AF [5 0 R]", &[][..]), (" /AF 7 0 R", &["[5 0 R]"][..])] {
        let base = two_files(catalog, objects);
        let out = apply_edits(&base, &[remove_file(0)]).unwrap();
        let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
        assert!(!tail.contains("/AF") && !tail.contains("[]"), "{catalog}: {tail}");
        qpdf_check(&out, "removed-last-af.pdf");
    }
}
