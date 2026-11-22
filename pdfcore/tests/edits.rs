//! Round trips through the edit list: `apply_edits` over a fixture's bytes, then
//! `Document::open` on the result, on both xref kinds (a traditional xref table, and an xref
//! stream with compressed objects).

use std::sync::Arc;

use pdfcore::{Bytes, Document, Edit, apply_edits};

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
