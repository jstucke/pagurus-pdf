//! Checks on the real forms in `sample-PDFs/` (local, untracked). Each test skips, with a note,
//! when the files aren't there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

mod common;

use common::{named_children, opened, snapshot};
use pdfcore::{Document, FormPackets};
use xfa::{Form, NodeId, Outcome, Packets, Presence, Problem, ReadError};

/// The stored checksum of the first target form (the travel-expense form analyzed in
/// `sample-PDFs/XFA-test/`), which identifies it whatever its file is called.
const FIRST_TARGET: &str = "SKdwt0KARszumNXDSu1Yi763kVk=";

/// The checksums known to be reproduced (spec "Testing Decisions"): the first target form's,
/// `Formatix_Beispiel_2D_Barcode_RE.pdf`'s and `Formular_Versicherungsrechner_neu_2018_RE.pdf`'s.
const KNOWN_CHECKSUMS: [&str; 3] = [FIRST_TARGET, "SbNyY4cqyaIq2/a/U0hIUR0Ec40=", "yPLdhWvQ8TDoPsO55x5LJ92B/bE="];

/// The stored checksum of the first target form filled in and saved by Adobe Reader (test file C
/// of the analysis).
const SAVED_BY_READER: &str = "/JfjW08lIGX07iIcL7VF6AfyasQ=";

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

/// Runs `qpdf --check` on `pdf`: no errors or warnings. Skipped where `qpdf` isn't installed.
fn qpdf_check(pdf: &[u8], name: &str) {
    let dir = std::env::temp_dir().join(format!("xfa-qpdf-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    let out = std::process::Command::new("qpdf").arg("--check").arg("--").arg(&path).output();
    std::fs::remove_dir_all(&dir).ok();
    let out = match out {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return eprintln!("qpdf isn't installed: not checked"),
        Err(e) => panic!("running qpdf: {e}"),
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && !text.lines().any(|l| l.starts_with("WARNING:")), "qpdf --check {name}:\n{text}");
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

/// The first node named `name`, in template order.
fn find(form: &Form, name: &str) -> NodeId {
    find_all(form, name).into_iter().next().unwrap_or_else(|| panic!("no {name}"))
}

/// Every node named `name`, in template order.
fn find_all(form: &Form, name: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![form.root()];
    while let Some(n) = stack.pop() {
        if form.node(n).name.as_deref() == Some(name) {
            out.push(n);
        }
        stack.extend(form.node(n).children.iter().rev());
    }
    out
}

/// The saved item of dropdown `id` shown as `display`.
fn saved(form: &Form, id: NodeId, display: &str) -> String {
    let items = form.items(id);
    items.into_iter().find(|(d, _)| d == display).unwrap_or_else(|| panic!("no item {display:?}")).1
}

/// A target form, read and its scripts opened, with no script failing on the way.
fn open_target(p: &FormPackets) -> (Form, Outcome) {
    let mut form = Form::read(&packets(p)).unwrap();
    let outcome = form.open();
    assert_eq!(outcome.errors, Vec::<String>::new(), "opening");
    (form, outcome)
}

#[test]
fn the_first_target_forms_rules_work() {
    let Some((_, p)) = sample_forms().into_iter().find(|(_, p)| stored_checksum(p).as_deref() == Some(FIRST_TARGET))
    else {
        return eprintln!("skipped: the first target form isn't under sample-PDFs/");
    };
    let (mut form, _) = open_target(&p);
    let presence = |form: &Form, name: &str| form.node(find(form, name)).presence;
    let mut errors = Vec::new();
    let mut check = |out: Outcome| {
        errors.extend(out.errors);
        out.messages
    };

    // Rule 3: "Anderer Ort" shows the address, another place hides it ("Anderer Ort " with a
    // space in one of them).
    let from = find(&form, "AnreiseAbfahrtsort");
    let other = saved(&form, from, "Anderer Ort");
    check(form.choose(from, Some(other)));
    assert_eq!(presence(&form, "Anreise_AbfahrtrandererOrt_AUS"), Presence::Visible);
    let home = saved(&form, from, "Wohnort");
    check(form.choose(from, Some(home)));
    assert_eq!(presence(&form, "Anreise_AbfahrtrandererOrt_AUS"), Presence::Hidden);
    let back = find(&form, "RueckreiseAbfahrtsort");
    let other = saved(&form, back, "Anderer Ort ");
    check(form.choose(back, Some(other)));
    assert_eq!(presence(&form, "RueckreiseAbfahrAndererOrt_AUS"), Presence::Visible);

    // Rule 4: another business trip added and removed.
    let trips = |form: &Form| find_all(form, "subZwischenueberschriftsbereich_WeitersDG").len();
    let before = trips(&form);
    let id = find(&form, "DGhinzu");
    check(form.press(id));
    assert_eq!(trips(&form), before + 1);
    let added = *find_all(&form, "subZwischenueberschriftsbereich_WeitersDG").last().unwrap();
    let in_added = |form: &Form, name: &str| {
        find_all(form, name).into_iter().find(|&n| {
            let mut at = Some(n);
            while let Some(a) = at {
                if a == added {
                    return true;
                }
                at = form.node(a).parent;
            }
            false
        })
    };
    let from2 = in_added(&form, "AnreiseAbfahrtsort").expect("its own dropdown");
    let other = saved(&form, from2, "Anderer Ort");
    check(form.choose(from2, Some(other)));
    let address = in_added(&form, "AnreiseAbfahrtGenaueAdresse_AUS").unwrap();
    assert_eq!(form.node(address).presence, Presence::Visible, "rule 3 in the added trip");
    let id = find(&form, "DGweg");
    check(form.press(id));
    assert_eq!(trips(&form), before);

    // Rules 2 and 5: leaving the trip's start copies it into the first meals row; meals rows
    // up to 5.
    let start = find(&form, "Reisebeginn");
    check(form.commit_text(start, "2026-12-04"));
    let day = find(&form, "Datumsfeld_Verpflegung");
    assert_eq!(form.value(day).as_deref(), Some("2026-12-04"));
    let meals = find_all(&form, "Verpflegung").into_iter().find(|&n| form.node(n).kind == xfa::Kind::Subform).unwrap();
    assert_eq!(named_children(&form, meals, "Zeile1").len(), 1);
    let mut messages = Vec::new();
    for _ in 0..5 {
        let row = named_children(&form, meals, "Zeile1")[0];
        let add = named_children(&form, row, "Teilformularschaltfläche1hinzufügen")[0];
        messages.extend(check(form.press(add)));
    }
    assert_eq!(named_children(&form, meals, "Zeile1").len(), 5);
    assert_eq!(messages.len(), 1, "the fifth press says the limit is reached: {messages:?}");

    // Rule 6: the means of transport fills the documents and shows the kilometers.
    let means = find(&form, "DropdownBefoerderungsmittel");
    let car = saved(&form, means, "Privat-PKW");
    check(form.choose(means, Some(car)));
    assert_eq!(form.value(find(&form, "EinzureichendeDokumente")).as_deref(), Some("Begründung"));
    assert_eq!(presence(&form, "GefahreneKM_AUS"), Presence::Visible);
    let train = saved(&form, means, "Bahn");
    check(form.choose(means, Some(train)));
    assert_eq!(form.value(find(&form, "EinzureichendeDokumente")).as_deref(), Some("Ticket "));
    assert_eq!(presence(&form, "GefahreneKM_AUS"), Presence::Hidden);
    let other = find(&form, "DropdownWeiterePos");
    let hotel = saved(&form, other, "Hotel");
    check(form.choose(other, Some(hotel)));
    let documents = form.value(find(&form, "EinzureichendeDokumente2"));
    assert_eq!(documents.as_deref(), Some("Rechnung, Frühstück bitte im Bereich Verpflegung vermerken"));

    // Rule 7: booked by the employer.
    let company_car = find(&form, "Dienstwagen");
    check(form.check(company_car, true));
    assert_eq!(presence(&form, "Dienst-PKW_OPTIN_AUS"), Presence::Visible);
    let id = find(&form, "Selbstfahrerin");
    check(form.check(id, true));
    assert_eq!(presence(&form, "Teilformular_Selbstfahrer_AUS"), Presence::Visible);
    assert_eq!(presence(&form, "Teilformular_Mitfahrer_AUS"), Presence::Hidden);
    let id = find(&form, "MitfahrerinBei");
    check(form.check(id, true));
    assert_eq!(presence(&form, "Teilformular_Mitfahrer_AUS"), Presence::Visible);
    check(form.check(company_car, false));
    assert_eq!(presence(&form, "Dienst-PKW_OPTIN_AUS"), Presence::Hidden);
    let id = find(&form, "Mietwagen");
    check(form.check(id, true));
    assert_eq!(presence(&form, "HinweisMietwagen_AUS"), Presence::Visible);

    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn the_second_target_forms_rules_work() {
    let Some((_, p)) = sample_forms().into_iter().find(|(path, _)| path.ends_with("Beispiel_Projekt_2018.pdf")) else {
        return eprintln!("skipped: Beispiel_Projekt_2018.pdf isn't under sample-PDFs/");
    };
    let (mut form, _) = open_target(&p);
    // Rows of the goals added (on mouseDown) and removed, down to one.
    let goals = find_all(&form, "Tabelle1")[0];
    let id = find(&form, "Hinzu");
    assert!(form.press(id).errors.is_empty());
    assert_eq!(named_children(&form, goals, "Zeile1").len(), 2);
    let id = find(&form, "Entfernen");
    assert!(form.press(id).errors.is_empty());
    let id = find(&form, "Entfernen");
    assert!(form.press(id).errors.is_empty());
    assert_eq!(named_children(&form, goals, "Zeile1").len(), 1, "occur min keeps the last");
    // A date that doesn't fit the picture is cleared, with a message.
    let until = find(&form, "Bis");
    let bad = form.commit_text(until, "soon");
    assert_eq!(form.value(until), None);
    assert_eq!(bad.messages.len(), 1);
    assert!(bad.errors.is_empty());
    let good = form.commit_text(until, "2026-12-24");
    assert_eq!(form.value(until).as_deref(), Some("2026-12-24"));
    assert!(good.messages.is_empty());
    assert!(good.errors.is_empty());
}

#[test]
fn the_first_target_form_saved_reopens_as_it_was_left() {
    let Some((path, p)) = sample_forms().into_iter().find(|(_, p)| stored_checksum(p).as_deref() == Some(FIRST_TARGET))
    else {
        return eprintln!("skipped: the first target form isn't under sample-PDFs/");
    };
    let base = Arc::new(std::fs::read(&path).unwrap());
    let (mut form, _) = open_target(&p);
    let from = find(&form, "AnreiseAbfahrtsort");
    let other = saved(&form, from, "Anderer Ort");
    assert!(form.choose(from, Some(other)).errors.is_empty());
    let id = find(&form, "DGhinzu");
    assert!(form.press(id).errors.is_empty());
    let start = find(&form, "Reisebeginn");
    assert!(form.commit_text(start, "2026-12-04").errors.is_empty());
    let means = find(&form, "DropdownBefoerderungsmittel");
    let car = saved(&form, means, "Privat-PKW");
    assert!(form.choose(means, Some(car.clone())).errors.is_empty());
    let id = find(&form, "Mietwagen");
    assert!(form.check(id, true).errors.is_empty());

    let saved = form.saved_packets();
    let edit = pdfcore::Edit::FillForm { datasets: Arc::new(saved.datasets), form: Arc::new(saved.form) };
    let out = pdfcore::apply_edits(&base, &[edit]).unwrap();
    assert!(out.starts_with(&base), "the usage rights' bytes stay as they were");
    qpdf_check(&out, "first-target-filled.pdf");
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.restrictions(), pdfcore::EditRestrictions::UsageRights);
    let (again, _) = open_target(&doc.form_packets().unwrap().unwrap());
    assert!(again.state_applied(), "the checksum matches");
    assert_eq!(snapshot(&again), snapshot(&form), "every node as it was left, its scripts opened again");
    assert_eq!(again.saved_packets().datasets, form.saved_packets().datasets, "the same data");
    let presence = |form: &Form, name: &str| form.node(find(form, name)).presence;
    assert_eq!(presence(&again, "Anreise_AbfahrtrandererOrt_AUS"), Presence::Visible);
    assert_eq!(presence(&again, "GefahreneKM_AUS"), Presence::Visible);
    assert_eq!(presence(&again, "HinweisMietwagen_AUS"), Presence::Visible, "a draw shown");
    let trips = |form: &Form| find_all(form, "subZwischenueberschriftsbereich_WeitersDG").len();
    assert_eq!(trips(&again), trips(&form));
    assert_eq!(again.value(find(&again, "Reisebeginn")).as_deref(), Some("2026-12-04"));
    assert_eq!(again.value(find(&again, "DropdownBefoerderungsmittel")), Some(car), "unbound: from the form state");
    assert_eq!(again.value(find(&again, "EinzureichendeDokumente")).as_deref(), Some("Begründung"));
}

#[test]
fn the_second_target_form_saved_reopens_as_it_was_left() {
    // Encrypted with an empty user password, its permissions allowing filling in: saved
    // encrypted, as an incremental update.
    let Some((path, p)) = sample_forms().into_iter().find(|(path, _)| path.ends_with("Beispiel_Projekt_2018.pdf"))
    else {
        return eprintln!("skipped: Beispiel_Projekt_2018.pdf isn't under sample-PDFs/");
    };
    let (mut form, _) = open_target(&p);
    let id = find(&form, "Hinzu");
    assert!(form.press(id).errors.is_empty());
    let until = find(&form, "Bis");
    assert!(form.commit_text(until, "2026-12-24").errors.is_empty());
    let saved = form.saved_packets();
    let base = Arc::new(std::fs::read(&path).unwrap());
    let restrictions = Document::open(base.clone()).unwrap().restrictions();
    assert_eq!(
        restrictions,
        pdfcore::EditRestrictions::Encrypted { fill_forms: true, attach_files: false, approval_signed: false }
    );
    let edit = pdfcore::Edit::FillForm { datasets: Arc::new(saved.datasets), form: Arc::new(saved.form) };
    let out = pdfcore::apply_edits(&base, &[edit]).unwrap();
    assert!(out.starts_with(&base), "an incremental update");
    qpdf_check(&out, "second-target-filled.pdf");
    let doc = Document::open(out).unwrap();
    assert_eq!(doc.restrictions(), restrictions, "still encrypted");
    let p = doc.form_packets().unwrap().unwrap();
    let again = Form::read(&packets(&p)).unwrap();
    assert!(again.state_applied(), "a form packet added where there was none");
    let again = opened(again);
    assert_eq!(snapshot(&again), snapshot(&form), "every node as it was left, its scripts opened again");
    assert_eq!(again.saved_packets().datasets, form.saved_packets().datasets, "the same data");
    let goals = find_all(&again, "Tabelle1")[0];
    assert_eq!(named_children(&again, goals, "Zeile1").len(), 2);
    assert_eq!(again.value(find(&again, "Bis")).as_deref(), Some("2026-12-24"));
}

#[test]
fn the_first_target_form_saved_by_reader_opens_with_its_form_state() {
    // Test file C of the analysis: what its form state shows (analysis 7.3).
    let Some((_, p)) = sample_forms().into_iter().find(|(_, p)| stored_checksum(p).as_deref() == Some(SAVED_BY_READER))
    else {
        return eprintln!("skipped: the first target form saved by Adobe Reader isn't under sample-PDFs/");
    };
    let computed = xfa::checksum(p.get("template").unwrap(), p.get("datasets").unwrap_or_default());
    assert_eq!(computed, SAVED_BY_READER, "the stored checksum is reproduced");
    let (form, _) = open_target(&p);
    assert!(form.state_applied());
    let presence = |name: &str| form.node(find(&form, name)).presence;
    assert_eq!(presence("Anreise_AbfahrtrandererOrt_AUS"), Presence::Visible);
    assert_eq!(presence("HinweisMietwagen_AUS"), Presence::Visible, "a draw shown");
    assert!(form.value(find(&form, "DropdownBefoerderungsmittel")).is_some(), "unbound: from the form state");
}

#[test]
fn forms_with_a_matching_form_state_reopen_as_they_were_saved() {
    // Also those Adobe Reader saved (test file C of the analysis, checked above): read with their
    // form state, their scripts opened, saved by us without a change and read again, they are
    // the same.
    let forms: Vec<_> = sample_forms()
        .into_iter()
        .filter(|(_, p)| stored_checksum(p).is_some() && Form::read(&packets(p)).is_ok_and(|f| f.state_applied()))
        .collect();
    if forms.is_empty() {
        return eprintln!("skipped: no form with a matching form state under sample-PDFs/");
    }
    for (path, p) in &forms {
        let name = path.file_name().unwrap().to_string_lossy();
        let (form, _) = open_target(p);
        let saved = form.saved_packets();
        let again = Form::read(&Packets { datasets: Some(&saved.datasets), form: Some(&saved.form), ..packets(p) });
        let again = opened(again.unwrap_or_else(|e| panic!("{name}: {e:?}")));
        assert!(again.state_applied(), "{name}");
        assert_eq!(snapshot(&again), snapshot(&form), "{name}");
        assert_eq!(again.saved_packets().datasets, form.saved_packets().datasets, "{name}");
        eprintln!("{name}: reopens as it was saved");
    }
}

#[test]
fn the_target_forms_open_with_no_value_taken_for_invalid() {
    let targets: Vec<(PathBuf, FormPackets)> = sample_forms()
        .into_iter()
        .filter(|(path, p)| {
            let stored = stored_checksum(p);
            path.ends_with("Beispiel_Projekt_2018.pdf")
                || [Some(FIRST_TARGET), Some(SAVED_BY_READER)].contains(&stored.as_deref())
        })
        .collect();
    if targets.is_empty() {
        return eprintln!("skipped: no target form under sample-PDFs/");
    }
    for (path, p) in &targets {
        let (form, opening) = open_target(p);
        let problems = form.problems();
        eprintln!("{}: {problems:?}", path.display());
        assert!(problems.iter().all(|&(_, p)| p == Problem::Missing), "{}: {problems:?}", path.display());
        if path.ends_with("Beispiel_Projekt_2018.pdf") {
            assert!(opening.validated, "its docReady validates");
            assert!(!problems.is_empty(), "its required fields are empty");
        }
    }
}
