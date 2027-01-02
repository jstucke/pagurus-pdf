//! The XDG desktop portal's Print and Email interfaces: how a [`Step`] is asked there, and what
//! its responses mean. The only module that calls Rune's own portal code (ADR 0012), whose
//! functions are `#[doc(hidden)]`, so look here first when a Rune update doesn't build:
//! `rune_host::platform::portal`, and the three functions in [`parent`] that say which window a
//! dialog belongs to.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Seek as _, SeekFrom, Write as _};
use std::os::fd::{FromRawFd as _, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::Waker;
use rune_dbus::{Connection, EncodeBody, Signature, Value, VarDict};
use rune_host::platform::portal::{self, CancelToken, RequestError, RequestTimeouts};

use super::{
    Answer, EmailComposed, EmailMessage, PageSetup, PageSetupValue, PrintPrepared, PrintSent, PrintSettings,
    PrintSetup, Step, Worker,
};

const PRINT: &str = "org.freedesktop.portal.Print";
const EMAIL: &str = "org.freedesktop.portal.Email";
/// Connecting, and each call, the portal's start included (registering the app has Rune's own, shorter
/// limit). The reader's choice, and the print service
/// taking the job, have no limit.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long `Print` waits, so that it doesn't follow `PreparePrint`'s answer at once. GTK's
/// backend (xdg-desktop-portal-gtk 1.15.1), given a `Print` 2 ms after that answer, writes an
/// empty file on the "Print to File" printer and still answers success; 50 ms later it writes the
/// file. Five times that, as it costs the reader nothing.
const PRINT_AFTER_DIALOG: Duration = Duration::from_millis(250);
/// How often that wait looks whether the step was canceled.
const CANCEL_CHECK: Duration = Duration::from_millis(10);
/// The most characters of a subject the portal takes.
const SUBJECT_LIMIT: usize = 200;

/// Starts `step` on a thread of its own, its dialog belonging to the viewer's window; `waker` runs
/// once its answer is there. To be called on the window's thread.
pub(super) fn start(step: Step, waker: Waker) -> io::Result<Worker> {
    let parent = parent();
    let cancel = Arc::new(CancelToken::new()?);
    let canceled = Arc::clone(&cancel);
    Worker::spawn(waker, move || cancel.cancel(), move || ask(&step, &parent, &canceled))
}

/// The viewer's window as the portal names it, for a dialog to belong to: its X11 id, or its
/// exported handle on Wayland, which Rune keeps per thread. Empty if it has neither.
fn parent() -> String {
    let wayland = rune_host::platform::wayland::foreign::wire::parent();
    let x11 = rune_shell::file_dialog::presenter::focused_x11_parent();
    rune_shell::file_dialog::portal_format::parent_window(x11, wayland.as_deref())
}

/// Asks the portal for `step` and waits for its answer: None once `cancel` ended it.
fn ask(step: &Step, parent: &str, cancel: &CancelToken) -> Option<Answer> {
    let (interface, name) = match step {
        Step::Dialog(_) | Step::Job(_) => (PRINT, "the print portal"),
        Step::Email(_) => (EMAIL, "the email portal"),
    };
    if cancel.is_cancelled() {
        return None;
    }
    let conn = match Connection::session_timeout(CALL_TIMEOUT) {
        Ok(conn) => conn,
        Err(rune_dbus::Error::TimedOut) => return Some(step.failed(format!("{name} timed out"))),
        // Without a session bus there's no portal either.
        Err(_) => return Some(step.no_service()),
    };
    portal::register_app_id(&conn);
    let version = match version(&conn, interface, cancel) {
        Ok(version) => version,
        Err(rune_dbus::Error::Cancelled) => return None,
        // Not taken as an old one, which would get only the first of an email's addresses.
        Err(rune_dbus::Error::TimedOut) => return Some(step.failed(format!("{name} timed out"))),
        // One that isn't there fails the call below too, which says so.
        Err(_) => 1,
    };
    let request = Request { conn: &conn, interface, cancel };
    let response = match step {
        Step::Dialog(options) => {
            let token = portal::next_token("print");
            let settings = settings_map(&options.settings);
            let page_setup = page_setup_map(&options.page_setup);
            let body = (parent, options.title.as_str(), settings, page_setup, print_options(&token, None, version));
            request.send("PreparePrint", &token, &body)
        }
        Step::Job(job) => {
            if !wait(PRINT_AFTER_DIALOG, cancel) {
                return None;
            }
            let file = match memory_file(&job.bytes) {
                Ok(file) => file,
                Err(e) => return Some(step.failed(format!("couldn't put the PDF in a memory file: {e}"))),
            };
            let token = portal::next_token("print");
            let body = (parent, job.title.as_str(), file, print_options(&token, job.setup.token, version));
            request.send("Print", &token, &body)
        }
        Step::Email(message) => {
            // Opened from their paths, as the portal reads each descriptor's path back.
            let mut files = Vec::new();
            for path in &message.attachments {
                match File::open(path) {
                    Ok(file) => files.push(file.into()),
                    Err(e) => return Some(step.failed(format!("couldn't open {}: {e}", path.display()))),
                }
            }
            let token = portal::next_token("email");
            request.send("ComposeEmail", &token, &(parent, email_options(&token, message, version, files)))
        }
    };
    Some(match (response, step) {
        (Ok((status, results)), Step::Dialog(_)) => Answer::Dialog(prepared(status, &results)),
        (Ok((status, _)), Step::Job(_)) => Answer::Job(sent(status)),
        (Ok((status, _)), Step::Email(_)) => Answer::Email(composed(status)),
        (Err(RequestError::Cancelled), _) => return None,
        (Err(RequestError::Dbus(e)), _) => call_failed(step, &e),
        (Err(RequestError::Unavailable), _) => step.no_service(),
        (Err(RequestError::TimedOut), _) => step.failed(format!("{name} timed out")),
        (Err(RequestError::Disconnected), _) => step.failed(format!("{name} disconnected")),
    })
}

/// The version of the portal's `interface`. `Connection::get_property` can't be canceled.
fn version(conn: &Connection, interface: &str, cancel: &CancelToken) -> rune_dbus::Result<u32> {
    let version: Value = conn.call_with_options(
        Some(portal::DEST),
        portal::PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(interface, "version"),
        CALL_TIMEOUT,
        Some(cancel.as_fd()),
        false,
    )?;
    Ok(version.unwrap_variants().as_u32().unwrap_or(1))
}

/// Waits for `time`. False, at once, if `cancel` ends the step.
fn wait(time: Duration, cancel: &CancelToken) -> bool {
    let until = Instant::now() + time;
    while !cancel.is_cancelled() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(CANCEL_CHECK));
    }
    false
}

/// Where a step's request goes, and what ends it early.
struct Request<'a> {
    conn: &'a Connection,
    interface: &'static str,
    cancel: &'a CancelToken,
}

impl Request<'_> {
    /// Calls `method` with `body`, whose options carry `token`, and waits for the response.
    fn send(&self, method: &str, token: &str, body: &impl EncodeBody) -> Result<(u32, VarDict), RequestError> {
        let timeouts = RequestTimeouts { rpc: CALL_TIMEOUT, response: None };
        portal::request(self.conn, self.interface, token, method, body, timeouts, Some(self.cancel))
    }
}

/// Why `step` couldn't be asked: without a portal, or a backend for it, there's no service.
fn call_failed(step: &Step, e: &rune_dbus::Error) -> Answer {
    if portal::is_unavailable(e) { step.no_service() } else { step.failed(e.to_string()) }
}

/// A list of strings, typed so even when it's empty.
fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Value {
    Value::Array(Signature::from_static("s"), items.into_iter().map(Value::from).collect())
}

/// The options for `PreparePrint` (no `print_token`) or `Print`. From version 3 on they say that
/// it's PDF, for a Print to File that offers other formats (GTK's 1.15.1 offers them anyway).
fn print_options(token: &str, print_token: Option<u32>, version: u32) -> HashMap<&'static str, Value> {
    let mut map = HashMap::from([("handle_token", Value::from(token)), ("modal", Value::from(true))]);
    if let Some(print_token) = print_token {
        map.insert("token", Value::from(print_token));
    }
    if version >= 3 {
        map.insert("supported_output_file_formats", strings(["pdf"]));
    }
    map
}

fn settings_map(settings: &PrintSettings) -> HashMap<&str, Value> {
    settings.0.iter().map(|(k, v)| (k.as_str(), Value::from(v.as_str()))).collect()
}

fn page_setup_map(page_setup: &PageSetup) -> HashMap<&str, Value> {
    let value = |v: &PageSetupValue| match v {
        PageSetupValue::Text(text) => Value::from(text.as_str()),
        PageSetupValue::Number(n) => Value::from(*n),
    };
    page_setup.0.iter().map(|(k, v)| (k.as_str(), value(v))).collect()
}

/// The entries of the response's `key`, which maps names to values; none if it isn't there.
fn entries<'a>(results: &'a VarDict, key: &str) -> impl Iterator<Item = (String, &'a Value)> {
    let entries = results.get(key).and_then(|v| v.unwrap_variants().as_dict()).map_or(&[][..], |(_, _, e)| e);
    entries.iter().filter_map(|(k, v)| Some((k.as_str()?.to_string(), v.unwrap_variants())))
}

fn page_setup_value(v: &Value) -> Option<PageSetupValue> {
    Some(match v {
        Value::Str(s) => PageSetupValue::Text(s.clone()),
        Value::F64(n) => PageSetupValue::Number(*n),
        Value::I32(n) => PageSetupValue::Number(f64::from(*n)),
        Value::U32(n) => PageSetupValue::Number(f64::from(*n)),
        Value::I16(n) => PageSetupValue::Number(f64::from(*n)),
        Value::U16(n) => PageSetupValue::Number(f64::from(*n)),
        Value::U8(n) => PageSetupValue::Number(f64::from(*n)),
        Value::I64(n) => PageSetupValue::Number(*n as f64),
        Value::U64(n) => PageSetupValue::Number(*n as f64),
        _ => return None,
    })
}

/// `PreparePrint`'s response: 0 is the reader's choice; 1 is a cancel, and so is 2, a dialog that
/// ended another way (GTK's answer to its Cancel button and to Esc).
fn prepared(status: u32, results: &VarDict) -> PrintPrepared {
    match status {
        0 => {
            let settings = entries(results, "settings").filter_map(|(k, v)| Some((k, v.as_str()?.to_string())));
            let page_setup = entries(results, "page-setup").filter_map(|(k, v)| Some((k, page_setup_value(v)?)));
            let mut setup = PrintSetup::new(PrintSettings(settings.collect()), PageSetup(page_setup.collect()));
            setup.token = results.get("token").and_then(|v| v.unwrap_variants().as_u32());
            PrintPrepared::Ready(setup)
        }
        1 | 2 => PrintPrepared::Canceled,
        n => PrintPrepared::Unavailable(format!("the print dialog ended with an error (portal response {n})")),
    }
}

/// `Print`'s response, which has no results.
fn sent(status: u32) -> PrintSent {
    if status == 0 { PrintSent::Sent } else { PrintSent::NotConfirmed }
}

/// `ComposeEmail`'s response. GTK's backend answers 2 when it couldn't start a mail program.
fn composed(status: u32) -> EmailComposed {
    match status {
        0 => EmailComposed::Opened,
        1 => EmailComposed::Canceled,
        n => EmailComposed::Unavailable(format!("the mail program couldn't open the message (portal response {n})")),
    }
}

/// The options for `ComposeEmail`, on a portal of `version`: `message`, with `files` its
/// attachments (see [`EmailMessage`] for what's left out).
fn email_options(
    token: &str,
    message: &EmailMessage,
    version: u32,
    files: Vec<OwnedFd>,
) -> HashMap<&'static str, Value> {
    let mut map = HashMap::from([
        ("handle_token", Value::from(token)),
        ("subject", Value::from(one_line_subject(&message.subject))),
        ("body", Value::from(message.body.as_str())),
    ]);
    if version >= 3 {
        for (key, list) in [("addresses", &message.to), ("cc", &message.cc), ("bcc", &message.bcc)] {
            let valid: Vec<&str> = valid_addresses(list).collect();
            if !valid.is_empty() {
                map.insert(key, strings(valid));
            }
        }
    } else if let Some(first) = valid_addresses(&message.to).next() {
        map.insert("address", Value::from(first));
    }
    if !files.is_empty() {
        let files = files.into_iter().map(Value::from).collect();
        map.insert("attachment_fds", Value::Array(Signature::from_static("h"), files));
    }
    map
}

/// `subject` as the portal takes it: line breaks and tabs as spaces, and not too long.
fn one_line_subject(subject: &str) -> String {
    subject.chars().map(|c| if c.is_control() { ' ' } else { c }).take(SUBJECT_LIMIT).collect()
}

/// The addresses of `list` the portal takes, trimmed: one it doesn't has it refuse the message.
fn valid_addresses(list: &[String]) -> impl Iterator<Item = &str> {
    list.iter().map(|a| a.trim()).filter(|a| is_valid_address(a))
}

/// Is `address` a valid email address by HTML's rule, which the portal goes by?
fn is_valid_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else { return false };
    let local_ok = |c: char| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c);
    let label_ok = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    !local.is_empty() && local.chars().all(local_ok) && domain.split('.').all(label_ok)
}

/// `bytes` as a file in memory alone, at its start: the print service reads from where the
/// descriptor is.
fn memory_file(bytes: &[u8]) -> io::Result<OwnedFd> {
    // SAFETY: the name is a C string, and the flag is one the call knows.
    let fd = unsafe { libc::memfd_create(c"pagurus-pdf-print".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call just made `fd`, and nothing else owns it.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(bytes)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(file.into())
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;
    use crate::portal::{PrintJob, PrintOptions, PrintPages};

    fn dict(pairs: Vec<(&str, Value)>) -> Value {
        Value::from(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<VarDict>())
    }

    #[test]
    fn a_canceled_step_asks_nothing_and_stops_waiting() {
        let cancel = CancelToken::new().unwrap();
        assert!(wait(Duration::from_millis(20), &cancel));
        cancel.cancel();
        let start = Instant::now();
        assert!(!wait(Duration::from_secs(20), &cancel));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(ask(&Step::Email(email()), "", &cancel), None);
    }

    #[test]
    fn options_carry_the_token_and_ask_for_pdf_from_version_3() {
        let dialog = print_options("t1", None, 3);
        assert_eq!(dialog.get("handle_token"), Some(&Value::from("t1")));
        assert_eq!(dialog.get("modal"), Some(&Value::from(true)));
        assert_eq!(dialog.get("supported_output_file_formats"), Some(&strings(["pdf"])));
        assert!(!dialog.contains_key("token"), "PreparePrint takes none");
        let old = print_options("t2", Some(7), 2);
        assert!(!old.contains_key("supported_output_file_formats"), "version 2 doesn't know it");
        assert_eq!(old.get("token"), Some(&Value::from(7u32)));
    }

    #[test]
    fn settings_and_page_setup_go_as_the_portal_types_them() {
        let settings = PrintSettings([("duplex".to_string(), "vertical".to_string())].into());
        assert_eq!(settings_map(&settings), HashMap::from([("duplex", Value::from("vertical"))]));
        let page_setup = PageSetup(
            [
                ("PPDName".to_string(), PageSetupValue::Text("A4".into())),
                ("Width".to_string(), PageSetupValue::Number(210.0)),
            ]
            .into(),
        );
        let sent = HashMap::from([("PPDName", Value::from("A4")), ("Width", Value::from(210.0))]);
        assert_eq!(page_setup_map(&page_setup), sent);
    }

    #[test]
    fn a_choice_comes_back_with_its_settings_page_setup_pages_and_token() {
        let settings = dict(vec![
            ("print-pages", Value::from("ranges")),
            ("page-ranges", Value::from("0-1,4")),
            ("n-copies", Value::Variant(Box::new(Value::from("2")))),
            ("odd", Value::from(3u32)),
        ]);
        let page_setup =
            dict(vec![("Name", Value::from("iso_a4")), ("Height", Value::from(297.0)), ("Margin", Value::from(5i32))]);
        let results = VarDict::from([
            ("settings".to_string(), settings),
            ("page-setup".to_string(), page_setup),
            ("token".to_string(), Value::from(41u32)),
        ]);
        let PrintPrepared::Ready(setup) = prepared(0, &results) else { panic!("a choice") };
        assert_eq!(setup.token, Some(41));
        assert_eq!(setup.pages, PrintPages::Ranges(vec![0..=1, 4..=4]));
        assert_eq!(setup.settings.0.get("n-copies").map(String::as_str), Some("2"));
        assert!(!setup.settings.0.contains_key("odd"), "settings are strings");
        assert_eq!(setup.page_setup.0.get("Name"), Some(&PageSetupValue::Text("iso_a4".into())));
        assert_eq!(setup.page_setup.0.get("Height"), Some(&PageSetupValue::Number(297.0)));
        assert_eq!(setup.page_setup.0.get("Margin"), Some(&PageSetupValue::Number(5.0)));

        let empty = PrintSetup::new(PrintSettings::default(), PageSetup::default());
        assert_eq!(prepared(0, &VarDict::new()), PrintPrepared::Ready(empty));
        assert_eq!(prepared(1, &results), PrintPrepared::Canceled);
        assert_eq!(prepared(2, &results), PrintPrepared::Canceled, "GTK's Cancel button and Esc");
        assert!(matches!(prepared(3, &results), PrintPrepared::Unavailable(_)));
    }

    #[test]
    fn only_response_0_confirms_a_job() {
        assert_eq!(sent(0), PrintSent::Sent);
        assert_eq!(sent(1), PrintSent::NotConfirmed);
        assert_eq!(sent(2), PrintSent::NotConfirmed, "KDE answers 2 when lpr succeeded");
    }

    #[test]
    fn the_pdf_goes_as_a_memory_file_read_from_its_start() {
        let mut file = File::from(memory_file(b"%PDF-1.7 ...").unwrap());
        let mut read = Vec::new();
        file.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"%PDF-1.7 ...");
    }

    #[test]
    fn no_portal_or_no_backend_is_no_service_and_another_error_says_why() {
        let error = |name: &str| rune_dbus::Error::MethodError {
            name: format!("org.freedesktop.DBus.Error.{name}"),
            message: Some("by policy".into()),
        };
        let dialog = Step::Dialog(PrintOptions::default());
        for name in ["ServiceUnknown", "UnknownInterface", "UnknownMethod"] {
            assert_eq!(call_failed(&dialog, &error(name)), Answer::Dialog(PrintPrepared::NoService), "{name}");
        }
        let denied = call_failed(&dialog, &error("AccessDenied"));
        assert!(
            matches!(&denied, Answer::Dialog(PrintPrepared::Unavailable(why)) if why.contains("by policy")),
            "{denied:?}"
        );
        let setup = PrintSetup::new(PrintSettings::default(), PageSetup::default());
        let job = Step::Job(PrintJob { title: "a.pdf".into(), setup, bytes: Default::default() });
        assert_eq!(call_failed(&job, &error("ServiceUnknown")), Answer::Job(PrintSent::NotConfirmed));
        let email = Step::Email(email());
        assert_eq!(call_failed(&email, &error("ServiceUnknown")), Answer::Email(EmailComposed::NoService));
    }

    fn email() -> EmailMessage {
        EmailMessage {
            to: vec!["a@b.com".into(), "not an address".into(), "c@d.org".into()],
            cc: vec!["e@f.net".into()],
            bcc: vec!["bad@".into()],
            subject: "Trip\nBerlin".into(),
            body: "Line 1\nLine 2".into(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn email_options_leave_out_what_the_portal_would_refuse_the_message_for() {
        let options = email_options("t1", &email(), 4, Vec::new());
        assert_eq!(options.get("handle_token"), Some(&Value::from("t1")));
        assert_eq!(options.get("addresses"), Some(&strings(["a@b.com", "c@d.org"])));
        assert_eq!(options.get("cc"), Some(&strings(["e@f.net"])));
        assert!(!options.contains_key("bcc"), "no valid one");
        assert_eq!(options.get("subject"), Some(&Value::from("Trip Berlin")));
        assert_eq!(options.get("body"), Some(&Value::from("Line 1\nLine 2")), "the body keeps its lines");
        assert!(!options.contains_key("address") && !options.contains_key("attachment_fds"));
    }

    #[test]
    fn before_version_3_the_email_goes_to_the_first_address_alone() {
        let options = email_options("t1", &email(), 2, Vec::new());
        assert_eq!(options.get("address"), Some(&Value::from("a@b.com")));
        assert!(!options.contains_key("addresses") && !options.contains_key("cc"));
        let none = EmailMessage { subject: "s".into(), ..Default::default() };
        assert!(!email_options("t1", &none, 2, Vec::new()).contains_key("address"));
        assert!(!email_options("t1", &none, 4, Vec::new()).contains_key("addresses"));
    }

    #[test]
    fn attachments_go_as_descriptors() {
        let file = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        let options = email_options("t1", &email(), 4, vec![file.into()]);
        let Some((kind, files)) = options.get("attachment_fds").and_then(Value::as_array) else { panic!("a list") };
        assert_eq!((kind, files.len()), (&Signature::from_static("h"), 1));
    }

    #[test]
    fn the_mail_programs_answer_is_opened_canceled_or_why_not() {
        assert_eq!(composed(0), EmailComposed::Opened);
        assert_eq!(composed(1), EmailComposed::Canceled);
        assert!(matches!(composed(2), EmailComposed::Unavailable(why) if why.contains("mail program")));
    }

    #[test]
    fn addresses_are_kept_as_the_portal_checks_them() {
        for ok in ["a@b", "first.last+tag@example.co.uk", "o'neil@x-y.org", "a@b.c"] {
            assert!(is_valid_address(ok), "{ok}");
        }
        let bad = ["", "ab", "@b.com", "a@", "a@b..c", "a@-b.com", "a@b-.com", "a b@c.com", "a@b@c", "ä@b.com"];
        for bad in bad.into_iter().chain(["a@b_c.com", &format!("a@{}.com", "x".repeat(64))]) {
            assert!(!is_valid_address(bad), "{bad}");
        }
        let list = [" a@b.com ".to_string(), "nobody".into(), String::new(), "c@d.org".into()];
        assert_eq!(valid_addresses(&list).collect::<Vec<_>>(), ["a@b.com", "c@d.org"]);
    }

    #[test]
    fn the_subject_is_one_line_of_at_most_200_characters() {
        assert_eq!(one_line_subject("Trip\non 1.2.\r\tBerlin"), "Trip on 1.2.  Berlin");
        assert_eq!(one_line_subject(&"ä".repeat(250)).chars().count(), SUBJECT_LIMIT);
    }
}
