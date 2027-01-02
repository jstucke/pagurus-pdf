//! App tests for printing (ADR 0012): Print… and Ctrl+P show the desktop's print dialog, answered
//! here as the portal would, then send the document as it is in memory, cut to
//! the pages chosen.

use std::fs;

use crate::portal::{
    Answer, EmailComposed, EmailMessage, PageSetup, PageSetupValue, PrintJob, PrintPrepared, PrintSent, PrintSettings,
    PrintSetup, Step,
};
use rune::a11y::{Action, Role};

use super::edits::{press, toolbar_button};
use super::read_only::{ENCRYPTED, description};
use super::*;

/// The title and settings the print dialog showing was started with.
pub(super) fn dialog_shown(rt: &Runtime<State>) -> (String, PrintSettings) {
    match rt.portal_step() {
        Some(Step::Dialog(options)) => (options.title.clone(), options.settings.clone()),
        _ => panic!("expected the print dialog"),
    }
}

/// The title and bytes of the print job being sent.
pub(super) fn job_sent(rt: &Runtime<State>) -> (String, Vec<u8>) {
    match rt.portal_step() {
        Some(Step::Job(job)) => (job.title.clone(), job.bytes.to_vec()),
        _ => panic!("expected a print job"),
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
    let rt = dialog_answered(PrintPrepared::Canceled);
    assert!(rt.portal_step().is_none(), "nothing sent");
    assert!(rt.state.toast.is_none(), "nothing said");
}

#[test]
fn without_a_print_service_a_toast_says_none_was_found() {
    let rt = dialog_answered(PrintPrepared::NoService);
    assert!(rt.portal_step().is_none());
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

/// Asks for a new email, whose answer goes in the list.
fn compose_email(rt: &mut Runtime<State>) -> Arc<std::sync::Mutex<Vec<EmailComposed>>> {
    let answers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let list = answers.clone();
    rt.update(|s, tx| s.compose_email(EmailMessage::default(), tx, move |_, a, _| list.lock().unwrap().push(a)));
    answers
}

#[test]
fn printing_and_mailing_take_turns() {
    let mut rt = app();
    let refused = |why: &str| vec![EmailComposed::Unavailable(why.into())];
    command(&mut rt, 'p');
    settle(&mut rt);
    assert_eq!(*compose_email(&mut rt).lock().unwrap(), refused("a print dialog is already open"));
    let setup = PrintSetup::new(Default::default(), Default::default());
    rt.resolve_print_dialog(PrintPrepared::Ready(setup)).unwrap();
    settle(&mut rt);
    job_sent(&rt);
    assert_eq!(*compose_email(&mut rt).lock().unwrap(), refused("a print job is being sent"));
    command(&mut rt, 'p');
    settle(&mut rt);
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "A print job is being sent."]);
    rt.resolve_print_job(PrintSent::Sent).unwrap();

    let first = compose_email(&mut rt);
    assert_eq!(*compose_email(&mut rt).lock().unwrap(), refused("an email is being composed"));
    command(&mut rt, 'p');
    settle(&mut rt);
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "An email is being composed."]);
    assert!(first.lock().unwrap().is_empty(), "still open");
}

#[test]
fn a_closing_window_answers_a_job_as_not_confirmed_and_an_email_as_canceled() {
    let mut rt = app();
    let setup = PrintSetup::new(Default::default(), Default::default());
    let job = PrintJob { title: "a.pdf".into(), setup, bytes: Default::default() };
    let answers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let list = answers.clone();
    rt.update(|s, tx| s.send_print_job(job, tx, move |_, sent, _| list.lock().unwrap().push(sent)));
    rt.update(|s, tx| s.end_portal_step(tx));
    assert_eq!(*answers.lock().unwrap(), [PrintSent::NotConfirmed], "it may have gone out");

    let answers = compose_email(&mut rt);
    rt.update(|s, tx| s.end_portal_step(tx));
    assert_eq!(*answers.lock().unwrap(), [EmailComposed::Canceled]);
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
    assert!(rt.portal_step().is_none(), "nothing sent");
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "Nothing to print: the document has 3 pages"]);
}

#[test]
fn printing_again_starts_from_the_last_choice_with_all_pages() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    let settings = [("printer", "Office"), ("duplex", "vertical"), ("print-pages", "ranges"), ("page-ranges", "1")];
    let settings = PrintSettings(settings.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    let page_setup = PageSetup(
        [
            ("Name".to_string(), PageSetupValue::Text("iso_a4".into())),
            ("Width".to_string(), PageSetupValue::Number(210.0)),
        ]
        .into(),
    );
    rt.resolve_print_dialog(PrintPrepared::Ready(PrintSetup::new(settings, page_setup.clone()))).unwrap();
    settle(&mut rt);
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);

    command(&mut rt, 'p');
    settle(&mut rt);
    let Some(Step::Dialog(options)) = rt.portal_step() else { panic!("the print dialog") };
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

pub(super) const PRINT: &str = "Print… (Ctrl+P)";
pub(super) const NO_PRINT: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-encrypted-no-print.pdf");
const UNSUPPORTED_TIP: &str = "Printing isn't available on this system yet";

/// The toolbar's Print… button's tooltip, resting the pointer on it.
pub(super) fn print_tooltip(rt: &mut Runtime<State>) -> Option<String> {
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
    assert!(rt.portal_step().is_none());
    assert!(rt.state.toast.is_none());
}

#[test]
fn off_linux_print_is_disabled_saying_it_isnt_available_yet() {
    // Also where the owner password would be asked for.
    for path in [SAMPLE, NO_PRINT] {
        let mut rt = app_on(path);
        rt.update(|s, _| s.print_supported = false);
        settle(&mut rt);
        assert_eq!(toolbar_button(&rt, "print"), (Role::Button, PRINT.to_string(), true));
        assert_eq!(description(&rt, "print").as_deref(), Some(UNSUPPORTED_TIP));
        assert_eq!(print_tooltip(&mut rt).as_deref(), Some(UNSUPPORTED_TIP));
        press(&mut rt, "print");
        rt.accessibility_action("print", Action::Click, None);
        settle(&mut rt);
        assert!(rt.portal_step().is_none(), "no dialog");
        assert!(rt.state.toast.is_none());

        command(&mut rt, 'p');
        settle(&mut rt);
        assert!(rt.portal_step().is_none(), "no dialog");
        assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", UNSUPPORTED_TIP]);
    }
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
    assert!(rt.portal_step().is_none(), "the dialog was for the document no longer open");
    assert_eq!(
        overlay_texts(&rt, "printfailed"),
        ["Couldn't print", "Another document was opened while the print dialog showed."]
    );
}

/// Draws frames until `done`, which a thread of the viewer's brings about.
fn wait_until(rt: &mut Runtime<State>, done: impl Fn(&Runtime<State>) -> bool) {
    for _ in 0..1000 {
        settle(rt);
        if done(rt) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("still waiting after 5 s");
}

#[test]
fn a_steps_thread_answers_it_and_one_that_stops_without_an_answer_says_so() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    let (answer, wait) = std::sync::mpsc::channel();
    rt.state.portal.run_on_thread(|| (), move || wait.recv().ok());
    settle(&mut rt);
    assert!(rt.portal_step().is_some(), "open while the reader chooses");
    answer.send(Answer::Dialog(PrintPrepared::Ready(PrintSetup::new(Default::default(), Default::default())))).unwrap();
    wait_until(&mut rt, |rt| matches!(rt.portal_step(), Some(Step::Job(_))));
    rt.resolve_print_job(PrintSent::Sent).unwrap();
    settle(&mut rt);

    command(&mut rt, 'p');
    settle(&mut rt);
    rt.state.portal.run_on_thread(|| (), || None);
    wait_until(&mut rt, |rt| rt.portal_step().is_none());
    assert_eq!(overlay_texts(&rt, "printfailed"), ["Couldn't print", "The request to the desktop stopped."]);
}

#[test]
fn a_toast_for_an_answer_is_timed_from_the_same_poll() {
    let mut rt = app();
    command(&mut rt, 'p');
    settle(&mut rt);
    rt.state.portal.run_on_thread(|| (), || Some(Answer::Dialog(PrintPrepared::NoService)));
    assert!(rt.wake_deadline().is_none(), "nothing timed yet");
    for _ in 0..1000 {
        rt.frame(0.0);
        if rt.state.toast.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(rt.state.toast.is_some());
    assert!(rt.wake_deadline().is_some(), "no frame may follow in a covered window");
}

/// The viewer on the test document as `main` sets it up, with its print dialog open. What the dialog's thread did, it writes in the list: `close` is how long
/// the desktop takes to close the dialog.
fn with_dialog_open(close: Duration) -> (Runtime<State>, Arc<std::sync::Mutex<Vec<&'static str>>>) {
    dialog_open_in(|app| app, close)
}

/// The same with the app changed by `change`.
fn dialog_open_in(
    change: fn(App<State>) -> App<State>,
    close: Duration,
) -> (Runtime<State>, Arc<std::sync::Mutex<Vec<&'static str>>>) {
    fn init() -> State {
        let mut s = new_state(true);
        s.open(Path::new(SAMPLE), None);
        s
    }
    let mut rt = change(viewer(init)).headless_runtime(WINDOW, Env { system_dark: true, scale: 2.0 });
    settle(&mut rt);
    command(&mut rt, 'p');
    settle(&mut rt);
    let done = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (cancel, canceled) = std::sync::mpsc::channel();
    let in_thread = done.clone();
    rt.state.portal.run_on_thread(
        move || _ = cancel.send(()),
        move || {
            canceled.recv().ok()?;
            in_thread.lock().unwrap().push("canceled");
            std::thread::sleep(close);
            in_thread.lock().unwrap().push("closed");
            None
        },
    );
    (rt, done)
}

#[test]
fn the_window_closing_ends_the_open_step_and_waits_for_its_dialog_to_close() {
    let (mut rt, done) = with_dialog_open(Duration::from_millis(100));
    assert_eq!(rt.request_close(), CloseResponse::Close);
    assert_eq!(*done.lock().unwrap(), ["canceled", "closed"]);
    assert!(rt.portal_step().is_none());
    assert!(rt.state.toast.is_none(), "as canceled");

    // Headless, quitting closes the window too; with Ctrl+Q in a real one, only `on_quit` runs.
    let (mut rt, done) = dialog_open_in(|app| app.on_close(|_, _| ()), Duration::from_millis(100));
    rt.request_quit(rune::QuitReason::User);
    assert_eq!(*done.lock().unwrap(), ["canceled", "closed"], "so does quitting");
    assert!(rt.portal_step().is_none());
}

#[test]
fn a_dropped_step_ends_too() {
    let (rt, done) = with_dialog_open(Duration::ZERO);
    drop(rt);
    for _ in 0..1000 {
        if *done.lock().unwrap() == ["canceled", "closed"] {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("still open after 5 s");
}

#[test]
fn a_desktop_that_doesnt_close_the_dialog_doesnt_keep_the_window() {
    let (mut rt, done) = with_dialog_open(Duration::from_secs(20));
    let start = std::time::Instant::now();
    assert_eq!(rt.request_close(), CloseResponse::Close);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    assert_eq!(*done.lock().unwrap(), ["canceled"]);
    assert!(rt.portal_step().is_none());
}

#[test]
fn a_close_that_asks_about_unsaved_changes_leaves_the_dialog_open() {
    let (mut rt, done) = with_dialog_open(Duration::ZERO);
    rt.update(|s, tx| s.delete_pages(vec![0], tx));
    settle(&mut rt);
    assert_eq!(rt.request_close(), CloseResponse::Defer);
    assert!(done.lock().unwrap().is_empty());
    assert!(matches!(rt.portal_step(), Some(Step::Dialog(_))));
}
