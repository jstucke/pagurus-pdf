//! App tests for printing (ADR 0005): Print… and Ctrl+P show the desktop's print dialog, answered
//! here as Rune's scripted print reply would, then send the document as it is in memory, cut to
//! the pages chosen.

use std::fs;

use rune::accesskit::{Action, Role};
use rune::{PageSetup, PageSetupValue, PrintPrepared, PrintRequest, PrintSent, PrintSettings, PrintSetup};

use super::edits::{press, toolbar_button};
use super::read_only::{ENCRYPTED, description};
use super::*;

/// The title and settings the print dialog showing was started with.
fn dialog_shown(rt: &Runtime<State>) -> (String, PrintSettings) {
    match rt.print_request() {
        Some(PrintRequest::Prepare(options)) => (options.title.clone(), options.settings.clone()),
        other => panic!("expected the print dialog, got {other:?}"),
    }
}

/// The title and bytes of the print job being sent.
pub(super) fn job_sent(rt: &Runtime<State>) -> (String, Vec<u8>) {
    match rt.print_request() {
        Some(PrintRequest::Send(job)) => (job.title.clone(), job.bytes.clone()),
        other => panic!("expected a print job, got {other:?}"),
    }
}

/// Answers the print dialog with `settings`, as a reader pressing Print would.
pub(super) fn choose(rt: &mut Runtime<State>, settings: &[(&str, &str)]) {
    let settings = PrintSettings(settings.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    rt.resolve_print_dialog(PrintPrepared::Ready(PrintSetup::new(settings, Default::default()))).unwrap();
    settle(rt);
}

#[test]
fn ctrl_p_shows_the_print_dialog_named_after_the_file_and_sends_the_document() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    let (title, settings) = dialog_shown(&rt);
    assert_eq!(title, "viewer-test.pdf");
    assert_eq!(settings, PrintSettings::default(), "the first print starts from the dialog's defaults");

    choose(&mut rt, &[("printer", "Office")]);
    let (title, bytes) = job_sent(&rt);
    assert_eq!(title, "viewer-test.pdf");
    assert_eq!(bytes, fs::read(SAMPLE).unwrap(), "all pages: the document's bytes as they are");
}

/// Prints the test document with the dialog's defaults, up to the job being sent.
fn print_all(rt: &mut Runtime<State>) {
    command(rt, 'p');
    settle(rt);
    choose(rt, &[]);
}

#[test]
fn a_job_handed_off_says_so_and_one_not_confirmed_says_to_check_the_queue() {
    let mut rt = app();
    print_all(&mut rt);
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);
    assert_eq!(overlay_texts(&rt, "printsent"), ["Sent to the printer", "viewer-test.pdf"]);

    print_all(&mut rt);
    rt.resolve_print_job(PrintSent::NotConfirmed).unwrap();
    settle(&mut rt);
    assert!(overlay(&rt, "printsent").is_none(), "the new toast replaces the last");
    assert_eq!(
        overlay_texts(&rt, "printfailed"),
        ["Print not confirmed", "The print service didn't confirm viewer-test.pdf; check the printer's queue."]
    );
}

/// The test document with the print dialog answered `prepared`.
fn dialog_answered(prepared: PrintPrepared) -> Runtime<State> {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    rt.resolve_print_dialog(prepared).unwrap();
    settle(&mut rt);
    rt
}

#[test]
fn a_canceled_dialog_does_nothing() {
    let rt = dialog_answered(PrintPrepared::Cancelled);
    assert!(rt.print_request().is_none(), "nothing sent");
    assert!(rt.state.failure_toast.is_none(), "nothing said");
}

#[test]
fn without_a_print_service_a_toast_says_none_was_found() {
    let rt = dialog_answered(PrintPrepared::NoService);
    assert!(rt.print_request().is_none());
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "No print service found (xdg-desktop-portal)."]);
}

#[test]
fn a_dialog_that_couldnt_show_says_why_in_a_sentence() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    command(&mut rt, 'p');
    settle(&mut rt);
    assert_eq!(dialog_shown(&rt).0, "viewer-test.pdf", "the first dialog still shows");
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "A print dialog is already open."]);
}

/// Each page's text in PDF `bytes`, to tell pages apart.
fn page_texts(bytes: Vec<u8>) -> Vec<String> {
    let doc = pdfcore::Document::open(Arc::new(bytes)).unwrap();
    (0..doc.page_count()).map(|i| doc.text(i).glyphs.iter().map(|g| g.text.as_str()).collect()).collect()
}

/// The pages of the test document the job sends when the reader types `ranges` (0-based, as the
/// portal hands them back) in the dialog.
fn pages_printed(ranges: &str) -> Vec<String> {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    choose(&mut rt, &[("print-pages", "ranges"), ("page-ranges", ranges)]);
    page_texts(job_sent(&rt).1)
}

#[test]
fn only_the_pages_typed_in_the_dialog_print_in_document_order_and_those_past_the_end_are_left_out() {
    let all = page_texts(fs::read(SAMPLE).unwrap());
    assert_eq!(all.len(), 3);
    assert_eq!(pages_printed("1"), [all[1].clone()]);
    assert_eq!(pages_printed("2,0"), [all[0].clone(), all[2].clone()]);
    assert_eq!(pages_printed("1-60"), [all[1].clone(), all[2].clone()]);
}

#[test]
fn pages_typed_all_past_the_end_send_nothing_and_say_how_many_there_are() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    choose(&mut rt, &[("print-pages", "ranges"), ("page-ranges", "49-59")]);
    assert!(rt.print_request().is_none(), "nothing sent");
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "Nothing to print: the document has 3 pages"]);
}

#[test]
fn printing_again_starts_from_the_last_choice_with_all_pages() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    let settings = [("printer", "Office"), ("duplex", "vertical"), ("print-pages", "ranges"), ("page-ranges", "1")];
    let settings = PrintSettings(settings.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    let page_setup = PageSetup([("Name".to_string(), PageSetupValue::Text("iso_a4".into()))].into());
    rt.resolve_print_dialog(PrintPrepared::Ready(PrintSetup::new(settings, page_setup.clone()))).unwrap();
    settle(&mut rt);
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);

    command(&mut rt, 'p');
    settle(&mut rt);
    let Some(PrintRequest::Prepare(options)) = rt.print_request() else { panic!("the print dialog") };
    let kept: Vec<_> = options.settings.0.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(kept, [("duplex", "vertical"), ("printer", "Office")], "the printer and duplex, not the pages");
    assert_eq!(options.page_setup, page_setup);
}

#[test]
fn unsaved_edits_print_as_shown_and_printing_leaves_them_unsaved() {
    let on_disk = fs::read(SAMPLE).unwrap();
    let all = page_texts(on_disk.clone());
    let mut rt = app();
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert!(rt.state.dirty());

    print_all(&mut rt);
    assert_eq!(page_texts(job_sent(&rt).1), [all[1].clone(), all[2].clone()], "without the deleted page");
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);
    assert!(rt.state.dirty(), "still unsaved");
    assert_eq!(fs::read(SAMPLE).unwrap(), on_disk, "and not saved");
}

const PRINT: &str = "Print… (Ctrl+P)";
const NO_PRINT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted-no-print.pdf");
const UNSUPPORTED_TIP: &str = "Printing isn't available on this system yet";
const FORBIDDEN_TIP: &str = "This document doesn't allow printing";

/// The toolbar's Print… button's tooltip, resting the pointer on it.
fn print_tooltip(rt: &mut Runtime<State>) -> Option<String> {
    let [x, y, w, h] = rt.presented("print").expect("Print… drawn").0;
    tooltip_at(rt, (x + w / 2.0, y + h / 2.0))
}

#[test]
fn the_toolbar_print_button_after_save_as_shows_the_print_dialog() {
    let mut rt = app();
    assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), false));
    assert_eq!(print_tooltip(&mut rt).as_deref(), Some(PRINT));
    let box_of = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    assert!(box_of(&rt, "save-as")[0] < box_of(&rt, "print")[0] && box_of(&rt, "print")[0] < box_of(&rt, "undo")[0]);
    press(&mut rt, "print");
    settle(&mut rt);
    assert_eq!(dialog_shown(&rt).0, "viewer-test.pdf");
}

#[test]
fn with_no_document_print_is_disabled_and_ctrl_p_does_nothing() {
    let mut rt = empty_app();
    assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), true));
    command(&mut rt, 'p');
    settle(&mut rt);
    assert!(rt.print_request().is_none());
    assert!(rt.state.failure_toast.is_none());
}

/// On a document `rt` can't print, for reason `tip`: Print… is disabled, saying why, its press
/// does nothing, and Ctrl+P shows `tip` as a toast.
pub(super) fn print_is_blocked(mut rt: Runtime<State>, tip: &str) {
    assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), true));
    assert_eq!(description(&rt, "print").as_deref(), Some(tip));
    assert_eq!(print_tooltip(&mut rt).as_deref(), Some(tip));
    press(&mut rt, "print");
    rt.accessibility_action("print", Action::Click, None);
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "no dialog");
    assert!(rt.state.failure_toast.is_none());

    command(&mut rt, 'p');
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "no dialog");
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", tip]);
}

#[test]
fn off_linux_print_is_disabled_saying_it_isnt_available_yet() {
    let mut rt = app();
    rt.update(|s, _| s.print_supported = false);
    settle(&mut rt);
    print_is_blocked(rt, UNSUPPORTED_TIP);
}

#[test]
fn an_encrypted_document_that_forbids_printing_disables_print_saying_so() {
    print_is_blocked(app_on(NO_PRINT), FORBIDDEN_TIP);
}

#[test]
fn an_encrypted_document_that_allows_printing_prints_the_pages_typed() {
    let all = page_texts(fs::read(ENCRYPTED).unwrap());
    let mut rt = app_on(ENCRYPTED);
    assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), false));
    command(&mut rt, 'p');
    settle(&mut rt);
    choose(&mut rt, &[("print-pages", "ranges"), ("page-ranges", "1")]);
    assert_eq!(page_texts(job_sent(&rt).1), [all[1].clone()]);
}

#[test]
fn a_dialog_answered_after_another_document_opened_prints_nothing() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    rt.update(|s, _| s.open(Path::new(ENCRYPTED), None));
    settle(&mut rt);
    choose(&mut rt, &[]);
    assert!(rt.print_request().is_none(), "the dialog was for the document no longer open");
    assert_eq!(
        overlay_texts(&rt, "printfailed"),
        ["Couldn't print", "Another document was opened while the print dialog showed."]
    );
}
