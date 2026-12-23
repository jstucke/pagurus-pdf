//! Shared helpers for `pdfcore` integration tests.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use pdfcore::{Bytes, Comment, Document};

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

/// Runs `qpdf --check` on `pdf`: it must find no errors and no warnings. Skipped (with a note)
/// where `qpdf` isn't installed.
#[allow(dead_code)]
pub fn qpdf_check(pdf: &[u8], name: &str) {
    qpdf_check_but(pdf, name, None);
}

/// [`qpdf_check`], but warnings that contain `expected` (ones `qpdf` gives the base too) pass.
#[allow(dead_code)]
pub fn qpdf_check_but(pdf: &[u8], name: &str, expected: Option<&str>) {
    check(pdf, name, expected, "");
}

/// [`qpdf_check`] of a document that opens with `password`.
#[allow(dead_code)]
pub fn qpdf_check_with_password(pdf: &[u8], name: &str, password: &str) {
    check(pdf, name, None, password);
}

/// [`qpdf_check_but`] of a document that opens with `password`.
#[allow(dead_code)]
pub fn qpdf_check_but_with_password(pdf: &[u8], name: &str, expected: &str, password: &str) {
    check(pdf, name, Some(expected), password);
}

/// `pdf`, which opens with `password`, decrypted and its streams uncompressed by qpdf: an
/// independent reading of what was encrypted. None where qpdf isn't installed.
#[allow(dead_code)]
pub fn qpdf_decrypted(pdf: &[u8], password: &str) -> Option<Vec<u8>> {
    let n = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pdfcore-qpdf-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (input, output) = (dir.join("in.pdf"), dir.join("out.pdf"));
    std::fs::write(&input, pdf).unwrap();
    let status = std::process::Command::new("qpdf")
        .arg(format!("--password={password}"))
        .args(["--decrypt", "--stream-data=uncompress", "--"])
        .arg(&input)
        .arg(&output)
        .status();
    let out = match status {
        Ok(s) => {
            assert!(s.success(), "qpdf --decrypt");
            std::fs::read(&output).unwrap()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("qpdf isn't installed: not decrypted");
            std::fs::remove_dir_all(&dir).ok();
            return None;
        }
        Err(e) => panic!("running qpdf: {e}"),
    };
    std::fs::remove_dir_all(&dir).ok();
    Some(out)
}

/// [`qpdf_check_but`], opening `pdf` with `password`.
fn check(pdf: &[u8], name: &str, expected: Option<&str>, password: &str) {
    // A directory per call: tests run in parallel, and each removes its directory again.
    let n = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pdfcore-qpdf-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    let out = match std::process::Command::new("qpdf")
        .arg("--check")
        .arg(format!("--password={password}"))
        .arg("--")
        .arg(&path)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("qpdf isn't installed: skipping its check of {name}");
            std::fs::remove_file(&path).ok();
            std::fs::remove_dir(&dir).ok();
            return;
        }
        Err(e) => panic!("running qpdf: {e}"),
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let unexpected = text.lines().any(|l| l.starts_with("WARNING:") && expected.is_none_or(|e| !l.contains(e)));
    // qpdf exits with 3 for warnings only.
    let ok = out.status.success() || (expected.is_some() && out.status.code() == Some(3));
    assert!(ok && !unexpected, "qpdf --check {name} ({}):\n{text}", path.display());
    std::fs::remove_file(&path).ok();
    std::fs::remove_dir(&dir).ok();
}

/// Where the last `needle` in `pdf` ends.
#[allow(dead_code)]
pub fn after_last(pdf: &[u8], needle: &[u8]) -> usize {
    pdf.windows(needle.len()).rposition(|w| w == needle).unwrap() + needle.len()
}

/// The last trailer's `/Size`, and where its digits are.
#[allow(dead_code)]
pub fn size_of(pdf: &[u8]) -> (u32, Range<usize>) {
    let at = after_last(pdf, b"/Size ");
    let end = at + pdf[at..].iter().take_while(|b| b.is_ascii_digit()).count();
    (std::str::from_utf8(&pdf[at..end]).unwrap().parse().unwrap(), at..end)
}

/// `pdf` with `size` as its last trailer's `/Size`. An xref stream gets an `/Index` that names
/// all its entries, which would end at the `/Size` without one. The section starts where it did.
#[allow(dead_code)]
pub fn with_size(pdf: &[u8], size: u32) -> pdfcore::Bytes {
    let (right, at) = size_of(pdf);
    let is_stream = pdf[at.start..].starts_with(format!("{right} /W").as_bytes());
    let index = if is_stream { format!(" /Index [0 {right}]") } else { String::new() };
    std::sync::Arc::new([&pdf[..at.start], format!("{size}{index}").as_bytes(), &pdf[at.end..]].concat())
}

/// What a document shows and holds: each page's size, text, comments and look, and its files.
#[allow(dead_code)]
pub type Content = (Vec<([f32; 2], String, Vec<Comment>, Vec<u8>)>, Vec<(String, Option<Vec<u8>>)>);

#[allow(dead_code)]
pub fn content(pdf: &Bytes) -> Content {
    let doc = Document::open(pdf.clone()).unwrap();
    let sizes = doc.page_sizes();
    let page = |p| (sizes[p], doc.text(p).text().to_string(), doc.comments(p), doc.render(p, 0.5).rgba);
    let files = doc.attached_files().into_iter().enumerate();
    let files = files.map(|(i, f)| (f.name, doc.attached_file_data(i))).collect();
    ((0..sizes.len()).map(page).collect(), files)
}

/// Where the last xref table of `pdf`, which starts at object 0, has its entries, and how many.
#[allow(dead_code)]
pub fn table_of(pdf: &[u8]) -> (usize, usize) {
    let count = after_last(pdf, b"\nxref\n0 ");
    let digits = pdf[count..].iter().take_while(|b| b.is_ascii_digit()).count();
    let entries = count + pdf[count..].iter().position(|&b| b == b'\n').unwrap() + 1;
    (entries, std::str::from_utf8(&pdf[count..count + digits]).unwrap().parse().unwrap())
}

/// `pdf`, whose last xref table starts at object 0, without the last `missing` entries there, and a
/// wrong offset for each of objects `astray`.
#[allow(dead_code)]
pub fn without_entries(pdf: &[u8], missing: usize, astray: &[usize]) -> Bytes {
    let mut pdf = pdf.to_vec();
    let (entries, count) = table_of(&pdf);
    for n in astray {
        pdf[entries + 20 * n..][..10].copy_from_slice(b"0000000003");
    }
    let kept = count - missing;
    let start = after_last(&pdf, b"\nxref\n0 ");
    let (from, to) = (entries + 20 * kept, entries + 20 * count);
    let table = [format!("{kept}\n").as_bytes(), &pdf[entries..from]].concat();
    std::sync::Arc::new([&pdf[..start], &table, &pdf[to..]].concat())
}
