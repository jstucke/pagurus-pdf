//! App tests for web links: the question before opening one, Ctrl+click without it, and the toast when it
//! doesn't open.

use super::*;

/// Page 1's link to a web address, and to an email address (see `make_fixture.rs`).
const TO_THE_WEB: usize = 5;
const TO_AN_EMAIL_ADDRESS: usize = 6;

#[test]
fn resting_on_a_web_link_shows_its_full_address_and_how_to_open_it_at_once() {
    let mut rt = app();
    let at = over_link(&rt, TO_THE_WEB, 0.5);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Pointer);
    assert_eq!(tooltip_at(&mut rt, at), Some(format!("{WEB_ADDRESS}\nCtrl+click to open")));
    let at = over_link(&rt, TO_AN_EMAIL_ADDRESS, 0.5);
    assert_eq!(tooltip_at(&mut rt, at).as_deref(), Some("mailto:someone@example.com\nCtrl+click to open"));
}

#[test]
fn a_click_on_a_web_link_asks_before_opening_it_showing_the_whole_address() {
    let (mut rt, opened) = app_recording();
    let scroll = rt.state.scroll.get();
    click_link(&mut rt, TO_THE_WEB);
    assert!(dialog_open(&rt), "the dialog asks");
    assert_eq!(
        dialog_texts(&rt),
        ["Open link?", WEB_ADDRESS, "Ctrl+click opens links without asking.", "Cancel", "Open"]
    );
    assert!(opened.borrow().is_empty(), "nothing opens before the reader says so");
    assert_eq!(rt.state.scroll.get(), scroll, "the view stays");
    // The address is too long for one line: it wraps inside the dialog rather than being cut.
    let panel = rt.presented("openlink-dialog").expect("the dialog drawn").0;
    let address = rt.presented("openlink-address").expect("the address drawn").0;
    assert!(address[3] > 30.0, "on more than one line: {address:?}");
    assert!(
        address[0] >= panel[0] && address[0] + address[2] <= panel[0] + panel[2],
        "inside the dialog: {address:?} in {panel:?}"
    );
    assert!(panel[3] < 368.0, "the dialog is as tall as its content: {panel:?}");
}

#[test]
fn enter_or_open_in_the_dialog_opens_the_web_link() {
    let (mut rt, opened) = app_recording();
    click_link(&mut rt, TO_THE_WEB);
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert_eq!(*opened.borrow(), [WEB_ADDRESS], "Open is the default");

    click_link(&mut rt, TO_THE_WEB);
    click_on(&mut rt, "openlink-open");
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert_eq!(*opened.borrow(), [WEB_ADDRESS, WEB_ADDRESS]);
}

#[test]
fn esc_cancel_the_close_button_and_a_click_outside_the_dialog_open_nothing() {
    let (mut rt, opened) = app_recording();
    let outside = over_link(&rt, TO_PAGE_2, 0.5);
    for way in ["Esc", "Cancel", "the close button", "a click outside"] {
        click_link(&mut rt, TO_THE_WEB);
        assert!(dialog_open(&rt), "{way}");
        let scroll = rt.state.scroll.get();
        match way {
            "Esc" => key(&mut rt, Key::Escape),
            "Cancel" => click_on(&mut rt, "openlink-cancel"),
            "the close button" => click_on(&mut rt, "close"),
            // Over a link behind the dialog, which mustn't take the click.
            _ => click(&mut rt, outside, 1),
        }
        settle(&mut rt);
        assert!(!dialog_open(&rt), "{way} closes the dialog");
        assert_eq!(rt.state.scroll.get(), scroll, "{way}: the view stays");
    }
    assert!(opened.borrow().is_empty(), "{:?}", opened.borrow());
}

#[test]
fn while_the_dialog_asks_the_document_takes_no_keys() {
    let (mut rt, _) = app_recording();
    click_link(&mut rt, TO_THE_WEB);
    let (scroll, tool) = (rt.state.scroll.get(), rt.state.tool);
    for k in [Key::Right, Key::End, Key::PageDown] {
        key(&mut rt, k);
    }
    type_key(&mut rt, "h", Mods::default());
    settle(&mut rt);
    assert_eq!((rt.state.scroll.get(), rt.state.tool), (scroll, tool));
    assert!(dialog_open(&rt));
}

#[test]
fn ctrl_click_opens_a_web_link_without_asking() {
    let (mut rt, opened) = app_recording();
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    assert!(!dialog_open(&rt));
    assert_eq!(*opened.borrow(), [WEB_ADDRESS]);
}

#[test]
fn an_email_link_asks_the_same_way_and_then_opens_the_address() {
    let (mut rt, opened) = app_recording();
    click_link(&mut rt, TO_AN_EMAIL_ADDRESS);
    assert_eq!(
        dialog_texts(&rt),
        ["Open link?", "mailto:someone@example.com", "Ctrl+click opens links without asking.", "Cancel", "Open"]
    );
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(*opened.borrow(), ["mailto:someone@example.com"]);
}

#[test]
fn a_link_that_runs_a_script_is_plain_page_and_opens_nothing() {
    let (mut rt, opened) = app_recording();
    let (first, _) = find(&rt, 0, "A link that runs a script.");
    let at = over_glyph(&rt, 0, first + 3, 0.5);
    assert_eq!(cursor_at(&mut rt, at), Cursor::Text, "the I-beam, as over other words");
    assert_eq!(tooltip_at(&mut rt, at), None);
    click(&mut rt, at, 1);
    settle(&mut rt);
    with_ctrl(&mut rt, |rt| click(rt, at, 1));
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert!(opened.borrow().is_empty(), "{:?}", opened.borrow());
}

#[test]
fn assistive_tech_activating_a_web_link_gets_the_dialog_too() {
    let (mut rt, opened) = app_recording();
    let key = format!("link0-{TO_THE_WEB}-0");
    // Even with Ctrl held (while the frame runs the action): activation is a plain click.
    with_ctrl(&mut rt, |rt| {
        assert!(rt.accessibility_action(&key, rune::accesskit::Action::Click, None));
        settle(rt);
    });
    assert!(dialog_open(&rt));
    assert!(opened.borrow().is_empty());
    let tree = rt.accessibility_tree();
    let (_, panel) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some("openlink-dialog")).expect("the dialog in the tree");
    assert_eq!((panel.role(), panel.label()), (rune::accesskit::Role::Dialog, Some("Open link?")));
}

// -- Those that fail to open ----------------------------------------------------------------------

/// The viewer on the test document, with an opener that fails with `failure`.
fn app_failing(failure: OpenFailure) -> Runtime<State> {
    let mut rt = app();
    rt.state.opener = Box::new(Recorder { opened: Rc::default(), failure: Some(failure) });
    rt
}

/// Is the toast about a link that didn't open showing?
fn toast_open(rt: &Runtime<State>) -> bool {
    overlay(rt, "linkfailed").is_some()
}

/// The texts the toast shows, in order.
fn toast_texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "linkfailed")
}

/// Clicks the toast's button labeled `label`.
fn click_in_toast(rt: &mut Runtime<State>, label: &str) {
    let (toast, inside) = overlay(rt, "linkfailed").expect("the toast");
    let button = inside
        .into_iter()
        .find(|e| e.role == "button" && e.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no {label} button in the toast"));
    // The kit's toast buttons have no key to ask `presented` for, so this goes by the layout's
    // rect: it's where they're drawn once the toast has moved in, which is where it's drawn.
    assert_eq!(rt.presented("linkfailed").expect("the toast drawn").0, toast.rect, "the toast has settled");
    let [x, y, w, h] = button.rect;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
}

#[test]
fn a_web_link_that_fails_to_open_says_why_and_how_to_fix_it() {
    let link = "Couldn't open the link";
    let cases = [
        (
            OpenFailure::NoOpener,
            TO_THE_WEB,
            link,
            "xdg-open is missing. Install the xdg-utils package with your system's package manager.",
        ),
        (
            OpenFailure::NoApp,
            TO_THE_WEB,
            link,
            "No default web browser is set. Choose one in your system settings under Default Applications.",
        ),
        (
            OpenFailure::NoApp,
            TO_AN_EMAIL_ADDRESS,
            "Couldn't open the email address",
            "No default email app is set. Choose one in your system settings under Default Applications.",
        ),
        (OpenFailure::Other("exit code 4".into()), TO_THE_WEB, link, "xdg-open: exit code 4."),
        (OpenFailure::Other("exit code 4".into()), TO_AN_EMAIL_ADDRESS, link, "xdg-open: exit code 4."),
        (OpenFailure::Unsupported, TO_THE_WEB, link, "Opening links isn't supported on this system yet."),
    ];
    for (failure, k, title, why) in cases {
        let mut rt = app_failing(failure.clone());
        assert!(!toast_open(&rt));
        with_ctrl(&mut rt, |rt| click_link(rt, k));
        assert!(toast_open(&rt), "{failure:?}");
        assert_eq!(toast_texts(&rt), [title, why, "Copy link"], "{failure:?}");
    }
}

#[test]
fn the_toast_shows_at_the_window_s_bottom_right_over_the_document() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    let [x, y, w, h] = rt.presented("linkfailed").expect("the toast drawn").0;
    assert!(x > WINDOW.0 / 2.0 && x + w <= WINDOW.0, "on the right: {x} {w}");
    assert!(y > WINDOW.1 / 2.0 && y + h <= WINDOW.1, "at the bottom: {y} {h}");
}

#[test]
fn a_link_opened_from_the_dialog_that_fails_says_so_too() {
    let mut rt = app_failing(OpenFailure::NoOpener);
    click_link(&mut rt, TO_THE_WEB);
    assert!(!toast_open(&rt), "nothing tried yet");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(!dialog_open(&rt));
    assert!(toast_open(&rt));
}

#[test]
fn copy_link_in_the_toast_copies_the_whole_address_and_closes_it() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    rt.copy_request = None;
    click_in_toast(&mut rt, "Copy link");
    settle(&mut rt);
    assert_eq!(rt.copy_request.as_ref().map(|w| w.content().text().to_string()).as_deref(), Some(WEB_ADDRESS));
    assert!(!toast_open(&rt));
}

#[test]
fn the_toast_s_close_button_closes_it() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    rt.copy_request = None;
    click_in_toast(&mut rt, "Close");
    settle(&mut rt);
    assert!(!toast_open(&rt));
    assert!(rt.copy_request.is_none(), "nothing copied");
}

#[test]
fn the_toast_goes_after_about_ten_seconds() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    // click_link let two seconds pass already.
    for _ in 0..7 {
        rt.frame(1.0);
    }
    assert!(toast_open(&rt), "still there after 9 s");
    rt.frame(1.0);
    rt.frame(0.1);
    assert!(!toast_open(&rt), "gone after 10 s");
}

#[test]
fn another_failure_replaces_the_toast_and_starts_its_time_again() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    for _ in 0..6 {
        rt.frame(1.0);
    }
    with_ctrl(&mut rt, |rt| click_link(rt, TO_AN_EMAIL_ADDRESS));
    let toasts = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("linkfailed") && !e.exiting).count();
    assert_eq!(toasts, 1);
    assert_eq!(toast_texts(&rt)[0], "Couldn't open the email address");
    for _ in 0..7 {
        rt.frame(1.0);
    }
    assert!(toast_open(&rt), "9 s after the second failure");
}

#[test]
fn presses_on_the_toast_stay_with_it() {
    let mut rt = app_failing(OpenFailure::NoApp);
    rt.state.per_doc.sel = None;
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    let [x, y, w, _] = rt.presented("linkfailed").expect("the toast drawn").0;
    // On the toast's own surface, beside its title: a drag selects nothing behind it.
    let at = (x + w * 0.75, y + 22.0);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(at.0, at.1);
    rt.pointer_move(at.0 - 300.0, at.1 - 200.0);
    rt.pointer_up(at.0 - 300.0, at.1 - 200.0);
    settle(&mut rt);
    assert!(rt.state.per_doc.sel.is_none(), "no selection behind the toast");
    assert!(toast_open(&rt));
}

#[test]
fn assistive_tech_reads_the_toast_as_a_status_with_its_reason() {
    let mut rt = app_failing(OpenFailure::NoApp);
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    let tree = rt.accessibility_tree();
    let (_, toast) =
        tree.nodes.iter().find(|(_, n)| n.author_id() == Some("linkfailed")).expect("the toast in the tree");
    assert_eq!(
        (toast.role(), toast.label(), toast.description()),
        (
            rune::accesskit::Role::Status,
            Some("Couldn't open the link"),
            Some("No default web browser is set. Choose one in your system settings under Default Applications.")
        )
    );
}

#[test]
fn a_web_link_that_opens_shows_no_toast() {
    let (mut rt, opened) = app_recording();
    with_ctrl(&mut rt, |rt| click_link(rt, TO_THE_WEB));
    assert_eq!(opened.borrow().len(), 1);
    assert!(!toast_open(&rt));
}
