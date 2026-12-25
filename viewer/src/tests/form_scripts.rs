//! App tests for the form's scripts in the form view (see `form`): a choice that shows a
//! section, a button that adds an instance, both undone as one edit with what the scripts did,
//! a FormCalc calculation following what's typed, a script's message in a dialog, and a button
//! asking for Add file….

use super::form_fill::{type_text, typing_over};
use super::*;

const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");

/// A click in the middle of element `key`, and frames for what it does.
fn click_key(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

fn choose(rt: &mut Runtime<State>, list: &str, item: &str) {
    click_key(rt, &format!("{list}/list-trigger"));
    let option = rt.elements().into_iter().find(|e| e.role == "option" && e.label.as_deref() == Some(item)).unwrap();
    let [x, y, w, h] = option.rect;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
    settle(rt);
}

fn undo(rt: &mut Runtime<State>) {
    rt.update(|s, tx| s.undo(tx));
    settle(rt);
}

#[test]
fn a_choice_whose_script_hides_a_section_is_one_edit_with_it() {
    let mut rt = app_on(FORM);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some(), "shown by the form state");
    choose(&mut rt, "xfa:Form1.Travel.Mode", "Car");
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_none(), "hidden by the change script");
    assert_eq!(shown_text(&rt, "xfa:Form1.Travel.Documents/value"), "Logbook", "the calculation ran");
    choose(&mut rt, "xfa:Form1.Travel.Mode", "Other place");
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some());
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_none());
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Travel.Address.Street/value").is_some(), "back as it opened");
    assert_eq!(shown_text(&rt, "xfa:Form1.Travel.Documents/value"), "Ticket");
    assert!(!rt.state.can_undo());
}

#[test]
fn typing_a_number_runs_the_formcalc_calculation_on_it_and_undo_takes_both_back() {
    let mut rt = app_on(FORM);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "7.5", "3 at 2.5");
    typing_over(&mut rt, "Form1.Person.Count");
    type_text(&mut rt, "4");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "10");
    undo(&mut rt);
    assert_eq!(shown_text(&rt, "xfa:Form1.Person.Fee/value"), "7.5");
    assert!(!rt.state.can_undo(), "one edit with the typing");
}

#[test]
fn the_plus_button_adds_an_instance_that_takes_input_and_undo_takes_it_away() {
    let mut rt = app_on(FORM);
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "two trips");
    click_key(&mut rt, "xfa:Form1.AddTrip");
    assert!(rt.state.can_undo(), "an edit");
    click_key(&mut rt, "xfa:Form1.Trip[2].Place/value");
    type_key(&mut rt, "Rome", Mods::default());
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    assert_eq!(
        form_view(&rt).value_at("Form1.Trip[2].Place").as_deref(),
        Some("Rome"),
        "the new trip's field takes input"
    );
    undo(&mut rt);
    undo(&mut rt);
    assert!(rt.presented("xfa:Form1.Trip[2].Place/value").is_none(), "the trip is gone again");
    assert_eq!(trips(&rt), 2);
}

fn trips(rt: &Runtime<State>) -> usize {
    let f = form_view(rt);
    f.node(f.root()).children.iter().filter(|&&c| f.node(c).name.as_deref() == Some("Trip")).count()
}

#[test]
fn a_scripts_message_shows_in_a_dialog_and_changes_nothing() {
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddTrip");
    assert!(overlay(&rt, "formmessage-dialog").is_none());
    click_key(&mut rt, "xfa:Form1.AddTrip");
    let texts = overlay_texts(&rt, "formmessage-dialog");
    assert!(texts.iter().any(|t| t == "Three trips at most."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Add trip"), "its title: {texts:?}");
    click_key(&mut rt, "formmessage-ok");
    assert!(overlay(&rt, "formmessage-dialog").is_none());
    undo(&mut rt);
    assert_eq!(trips(&rt), 2, "the press at the limit was no edit");
}

/// [`FORM`] encrypted with AES-256, user password `user`: filled in, but its permissions forbid
/// changes to attached files.
const FORM_AES256: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-encrypted-aes256.pdf");

/// Answers the Add file dialog with `path` (None: canceled).
fn answer_add_file(rt: &mut Runtime<State>, path: Option<std::path::PathBuf>) {
    let opts = super::save::answer_file_dialog(rt, rune::ScriptedFileDialog { kind: rune::FileDialogKind::Open, path });
    assert_eq!(opts.title, "Add file");
}

#[test]
fn a_button_asking_for_add_file_opens_the_dialog_and_shows_the_file_added() {
    let dir = super::save::TempDir::new("menu-item");
    let receipt = dir.path("receipt.txt");
    std::fs::write(&receipt, "12 km").unwrap();
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddFile");
    assert!(!rt.state.can_undo(), "the press itself is no edit");
    answer_add_file(&mut rt, None);
    assert!(!super::attached_files::files_shown(&rt), "canceled: the Files tab stays closed");
    click_key(&mut rt, "xfa:Form1.AddFile");
    answer_add_file(&mut rt, Some(receipt));
    assert!(super::attached_files::files_shown(&rt), "the Files tab opens");
    assert_eq!(super::attached_files::names(&rt), ["receipt.txt, 5 B"], "showing the file");
    undo(&mut rt);
    assert!(super::attached_files::names(&rt).is_empty(), "one edit, undone");
}

#[test]
fn add_file_asked_for_with_a_message_opens_once_the_message_is_closed() {
    let mut rt = app_on(FORM);
    // As a script that shows a message and asks for Add file… leaves them.
    let message = xfa::Message { title: String::new(), text: "Attach the receipts.".into() };
    rt.update(|s, _| {
        s.per_doc.form_effects.enqueue(vec![message.clone()], vec![xfa::Request::AddFileAttachment]);
    });
    settle(&mut rt);
    assert!(rt.file_dialog().is_none(), "not over the message");
    click_key(&mut rt, "formmessage-ok");
    answer_add_file(&mut rt, None);
    settle(&mut rt);
    assert!(rt.file_dialog().is_none(), "asked once");
}

#[test]
fn a_file_of_more_than_50_mb_asked_for_by_a_button_shows_once_the_reader_agrees() {
    let dir = super::save::TempDir::new("menu-item-big");
    let big = dir.path("scan.bin");
    std::fs::File::create(&big).unwrap().set_len(60 * 1024 * 1024).unwrap();
    let mut rt = app_on(FORM);
    click_key(&mut rt, "xfa:Form1.AddFile");
    answer_add_file(&mut rt, Some(big.clone()));
    super::edits::press(&mut rt, "attachprompt-cancel");
    assert!(!super::attached_files::files_shown(&rt), "nothing added: the Files tab stays closed");
    click_key(&mut rt, "xfa:Form1.AddFile");
    answer_add_file(&mut rt, Some(big));
    super::edits::press(&mut rt, "attachprompt-attach");
    assert!(super::attached_files::files_shown(&rt), "the Files tab opens");
    assert_eq!(super::attached_files::names(&rt), ["scan.bin, 60 MB"]);
}

#[test]
fn a_button_asking_for_add_file_where_files_cant_change_says_why() {
    let mut rt = started_with(FORM_AES256);
    super::password::enter(&mut rt, "user");
    assert!(form_view(&rt).fillable());
    click_key(&mut rt, "xfa:Form1.AddFile");
    assert!(rt.file_dialog().is_none(), "no dialog");
    let texts = overlay_texts(&rt, "attachfailed");
    assert!(texts.iter().any(|t| t.contains("don't allow changes to attached files")), "{texts:?}");
}

/// The new email the form's Send button asked for, and the copy of the form it attaches.
fn email_asked(rt: &Runtime<State>) -> (rune::EmailMessage, Vec<u8>) {
    let Some(rune::PrintRequest::Email(message)) = rt.print_request() else { panic!("a new email") };
    assert_eq!(message.attachments.len(), 1, "{message:?}");
    let copy = std::fs::read(&message.attachments[0]).expect("the copy is written");
    (message.clone(), copy)
}

#[test]
fn a_button_mailing_the_form_opens_a_new_email_with_a_copy_of_it_as_it_is_now() {
    let dir = super::save::TempDir::new("mail-doc");
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    super::form_fill::typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    click_key(&mut rt, "xfa:Form1.Send");
    let (message, copy) = email_asked(&rt);
    assert_eq!(message.subject, "Trip 10. Dezember 1815 Berlin", "from the date's formattedValue");
    assert_eq!(message.body, "The form is attached.");
    assert_eq!(message.to, ["office@example.com", "not an address"], "the portal client leaves out what it refuses");
    let path = &message.attachments[0];
    assert_eq!(path.file_name().unwrap(), "viewer-test-form.pdf", "named as the document");
    assert!(path.starts_with(dir.path("mail")));
    let doc = rt.state.doc.as_ref().unwrap();
    assert_eq!(copy, doc.bytes.to_vec(), "what Save would write: the incremental bytes, with the name typed");
    assert!(super::form_fill::data_of(&copy, "").contains("Grace"));
    assert!(rt.state.dirty(), "the document stays unsaved");
    rt.resolve_email(rune::EmailComposed::Opened).unwrap();
    settle(&mut rt);
    assert!(path.exists(), "the copy stays for the mail program to read");
    assert!(rt.state.failure_toast.is_none(), "no toast");
}

#[test]
fn without_an_email_service_a_toast_says_so_and_the_copy_goes() {
    let dir = super::save::TempDir::new("mail-doc-none");
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    click_key(&mut rt, "xfa:Form1.Send");
    let (message, _) = email_asked(&rt);
    rt.resolve_email(rune::EmailComposed::NoService).unwrap();
    settle(&mut rt);
    assert_eq!(
        overlay_texts(&rt, "mailfailed"),
        ["Couldn't email the form", "No email service found (xdg-desktop-portal)."]
    );
    assert!(!message.attachments[0].exists(), "removed: no mail program has it");
    click_key(&mut rt, "xfa:Form1.Send");
    rt.resolve_email(rune::EmailComposed::Unavailable("an email is being composed".into())).unwrap();
    settle(&mut rt);
    assert_eq!(overlay_texts(&rt, "mailfailed"), ["Couldn't email the form", "An email is being composed."]);
}

#[test]
fn an_encrypted_form_is_mailed_encrypted() {
    let dir = super::save::TempDir::new("mail-doc-encrypted");
    let mut rt = app_on(super::form_fill::ENCRYPTED_FORM);
    rt.state.mail_root = dir.path("mail");
    click_key(&mut rt, "xfa:Form1.Send");
    let (message, copy) = email_asked(&rt);
    assert_eq!(message.attachments[0].file_name().unwrap(), "viewer-test-form-encrypted.pdf");
    assert_eq!(copy, rt.state.doc.as_ref().unwrap().bytes.to_vec(), "the bytes Save would write");
    assert!(copy.windows(b"/Encrypt".len()).any(|w| w == b"/Encrypt"), "still encrypted");
}

#[test]
fn mailing_waits_for_the_scripts_messages_to_close() {
    let dir = super::save::TempDir::new("mail-doc-message");
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    let message = xfa::Message { title: String::new(), text: "Check the dates.".into() };
    rt.update(|s, _| {
        s.per_doc.form_effects.enqueue(
            vec![message.clone()],
            vec![xfa::Request::MailDoc(xfa::Mail { subject: "Trip".into(), ..Default::default() })],
        );
    });
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "not over the message");
    click_key(&mut rt, "formmessage-ok");
    let (message, _) = email_asked(&rt);
    assert_eq!(message.subject, "Trip");
    rt.resolve_email(rune::EmailComposed::Opened).unwrap();
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "asked once");
}

#[test]
fn a_cancelled_email_keeps_its_copy_as_the_mail_program_may_have_it() {
    let dir = super::save::TempDir::new("mail-doc-cancel");
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    click_key(&mut rt, "xfa:Form1.Send");
    let (message, _) = email_asked(&rt);
    rt.resolve_email(rune::EmailComposed::Cancelled).unwrap();
    settle(&mut rt);
    assert!(message.attachments[0].exists(), "a window closing mid-request answers so too");
    assert!(rt.state.failure_toast.is_none());
}

#[test]
fn mailing_waits_for_an_add_file_the_script_asked_for_too() {
    let dir = super::save::TempDir::new("mail-doc-add-file");
    let receipt = dir.path("receipt.txt");
    std::fs::write(&receipt, "12 km").unwrap();
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    rt.update(|s, _| {
        s.per_doc.form_effects.enqueue(
            Vec::new(),
            vec![
                xfa::Request::AddFileAttachment,
                xfa::Request::MailDoc(xfa::Mail { subject: "Trip".into(), ..Default::default() }),
            ],
        );
    });
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "not while the Add file dialog shows");
    answer_add_file(&mut rt, Some(receipt));
    settle(&mut rt);
    let (_, copy) = email_asked(&rt);
    let doc = pdfcore::Document::open(Arc::new(copy)).unwrap();
    assert!(doc.attached_files().iter().any(|f| f.name == "receipt.txt"), "the copy has the file added");
}

#[test]
fn opening_another_document_drops_an_email_still_waiting() {
    let mut rt = app_on(FORM);
    let message = xfa::Message { title: String::new(), text: "Check the dates.".into() };
    rt.update(|s, _| {
        s.per_doc.form_effects.enqueue(
            vec![message.clone()],
            vec![xfa::Request::MailDoc(xfa::Mail { subject: "Trip".into(), ..Default::default() })],
        );
    });
    settle(&mut rt);
    rt.update(|s, _| s.open(std::path::Path::new(SAMPLE), None));
    settle(&mut rt);
    assert!(rt.state.per_doc.form_effects.current_message().is_none(), "its message went with it");
    assert!(rt.print_request().is_none(), "nothing mailed for the new one");
}

#[test]
fn an_add_file_answer_for_a_document_since_closed_doesnt_let_the_new_ones_email_go_early() {
    let dir = super::save::TempDir::new("mail-doc-stale-add-file");
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    click_key(&mut rt, "xfa:Form1.AddFile");
    // The first document's Add file dialog answers, and before its answer arrives another
    // document opens, whose script asks for Add file… and an email.
    rt.resolve_file_dialog(None).unwrap();
    rt.update(|s, tx| {
        s.open(std::path::Path::new(FORM), Some(&mut *tx));
        let mail = xfa::Mail { subject: "Trip".into(), ..Default::default() };
        s.per_doc.form_effects.enqueue(Vec::new(), vec![xfa::Request::AddFileAttachment, xfa::Request::MailDoc(mail)]);
        s.poll_form_effects(tx);
    });
    settle(&mut rt);
    assert!(rt.print_request().is_none(), "not while the new document's Add file dialog shows");
    answer_add_file(&mut rt, None);
    let (message, _) = email_asked(&rt);
    assert_eq!(message.subject, "Trip");
}

#[test]
fn a_save_prompt_shows_alone_and_the_scripts_message_after_it() {
    let mut rt = app_on(FORM);
    typing_over(&mut rt, "Form1.Person.Name");
    type_text(&mut rt, "Grace");
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    let message = xfa::Message { title: String::new(), text: "Check the dates.".into() };
    rt.update(|s, _| s.per_doc.form_effects.enqueue(vec![message], Vec::new()));
    settle(&mut rt);
    assert!(overlay(&rt, "formmessage-dialog").is_some());
    assert!(!super::save::simulate_close_request(&mut rt), "unsaved changes");
    assert!(overlay(&rt, "saveprompt-dialog").is_some());
    assert!(overlay(&rt, "formmessage-dialog").is_none(), "one dialog at a time");
    super::edits::press(&mut rt, "saveprompt-cancel");
    assert!(overlay(&rt, "formmessage-dialog").is_some(), "the message still waits to be read");
}

#[test]
fn mailing_waits_for_the_reader_to_agree_to_attach_a_big_file_the_script_asked_for() {
    let dir = super::save::TempDir::new("mail-doc-big-file");
    let big = dir.path("scan.bin");
    std::fs::File::create(&big).unwrap().set_len(60 * 1024 * 1024).unwrap();
    let mut rt = app_on(FORM);
    rt.state.mail_root = dir.path("mail");
    rt.update(|s, _| {
        let mail = xfa::Mail { subject: "Trip".into(), ..Default::default() };
        s.per_doc.form_effects.enqueue(Vec::new(), vec![xfa::Request::AddFileAttachment, xfa::Request::MailDoc(mail)]);
    });
    settle(&mut rt);
    answer_add_file(&mut rt, Some(big));
    assert!(overlay(&rt, "attachprompt-dialog").is_some(), "Attach files? asks");
    assert!(rt.print_request().is_none(), "not before the reader answers");
    super::edits::press(&mut rt, "attachprompt-attach");
    let (_, copy) = email_asked(&rt);
    let doc = pdfcore::Document::open(Arc::new(copy)).unwrap();
    assert!(doc.attached_files().iter().any(|f| f.name == "scan.bin"), "the copy has the file added");
}

#[test]
fn where_files_cant_change_the_email_asked_with_add_file_goes_at_once() {
    let dir = super::save::TempDir::new("mail-doc-blocked-add-file");
    let mut rt = started_with(FORM_AES256);
    super::password::enter(&mut rt, "user");
    rt.state.mail_root = dir.path("mail");
    // One update, as one poll: nothing wakes the window again (the toast's timer starts earlier).
    rt.update(|s, tx| {
        let mail = xfa::Mail { subject: "Trip".into(), ..Default::default() };
        s.per_doc.form_effects.enqueue(Vec::new(), vec![xfa::Request::AddFileAttachment, xfa::Request::MailDoc(mail)]);
        s.poll_form_effects(tx);
    });
    let (message, _) = email_asked(&rt);
    assert_eq!(message.subject, "Trip");
    settle(&mut rt);
    assert!(overlay_texts(&rt, "attachfailed").iter().any(|t| t.contains("don't allow changes to attached files")));
}
