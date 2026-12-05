//! Checks on the real forms in `sample-PDFs/` (local, untracked). Each test skips, with a note,
//! when the files aren't there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfcore::{Document, FormPackets};
use xfa::{Form, Packets, ReadError};

/// The stored checksum of the first target form (the travel-expense form analyzed in
/// `sample-PDFs/XFA-test/`), which identifies it whatever its file is called.
const FIRST_TARGET: &str = "SKdwt0KARszumNXDSu1Yi763kVk=";

/// The checksums known to be reproduced (spec "Testing Decisions"): the first target form's,
/// `Formatix_Beispiel_2D_Barcode_RE.pdf`'s and `Formular_Versicherungsrechner_neu_2018_RE.pdf`'s.
const KNOWN_CHECKSUMS: [&str; 3] = [FIRST_TARGET, "SbNyY4cqyaIq2/a/U0hIUR0Ec40=", "yPLdhWvQ8TDoPsO55x5LJ92B/bE="];

/// Every PDF under `sample-PDFs/` with packets of a dynamic form, with its path.
fn sample_forms() -> Vec<(PathBuf, FormPackets)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample-PDFs");
    let mut pdfs = Vec::new();
    collect_pdfs(&dir, &mut pdfs);
    pdfs.sort();
    pdfs.into_iter()
        .filter_map(|path| {
            let doc = Document::open(Arc::new(std::fs::read(&path).ok()?)).ok()?;
            Some((path, doc.form_packets()?.ok()?))
        })
        .collect()
}

fn collect_pdfs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_pdfs(&path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            out.push(path);
        }
    }
}

fn packets(p: &FormPackets) -> Packets<'_> {
    Packets {
        template: p.get("template").unwrap_or_default(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    }
}

/// The checksum a form packet stores.
fn stored_checksum(p: &FormPackets) -> Option<String> {
    let form = xfa::xml::Xml::parse(p.get("form")?)?;
    form.attr(form.root(), "checksum").map(Into::into)
}

#[test]
fn stored_checksums_are_reproduced() {
    let mut checked = Vec::new();
    for (path, p) in sample_forms() {
        let Some(stored) = stored_checksum(&p) else { continue };
        let computed = xfa::checksum(p.get("template").unwrap(), p.get("datasets").unwrap_or_default());
        assert_eq!(computed, stored, "{}", path.display());
        checked.push(stored);
    }
    if checked.is_empty() {
        eprintln!("skipped: no form with a stored checksum under sample-PDFs/");
    }
    let missing: Vec<&str> = KNOWN_CHECKSUMS.iter().copied().filter(|k| !checked.iter().any(|c| c == k)).collect();
    if !missing.is_empty() {
        eprintln!("not under sample-PDFs/, so not checked: the forms with checksums {missing:?}");
    }
}

#[test]
fn the_target_forms_read_and_the_others_name_their_gaps() {
    let forms = sample_forms();
    if forms.is_empty() {
        eprintln!("skipped: no dynamic forms under sample-PDFs/");
        return;
    }
    for (path, p) in &forms {
        let name = path.file_name().unwrap().to_string_lossy();
        let read = Form::read(&packets(p));
        eprintln!("{name}: {:?}", read.as_ref().map(|f| f.state_applied()).map_err(|e| e.clone()));
        let first_target = stored_checksum(p).as_deref() == Some(FIRST_TARGET);
        if first_target || name == "Beispiel_Projekt_2018.pdf" {
            let form = read.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(form.state_applied(), first_target, "{name}");
        } else if name.starts_with("Formatix") || name.starts_with("Formular_Versicherungsrechner") {
            assert!(matches!(read, Err(ReadError::Unsupported(_))), "{name}");
        }
    }
}
