//! Shared helpers for `pdfcore` integration tests.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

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
