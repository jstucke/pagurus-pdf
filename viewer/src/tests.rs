//! App tests: the whole viewer driven through Rune's headless `Runtime` (pointer, keys,
//! wheel), checked through its state, the copied text and where pages are drawn. The tests are in a file
//! per topic; here are the helpers that several of them use, unless a topic's file has them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::layout::PAD;
use crate::opener::{OpenFailure, Opener, Report};
use crate::portal::{EmailComposed, PrintPrepared, PrintSent, Step};
use pdfcore::{Point, WebAddress};
use rune::{Cursor, Env, Mods, PointerButton, Runtime, WheelEvent};

/// Made by `cargo run -p pdfcore --example make_fixture`.
const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf");

/// A CA's certificate for web servers alone (`extendedKeyUsage=serverAuth`), made with OpenSSL.
pub(crate) const WEB_CA: &str = "\
-----BEGIN CERTIFICATE-----
MIIBlzCCATygAwIBAgIUOe3PA7RcmMdRVsvPd6l7o8ZDjTowCgYIKoZIzj0EAwIw
FjEUMBIGA1UEAwwLVGVzdCBXZWIgQ0EwHhcNMjYxMjIzMDk0NzQxWhcNMzYxMjIw
MDk0NzQxWjAWMRQwEgYDVQQDDAtUZXN0IFdlYiBDQTBZMBMGByqGSM49AgEGCCqG
SM49AwEHA0IABMbsNrbtRjH/dldnS61KaupuwWULFspgl0RgqiKf5nGvRvRBbOrW
KVtn8TcxlpibnsePxVCycBb/ykZbm8/N2xijaDBmMB0GA1UdDgQWBBRuOzyeW2Qn
HDjymaDRJzZtOUtRMTAfBgNVHSMEGDAWgBRuOzyeW2QnHDjymaDRJzZtOUtRMTAP
BgNVHRMBAf8EBTADAQH/MBMGA1UdJQQMMAoGCCsGAQUFBwMBMAoGCCqGSM49BAMC
A0kAMEYCIQDkdqha3X1yEfsRrLvkLuCEQfnfzuPg2fS+M4XmwIixsAIhALwobKf2
n6xENe2FaggRUyUDu4/KEFGjCvipr+O7zRTe
-----END CERTIFICATE-----
";

mod attached_files;
mod card_color;
mod card_delete;
mod card_text;
mod choosing_comments;
mod comment_list;
mod comment_list_keys;
mod comments;
mod cursor;
mod delete;
mod edits;
mod empty_fields;
mod form_fill;
mod form_scripts;
mod form_validate;
mod form_view;
mod history;
mod insert;
mod links;
mod mark_control;
mod marks;
mod opening;
mod outline;
mod pages;
mod password;
mod placing;
mod position;
mod print;
mod read_only;
mod rendering;
mod reorder;
mod repair;
mod save;
mod scroll_bar;
mod selection;
pub(crate) mod settings;
mod sidebar_switcher;
mod sidebar_width;
mod sign;
mod signature_bar;
mod signature_on_page;
mod signatures;
mod toolbar_overflow;
mod tools;
mod trust_signer;
mod view_modes;
mod web_links;
mod wheel;
mod window;
mod zoom;

/// The viewer on the test document, headless at 2x, settled.
fn app() -> Runtime<State> {
    app_on(SAMPLE)
}

/// The viewer on the document at `path`, headless at 2x, settled.
fn app_on(path: &str) -> Runtime<State> {
    let rt = started_with(path);
    assert!(rt.state.doc.is_some(), "{:?}", rt.state.error);
    rt
}

/// The viewer started with `path` on the command line, whether or not it opens, headless at 2x,
/// settled.
fn started_with(path: &str) -> Runtime<State> {
    let mut s = new_state(true);
    s.open(Path::new(path), None);
    let mut rt = Runtime::new(s, view, WINDOW, Env { system_dark: true, scale: 2.0 });
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    rt
}

/// The print dialog, print job or new email the viewer asked for (see `portal`), and answers to
/// it as the desktop would give them. An answer fails if something else, or nothing, is open.
trait PortalSteps {
    fn print_request(&self) -> Option<&Step>;
    fn resolve_print_dialog(&mut self, prepared: PrintPrepared) -> Result<(), &'static str>;
    fn resolve_print_job(&mut self, sent: PrintSent) -> Result<(), &'static str>;
    fn resolve_email(&mut self, composed: EmailComposed) -> Result<(), &'static str>;
}

impl PortalSteps for Runtime<State> {
    fn print_request(&self) -> Option<&Step> {
        self.state.portal_step.as_ref()
    }

    fn resolve_print_dialog(&mut self, prepared: PrintPrepared) -> Result<(), &'static str> {
        let Some(Step::Dialog(_, on_answer)) = self.state.portal_step.take() else {
            return Err("no print dialog is open");
        };
        self.update(|s, tx| on_answer(s, prepared, tx));
        Ok(())
    }

    fn resolve_print_job(&mut self, sent: PrintSent) -> Result<(), &'static str> {
        let Some(Step::Job(_, on_answer)) = self.state.portal_step.take() else {
            return Err("no print job is being sent");
        };
        self.update(|s, tx| on_answer(s, sent, tx));
        Ok(())
    }

    fn resolve_email(&mut self, composed: EmailComposed) -> Result<(), &'static str> {
        let Some(Step::Email(_, on_answer)) = self.state.portal_step.take() else {
            return Err("no email is being composed");
        };
        self.update(|s, tx| on_answer(s, composed, tx));
        Ok(())
    }
}

/// The viewer with no document open.
fn empty_app() -> Runtime<State> {
    let mut rt = Runtime::new(new_state(true), view, WINDOW, Env { system_dark: true, scale: 2.0 });
    rt.poll = Some(poll);
    rt.on_key = Some(on_key);
    setup(&mut rt.state, Arc::new(|| {}));
    settle(&mut rt);
    rt
}

/// Drops the test document onto the window, as from a file manager.
fn drop_sample(rt: &mut Runtime<State>) {
    // Right of the middle: a sidebar wide enough for its tabs reaches past it.
    rt.drop_files(vec![SAMPLE.into()], Some((WINDOW.0 * 0.75, WINDOW.1 / 2.0)));
    settle(rt);
    assert!(rt.state.doc.is_some(), "opened: {:?}", rt.state.error);
}

/// The open document's form view (it shows in one).
fn form_view(rt: &Runtime<State>) -> &crate::form::FormView {
    rt.state.doc.as_ref().unwrap().form().expect("in the form view")
}

/// Let two seconds pass, for animations, timers and the workers' results. Once nothing moves, the
/// rest passes in one step instead of frame by frame: the runtime still polls at each timer due on
/// the way. The last two frames are ordinary ones, to draw what that step changed.
fn settle(rt: &mut Runtime<State>) {
    const FRAME: f64 = 1.0 / 60.0;
    let mut left = 120;
    let mut idle = 0;
    while left > 2 && idle < 3 {
        idle = if rt.frame(FRAME) { 0 } else { idle + 1 };
        left -= 1;
    }
    if left > 2 {
        rt.frame(f64::from(left - 2) * FRAME);
    }
    for _ in 0..2 {
        rt.frame(FRAME);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
}

/// What the text element `key` shows.
fn shown_text(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
        .unwrap_or_else(|| panic!("no text {key}"))
}

/// Toolbar button `key` as assistive technology reads it: its name and whether it's pressed.
fn tool_button(rt: &Runtime<State>, key: &str) -> Option<(String, bool)> {
    let tree = rt.accessibility_tree();
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some(key))?;
    Some((n.label().unwrap_or_default().to_string(), n.toggled() == Some(rune::a11y::Toggled::True)))
}

/// Which fit buttons the toolbar shows pressed: (Fit width, Fit height).
fn pressed_fits(rt: &Runtime<State>) -> (bool, bool) {
    let width = tool_button(rt, "fitwidth").expect("Fit width button");
    let height = tool_button(rt, "fitheight").expect("Fit height button");
    assert_eq!((width.0.as_str(), height.0.as_str()), ("Fit width", "Fit height"));
    (width.1, height.1)
}

/// Glyph index where `needle` (spaces ignored) starts on `page`, and the glyph count it spans.
fn find(rt: &Runtime<State>, page: usize, needle: &str) -> (usize, usize) {
    let text = rt.state.doc.as_ref().unwrap().pages[page].text.clone().expect("text layer");
    let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
    let mut starts = Vec::new();
    let mut flat = String::new();
    for g in &text.glyphs {
        starts.push(flat.len());
        flat.push_str(&g.text);
    }
    let at = flat.find(&needle).unwrap_or_else(|| panic!("{needle:?} not on page {page}"));
    let first = starts.iter().position(|&s| s == at).expect("starts on a glyph");
    let last = starts.iter().rposition(|&s| s < at + needle.len()).unwrap();
    (first, last - first + 1)
}

/// Window point over glyph `i` of `page`: `t` along its advance, mid-height.
fn over_glyph(rt: &Runtime<State>, page: usize, i: usize, t: f64) -> (f32, f32) {
    let s = &rt.state;
    let g = &s.doc.as_ref().unwrap().pages[page].text.as_ref().unwrap().glyphs[i];
    let p = g.origin + g.dir * (g.advance * t) + g.up * (g.size * 0.3);
    let r = s.layout().unwrap().rects[page];
    let v = rect(rt, "viewport");
    let [sx, sy] = s.scroll.get();
    (v[0] + r[0] + p.x as f32 * s.zoom - sx, v[1] + r[1] + p.y as f32 * s.zoom - sy)
}

fn copied(rt: &mut Runtime<State>) -> String {
    rt.copy_request = None;
    rt.key(KeyEvent { key: Key::Command('c'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    // A copy that waits for text lands from poll a frame or two later.
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    rt.copy_request.as_ref().map(|w| w.content().text().to_string()).unwrap_or_default()
}

// -- Keys and the pointer -------------------------------------------------------------------------

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
}

fn command(rt: &mut Runtime<State>, c: char) {
    rt.key(KeyEvent { key: Key::Command(c), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
}

fn click(rt: &mut Runtime<State>, (x, y): (f32, f32), times: usize) {
    for _ in 0..times {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    rt.frame(1.0 / 60.0);
}

fn ctrl_wheel(rt: &mut Runtime<State>, x: f32, y: f32, dy: f32) {
    let ctrl = Mods { ctrl: true, cmd: true, ..Mods::default() };
    rt.wheel_event(WheelEvent::new(0.0, dy).at(x, y).mods(ctrl));
}

/// Where page `i` is drawn, as of the last frame.
fn drawn(rt: &Runtime<State>, i: usize) -> [f32; 4] {
    rt.presented(&format!("page{i}")).expect("page drawn").0
}

/// Clicks the middle of the element `key` where it's drawn.
fn click_on(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} drawn")).0;
    click(rt, (x + w / 2.0, y + h / 2.0), 1);
}

fn type_key(rt: &mut Runtime<State>, text: &str, mods: Mods) {
    rt.key(KeyEvent { key: Key::Text(text.into()), mods });
    rt.frame(1.0 / 60.0);
}

/// A primary-button drag from `from` through `to`, a frame after each step.
fn drag(rt: &mut Runtime<State>, from: (f32, f32), to: &[(f32, f32)]) {
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    for &(x, y) in to {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
    }
    let &(x, y) = to.last().unwrap_or(&from);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// The cursor the window shows with the pointer moved to window point (x, y).
fn cursor_at(rt: &mut Runtime<State>, (x, y): (f32, f32)) -> Cursor {
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.cursor()
}

/// Window point over page point (x, y) of `page` (origin top-left, in points).
fn over_page(rt: &Runtime<State>, page: usize, x: f32, y: f32) -> (f32, f32) {
    let [px, py, _, _] = drawn(rt, page);
    (px + x * rt.state.zoom, py + y * rt.state.zoom)
}

fn space() -> KeyEvent {
    KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() }
}

/// Presses Space and keeps it held.
fn space_down(rt: &mut Runtime<State>) {
    rt.key(space());
    rt.frame(1.0 / 60.0);
}

fn space_up(rt: &mut Runtime<State>) {
    rt.key_up(space());
    rt.frame(1.0 / 60.0);
}

/// A middle-button drag from `from` through `to`, a frame after each step.
fn middle_drag(rt: &mut Runtime<State>, from: (f32, f32), to: &[(f32, f32)]) {
    rt.pointer_move(from.0, from.1);
    rt.button_down(from.0, from.1, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    for &(x, y) in to {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
    }
    let &(x, y) = to.last().unwrap_or(&from);
    rt.button_up(x, y, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
}

/// Resizes the window to `w` x `h` points and lets the layout settle.
fn resize(rt: &mut Runtime<State>, w: f32, h: f32) {
    rt.set_viewport((w, h), 2.0);
    settle(rt);
}

fn press(rt: &mut Runtime<State>, k: Key, times: usize) {
    for _ in 0..times {
        key(rt, k.clone());
        rt.frame(1.0 / 60.0);
    }
}

fn alt(rt: &mut Runtime<State>, k: Key) {
    rt.key(KeyEvent { key: k, mods: Mods { alt: true, ..Mods::default() } });
    settle(rt);
}

/// A press and release of mouse button `button` at window point `at`.
fn mouse_button(rt: &mut Runtime<State>, at: (f32, f32), button: PointerButton) {
    rt.pointer_move(at.0, at.1);
    rt.button_down(at.0, at.1, button);
    rt.button_up(at.0, at.1, button);
    settle(rt);
}

/// Presses key `k` and holds it for a few of its repeats.
fn hold_key(rt: &mut Runtime<State>, k: Key) {
    key(rt, k.clone());
    for _ in 0..5 {
        rt.repeat_key(KeyEvent { key: k.clone(), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

/// The key of the element with the keys.
fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

/// Presses key `k` and lets the view settle.
fn press_key(rt: &mut Runtime<State>, k: Key) {
    key(rt, k);
    settle(rt);
}

// -- Pages, view modes and the wheel --------------------------------------------------------------

/// The pages drawn as of the last frame.
fn drawn_pages(rt: &Runtime<State>) -> Vec<usize> {
    (0..rt.state.doc.as_ref().unwrap().pages.len()).filter(|i| rt.presented(&format!("page{i}")).is_some()).collect()
}

/// Asserts that `inner` is centered in `outer` both ways.
fn assert_centered(inner: [f32; 4], outer: [f32; 4]) {
    let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    let ((x, y), (cx, cy)) = (center(inner), center(outer));
    assert!((x - cx).abs() < 1.0 && (y - cy).abs() < 1.0, "centered: {inner:?} in {outer:?}");
}

/// The viewer scrolled 300 points down page 1, so Back has somewhere that isn't the top.
fn scrolled_in() -> Runtime<State> {
    let mut rt = app();
    for _ in 0..5 {
        key(&mut rt, Key::Down);
        settle(&mut rt);
    }
    assert_eq!(rt.state.scroll.get()[1], 300.0);
    rt
}

/// Single page at 200 %, wider and taller than the view, with the Hand tool on and the view
/// scrolled 100 points right and 300 down into the first page.
fn single_page_zoomed_in() -> Runtime<State> {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    drag(&mut rt, mid, &[(mid.0 - 100.0, mid.1 - 300.0)]);
    assert_eq!(rt.state.scroll.get(), [100.0, 300.0]);
    rt
}

/// A Linux mouse wheel notch, in points.
const NOTCH: f32 = 120.0;

/// One wheel event over the middle of the viewport (negative `dy` reads forward).
fn wheel(rt: &mut Runtime<State>, ev: WheelEvent) {
    let v = rect(rt, "viewport");
    rt.wheel_event(ev.at(v[0] + v[2] / 2.0, v[1] + v[3] / 2.0));
}

/// Single page with Fit page, showing page 1.
fn single_page() -> Runtime<State> {
    let mut rt = app();
    click_on(&mut rt, "singlepage");
    settle(&mut rt);
    rt
}

/// The page the reader sees: the one drawn, and the page number.
fn shown_page(rt: &Runtime<State>) -> usize {
    let pages = drawn_pages(rt);
    assert_eq!(pages.len(), 1, "one page drawn: {pages:?}");
    assert_eq!(shown_text(rt, "pageno"), format!("{} / 3", pages[0] + 1));
    pages[0]
}

/// Single page at 200 %, wider and taller than the view, panned 100 points right.
fn zoomed_single_page() -> Runtime<State> {
    let mut rt = single_page();
    for _ in 0..5 {
        command(&mut rt, '=');
    }
    settle(&mut rt);
    assert_eq!(rt.state.zoom, 2.0);
    type_key(&mut rt, "h", Mods::default());
    let v = rect(&rt, "viewport");
    let mid = (v[0] + v[2] / 2.0, v[1] + v[3] / 2.0);
    drag(&mut rt, mid, &[(mid.0 + 5000.0, mid.1 + 5000.0)]);
    drag(&mut rt, mid, &[(mid.0 - 100.0, mid.1)]);
    assert_eq!(rt.state.scroll.get(), [100.0, 0.0]);
    rt
}

/// A wheel event, then time for it to land and for any pause after a page turn to pass.
fn wheel_settled(rt: &mut Runtime<State>, dy: f32) {
    wheel(rt, WheelEvent::new(0.0, dy));
    settle(rt);
}

/// [`wheel_settled`] with a precise (touchpad) delta, which builds up toward a page turn.
fn precise_settled(rt: &mut Runtime<State>, dy: f32) {
    wheel(rt, WheelEvent::new(0.0, dy).precise(true));
    settle(rt);
}

// -- Links, dialogs and tooltips ------------------------------------------------------------------

/// The fixture's links on page 1 (see `make_fixture.rs`): to the second page (`/Fit`), to the
/// third page 92 points from its top and 72 from its left (`/XYZ`), and to the second page 92
/// points from its top (`/FitH`).
const TO_PAGE_2: usize = 0;
const TO_LAST_LINE: usize = 1;
const TO_PAGE_2_AT_92: usize = 2;
/// To a named destination: page 3's title, 56 points down it.
const TO_CONCLUSIONS: usize = 3;

/// The bounds of quad `q` of page 1's link `k`, in page points.
fn link_quad(rt: &Runtime<State>, k: usize, q: usize) -> pdfcore::Rect {
    rt.state.doc.as_ref().unwrap().pages[0].links[k].quads[q].bounds()
}

/// Window point over link `k` of page 1, `t` across its (first) quad (0 left, 1 right),
/// mid-height.
fn over_link(rt: &Runtime<State>, k: usize, t: f64) -> (f32, f32) {
    let area = link_quad(rt, k, 0);
    let x = area.x0 + (area.x1 - area.x0) * t;
    over_page(rt, 0, x as f32, ((area.y0 + area.y1) / 2.0) as f32)
}

/// Clicks link `k` of page 1 in its middle, and lets the view settle.
fn click_link(rt: &mut Runtime<State>, k: usize) {
    let at = over_link(rt, k, 0.5);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    click(rt, at, 1);
    settle(rt);
}

/// Where page `page`'s point `y` (in page points) is drawn, less the viewport's top: 0 when it's
/// at the top of the view.
fn below_view_top(rt: &Runtime<State>, page: usize, y: f32) -> f32 {
    drawn(rt, page)[1] + y * rt.state.zoom - rect(rt, "viewport")[1]
}

/// The tooltip showing after the pointer rests at window point `at`.
fn tooltip_at(rt: &mut Runtime<State>, at: (f32, f32)) -> Option<String> {
    rt.pointer_move(at.0, at.1);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    // Rune parts a tooltip's rows with a control character: show them as lines.
    rt.help_tooltip().map(|(text, _)| text.replace('\u{1e}', "\n"))
}

/// The tooltip that shows after resting on the middle of the element keyed `key`.
fn tooltip_over(rt: &mut Runtime<State>, key: &str) -> Option<String> {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} shows")).0;
    comments::tooltip_at(rt, (x + w / 2.0, y + h / 2.0))
}

const WEB_ADDRESS: &str = "https://example.com/pagurus-pdf/viewer-test/links?from=fixture&page=1#web-links";

/// Records the web addresses it's asked to open, instead of opening them, and reports each as
/// failed with `failure`, if it's given one.
struct Recorder {
    opened: Rc<RefCell<Vec<String>>>,
    failure: Option<OpenFailure>,
}

impl Opener for Recorder {
    fn open(&self, address: &WebAddress, report: &Report) {
        self.opened.borrow_mut().push(address.as_str().to_string());
        if let Some(failure) = &self.failure {
            report.failed(address.clone(), failure.clone());
        }
    }
}

/// The viewer on the test document, with an opener that records what it's asked to open.
fn app_recording() -> (Runtime<State>, Rc<RefCell<Vec<String>>>) {
    let mut rt = app();
    let opened = Rc::new(RefCell::new(Vec::new()));
    rt.state.opener = Box::new(Recorder { opened: opened.clone(), failure: None });
    (rt, opened)
}

/// The overlay keyed `key` (the dialog or the toast), if it shows (and isn't on its way out),
/// and the elements inside it.
fn overlay(rt: &Runtime<State>, key: &str) -> Option<(rune::ElementInfo, Vec<rune::ElementInfo>)> {
    let elements = rt.elements();
    let panel = elements.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)?.clone();
    let inside = format!("{}/", panel.path);
    let children = elements.into_iter().filter(|e| e.path.starts_with(&inside) && !e.exiting).collect();
    Some((panel, children))
}

/// The texts the overlay keyed `key` shows, in order.
fn overlay_texts(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let (_, inside) = overlay(rt, key).unwrap_or_else(|| panic!("no {key}"));
    inside.into_iter().filter_map(|e| e.text).collect()
}

/// Is the "Open link?" dialog showing?
fn dialog_open(rt: &Runtime<State>) -> bool {
    overlay(rt, "openlink-dialog").is_some()
}

/// The texts the dialog shows, in order.
fn dialog_texts(rt: &Runtime<State>) -> Vec<String> {
    overlay_texts(rt, "openlink-dialog")
}

/// Holds Ctrl (the primary modifier) for `f`.
fn with_ctrl(rt: &mut Runtime<State>, f: impl FnOnce(&mut Runtime<State>)) {
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods { cmd: true, ctrl: true, ..Mods::default() }));
    f(rt);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods::default()));
}

// -- The sidebar ----------------------------------------------------------------------------------

/// Made by `make_fixture` too: one page, a one-entry outline, and `/PageMode /UseOutlines`.
pub(super) const OUTLINE_OPEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-outline-open.pdf");

/// A copy of `OUTLINE_OPEN` without its outline (its catalog's entries blanked, so every
/// offset stays), written to the temporary directory.
fn without_outline() -> std::path::PathBuf {
    let bytes = std::fs::read(OUTLINE_OPEN).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let entries = "/Outlines 6 0 R /PageMode /UseOutlines";
    assert!(text.contains(entries));
    let path = std::env::temp_dir().join(format!("pagurus-no-outline-{}.pdf", std::process::id()));
    std::fs::write(&path, text.replace(entries, &" ".repeat(entries.len()))).unwrap();
    path
}

/// Opens the document at `path` in the running viewer, as Open… does.
fn open_document(rt: &mut Runtime<State>, path: &Path) {
    rt.update(|s, tx| s.open(path, Some(tx)));
    settle(rt);
}

fn sidebar_shown(rt: &Runtime<State>) -> bool {
    overlay(rt, "sidebar-pane").is_some()
}

/// The sidebar button as assistive technology reads it: pressed, and disabled.
fn sidebar_button(rt: &Runtime<State>) -> Option<(bool, bool)> {
    let tree = rt.accessibility_tree();
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.author_id() == Some("sidebar"))?;
    Some((n.toggled() == Some(rune::a11y::Toggled::True), n.is_disabled()))
}

fn open_sidebar(rt: &mut Runtime<State>) {
    click_on(rt, "sidebar");
    settle(rt);
    assert!(sidebar_shown(rt));
}

/// The switcher's segments, in order, where the tabs show (see [`widen_sidebar`]).
const PAGES_TAB: &str = "segment0";
const OUTLINE_TAB: &str = "segment1";
const COMMENTS_TAB: &str = "segment2";

/// Chooses the sidebar's tab named `name` with clicks: on its segment where the tabs show, else
/// in the dropdown that stands in for them in a narrow sidebar (the default width is one).
fn choose_tab(rt: &mut Runtime<State>, name: &str) {
    if rt.presented("sidebar-tabs").is_some() {
        let i = ["Pages", "Outline", "Comments", "Files", "Signatures"].iter().position(|&n| n == name).expect("a tab");
        click_on(rt, &format!("segment{i}"));
    } else {
        click_on(rt, "sidebar-select-trigger");
        settle(rt);
        click_on(rt, &format!("sidebar-menu-{}", name.to_lowercase()));
    }
    settle(rt);
}

/// Widens the window to 1200 points and drags the shown sidebar 540 points wide, wide enough
/// for its five tabs (the sidebar shows at most half the window).
fn widen_sidebar(rt: &mut Runtime<State>) {
    resize(rt, 1200.0, WINDOW.1);
    let by = 540.0 - sidebar_width(rt);
    drag_grip(rt, by);
    assert!(rt.presented("sidebar-tabs").is_some(), "the tabs show");
}

/// The switcher's segment named `name` as assistive technology reads it: disabled, and its
/// description (why it's disabled).
fn sidebar_segment(rt: &Runtime<State>, name: &str) -> (bool, Option<String>) {
    let tree = rt.accessibility_tree();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == rune::a11y::Role::RadioButton && n.label() == Some(name))
        .unwrap_or_else(|| panic!("the {name} segment"));
    (n.is_disabled(), n.description().map(str::to_string))
}

/// Opens the sidebar on its Outline tab.
fn open_outline(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    choose_tab(rt, "Outline");
    assert!(overlay(rt, "outline").is_some(), "the outline shows");
}

/// The row of the entry titled `title`.
fn tree_row(rt: &Runtime<State>, title: &str) -> rune::ElementInfo {
    let (_, inside) = overlay(rt, "outline").expect("the tree");
    inside
        .into_iter()
        .find(|e| e.role == "treeitem" && e.label.as_deref() == Some(title))
        .unwrap_or_else(|| panic!("no row {title:?} in the tree"))
}

/// Where the row of the entry titled `title` is drawn.
fn drawn_row(rt: &Runtime<State>, title: &str) -> [f32; 4] {
    rt.presented(tree_row(rt, title).key.as_deref().unwrap()).expect("the row drawn").0
}

/// Window point over the title of the entry titled `title`.
fn over_title(rt: &Runtime<State>, title: &str) -> (f32, f32) {
    let [x, y, w, h] = drawn_row(rt, title);
    (x + w * 0.6, y + h / 2.0)
}

/// Clicks the title of the entry titled `title`.
fn click_entry(rt: &mut Runtime<State>, title: &str) {
    click(rt, over_title(rt, title), 1);
    settle(rt);
}

/// Where the sidebar is drawn, and so how wide it shows.
fn sidebar_width(rt: &Runtime<State>) -> f32 {
    rt.presented("sidebar-pane").expect("the sidebar drawn").0[2]
}

/// Window point over the middle of the grip.
fn over_grip(rt: &Runtime<State>) -> (f32, f32) {
    let [x, y, w, h] = rt.presented("sidebar-grip").expect("the grip drawn").0;
    (x + w / 2.0, y + h / 2.0)
}

/// Drags the grip `dx` points sideways (right is wider), in a few steps, and lets it settle.
fn drag_grip(rt: &mut Runtime<State>, dx: f32) {
    let (x, y) = over_grip(rt);
    let steps: Vec<(f32, f32)> = (1..=4).map(|k| (x + dx * k as f32 / 4.0, y)).collect();
    drag(rt, (x, y), &steps);
    settle(rt);
}
